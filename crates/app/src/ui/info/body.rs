//! What is in a profile (`Info::Profile::InnerWidget`): the details, what was
//! shared, the actions and a group's members, in tdesktop's order.

use crate::ui::ProfileLayer;
use chrono::{Datelike, Timelike};
use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::gifts::PostsOf;
use tdr_data::profile::{Birthday, BoughtItem};
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::Color;

use super::words::{self, Lines, Run};
use super::{Entry, InfoPage, MediaKind, Place};
use crate::bridge::profile::{ProfileKey, ProfileView, Request};
use crate::icons::{Icon, icon};
use crate::one_line::one_line;
use crate::present::count_text;
use crate::rich_text::{Kind, Link, TextEntity};
use crate::scale::{self, lg, px};
use crate::ui::layers::LayerBox;
use crate::ui::message_text::TextKey;
use crate::ui::settings::CoverLabel;
use crate::ui::{MainView, c};

/// `infoProfileSkip`.
pub(super) const SKIP: f32 = 7.;
/// `boxDividerHeight`.
pub(super) const DIVIDER: f32 = 8.;
/// `infoProfileLabeledPadding`.
const LABELED: [f32; 4] = [23., 9., 20., 7.];
/// `infoProfileButton.padding`; a row is a 20 px line in it.
const ROW_TOP: f32 = 10.;
const ROW_BOTTOM: f32 = 8.;
const ROW_LINE: f32 = 20.;
pub(super) const ROW_LEFT: f32 = 79.;
const MAIN_LEFT: f32 = 23.;
/// `infoSharedMediaButtonIconPosition`, `infoProfileLabeledButtonQr`.
const ICON_AT: (f32, f32) = (20., 3.);
const QR: f32 = 34.;
const QR_INSET: f32 = 15.;
/// `infoLabeled.style.lineHeight`, `infoLabelSkip`.
const DETAIL_LINE: f32 = 19.;
const DETAIL_SKIP: f32 = 2.;
const FONT: f32 = 14.;
const LABEL_FONT: f32 = 13.;
const CHANNEL_PHOTO: f32 = 42.;

/// Keys of the selectable texts (the settings' labels take -1..-9).
pub(in crate::ui) const FIRST_KEY: i32 = -20;
const PHONE: i32 = 0;
const ABOUT: i32 = 1;
const USERNAME: i32 = 2;
const BIRTHDAY: i32 = 3;
const LOCATION: i32 = 4;
const NOTE: i32 = 5;
const LINK: i32 = 6;
const VERIFIED: i32 = 7;
pub(super) const NAME: i32 = 8;
/// `settingsButtonRightSkip`.
const COUNT_RIGHT: f32 = 23.;
/// `defaultBoxDividerLabelPadding`.
const NOTE_PADDING: [f32; 4] = [22., 8., 22., 12.];
/// The first gifts in the row with their count.
const ROW_GIFTS: usize = 3;
const ROW_GIFT_SKIP: f32 = 6.;

pub(super) fn text_key(place: Place, key: ProfileKey, slot: i32) -> TextKey {
    let place = if place == Place::Side { 10 } else { 0 };
    let topic = if key.topic.is_some() { 20 } else { 0 };
    (key.peer, FIRST_KEY - slot - place - topic)
}

fn slot_of(key: i32) -> i32 {
    (FIRST_KEY - key) % 10
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The phone number of a profile among the selectable texts.
pub(in crate::ui) fn is_phone_label(key: i32) -> bool {
    key <= FIRST_KEY && key > FIRST_KEY - 40 && slot_of(key) == PHONE
}

/// `BirthdayText`, `BirthdayValue`: the date with the age, and its label.
fn birthday_text(b: Birthday, today: (i32, u32, u32)) -> (String, &'static str) {
    let month = MONTHS[(b.month as usize).clamp(1, 12) - 1];
    let mut date = format!("{month} {}", b.day);
    if let Some(year) = b.year {
        date.push_str(&format!(", {year}"));
    }
    let years = b.age(today).filter(|a| *a > 0).map(|age| {
        if age == 1 {
            "(1 year old)".to_string()
        } else {
            format!("({age} years old)")
        }
    });
    let is_today = b.is_today(today);
    let text = match (is_today, years) {
        (true, Some(years)) => format!("\u{1f382} {date}\n{years}"),
        (true, None) => format!("\u{1f382} {date}"),
        (false, Some(years)) => format!("{date} {years}"),
        (false, None) => date,
    };
    let label = if is_today {
        "Birthday today"
    } else {
        "Birthday"
    };
    (text, label)
}

/// `OpensInText`.
fn opens_text(minutes: i32) -> String {
    let hours = (minutes + 59) / 60;
    if minutes < 60 {
        format!("opens in {}", count_text(minutes, "minute", "minutes"))
    } else if hours < 24 {
        format!("opens in {}", count_text(hours, "hour", "hours"))
    } else {
        format!("opens in {}", count_text((hours + 23) / 24, "day", "days"))
    }
}

/// `Info::Profile::TopicLink`, without its scheme.
pub(super) fn topic_link(view: &ProfileView) -> Option<String> {
    let topic = view.topic.as_ref()?;
    let base = match view.info.usernames.first() {
        Some(name) => format!("t.me/{name}"),
        None => format!("t.me/c/{}", view.key.peer.id),
    };
    Some(format!("{base}/{}", topic.id))
}

/// Of rows with an icon.
fn rows_height(count: usize) -> f32 {
    count as f32 * (lg(ROW_TOP) + lg(ROW_LINE) + lg(ROW_BOTTOM))
}

impl MainView {
    /// Everything under a profile's header.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn profile_body(
        &self,
        place: Place,
        entry: &Entry,
        key: ProfileKey,
        width: f32,
        viewport: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().w(gpui::px(width)).flex().flex_col();
        let (no_details, no_rows) =
            super::skeleton::missing(self.info.views.get(&key), key.topic.is_some());
        let Some(view) = self.info.views.get(&key) else {
            for (i, block) in (self.profile_skeleton(entry, (true, true), width))
                .into_iter()
                .enumerate()
            {
                body = body
                    .children((i > 0).then(|| self.settings_divider()))
                    .child(block);
            }
            return body;
        };
        let mut blocks: Vec<Div> = Vec::new();
        let skip = || div().flex_none().h(px(SKIP));
        let block = |rows: Vec<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .child(skip())
                .children(rows)
                .child(skip())
        };
        if view.info.unofficial && !view.me {
            blocks.push(self.unofficial_warning(view, width, window));
        }
        if let Some(channel) = self.personal_channel(place, view, width, window, cx) {
            blocks.push(block(vec![channel]));
        }
        let mut details = self.details(place, entry, view, width, window, cx);
        let app = view.bot && view.info.main_app && key.topic.is_none();
        if app {
            details.push(self.open_app_button(place, width, cx));
        }
        // Something of them may be known before the full info.
        let waits = no_details && details.len() < 2;
        if waits {
            blocks.extend(self.profile_skeleton(entry, (true, false), width));
        } else if !details.is_empty() {
            blocks.push(block(details));
        }
        // The text about the verification stands on the divider after them.
        let mut notes: Vec<(usize, AnyElement)> = Vec::new();
        if app {
            let runs = [
                Run::new("By launching this mini app, you agree to the "),
                self.url_link(
                    "Terms of Service for Mini Apps",
                    "https://telegram.org/tos/mini-apps",
                    cx,
                ),
                Run::new("."),
            ];
            notes.push((
                blocks.len(),
                self.note_text("note-app", &runs, width, window),
            ));
        }
        if let Some(note) = self.verified_note(place, view, width, window, cx) {
            notes.push((blocks.len(), note));
        }
        let shared = self.shared_rows(place, view, width, window, cx);
        if no_rows {
            blocks.extend(self.profile_skeleton(entry, (false, true), width));
        } else if !shared.is_empty() {
            blocks.push(block(shared));
        }
        if key.topic.is_none() {
            let manage = self.channel_rows(place, view, width, window, cx);
            if !manage.is_empty() {
                blocks.push(block(manage));
            }
            if let Some((row, note)) = self.affiliate_row(place, view, width, window, cx) {
                blocks.push(block(vec![row]));
                notes.push((blocks.len(), note));
            }
            for (rows, note) in self.action_blocks(place, view, width, window, cx) {
                blocks.push(block(rows));
                notes.extend(note.map(|note| (blocks.len(), note)));
            }
            if view.item.kind == ChatKind::Group
                && let Some(members) =
                    self.members_block(place, entry, key.peer, width, viewport, window, cx)
            {
                blocks.push(members);
            }
        }
        let of = (key.peer, PostsOf::Previews);
        let previews = (self.info.posts.get(&of))
            .is_some_and(|p| p.loaded && !p.list.is_empty() && key.topic.is_none());
        if previews {
            let tabs = self.preview_tab(width, window);
            let list = self.posts_list(place, entry, width, viewport, window, cx);
            blocks.push(div().flex().flex_col().child(tabs).child(list));
        }
        let mut notes = notes.into_iter().peekable();
        for (i, one) in blocks.into_iter().enumerate() {
            let mut noted = false;
            while let Some((_, note)) = notes.next_if(|(at, _)| *at == i) {
                body = body.child(note);
                noted = true;
            }
            if i > 0 && !noted {
                body = body.child(self.settings_divider());
            }
            body = body.child(one);
        }
        body.children(notes.map(|(_, note)| note))
    }

    /// A text on the divider after a block (`AddDividerText`).
    fn note_text(&self, id: &'static str, runs: &[Run], width: f32, window: &Window) -> AnyElement {
        let p = self.palette();
        let lines = Lines {
            size: LABEL_FONT,
            height: 18.,
            room: width - 2. * lg(22.),
            centered: false,
            similar: false,
        };
        div()
            .flex_none()
            .w(gpui::px(width))
            .px(px(22.))
            .pt(px(8.))
            .pb(px(12.))
            .bg(c(p.box_divider_bg))
            .text_color(c(p.window_sub_text_fg))
            .child(words::text(id, runs, lines, window))
            .into_any_element()
    }

    /// `infoOpenApp`.
    fn open_app_button(&self, place: Place, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let id = match place {
            Place::Side => "open-app-side",
            _ => "open-app",
        };
        div()
            .flex_none()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(12.))
            .child(self.pill_button(
                id,
                "Open App",
                (width - 2. * lg(16.), 40., 20.),
                cx,
                |this, _, _| this.open_mini_app(),
            ))
            .into_any_element()
    }

    /// `addStarRef`: what the bot pays for users one brings.
    fn affiliate_row(
        &self,
        place: Place,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        let program = (view.info.star_ref.clone())
            .filter(|p| p.commission > 0 && !crate::app_settings::hide_affiliate())?;
        let p = self.palette();
        let font = scale::font(FONT);
        let percent = program.percent();
        let note = format!(
            "Share a link to {} with your friends and earn {percent} of their spending there.",
            view.item.name
        );
        let row = self.info_row(
            place,
            "affiliate",
            Some(Icon::MenuSharing),
            "Affiliate Program".into(),
            (p.window_bold_fg, ROW_LEFT, FontWeight::NORMAL),
            width,
            window,
            cx,
            move |this, _, cx| this.open_star_ref(program.clone(), cx),
        );
        let row = div()
            .relative()
            .flex_none()
            .child(row)
            .child(
                div()
                    .absolute()
                    .right(px(24.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .text_color(c(p.window_active_text_fg))
                    .child(percent),
            )
            .into_any_element();
        let note = self.note_text("note-affiliate", &[Run::new(note)], width, window);
        Some((row, note))
    }

    /// `AddBotVerifiedNote`: who verified it and why, on a divider.
    fn verified_note(
        &self,
        place: Place,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if crate::app_settings::hide_third_party_verification() || view.key.topic.is_some() {
            return None;
        }
        let (text, entities) = view.verified.as_ref()?;
        let p = self.palette();
        let [l, t, r, b] = NOTE_PADDING;
        let value = self.selectable_rich(
            text_key(place, view.key, VERIFIED),
            text,
            entities,
            (LABEL_FONT, p.window_sub_text_fg, p.window_active_text_fg),
            width - lg(l) - lg(r),
            CoverLabel::Info("Copy Text"),
            window,
            cx,
        );
        Some(
            div()
                .flex_none()
                .w(gpui::px(width))
                .pl(px(l))
                .pt(px(t))
                .pr(px(r))
                .pb(px(b))
                .bg(c(p.box_divider_bg))
                .child(value)
                .into_any_element(),
        )
    }

    /// Replies have no profile but their media: the photos with the other kinds over
    /// them (`InnerWidget::setupOtherTypes`).
    pub(super) fn shared_media_page(&self, page: &InfoPage) -> bool {
        matches!(page, InfoPage::Media(key, MediaKind::Photo)
            if self.chat_item(key.peer).is_some_and(|c| c.is_replies))
    }

    /// How much is over the list of [`Self::shared_media_page`].
    pub(super) fn above_media(&self, page: &InfoPage) -> f32 {
        if !self.shared_media_page(page) {
            return 0.;
        }
        let Some(view) = self.info.views.get(&page.key()) else {
            return 0.;
        };
        let n = &view.counts;
        let kinds = [n.videos, n.files, n.music, n.links, n.voice, n.gifs];
        match kinds.iter().filter(|n| **n > 0).count() {
            0 => 0.,
            rows => rows_height(rows) + 2. * lg(SKIP) + lg(DIVIDER),
        }
    }

    pub(super) fn other_media(
        &self,
        place: Place,
        key: ProfileKey,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = self.info.views.get(&key).map_or(Vec::new(), |view| {
            self.media_buttons(place, view, Some(MediaKind::Photo), width, window, cx)
        });
        let divider = self.palette().box_divider_bg;
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(div().flex().flex_col().py(px(SKIP)).children(rows))
            .child(div().flex_none().h(px(DIVIDER)).bg(c(divider)))
    }

    /// What is kept in Saved Messages and the chats it came from
    /// (`Info::Saved::SublistsWidget`).
    pub(super) fn saved_body(
        &self,
        place: Place,
        key: ProfileKey,
        width: f32,
        (offset, room): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = match self.info.views.get(&key) {
            Some(view) => self.media_buttons(place, view, None, width, window, cx),
            None => Vec::new(),
        };
        let row_h = lg(crate::ui::DIALOG_ROW_HEIGHT);
        let media = !rows.is_empty();
        let above = if media {
            rows_height(rows.len()) + 3. * lg(SKIP) + lg(DIVIDER)
        } else {
            lg(SKIP)
        };
        let list = self.info.sublists.as_deref().unwrap_or_default();
        let shown = |i: usize| {
            let top = above + i as f32 * row_h;
            top + row_h > offset - room && top < offset + 2. * room
        };
        let chats = (list.iter().enumerate())
            .filter(|(i, _)| shown(*i))
            .map(|(i, item)| {
                let row =
                    self.render_dialog_row(item, false, crate::ui::RowUse::Sublist, window, cx);
                div()
                    .absolute()
                    .left_0()
                    .top(gpui::px(i as f32 * row_h))
                    .w(gpui::px(width))
                    .h(gpui::px(row_h))
                    .child(row)
            });
        let divider = self.palette().box_divider_bg;
        div()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .children(media.then(|| div().flex().flex_col().py(px(SKIP)).children(rows)))
            .children(media.then(|| div().flex_none().h(px(DIVIDER)).bg(c(divider))))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .mt(px(SKIP))
                    .w_full()
                    .h(gpui::px(list.len() as f32 * row_h))
                    .children(chats),
            )
    }

    /// `lng_unofficial_security_risk`.
    fn unofficial_warning(&self, view: &ProfileView, width: f32, window: &Window) -> Div {
        let p = self.palette();
        let font = scale::font(LABEL_FONT);
        let name = if view.first_name.is_empty() {
            view.item.name.clone()
        } else {
            view.first_name.clone()
        };
        div()
            .w(gpui::px(width))
            .flex()
            .gap(px(12.))
            .px(px(LABELED[0]))
            .py(px(12.))
            .child(icon(Icon::MenuReport, p.attention_button_fg, window).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w(gpui::px(0.))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(format!(
                        "{name} uses an unofficial Telegram client \u{2014} messages to this \
                         user may be less secure."
                    )),
            )
    }

    /// A selectable value over its label (`CreateTextWithLabel`).
    #[allow(clippy::too_many_arguments)]
    fn detail(
        &self,
        key: TextKey,
        (text, entities): (&str, &[TextEntity]),
        label: AnyElement,
        copy: CoverLabel,
        width: f32,
        button: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let [l, t, r, b] = LABELED;
        let right = match button {
            Some(_) => lg(QR) + lg(QR_INSET),
            None => lg(r),
        };
        let room = width - lg(l) - right;
        let value = self.selectable_rich(
            key,
            text,
            entities,
            (FONT, p.window_fg, p.window_active_text_fg),
            room,
            copy,
            window,
            cx,
        );
        let font = scale::font(LABEL_FONT);
        div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .pl(px(l))
            .pt(px(t))
            .pr(px(r))
            .pb(px(b))
            .flex()
            .flex_col()
            .child(div().w(gpui::px(room)).min_h(px(DETAIL_LINE)).child(value))
            .child(
                div()
                    .mt(px(DETAIL_SKIP))
                    .h(px(DETAIL_LINE))
                    .w(gpui::px(room))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(label),
            )
            .children(button.map(|b| {
                div()
                    .absolute()
                    .right(px(QR_INSET))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(b)
            }))
            .into_any_element()
    }

    fn qr_button(
        &self,
        place: Place,
        peer: PeerKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id = match place {
            Place::Layer => "info-qr",
            Place::Side => "info-side-qr",
        };
        self.icon_button(
            id,
            Icon::MenuQrCode,
            (QR, QR),
            None,
            ((0., 0.), QR),
            (p.window_active_text_fg, p.window_active_text_fg),
            window,
            cx,
            move |this, _, _| this.open_qr(peer),
        )
        .into_any_element()
    }

    /// `DetailsFiller::setupInfo`.
    fn details(
        &self,
        place: Place,
        entry: &Entry,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let key = |slot| text_key(place, view.key, slot);
        let plain = |label: &'static str| div().child(label).into_any_element();
        let mention = |text: &str| {
            vec![TextEntity {
                range: 0..text.len(),
                kind: Kind::Mention,
            }]
        };
        let about = |this: &Self, label, cx: &mut Context<Self>| {
            this.detail(
                key(ABOUT),
                (&view.about.0, &view.about.1),
                plain(label),
                CoverLabel::Info("Copy Text"),
                width,
                None,
                window,
                cx,
            )
        };
        if let Some(link) = topic_link(view) {
            let label = if view.info.usernames.is_empty() {
                "This topic link will only work for group members"
            } else {
                "Invite link"
            };
            let public = !view.info.usernames.is_empty();
            rows.push(self.detail(
                key(LINK),
                (&link, &mention(&link)),
                plain(label),
                CoverLabel::Info("Copy Link"),
                width,
                public.then(|| self.qr_button(place, view.key.peer, window, cx)),
                window,
                cx,
            ));
            return rows;
        }
        let person = matches!(view.item.kind, ChatKind::User | ChatKind::Bot);
        if person {
            if view.deleted {
                return rows;
            }
            let hidden = view.info.usernames.is_empty() && view.about.0.is_empty();
            if !view.bot && (view.phone.is_some() || (hidden && view.info.full)) {
                let text = view.phone.clone().unwrap_or_else(|| "Hidden".into());
                // A number from Fragment is a link to its box.
                let digits: String = text.chars().filter(char::is_ascii_digit).collect();
                let mut link = if self.bought_phone(&digits) {
                    mention(&text)
                } else {
                    Vec::new()
                };
                // Our own may be under a spoiler, as in Settings.
                let hidden = (self.accounts.read(cx).active())
                    .and_then(|s| s.me.as_ref())
                    .is_some_and(|m| m.phone_hidden);
                let copy = if view.me {
                    CoverLabel::Phone { hidden }
                } else {
                    CoverLabel::Info("Copy Phone Number")
                };
                if view.me && hidden {
                    link.push(TextEntity {
                        range: 0..text.len(),
                        kind: Kind::Spoiler,
                    });
                }
                rows.push(self.detail(
                    key(PHONE),
                    (&text, &link),
                    plain("Mobile"),
                    copy,
                    width,
                    None,
                    window,
                    cx,
                ));
            }
            if !view.about.0.is_empty() {
                rows.push(about(
                    self,
                    if view.bot { "Description" } else { "Bio" },
                    cx,
                ));
            }
            if let Some(name) = view.info.usernames.first() {
                let text = format!("@{name}");
                let label = self.usernames_label(place, view, cx);
                rows.push(self.detail(
                    key(USERNAME),
                    (&text, &mention(&text)),
                    label,
                    CoverLabel::Info("Copy Username"),
                    width,
                    Some(self.qr_button(place, view.key.peer, window, cx)),
                    window,
                    cx,
                ));
            }
            if let Some(birthday) = view.info.birthday {
                let now = chrono::Local::now();
                let (text, label) = birthday_text(birthday, (now.year(), now.month(), now.day()));
                rows.push(self.detail(
                    key(BIRTHDAY),
                    (&text, &[]),
                    plain(label),
                    CoverLabel::Info("Copy Text"),
                    width,
                    None,
                    window,
                    cx,
                ));
            }
            rows.extend(self.working_hours(place, entry, view, width, cx));
            if let Some((text, entities)) = view.note.as_ref().filter(|n| !n.0.is_empty()) {
                let label = div()
                    .flex()
                    .justify_between()
                    .child("Notes")
                    .child("only visible to you")
                    .into_any_element();
                rows.push(self.detail(
                    key(NOTE),
                    (text, entities),
                    label,
                    CoverLabel::Info("Copy Text"),
                    width,
                    None,
                    window,
                    cx,
                ));
            }
        } else if let Some(name) = view.info.usernames.first() {
            let link = format!("t.me/{name}");
            let label = if view.info.usernames.len() > 1 {
                self.usernames_label(place, view, cx)
            } else {
                plain("Link")
            };
            rows.push(self.detail(
                key(LINK),
                (&link, &mention(&link)),
                label,
                CoverLabel::Info("Copy Link"),
                width,
                Some(self.qr_button(place, view.key.peer, window, cx)),
                window,
                cx,
            ));
        }
        if let Some(place_at) = &view.info.location
            && !place_at.address.is_empty()
        {
            let text = &place_at.address;
            let link = if place_at.point.is_some() {
                mention(text)
            } else {
                Vec::new()
            };
            rows.push(self.detail(
                key(LOCATION),
                (text, &link),
                plain("Location"),
                CoverLabel::Info("Copy Text"),
                width,
                None,
                window,
                cx,
            ));
        }
        if !person && !view.about.0.is_empty() {
            rows.push(about(self, "Description", cx));
        }
        if person && !view.contact && !view.bot && !view.me && view.info.full {
            let peer = view.key.peer;
            rows.push(self.main_row(
                place,
                "add",
                "ADD TO CONTACTS",
                width,
                cx,
                move |this, _, _| this.add_contact(peer),
            ));
        }
        // "View Channel", "View Group": not when it is the chat beside.
        let opened = place == Place::Side && self.selected == Some(view.key.peer);
        let main = match view.item.kind {
            ChatKind::Channel if !opened => Some("VIEW CHANNEL"),
            ChatKind::Group if !opened && view.item.rights.left => Some("VIEW GROUP"),
            _ => None,
        };
        if let Some(text) = main {
            let peer = view.key.peer;
            rows.push(
                self.main_row(place, "view", text, width, cx, move |this, window, cx| {
                    this.open_from_info(peer, None, window, cx);
                }),
            );
        }
        rows
    }

    /// `Info::Stories::InnerWidget::createProfileTop`: the details, the gifts, the
    /// archive, then the stories on the profile.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn my_profile_body(
        &self,
        place: Place,
        entry: &Entry,
        key: ProfileKey,
        width: f32,
        viewport: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().w(gpui::px(width)).flex().flex_col();
        let Some(view) = self.info.views.get(&key) else {
            let blocks = self.profile_skeleton(entry, (true, false), width);
            return body.children(blocks);
        };
        let p = self.palette();
        let peer = key.peer;
        let details = self.details(place, entry, view, width, window, cx);
        let skip = || div().flex_none().h(px(SKIP));
        body = body.child(skip()).children(details).child(skip());
        let archive = (peer, PostsOf::Archive);
        let archived = self.posts_total(archive);
        let look = (p.window_bold_fg, ROW_LEFT, FontWeight::NORMAL);
        let font = scale::font(FONT);
        let counted = |row: AnyElement, count: i32| {
            div()
                .relative()
                .child(row)
                .child(
                    div()
                        .absolute()
                        .right(px(COUNT_RIGHT))
                        .top(px(ROW_TOP))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.window_active_text_fg))
                        .child(count.to_string()),
                )
                .into_any_element()
        };
        let mut rows = Vec::new();
        if view.info.gifts > 0 {
            let row = self.info_row(
                place,
                "gifts",
                Some(Icon::MenuGiftPremium),
                "Gifts".into(),
                look,
                width,
                window,
                cx,
                move |this, _, cx| this.open_gifts(place, peer, cx),
            );
            rows.push(counted(row, view.info.gifts));
        }
        if archived > 0 {
            let row = self.info_row(
                place,
                "archive",
                Some(Icon::InfoStoriesArchive),
                "Archived Posts".into(),
                look,
                width,
                window,
                cx,
                move |this, _, cx| {
                    this.push_page(place, InfoPage::Posts(peer, PostsOf::Archive), cx);
                },
            );
            rows.push(counted(row, archived));
        }
        if !rows.is_empty() {
            body = body
                .child(self.settings_divider())
                .child(skip())
                .children(rows)
                .child(skip());
        }
        let tabs = self.album_tabs(place, entry, archived > 0, width, window, cx);
        body.child(tabs.unwrap_or_else(|| self.settings_divider().into_any_element()))
            .child(self.posts_list(place, entry, width, viewport, window, cx))
    }

    /// "Username", or "also @b, @c": a click copies the link.
    fn usernames_label(
        &self,
        place: Place,
        view: &ProfileView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let others = view.info.usernames.get(1..).unwrap_or_default();
        if others.is_empty() {
            return div().child("Username").into_any_element();
        }
        let p = self.palette();
        let mut line = div().flex().flex_wrap().child("also\u{a0}");
        for (i, name) in others.iter().enumerate() {
            let link = name.clone();
            let bought = view.info.collectible_names.contains(name);
            let peer = view.key.peer;
            let id: SharedString = format!("info-also-{}-{i}", place == Place::Side).into();
            let over = self.hovered_button(&id);
            let hover = id.clone();
            let comma = if i + 1 < others.len() { ",\u{a0}" } else { "" };
            line = line
                .child(
                    div()
                        .id(id)
                        .text_color(c(p.window_active_text_fg))
                        .cursor_pointer()
                        .when(over, |d| d.underline())
                        .child(format!("@{name}"))
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if *hovered {
                                this.button_hovered = Some(hover.clone());
                            } else if this.button_hovered.as_ref() == Some(&hover) {
                                this.button_hovered = None;
                            }
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.username_clicked(&link, bought, peer, cx);
                        })),
                )
                .child(comma);
        }
        line.into_any_element()
    }

    /// A bought username tells about itself, another one's link is copied.
    fn username_clicked(&mut self, name: &str, bought: bool, of: PeerKey, cx: &mut Context<Self>) {
        if bought {
            self.open_bought(BoughtItem::Username(name.into()), format!("@{name}"), of);
        } else {
            self.copy_link(&format!("https://t.me/{name}"), cx);
        }
    }

    pub(in crate::ui) fn copy_link(&mut self, link: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.to_string()));
        self.show_toast(
            "Link copied to clipboard.",
            Some(crate::toast::ToastIcon::Copy),
        );
        cx.notify();
    }

    /// `CreateWorkingHours`.
    fn working_hours(
        &self,
        place: Place,
        entry: &Entry,
        view: &ProfileView,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let hours = view
            .info
            .hours
            .as_ref()
            .filter(|h| !h.intervals.is_empty())?;
        let p = self.palette();
        let now = chrono::Local::now();
        let ours = view.zone_delta;
        let today = now.weekday().num_days_from_monday() as i32;
        let minute = today * 24 * 60 + (now.hour() * 60 + now.minute()) as i32;
        let opens = hours.opens_in(ours, minute);
        let delta = if entry.hours_theirs { 0 } else { ours };
        // Today where the hours are shown.
        let shown_today = if entry.hours_theirs {
            (minute - ours).rem_euclid(7 * 24 * 60) / (24 * 60)
        } else {
            today
        };
        let (state, color) = if opens == 0 {
            ("Open", p.box_text_fg_good)
        } else {
            ("Closed", p.box_text_fg_error)
        };
        let right = if entry.hours_open || opens == 0 {
            hours.day_text(shown_today, delta)
        } else {
            opens_text(opens)
        };
        let [l, t, r, b] = LABELED;
        let font = scale::font(FONT);
        let small = scale::font(LABEL_FONT);
        let line = |left: String, left_fg: Color, right: String| {
            div()
                .w_full()
                .flex()
                .justify_between()
                .items_start()
                .child(div().text_color(c(left_fg)).child(left))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .text_color(c(p.window_sub_text_fg))
                        .children(right.lines().map(str::to_string).collect::<Vec<_>>()),
                )
        };
        let mut days = div().w_full().flex().flex_col();
        if entry.hours_open {
            const NAMES: [&str; 7] = [
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday",
                "Sunday",
            ];
            for i in 1..7 {
                let day = (shown_today + i) % 7;
                days = days.child(
                    line(
                        NAMES[day as usize].into(),
                        p.window_fg,
                        hours.day_text(day, delta),
                    )
                    .pt(px(6.)),
                );
            }
        }
        let theirs = entry.hours_theirs;
        let switch = (ours != 0).then(|| {
            div()
                .id(SharedString::from(format!(
                    "info-hours-zone-{}",
                    place == Place::Side
                )))
                .px(px(6.))
                .rounded(px(9.))
                .bg(c(p.window_bg_over))
                .text_color(c(p.window_active_text_fg))
                .text_size(scale::font(11.).size)
                .cursor_pointer()
                .child(if theirs { "local time" } else { "my time" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(e) = this.info.stack_mut(place).pages.last_mut() {
                        e.hours_theirs = !e.hours_theirs;
                    }
                    cx.notify();
                }))
        });
        Some(
            div()
                .id(SharedString::from(format!(
                    "info-hours-{}",
                    place == Place::Side
                )))
                .flex_none()
                .w(gpui::px(width))
                .pl(px(l))
                .pt(px(t))
                .pr(px(r))
                .pb(px(b))
                .cursor_pointer()
                .text_size(font.size)
                .line_height(font.line_height())
                .child(line(state.into(), color, right))
                .child(days)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_between()
                        .text_size(small.size)
                        .line_height(small.line_height())
                        .text_color(c(p.window_sub_text_fg))
                        .child("Business hours")
                        .children(switch),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(e) = this.info.stack_mut(place).pages.last_mut() {
                        e.hours_open = !e.hours_open;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// The person's own channel (`setupPersonalChannel`): with its last post, or
    /// only its name.
    fn personal_channel(
        &self,
        place: Place,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let channel = view.personal.as_deref()?;
        let p = self.palette();
        let id: SharedString = format!("info-channel-{}", place == Place::Side).into();
        let font = scale::font(FONT);
        let small = scale::font(LABEL_FONT);
        let peer = channel.peer;
        let post = view
            .personal_post
            .filter(|_| channel.last != Default::default());
        let people = channel.status.trim();
        let label = if people.is_empty() || !people.starts_with(|ch: char| ch.is_ascii_digit()) {
            "Channel".to_string()
        } else {
            format!("Channel \u{2022} {people}")
        };
        let name = |fg: Color| {
            div()
                .flex_1()
                .min_w(gpui::px(0.))
                .text_color(c(fg))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.name_sized(
                    (&channel.name, channel.badge, channel.verification),
                    FONT,
                    false,
                    2.,
                    window,
                ))
        };
        let row = self
            .hovered_row(id, width, None, cx, move |this, window, cx| {
                this.open_from_info(peer, post, window, cx);
            })
            .pl(px(ROW_LEFT))
            .pt(px(LABELED[1]))
            .pr(px(LABELED[2]))
            .pb(px(LABELED[3]));
        let label = div()
            .text_size(small.size)
            .line_height(small.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child(label);
        let line = || {
            div()
                .flex()
                .gap(px(8.))
                .text_size(font.size)
                .line_height(font.line_height())
        };
        if post.is_none() {
            let glyph = div().absolute().left(px(25.)).top(px(12.)).child(icon(
                Icon::MenuChannel,
                p.window_bold_fg,
                window,
            ));
            return Some(
                row.child(glyph)
                    .child(line().child(name(p.window_active_text_fg)))
                    .child(label)
                    .into_any_element(),
            );
        }
        Some(
            row.child(
                div()
                    .absolute()
                    .left(px(((ROW_LEFT - CHANNEL_PHOTO) / 2.).floor() + 5.))
                    .top(px(LABELED[1]))
                    .child(self.chat_userpic(CHANNEL_PHOTO, channel)),
            )
            .child(
                line().child(name(p.window_bold_fg)).child(
                    div()
                        .flex_none()
                        .text_size(small.size)
                        .text_color(c(p.window_sub_text_fg))
                        .child(channel.time.clone()),
                ),
            )
            .child(
                div()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .child(self.render_last_line(
                        &channel.last,
                        p.window_sub_text_fg,
                        p.window_active_text_fg,
                        window,
                    )),
            )
            .child(label)
            .into_any_element(),
        )
    }

    /// A row that lights up under the mouse and ripples (`SettingsButton`).
    pub(in crate::ui) fn hovered_row(
        &self,
        id: SharedString,
        width: f32,
        height: Option<f32>,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        let p = self.palette();
        let over = self.button_hovered.as_ref() == Some(&id);
        let ripple =
            height.and_then(|h| self.ripple_layer(&id, width, h, p.window_bg_ripple, false));
        let (hover_id, press_id) = (id.clone(), id.clone());
        let half = height.unwrap_or(0.) / 2.;
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .when_some(height, |d, h| d.h(gpui::px(h)).overflow_hidden())
            .cursor_pointer()
            .when(over, |d| d.bg(c(p.window_bg_over)))
            .children(ripple)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(hover_id.clone());
                } else if this.button_hovered.as_ref() == Some(&hover_id) {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.press_button(press_id.clone(), (width / 2., half));
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.release_buttons();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.release_buttons();
                on_click(this, window, cx);
                cx.notify();
            }))
    }

    /// `AddActionButton`: an icon (none: `infoProfileButton`'s empty place) and a
    /// text.
    #[allow(clippy::too_many_arguments)]
    fn info_row(
        &self,
        place: Place,
        id: &str,
        glyph: Option<Icon>,
        text: String,
        (fg, left, weight): (Color, f32, FontWeight),
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let id: SharedString = format!("info-row-{}-{id}", place == Place::Side).into();
        let height = lg(ROW_TOP) + lg(ROW_LINE) + lg(ROW_BOTTOM);
        let font = scale::font(FONT);
        // The menu's icons (24 px) stand where the 32 px ones have their middle.
        let glyph = glyph.map(|glyph| {
            let (w, h) = crate::icons::style_size(glyph);
            let shift = |size: f32| ((32. - size) / 2.).max(0.).floor();
            div()
                .absolute()
                .left(px(ICON_AT.0 + shift(w)))
                .top(px(ICON_AT.1 + shift(h)))
                .child(icon(glyph, fg, window))
        });
        self.hovered_row(id, width, Some(height), cx, on_click)
            .children(glyph)
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .right(px(8.))
                    .top(px(ROW_TOP))
                    .h(px(ROW_LINE))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(weight)
                    .text_color(c(fg))
                    .child(one_line(text)),
            )
            .into_any_element()
    }

    /// `AddMainButton`.
    fn main_row(
        &self,
        place: Place,
        id: &str,
        text: &str,
        width: f32,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(FONT);
        let id: SharedString = format!("info-row-{}-{id}", place == Place::Side).into();
        let height = lg(ROW_TOP) + lg(ROW_LINE) + lg(ROW_BOTTOM);
        self.hovered_row(id, width, Some(height), cx, on_click)
            .child(
                div()
                    .absolute()
                    .left(px(MAIN_LEFT))
                    .top(px(ROW_TOP))
                    .h(px(ROW_LINE))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.light_button_fg))
                    .child(text.to_string()),
            )
            .into_any_element()
    }

    /// `AddMediaButton`s: what the chat has.
    fn media_buttons(
        &self,
        place: Place,
        view: &ProfileView,
        without: Option<MediaKind>,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let n = &view.counts;
        let key = view.key;
        let kinds = [
            (
                MediaKind::Photo,
                n.photos,
                Icon::InfoMediaPhoto,
                "photo",
                "photos",
            ),
            (
                MediaKind::Video,
                n.videos,
                Icon::InfoMediaVideo,
                "video",
                "videos",
            ),
            (
                MediaKind::File,
                n.files,
                Icon::InfoMediaFile,
                "file",
                "files",
            ),
            (
                MediaKind::Music,
                n.music,
                Icon::InfoMediaAudio,
                "audio file",
                "audio files",
            ),
            (
                MediaKind::Link,
                n.links,
                Icon::InfoMediaLink,
                "shared link",
                "shared links",
            ),
            (
                MediaKind::Poll,
                n.polls,
                Icon::MenuCreatePoll,
                "poll",
                "polls",
            ),
            (
                MediaKind::Voice,
                n.voice,
                Icon::InfoMediaVoice,
                "voice message",
                "voice messages",
            ),
            (MediaKind::Gif, n.gifs, Icon::InfoMediaGif, "GIF", "GIFs"),
        ];
        let look = (p.window_bold_fg, ROW_LEFT, FontWeight::NORMAL);
        let mut rows = Vec::new();
        for (kind, count, glyph, one, many) in kinds {
            // Among the other kinds tdesktop has no polls.
            let other = without.is_none_or(|own| kind != own && kind != MediaKind::Poll);
            if count <= 0 || !other {
                continue;
            }
            rows.push(self.info_row(
                place,
                one,
                Some(glyph),
                count_text(count, one, many),
                look,
                width,
                window,
                cx,
                move |this, _, cx| this.push_page(place, InfoPage::Media(key, kind), cx),
            ));
        }
        rows
    }

    /// `SetupSharedMedia`: with the groups in common and the similar ones.
    fn shared_rows(
        &self,
        place: Place,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let peer = view.key.peer;
        let look = (p.window_bold_fg, ROW_LEFT, FontWeight::NORMAL);
        let mut rows = Vec::new();
        let posts = self.posts_total((peer, PostsOf::Saved));
        if view.key.topic.is_none() && posts > 0 {
            rows.push(self.info_row(
                place,
                "posts",
                Some(Icon::InfoMediaStories),
                count_text(posts, "post", "posts"),
                look,
                width,
                window,
                cx,
                move |this, _, cx| this.open_posts(place, peer, cx),
            ));
        }
        if view.key.topic.is_none() && view.info.gifts > 0 {
            let text = count_text(view.info.gifts, "gift", "gifts");
            let after = lg(ROW_LEFT)
                + crate::ui::text_width(window, &text, FONT, FontWeight::NORMAL).ceil()
                + lg(ROW_GIFT_SKIP);
            let row = self.info_row(
                place,
                "gifts",
                Some(Icon::MenuGiftPremium),
                text,
                look,
                width,
                window,
                cx,
                move |this, _, cx| this.open_gifts(place, peer, cx),
            );
            // The last ones, as emoji.
            let list = (self.info.gifts).get(&(peer, tdr_data::gifts::GiftsFilter::default()));
            let side = crate::custom_emoji::size_normal() as f32 / scale::get();
            let top = ((lg(ROW_TOP + ROW_LINE + ROW_BOTTOM) - side) / 2.).floor();
            let icons = (list.into_iter())
                .flat_map(|g| g.list.iter().take(ROW_GIFTS))
                .enumerate()
                .map(|(i, gift)| {
                    let left = after + i as f32 * (side + lg(1.));
                    super::gifts::sticker(gift.doc, (left, top), side, true)
                });
            rows.push(
                div()
                    .relative()
                    .child(row)
                    .children(icons)
                    .into_any_element(),
            );
        }
        if view.counts.saved > 0 && view.key.topic.is_none() {
            rows.push(self.info_row(
                place,
                "saved",
                Some(Icon::MenuSaved),
                count_text(view.counts.saved, "saved message", "saved messages"),
                look,
                width,
                window,
                cx,
                move |this, window, cx| this.open_saved_from(peer, window, cx),
            ));
        }
        rows.extend(self.media_buttons(place, view, None, width, window, cx));
        if view.key.topic.is_some() {
            return rows;
        }
        if view.info.common_groups > 0 && !view.me {
            let text = count_text(
                view.info.common_groups,
                "group in common",
                "groups in common",
            );
            rows.push(self.info_row(
                place,
                "common",
                Some(Icon::InfoCommonGroups),
                text,
                look,
                width,
                window,
                cx,
                move |this, _, cx| this.push_page(place, InfoPage::Common(peer), cx),
            ));
        }
        let similar = (self.info.similar.get(&peer))
            .map_or(0, |(list, total)| (*total).max(list.len() as i32));
        if similar > 0 && matches!(view.item.kind, ChatKind::Channel | ChatKind::Bot) {
            let (glyph, one, many) = if view.bot {
                (Icon::MenuBot, "similar bot", "similar bots")
            } else {
                (Icon::MenuChannel, "similar channel", "similar channels")
            };
            rows.push(self.info_row(
                place,
                "similar",
                Some(glyph),
                count_text(similar, one, many),
                look,
                width,
                window,
                cx,
                move |this, _, cx| this.push_page(place, InfoPage::Similar(peer), cx),
            ));
        }
        rows
    }

    /// `SetupChannelMembersAndManage`.
    fn channel_rows(
        &self,
        place: Place,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.palette();
        let peer = view.key.peer;
        let look = (p.window_bold_fg, ROW_LEFT, FontWeight::NORMAL);
        let mut rows = Vec::new();
        if view.item.kind != ChatKind::Channel {
            return rows;
        }
        let members = view.info.members.unwrap_or(0);
        if view.info.view_members && members > 0 {
            rows.push(self.info_row(
                place,
                "subscribers",
                Some(Icon::InfoMembers),
                count_text(members, "subscriber", "subscribers"),
                look,
                width,
                window,
                cx,
                move |this, _, cx| {
                    let page = InfoPage::Members {
                        peer,
                        admins: false,
                    };
                    this.push_page(place, page, cx);
                },
            ));
        }
        if view.info.admins > 0 && (view.item.rights.admin || view.item.rights.creator) {
            rows.push(self.info_row(
                place,
                "admins",
                Some(Icon::MenuManage),
                count_text(view.info.admins, "administrator", "administrators"),
                look,
                width,
                window,
                cx,
                move |this, _, cx| {
                    this.push_page(place, InfoPage::Members { peer, admins: true }, cx);
                },
            ));
        }
        rows
    }

    /// `ActionsFiller`: blocks of actions.
    fn action_blocks(
        &self,
        place: Place,
        view: &ProfileView,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<(Vec<AnyElement>, Option<AnyElement>)> {
        let p = self.palette();
        let peer = view.key.peer;
        let look = (p.window_bold_fg, ROW_LEFT, FontWeight::NORMAL);
        let red = (p.attention_button_fg, ROW_LEFT, FontWeight::NORMAL);
        let later = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
            this.show_toast("This is not available yet.", None);
        };
        let mut blocks = Vec::new();
        let mut rows = Vec::new();
        match view.item.kind {
            ChatKind::Group => {}
            ChatKind::Channel => {
                let r = view.item.rights;
                if r.left {
                    rows.push(self.info_row(
                        place,
                        "join",
                        Some(Icon::InfoAddMember),
                        "Join Channel".into(),
                        look,
                        width,
                        window,
                        cx,
                        move |this, _, _| {
                            let _ = this.commands.send(crate::bridge::Command::Join(peer));
                        },
                    ));
                } else {
                    rows.push(self.info_row(
                        place,
                        "leave",
                        Some(Icon::MenuLeave),
                        "Leave channel".into(),
                        red,
                        width,
                        window,
                        cx,
                        move |this, _, _| this.layers.show_layer(LayerBox::Leave(peer)),
                    ));
                }
                if !r.creator {
                    rows.push(self.info_row(
                        place,
                        "report",
                        Some(Icon::InfoReport),
                        "Report".into(),
                        red,
                        width,
                        window,
                        cx,
                        later,
                    ));
                }
            }
            ChatKind::User | ChatKind::Bot if view.deleted => {}
            ChatKind::User => {
                rows.push(self.info_row(
                    place,
                    "share",
                    Some(Icon::MenuShare),
                    "Share this contact".into(),
                    look,
                    width,
                    window,
                    cx,
                    later,
                ));
                if view.contact && !view.me {
                    rows.push(self.info_row(
                        place,
                        "edit",
                        Some(Icon::MenuEdit),
                        "Edit contact".into(),
                        look,
                        width,
                        window,
                        cx,
                        later,
                    ));
                    rows.push(self.info_row(
                        place,
                        "delete",
                        Some(Icon::MenuDelete),
                        "Delete contact".into(),
                        look,
                        width,
                        window,
                        cx,
                        move |this, _, _| this.ask_delete_contact(peer),
                    ));
                }
            }
            ChatKind::Bot => {
                let invite = view.info.invite;
                if !invite.no_groups {
                    // `addInviteToGroupAction`.
                    let (name, able) = match (invite.group_admin, invite.channel_admin) {
                        (true, true) => ("Add to Group or Channel", Some("group or channel")),
                        (false, true) => ("Add to Channel", Some("channel")),
                        (true, false) => ("Add to Group", Some("group")),
                        (false, false) => ("Add to Group", None),
                    };
                    let note = able.map(|able| {
                        let runs = [Run::new(format!("This bot is able to manage a {able}."))];
                        self.note_text("note-invite", &runs, width, window)
                    });
                    let row = self.info_row(
                        place,
                        "invite",
                        Some(Icon::InfoAddMember),
                        name.into(),
                        look,
                        width,
                        window,
                        cx,
                        later,
                    );
                    blocks.push((vec![row], note));
                }
                for (shown, name, glyph) in [
                    (view.info.help, "Bot Help", Icon::MenuInfo),
                    (view.info.settings, "Bot Settings", Icon::MenuManage),
                ] {
                    if !shown {
                        continue;
                    }
                    let command = if name == "Bot Help" {
                        "/help"
                    } else {
                        "/settings"
                    };
                    rows.push(self.info_row(
                        place,
                        name,
                        Some(glyph),
                        name.into(),
                        look,
                        width,
                        window,
                        cx,
                        move |this, window, cx| {
                            this.open_from_info(peer, None, window, cx);
                            this.send_command_text(peer, command.into(), None);
                        },
                    ));
                }
                let policy = view
                    .info
                    .privacy_policy
                    .clone()
                    .unwrap_or_else(|| "https://telegram.org/privacy-tpa".into());
                rows.push(self.info_row(
                    place,
                    "policy",
                    Some(Icon::Menu2svOff),
                    "Bot Privacy Policy".into(),
                    look,
                    width,
                    window,
                    cx,
                    move |this, window, cx| this.open_hidden_url(&policy, window, cx),
                ));
                // `infoBlockButtonSkip`.
                rows.push(div().flex_none().h(px(8.)).into_any_element());
                rows.push(self.info_row(
                    place,
                    "report",
                    Some(Icon::InfoReport),
                    "Report".into(),
                    red,
                    width,
                    window,
                    cx,
                    later,
                ));
            }
        }
        let people = matches!(view.item.kind, ChatKind::User | ChatKind::Bot);
        if people && !view.deleted && !view.me {
            let on = !view.info.blocked;
            let text = match (view.bot, on) {
                (false, true) => "Block user",
                (false, false) => "Unblock user",
                (true, true) => "Stop and block bot",
                (true, false) => "Restart bot",
            };
            rows.push(self.info_row(
                place,
                "block",
                Some(Icon::InfoBlock),
                text.into(),
                red,
                width,
                window,
                cx,
                move |this, window, cx| this.ask_block(peer, on, window, cx),
            ));
        }
        if !rows.is_empty() {
            blocks.push((rows, None));
        }
        blocks
    }

    // ----- What the actions do -----

    pub(in crate::ui) fn add_contact(&mut self, peer: PeerKey) {
        let Some(view) = self.info.views.get(&ProfileKey::of(peer)) else {
            return;
        };
        let request = Request::AddContact {
            peer,
            first: view.first_name.clone(),
            last: view.last_name.clone(),
            share_phone: false,
        };
        self.send_profile(request);
    }

    pub(in crate::ui) fn ask_delete_contact(&mut self, peer: PeerKey) {
        self.info.asked = Some(peer);
        self.layers
            .show_layer(LayerBox::Profile(ProfileLayer::DeleteContact));
    }

    /// `Window::PeerMenuBlockUserBox`; bots and unblocking don't ask.
    pub(in crate::ui) fn ask_block(
        &mut self,
        peer: PeerKey,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bot = (self.info.views.get(&ProfileKey::of(peer))).is_some_and(|v| v.bot);
        if on && !bot {
            self.info.asked = Some(peer);
            self.layers
                .show_layer(LayerBox::Profile(ProfileLayer::Block));
            return;
        }
        self.send_profile(Request::Block { peer, on });
        if bot && !on {
            // `RestartBot`: unblocked, it is started again.
            self.open_from_info(peer, None, window, cx);
            self.send_command_text(peer, "/start".into(), None);
        }
    }

    pub(in crate::ui) fn linked_from_menu(
        &mut self,
        peer: PeerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let linked = (self.info.views.get(&ProfileKey::of(peer)))
            .and_then(|v| v.linked.as_ref())
            .map(|l| l.peer);
        if let Some(linked) = linked {
            self.open_from_info(linked, None, window, cx);
        }
    }

    pub(in crate::ui) fn render_info_question(
        &self,
        block: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = (self.info.asked)
            .and_then(|peer| self.info_item(ProfileKey::of(peer)))
            .map(|i| i.name)
            .unwrap_or_default();
        if block {
            return self.question_box(
                format!("Do you want to block {name} from messaging and calling you on Telegram?"),
                ("info-block", "Block", true),
                window,
                cx,
                |this, _, _| {
                    if let Some(peer) = this.info.asked.take() {
                        this.send_profile(Request::Block { peer, on: true });
                    }
                    this.layers.hide_layer();
                },
            );
        }
        self.question_box(
            format!("Are you sure you want to delete {name} from your contact list?"),
            ("info-delete-contact", "Delete", true),
            window,
            cx,
            |this, _, _| {
                if let Some(peer) = this.info.asked.take() {
                    this.send_profile(Request::DeleteContact(peer));
                }
                this.layers.hide_layer();
            },
        )
    }

    /// A click on a link in a profile's texts. `false`: like in a message.
    pub(in crate::ui) fn info_link(
        &mut self,
        key: TextKey,
        link: &Link,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.1 > FIRST_KEY {
            return false;
        }
        let view = self
            .info
            .views
            .values()
            .find(|v| v.key.peer == key.0)
            .cloned();
        match (slot_of(key.1), link) {
            (USERNAME, Link::Mention(name)) => {
                let bought = view.is_some_and(|v| v.info.collectible_names.contains(name));
                self.username_clicked(name, bought, key.0, cx);
            }
            (PHONE, _) => {
                if let Some(phone) = view.and_then(|v| v.phone) {
                    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
                    self.open_bought(BoughtItem::Phone(digits), phone, key.0);
                }
            }
            (LINK, _) => {
                let topic = (FIRST_KEY - key.1) >= 20;
                let view = self
                    .info
                    .views
                    .values()
                    .find(|v| v.key.peer == key.0 && v.key.topic.is_some() == topic);
                if let Some(v) = view {
                    let base = match v.info.usernames.first() {
                        Some(name) => name.clone(),
                        None => format!("c/{}", key.0.id),
                    };
                    let link = match v.key.topic {
                        Some(id) => format!("https://t.me/{base}/{id}"),
                        None => format!("https://t.me/{base}"),
                    };
                    self.copy_link(&link, cx);
                }
            }
            (LOCATION, _) => {
                if let Some((lat, long)) = view.and_then(|v| v.info.location.and_then(|l| l.point))
                {
                    cx.open_url(&format!(
                        "https://maps.google.com/maps?q={lat},{long}&ll={lat},{long}&z=16"
                    ));
                }
            }
            (_, Link::BotCommand(command)) => {
                self.open_from_info(key.0, None, window, cx);
                self.send_command_text(key.0, command.clone(), None);
            }
            (_, Link::Email(email)) => cx.open_url(&format!("mailto:{email}")),
            _ => return false,
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn birthdays_are_said() {
        let b = |year| Birthday {
            day: 9,
            month: 3,
            year,
        };
        let on = |b, today| birthday_text(b, today).0;
        assert_eq!(on(b(None), (2026, 5, 1)), "Mar 9");
        assert_eq!(
            on(b(Some(2000)), (2026, 5, 1)),
            "Mar 9, 2000 (26 years old)"
        );
        assert_eq!(
            on(b(Some(2000)), (2026, 3, 1)),
            "Mar 9, 2000 (25 years old)"
        );
        assert_eq!(on(b(Some(2025)), (2026, 5, 1)), "Mar 9, 2025 (1 year old)");
        assert_eq!(
            birthday_text(b(Some(2000)), (2026, 3, 9)),
            (
                "\u{1f382} Mar 9, 2000\n(26 years old)".to_string(),
                "Birthday today"
            )
        );
    }

    #[test]
    fn hours_left() {
        assert_eq!(opens_text(1), "opens in 1 minute");
        assert_eq!(opens_text(59), "opens in 59 minutes");
        assert_eq!(opens_text(60), "opens in 1 hour");
        assert_eq!(opens_text(61), "opens in 2 hours");
        assert_eq!(opens_text(24 * 60), "opens in 1 day");
        assert_eq!(opens_text(30 * 60), "opens in 2 days");
    }

    #[test]
    fn texts_have_their_slots() {
        let key = ProfileKey {
            peer: PeerKey::user(1),
            topic: Some(3),
        };
        for place in [Place::Layer, Place::Side] {
            for slot in [PHONE, USERNAME, LINK] {
                assert_eq!(slot_of(text_key(place, key, slot).1), slot);
            }
        }
    }
}
