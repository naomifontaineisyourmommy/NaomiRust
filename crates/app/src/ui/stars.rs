//! "My Stars" (`Settings::Credits`): the balance, the subscriptions, the history with
//! a box for every kind of transaction, the packages and the friends to give them to.
//! Nothing is bought here yet.

use std::cell::Cell;
use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, Context, Div, Entity, Focusable, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, img,
};
use tdr_data::describe::PeerKind;
use tdr_data::media::MediaView;
use tdr_data::stars::{Amount, Entry, Flow, Other, Package, Stats, Subscription, grouped};
use tdr_data::tdr_storage::{PeerKey, PeerKind as PeerKindOf};
use tdr_theme::Color;

use super::info::stars_gradient;
use super::info::words::{self, Lines, Run};
use super::layers::{LayerBox, Page};
use super::message_actions::name_matches;
use super::settings::Lead;
use super::{MainView, c, text_width};
use crate::anim::{Simple, ease_out_circ};
use crate::bridge::DialogItem;
use crate::bridge::gift_message::Picture;
use crate::bridge::stars::{Answer, Request};
use crate::icons::{self, Icon, icon};
use crate::one_line::one_line;
use crate::present;
use crate::scale::{self, lg, px};
use crate::text_input::TextInput;

pub(super) const TERMS: &str = "https://telegram.org/tos/stars";
const NOT_YET: &str = "Buying Stars is not supported yet.";
const SKIP: f32 = 6.;
// creditsHistoryEntriesList.item.
const ROW: f32 = 72.;
const ROW_PHOTO: (f32, f32, f32) = (18., 7., 42.);
const ROW_TEXT: f32 = 70.;
const ROW_TEXT_TOP: f32 = 6.;
const ROW_LINE: f32 = 20.;
const ROW_AMOUNT_TOP: f32 = 16.;
const ROW_RIGHT: f32 = 24.;
// defaultTabsSlider.
const TABS_H: f32 = 39.;
const TABS_LABEL: f32 = 7.;
const TABS_BAR: f32 = 3.;
const TABS_MS: f32 = 150.;
/// The boxes of transactions and packages (`giftBox`).
const BOX: f32 = 364.;
const TEXT: f32 = 13.;
const LINE: f32 = 18.;
/// A package's row (`creditsTopupButton`), the height of its Stars.
const PACKAGE: f32 = 39.;
const PACKAGE_STAR: f32 = 19.;
const GIFT_PHOTO: f32 = 64.;
// peerListBoxItem.
const PEER_ROW: f32 = 56.;
const PEER_HEADER: f32 = 32.;
const FRIENDS_H: f32 = 420.;

const FLOWS: [(Flow, &str); 3] = [
    (Flow::All, "All Transactions"),
    (Flow::Incoming, "Incoming"),
    (Flow::Outgoing, "Outgoing"),
];

#[derive(Default)]
struct History {
    list: Vec<Entry>,
    next: Option<String>,
    loading: bool,
    loaded: bool,
}

struct Friends {
    list: Option<(Vec<DialogItem>, Vec<DialogItem>)>,
    search: Entity<TextInput>,
    focus_pending: bool,
}

#[derive(Default)]
pub(super) struct StarsUi {
    pub(super) balance: Option<Amount>,
    /// The balance was asked for.
    asked: Cell<bool>,
    lists: [History; 3],
    flow: usize,
    /// The bar under the tabs: its left and its width.
    bar: Option<[Simple; 2]>,
    subscriptions: Vec<Subscription>,
    subscriptions_next: Option<String>,
    packages: HashMap<Option<PeerKey>, Vec<Package>>,
    package_for: Option<PeerKey>,
    all_packages: bool,
    friends: Option<Friends>,
    /// "See Examples": mini apps to spend Stars in.
    pub(super) examples: Option<Vec<DialogItem>>,
    entry: Option<Entry>,
    subscription: Option<Subscription>,
    pub(super) stats: Option<Box<Stats>>,
    pub(super) stats_failed: bool,
    pub(super) chart: super::star_chart::Chart,
    /// Where the list of the page begins in it.
    list_top: Cell<f32>,
}

fn flow_index(flow: Flow) -> usize {
    FLOWS.iter().position(|(f, _)| *f == flow).unwrap_or(0)
}

/// A cover that folds into the bar (`Premium::TopBar` of `light`).
struct Cover {
    title: &'static str,
    about: &'static str,
    star_top: f32,
    /// Darker than the page.
    dim: bool,
}

fn cover_of(page: Page) -> Cover {
    match page {
        Page::Affiliate => Cover {
            title: "Affiliate Programs",
            about: "Promote mini apps to your subscribers and earn a share of their revenue \
                    in Stars.",
            star_top: 26.,
            dim: true,
        },
        _ => Cover {
            title: "Telegram Stars",
            about: "Buy Stars to unlock content and services in mini apps on Telegram.",
            star_top: 39.,
            dim: false,
        },
    }
}

const COVER_STAR: (f32, f32) = (84., 81.);
const COVER_TITLE: f32 = 15.;
const COVER_TITLE_SKIP: f32 = 18.;
const COVER_ABOUT_SKIP: f32 = 31.;
const COVER_BOTTOM: f32 = 16.;
/// The star is gone when so much of the way is left (`kBodyAnimationPart`).
const COVER_BODY: f32 = 0.9;

fn cover_lines(page: Page, width: f32) -> Lines {
    let most = if page == Page::Affiliate { 350. } else { 236. };
    Lines {
        size: 12.,
        height: LINE,
        room: lg(most).min(width - 2. * lg(24.)),
        centered: true,
        similar: false,
    }
}

/// "+43", "−999".
fn signed(amount: Amount) -> String {
    let sign = if amount.negative() { '\u{2212}' } else { '+' };
    format!("{sign}{}", amount.abs().text())
}

impl MainView {
    pub(super) fn ask_stars(&self, request: Request) {
        let request = crate::bridge::profile::Request::Stars(request);
        let _ = self.commands.send(crate::bridge::Command::Profile(request));
    }

    /// The row of Settings shows the balance: it is asked for once, then it is told.
    pub(super) fn stars_label(&self) -> Option<String> {
        if !self.stars.asked.replace(true) {
            self.ask_stars(Request::Status);
        }
        let balance = self.stars.balance.filter(|b| !b.is_zero())?;
        Some(balance.text())
    }

    pub(super) fn stars_opened(&mut self) {
        super::premium_fx::open_cover();
        self.stars.flow = 0;
        self.stars.bar = None;
        self.ask_stars(Request::Status);
        for (i, (flow, _)) in FLOWS.iter().enumerate() {
            self.stars.lists[i].loading = true;
            self.ask_stars(Request::History {
                flow: *flow,
                offset: None,
            });
        }
    }

    pub(super) fn stars_answered(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let ui = &mut self.stars;
        match answer {
            Answer::Balance(balance) => {
                let was = ui.balance.replace(balance);
                // Something was paid while the page is open.
                if was.is_some_and(|w| w != balance)
                    && self.layers.settings_shown()
                    && self.layers.page() == Page::Stars
                {
                    for (i, (flow, _)) in FLOWS.iter().enumerate() {
                        self.stars.lists[i].loading = true;
                        self.ask_stars(Request::History {
                            flow: *flow,
                            offset: None,
                        });
                    }
                }
            }
            Answer::History {
                flow,
                more,
                list,
                next,
            } => {
                let history = &mut ui.lists[flow_index(flow)];
                if more {
                    let known = |e: &Entry| {
                        (history.list.iter()).any(|k| k.id == e.id && k.refunded == e.refunded)
                    };
                    let fresh: Vec<_> = list.into_iter().filter(|e| !known(e)).collect();
                    history.list.extend(fresh);
                } else {
                    history.list = list;
                }
                history.next = next;
                history.loading = false;
                history.loaded = true;
            }
            Answer::Subscriptions { more, list, next } => {
                if more {
                    ui.subscriptions.extend(list);
                } else {
                    ui.subscriptions = list;
                }
                ui.subscriptions_next = next;
            }
            Answer::Packages(gift, list) => {
                ui.packages.insert(gift, list);
            }
            Answer::Stats(stats) => {
                ui.stats_failed = stats.is_none();
                ui.chart
                    .set(stats.as_ref().and_then(|s| s.graph.as_deref()));
                ui.stats = stats;
            }
            Answer::Frequent(top, contacts) => {
                if let Some(friends) = &mut ui.friends {
                    let others =
                        |list: Vec<DialogItem>| list.into_iter().filter(|d| !d.is_saved).collect();
                    friends.list = Some((others(top), others(contacts)));
                }
            }
            Answer::Examples(list) => {
                list.iter().for_each(|d| self.know_chat(d));
                self.stars.examples = Some(list);
            }
            other => self.star_ref_answered(other),
        }
        cx.notify();
    }

    /// The end of the page's list is near.
    fn stars_list_end(&mut self) {
        match self.layers.page() {
            Page::Affiliate => self.more_programs(),
            Page::Stars => {
                let (flow, _) = FLOWS[self.stars.flow];
                let history = &mut self.stars.lists[self.stars.flow];
                if let Some(offset) = history.next.clone().filter(|_| !history.loading) {
                    history.loading = true;
                    self.ask_stars(Request::History {
                        flow,
                        offset: Some(offset),
                    });
                }
            }
            _ => {}
        }
    }

    /// The gradient star of the texts (`Ui::CreditsEmoji`).
    pub(super) fn star_sign(&self, size: f32, window: &Window) -> Div {
        icons::premium_star(&stars_gradient(), size, window)
    }

    /// Rows of one height: only those on the screen are drawn.
    pub(super) fn virtual_rows(
        &self,
        count: usize,
        row: f32,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
        draw: impl Fn(usize, &mut Context<Self>) -> Option<AnyElement>,
    ) -> Div {
        let scroll = self.layers.settings_scroll.clone();
        let offset = -f32::from(scroll.offset().y) - self.stars.list_top.get();
        let view = f32::from(window.viewport_size().height);
        let from = ((offset / row).floor().max(1.) as usize - 1).min(count);
        let till = (((offset + view) / row).ceil().max(0.) as usize + 1).min(count);
        let near_end = till + 4 >= count;
        let me = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let top = f32::from(bounds.origin.y)
                    - f32::from(scroll.bounds().origin.y)
                    - f32::from(scroll.offset().y);
                cx.defer(move |cx| {
                    let _ = me.update(cx, |this, cx| {
                        if (this.stars.list_top.replace(top) - top).abs() > 1. {
                            cx.notify();
                        } else if near_end && count > 0 {
                            this.stars_list_end();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let rows: Vec<_> = (from..till.max(from))
            .filter_map(|i| {
                let drawn = draw(i, cx)?;
                Some(
                    div()
                        .absolute()
                        .left_0()
                        .top(gpui::px(i as f32 * row))
                        .child(drawn),
                )
            })
            .collect();
        div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(gpui::px(count as f32 * row))
            .children(rows)
            .child(measure)
    }

    // ----- The cover -----

    fn cover_height(&self, page: Page, width: f32, window: &Window) -> f32 {
        let cover = cover_of(page);
        let lines = words::count(&[Run::new(cover.about)], cover_lines(page, width), window);
        lg(cover.star_top)
            + lg(COVER_STAR.1)
            + lg(COVER_TITLE_SKIP)
            + lg(COVER_ABOUT_SKIP)
            + lines as f32 * lg(LINE)
            + lg(if cover.dim { COVER_BOTTOM } else { 2. })
    }

    /// The room the cover takes in the page's content.
    pub(super) fn cover_room(&self, page: Page, width: f32, window: &Window) -> Div {
        let h = self.cover_height(page, width, window) - self.premium_bar_height();
        div().flex_none().h(gpui::px(h.max(0.)))
    }

    /// The covers of "Telegram Stars" and "Affiliate Programs", as
    /// [`MainView::premium_cover`].
    pub(super) fn light_cover(
        &self,
        page: Page,
        width: f32,
        section: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (left, opacity) = self.page_place(page, width)?;
        let p = self.palette();
        let cover = cover_of(page);
        let full = self.cover_height(page, width, window);
        let min = self.premium_bar_height();
        let live = self.layers.page() == page && self.page_slide_state().is_none();
        let scrolled = if live {
            -f32::from(self.layers.settings_scroll.offset().y)
        } else {
            0.
        };
        let h = (full - scrolled).clamp(min, full.max(min));
        let progress = if full > min {
            (h - min) / (full - min)
        } else {
            1.
        };
        let body = 1. - ((1. - progress) / COVER_BODY).clamp(0., 1.);
        let title_p = 1. - progress;
        let radius = if section {
            0.
        } else {
            lg(super::layers::BOX_RADIUS)
        };
        let corners = |d: Div| d.rounded_tl(gpui::px(radius)).rounded_tr(gpui::px(radius));
        let fill =
            |color: Color| corners(div().absolute().top_0().left_0().size_full().bg(c(color)));
        let background = fill(if section { p.window_bg } else { p.box_bg })
            .children(cover.dim.then(|| fill(p.shadow_fg)))
            .children(cover.dim.then(|| fill(p.shadow_fg)));
        let (sw, sh) = (lg(COVER_STAR.0) * body, lg(COVER_STAR.1) * body);
        let star_top = lg(cover.star_top) * body;
        let star = ((width - sw) / 2., star_top, sw, sh);
        let (picture, mouse) = if page == Page::Affiliate {
            let side = lg(COVER_STAR.1) * body;
            // `ColoredMiniStars::setCenter`: the star's width by `kSizeFactor` and its
            // height to each side of the middle.
            let around = (sw * 3., sh * 2.);
            let stars = (body > 0.).then(|| {
                super::premium_fx::mini_stars(
                    "affiliate-stars",
                    (c(p.premium_button_bg1), c(p.premium_button_bg2)),
                )
                .absolute()
                .left(gpui::px((width - around.0) / 2.))
                .top(gpui::px(star_top + (sh - around.1) / 2.))
                .w(gpui::px(around.0))
                .h(gpui::px(around.1))
            });
            let logo = img(affiliate_logo(
                (lg(COVER_STAR.1) * window.scale_factor()) as u32,
            ))
            .absolute()
            .left(gpui::px((width - side) / 2.))
            .top(gpui::px(star_top))
            .size(gpui::px(side));
            let both = div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(body)
                .children(stars)
                .child(logo);
            (both.into_any_element(), None)
        } else {
            let el = super::premium_fx::golden_cover(star, body);
            let mouse = div()
                .absolute()
                .left(gpui::px(star.0 - sw / 2.))
                .top(gpui::px(0.))
                .w(gpui::px(sw * 2.))
                .h(gpui::px(star_top + sh))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|_, e: &gpui::MouseDownEvent, _, cx| {
                        super::premium_fx::press_star(e.position);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                );
            (el.into_any_element(), Some(mouse))
        };
        let back_shown = section || self.layers.can_go_back();
        let title_font = scale::font(COVER_TITLE);
        let title_w = text_width(window, cover.title, COVER_TITLE, FontWeight::SEMIBOLD);
        let scale_now = 1. + 0.1 * progress;
        let bar_x = lg(if back_shown { 60. } else { 24. });
        let bar_y = ((min - title_font.height) / 2.).floor();
        let full_y = lg(cover.star_top) + lg(COVER_STAR.1) + lg(COVER_TITLE_SKIP) - lg(4.);
        let center_x = (width - title_w * scale_now) / 2.;
        let title = div()
            .absolute()
            .left(gpui::px(center_x + (bar_x - center_x) * title_p))
            .top(gpui::px(full_y + (bar_y - full_y) * title_p))
            .whitespace_nowrap()
            .text_size(title_font.size * scale_now)
            .line_height(gpui::px(title_font.height * scale_now))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(p.box_title_fg))
            .child(cover.title);
        let lines = cover_lines(page, width);
        let id = if cover.dim {
            "cover-programs"
        } else {
            "cover-stars"
        };
        let about = div()
            .absolute()
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .top(gpui::px(
                star_top + sh + lg(COVER_TITLE_SKIP) + lg(COVER_ABOUT_SKIP),
            ))
            .opacity(body)
            .text_color(c(if cover.dim {
                p.window_sub_text_fg
            } else {
                p.window_fg
            }))
            .child(words::text(id, &[Run::new(cover.about)], lines, window));
        // The balance comes when the page is scrolled (`kTopBalance`).
        let balance = self.stars.balance.filter(|_| page == Page::Stars);
        let shown = (1. - progress / 0.35).clamp(0., 1.);
        let balance = balance.filter(|_| shown > 0.).map(|balance| {
            let font = scale::font(TEXT);
            div()
                .absolute()
                .right(px(if section { 16. } else { 52. }))
                .top_0()
                .h(gpui::px(min))
                .flex()
                .items_center()
                .gap(px(4.))
                .opacity(shown)
                .text_size(font.size)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(p.window_bold_fg))
                .child(self.star_sign(16., window))
                .child(balance.text())
        });
        let shadow = (h <= min && scrolled > 0.).then(|| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(gpui::px(lg(1.)))
                .bg(c(p.shadow_fg))
        });
        let children = vec![
            background.into_any_element(),
            picture,
            mouse.map_or_else(|| div().into_any_element(), IntoElement::into_any_element),
            title.into_any_element(),
            about.into_any_element(),
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(balance)
                .children(shadow)
                .into_any_element(),
        ];
        let fg = (p.box_title_close_fg, p.box_title_close_fg_over);
        Some(self.cover_frame(
            if cover.dim { "programs" } else { "stars" },
            (left, opacity, width, h),
            (section, back_shown),
            fg,
            children,
            window,
            cx,
        ))
    }

    // ----- The page -----

    pub(super) fn stars_content(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let font = scale::font(TEXT);
        let skip = || div().flex_none().h(px(SKIP));
        let top_up = self.pill_button(
            "stars-top-up",
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon(Icon::SettingsPlus, p.active_button_fg, window))
                .child("Top Up Balance"),
            (lg(240.), 40., 4.),
            cx,
            |this, _, _| this.open_packages(None),
        );
        let balance = self.stars.balance.unwrap_or_default();
        let balance = div()
            .mt(px(12.))
            .mb(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_fg))
            .child("Your balance:\u{a0}")
            .child(self.star_sign(16., window))
            .child(
                div()
                    .ml(px(4.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(balance.text()),
            );
        let row = |this: &Self, id, glyph, text, cx: &mut Context<Self>| {
            this.settings_row(
                id,
                Lead::Credits(glyph),
                text,
                None,
                None,
                width,
                window,
                cx,
            )
        };
        let mut content = div()
            .flex()
            .flex_col()
            .child(self.cover_room(Page::Stars, width, window))
            .child(div().mt(px(14.)).flex().justify_center().child(top_up))
            .child(balance)
            .child(self.settings_divider())
            .child(skip())
            .child(row(
                self,
                "stars-stats",
                Icon::MenuStats,
                "View Statistics",
                cx,
            ))
            .child(row(
                self,
                "stars-gift",
                Icon::SettingsGift,
                "Gift Stars to Friends",
                cx,
            ));
        if !crate::app_settings::hide_affiliate() {
            content = content.child(row(
                self,
                "stars-earn",
                Icon::SettingsEarn,
                "Earn Stars from Mini Apps",
                cx,
            ));
        }
        content = content.child(skip()).child(self.settings_divider());
        if !self.stars.subscriptions.is_empty() {
            let rows: Vec<_> = (0..self.stars.subscriptions.len())
                .filter_map(|i| self.subscription_row(i, width, window, cx))
                .collect();
            content = content
                .child(skip())
                .child(self.subsection("My subscriptions"))
                .children(rows);
            if self.stars.subscriptions_next.is_some() {
                content = content.child(self.more_row(
                    "stars-more-subs",
                    "Show more",
                    window,
                    cx,
                    |this| {
                        if let Some(next) = this.stars.subscriptions_next.take() {
                            this.ask_stars(Request::Subscriptions(next));
                        }
                    },
                ));
            }
            content = content.child(skip()).child(self.settings_divider());
        }
        let history = &self.stars.lists[self.stars.flow];
        if self.stars.lists[0].list.is_empty() {
            // Nothing to divide under the divider.
            return content.child(div().flex_none().h(px(60.)));
        }
        let rows = self.virtual_rows(history.list.len(), lg(ROW), width, window, cx, |i, cx| {
            self.entry_row(&history.list[i], i, width, window, cx)
        });
        content
            .child(skip())
            .child(self.history_tabs(width, window, cx))
            .child(skip())
            .child(rows)
            .child(skip())
            .child(skip())
    }

    /// `Ui::CustomWidthSlider` over the lists that have something.
    fn history_tabs(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let font = scale::font(TEXT);
        let mut x = lg(18.);
        let shown: Vec<_> = (0..FLOWS.len())
            .filter(|i| *i == 0 || !self.stars.lists[*i].list.is_empty())
            .map(|i| {
                let w = text_width(window, FLOWS[i].1, TEXT, FontWeight::SEMIBOLD).ceil() + 1.;
                let full = w + 2. * lg(3.);
                let at = x;
                x += full + lg(7.);
                (i, at, full)
            })
            .collect();
        let own = (shown.iter()).find(|(i, ..)| *i == self.stars.flow);
        let (at, w) = own.map_or((0., 0.), |(_, at, w)| (*at, *w));
        let (bar_x, bar_w) = match &self.stars.bar {
            Some([x, w]) if x.animating() => {
                window.request_animation_frame();
                (x.value(), w.value())
            }
            _ => (at, w),
        };
        let tabs = shown.into_iter().map(|(i, to, full)| {
            let active = i == self.stars.flow;
            div()
                .id(("stars-tab", i))
                .absolute()
                .left(gpui::px(to))
                .top_0()
                .w(gpui::px(full))
                .h(px(TABS_H))
                .pt(px(TABS_LABEL))
                .flex()
                .justify_center()
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(c(if active {
                    p.light_button_fg
                } else {
                    p.window_sub_text_fg
                }))
                .child(FLOWS[i].1)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let slide = |from, to| Simple::new(from, to, TABS_MS, ease_out_circ);
                    this.stars.bar = Some([slide(bar_x, to), slide(bar_w, full)]);
                    this.stars.flow = i;
                    cx.notify();
                }))
        });
        div()
            .relative()
            .flex_none()
            .w(gpui::px(width))
            .h(px(TABS_H))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .w_full()
                    .h(gpui::px(lg(1.)))
                    .bg(c(p.shadow_fg)),
            )
            .children(tabs)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(bar_x))
                    .bottom_0()
                    .w(gpui::px(bar_w))
                    .h(px(TABS_BAR))
                    .rounded_t(px(2.))
                    .bg(c(p.slider_bg_active)),
            )
    }

    /// The name of who the entry is about.
    fn entry_peer(&self, entry: &Entry, cx: &gpui::App) -> Option<String> {
        let item = self.person_item(entry.peer()?, cx)?;
        Some(item.name.clone())
    }

    fn short_name(&self, item: &DialogItem) -> String {
        item.extra
            .first_name
            .clone()
            .unwrap_or_else(|| item.name.clone())
    }

    /// `PaintUserpicCallback` of a row of the history.
    fn entry_userpic(&self, e: &Entry, size: f32, window: &Window, cx: &gpui::App) -> AnyElement {
        let p = self.palette();
        let radius = gpui::Corners::all(px(size * 0.15));
        let picture = |loc, stripped: Option<(String, Vec<u8>)>| {
            self.media_ui.set_origin(None);
            let blur = loc_is_none(&loc);
            div()
                .size(px(size))
                .child(self.cover_canvas(loc, stripped, p.window_bg_over, radius, blur, None))
                .into_any_element()
        };
        if let Some(media) = e.media.first() {
            let (loc, stripped) = media_cover(media);
            let count = e.media.len();
            let first = picture(loc, stripped);
            return div()
                .relative()
                .child(first)
                .children((count > 1).then(|| {
                    let font = scale::font(TEXT);
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(size * 0.15))
                        .bg(c(p.msg_date_img_bg))
                        .text_color(c(p.premium_button_fg))
                        .text_size(font.size)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(count.to_string())
                }))
                .into_any_element();
        }
        if let Some(photo) = &e.photo {
            let loc = photo.large().map(|s| photo.file(s));
            return picture(loc, None);
        }
        let sign = |glyph, colors| {
            super::sign_userpic(size, glyph, p.history_peer_userpic_fg, colors, window)
        };
        if e.posts_search {
            let colors = (
                p.history_peer_saved_messages_bg,
                p.history_peer_saved_messages_bg2,
            );
            return sign(Icon::BoxSearch, colors);
        }
        if let Some(u) = e.unique().filter(|_| e.upgraded) {
            return div()
                .relative()
                .size(px(size))
                .rounded_full()
                .bg(gpui::rgb(u.backdrop.center))
                .child(
                    div()
                        .absolute()
                        .left(px(size * 0.15))
                        .top(px(size * 0.15))
                        .child(super::info::poll_sticker(u.model.doc, lg(size * 0.7))),
                )
                .into_any_element();
        }
        if let Some(item) = e.peer().and_then(|peer| self.person_item(peer, cx)) {
            return self.chat_userpic(size, &item);
        }
        if e.gifted && matches!(e.other, Other::Fragment) && e.title.is_empty() {
            return self.hidden_userpic(size, window);
        }
        let color = |i| super::userpic_colors(p, i);
        match e.other {
            Other::Fragment => sign(Icon::Fragment, (p.window_sub_text_fg, p.image_bg)),
            Other::AppStore => sign(Icon::DeviceIos, color(6)),
            Other::PlayMarket => sign(Icon::DeviceAndroid, color(3)),
            Other::Ads => sign(Icon::FoldersChannels, color(5)),
            Other::Api => sign(Icon::MenuBot, color(3)),
            Other::PremiumBot => sign(
                Icon::SmallStar,
                (p.premium_button_bg2, p.premium_button_bg3),
            ),
            Other::Unsupported | Other::Peer(_) => sign(
                Icon::InaccessibleUserpic,
                (
                    p.history_peer_archive_userpic_bg,
                    p.history_peer_archive_userpic_bg,
                ),
            ),
        }
    }

    fn amount_color(&self, e: &Entry) -> Color {
        let p = self.palette();
        if e.pending {
            p.credits_stroke
        } else if e.incoming {
            p.box_text_fg_good
        } else {
            p.attention_button_fg
        }
    }

    fn entry_row(
        &self,
        e: &Entry,
        i: usize,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let (title, about) = e.row(self.entry_peer(e, cx).as_deref());
        let (name, font) = (scale::font(14.), scale::font(TEXT));
        let amount = signed(e.amount);
        let amount_w = text_width(window, &amount, 14., FontWeight::NORMAL).ceil();
        let room = width - lg(ROW_TEXT) - amount_w - lg(ROW_RIGHT + 16. + 12.);
        let gift = (e.gift.as_ref()).map(|g| super::info::poll_sticker(g.doc, lg(20.)));
        let line = |n: f32, el: Div| {
            el.absolute()
                .left(px(ROW_TEXT))
                .top(px(ROW_TEXT_TOP + n * ROW_LINE))
                .w(gpui::px(room))
        };
        let clicked = e.clone();
        let row = self
            .hovered_row(
                format!("stars-entry-{i}").into(),
                width,
                Some(lg(ROW)),
                cx,
                move |this, _, _| this.open_star_entry(clicked.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_PHOTO.0))
                    .top(px(ROW_PHOTO.1))
                    .child(self.entry_userpic(e, ROW_PHOTO.2, window, cx)),
            )
            .child(line(
                0.,
                div()
                    .text_size(name.size)
                    .line_height(name.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(one_line(title)),
            ))
            .child(line(
                1.,
                div()
                    .h(px(ROW_LINE))
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_fg))
                    .children(gift.map(|g| {
                        div()
                            .relative()
                            .flex_none()
                            .size(px(20.))
                            .mr(px(4.))
                            .child(g)
                    }))
                    .child(div().flex_1().min_w(gpui::px(0.)).child(one_line(about))),
            ))
            .child(line(
                2.,
                div()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(present::date_and_time(e.date)),
            ))
            .child(
                div()
                    .absolute()
                    .right(px(ROW_RIGHT))
                    .top(px(ROW_AMOUNT_TOP))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .text_size(name.size)
                    .line_height(name.line_height())
                    .text_color(c(self.amount_color(e)))
                    .child(amount)
                    .child(self.star_sign(16., window)),
            );
        Some(row.into_any_element())
    }

    /// "renews on", "expires on" or "expired on", and the label at the right.
    fn subscription_state(s: &Subscription) -> (&'static str, Option<&'static str>) {
        let now = chrono::Utc::now().timestamp() as i32;
        if s.until <= now {
            ("expired on", Some("expired"))
        } else if s.canceled_by_bot {
            ("expires on", Some("canceled\nby bot"))
        } else if s.canceled {
            ("expires on", Some("canceled"))
        } else {
            ("renews on", None)
        }
    }

    fn subscription_row(
        &self,
        i: usize,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let s = self.stars.subscriptions.get(i)?;
        let item = self.person_item(s.peer, cx)?.into_owned();
        let (name, font) = (scale::font(14.), scale::font(TEXT));
        let (verb, label) = Self::subscription_state(s);
        let day = present::day_of(s.until)
            .map_or_else(String::new, |d| d.format("%b %-d, %Y").to_string());
        let titled = !s.title.is_empty();
        let right = match label {
            Some(label) => div()
                .flex()
                .flex_col()
                .items_end()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.attention_button_fg))
                .children(label.split('\n').map(|l| div().child(l))),
            // What it costs and how often.
            None => div()
                .flex()
                .flex_col()
                .items_end()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.window_bold_fg))
                        .child(self.star_sign(14., window))
                        .child(grouped(s.stars)),
                )
                .child("per month"),
        };
        let h = if titled { ROW } else { PEER_ROW };
        let line = |top: f32, el: Div| {
            el.absolute()
                .left(px(ROW_TEXT))
                .top(px(top))
                .w(gpui::px(width - lg(ROW_TEXT) - lg(110.)))
        };
        let clicked = s.clone();
        let row = self
            .hovered_row(
                format!("stars-sub-{i}").into(),
                width,
                Some(lg(h)),
                cx,
                move |this, _, _| {
                    this.stars.subscription = Some(clicked.clone());
                    this.layers
                        .show_layer(LayerBox::Stars(StarsLayer::Subscription));
                },
            )
            .child(
                div()
                    .absolute()
                    .left(px(ROW_PHOTO.0))
                    .top(px(ROW_PHOTO.1))
                    .child(self.chat_userpic(ROW_PHOTO.2, &item)),
            )
            .child(line(
                ROW_TEXT_TOP + if titled { 0. } else { 2. },
                div()
                    .text_size(name.size)
                    .line_height(name.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(one_line(item.name.clone())),
            ))
            .children(titled.then(|| {
                line(
                    ROW_TEXT_TOP + ROW_LINE,
                    div()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.window_fg))
                        .child(one_line(s.title.clone())),
                )
            }))
            .child(line(
                if titled { 46. } else { 28. },
                div()
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(p.window_sub_text_fg))
                    .child(format!("{verb} {day}")),
            ))
            .child(
                div()
                    .absolute()
                    .right(px(ROW_RIGHT))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(right),
            );
        Some(row.into_any_element())
    }

    /// An arrow down and what it opens.
    fn more_row(
        &self,
        id: &'static str,
        text: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(TEXT);
        div()
            .id(id)
            .relative()
            .flex_none()
            .w_full()
            .h(px(PACKAGE))
            .cursor_pointer()
            .hover(|d| d.bg(c(p.window_bg_over)))
            .child(
                div()
                    .absolute()
                    .left(px(28.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(icon(Icon::IntroCountryDropdown, p.light_button_fg, window)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(70.))
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(font.size)
                    .text_color(c(p.light_button_fg))
                    .child(text),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                on_click(this);
                cx.notify();
            }))
            .into_any_element()
    }

    // ----- Packages -----

    /// "Top Up Balance", or Stars as a gift for somebody.
    pub(super) fn open_packages(&mut self, gift: Option<PeerKey>) {
        self.stars.package_for = gift;
        self.layers.packages_from_friends = self
            .layers
            .layer_shown(LayerBox::Stars(StarsLayer::Friends));
        self.stars.all_packages = false;
        self.layers.community_scroll = Default::default();
        if !self.stars.packages.contains_key(&gift) {
            self.ask_stars(Request::Packages(gift));
        }
        self.layers
            .show_layer(LayerBox::Stars(StarsLayer::Packages));
    }

    /// Stars one behind another (`GenerateStars`).
    fn star_pile(&self, count: usize, window: &Window) -> Div {
        let p = self.palette();
        let scale = window.scale_factor();
        let colors = (p.credits_bg1, p.credits_bg2, p.credits_stroke);
        let (image, width) = icons::star_pile(count, lg(PACKAGE_STAR), colors, scale);
        div()
            .flex_none()
            .child(img(image).w(gpui::px(width)).h(px(PACKAGE_STAR)))
    }

    /// `AddMiniStars`: Stars flying to both sides of a userpic of `photo`, in a field
    /// `ratio` times as high from the box's top.
    fn mini_stars(&self, key: &'static str, width: f32, photo: f32, ratio: f32) -> AnyElement {
        let p = self.palette();
        let colors = (c(p.credits_bg1), c(p.credits_bg2));
        super::premium_fx::mini_stars(key, colors)
            .absolute()
            .top_0()
            .left(px(photo / 2.))
            .w(gpui::px(width - lg(photo)))
            .h(px(photo * ratio))
            .into_any_element()
    }

    fn package_rows(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let font = scale::font(TEXT);
        let Some(list) = self.stars.packages.get(&self.stars.package_for) else {
            // `FillCreditOptions` before they load.
            let bars = (0..4).map(|i| {
                div()
                    .h(px(PACKAGE))
                    .flex()
                    .items_center()
                    .px(px(22.))
                    .child(
                        div()
                            .w(px(180. - 20. * i as f32))
                            .h(px(10.))
                            .rounded(px(5.))
                            .bg(c(p.window_bg_over)),
                    )
            });
            return div().flex().flex_col().children(bars);
        };
        let all = self.stars.all_packages;
        let hidden = !all && list.iter().any(|o| o.extended);
        // The pile grows with every option, the hidden ones too.
        let rows: Vec<_> = (list.iter().enumerate())
            .filter(|(_, o)| all || !o.extended)
            .map(|(i, option)| {
                let name = match option.stars {
                    1 => "1 Star".to_string(),
                    n => format!("{} Stars", grouped(n)),
                };
                let stars = self.star_pile(i + 1, window);
                self.hovered_row(
                    format!("stars-package-{i}").into(),
                    width,
                    Some(lg(PACKAGE)),
                    cx,
                    |this, _, _| this.show_toast(NOT_YET, None),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(21.))
                        .right(px(ROW_RIGHT))
                        .top_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .child(stars)
                        .child(
                            div()
                                .ml(px(11.))
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(p.window_bold_fg))
                                .child(name),
                        )
                        .child(
                            div()
                                .text_color(c(p.window_sub_text_fg))
                                .child(crate::currency::format(option.amount, &option.currency)),
                        ),
                )
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .children(rows)
            .children(hidden.then(|| {
                self.more_row("stars-more-options", "More Options", window, cx, |this| {
                    this.stars.all_packages = true;
                })
            }))
    }

    /// A text on the color of the dividers (`AddDividerText`).
    pub(super) fn divider_runs(
        &self,
        id: impl Into<SharedString>,
        runs: &[Run],
        width: f32,
        window: &Window,
    ) -> Div {
        let p = self.palette();
        let lines = Lines {
            size: TEXT,
            height: LINE,
            room: width - 2. * lg(22.),
            centered: false,
            similar: false,
        };
        div()
            .flex_none()
            .w(gpui::px(width))
            .px(px(22.))
            .pt(px(8.))
            .pb(px(14.))
            .bg(c(p.box_divider_bg))
            .text_color(c(p.window_sub_text_fg))
            .child(words::text(id, runs, lines, window))
    }

    /// `Settings::BuyStarsHandler`'s box, `Ui::GiftCreditsBox`.
    pub(super) fn render_star_packages(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX);
        let terms = [
            Run::new("By proceeding and purchasing Stars, you agree with the "),
            self.url_link("Terms and Conditions", TERMS, cx),
            Run::new("."),
        ];
        let friend = (self.stars.package_for)
            .and_then(|peer| self.person_item(peer, cx).map(|i| i.into_owned()));
        let head = match &friend {
            None => self.box_title("Choose package"),
            Some(item) => {
                let side = lg(GIFT_PHOTO);
                let about = [
                    Run::new("With Stars, "),
                    Run::new(self.short_name(item)).bold(),
                    Run::new(" will be able to unlock content and services on Telegram.\n"),
                    self.examples_link(cx),
                ];
                let lines = Lines {
                    size: TEXT,
                    height: LINE,
                    room: width - 2. * lg(32.),
                    centered: true,
                    similar: false,
                };
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(self.mini_stars("gift-stars", width, GIFT_PHOTO, 2.))
                    .child(
                        div().relative().mt(px(17.)).h(gpui::px(side)).child(
                            div()
                                .absolute()
                                .top_0()
                                .left(gpui::px((width - side) / 2.))
                                .child(self.chat_userpic(GIFT_PHOTO, item)),
                        ),
                    )
                    .child(
                        div()
                            .mt(px(16.))
                            .mb(px(22.))
                            .flex()
                            .justify_center()
                            .text_color(c(p.window_fg))
                            .child(words::text("stars-for", &about, lines, window)),
                    )
                    .child(self.subsection("Choose package"))
            }
        };
        let body = div()
            .id("stars-packages")
            .min_h(gpui::px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.layers.community_scroll)
            .flex()
            .flex_col()
            .child(head)
            .child(self.package_rows(width, window, cx))
            .child(div().flex_none().h(px(4.)))
            .child(self.divider_runs("stars-terms", &terms, width, window));
        let frame = self.gift_frame(width, window).child(body);
        match friend {
            None => frame.child(self.box_wide_button(
                "stars-close",
                "Close",
                None,
                (width, (22., 11., 22.)),
                window,
                cx,
                |this, _, _| this.layers.hide_layer(),
            )),
            Some(_) => frame.child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .px(px(10.))
                    .py(px(10.))
                    .child(self.box_button(
                        "stars-back",
                        "Back",
                        false,
                        window,
                        cx,
                        |this, _, _| {
                            this.layers.hide_layer();
                        },
                    )),
            ),
        }
        .into_any_element()
    }

    // ----- "Gift Stars to Friends" -----

    pub(super) fn open_star_friends(&mut self, cx: &mut Context<Self>) {
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        self.stars.friends = Some(Friends {
            list: None,
            search,
            focus_pending: true,
        });
        self.layers.community_scroll = Default::default();
        self.ask_stars(Request::Frequent);
        self.layers.show_layer(LayerBox::Stars(StarsLayer::Friends));
    }

    pub(super) fn render_star_friends(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(friends) = &mut self.stars.friends else {
            return div().into_any_element();
        };
        if std::mem::take(&mut friends.focus_pending) {
            window.focus(&friends.search.focus_handle(cx));
        }
        let search = friends.search.clone();
        let query = search.read(cx).text().trim().to_string();
        enum Row {
            Title(&'static str),
            Person(Box<DialogItem>),
        }
        let mut rows = Vec::new();
        let loaded = friends.list.is_some();
        if let Some((top, contacts)) = &friends.list {
            let named = |list: &[DialogItem]| -> Vec<Row> {
                (list.iter())
                    .filter(|d| name_matches(&d.name, &query))
                    .map(|d| Row::Person(Box::new(d.clone())))
                    .collect()
            };
            // What is looked for stands in one list.
            let parts = if query.is_empty() {
                vec![
                    ("Frequent contacts", named(top)),
                    ("Contacts", named(contacts)),
                ]
            } else {
                let mut all = top.clone();
                let more = contacts
                    .iter()
                    .filter(|d| top.iter().all(|t| t.peer != d.peer));
                all.extend(more.cloned());
                vec![("", named(&all))]
            };
            for (title, list) in parts.into_iter().filter(|(_, l)| !l.is_empty()) {
                if !title.is_empty() {
                    rows.push(Row::Title(title));
                }
                rows.extend(list);
            }
        }
        let p = self.palette();
        let font = scale::font(TEXT);
        let window_h = f32::from(window.viewport_size().height);
        let list_h = lg(FRIENDS_H).min((window_h - lg(240.)).max(lg(PEER_ROW)));
        if rows.is_empty() {
            let text = if loaded {
                "No contacts found"
            } else {
                "Loading..."
            };
            let empty = div()
                .h(gpui::px(list_h))
                .flex()
                .items_center()
                .justify_center()
                .text_size(font.size)
                .text_color(c(p.window_sub_text_fg))
                .child(text);
            return self
                .peer_box(
                    ("Gift Telegram Stars", "stars-friends-no"),
                    search,
                    empty.into_any_element(),
                    window,
                    cx,
                )
                .into_any_element();
        }
        let offset = -f32::from(self.layers.community_scroll.offset().y);
        let mut y = 0.;
        let mut shown = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let h = match row {
                Row::Title(_) => lg(PEER_HEADER),
                Row::Person(_) => lg(PEER_ROW),
            };
            if y + h > offset - list_h && y < offset + 2. * list_h {
                let el = match row {
                    Row::Title(title) => div()
                        .h(gpui::px(h))
                        .w(px(super::message_actions::BOX_WIDTH))
                        .px(px(22.))
                        .flex()
                        .items_center()
                        .bg(c(p.searched_bar_bg))
                        .text_size(font.size)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.searched_bar_fg))
                        .child(*title)
                        .into_any_element(),
                    Row::Person(item) => {
                        let peer = item.peer;
                        let id = format!("stars-friend-{i}");
                        let over = self.hovered_button(&id);
                        let name: SharedString = id.into();
                        self.peer_box_row("stars-friend", i, item, over)
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.button_hovered = Some(name.clone());
                                } else if this.button_hovered.as_ref() == Some(&name) {
                                    this.button_hovered = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_packages(Some(peer));
                                cx.notify();
                            }))
                            .into_any_element()
                    }
                };
                shown.push(div().absolute().left_0().top(gpui::px(y)).child(el));
            }
            y += h;
        }
        let list = div()
            .id("stars-friends")
            .h(gpui::px(list_h))
            .overflow_y_scroll()
            .track_scroll(&self.layers.community_scroll)
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(div().relative().w_full().h(gpui::px(y)).children(shown));
        self.peer_box(
            ("Gift Telegram Stars", "stars-friends-no"),
            search,
            list.into_any_element(),
            window,
            cx,
        )
        .into_any_element()
    }

    // ----- A transaction -----

    fn open_star_entry(&mut self, entry: Entry) {
        self.stars.entry = Some(entry);
        self.layers.community_scroll = Default::default();
        self.gift_cards.restart();
        self.layers.show_layer(LayerBox::Stars(StarsLayer::Entry));
    }

    /// An id of a transaction: a click copies it.
    fn transaction_id(&self, id: &str, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let size = scale::font(11.);
        // Every letter of a monospaced font is as wide.
        let letter = f32::from(size.size) * 0.55;
        let count = ((room / letter).floor() as usize).max(8);
        let chars: Vec<char> = id.chars().collect();
        let lines: Vec<String> = chars.chunks(count).map(|l| l.iter().collect()).collect();
        let copied = id.to_string();
        div()
            .id("stars-id")
            .py(px(9.))
            .flex()
            .flex_col()
            .font_family("Consolas")
            .text_size(size.size)
            .line_height(px(14.))
            .text_color(c(p.window_active_text_fg))
            .cursor_pointer()
            .children(
                lines
                    .into_iter()
                    .map(|l| div().whitespace_nowrap().child(l)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()));
                this.show_toast(
                    "Transaction ID copied to clipboard.",
                    Some(crate::toast::ToastIcon::Copy),
                );
                cx.notify();
            }))
            .into_any_element()
    }

    fn plain_value(&self, text: impl Into<String>) -> AnyElement {
        div()
            .w_full()
            .child(one_line(text.into()))
            .into_any_element()
    }

    fn stars_value(&self, amount: Amount, sign: bool, window: &Window) -> AnyElement {
        let text = if sign { signed(amount) } else { amount.text() };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(self.star_sign(14., window))
            .child(text)
            .into_any_element()
    }

    fn link_value(
        &self,
        id: &'static str,
        text: String,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .w_full()
            .cursor_pointer()
            .text_color(c(self.palette().window_active_text_fg))
            .child(one_line(text))
            .on_click(cx.listener(move |this, _, window, cx| {
                on_click(this, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// `AddCreditsHistoryEntryTable`.
    fn entry_table(
        &self,
        e: &Entry,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<(&'static str, AnyElement)> {
        let mut rows: Vec<(&'static str, AnyElement)> = Vec::new();
        let person = |this: &Self, id, peer, cx: &mut Context<Self>| {
            (this.person_value(id, peer, lg(140.), cx))
                .unwrap_or_else(|| this.plain_value("Unknown User"))
        };
        let other = match e.other {
            Other::Peer(peer) => Some(peer),
            _ => None,
        };
        let commission = e.commission > 0 && e.commission < 1000;
        if commission {
            let percent = tdr_data::star_ref::percent(e.commission);
            if e.resale {
                let full = e.amount.value() / (1. - f64::from(e.commission) / 1000.);
                let full = Amount::stars(full.round() as i64);
                rows.push(("Full Price", self.stars_value(full, false, window)));
            }
            if e.resale || e.commission_amount.is_some() {
                rows.push(("Commission", self.plain_value(percent)));
            } else {
                let link = self.link_value(
                    "stars-reason",
                    "Affiliate Program".into(),
                    cx,
                    |this, _, _| {
                        if !crate::app_settings::hide_affiliate() {
                            this.layers.close_box();
                            this.open_settings_page(Page::Affiliate);
                        }
                    },
                );
                rows.push(("Reason", link));
            }
            if let Some(peer) = (e.affiliate).filter(|_| e.commission_amount.is_some() && !e.resale)
            {
                rows.push(("Affiliate", person(self, "stars-affiliate", peer, cx)));
            }
            if let Some(peer) = other {
                let label = if e.resale {
                    "To"
                } else if e.commission_amount.is_some() {
                    "Referred User"
                } else {
                    "Mini App"
                };
                rows.push((label, person(self, "stars-referred", peer, cx)));
            }
        }
        let peer = e.actor.or(other.filter(|_| !commission));
        if let Some(peer) = peer.filter(|_| !e.posts_search && e.giveaway.is_none()) {
            let label = if commission {
                "Referred User"
            } else if e.upgraded {
                "Gift From"
            } else if e.incoming || (e.resale && !e.incoming) {
                "From"
            } else {
                "Recipient"
            };
            let mut value = person(self, "stars-peer", peer, cx);
            let person_there = (self.person_item(peer, cx))
                .is_some_and(|i| i.kind == PeerKind::User && !i.is_saved);
            if e.gifted && !e.incoming && !e.resale && person_there {
                // The name takes its own width, a long one is cut before the button.
                let name = (self.person_item(peer, cx)).map(|i| i.name.clone());
                let own = text_width(window, &name.unwrap_or_default(), TEXT, FontWeight::NORMAL);
                let button = text_width(window, "send a gift", TEXT, FontWeight::NORMAL);
                let room = lg(140.) - button.ceil() - lg(18.);
                if let Some(cut) =
                    self.person_value("stars-peer", peer, (own.ceil() + 1.).min(room), cx)
                {
                    value = cut;
                }
                value = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(value)
                    .child(self.small_pill(
                        "stars-send-gift",
                        "send a gift".into(),
                        cx,
                        Some(|this: &mut Self, _, _: &mut Context<Self>| {
                            this.show_toast("The gift shop is not available yet.", None)
                        }),
                    ))
                    .into_any_element();
            }
            rows.push((label, value));
        }
        if let (Some(id), Some(peer)) = (e.message, other.filter(|p| p.kind == PeerKindOf::Channel))
        {
            let label = if e.reaction { "Message" } else { "Media" };
            let name =
                (self.person_item(peer, cx)).map_or_else(|| "Message".into(), |i| i.name.clone());
            let link = self.link_value("stars-message", name, cx, move |this, window, cx| {
                this.layers.hide_all();
                this.go_to_original(peer, Some(id), window, cx);
            });
            rows.push((label, link));
        }
        let via = match e.other {
            Other::AppStore => Some("App Store"),
            Other::PlayMarket => Some("Play Store"),
            Other::Ads => Some("Ads Platform"),
            Other::PremiumBot => Some("Premium Bot"),
            Other::Fragment if e.gifted => {
                rows.push(("From", self.plain_value("Unknown User")));
                None
            }
            Other::Fragment => Some("Fragment"),
            _ => None,
        };
        if let Some(via) = via {
            rows.push(("Via", self.plain_value(via)));
        }
        if let Some(post) = e.giveaway
            && let Some(peer) = other
        {
            rows.push(("From", person(self, "stars-giveaway", peer, cx)));
            let link = self.link_value(
                "stars-giveaway-post",
                "Giveaway".into(),
                cx,
                move |this, window, cx| {
                    this.layers.hide_all();
                    this.go_to_original(peer, Some(post), window, cx);
                },
            );
            let gift = format!("{} Stars", e.amount.abs().text());
            rows.push(("Gift", self.plain_value(gift)));
            rows.push(("Reason", link));
        }
        if e.subscription > 0 && !e.title.is_empty() {
            rows.push(("Reason", self.plain_value("Monthly subscription fee")));
        }
        if let Some(rest) = e.paid_rest {
            let full = e.amount.plus(rest);
            rows.push(("Full Price", self.stars_value(full, true, window)));
        }
        if e.premium_months > 0 {
            let text = match e.premium_months {
                12 => "1 year".into(),
                n => present::count_text(n, "month", "months"),
            };
            rows.push(("Duration", self.plain_value(text)));
        }
        if !e.id.is_empty() {
            let room = lg(364. - 48. - 91. - 2. * 13. - 22.);
            rows.push(("Transaction ID", self.transaction_id(&e.id, room, cx)));
        }
        if e.flood_skip > 0 {
            let text = grouped(i64::from(e.flood_skip));
            rows.push(("Messages", self.plain_value(text)));
        }
        rows.push(("Date", self.plain_value(present::date_and_time(e.date))));
        if let Some(date) = e.success_date.filter(|d| *d > 0) {
            let text = present::date_and_time(date);
            rows.push(("Transaction date", self.plain_value(text)));
        }
        if let Some(url) = e.success_url.clone().filter(|u| !u.is_empty()) {
            let shown = url.trim_start_matches("https://").to_string();
            let link = self.link_value("stars-url", shown, cx, move |this, window, cx| {
                this.open_hidden_url(&url, window, cx)
            });
            rows.push(("Transaction link", link));
        }
        if let Some((left, total)) = e.gift.as_ref().and_then(|g| g.availability()) {
            let text = format!("{} of {} left", grouped(left), grouped(total));
            rows.push(("Availability", self.plain_value(text)));
        }
        rows
    }

    /// The picture over the title.
    fn entry_picture(&self, e: &Entry, window: &Window, cx: &gpui::App) -> AnyElement {
        let once = |doc: i64, side: f32, skip: f32, space: f32| {
            div()
                .relative()
                .mt(px(20.))
                .w(px(side))
                .h(px(space))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(skip))
                        .child(super::gift_card::once(
                            doc,
                            lg(side),
                            i32::MIN,
                            self.gift_cards.started(),
                            true,
                            0,
                        )),
                )
                .into_any_element()
        };
        if let Some(gift) = &e.gift {
            return once(gift.doc, 120., -10., 115.);
        }
        if e.gifted || e.giveaway.is_some() || e.premium_months > 0 {
            let picture = if e.premium_months > 0 {
                Picture::Months(i64::from(e.premium_months))
            } else {
                Picture::Stars(e.amount.abs().whole)
            };
            return match self.gift_picture(picture) {
                Some(doc) => once(doc, 150., -40., 105.),
                None => div().mt(px(20.)).h(px(105.)).into_any_element(),
            };
        }
        let side = if e.photo.is_some() || !e.media.is_empty() {
            90.
        } else {
            60.
        };
        div()
            .mt(px(20.))
            .child(self.entry_userpic(e, side, window, cx))
            .into_any_element()
    }

    /// What is told between the amount and the table.
    fn entry_abouts(&self, e: &Entry, cx: &mut Context<Self>) -> Vec<Vec<Run>> {
        let mut out = Vec::new();
        if !e.description.is_empty() && e.gift.is_none() {
            out.push(vec![Run::new(e.description.clone())]);
        }
        if e.converted() && !e.resale {
            let stars = match e.amount.whole {
                1 => "1 Star".into(),
                n => format!("{} Stars", grouped(n)),
            };
            out.push(vec![
                Run::new("You got "),
                Run::new(stars).bold(),
                Run::new(" for this gift. "),
                self.url_link(
                    "More about stars >",
                    "https://telegram.org/blog/telegram-stars",
                    cx,
                ),
            ]);
        } else if e.gifted && e.gift.is_none() && e.premium_months == 0 {
            if e.incoming {
                out.push(vec![
                    Run::new("Use Stars to unlock content and services on Telegram. "),
                    self.examples_link(cx),
                ]);
            } else if let Some(item) = e.peer().and_then(|p| self.person_item(p, cx)) {
                out.push(vec![
                    Run::new("With Stars, "),
                    Run::new(self.short_name(&item)).bold(),
                    Run::new(" will be able to unlock content and services on Telegram.\n"),
                    self.examples_link(cx),
                ]);
            }
        }
        if e.paid_messages > 0 && e.incoming {
            let percent = tdr_data::star_ref::percent(1000 - e.paid_commission);
            out.push(vec![
                Run::new("You receive "),
                Run::new(percent).bold(),
                Run::new(" of the price that you charge for each incoming message. "),
                self.word_link("Change Fee \u{203a}", cx, |this, _, _| {
                    this.show_toast("This is not available yet.", None)
                }),
            ]);
        }
        out
    }

    /// `GenericCreditsEntryBox`.
    pub(super) fn render_star_entry(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX);
        let Some(e) = &self.stars.entry else {
            return div().into_any_element();
        };
        let (title, font) = (scale::font(16.), scale::font(TEXT));
        let unique = e.unique();
        let color = self.amount_color(e);
        let state = e.state().map(|state| {
            let small = scale::font(11.);
            let own = c(if e.refunded {
                p.box_text_fg_good
            } else if e.failed {
                p.attention_button_fg
            } else {
                p.credits_stroke
            });
            div()
                .px(px(6.))
                .rounded(px(4.))
                .bg(gpui::Rgba { a: 0.15, ..own })
                .text_size(small.size)
                .line_height(small.line_height())
                .text_color(own)
                .child(state)
        });
        let amount = (!e.amount.is_zero()).then(|| {
            div()
                .mt(px(if unique.is_some() { 14. } else { 5. }))
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(font.size)
                .line_height(font.line_height())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(color))
                .child(signed(e.amount))
                .child(self.star_sign(16., window))
                .children(state)
        });
        let head = match unique {
            Some(u) => self.unique_head(u, width, window, cx),
            None => {
                let name = self.entry_peer(e, cx);
                let lines = Lines {
                    size: 16.,
                    height: title.height / lg(1.),
                    room: width - lg(48.),
                    centered: true,
                    similar: false,
                };
                let text = Run::new(e.box_title(name.as_deref())).bold();
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(self.entry_picture(e, window, cx))
                    .child(
                        words::text("stars-entry-title", &[text], lines, window)
                            .mt(px(10.))
                            .text_color(c(p.window_bold_fg)),
                    )
            }
        };
        let lines = Lines {
            size: TEXT,
            height: LINE,
            room: width - lg(48.),
            centered: true,
            similar: false,
        };
        let abouts: Vec<_> = (self.entry_abouts(e, cx).iter().enumerate())
            .map(|(i, runs)| {
                words::text(format!("stars-about-{i}"), runs, lines, window)
                    .mt(px(6.))
                    .text_color(c(p.window_fg))
            })
            .collect();
        let rows = self.entry_table(e, window, cx);
        let terms = (!e.amount.is_zero()).then(|| {
            let runs = [
                Run::new("Review the "),
                self.url_link("Terms of Service", TERMS, cx),
                Run::new(" for Stars."),
            ];
            words::text("stars-review", &runs, lines, window)
                .mt(px(10.))
                .mb(px(4.))
                .text_color(c(p.window_sub_text_fg))
        });
        let body = div()
            .id("stars-entry")
            .min_h(gpui::px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.layers.community_scroll)
            .flex()
            .flex_col()
            .items_center()
            .child(head)
            .children(amount)
            .children(abouts)
            .child(self.gift_table(width, rows, None, window))
            .children(terms);
        self.gift_frame(width, window)
            .child(body)
            .child(self.gift_ok(width, window, cx))
            .into_any_element()
    }

    // ----- A subscription -----

    pub(super) fn render_star_subscription(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(BOX);
        let Some(s) = &self.stars.subscription else {
            return div().into_any_element();
        };
        let Some(item) = self.person_item(s.peer, cx).map(|i| i.into_owned()) else {
            return div().into_any_element();
        };
        let now = chrono::Utc::now().timestamp() as i32;
        let (title, font) = (scale::font(16.), scale::font(TEXT));
        let day = present::day_of(s.until)
            .map_or_else(String::new, |d| d.format("%B %-d, %Y").to_string());
        let photo = match &s.photo {
            Some(photo) => {
                self.media_ui.set_origin(None);
                let loc = photo.large().map(|size| photo.file(size));
                div()
                    .size(px(90.))
                    .child(self.cover_canvas(
                        loc,
                        None,
                        p.window_bg_over,
                        gpui::Corners::all(px(14.)),
                        false,
                        None,
                    ))
                    .into_any_element()
            }
            None => self.chat_userpic(60., &item),
        };
        let name = if s.title.is_empty() {
            "Subscription".to_string()
        } else {
            s.title.clone()
        };
        let label = match item.kind {
            PeerKind::Bot => "Bot",
            PeerKind::User => "Business",
            _ => "Subscription",
        };
        let mut rows: Vec<(&'static str, AnyElement)> = Vec::new();
        if let Some(value) = self.person_value("stars-sub-peer", s.peer, lg(150.), cx) {
            rows.push((label, value));
        }
        if !s.title.is_empty() && label != "Subscription" {
            rows.push(("Subscription", self.plain_value(s.title.clone())));
        }
        let since = present::date_and_time(s.until - s.period);
        rows.push(("Subscribed", self.plain_value(since)));
        let until = if s.until <= now {
            "Expired"
        } else if s.canceled {
            "Expires"
        } else {
            "Renews"
        };
        rows.push((until, self.plain_value(present::date_and_time(s.until))));
        let lines = Lines {
            size: TEXT,
            height: LINE,
            room: width - lg(48.),
            centered: true,
            similar: false,
        };
        let later = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
            this.show_toast("Managing subscriptions is not available yet.", None)
        };
        let about = div()
            .flex()
            .flex_col()
            .items_center()
            .mt(px(10.))
            .mb(px(4.));
        let (about, button) = if s.until <= now {
            (about, "Subscribe again")
        } else if s.canceled {
            let text = match s.canceled_by_bot {
                true => format!("{} has canceled your subscription.", item.name),
                false => "You have canceled your subscription.".into(),
            };
            let text = words::text("stars-canceled", &[Run::new(text)], lines, window);
            (
                about.child(text.text_color(c(p.attention_button_fg))),
                if s.can_join_again {
                    "Subscribe again"
                } else {
                    "Renew Subscription"
                },
            )
        } else {
            let text = format!(
                "If you cancel now, you will still be able to access your subscription until {day}."
            );
            let cancel = self.word_link("Cancel Subscription", cx, later);
            (
                about
                    .text_color(c(p.window_sub_text_fg))
                    .child(words::text("stars-keeps", &[Run::new(text)], lines, window))
                    .child(words::text("stars-cancel", &[cancel], lines, window).mt(px(6.))),
                "OK",
            )
        };
        let button = match button {
            "OK" => self.gift_ok(width, window, cx),
            text => self.box_wide_button(
                "stars-sub-again",
                text,
                None,
                (width, (22., 11., 22.)),
                window,
                cx,
                later,
            ),
        };
        let price = div()
            .mt(px(5.))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(font.size)
            .line_height(font.line_height())
            .text_color(c(p.window_sub_text_fg))
            .child(self.star_sign(16., window))
            .child(format!("{} / month", grouped(s.stars)));
        let body = div()
            .id("stars-subscription")
            .min_h(gpui::px(0.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .relative()
            .children(
                (s.until > now && !s.canceled && !s.canceled_by_bot)
                    .then(|| self.mini_stars("subscription-stars", width, GIFT_PHOTO, 2.)),
            )
            .child(div().mt(px(20.)).child(photo))
            .child(
                div()
                    .mt(px(10.))
                    .text_size(title.size)
                    .line_height(title.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.window_bold_fg))
                    .child(name),
            )
            .child(price)
            .child(self.gift_table(width, rows, None, window))
            .child(about);
        self.gift_frame(width, window)
            .child(body)
            .child(button)
            .into_any_element()
    }
}

fn loc_is_none(loc: &Option<tdr_data::media::FileLoc>) -> bool {
    loc.is_none()
}

/// What stands for a paid photo or video.
fn media_cover(media: &MediaView) -> (Option<tdr_data::media::FileLoc>, Option<(String, Vec<u8>)>) {
    match media {
        MediaView::Photo { photo, .. } => (
            photo.large().map(|s| photo.file(s)),
            (photo.stripped.clone()).map(|b| (format!("stripped:photo:{}", photo.id), b)),
        ),
        MediaView::Document { doc, .. } => (
            doc.thumb().map(|t| doc.thumb_file(t)),
            (doc.stripped.clone()).map(|b| (format!("stripped:doc:{}", doc.id), b)),
        ),
        _ => (None, None),
    }
}

/// The logo of the programs (`art/affiliate_logo.png`) `side` device pixels wide.
fn affiliate_logo(side: u32) -> std::sync::Arc<gpui::RenderImage> {
    use std::sync::{Arc, LazyLock, Mutex};
    type Made = Option<(u32, Arc<gpui::RenderImage>)>;
    static MADE: LazyLock<Mutex<Made>> = LazyLock::new(Default::default);
    let side = side.max(1);
    let mut made = MADE.lock().unwrap();
    if let Some((own, image)) = &*made
        && *own == side
    {
        return image.clone();
    }
    let bytes = include_bytes!("../../../../assets/tdesktop-art/affiliate_logo.png");
    let mut picture = image::load_from_memory(bytes)
        .expect("our own picture")
        .resize_exact(side, side, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let image = Arc::new(gpui::RenderImage::new(smallvec::smallvec![
        image::Frame::new(picture)
    ]));
    *made = Some((side, image.clone()));
    image
}

impl MainView {
    /// A button of the active color, `w` by `h`, `radius` round.
    pub(super) fn pill_button(
        &self,
        id: &'static str,
        label: impl IntoElement,
        (w, h, radius): (f32, f32, f32),
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        let p = self.palette();
        let over = self.hovered_button(id);
        let font = scale::font(TEXT);
        let high = lg(h);
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(gpui::px(w))
            .h(gpui::px(high))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(c(if over {
                p.active_button_bg_over
            } else {
                p.active_button_bg
            }))
            .cursor_pointer()
            .children(self.ripple_layer(id, w, high, p.active_button_bg_ripple, radius > 4.))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(font.size)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.active_button_fg))
                    .child(label),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_button_hover(id, *hovered);
                cx.notify();
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.press_button(id.into(), (w / 2., high / 2.));
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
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
    /// What the covers share (`Premium::TopBarAbstract`): its buttons, and it scrolls
    /// the page under it.
    #[allow(clippy::too_many_arguments)]
    fn cover_frame(
        &self,
        name: &'static str,
        (left, opacity, width, h): (f32, f32, f32, f32),
        (section, back_shown): (bool, bool),
        fg: (Color, Color),
        children: Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar: f32 = if section { 54. } else { 56. };
        let middle = |glyph| ((bar - icons::style_size(glyph).1) / 2.).floor();
        let back = back_shown.then(|| {
            self.icon_button(
                "cover-back",
                Icon::Back,
                (60., bar),
                Some((if section { 11. } else { 10. }, middle(Icon::Back))),
                if section {
                    ((6., 6.), 42.)
                } else {
                    ((6., 8.), 40.)
                },
                fg,
                window,
                cx,
                |this, _, _| this.settings_back(),
            )
        });
        let close = (!section).then(|| {
            self.icon_button(
                "cover-close",
                Icon::InfoClose,
                (48., bar),
                Some((5., middle(Icon::InfoClose))),
                ((0., 8.), 40.),
                fg,
                window,
                cx,
                |this, _, _| this.layers.hide_all(),
            )
        });
        div()
            .id(name)
            .occlude()
            .absolute()
            .top_0()
            .left(gpui::px(left))
            .w(gpui::px(width))
            .h(gpui::px(h))
            .opacity(opacity)
            .overflow_hidden()
            .children(children)
            .children(back.map(|b| div().absolute().top_0().left_0().child(b)))
            .children(close.map(|b| div().absolute().top_0().right_0().child(b)))
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, window, cx| {
                let delta = e.delta.pixel_delta(window.line_height());
                let handle = &this.layers.settings_scroll;
                let max = f32::from(handle.max_offset().height);
                let y = (f32::from(handle.offset().y) + f32::from(delta.y)).clamp(-max, 0.);
                handle.set_offset(gpui::point(handle.offset().x, gpui::px(y)));
                cx.notify();
            }))
            .into_any_element()
    }
}

/// The boxes of Telegram Stars.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StarsLayer {
    /// Stars given or received (`GiftedCreditsBox`).
    Gifted,
    /// A transaction of Stars, a subscription, the packages and the friends to give
    /// them to (`ui/stars.rs`).
    Entry,
    Subscription,
    Packages,
    Friends,
    /// "See Examples": mini apps, and how they are chosen (`ui/star_examples.rs`).
    Examples,
    TopApps,
}

impl StarsLayer {
    /// The box it stands over.
    pub(in crate::ui) fn under(self, layers: &mut crate::ui::layers::Layers) -> Option<LayerBox> {
        match self {
            Self::Packages if layers.packages_from_friends => {
                layers.packages_from_friends = false;
                Some(LayerBox::Stars(Self::Friends))
            }
            Self::TopApps => Some(LayerBox::Stars(Self::Examples)),
            Self::Examples => layers.under_examples.take(),
            _ => None,
        }
    }
}

impl MainView {
    pub(in crate::ui) fn render_stars_layer(
        &mut self,
        layer: StarsLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            StarsLayer::Gifted => self.render_gifted_stars(window, cx),
            StarsLayer::Entry => self.render_star_entry(window, cx),
            StarsLayer::Subscription => self.render_star_subscription(window, cx),
            StarsLayer::Packages => self.render_star_packages(window, cx),
            StarsLayer::Friends => self.render_star_friends(window, cx),
            StarsLayer::Examples => self.render_star_examples(window, cx),
            StarsLayer::TopApps => self.render_top_apps(window, cx),
        }
    }
}
