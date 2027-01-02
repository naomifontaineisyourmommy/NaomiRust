//! Affiliate programs of mini apps (`Info::BotStarRef`): the page with all of them
//! ("Earn Stars from Mini Apps"), joining one and the referral link.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, img, prelude::FluentBuilder,
};
use tdr_data::star_ref::{Joined, Program, Sort};
use tdr_data::tdr_storage::PeerKey;

use super::info::words::{self, Lines, Run};
use super::layers::LayerBox;
use super::{MainView, c, text_width};
use crate::bridge::DialogItem;
use crate::bridge::stars::{Answer, Request};
use crate::icons::{self, Icon, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};

const BOX: f32 = 320.;
/// `starrefFooterBox.buttonPadding`.
const BUTTON_PAD: (f32, f32, f32) = (22., 11., 0.);
const FOOTER: f32 = 54.;
const TERMS: &str = "https://telegram.org/tos/mini-apps";
// boostReplaceUserpic, boostReplaceUserpicsSkip, starrefJoinUserpicsPadding.
const PHOTO: f32 = 60.;
const PHOTOS_SKIP: f32 = 42.;
const PHOTOS_PAD: (f32, f32) = (32., 10.);
// starrefLinkThumb*.
const THUMB: f32 = 64.;
const THUMB_ICON: f32 = 48.;
// chatGiveawayPeerSize, chatGiveawayPeerPadding.
const PILL: f32 = 32.;
const PILL_PAD: (f32, f32) = (5., 12.);
/// `kRecipientsMenu`: the menu of who gets the commissions.
const MENU: (f32, f32) = (200., 320.);
const MENU_ROW: f32 = 46.;
// peerListBoxItem.
const ROW: f32 = 56.;
const ROW_PHOTO: (f32, f32, f32) = (16., 7., 42.);
const ROW_TEXT: f32 = 73.;
const TEXT: f32 = 13.;
const LINE: f32 = 18.;

/// A program that is looked at.
struct Open {
    program: Program,
    to: PeerKey,
    joined: Option<Joined>,
    sent: bool,
}

#[derive(Default)]
pub(super) struct StarRefUi {
    list: Vec<Program>,
    next: Option<String>,
    sort: Sort,
    loading: bool,
    loaded: bool,
    joined: Vec<Joined>,
    /// Who the commissions may go to, besides us.
    recipients: Option<Vec<PeerKey>>,
    /// The box of this one opens once its link is asked about.
    waiting: Option<Program>,
    open: Option<Open>,
    choosing: bool,
    revoking: Option<Joined>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StarRefAct {
    Sort(Sort),
    OpenApp(PeerKey),
    CopyLink(String),
    Leave(String),
}

fn sort_name(sort: Sort) -> &'static str {
    match sort {
        Sort::Profitability => "Profitability",
        Sort::Revenue => "Revenue",
        Sort::Date => "Date",
    }
}

fn centered(room: f32) -> Lines {
    Lines {
        size: TEXT,
        height: LINE,
        room,
        centered: true,
        similar: false,
    }
}

impl MainView {
    /// A link among the words of a box.
    pub(super) fn word_link(
        &self,
        text: &str,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Run {
        let view = cx.weak_entity();
        let color = c(self.palette().window_active_text_fg);
        Run::new(text).link(color, move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                on_click(this, window, cx);
                cx.notify();
            });
        })
    }

    pub(super) fn url_link(&self, text: &str, url: &'static str, cx: &mut Context<Self>) -> Run {
        self.word_link(text, cx, move |this, window, cx| {
            this.open_url(url, window, cx)
        })
    }

    fn my_peer(&self, cx: &gpui::App) -> Option<PeerKey> {
        let me = self.accounts.read(cx).active()?.me.as_ref()?;
        Some(me.peer)
    }

    // ----- Asking -----

    /// "Earn Stars from Mini Apps" is opened.
    pub(super) fn programs_opened(&mut self) {
        let ui = &mut self.star_ref;
        ui.sort = Sort::default();
        ui.loading = true;
        ui.loaded = false;
        ui.list.clear();
        ui.next = None;
        self.ask_stars(Request::Programs {
            sort: Sort::default(),
            offset: None,
        });
        self.ask_stars(Request::Joined);
        self.ask_recipients();
    }

    fn ask_recipients(&mut self) {
        if self.star_ref.recipients.is_none() {
            self.ask_stars(Request::Recipients);
        }
    }

    pub(super) fn more_programs(&mut self) {
        let ui = &mut self.star_ref;
        if ui.loading || ui.next.is_none() {
            return;
        }
        ui.loading = true;
        let (sort, offset) = (ui.sort, ui.next.clone());
        self.ask_stars(Request::Programs { sort, offset });
    }

    /// A program of a bot: its link if there is one already, else joining it.
    pub(super) fn open_star_ref(&mut self, program: Program, cx: &mut Context<Self>) {
        let Some(me) = self.my_peer(cx) else { return };
        let bot = program.bot;
        self.star_ref.waiting = Some(program);
        self.ask_recipients();
        self.ask_stars(Request::Link { bot, to: me });
    }

    fn show_link(&mut self, joined: Joined, to: PeerKey) {
        self.star_ref.open = Some(Open {
            program: joined.program.clone(),
            to,
            joined: Some(joined),
            sent: false,
        });
        self.layers
            .show_layer(LayerBox::StarRef(StarRefLayer::Link));
    }

    /// Answers come while `Accounts` is being updated: nothing here may read it.
    pub(super) fn star_ref_answered(&mut self, answer: Answer) {
        let ui = &mut self.star_ref;
        match answer {
            Answer::Programs {
                sort,
                more,
                list,
                next,
            } if sort == ui.sort => {
                if !more {
                    ui.list.clear();
                }
                for program in list {
                    if !ui.list.iter().any(|p| p.bot == program.bot) {
                        ui.list.push(program);
                    }
                }
                ui.next = next;
                ui.loading = false;
                ui.loaded = true;
            }
            Answer::Joined(list) => {
                ui.joined = list.into_iter().filter(|j| !j.revoked).collect();
            }
            Answer::Recipients(list) => {
                list.iter().for_each(|d| self.know_chat(d));
                self.star_ref.recipients = Some(list.iter().map(|d| d.peer).collect());
            }
            Answer::Link(bot, to, joined) => {
                let waited = ui.waiting.take_if(|p| p.bot == bot);
                match (joined, waited) {
                    (Some(joined), Some(_)) => self.show_link(joined, to),
                    (None, Some(program)) => {
                        ui.open = Some(Open {
                            program,
                            to,
                            joined: None,
                            sent: false,
                        });
                        ui.choosing = false;
                        self.layers
                            .show_layer(LayerBox::StarRef(StarRefLayer::Join));
                    }
                    _ => {}
                }
            }
            Answer::Connected(bot, to, Ok(joined)) => {
                let others = ui.recipients.iter().flatten();
                if !others.copied().any(|p| p == to) {
                    ui.joined.retain(|j| j.program.bot != bot);
                    ui.joined.insert(0, joined.clone());
                }
                if self.layers.current() == Some(LayerBox::StarRef(StarRefLayer::Join)) {
                    self.show_link(joined, to);
                }
            }
            Answer::Connected(_, _, Err(error)) => {
                if let Some(open) = &mut ui.open {
                    open.sent = false;
                }
                self.show_toast(&format!("Failed: {error}"), None);
            }
            Answer::Revoked(link, true) => {
                ui.joined.retain(|j| j.link != link);
                self.show_toast("Link removed\nIt will no longer work.", None);
            }
            Answer::Revoked(_, false) => self.show_toast("Please try again later.", None),
            _ => {}
        }
    }

    pub(super) fn star_ref_act(
        &mut self,
        act: StarRefAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            StarRefAct::Sort(sort) => {
                let ui = &mut self.star_ref;
                if ui.sort == sort {
                    return;
                }
                ui.sort = sort;
                ui.loading = true;
                ui.next = None;
                self.ask_stars(Request::Programs { sort, offset: None });
            }
            StarRefAct::OpenApp(bot) => {
                self.layers.hide_all();
                self.open_from_info(bot, None, window, cx);
            }
            StarRefAct::CopyLink(link) => self.copy_link(&link, cx),
            StarRefAct::Leave(link) => {
                let found = self.star_ref.joined.iter().find(|j| j.link == link);
                self.star_ref.revoking = found.cloned();
                self.layers
                    .show_layer(LayerBox::StarRef(StarRefLayer::Revoke));
            }
        }
    }

    // ----- The boxes -----

    /// "Your bot > you" with the badge of Stars (`CreateUserpicsTransfer`).
    fn userpics_transfer(&self, bot: PeerKey, to: PeerKey, window: &Window, cx: &gpui::App) -> Div {
        let p = self.palette();
        let photo =
            |peer| (self.person_item(peer, cx)).map(|item| self.chat_userpic(PHOTO, item.as_ref()));
        let (side, outline) = (24., 2.);
        let device = (lg(side) * window.scale_factor()).round() as u32;
        let gradient =
            icons::gradient_image(device, device, (0., 1.), (1., 0.), &self.button_stops());
        let badge = div()
            .absolute()
            .right(px(-4. - outline))
            .bottom(px(-2. - outline))
            .p(px(outline))
            .rounded_full()
            .bg(c(p.box_bg))
            .child(
                div()
                    .relative()
                    .size(px(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        img(gradient)
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded_full(),
                    )
                    .child(icon(Icon::SmallStar, p.premium_button_fg, window)),
            );
        let skip = div().w(px(PHOTOS_SKIP)).flex().justify_center().child(icon(
            Icon::TransferArrow,
            p.window_sub_text_fg,
            window,
        ));
        div()
            .flex()
            .items_center()
            .justify_center()
            .pt(px(PHOTOS_PAD.0))
            .pb(px(PHOTOS_PAD.1))
            .child(div().size(px(PHOTO)).children(photo(bot)))
            .child(skip)
            .child(
                div()
                    .relative()
                    .size(px(PHOTO))
                    .children(photo(to))
                    .child(badge),
            )
    }

    fn ref_title(&self, text: &'static str) -> Div {
        let font = scale::font(16.);
        div()
            .flex()
            .justify_center()
            .pb(px(12.))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(self.palette().box_title_fg))
            .child(text)
    }

    fn ref_close(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let close = self.icon_button(
            "star-ref-close",
            Icon::BoxButtonClose,
            (48., 48.),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        div().absolute().top_0().right_0().child(close)
    }

    /// The text in the middle of the room under the button.
    fn ref_footer(&self, id: &'static str, runs: &[Run], window: &Window) -> Div {
        div()
            .h(px(FOOTER))
            .flex()
            .items_center()
            .justify_center()
            .text_color(c(self.palette().window_sub_text_fg))
            .child(words::text(
                id,
                runs,
                centered(lg(BOX - 2. * BUTTON_PAD.0)),
                window,
            ))
    }

    /// `MakePeerBubbleButton`.
    fn peer_pill(&self, item: &DialogItem, choose: bool, window: &Window) -> Div {
        let p = self.palette();
        let font = scale::font(TEXT);
        let more = lg(PILL + PILL_PAD.0 + PILL_PAD.1) + if choose { lg(24.) } else { 0. };
        let own = text_width(window, &item.name, TEXT, FontWeight::NORMAL).ceil() + 1.;
        div()
            .h(px(PILL))
            .rounded_full()
            .bg(c(if choose {
                p.light_button_bg_over
            } else {
                p.window_bg_over
            }))
            .flex()
            .items_center()
            .pr(px(PILL_PAD.1))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_fg))
            .child(self.chat_userpic(PILL, item))
            .child(
                div()
                    .ml(px(PILL_PAD.0))
                    .w(gpui::px(own.min(lg(BOX - 48.) - more)))
                    .child(one_line(item.name.clone())),
            )
            .children(choose.then(|| {
                div()
                    .ml(px(PILL_PAD.1))
                    .child(icon(Icon::IntroDropdown, p.light_button_fg, window))
            }))
    }

    /// Who may get the commissions: in the order of their names.
    fn ref_recipients(&self, bot: PeerKey, cx: &gpui::App) -> Vec<PeerKey> {
        let Some(list) = &self.star_ref.recipients else {
            return Vec::new();
        };
        let mut list: Vec<_> = (self.my_peer(cx).into_iter().chain(list.iter().copied()))
            .filter(|p| *p != bot)
            .filter_map(|p| Some((self.person_item(p, cx)?.name.to_lowercase(), p)))
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list.dedup_by_key(|(_, p)| *p);
        list.into_iter().map(|(_, p)| p).collect()
    }

    /// `ChooseRecipient`.
    fn recipients_menu(
        &self,
        list: &[PeerKey],
        chosen: PeerKey,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let (font, small) = (scale::font(TEXT), scale::font(12.));
        let rows = list.iter().enumerate().filter_map(|(i, peer)| {
            use tdr_data::describe::PeerKind;
            let peer = *peer;
            let item = self.person_item(peer, cx)?.into_owned();
            let what = match item.kind {
                PeerKind::Bot => "bot",
                PeerKind::User => "personal account",
                _ => "channel",
            };
            // The one chosen is in a ring.
            let photo = div()
                .absolute()
                .left(px(10.))
                .top(px(7.))
                .size(px(32.))
                .rounded_full()
                .when(peer == chosen, |d| {
                    d.border_2().border_color(c(p.window_bg_active))
                })
                .flex()
                .items_center()
                .justify_center()
                .child(self.chat_userpic(if peer == chosen { 24. } else { 32. }, &item));
            let line = |top: f32, font: scale::Font, fg, text: String| {
                div()
                    .absolute()
                    .left(px(52.))
                    .right(px(8.))
                    .top(px(top))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(fg))
                    .child(one_line(text))
            };
            Some(
                div()
                    .id(("star-ref-to", i))
                    .relative()
                    .flex_none()
                    .h(px(MENU_ROW))
                    .cursor_pointer()
                    .hover(|d| d.bg(c(p.window_bg_over)))
                    .child(photo)
                    .child(line(5., font, p.window_fg, item.name.clone()))
                    .child(line(23., small, p.window_sub_text_fg, what.into()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.star_ref.choosing = false;
                        if let Some(open) = &mut this.star_ref.open {
                            open.to = peer;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    })),
            )
        });
        let menu = div()
            .id("star-ref-menu")
            .occlude()
            .w(px(MENU.0))
            .max_h(px(MENU.1))
            .overflow_y_scroll()
            .py(px(4.))
            .rounded(px(6.))
            .bg(c(p.window_bg))
            .shadow(super::layers::box_shadow())
            .children(rows)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.star_ref.choosing = false;
                cx.notify();
            }));
        gpui::deferred(gpui::anchored().snap_to_window().child(menu))
            .with_priority(2)
            .into_any_element()
    }

    /// `JoinStarRefBox`.
    pub(super) fn render_star_ref_join(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let frame = self.gift_frame(lg(BOX), window);
        let Some(open) = &self.star_ref.open else {
            return frame.into_any_element();
        };
        let (bot, to) = (open.program.bot, open.to);
        let room = lg(BOX - 48.);
        let name = (self.person_item(bot, cx)).map_or_else(String::new, |i| i.name.clone());
        let about = [
            Run::new(name).bold(),
            Run::new(" will share "),
            Run::new(open.program.percent()).bold(),
            Run::new(" of the revenue from each user you refer to it for "),
            Run::new(open.program.lasts()).bold(),
            Run::new("."),
        ];
        let revenue = open.program.daily.filter(|a| !a.is_zero()).map(|daily| {
            let font = scale::font(TEXT);
            let line = |text: &str| {
                div()
                    .whitespace_nowrap()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .child(text.to_string())
            };
            // With a width: else its height is measured as if every part wrapped.
            div()
                .w(gpui::px(room))
                .mt(px(18.))
                .flex()
                .flex_wrap()
                .justify_center()
                .items_center()
                .child(line("App's average daily revenue per user:\u{a0}"))
                .child(self.star_sign(16., window))
                .child(
                    line(&daily.rounded())
                        .ml(px(3.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
        });
        let list = self.ref_recipients(bot, cx);
        let choose = list.len() > 1;
        let pill = self.person_item(to, cx).map(|item| {
            div()
                .id("star-ref-pill")
                .relative()
                .child(self.peer_pill(&item, choose, window))
                .when(choose, |d| {
                    d.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                        this.star_ref.choosing = true;
                        cx.notify();
                    }))
                })
                .children((choose && self.star_ref.choosing).then(|| {
                    div()
                        .absolute()
                        .left_0()
                        .top(px(PILL + 4.))
                        .child(self.recipients_menu(&list, to, cx))
                }))
        });
        let button = self.box_wide_button(
            "star-ref-join",
            "Join Program",
            None,
            (lg(BOX), BUTTON_PAD),
            window,
            cx,
            |this, _, _| {
                let Some(open) = this.star_ref.open.as_mut().filter(|o| !o.sent) else {
                    return;
                };
                open.sent = true;
                let (bot, to) = (open.program.bot, open.to);
                this.ask_stars(Request::Connect { bot, to });
            },
        );
        let terms = [
            Run::new("By joining this program, you agree to the "),
            self.url_link("Terms and Conditions", TERMS, cx),
            Run::new(" of Affiliate Programs."),
        ];
        frame
            .child(self.userpics_transfer(bot, to, window, cx))
            .child(self.ref_title("Affiliate Program"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_color(c(p.window_fg))
                    .child(words::text(
                        "star-ref-about",
                        &about,
                        centered(room),
                        window,
                    ))
                    .children(revenue)
                    .child(
                        words::text(
                            "star-ref-sent",
                            &[Run::new("Commissions will be sent to:")],
                            centered(room),
                            window,
                        )
                        .mt(px(6.))
                        .mb(px(6.)),
                    )
                    .children(pill),
            )
            .child(button)
            .child(self.ref_footer("star-ref-terms", &terms, window))
            .child(self.ref_close(window, cx))
            .into_any_element()
    }

    /// The round icon of a link, with how many opened it (`CreateLinkIcon`).
    fn link_thumb(&self, users: i64, window: &Window) -> Div {
        let p = self.palette();
        let inset = (THUMB - THUMB_ICON) / 2.;
        let sticker = crate::local_stickers::id("starref_link").map(|doc| {
            let started = self.gift_cards.started();
            div()
                .absolute()
                .left(px(inset))
                .top(px(inset))
                .child(super::gift_card::once(
                    doc,
                    lg(THUMB_ICON),
                    i32::MIN + 1,
                    started,
                    true,
                    0,
                ))
        });
        let font = scale::font(10.);
        let count = (users > 0).then(|| {
            div()
                .absolute()
                .left_0()
                .w_full()
                .bottom_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .pl(px(2.))
                        .pr(px(3.))
                        .rounded_full()
                        .border_1()
                        .border_color(c(p.box_bg))
                        .bg(c(p.history_peer2_userpic_bg2))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::BOLD)
                        .text_color(c(p.history_peer_userpic_fg))
                        .child(icon(
                            Icon::MiniSubscribers,
                            p.history_peer_userpic_fg,
                            window,
                        ))
                        .child(crate::present::count_short(
                            users.min(i64::from(i32::MAX)) as i32
                        )),
                )
        });
        div()
            .relative()
            .flex_none()
            .w(px(THUMB))
            .h(px(THUMB + 6.))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(THUMB))
                    .rounded_full()
                    .bg(c(p.window_bg_active)),
            )
            .children(sticker)
            .children(count)
    }

    /// `StarRefLinkBox`.
    pub(super) fn render_star_ref_link(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use tdr_data::describe::PeerKind;
        let p = self.palette();
        let frame = self.gift_frame(lg(BOX), window);
        let open = self.star_ref.open.as_ref();
        let Some((open, joined)) = open.and_then(|o| Some((o, o.joined.as_ref()?))) else {
            return frame.into_any_element();
        };
        let room = lg(BOX - 48.);
        let app =
            (self.person_item(open.program.bot, cx)).map_or_else(String::new, |i| i.name.clone());
        let to = self.person_item(open.to, cx);
        let channel = (to.as_ref()).is_some_and(|i| i.kind == PeerKind::Channel);
        let friends = if channel { "subscribers" } else { "friends" };
        let about = [
            Run::new(format!("Share this link with your {friends} to earn a ")),
            Run::new(joined.program.percent()).bold(),
            Run::new(" commission on their spending in "),
            Run::new(app.clone()).bold(),
            Run::new(" for "),
            Run::new(joined.program.lasts()).bold(),
            Run::new("."),
        ];
        let font = scale::font(TEXT);
        let link = joined.link.clone();
        let shown = link.trim_start_matches("https://").to_string();
        let over = self.hovered_button("star-ref-link");
        let label = div()
            .id("star-ref-link")
            .mt(px(12.))
            .mb(px(6.))
            .w(gpui::px(lg(BOX) - 2. * lg(24.)))
            .h(px(40.))
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .bg(c(if over {
                p.window_bg_ripple
            } else {
                p.window_bg_over
            }))
            .cursor_pointer()
            .text_size(font.size)
            .line_height(font.line_height())
            .child(
                div()
                    .w(gpui::px(
                        (text_width(window, &shown, TEXT, FontWeight::NORMAL).ceil() + 1.)
                            .min(lg(BOX - 72.)),
                    ))
                    .child(one_line(shown)),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.set_button_hover("star-ref-link", *hovered);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.copy_link(&link, cx)));
        let link = joined.link.clone();
        let button = self.box_wide_button(
            "star-ref-copy",
            "Copy Link",
            Some(Icon::LinksCopy),
            (lg(BOX), BUTTON_PAD),
            window,
            cx,
            move |this, _, cx| {
                this.copy_link(&link, cx);
                this.layers.hide_layer();
            },
        );
        let footer = match joined.users {
            0 => format!("No one have opened {app} through this link."),
            1 => format!("1 user have opened {app} through this link."),
            n => format!(
                "{} users have opened {app} through this link.",
                tdr_data::stars::grouped(n)
            ),
        };
        frame
            .child(
                div()
                    .flex()
                    .justify_center()
                    .pt(px(PHOTOS_PAD.0))
                    .pb(px(PHOTOS_PAD.1))
                    .child(self.link_thumb(joined.users, window)),
            )
            .child(self.ref_title("Referral Link"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_color(c(p.window_fg))
                    .child(words::text(
                        "star-ref-about",
                        &about,
                        centered(room),
                        window,
                    ))
                    .child(
                        words::text(
                            "star-ref-sent",
                            &[Run::new("Commissions will be sent to:")],
                            centered(room),
                            window,
                        )
                        .mt(px(18.))
                        .mb(px(6.)),
                    )
                    .children(to.map(|item| self.peer_pill(&item, false, window)))
                    .child(label),
            )
            .child(button)
            .child(self.ref_footer("star-ref-users", &[Run::new(footer)], window))
            .child(self.ref_close(window, cx))
            .into_any_element()
    }

    pub(super) fn render_star_ref_revoke(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let joined = self.star_ref.revoking.as_ref();
        let name = joined
            .and_then(|j| self.person_item(j.program.bot, cx))
            .map_or_else(String::new, |i| i.name.clone());
        let text = [
            Run::new("Are you sure you want to revoke the link of "),
            Run::new(name).bold(),
            Run::new("?"),
        ];
        let lines = Lines {
            size: 14.,
            height: 22.,
            room: lg(BOX - 48.),
            centered: false,
            similar: false,
        };
        let body = div().child(self.box_title("Revoke Link")).child(
            words::text("star-ref-revoke", &text, lines, window)
                .px(px(24.))
                .pb(px(14.))
                .text_color(c(self.palette().box_text_fg)),
        );
        let ok = self.box_button("star-ref-ok", "OK", false, window, cx, |this, _, _| {
            if let Some(joined) = this.star_ref.revoking.take() {
                this.ask_stars(Request::Revoke(joined.link));
            }
            this.layers.hide_layer();
        });
        let cancel = self.box_button("star-ref-no", "Cancel", false, window, cx, |this, _, _| {
            this.layers.hide_layer();
        });
        self.box_frame(BOX, body, vec![ok, cancel])
            .into_any_element()
    }

    // ----- The page -----

    /// The percent in its plate, then how long it lasts.
    fn program_status(&self, program: &Program) -> Div {
        let p = self.palette();
        let (font, small) = (scale::font(TEXT), scale::font(10.));
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child(
                div()
                    .px(px(3.))
                    .rounded(px(3.))
                    .bg(c(p.history_peer2_userpic_bg2))
                    .text_size(small.size)
                    .line_height(small.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.history_peer_userpic_fg))
                    .child(program.percent()),
            )
            .child(program.duration())
    }

    fn program_row(
        &self,
        program: &Program,
        joined: Option<&Joined>,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let bot = program.bot;
        let item = self.person_item(bot, cx)?.into_owned();
        let name = scale::font(14.);
        let kind = if joined.is_some() { "mine" } else { "all" };
        let id = format!("program-{kind}-{}", bot.id).into();
        let badge = joined.map(|_| {
            let sticker = crate::local_stickers::id("starref_link").map(|doc| {
                super::gift_card::once(
                    doc,
                    lg(14.),
                    i32::MIN + 2,
                    self.gift_cards.started(),
                    true,
                    0,
                )
            });
            div()
                .absolute()
                .right_0()
                .bottom_0()
                .size(px(16.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(c(p.history_peer2_userpic_bg2))
                .children(sticker)
        });
        let (own, open) = (joined.cloned(), program.clone());
        let (menu_of, link) = (bot, joined.map(|j| j.link.clone()));
        let _ = window;
        Some(
            self.hovered_row(
                id,
                width,
                Some(lg(ROW)),
                cx,
                move |this, _, cx| match &own {
                    Some(joined) => {
                        if let Some(me) = this.my_peer(cx) {
                            this.show_link(joined.clone(), me);
                        }
                    }
                    None => this.open_star_ref(open.clone(), cx),
                },
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_PHOTO.0))
                    .top(px(ROW_PHOTO.1))
                    .size(px(ROW_PHOTO.2))
                    .child(self.chat_userpic(ROW_PHOTO.2, &item))
                    .children(badge),
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_TEXT))
                    .right(px(16.))
                    .top(px(8.))
                    .text_size(name.size)
                    .line_height(name.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(one_line(item.name.clone())),
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_TEXT))
                    .top(px(29.))
                    .child(self.program_status(program)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let act = MenuAction::StarRef;
                    let mut entries = vec![Entry::action(
                        "Open App",
                        Icon::MenuBot,
                        act(StarRefAct::OpenApp(menu_of)),
                    )];
                    if let Some(link) = &link {
                        entries.push(Entry::action(
                            "Copy Link",
                            Icon::MenuLink,
                            act(StarRefAct::CopyLink(link.clone())),
                        ));
                        entries.push(Entry::attention(
                            "Leave",
                            Icon::MenuLeave,
                            act(StarRefAct::Leave(link.clone())),
                        ));
                    }
                    this.open_popup(PopupMenu::new(entries, true, e.position));
                    cx.notify();
                }),
            )
            .into_any_element(),
        )
    }

    /// `MakeInfoRow`.
    fn program_info(&self, row: (Icon, &str, &'static str), width: f32, window: &Window) -> Div {
        let p = self.palette();
        let (glyph, title, about) = row;
        let font = scale::font(TEXT);
        let lines = Lines {
            size: TEXT,
            height: LINE,
            room: width - lg(59.) - lg(46.),
            centered: false,
            similar: false,
        };
        div()
            .relative()
            .flex_none()
            .pl(px(59.))
            .pt(px(5.))
            .pb(px(6.))
            .child(div().absolute().left(px(16.)).top(px(8.)).child(icon(
                glyph,
                p.window_bold_fg,
                window,
            )))
            .child(
                div()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_fg))
                    .child(title.to_string()),
            )
            .child(
                words::text(title.to_string(), &[Run::new(about)], lines, window)
                    .mt(px(1.))
                    .text_color(c(p.window_sub_text_fg)),
            )
    }

    pub(super) fn subsection(&self, text: &str) -> Div {
        let font = scale::font(14.);
        div()
            .flex_none()
            .px(px(22.))
            .pt(px(7.))
            .pb(px(9.))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(self.palette().window_active_text_fg))
            .child(text.to_string())
    }

    pub(super) fn affiliate_content(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let ui = &self.star_ref;
        let skip = || div().flex_none().h(px(6.));
        let info = [
            (
                Icon::MenuAntispam,
                "Reliable",
                "Receive guaranteed commissions for spending by users you refer.",
            ),
            (
                Icon::MenuTransparent,
                "Transparent",
                "Track your commissions from referred users in real time.",
            ),
            (
                Icon::MenuSimple,
                "Simple",
                "Choose a mini app below, get your referral link, and start earning Stars.",
            ),
        ];
        let mut content = div()
            .flex()
            .flex_col()
            .child(self.cover_room(super::layers::Page::Affiliate, width, window))
            .child(skip())
            .child(skip())
            .children(info.map(|row| self.program_info(row, width, window)))
            .child(skip())
            .child(self.settings_divider());
        if !ui.joined.is_empty() {
            let rows: Vec<_> = (ui.joined.iter())
                .filter_map(|j| self.program_row(&j.program, Some(j), width, window, cx))
                .collect();
            content = content
                .child(skip())
                .child(self.subsection("My Programs"))
                .children(rows)
                .child(skip())
                .child(self.settings_divider());
        }
        if ui.list.is_empty() {
            return content.child(div().h(px(120.)));
        }
        let font = scale::font(TEXT);
        let sort = div()
            .id("programs-sort")
            .absolute()
            .right(px(24.))
            .top(px(7.))
            .flex()
            .cursor_pointer()
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_fg))
            .child("Sort by\u{a0}")
            .child(
                div()
                    .text_color(c(p.window_active_text_fg))
                    .child(sort_name(ui.sort)),
            )
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                let now = this.star_ref.sort;
                let entries = [Sort::Profitability, Sort::Revenue, Sort::Date]
                    .map(|sort| {
                        let act = MenuAction::StarRef(StarRefAct::Sort(sort));
                        Entry::check(sort_name(sort), act, sort == now)
                    })
                    .to_vec();
                this.open_popup(PopupMenu::new(entries, true, e.position()));
                cx.notify();
            }));
        let list: Vec<&Program> = (ui.list.iter())
            .filter(|p| !ui.joined.iter().any(|j| j.program.bot == p.bot))
            .collect();
        let rows = self.virtual_rows(list.len(), lg(ROW), width, window, cx, |i, cx| {
            self.program_row(list[i], None, width, window, cx)
        });
        content
            .child(skip())
            .child(
                div()
                    .relative()
                    .child(self.subsection("Programs"))
                    .child(sort),
            )
            .child(rows)
            .child(skip())
    }
}

/// The boxes of affiliate programs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StarRefLayer {
    /// A program of a mini app, its link and leaving it (`ui/star_ref.rs`).
    Join,
    Link,
    Revoke,
}

impl MainView {
    pub(in crate::ui) fn render_star_ref_layer(
        &self,
        layer: StarRefLayer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            StarRefLayer::Join => self.render_star_ref_join(window, cx),
            StarRefLayer::Link => self.render_star_ref_link(window, cx),
            StarRefLayer::Revoke => self.render_star_ref_revoke(window, cx),
        }
    }
}
