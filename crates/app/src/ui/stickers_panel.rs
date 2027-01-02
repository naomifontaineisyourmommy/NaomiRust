//! The panel's "Stickers" tab (`ChatHelpers::StickersListWidget`): favorites, recent ones
//! and the installed sets, the trending sets while there are none, the search (stickers of
//! the found emoji, the server's, sets as tiles), the footer with the sets' icons.

use crate::ui::EmojiLayer;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Corners, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Point, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, TextRun, Window, canvas, div, font, point,
    prelude::FluentBuilder, px as gpx,
};
use tdr_data::emoji_sets::{EmojiDocument, EmojiGroup, SetInfo, SetRef};
use tdr_data::stickers::{Known, Limits};

use super::emoji_panel::{
    FOOTER, HEADER, HEADER_LEFT, HEADER_TOP, ICON_AREA, ICON_MOVE_MS, ICON_SKIP, ICON_WIDTH,
    PAN_RADIUS, SEARCH_HEIGHT, SEARCH_MARGIN, SELECTION_MS,
};
use super::panel_search::{PanelSearch, PanelTab};
use super::panel_send::PanelItem;
use super::{MainView, c};
use crate::anim::ease_out_circ;
use crate::bridge::Command;
use crate::bridge::stickers::{Answer, Request, StickerSet};
use crate::icons::{Icon, icon, tinted_image};
use crate::scale::{self, lg, px};

// chat_helpers.style
const MARGIN: f32 = 7.;
pub(super) const CELL: f32 = 64.;
pub(super) const CELL_PADDING: f32 = 3.;
const PADDING: f32 = 11.;
const AFTER_TILES_SKIP: f32 = 4.;
const REMOVE_SIZE: f32 = 20.;
const TRENDING_HEADER: f32 = 56.;
const TRENDING_TITLE_TOP: f32 = 11.;
const TRENDING_COUNT_TOP: f32 = 31.;
const TRENDING_ADD_TOP: f32 = 14.;
const TRENDING_ADD_HEIGHT: f32 = 26.;
const TRENDING_ADD_PADDING: f32 = 16.;
const BADGE_TOP: f32 = 12.;
const BADGE_SKIP: f32 = 5.;
const TILE: (f32, f32) = (70., 78.);
const TILE_SKIP: f32 = 6.;
const TILE_ICON: f32 = 42.;
const TILE_ICON_TOP: f32 = 8.;
const TILE_TEXT_TOP: f32 = 55.;
const TILE_TEXT_PADDING: f32 = 5.;
const RESULTS_HEIGHT: f32 = 20.;
const RESULTS_TOP: f32 = 3.;
const BACK_HEIGHT: f32 = 36.;
const BACK_ICON: (f32, f32) = (5., 6.);
const BACK_TEXT: (f32, f32) = (40., 10.);
const SWAP_MS: f32 = 100.;
/// `kSearchRequestDelay`.
pub(super) const SEARCH_DELAY: Duration = Duration::from_millis(400);
/// `kRecentDisplayLimit`.
const RECENT_LIMIT: usize = 20;
/// Emoji of a query whose stickers are asked for.
const EMOJI_REQUESTS: usize = 8;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Over {
    #[default]
    None,
    Sticker {
        section: usize,
        index: usize,
        /// Over its corner cross (a favorite's).
        delete: bool,
    },
    /// A set's title.
    Title(usize),
    /// A set's cross, or a trending set's "Add".
    Button(usize),
    Tile(usize),
    Back,
}

/// What a section is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Favorites,
    Recent,
    Set,
    Trending,
    Found,
}

#[derive(Clone)]
enum Docs {
    Set(Arc<StickerSet>),
    List(Arc<Vec<EmojiDocument>>),
}

impl Docs {
    fn get(&self) -> &[EmojiDocument] {
        match self {
            Docs::Set(s) => &s.stickers,
            Docs::List(l) => l,
        }
    }
}

/// A section as shown.
#[derive(Clone)]
struct Section {
    kind: Kind,
    title: SharedString,
    info: Option<SetInfo>,
    docs: Docs,
}

/// A section's place (`SectionInfo`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    top: f32,
    rows_top: f32,
    rows_bottom: f32,
    shown: usize,
}

/// `enumerateSections` at the list's width.
#[derive(Clone, Debug)]
struct Layout {
    columns: usize,
    single: f32,
    left: f32,
    places: Vec<Place>,
    height: f32,
}

impl Layout {
    /// `sections`: the height over the rows, how many stickers, one row only.
    fn new(width: f32, top: f32, sections: &[(f32, usize, bool)], min_height: f32) -> Self {
        // `resizeGetHeight`.
        let available = width - (lg(PADDING) - lg(MARGIN));
        let columns = ((available / lg(CELL)).floor() as usize).max(1);
        let s = scale::get();
        let single = (available * s / columns as f32).floor() / s;
        let full = lg(MARGIN) + width + lg(MARGIN);
        let rest = full - columns as f32 * single;
        let right = ((rest / 2. * s).floor() / s).max(lg(MARGIN));
        let left = rest - right - lg(MARGIN);
        let mut places = Vec::with_capacity(sections.len());
        let mut y = top;
        for &(header, count, one_row) in sections {
            let shown = if one_row { count.min(columns) } else { count };
            let rows_top = y + header;
            let rows = if one_row { 1 } else { shown.div_ceil(columns) };
            let rows_bottom = rows_top + rows as f32 * single;
            places.push(Place {
                top: y,
                rows_top,
                rows_bottom,
                shown,
            });
            y = rows_bottom;
        }
        Self {
            columns,
            single,
            left,
            places,
            height: (y + lg(PADDING)).max(min_height),
        }
    }

    /// `stickersRight`.
    fn right(&self) -> f32 {
        self.left + self.columns as f32 * self.single
    }

    fn cell(&self, section: usize, index: usize) -> (f32, f32) {
        let place = self.places[section];
        (
            self.left + (index % self.columns) as f32 * self.single,
            place.rows_top + (index / self.columns) as f32 * self.single,
        )
    }

    fn hit(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let section = self
            .places
            .iter()
            .position(|p| y >= p.rows_top && y < p.rows_bottom)?;
        let place = self.places[section];
        let column = ((x - self.left) / self.single).floor();
        if column < 0. || column >= self.columns as f32 {
            return None;
        }
        let row = ((y - place.rows_top) / self.single).floor() as usize;
        let index = row * self.columns + column as usize;
        (index < place.shown).then_some((section, index))
    }

    fn header_at(&self, y: f32) -> Option<usize> {
        self.places
            .iter()
            .position(|p| y >= p.top && y < p.rows_top)
    }

    fn section_at(&self, y: f32) -> usize {
        self.places
            .iter()
            .position(|p| y < p.rows_bottom)
            .unwrap_or(self.places.len().saturating_sub(1))
    }
}

/// A search going on (`_searchQuery`, `_filterStickers`, `_searchShortcutSets`).
struct Found {
    /// The typed text (empty: a group).
    query: String,
    /// The emoji looked for, in order.
    emoji: Vec<u16>,
    /// The Premium stickers' group.
    premium: bool,
    /// The server's stickers of each emoji.
    by_emoji: HashMap<String, Vec<EmojiDocument>>,
    /// The server's answer to the text, and its next page.
    cloud: Vec<EmojiDocument>,
    next: Option<i32>,
    tiles: Vec<Arc<StickerSet>>,
    tiles_scroll: f32,
    /// The set opened from its tile.
    chosen: Option<i64>,
    /// Answers waited for.
    waiting: usize,
}

pub(super) struct StickersPanel {
    pub(super) search: PanelSearch,
    /// The search's groups, the Premium one last.
    pub(super) groups: Vec<EmojiGroup>,
    pub(super) scroll: ScrollHandle,
    asked: bool,
    came: bool,
    effects_asked: bool,
    favorites: Vec<EmojiDocument>,
    recent: Vec<EmojiDocument>,
    installed: Vec<SetInfo>,
    sets: HashMap<i64, Arc<StickerSet>>,
    featured: Vec<Arc<StickerSet>>,
    pub(super) limits: Limits,
    found: Option<Found>,
    /// When a tile was chosen or left: the lists swap.
    swap: Option<Instant>,
    sections: Rc<Vec<Section>>,
    layout: Option<Rc<Layout>>,
    tiles_top: f32,
    over: Over,
    pressed: Over,
    origin: Rc<Cell<Point<Pixels>>>,
    /// Sections whose documents `custom_emoji` knows.
    remembered: HashSet<i64>,
    footer: usize,
    footer_from: (f32, Instant),
    footer_scroll: f32,
    footer_centered: usize,
    footer_move: Option<(f32, f32, Instant)>,
    /// The typed query's number: a later one takes the place of a waiting one.
    pub(super) generation: u64,
}

impl StickersPanel {
    pub(super) fn new() -> Self {
        Self {
            search: PanelSearch::default(),
            groups: Vec::new(),
            scroll: ScrollHandle::new(),
            asked: false,
            came: false,
            effects_asked: false,
            favorites: Vec::new(),
            recent: Vec::new(),
            installed: Vec::new(),
            sets: HashMap::new(),
            featured: Vec::new(),
            limits: Limits::default(),
            found: None,
            swap: None,
            sections: Rc::default(),
            layout: None,
            tiles_top: 0.,
            over: Over::None,
            pressed: Over::None,
            origin: Rc::new(Cell::new(Point::default())),
            remembered: HashSet::new(),
            footer: 0,
            footer_from: (0., Instant::now()),
            footer_scroll: 0.,
            footer_centered: usize::MAX,
            footer_move: None,
            generation: 0,
        }
    }

    pub(super) fn is_favorite(&self, id: i64) -> bool {
        self.favorites.iter().any(|d| d.id == id)
    }

    pub(super) fn has_installed(&self, id: i64) -> bool {
        self.installed.iter().any(|s| s.id == id)
    }

    fn info_of(&self, id: i64) -> Option<&SetInfo> {
        self.installed
            .iter()
            .find(|s| s.id == id)
            .or_else(|| self.sets.get(&id).map(|s| &s.info))
    }

    /// The sections shown now.
    fn build(&self, premium: bool) -> Vec<Section> {
        let list = |kind, title: &'static str, docs: Vec<EmojiDocument>| Section {
            kind,
            title: title.into(),
            info: None,
            docs: Docs::List(Arc::new(docs)),
        };
        if let Some(found) = &self.found {
            if let Some(id) = found.chosen {
                let set = found.tiles.iter().find(|s| s.info.id == id);
                let set = self.sets.get(&id).or(set);
                return set
                    .map(|s| Section {
                        kind: Kind::Found,
                        title: sticker_count(s.info.count).into(),
                        info: Some(s.info.clone()),
                        docs: Docs::Set(s.clone()),
                    })
                    .into_iter()
                    .collect();
            }
            let first = self.found_by_emoji(found, premium);
            let has = |d: &EmojiDocument| first.iter().any(|f| f.id == d.id);
            let cloud: Vec<_> = (found.cloud.iter()).filter(|d| !has(d)).cloned().collect();
            return [first, cloud]
                .into_iter()
                .filter(|l| !l.is_empty())
                .map(|l| list(Kind::Found, "", l))
                .collect();
        }
        let mut out = Vec::new();
        if !self.favorites.is_empty() {
            out.push(list(Kind::Favorites, "", self.favorites.clone()));
        }
        let recent: Vec<_> = (self.recent.iter())
            .filter(|d| !self.is_favorite(d.id))
            .take(RECENT_LIMIT)
            .cloned()
            .collect();
        if !recent.is_empty() {
            let title = if self.favorites.is_empty() {
                ""
            } else {
                "Recently used"
            };
            out.push(list(Kind::Recent, title, recent));
        }
        for info in &self.installed {
            if let Some(set) = self.sets.get(&info.id).filter(|s| !s.stickers.is_empty()) {
                out.push(Section {
                    kind: Kind::Set,
                    title: info.title.clone().into(),
                    info: Some(info.clone()),
                    docs: Docs::Set(set.clone()),
                });
            }
        }
        if self.came && self.installed.is_empty() {
            out.extend(self.featured.iter().map(|set| Section {
                kind: Kind::Trending,
                title: set.info.title.clone().into(),
                info: Some(set.info.clone()),
                docs: Docs::Set(set.clone()),
            }));
        }
        out
    }

    /// `getListByEmoji` (`forceAllResults`) and the Premium group.
    fn found_by_emoji(&self, found: &Found, premium: bool) -> Vec<EmojiDocument> {
        let mut out: Vec<EmojiDocument> = Vec::new();
        let mut have = HashSet::new();
        let mut add = |d: &EmojiDocument, out: &mut Vec<EmojiDocument>| {
            if have.insert(d.id) {
                out.push(d.clone());
            }
        };
        let installed = || self.installed.iter().filter_map(|i| self.sets.get(&i.id));
        if found.premium {
            let sets = installed().chain(&self.featured);
            let all = (self.favorites.iter())
                .chain(&self.recent)
                .chain(sets.flat_map(|s| &s.stickers));
            for d in all.filter(|d| !d.free) {
                add(d, &mut out);
            }
            return out;
        }
        for emoji in &found.emoji {
            let same = |d: &EmojiDocument| tdr_emoji::find(&d.alt).is_some_and(|f| f.0 == *emoji);
            for d in self.favorites.iter().chain(&self.recent) {
                if same(d) {
                    add(d, &mut out);
                }
            }
            for set in installed() {
                let pack = set.packs.iter().find(|(e, _)| e == emoji).map(|p| &p.1);
                for d in &set.stickers {
                    if pack.map_or_else(|| same(d), |p| p.contains(&d.id)) {
                        add(d, &mut out);
                    }
                }
            }
            if let Some(one) = tdr_emoji::get(*emoji)
                && let Some(more) = found.by_emoji.get(&one.text())
            {
                for d in more {
                    add(d, &mut out);
                }
            }
        }
        mix_premium(out, premium, &self.limits)
    }

    /// The height of the tiles with what is over or under them
    /// (`searchShortcutsHeight`).
    fn tiles_height(&self) -> f32 {
        match &self.found {
            Some(f) if !f.tiles.is_empty() => {
                lg(TILE.1)
                    + if f.chosen.is_some() {
                        lg(BACK_HEIGHT)
                    } else {
                        lg(RESULTS_HEIGHT)
                    }
            }
            _ => 0.,
        }
    }
}

/// Premium stickers last and a few of them without Premium, among the others with it
/// (`GetListByEmoji`'s end).
fn mix_premium(list: Vec<EmojiDocument>, premium: bool, limits: &Limits) -> Vec<EmojiDocument> {
    let (usual, special): (Vec<_>, Vec<_>) = list.into_iter().partition(|d| d.free);
    if !premium {
        let few = special.into_iter().take(limits.premium_by_emoji);
        return usual.into_iter().chain(few).collect();
    }
    let per = limits.normal_per_premium.max(1);
    let mut special = special.into_iter();
    let mut out = Vec::new();
    for (k, d) in usual.into_iter().enumerate() {
        out.push(d);
        if (k + 1) % per == 0 {
            out.extend(special.next());
        }
    }
    out.extend(special);
    out
}

pub(super) fn sticker_count(n: i32) -> String {
    match n {
        1 => "1 sticker".into(),
        n => format!("{n} stickers"),
    }
}

/// A line of text painted in a canvas; its width.
#[derive(Clone, Copy)]
pub(super) struct Line {
    pub(super) size: f32,
    pub(super) weight: FontWeight,
    pub(super) color: gpui::Hsla,
}

impl Line {
    pub(super) fn shape(&self, text: &str, window: &Window) -> gpui::ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: gpui::Font {
                weight: self.weight,
                ..font("Open Sans")
            },
            color: self.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = scale::font(self.size).size;
        let emoji = crate::emoji::find_all(text);
        let (text, runs) = crate::emoji::shape_text(text, 0, &emoji, vec![run], size);
        window
            .text_system()
            .shape_line(SharedString::from(text), size, &runs, None)
    }

    /// Cut with "..." at `width` (`style::font::elided`).
    fn elide(&self, text: &str, width: f32, window: &Window) -> (String, gpui::ShapedLine) {
        let whole = self.shape(text, window);
        if f32::from(whole.width) <= width {
            return (text.to_string(), whole);
        }
        let dots = f32::from(self.shape("...", window).width);
        let mut end = whole.index_for_x(gpx((width - dots).max(0.))).unwrap_or(0);
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        let end = crate::emoji::snap(&crate::emoji::find_all(text), end).min(end);
        let cut = format!("{}...", text[..end].trim_end());
        let line = self.shape(&cut, window);
        (cut, line)
    }

    /// Returns the width.
    pub(super) fn paint(
        &self,
        text: &str,
        at: Point<Pixels>,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> f32 {
        let (text, line) = self.elide(text, width, window);
        let height = scale::font(self.size).line_height();
        let _ = line.paint(at, height, window, cx);
        for (range, glyph) in crate::emoji::find_all(&text) {
            let x = at.x + line.x_for_index(range.start);
            crate::emoji::paint_glyph(glyph, x, at.y, height, self.color, window);
        }
        f32::from(line.width)
    }
}

pub(super) fn paint_icon(
    image: &Option<(Arc<gpui::RenderImage>, f32, f32, f32)>,
    left: Pixels,
    top: Pixels,
    window: &mut Window,
) {
    if let Some((image, w, h, pad)) = image {
        let _ = window.paint_image(
            Bounds::new(
                point(left - gpx(*pad), top - gpx(*pad)),
                gpui::size(gpx(w + 2. * pad), gpx(h + 2. * pad)),
            ),
            Corners::default(),
            image.clone(),
            0,
            false,
        );
    }
}

fn search_height() -> f32 {
    lg(SEARCH_MARGIN[1]) + lg(SEARCH_HEIGHT) + lg(SEARCH_MARGIN[3])
}

impl MainView {
    /// We have Premium.
    pub(super) fn have_premium(&self, cx: &App) -> bool {
        (self.accounts.read(cx).active())
            .and_then(|s| s.me.as_ref())
            .is_some_and(|m| m.premium)
    }

    fn ask_stickers(&self, request: Request) {
        let _ = self.commands.send(Command::Stickers(request));
    }

    /// The lists are asked for when the tab is first drawn.
    pub(super) fn ensure_stickers(&mut self) {
        if !std::mem::replace(&mut self.stickers.asked, true) {
            self.ask_stickers(Request::Load);
            self.preload_panel_groups();
            self.ask_stickers(Request::LoadFeatured);
            self.ask_stickers(Request::Limits);
        }
        self.ensure_effects();
    }

    /// The message effects, for the menus.
    pub(super) fn ensure_effects(&mut self) {
        if !std::mem::replace(&mut self.stickers.effects_asked, true) {
            self.ask_stickers(Request::LoadEffects);
        }
    }

    pub(super) fn stickers_answer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let panel = &mut self.stickers;
        match answer {
            Answer::Lists {
                favorites,
                recent,
                installed,
            } => {
                panel.came = true;
                for d in favorites.iter().chain(&recent) {
                    crate::custom_emoji::remember(d);
                }
                panel.favorites = favorites;
                panel.recent = recent;
                panel.installed = installed;
            }
            Answer::Sets(sets) => {
                for set in sets {
                    panel.remembered.remove(&set.info.id);
                    panel.sets.insert(set.info.id, set);
                }
            }
            Answer::Featured(sets) => panel.featured = sets,
            Answer::Groups(groups) => panel.groups = groups,
            Answer::Limits(limits) => {
                self.gifs.set_sections(&limits.gif_emoji);
                panel.limits = limits;
            }
            Answer::Effects(list) => self.effects.set_list(list),
            Answer::ByEmoji { emoji, stickers } => {
                if let Some(f) = &mut panel.found {
                    f.waiting = f.waiting.saturating_sub(1);
                    f.by_emoji.insert(emoji, stickers);
                }
            }
            Answer::Found {
                query,
                offset,
                stickers,
                next,
            } => {
                if let Some(f) = (panel.found.as_mut()).filter(|f| f.query == query) {
                    f.waiting = f.waiting.saturating_sub(1);
                    if offset == 0 {
                        f.cloud.clear();
                    }
                    f.cloud.extend(stickers);
                    f.next = next;
                }
            }
            Answer::FoundSets { query, sets } => {
                if let Some(f) = (panel.found.as_mut()).filter(|f| f.query == query) {
                    f.waiting = f.waiting.saturating_sub(1);
                    for set in sets {
                        if !set.stickers.is_empty()
                            && !f.tiles.iter().any(|s| s.info.id == set.info.id)
                        {
                            f.tiles.push(set);
                        }
                    }
                }
            }
            Answer::Gifs(gifs) => self.gifs.set_saved(gifs),
            Answer::FoundGifs {
                query,
                offset,
                query_id,
                gifs,
                next,
            } => self.gifs.found_came(query, &offset, query_id, gifs, next),
            Answer::Changed { gifs: true } => {
                if self.gifs.asked {
                    self.ask_stickers(Request::LoadGifs);
                }
            }
            Answer::Changed { gifs: false } => {
                if panel.asked {
                    self.ask_stickers(Request::Load);
                }
            }
        }
        cx.notify();
    }

    /// The search field's text changed: after a pause it is looked for.
    pub(super) fn sticker_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        self.stickers.generation += 1;
        let query = query.trim().to_string();
        if query.is_empty() {
            self.stickers.found = None;
            self.sticker_list_to_top();
            return;
        }
        let generation = self.stickers.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.stickers.generation == generation {
                    this.find_stickers(query, cx);
                }
            });
        })
        .detach();
    }

    fn find_stickers(&mut self, query: String, cx: &mut Context<Self>) {
        self.refresh_emoji_keywords();
        let (emoji, _) = crate::emoji_suggest::search_emoji(&query);
        // `fillLocalSearchShortcuts`: every word begins a word of the title or the name.
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(Into::into)
            .collect();
        let fits = |info: &SetInfo| {
            let title = format!("{} {}", info.title, info.short_name).to_lowercase();
            words.iter().all(|w| {
                title
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|t| t.starts_with(w.as_str()))
            })
        };
        let panel = &self.stickers;
        let mut tiles: Vec<Arc<StickerSet>> = Vec::new();
        let installed = panel.installed.iter().filter_map(|i| panel.sets.get(&i.id));
        for set in installed.chain(&panel.featured) {
            if fits(&set.info)
                && !set.stickers.is_empty()
                && !tiles.iter().any(|t| t.info.id == set.info.id)
            {
                tiles.push(set.clone());
            }
        }
        self.start_sticker_search(query.clone(), emoji, false, tiles);
        if let Some(f) = &mut self.stickers.found {
            f.waiting += 2;
        }
        self.ask_stickers(Request::Search {
            query: query.clone(),
            offset: 0,
        });
        self.ask_stickers(Request::SearchSets(query));
        cx.notify();
    }

    fn start_sticker_search(
        &mut self,
        query: String,
        emoji: Vec<u16>,
        premium: bool,
        tiles: Vec<Arc<StickerSet>>,
    ) {
        let asked: Vec<String> = (emoji.iter())
            .filter_map(|e| Some(tdr_emoji::get(*e)?.text()))
            .take(EMOJI_REQUESTS)
            .collect();
        self.stickers.found = Some(Found {
            query,
            emoji,
            premium,
            by_emoji: HashMap::new(),
            cloud: Vec::new(),
            next: None,
            tiles,
            tiles_scroll: 0.,
            chosen: None,
            waiting: asked.len(),
        });
        for emoji in asked {
            self.ask_stickers(Request::ByEmoji(emoji));
        }
        self.sticker_list_to_top();
    }

    fn sticker_list_to_top(&mut self) {
        self.stickers.over = Over::None;
        self.stickers.scroll.set_offset(Point::default());
    }

    pub(super) fn choose_sticker_group(&mut self, group: &EmojiGroup, cx: &mut Context<Self>) {
        self.stickers.generation += 1;
        let emoji = if group.premium {
            Vec::new()
        } else {
            (group.emoticons.iter())
                .filter_map(|e| Some(tdr_emoji::find(e)?.0))
                .collect()
        };
        self.start_sticker_search(String::new(), emoji, group.premium, Vec::new());
        cx.notify();
    }

    pub(super) fn sticker_group_left(&mut self) {
        self.stickers.found = None;
        self.sticker_list_to_top();
    }

    /// The sticker under the mouse and where it is in the window.
    fn sticker_at(&self, over: Over) -> Option<(EmojiDocument, Section, Bounds<Pixels>)> {
        let Over::Sticker { section, index, .. } = over else {
            return None;
        };
        let shown = self.stickers.sections.get(section)?;
        let doc = shown.docs.get().get(index)?.clone();
        let layout = self.stickers.layout.as_ref()?;
        let (x, y) = layout.cell(section, index);
        let origin = self.stickers.origin.get();
        let cell = Bounds::new(
            point(origin.x + gpx(x), origin.y + gpx(y)),
            gpui::size(gpx(layout.single), gpx(layout.single)),
        );
        Some((doc, shown.clone(), cell))
    }

    fn stickers_hit(&self, at: Point<Pixels>, window: &Window) -> Over {
        let panel = &self.stickers;
        let Some(layout) = panel.layout.clone() else {
            return Over::None;
        };
        let origin = panel.origin.get();
        let (x, y) = (f32::from(at.x - origin.x), f32::from(at.y - origin.y));
        let tiles_h = panel.tiles_height();
        if tiles_h > 0. && y >= panel.tiles_top && y < panel.tiles_top + tiles_h {
            let Some(f) = &panel.found else {
                return Over::None;
            };
            let mut top = panel.tiles_top;
            if f.chosen.is_some() {
                top += lg(BACK_HEIGHT);
                if y < top {
                    return Over::Back;
                }
            }
            let along = x - (lg(HEADER_LEFT) - lg(MARGIN)) + f.tiles_scroll;
            let step = lg(TILE.0) + lg(TILE_SKIP);
            let k = (along / step).floor();
            return if y < top + lg(TILE.1)
                && k >= 0.
                && along - k * step < lg(TILE.0)
                && (k as usize) < f.tiles.len()
            {
                Over::Tile(k as usize)
            } else {
                Over::None
            };
        }
        if let Some((section, index)) = layout.hit(x, y) {
            let favorite = panel.sections.get(section).map(|s| s.kind) == Some(Kind::Favorites);
            let (cx0, cy0) = layout.cell(section, index);
            let side = tinted_image(
                Icon::EmojiDelete,
                tdr_theme::Color(0),
                window.scale_factor(),
            )
            .map_or(0., |i| i.1);
            let delete = favorite && x >= cx0 + layout.single - side && y < cy0 + side;
            return Over::Sticker {
                section,
                index,
                delete,
            };
        }
        let Some(section) = layout.header_at(y) else {
            return Over::None;
        };
        let place = layout.places[section];
        match panel.sections.get(section).map(|s| s.kind) {
            Some(Kind::Set) => {
                let size = lg(REMOVE_SIZE);
                let top = place.top + ((lg(HEADER) - size) / 2.).floor();
                let left = layout.right() - size;
                if x >= left && x < left + size && y >= top && y < top + size {
                    Over::Button(section)
                } else {
                    Over::Title(section)
                }
            }
            Some(Kind::Trending) => {
                let installed = (panel.sections[section].info.as_ref())
                    .is_some_and(|i| panel.has_installed(i.id));
                let r = trending_button(&layout, place, installed, window);
                if !installed && r.contains(&point(gpx(x), gpx(y))) {
                    Over::Button(section)
                } else {
                    Over::Title(section)
                }
            }
            _ => Over::None,
        }
    }

    fn stickers_mouse_move(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let over = self.stickers_hit(at, window);
        if over == self.stickers.over {
            return;
        }
        self.stickers.over = over;
        if let Some((doc, ..)) = self.sticker_at(over) {
            self.preview_hover(doc.id, cx);
        }
        cx.notify();
    }

    fn stickers_mouse_up(
        &mut self,
        e: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pressed = std::mem::take(&mut self.stickers.pressed);
        if self.preview_release(cx) {
            return;
        }
        let over = self.stickers.over;
        if over != pressed {
            return;
        }
        let info_at = |this: &Self, section: usize| {
            (this.stickers.sections.get(section)).and_then(|s| s.info.clone())
        };
        match over {
            Over::None => {}
            Over::Sticker { delete, .. } => {
                let Some((doc, _, cell)) = self.sticker_at(over) else {
                    return;
                };
                if delete {
                    self.fave_sticker(&doc, true);
                } else if e.modifiers.control {
                    if let Some((id, hash)) = doc.set {
                        self.open_emoji_set_box(SetRef::Id(id, hash));
                    }
                } else {
                    self.flight_from = Some(cell);
                    self.send_panel_item(PanelItem::Sticker(doc), Default::default(), window, cx);
                }
            }
            Over::Title(section) => {
                if let Some(info) = info_at(self, section) {
                    self.open_emoji_set_box(SetRef::Id(info.id, info.access_hash));
                }
            }
            Over::Button(section) => {
                let Some(info) = info_at(self, section) else {
                    return;
                };
                if self.stickers.has_installed(info.id) {
                    self.ask_remove_stickers(&info);
                } else {
                    self.toggle_sticker_set(SetRef::Id(info.id, info.access_hash), true);
                }
            }
            Over::Tile(k) => {
                if let Some(f) = &mut self.stickers.found
                    && let Some(set) = f.tiles.get(k)
                {
                    let id = set.info.id;
                    let set = SetRef::Id(id, set.info.access_hash);
                    f.chosen = (f.chosen != Some(id)).then_some(id);
                    self.stickers.swap = Some(Instant::now());
                    // The found sets come with a few stickers only.
                    if !self.stickers.sets.contains_key(&id) {
                        let _ = self.commands.send(Command::LoadEmojiSet(set));
                    }
                }
            }
            Over::Back => {
                if let Some(f) = &mut self.stickers.found {
                    f.chosen = None;
                    self.stickers.swap = Some(Instant::now());
                }
            }
        }
        cx.notify();
    }

    /// A set loaded for its box or a tile: the tile's stickers are whole now.
    pub(super) fn sticker_set_loaded(&mut self, set: &crate::bridge::EmojiSet) {
        if let Some(f) = &mut self.stickers.found
            && let Some(tile) = f.tiles.iter_mut().find(|t| t.info.id == set.info.id)
        {
            self.stickers.remembered.remove(&set.info.id);
            *tile = Arc::new(StickerSet {
                info: set.info.clone(),
                stickers: set.emoji.clone(),
                packs: Vec::new(),
            });
        }
    }

    pub(super) fn toggle_sticker_set(&mut self, set: SetRef, install: bool) {
        if !install && let SetRef::Id(id, _) = &set {
            self.stickers.installed.retain(|s| s.id != *id);
        }
        self.ask_stickers(Request::ToggleSet { set, install });
    }

    pub(super) fn ask_remove_stickers(&mut self, info: &SetInfo) {
        self.emoji_set_removing = Some((
            SetRef::Id(info.id, info.access_hash),
            info.title.clone(),
            true,
        ));
        self.layers
            .show_layer(super::layers::LayerBox::Emoji(EmojiLayer::RemoveSet));
    }

    /// `ToggleFavedSticker`: in the list at once, then on the server.
    pub(super) fn fave_sticker(&mut self, doc: &EmojiDocument, unfave: bool) {
        self.stickers.favorites.retain(|d| d.id != doc.id);
        if !unfave {
            self.stickers.favorites.insert(0, doc.clone());
        }
        self.stickers.over = Over::None;
        self.ask_stickers(Request::Fave {
            known: Known::sticker(doc),
            unfave,
        });
    }

    pub(super) fn forget_recent_sticker(&mut self, doc: &EmojiDocument) {
        self.stickers.recent.retain(|d| d.id != doc.id);
        self.stickers.over = Over::None;
        self.ask_stickers(Request::ForgetRecent(Known::sticker(doc)));
    }

    /// A sent sticker is the first recent one (`incrementSticker`).
    pub(super) fn sticker_sent(&mut self, doc: &EmojiDocument) {
        self.stickers.recent.retain(|d| d.id != doc.id);
        self.stickers.recent.insert(0, doc.clone());
    }

    fn open_sticker_menu(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let over = self.stickers_hit(at, window);
        self.stickers.over = over;
        match over {
            Over::Sticker { .. } => {
                if let Some((doc, section, cell)) = self.sticker_at(over) {
                    let recent = section.kind == Kind::Recent;
                    self.open_panel_menu(PanelItem::Sticker(doc), recent, Some(cell), at, cx);
                }
            }
            Over::Title(section) | Over::Button(section) => {
                let info = self.stickers.sections.get(section);
                if let Some(info) = info.and_then(|s| s.info.clone()) {
                    self.open_sticker_set_menu(&info, at);
                }
            }
            Over::Tile(k) => {
                let tile = self.stickers.found.as_ref().and_then(|f| f.tiles.get(k));
                if let Some(info) = tile.map(|t| t.info.clone()) {
                    self.open_sticker_set_menu(&info, at);
                }
            }
            Over::None | Over::Back => {}
        }
    }

    /// The tab's list, `scroll_h` of it seen.
    pub(super) fn render_stickers_list(
        &mut self,
        width: f32,
        scroll_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_stickers();
        let premium = self.have_premium(cx);
        let p = self.palette();
        let sections = Rc::new(self.stickers.build(premium));
        let tiles_h = self.stickers.tiles_height();
        self.stickers.tiles_top = search_height();
        let chosen = self.stickers.found.as_ref().and_then(|f| f.chosen);
        let sizes: Vec<(f32, usize, bool)> = (sections.iter().enumerate())
            .map(|(k, s)| {
                let header = match s.kind {
                    Kind::Trending => lg(TRENDING_HEADER),
                    _ if !s.title.is_empty() => lg(HEADER),
                    Kind::Found if k == 0 && tiles_h > 0. && chosen.is_none() => {
                        lg(AFTER_TILES_SKIP)
                    }
                    _ => lg(PADDING),
                };
                (header, s.docs.get().len(), s.kind == Kind::Trending)
            })
            .collect();
        // The first section stands right under the search.
        let layout = Rc::new(Layout::new(
            width,
            search_height() + tiles_h,
            &sizes,
            scroll_h,
        ));
        self.stickers.sections = sections.clone();
        self.stickers.layout = Some(layout.clone());

        // `loadMoreSearch`: the next page when its end is near.
        let seen = -f32::from(self.stickers.scroll.offset().y) + 2. * scroll_h;
        if seen >= layout.height
            && let Some(f) = &mut self.stickers.found
            && f.chosen.is_none()
            && let Some(offset) = f.next.take()
        {
            f.waiting += 1;
            let query = f.query.clone();
            self.ask_stickers(Request::Search { query, offset });
        }

        // The documents of what is seen are given to the painter once.
        let top = -f32::from(self.stickers.scroll.offset().y);
        for (section, place) in sections.iter().zip(&layout.places) {
            let near = place.rows_bottom >= top - scroll_h && place.top <= top + 2. * scroll_h;
            if !near {
                continue;
            }
            let new = match &section.docs {
                Docs::Set(s) => self.stickers.remembered.insert(s.info.id),
                Docs::List(_) => section.kind == Kind::Found,
            };
            if new {
                section
                    .docs
                    .get()
                    .iter()
                    .filter(|d| crate::custom_emoji::info(d.id).is_none())
                    .for_each(crate::custom_emoji::remember);
            }
        }

        let over = match (self.stickers.pressed, self.stickers.over) {
            (Over::None, over) => over,
            (pressed, _) => pressed,
        };
        let scale_factor = window.scale_factor();
        let hover_bg = c(p.window_bg_over);
        let header = Line {
            size: 13.,
            weight: FontWeight::SEMIBOLD,
            color: c(p.emoji_pan_header_fg).into(),
        };
        let trending = Line {
            color: c(p.window_fg).into(),
            ..header
        };
        let subheader = Line {
            weight: FontWeight::NORMAL,
            color: c(p.window_sub_text_fg).into(),
            ..header
        };
        let normal = Line {
            weight: FontWeight::NORMAL,
            color: c(p.window_fg).into(),
            ..header
        };
        let badge = Line {
            size: 10.,
            weight: FontWeight::NORMAL,
            ..header
        };
        let close = tinted_image(Icon::SmallClose, p.small_close_icon_fg, scale_factor);
        let close_over = tinted_image(Icon::SmallClose, p.small_close_icon_fg_over, scale_factor);
        let delete_bg = tinted_image(Icon::EmojiDeleteBg, p.sticker_pan_delete_bg, scale_factor);
        let delete_fg = tinted_image(Icon::EmojiDelete, p.sticker_pan_delete_fg, scale_factor);
        let lock = tinted_image(Icon::PremiumLock, p.premium_button_fg, scale_factor);
        let back_icon = tinted_image(
            Icon::EmojiBack,
            if over == Over::Back {
                p.menu_icon_fg_over
            } else {
                p.menu_icon_fg
            },
            scale_factor,
        );
        let premium_bg = c(p.window_sub_text_fg);
        let add_colors = (
            (c(p.active_button_bg), c(p.active_button_bg_over)),
            c(p.active_button_fg),
            (c(p.light_button_bg_over), c(p.active_button_bg)),
        );
        let (shimmer_bg, shimmer_fg): (gpui::Rgba, gpui::Rgba) =
            (c(p.window_bg_ripple), c(p.window_bg_over));
        let origin = self.stickers.origin.clone();
        let installed_ids: HashSet<i64> = (self.stickers.installed.iter()).map(|s| s.id).collect();
        let tiles: Vec<(i64, i64, String)> = (self.stickers.found.iter())
            .flat_map(|f| &f.tiles)
            .map(|s| (s.info.id, icon_of(s), s.info.title.clone()))
            .collect();
        if let Some(f) = &mut self.stickers.found {
            // `refreshSearchShortcutsScroll`.
            let n = f.tiles.len() as f32;
            let full = lg(HEADER_LEFT) - lg(MARGIN)
                + n * lg(TILE.0)
                + (n - 1.).max(0.) * lg(TILE_SKIP)
                + lg(MARGIN);
            f.tiles_scroll = f.tiles_scroll.clamp(0., (full - width).max(0.));
        }
        let tiles_scroll = (self.stickers.found.as_ref()).map_or(0., |f| f.tiles_scroll);
        let tiles_top = self.stickers.tiles_top;
        let swap = self.stickers.swap.map_or(1., |at| {
            (at.elapsed().as_secs_f32() * 1000. / SWAP_MS).min(1.)
        });
        if swap < 1. {
            window.request_animation_frame();
        } else {
            self.stickers.swap = None;
        }

        let empty = sections.is_empty() && tiles.is_empty() && self.stickers.found.is_some();
        let loading = (self.stickers.found.as_ref()).is_some_and(|f| f.waiting > 0);
        let painted = layout.clone();
        let list = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                origin.set(bounds.origin);
                let clip = window.content_mask().bounds;
                let (ox, oy) = (bounds.origin.x, bounds.origin.y);
                let seen = |top: f32, bottom: f32| {
                    oy + gpx(top) <= clip.bottom() && oy + gpx(bottom) >= clip.top()
                };
                let title_left = lg(HEADER_LEFT) - lg(MARGIN);
                let hover = |x: f32, y: f32, w: f32, h: f32, window: &mut Window| {
                    window.paint_quad(
                        gpui::fill(
                            Bounds::new(
                                point(ox + gpx(x), oy + gpx(y)),
                                gpui::size(gpx(w), gpx(h)),
                            ),
                            hover_bg,
                        )
                        .corner_radii(Corners::all(px(PAN_RADIUS))),
                    );
                };
                // The found sets (`paintSearchShortcuts`).
                if !tiles.is_empty() && seen(tiles_top, tiles_top + tiles_h) {
                    let mut top = tiles_top;
                    if chosen.is_some() {
                        paint_icon(
                            &back_icon,
                            ox + px(BACK_ICON.0),
                            oy + gpx(top + lg(BACK_ICON.1)),
                            window,
                        );
                        header.paint(
                            "Back to search",
                            point(ox + px(BACK_TEXT.0), oy + gpx(top + lg(BACK_TEXT.1))),
                            f32::from(bounds.size.width) - lg(BACK_TEXT.0) - lg(MARGIN),
                            window,
                            cx,
                        );
                        top += lg(BACK_HEIGHT);
                    }
                    for (k, (id, sticker, title)) in tiles.iter().enumerate() {
                        let x = title_left - tiles_scroll + k as f32 * (lg(TILE.0) + lg(TILE_SKIP));
                        if x > f32::from(bounds.size.width) || x + lg(TILE.0) < 0. {
                            continue;
                        }
                        if chosen == Some(*id) || over == Over::Tile(k) {
                            hover(x, top, lg(TILE.0), lg(TILE.1), window);
                        }
                        let side = (lg(TILE_ICON) * scale::get()).round() as u32;
                        crate::custom_emoji::paint(
                            *sticker,
                            point(
                                ox + gpx(x + (lg(TILE.0) - lg(TILE_ICON)) / 2.),
                                oy + gpx(top + lg(TILE_ICON_TOP)),
                            ),
                            side,
                            gpui::Hsla::default(),
                            window,
                        );
                        let available = lg(TILE.0) - 2. * lg(TILE_TEXT_PADDING);
                        let (title, line) = normal.elide(title, available, window);
                        let w = f32::from(line.width);
                        let left = x + ((lg(TILE.0) - w) / 2.).max(lg(TILE_TEXT_PADDING));
                        normal.paint(
                            &title,
                            point(ox + gpx(left), oy + gpx(top + lg(TILE_TEXT_TOP))),
                            available + 1.,
                            window,
                            cx,
                        );
                    }
                    if chosen.is_none() {
                        header.paint(
                            "Search Result",
                            point(
                                ox + gpx(title_left),
                                oy + gpx(top + lg(TILE.1) + lg(RESULTS_TOP)),
                            ),
                            f32::from(bounds.size.width),
                            window,
                            cx,
                        );
                    }
                }
                let single = painted.single;
                let s = scale::get();
                let side = ((single - 2. * lg(CELL_PADDING)) * s).round() as u32;
                let inside = ((single * s - side as f32) / 2.).floor() / s;
                window.with_element_opacity(Some(swap.max(0.05)), |window| {
                    for (k, (section, place)) in sections.iter().zip(&painted.places).enumerate() {
                        if !seen(place.top, place.rows_bottom) {
                            continue;
                        }
                        let button_over = over == Over::Button(k);
                        match (&section.info, section.kind) {
                            (Some(info), Kind::Trending) => {
                                let installed = installed_ids.contains(&info.id);
                                let r = trending_button(&painted, *place, installed, window);
                                let at = Bounds::new(bounds.origin + r.origin, r.size);
                                let ((bg, bg_over), fg, done) = add_colors;
                                let (bg, fg) = match (installed, button_over) {
                                    (true, _) => done,
                                    (false, true) => (bg_over, fg),
                                    (false, false) => (bg, fg),
                                };
                                window.paint_quad(
                                    gpui::fill(at, bg)
                                        .corner_radii(Corners::all(at.size.height / 2.)),
                                );
                                Line {
                                    color: fg.into(),
                                    ..header
                                }
                                .paint(
                                    if installed { "Added" } else { "Add" },
                                    point(
                                        at.origin.x + px(TRENDING_ADD_PADDING / 2.),
                                        at.origin.y + px(4.),
                                    ),
                                    f32::from(at.size.width),
                                    window,
                                    cx,
                                );
                                let width = f32::from(r.origin.x) - title_left - lg(8.);
                                trending.paint(
                                    &section.title,
                                    point(
                                        ox + gpx(title_left),
                                        oy + gpx(place.top + lg(TRENDING_TITLE_TOP)),
                                    ),
                                    width,
                                    window,
                                    cx,
                                );
                                subheader.paint(
                                    &sticker_count(info.count),
                                    point(
                                        ox + gpx(title_left),
                                        oy + gpx(place.top + lg(TRENDING_COUNT_TOP)),
                                    ),
                                    width,
                                    window,
                                    cx,
                                );
                            }
                            _ if !section.title.is_empty() => {
                                let mut width = painted.right() - title_left;
                                if section.kind == Kind::Set {
                                    let size = lg(REMOVE_SIZE);
                                    let image = if button_over { &close_over } else { &close };
                                    let (w, h) = image.as_ref().map_or((0., 0.), |i| (i.1, i.2));
                                    let left = painted.right() - size;
                                    let top = place.top + ((lg(HEADER) - size) / 2.).floor();
                                    paint_icon(
                                        image,
                                        ox + gpx(left + (size - w) / 2.),
                                        oy + gpx(top + (size - h) / 2.),
                                        window,
                                    );
                                    width -= size;
                                }
                                let own = section.kind == Kind::Set
                                    && section.info.as_ref().is_some_and(|i| i.creator);
                                let badge_h = scale::font(10.).height;
                                let badge_w = f32::from(badge.shape("edit", window).width);
                                if own {
                                    width -= badge_w + lg(BADGE_SKIP) + lg(BADGE_TOP);
                                }
                                let w = header.paint(
                                    &section.title,
                                    point(
                                        ox + gpx(title_left),
                                        oy + gpx(place.top + lg(HEADER_TOP)),
                                    ),
                                    width,
                                    window,
                                    cx,
                                );
                                if own {
                                    let at = point(
                                        ox + gpx(title_left + w + lg(BADGE_SKIP)),
                                        oy + gpx(place.top + lg(BADGE_TOP)),
                                    );
                                    window.paint_quad(
                                        gpui::fill(
                                            Bounds::new(
                                                at,
                                                gpui::size(gpx(badge_w + badge_h), gpx(badge_h)),
                                            ),
                                            header.color.opacity(0.15),
                                        )
                                        .corner_radii(Corners::all(gpx(badge_h / 2.))),
                                    );
                                    badge.paint(
                                        "edit",
                                        point(at.x + gpx(badge_h / 2.), at.y),
                                        badge_w + 1.,
                                        window,
                                        cx,
                                    );
                                }
                            }
                            _ => {}
                        }
                        for (index, doc) in section.docs.get().iter().enumerate().take(place.shown)
                        {
                            let (x, y) = painted.cell(k, index);
                            if !seen(y, y + single) {
                                continue;
                            }
                            let state = match over {
                                Over::Sticker {
                                    section,
                                    index: i,
                                    delete,
                                } if section == k && i == index => Some(delete),
                                _ => None,
                            };
                            if state.is_some() {
                                hover(x, y, single, single, window);
                            }
                            crate::custom_emoji::paint_ex(
                                doc.id,
                                point(ox + gpx(x + inside), oy + gpx(y + inside)),
                                side,
                                gpui::Hsla::default(),
                                crate::custom_emoji::Loading::Shimmer {
                                    left: f32::from(ox),
                                    width: f32::from(bounds.size.width),
                                    bg: shimmer_bg,
                                    fg: shimmer_fg,
                                },
                                window,
                            );
                            if let Some(delete) = state
                                && section.kind == Kind::Favorites
                            {
                                let w = delete_bg.as_ref().map_or(0., |i| i.1);
                                let (left, top) = (ox + gpx(x + single - w), oy + gpx(y));
                                let (bg, fg) = if delete { (0.5, 1.) } else { (0.3, 0.8) };
                                window.with_element_opacity(Some(bg), |window| {
                                    paint_icon(&delete_bg, left, top, window);
                                });
                                window.with_element_opacity(Some(fg), |window| {
                                    paint_icon(&delete_fg, left, top, window);
                                });
                            }
                            if !doc.free {
                                paint_premium_mark(
                                    (ox + gpx(x), oy + gpx(y), single),
                                    &lock,
                                    premium,
                                    premium_bg,
                                    window,
                                );
                            }
                        }
                    }
                });
            },
        )
        .w(gpx(width))
        .h(gpx(layout.height));

        let empty = empty.then(|| {
            let text = if loading {
                "Loading..."
            } else {
                "No stickers found"
            };
            self.render_panel_empty(Icon::StickersEmpty, text, width, layout.height, window)
        });
        let search = self.render_panel_search(PanelTab::Stickers, width, window, cx);
        div()
            .id("stickers-list")
            .relative()
            .w(gpx(width))
            .h(gpx(layout.height))
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, window, cx| {
                this.stickers_mouse_move(e.position, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                    let over = this.stickers_hit(e.position, window);
                    this.stickers.over = over;
                    this.stickers.pressed = over;
                    if let Some((doc, ..)) = this.sticker_at(over) {
                        this.preview_press(doc.id, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e, window, cx| this.stickers_mouse_up(e, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                    this.open_sticker_menu(e.position, window, cx);
                    cx.notify();
                }),
            )
            // The wheel over the tiles moves them when it goes sideways.
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, window, cx| {
                let delta = e.delta.pixel_delta(window.line_height());
                let sideways = delta.x.abs() > delta.y.abs() || e.modifiers.shift;
                let over = matches!(this.stickers.over, Over::Tile(_));
                if sideways
                    && over
                    && let Some(f) = &mut this.stickers.found
                {
                    let d = if delta.x.abs() > delta.y.abs() {
                        delta.x
                    } else {
                        delta.y
                    };
                    f.tiles_scroll -= f32::from(d);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .when(over != Over::None, |d| d.cursor_pointer())
            .child(list)
            .children(search)
            .children(empty)
            .into_any_element()
    }

    /// The mouse left the list.
    pub(super) fn stickers_left(&mut self) -> bool {
        std::mem::take(&mut self.stickers.over) != Over::None
    }

    /// `paintEmptySearchResults`.
    pub(super) fn render_panel_empty(
        &self,
        image: Icon,
        text: &'static str,
        width: f32,
        height: f32,
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let f = scale::font(13.);
        let line = f32::from(f.line_height());
        let (icon_w, icon_h) = tinted_image(image, p.window_sub_text_fg, window.scale_factor())
            .map_or((0., 0.), |i| (i.1, i.2));
        let icon_top = ((height / 3.) - icon_h / 2.).max(line).floor();
        let text_top = (icon_top + icon_h - line).min(height - 2. * line);
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(gpx(width))
            .h(gpx(height))
            .child(
                div()
                    .absolute()
                    .left(gpx(((width - icon_w) / 2.).floor()))
                    .top(gpx(icon_top))
                    .child(icon(image, p.window_sub_text_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(gpx(text_top))
                    .w(gpx(width))
                    .flex()
                    .justify_center()
                    .text_size(f.size)
                    .line_height(f.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(text),
            )
            .into_any_element()
    }

    /// The footer: the settings gear, the clock (favorites and recent ones), the sets.
    pub(super) fn render_stickers_footer(
        &mut self,
        w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let single = lg(ICON_WIDTH);
        let left = lg(ICON_SKIP) + single;
        let footer_h = lg(FOOTER);
        let searching = self.stickers.found.is_some();
        // The icons: the section each shows and its sticker (`None`: the clock).
        let sections = self.stickers.sections.clone();
        let mut items: Vec<(usize, Option<i64>)> = Vec::new();
        if !searching {
            for (k, s) in sections.iter().enumerate() {
                match s.kind {
                    Kind::Favorites | Kind::Recent => {
                        if !items.iter().any(|i| i.1.is_none()) {
                            items.push((k, None));
                        }
                    }
                    Kind::Set | Kind::Trending => {
                        if let Docs::Set(set) = &s.docs {
                            items.push((k, Some(icon_of(set))));
                        }
                    }
                    Kind::Found => {}
                }
            }
        } else {
            let usual = self.stickers.installed.iter().enumerate();
            let sets = &self.stickers.sets;
            if !self.stickers.favorites.is_empty() || !self.stickers.recent.is_empty() {
                items.push((0, None));
            }
            items.extend(usual.filter_map(|(k, i)| Some((k, Some(icon_of(sets.get(&i.id)?))))));
        }
        let top = -f32::from(self.stickers.scroll.offset().y);
        let current = (self.stickers.layout.as_ref()).map_or(0, |l| l.section_at(top));
        let active = (items.iter())
            .rposition(|(section, _)| *section <= current)
            .unwrap_or(0);
        let x_of = |k: usize| k as f32 * single;
        let sel_now = |panel: &StickersPanel| {
            let (from, start) = panel.footer_from;
            let t = (start.elapsed().as_secs_f32() * 1000. / SELECTION_MS).min(1.);
            (from + (x_of(panel.footer) - from) * ease_out_circ(t), t)
        };
        if active != self.stickers.footer {
            let from = sel_now(&self.stickers).0;
            self.stickers.footer = active;
            self.stickers.footer_from = (from, Instant::now());
        }
        let room = w - left;
        let max_scroll = (x_of(items.len()) + lg(ICON_SKIP) - room).max(0.);
        if self.stickers.footer_centered != active {
            let first = self.stickers.footer_centered == usize::MAX;
            self.stickers.footer_centered = active;
            let to = (x_of(active) + single / 2. - room / 2.).clamp(0., max_scroll);
            if first {
                self.stickers.footer_scroll = to;
            } else {
                self.stickers.footer_move = Some((self.stickers.footer_scroll, to, Instant::now()));
            }
        }
        if let Some((from, to, start)) = self.stickers.footer_move {
            let t = (start.elapsed().as_secs_f32() * 1000. / ICON_MOVE_MS).min(1.);
            self.stickers.footer_scroll = from + (to - from) * t;
            if t < 1. {
                window.request_animation_frame();
            } else {
                self.stickers.footer_move = None;
            }
        }
        self.stickers.footer_scroll = self.stickers.footer_scroll.clamp(0., max_scroll);
        let scroll = self.stickers.footer_scroll;
        let (sel_x, sel_t) = sel_now(&self.stickers);
        if sel_t < 1. {
            window.request_animation_frame();
        }
        let area = lg(ICON_AREA);
        let side = crate::emoji::size_large();
        let mut icons = div()
            .id("stickers-footer-icons")
            .absolute()
            .left(gpx(left))
            .top_0()
            .w(gpx(room))
            .h(gpx(footer_h))
            .overflow_hidden();
        if !searching && !items.is_empty() {
            icons = icons.child(
                div()
                    .absolute()
                    .left(gpx(sel_x - scroll + ((single - area) / 2.).floor()))
                    .top(gpx(((footer_h - area) / 2.).floor()))
                    .size(gpx(area))
                    .rounded(px(PAN_RADIUS))
                    .bg(c(p.window_bg_ripple)),
            );
        }
        for (k, (_, sticker)) in items.iter().enumerate() {
            let x = x_of(k) - scroll;
            if x > room || x + single < 0. {
                continue;
            }
            let glyph = match *sticker {
                None => icon(
                    Icon::EmojiRecent,
                    if !searching && k == active {
                        p.emoji_sub_icon_fg_active
                    } else {
                        p.emoji_icon_fg
                    },
                    window,
                )
                .into_any_element(),
                Some(id) => canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let s = side as f32 / scale::get();
                        let at = point(
                            bounds.origin.x + (bounds.size.width - gpx(s)) / 2.,
                            bounds.origin.y + (bounds.size.height - gpx(s)) / 2.,
                        );
                        crate::custom_emoji::paint(id, at, side, gpui::Hsla::default(), window);
                    },
                )
                .size_full()
                .into_any_element(),
            };
            let set =
                (sticker.is_some()).then(|| items[..k].iter().filter(|i| i.1.is_some()).count());
            icons = icons.child(
                div()
                    .id(("stickers-footer", k))
                    .absolute()
                    .left(gpx(x))
                    .top_0()
                    .w(gpx(single))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(glyph)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.reset_panel_search(PanelTab::Stickers, cx);
                        this.stickers.found = None;
                        this.show_sticker_section(set, cx);
                        cx.notify();
                    })),
            );
        }
        let icons = icons.on_scroll_wheel(cx.listener(
            move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                let d = e.delta.pixel_delta(window.line_height());
                let delta = if d.x.abs() > d.y.abs() { d.x } else { d.y };
                let panel = &mut this.stickers;
                panel.footer_move = None;
                panel.footer_scroll =
                    (panel.footer_scroll - f32::from(delta)).clamp(0., max_scroll);
                cx.notify();
            },
        ));
        div()
            .relative()
            .w(gpx(w))
            .h(gpx(footer_h))
            .child(self.render_panel_gear(window, cx))
            .child(icons)
            .into_any_element()
    }

    /// The gear at the footer's left (`paintStickerSettingsIcon`): Settings.
    pub(super) fn render_panel_gear(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        div()
            .id("panel-gear")
            .absolute()
            .left(px(ICON_SKIP))
            .top_0()
            .w(px(ICON_WIDTH))
            .h(px(FOOTER))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(icon(Icon::EmojiSettings, p.emoji_icon_fg, window))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_settings_page(super::layers::Page::Main);
                cx.notify();
            }))
            .into_any_element()
    }

    /// Scrolls to the `n`th set, or to the top.
    fn show_sticker_section(&mut self, set: Option<usize>, cx: &mut Context<Self>) {
        let premium = self.have_premium(cx);
        let sections = self.stickers.build(premium);
        let sizes: Vec<(f32, usize, bool)> = (sections.iter())
            .map(|s| {
                let header = match s.kind {
                    Kind::Trending => lg(TRENDING_HEADER),
                    _ if !s.title.is_empty() => lg(HEADER),
                    _ => lg(PADDING),
                };
                (header, s.docs.get().len(), s.kind == Kind::Trending)
            })
            .collect();
        let width = Self::emoji_list_width(self.emoji_panel.width());
        let layout = Layout::new(width, search_height(), &sizes, 0.);
        let top = set
            .and_then(|n| {
                (sections.iter().enumerate())
                    .filter(|(_, s)| matches!(s.kind, Kind::Set | Kind::Trending))
                    .nth(n)
            })
            .map_or(0., |(k, _)| layout.places[k].top);
        self.stickers.scroll.set_offset(point(gpx(0.), gpx(-top)));
    }

    pub(super) fn sticker_set_info(&self, id: i64) -> Option<SetInfo> {
        self.stickers.info_of(id).cloned()
    }
}

/// What stands for a set: its thumbnail sticker, else the first one.
fn icon_of(set: &StickerSet) -> i64 {
    let first = set.stickers.first().map_or(0, |d| d.id);
    let known = |id: &i64| set.stickers.iter().any(|d| d.id == *id);
    set.info.thumb_document_id.filter(known).unwrap_or(first)
}

/// `featuredAddRect`.
fn trending_button(
    layout: &Layout,
    place: Place,
    installed: bool,
    window: &Window,
) -> Bounds<Pixels> {
    let text = if installed { "Added" } else { "Add" };
    let w = super::text_width(window, text, 13., FontWeight::SEMIBOLD) + lg(TRENDING_ADD_PADDING);
    Bounds::new(
        point(
            gpx(layout.right() - w),
            gpx(place.top + lg(TRENDING_ADD_TOP)),
        ),
        gpui::size(gpx(w), px(TRENDING_ADD_HEIGHT)),
    )
}

/// `StickerPremiumMark`: a star in the corner, a lock without Premium.
pub(super) fn paint_premium_mark(
    (x, y, single): (Pixels, Pixels, f32),
    lock: &Option<(Arc<gpui::RenderImage>, f32, f32, f32)>,
    premium: bool,
    bg: gpui::Rgba,
    window: &mut Window,
) {
    let Some((_, w, h, _)) = lock else { return };
    let radius = lg(3.);
    let at = point(x + gpx(single - w - radius), y + gpx(single - h - radius));
    window.paint_quad(
        gpui::fill(Bounds::new(at, gpui::size(gpx(*w), gpx(*h))), bg)
            .corner_radii(Corners::all(gpx(h / 2.))),
    );
    if premium {
        let star = tinted_image(
            Icon::PremiumStar,
            tdr_theme::Color(0xffff_ffff),
            window.scale_factor(),
        );
        let (sw, sh) = star.as_ref().map_or((0., 0.), |i| (i.1, i.2));
        paint_icon(
            &star,
            at.x + gpx((w - sw) / 2.),
            at.y + gpx((h - sh) / 2.),
            window,
        );
    } else {
        paint_icon(lock, at.x, at.y, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: i64, free: bool) -> EmojiDocument {
        EmojiDocument {
            id,
            access_hash: 0,
            file_reference: Vec::new(),
            dc_id: 0,
            size: 0,
            format: tdr_data::emoji_sets::EmojiFormat::Tgs,
            alt: String::new(),
            set: None,
            text_color: false,
            free,
            sticker: true,
            path: None,
        }
    }

    #[test]
    fn five_in_a_row_and_hits() {
        let layout = Layout::new(330., 40., &[(11., 7, false), (33., 3, false)], 0.);
        assert_eq!(layout.columns, 5);
        let first = layout.places[0];
        assert_eq!(first.rows_bottom, first.rows_top + 2. * layout.single);
        assert_eq!(layout.places[1].top, first.rows_bottom);
        let (x, y) = layout.cell(0, 6);
        assert_eq!(layout.hit(x + 1., y + 1.), Some((0, 6)));
        // No seventh cell in the second row.
        let (x, y) = layout.cell(0, 7);
        assert_eq!(layout.hit(x + 1., y + 1.), None);
        assert_eq!(layout.header_at(layout.places[1].top + 1.), Some(1));
        assert_eq!(layout.section_at(first.rows_bottom + 1.), 1);
    }

    #[test]
    fn premium_stickers_among_the_others() {
        let list = || {
            vec![
                doc(1, false),
                doc(2, true),
                doc(3, true),
                doc(4, true),
                doc(5, false),
            ]
        };
        let limits = Limits {
            premium_by_emoji: 0,
            normal_per_premium: 2,
            ..Default::default()
        };
        let ids = |l: Vec<EmojiDocument>| l.iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(ids(mix_premium(list(), false, &limits)), [2, 3, 4]);
        assert_eq!(ids(mix_premium(list(), true, &limits)), [2, 3, 1, 4, 5]);
    }
}
