//! Cards of parts (`MediaGeneric`): giveaways and winners inside bubbles, service
//! messages and greetings on a plate of their own, dice, the box about a giveaway.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, canvas, div,
    prelude::FluentBuilder,
};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::gift_card::once;
use super::info::words::{self, Lines, Run};
use super::layers::LayerBox;
use super::{MainView, c, name_color, text_width, text_width_emoji};
use crate::bridge::card::{Act, Card, CardPeer, GiveawayInfo, MessageCard, Part, Sticker};
use crate::bridge::gift_message::Picture;
use crate::bridge::{Command, MessageItem};
use crate::icons::{Icon, icon, icon_width};
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

const FONT: f32 = 13.;
/// `msgServiceGiftBoxRadius`.
const RADIUS: f32 = 20.;
/// `chatGiveawayPeerSize`, `...Padding`, `...Skip`.
const PEER: f32 = 32.;
const PEER_PADDING: (f32, f32) = (5., 12.);
const PEER_SKIP: f32 = 8.;
/// `chatGiveawayBadgeTop`, `...Padding`, `...Stroke`, the font and the star.
const BADGE_TOP: f32 = 118.;
const BADGE_PADDING: [f32; 4] = [7., 1., 5., 3.];
const BADGE_STROKE: f32 = 2.;
const BADGE_FONT: f32 = 12.;
/// `chatGiveawayPrizesWithPadding`, `...Skip`, `...LineTop`.
const WITH: (f32, f32, f32, f32) = (22., 2., 8., 9.);
/// `historyViewButtonHeight` without `historyViewButtonMargins`.
const BUTTON: f32 = 33.;
const BUTTON_MARGINS: [f32; 4] = [10., 5., 10., 5.];
/// `msgServiceGiftBoxButtonHeight`, the space over it and under it.
const PILL: (f32, f32, f32) = (30., 15., 20.);
/// `storyMentionSize`, its ring.
const STORY: f32 = 80.;
/// `maxAnimatedEmojiSize`.
pub(super) const DICE: f32 = 112.;
/// `kSkipFramesBeforeWinEnding` at 60 frames a second.
const SLOT_WIN_MS: u64 = 1500;

#[derive(Default)]
pub(super) struct Cards {
    /// Dice by their emoji: the stickers of their values.
    dice: HashMap<String, HashMap<i32, i64>>,
    asked: std::cell::RefCell<std::collections::HashSet<String>>,
    /// The usual greetings, and the one shown now.
    hello: Vec<i64>,
    /// The box about a giveaway.
    info: Option<GiveawayInfo>,
    /// "Send a dice to any chat": its emoji and since when it is shown.
    dice_toast: Option<(String, Instant)>,
}

/// A card in a bubble.
#[derive(Clone, Debug)]
pub(super) struct Shown {
    pub card: Arc<MessageCard>,
}

impl Shown {
    fn card(&self) -> Option<&Card> {
        match self.card.as_ref() {
            MessageCard::Parts(card) => Some(card),
            MessageCard::People(_) => None,
        }
    }

    pub(super) fn width(&self) -> f32 {
        self.card().map_or(0., |card| lg(card.width))
    }

    /// Its height when `w` wide.
    pub(super) fn height(&self, w: f32, window: &Window) -> f32 {
        let Some(card) = self.card() else {
            return 0.;
        };
        let parts: f32 = card.parts.iter().map(|p| part_height(p, w, window)).sum();
        let button = card.button.as_ref().map_or(0., |_| {
            lg(BUTTON_MARGINS[1]) + lg(BUTTON) + lg(BUTTON_MARGINS[3])
        });
        parts + button
    }
}

/// The pieces of a text: `**bold**`, `[[a link]]`.
pub(super) fn runs_of(text: &str, link: &dyn Fn(Run) -> Run) -> Vec<Run> {
    let mut out = Vec::new();
    for (i, part) in text.split("**").enumerate() {
        let bold = i % 2 == 1;
        let run = |text: &str| {
            let run = Run::new(text);
            if bold { run.bold() } else { run }
        };
        let mut rest = part;
        while let Some((before, after)) = rest.split_once("[[") {
            let Some((name, after)) = after.split_once("]]") else {
                break;
            };
            if !before.is_empty() {
                out.push(run(before));
            }
            out.push(link(run(name)));
            rest = after;
        }
        if !rest.is_empty() {
            out.push(run(rest));
        }
    }
    out
}

fn lines(room: f32, centered: bool) -> Lines {
    Lines {
        size: FONT,
        height: scale::font(FONT).height * scale_back(),
        room,
        centered,
        similar: false,
    }
}

/// `Lines::height` is a size of a style, a font's height is not.
fn scale_back() -> f32 {
    100. / (lg(100.))
}

fn text_height(text: &str, left: bool, room: f32, window: &Window) -> f32 {
    let lines = lines(room, !left);
    words::count(&runs_of(text, &|r| r), lines, window) as f32 * lg(lines.height)
}

/// How wide a peer's pill is, and its name in it.
fn pill_width(name: &str, room: f32, window: &Window) -> (f32, f32) {
    let around = lg(PEER) + lg(PEER_PADDING.0) + lg(PEER_PADDING.1);
    let own = text_width_emoji(window, name, FONT, FontWeight::SEMIBOLD).ceil() + 1.;
    let own = own.min(room - around);
    (own + around, own)
}

/// How many pills go to each row (`PeerBubbleListPart::layout`).
fn pill_rows(widths: &[f32], room: f32, skip: f32) -> Vec<usize> {
    let mut rows: Vec<usize> = Vec::new();
    let mut used = 0.;
    for w in widths {
        match rows.last_mut() {
            Some(count) if used + skip + w <= room => {
                *count += 1;
                used += skip + w;
            }
            _ => {
                rows.push(1);
                used = *w;
            }
        }
    }
    rows
}

fn pills(peers: &[CardPeer], w: f32, window: &Window) -> (Vec<(f32, f32)>, Vec<usize>) {
    let room = w - 2. * lg(PEER_SKIP);
    let widths: Vec<(f32, f32)> = (peers.iter())
        .map(|p| pill_width(&p.name, room, window))
        .collect();
    let own: Vec<f32> = widths.iter().map(|w| w.0).collect();
    let rows = pill_rows(&own, room, lg(PEER_SKIP));
    (widths, rows)
}

fn part_height(part: &Part, w: f32, window: &Window) -> f32 {
    let line = scale::font(FONT).height;
    match part {
        Part::Sticker { size, pad, .. } => lg(pad[1]) + lg(*size) + lg(pad[3]),
        Part::Photo(_, size) => lg(4.) + lg(*size),
        Part::Lock { .. } => lg(10.) + lg(100.),
        Part::Story(_) => lg(4.) + lg(10.) + lg(STORY),
        Part::Text {
            text, pad, left, ..
        } => {
            let room = w - lg(pad[0]) - lg(pad[2]);
            lg(pad[1]) + text_height(text, *left, room, window) + lg(pad[3])
        }
        Part::With(_) => 2. * lg(WITH.1) + line,
        Part::Peers(peers) => pills(peers, w, window).1.len() as f32 * (lg(PEER) + lg(PEER_SKIP)),
        Part::Table(rows, true) => {
            let _ = rows;
            lg(2.) + line + lg(2.) + line + lg(12.)
        }
        Part::Table(rows, false) => rows.len() as f32 * (line + lg(4.)) + lg(12.),
        Part::Button(..) => lg(PILL.1) + lg(PILL.0) + lg(PILL.2),
    }
}

/// Colors a card is drawn with.
struct Look {
    fg: gpui::Rgba,
    link: gpui::Rgba,
    /// What is behind it: the stroke of a badge.
    bg: gpui::Rgba,
}

fn faded(mut color: gpui::Rgba, opacity: f32) -> gpui::Rgba {
    color.a *= opacity;
    color
}

fn on(color: Color, alpha: f32) -> gpui::Rgba {
    faded(c(color), alpha)
}

impl MainView {
    fn card_sticker(&self, what: &Sticker) -> Option<i64> {
        match what {
            Sticker::Local(name) => crate::local_stickers::id(name),
            Sticker::Months(n) => self.gift_picture(Picture::Months(*n)),
            Sticker::Stars(n) => self.gift_picture(Picture::Stars(*n)),
            Sticker::Hello(Some(id)) => Some(*id),
            Sticker::Hello(None) => {
                if self.cards.hello.is_empty() {
                    if self.cards.asked.borrow_mut().insert("hello".into()) {
                        let _ = self.commands.send(Command::LoadGreetings);
                    }
                    return None;
                }
                let of = self.selected.map_or(0, |k| k.id).unsigned_abs() as usize;
                self.cards.hello.get(of % self.cards.hello.len()).copied()
            }
        }
    }

    pub(super) fn greetings_came(&mut self, list: Vec<i64>) {
        self.cards.hello = list;
    }

    pub(super) fn dice_came(&mut self, emoji: String, list: Vec<(i32, i64)>) {
        self.cards.dice.insert(emoji, list.into_iter().collect());
    }

    pub(super) fn giveaway_info_came(&mut self, info: Option<GiveawayInfo>) {
        match info {
            Some(info) => {
                self.cards.info = Some(info);
                self.layers.show_layer(LayerBox::Giveaway);
            }
            None => self.show_toast("This link is invalid or has expired.", None),
        }
    }

    /// Sends the greeting of an empty chat.
    fn send_greeting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.messages.iter().find_map(|m| {
            let MessageCard::Parts(card) = m.card.as_deref()? else {
                return None;
            };
            (card.parts.iter()).find_map(|part| match part {
                Part::Sticker {
                    what: what @ Sticker::Hello(_),
                    ..
                } => self.card_sticker(what),
                _ => None,
            })
        });
        if let Some(doc) = doc.and_then(crate::bridge::stickers::known_sticker) {
            let item = super::panel_send::PanelItem::Sticker(doc);
            self.send_panel_item(item, Default::default(), window, cx);
        }
    }

    fn act_on(
        &mut self,
        act: &Act,
        key: (PeerKey, i32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            Act::Giveaway => {
                let _ = self.commands.send(Command::GiveawayInfo {
                    peer: key.0,
                    id: key.1,
                });
            }
            Act::Message(peer, id) => self.open_place(*peer, None, Some(*id), window, cx),
            Act::Premium => self.show_premium(),
            Act::Greet => self.send_greeting(window, cx),
            Act::Later(why) => self.show_toast(why, None),
        }
        cx.notify();
    }

    fn clicks(
        &self,
        act: &Act,
        key: (PeerKey, i32),
        view: &WeakEntity<Self>,
    ) -> impl Fn(&mut Window, &mut gpui::App) + Clone + 'static {
        let (view, act) = (view.clone(), act.clone());
        move |window, cx| {
            let act = act.clone();
            let _ = view.update(cx, |this, cx| this.act_on(&act, key, window, cx));
        }
    }

    /// A card inside a bubble.
    pub(super) fn render_shown_card(
        &self,
        shown: &Shown,
        key: (PeerKey, i32),
        (w, h): (f32, f32),
        out: bool,
        window: &Window,
    ) -> AnyElement {
        let Some(card) = shown.card() else {
            return div().into_any_element();
        };
        let (p, view) = (self.palette(), self.me.clone());
        let look = if out {
            Look {
                fg: c(p.history_text_out_fg),
                link: c(p.history_link_out_fg),
                bg: c(p.msg_out_bg),
            }
        } else {
            Look {
                fg: c(p.history_text_in_fg),
                link: c(p.history_link_in_fg),
                bg: c(p.msg_in_bg),
            }
        };
        // `coloredReplyCache` of the chat's color.
        let accent = if out {
            p.msg_out_reply_bar_color
        } else {
            name_color(p, self.chat_item(key.0).map_or(0, |c| c.color))
        };
        let button = card.button.as_ref().map(|(label, act)| {
            let click = self.clicks(act, key, &view);
            div()
                .id(("card-button", key.1 as u32 as usize))
                .cursor_pointer()
                .mt(px(BUTTON_MARGINS[1]))
                .w(gpui::px(w - lg(BUTTON_MARGINS[0]) - lg(BUTTON_MARGINS[2])))
                .h(px(BUTTON))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(on(accent, 0.12))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(accent))
                .child(*label)
                .on_click(move |_, window, cx| click(window, cx))
        });
        self.card_parts(card, key, w, &look, window, &view)
            .h(gpui::px(h))
            .children(button)
            .into_any_element()
    }

    /// A card on its own plate, among service messages.
    pub(super) fn render_service_card(
        &self,
        card: &Card,
        key: (PeerKey, i32),
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> Div {
        let p = self.palette();
        let look = Look {
            fg: c(p.msg_service_fg),
            link: c(p.msg_service_fg),
            bg: c(p.msg_service_bg),
        };
        self.card_parts(card, key, lg(card.width), &look, window, view)
            .flex_none()
            .mt(px(4.))
            .rounded(px(RADIUS))
            .bg(c(p.msg_service_bg))
    }

    fn card_parts(
        &self,
        card: &Card,
        key: (PeerKey, i32),
        w: f32,
        look: &Look,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> Div {
        let font = scale::font(FONT);
        div()
            .relative()
            .w(gpui::px(w))
            .flex()
            .flex_col()
            .items_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(look.fg)
            .children(card.parts.iter().enumerate().map(|(i, part)| {
                div()
                    .flex_none()
                    .w_full()
                    .h(gpui::px(part_height(part, w, window)))
                    .child(self.card_part(part, (key, i), w, look, window, view))
            }))
    }

    fn card_part(
        &self,
        part: &Part,
        (key, i): ((PeerKey, i32), usize),
        w: f32,
        look: &Look,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id = key.1;
        let middle = || div().w_full().flex().justify_center();
        match part {
            Part::Sticker {
                what,
                size,
                pad,
                badge,
                act,
            } => {
                let picture = (self.card_sticker(what)).map(|doc| {
                    let stays = !matches!(what, Sticker::Hello(_));
                    once(doc, lg(*size), id, self.card_started(), stays, 0)
                });
                let click = act.as_ref().map(|act| self.clicks(act, key, view));
                let badge = badge.as_ref().map(|(text, stars)| {
                    let bg = if *stars {
                        p.credits_bg3
                    } else {
                        p.msg_file_in_bg
                    };
                    let [l, t, r, b] = BADGE_PADDING;
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(px(BADGE_TOP - if *size < 140. { 1. } else { 0. }))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .pl(px(l))
                                .pr(px(r + if *stars { 2. } else { 0. }))
                                .pt(px(t))
                                .pb(px(b - 1.))
                                .rounded(px(12.))
                                .border(px(BADGE_STROKE))
                                .border_color(look.bg)
                                .bg(c(bg))
                                .text_size(scale::font(BADGE_FONT).size)
                                .line_height(scale::font(BADGE_FONT).line_height())
                                .font_weight(FontWeight::BOLD)
                                .text_color(c(p.premium_button_fg))
                                .when(*stars, |d| {
                                    d.child(div().mr(px(3.)).child(icon(
                                        Icon::MiniStar,
                                        p.premium_button_fg,
                                        window,
                                    )))
                                })
                                .child(text.clone()),
                        )
                });
                div()
                    .relative()
                    .size_full()
                    .child(
                        middle().pt(px(pad[1].max(0.))).child(
                            div()
                                .id(SharedString::from(format!("card-sticker-{id}-{i}")))
                                .size(px(*size))
                                .when(pad[1] < 0., |d| d.relative().top(px(pad[1])))
                                .children(picture)
                                .when_some(click, |d, click| {
                                    d.cursor_pointer()
                                        .on_click(move |_, window, cx| click(window, cx))
                                }),
                        ),
                    )
                    .children(badge)
                    .into_any_element()
            }
            Part::Photo(photo, size) => middle()
                .pt(px(4.))
                .child(self.round_photo(photo, lg(*size), window))
                .into_any_element(),
            Part::Lock { messages } => middle()
                .pt(px(10.))
                .child(
                    div()
                        .size(px(100.))
                        .rounded(px(50.))
                        .bg(c(p.msg_service_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            if *messages {
                                Icon::ChatMessages
                            } else {
                                Icon::ChatLocked
                            },
                            p.msg_service_fg,
                            window,
                        )),
                )
                .into_any_element(),
            Part::Story(author) => {
                let ring = crate::vector::Segments {
                    from: 0,
                    till: 1,
                    width: lg(3.),
                    colors: super::stories::unread_colors(p),
                };
                middle()
                    .pt(px(14.))
                    .child(
                        div()
                            .relative()
                            .size(px(STORY))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        crate::vector::paint_ring(bounds, 1, &[ring], 1., window);
                                    },
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(4.))
                                    .left(px(4.))
                                    .child(self.userpic(
                                        lg(STORY) - 2. * lg(4.),
                                        author.key,
                                        author.photo,
                                        &author.initials,
                                        author.color,
                                        false,
                                    )),
                            ),
                    )
                    .into_any_element()
            }
            Part::Text {
                text,
                pad,
                left,
                opacity,
                act,
            } => {
                let room = w - lg(pad[0]) - lg(pad[2]);
                let click = act.as_ref().map(|act| self.clicks(act, key, view));
                let link = look.link;
                let runs = runs_of(text, &|run| match &click {
                    Some(click) => run.link(link, click.clone()),
                    None => run,
                });
                div()
                    .pl(px(pad[0]))
                    .pt(px(pad[1]))
                    .text_color(faded(look.fg, *opacity))
                    .child(words::text(
                        format!("card-{id}-{i}"),
                        &runs,
                        lines(room, !left),
                        window,
                    ))
                    .into_any_element()
            }
            Part::With(word) => {
                let line = || {
                    div()
                        .flex_1()
                        .mt(px(WITH.3))
                        .h(px(1.))
                        .bg(faded(look.fg, 0.6))
                };
                div()
                    .px(px(WITH.0))
                    .pt(px(WITH.1))
                    .flex()
                    .child(line())
                    .child(div().flex_none().px(px(WITH.2)).child(*word))
                    .child(line())
                    .into_any_element()
            }
            Part::Peers(peers) => self.card_peers(peers, (id, i), w, window, view),
            Part::Table(rows, beside) => {
                let cell = |name: &str, value: &str| {
                    (
                        div()
                            .flex_none()
                            .text_color(faded(look.fg, 0.7))
                            .child(name.to_string()),
                        div().flex_none().child({
                            // A country's flag is an emoji.
                            let runs = [Run::new(value).bold()];
                            let room = words::natural_width(&runs, FONT, window).ceil() + 1.;
                            let lines = Lines {
                                size: FONT,
                                height: scale::font(FONT).height * 100. / lg(100.),
                                room,
                                centered: false,
                                similar: false,
                            };
                            words::text(format!("card-cell-{id}-{name}"), &runs, lines, window)
                        }),
                    )
                };
                if *beside {
                    return middle()
                        .pt(px(2.))
                        .gap(px(16.))
                        .children(rows.iter().map(|(name, value)| {
                            let (name, value) = cell(name, value);
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(2.))
                                .child(name)
                                .child(value)
                        }))
                        .into_any_element();
                }
                let widest = (rows.iter())
                    .map(|r| text_width(window, &r.0, FONT, FontWeight::NORMAL))
                    .fold(0., f32::max);
                middle()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .children(rows.iter().map(|(name, value)| {
                                let (name, value) = cell(name, value);
                                let name = name.w(gpui::px(widest)).flex().justify_end();
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .h(gpui::px(scale::font(FONT).height + lg(4.)))
                                    .child(name)
                                    .child(value)
                            })),
                    )
                    .into_any_element()
            }
            Part::Button(label, act) => {
                let click = self.clicks(act, key, view);
                middle()
                    .pt(px(PILL.1))
                    .child(
                        div()
                            .id(("card-pill", id as u32 as usize))
                            .cursor_pointer()
                            .child(self.gift_button(
                                id,
                                label,
                                c(p.msg_service_bg),
                                p.msg_service_fg,
                                window,
                            ))
                            .on_click(move |_, window, cx| click(window, cx)),
                    )
                    .into_any_element()
            }
        }
    }

    fn card_peers(
        &self,
        peers: &[CardPeer],
        (id, i): (i32, usize),
        w: f32,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let (widths, rows) = pills(peers, w, window);
        let mut at = 0;
        div()
            .w_full()
            .children(rows.into_iter().map(|count| {
                let from = at;
                at += count;
                let row = (from..from + count).map(|k| {
                    let (peer, (_, name_w)) = (&peers[k], widths[k]);
                    let color = name_color(p, peer.author.color);
                    let (view, key) = (view.clone(), peer.key);
                    div()
                        .id(SharedString::from(format!("card-peer-{id}-{i}-{k}")))
                        .cursor_pointer()
                        .flex_none()
                        .h(px(PEER))
                        .rounded(px(PEER / 2.))
                        .bg(on(color, 0.12))
                        .flex()
                        .items_center()
                        .child(self.userpic(
                            lg(PEER),
                            peer.author.key,
                            peer.author.photo,
                            &peer.author.initials,
                            peer.author.color,
                            false,
                        ))
                        .child(
                            div()
                                .ml(px(PEER_PADDING.0))
                                .mr(px(PEER_PADDING.1))
                                .w(gpui::px(name_w))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(color))
                                .child(one_line(peer.name.clone())),
                        )
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.show_peer(key, window, cx);
                                cx.notify();
                            });
                        })
                });
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .gap(px(PEER_SKIP))
                    .pb(px(PEER_SKIP))
                    .children(row.collect::<Vec<_>>())
            }))
            .into_any_element()
    }

    /// The stickers of a dice's values, asked for once.
    fn dice_sticker(&self, emoji: &str, value: i32) -> Option<i64> {
        let emoji = emoji.trim_end_matches('\u{fe0f}');
        let known = self.cards.dice.get(emoji);
        if known.is_none() && self.cards.asked.borrow_mut().insert(emoji.to_string()) {
            let _ = self.commands.send(Command::LoadDice(emoji.to_string()));
        }
        known.and_then(|k| k.get(&value).copied()).or_else(|| {
            let name = match (emoji, value) {
                ("🎲", 0) => "dice_idle",
                ("🎯", 0) => "dart_idle",
                ("🏀", 0) => "bball_idle",
                ("⚽", 0) => "fball_idle",
                ("🎰", 0) => "slot_back",
                ("🎰", 2) => "slot_pull",
                ("🎰", 8) => "slot_0_idle",
                ("🎰", 14) => "slot_1_idle",
                ("🎰", 20) => "slot_2_idle",
                _ => return None,
            };
            crate::local_stickers::id(name)
        })
    }

    /// `HistoryView::Dice` and `SlotMachine`: the value's animation plays once; a
    /// forwarded one shows its end.
    pub(super) fn render_dice(
        &self,
        emoji: &str,
        value: i32,
        forwarded: bool,
        id: i32,
        side: f32,
    ) -> AnyElement {
        let slot = emoji.trim_end_matches('\u{fe0f}') == "🎰";
        let layers = if slot {
            slot_layers(value)
        } else {
            vec![(value, 0, 0)]
        };
        let known: Option<Vec<(i64, u64)>> = (layers.iter())
            .map(|(index, _, after)| Some((self.dice_sticker(emoji, *index)?, *after)))
            .collect();
        let thrown = emoji.to_string();
        let view = self.me.clone();
        let started = self.card_started();
        if forwarded && known.is_some() {
            // Long ago: only the last frames.
            (started.borrow_mut().entry(id))
                .or_insert_with(|| Instant::now() - std::time::Duration::from_secs(60));
        }
        let pictures: Vec<AnyElement> = match known.filter(|_| value > 0) {
            Some(list) => (list.into_iter())
                .map(|(doc, after)| once(doc, side, id, started.clone(), true, after))
                .collect(),
            // Not thrown yet, or not loaded: it turns.
            None => (layers.iter())
                .filter_map(|(_, idle, _)| self.dice_sticker(emoji, *idle))
                .map(|doc| looped(doc, side))
                .collect(),
        };
        div()
            .id(("dice", id as u32 as usize))
            .relative()
            .size(gpui::px(side))
            .cursor_pointer()
            .children(
                pictures
                    .into_iter()
                    .map(|picture| div().absolute().top_0().left_0().child(picture)),
            )
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.cards.dice_toast = Some((thrown.clone(), Instant::now()));
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// `Api::SendDice`: the server throws it, ours turns until then.
    pub(super) fn send_dice(&mut self, emoji: String, typed: bool) {
        use tdr_data::{media::MediaView, stickers::Outgoing};
        let view = MediaView::Dice {
            emoji: emoji.clone(),
            value: 0,
        };
        let what = Outgoing::Dice { emoji, typed };
        self.send_media(what, view, Default::default());
    }

    /// What a click on a dice says (`MediaDice::makeHandler`, `historyDiceToast`).
    pub(super) fn render_dice_toast(&mut self, window: &mut Window) -> Option<AnyElement> {
        const SHOWN: f32 = 3000.;
        const FADE: f32 = 200.;
        const PADDING: [f32; 4] = [19., 13., 19., 12.];
        let (emoji, since) = self.cards.dice_toast.clone()?;
        let ms = since.elapsed().as_secs_f32() * 1000.;
        let level = (ms / FADE).min((SHOWN + FADE - ms) / FADE).min(1.);
        if level < 0. || (ms > FADE && level == 0.) {
            self.cards.dice_toast = None;
            return None;
        }
        window.request_animation_frame();
        let p = self.palette();
        let text = format!("Send a {emoji} emoji to any chat to try your luck.");
        let mut runs = vec![Run::new(text)];
        let chat = self.selected.and_then(|k| self.chat_item(k));
        if chat.is_some_and(|c| {
            matches!(c.compose, crate::bridge::Compose::Field)
                && (c.rights.send)
                    .of(tdr_data::describe::SendKind::Other)
                    .is_none()
        }) {
            let view = self.me.clone();
            runs[0].text.push(' ');
            runs.push(
                Run::new("Send")
                    .bold()
                    .link(c(p.mediaview_text_link_fg), move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some((emoji, _)) = this.cards.dice_toast.take() {
                                this.send_dice(emoji, false);
                            }
                            cx.notify();
                        });
                    }),
            );
        }
        let [pl, pt, pr, pb] = PADDING.map(lg);
        let area = window.viewport_size();
        let most = f32::from(area.width) - lg(26.) - pl - pr;
        let room = (words::natural_width(&runs, FONT, window).ceil() + 1.)
            .min(lg(640.) - pl - pr)
            .min(most)
            .max(0.);
        let lines = Lines {
            size: FONT,
            height: scale::font(FONT).height * 100. / lg(100.),
            room,
            centered: false,
            similar: false,
        };
        let plate = div()
            .id("dice-toast")
            .occlude()
            .pl(gpui::px(pl))
            .pt(gpui::px(pt))
            .pr(gpui::px(pr))
            .pb(gpui::px(pb))
            .opacity(level)
            .rounded(px(8.))
            .bg(c(p.toast_bg))
            .text_color(c(p.toast_fg))
            .child(words::text("dice-toast-text", &runs, lines, window));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(plate)
                .into_any_element(),
        )
    }

    /// The box about a giveaway (`GiveawayInfoBox`).
    pub(super) fn render_giveaway(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        const WIDTH: f32 = 320.;
        const SIDE: f32 = 24.;
        let p = self.palette();
        let Some(info) = &self.cards.info else {
            return div().into_any_element();
        };
        let title = scale::font(16.);
        let room = lg(WIDTH) - 2. * lg(SIDE);
        let text_lines = |centered: bool, room: f32| Lines {
            size: 14.,
            height: 22.,
            room,
            centered,
            similar: false,
        };
        let plate = |text: &str, fg: gpui::Rgba, bg: gpui::Rgba| {
            let runs = [Run::new(text)];
            div()
                .mt(px(12.))
                .w(gpui::px(room))
                .rounded(px(6.))
                .bg(bg)
                .px(px(10.))
                .py(px(8.))
                .text_color(fg)
                .child(words::text(
                    "giveaway-plate",
                    &runs,
                    text_lines(true, room - 2. * lg(10.)),
                    window,
                ))
        };
        let body = div()
            .px(px(SIDE))
            .pt(px(20.))
            .pb(px(6.))
            .text_color(c(p.box_text_fg))
            .child(
                div()
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(info.title),
            )
            .children(info.plate.as_ref().map(|(text, won)| {
                let fg = if *won {
                    p.window_active_text_fg
                } else {
                    p.window_sub_text_fg
                };
                plate(text, c(fg), c(p.box_divider_bg))
            }))
            .children(info.text.iter().enumerate().map(|(i, text)| {
                div()
                    .mt(px(if i == 0 { 8. } else { 22. }))
                    .child(words::text(
                        format!("giveaway-{i}"),
                        &runs_of(text, &|r| r),
                        text_lines(false, room),
                        window,
                    ))
            }))
            .children(info.cancelled.map(|text| {
                plate(
                    text,
                    c(p.attention_button_fg),
                    c(p.attention_button_bg_over),
                )
                .mb(px(6.))
            }));
        let close = self.box_button(
            "giveaway-close",
            "Close",
            false,
            window,
            cx,
            |this, _, _| {
                this.layers.hide_layer();
            },
        );
        self.box_frame(WIDTH, body, vec![close]).into_any_element()
    }

    /// Of paid media: what it was bought for over its corner, or what it costs over
    /// its middle.
    pub(super) fn paid_over(
        &self,
        stars: i64,
        locked: bool,
        id: i32,
        media: AnyElement,
        (w, h): (f32, f32),
        window: &Window,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(FONT);
        let amount = crate::present::count_decimal(stars.clamp(0, i32::MAX.into()) as i32);
        let tag = |label: &str| {
            let text = format!("{label}\u{a0}");
            div()
                .flex()
                .items_center()
                .bg(c(p.msg_date_img_bg))
                .text_color(c(p.msg_date_img_fg))
                .text_size(font.size)
                .line_height(font.line_height())
                .when(!label.is_empty(), |d| d.child(text))
                .child(icon(Icon::MiniStar, p.credits_bg3, window))
                .child(div().ml(px(3.)).child(amount.clone()))
        };
        let view = self.me.clone();
        let over = if locked {
            let star = icon_width(Icon::MiniStar, window) + lg(3.);
            let text = format!("Unlock for\u{a0}{amount}");
            let own = text_width(window, &text, FONT, FontWeight::SEMIBOLD).ceil();
            let (pill_w, pill_h) = (own + star + 2. * lg(14.), lg(32.));
            div()
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .child(
                    tag("Unlock for")
                        .absolute()
                        .left(gpui::px(((w - pill_w) / 2.).floor()))
                        .top(gpui::px(((h - pill_h) / 2.).floor()))
                        .w(gpui::px(pill_w))
                        .h(gpui::px(pill_h))
                        .justify_center()
                        .rounded(gpui::px(pill_h / 2.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .id(("paid", id as u32 as usize))
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.show_toast("Media can't be unlocked for Stars here yet.", None);
                        cx.notify();
                    });
                })
        } else {
            tag("")
                .absolute()
                .top(px(8.))
                .right(px(8.))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(10.))
                .id(("paid", id as u32 as usize))
        };
        div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .child(media)
            .child(over)
            .into_any_element()
    }
}

/// A sticker that plays again and again.
fn looped(doc: i64, side: f32) -> AnyElement {
    let device = (side * scale::get()).round().max(1.) as u32;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            crate::custom_emoji::paint(doc, bounds.origin, device, gpui::Hsla::default(), window);
        },
    )
    .size(gpui::px(side))
    .flex_none()
    .into_any_element()
}

/// The pictures of a slot machine, one over another: each its place in the set,
/// what turns there before, after how many ms it begins.
fn slot_layers(value: i32) -> Vec<(i32, i32, u64)> {
    const SHIFTS: [i32; 3] = [3, 9, 15];
    const IDLE: i32 = 5;
    let part = |i: i32| ((value - 1) >> (i * 2)) & 3;
    let mut out = vec![(0, 0, 0)];
    for (i, shift) in SHIFTS.into_iter().enumerate() {
        let index = match (value, part(i as i32)) {
            // Three sevens win.
            (64, _) => 0,
            (_, 0) => 2,
            (_, 1) => 3,
            (_, 2) => 4,
            _ => 1,
        };
        out.push((shift + index, shift + IDLE, 0));
    }
    if value > 0 && part(0) == part(1) && part(1) == part(2) {
        out.insert(1, (1, 0, SLOT_WIN_MS));
    }
    out.push((2, 2, 0));
    out
}

/// What the message shows is for the chat's list of messages only.
pub(super) fn shown_of(item: &MessageItem) -> Option<Shown> {
    let card = item.card.clone()?;
    matches!(card.as_ref(), MessageCard::Parts(_)).then_some(Shown { card })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pills_fill_rows() {
        assert_eq!(pill_rows(&[100., 100., 100.], 210., 8.), vec![2, 1]);
        assert_eq!(pill_rows(&[300.], 210., 8.), vec![1]);
        assert!(pill_rows(&[], 210., 8.).is_empty());
    }

    #[test]
    fn a_slot_machine_stops_on_its_value() {
        let wins: Vec<i32> = slot_layers(64).iter().map(|l| l.0).collect();
        assert_eq!(wins, vec![0, 1, 3, 9, 15, 2]);
        // 1: three bars; 2: berries, bar, bar.
        let bars: Vec<i32> = slot_layers(1).iter().map(|l| l.0).collect();
        assert_eq!(bars, vec![0, 1, 5, 11, 17, 2]);
        let mixed: Vec<i32> = slot_layers(2).iter().map(|l| l.0).collect();
        assert_eq!(mixed, vec![0, 6, 11, 17, 2]);
    }

    #[test]
    fn links_and_bold_in_a_text() {
        let runs = runs_of("**2** winners of the [[Giveaway]] won.", &|r| r.bold());
        let text: Vec<(&str, bool)> = runs.iter().map(|r| (r.text.as_str(), r.bold)).collect();
        assert_eq!(
            text,
            vec![
                ("2", true),
                (" winners of the ", false),
                ("Giveaway", true),
                (" won.", false)
            ]
        );
    }
}
