//! "See Examples" of what Stars are for: the grossing mini apps
//! (`Dialogs::StarsExamplesBox`) and how they are chosen (`PopularAppsAboutBox`).

use crate::ui::StarsLayer;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use super::info::words::{self, Lines, Run};
use super::layers::LayerBox;
use super::{MainView, c};
use crate::bridge::DialogItem;
use crate::bridge::stars::Request;
use crate::one_line::one_line;
use crate::scale::{self, lg, px};

/// `boxWideWidth`, `boxMaxListHeight`, `peerListBox.item`.
const WIDTH: f32 = 364.;
const LIST_H: f32 = 600.;
const ROW: f32 = 56.;
const PHOTO: f32 = 42.;
const PHOTO_AT: (f32, f32) = (16., 7.);
const NAME_AT: (f32, f32) = (74., 9.);
const STATUS_TOP: f32 = 29.;
/// `boxWidth` of the inform box.
const ABOUT_WIDTH: f32 = 320.;
const WEB_APPS: &str = "https://core.telegram.org/bots/webapps#launching-the-main-mini-app";

impl MainView {
    pub(super) fn examples_link(&self, cx: &mut Context<Self>) -> Run {
        self.word_link("See Examples \u{203a}", cx, |this, _, _| {
            this.layers.under_examples = this.layers.current_box();
            this.layers.examples_scroll = Default::default();
            if this.stars.examples.as_ref().is_none_or(Vec::is_empty) {
                this.stars.examples = None;
                this.ask_stars(Request::Examples);
            }
            this.layers
                .show_layer(LayerBox::Stars(StarsLayer::Examples));
        })
    }

    pub(super) fn render_star_examples(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let width = lg(WIDTH);
        let font = scale::font(13.);
        let list = self.stars.examples.as_deref().unwrap_or_default();
        let body = if list.is_empty() {
            let text = match self.stars.examples {
                Some(_) => "Nothing found.",
                None => "Loading...",
            };
            div()
                .h(px(200.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(font.size)
                .text_color(c(p.window_sub_text_fg))
                .child(text)
                .into_any_element()
        } else {
            let which = [
                Run::new("Which apps are included here? "),
                self.word_link("Learn >", cx, |this, _, _| {
                    this.layers.show_layer(LayerBox::Stars(StarsLayer::TopApps))
                }),
            ];
            let rows = list
                .iter()
                .enumerate()
                .map(|(i, d)| self.example_row(i, d, width, window, cx))
                .collect::<Vec<_>>();
            let view_h = f32::from(window.viewport_size().height);
            div()
                .id("star-examples")
                .max_h(gpui::px(lg(LIST_H).min((view_h - lg(190.)).max(lg(ROW)))))
                .overflow_y_scroll()
                .track_scroll(&self.layers.examples_scroll)
                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                .flex()
                .flex_col()
                .child(div().flex_none().h(px(4.)))
                .children(rows)
                .child(div().flex_none().h(px(4.)))
                .child(
                    // `dialogsPopularAppsPadding`.
                    div()
                        .flex_none()
                        .px(px(10.))
                        .pt(px(8.))
                        .pb(px(12.))
                        .bg(c(p.box_divider_bg))
                        .text_color(c(p.window_sub_text_fg))
                        .child(words::text(
                            "examples-which",
                            &which,
                            Lines {
                                size: 13.,
                                height: 18.,
                                room: width - 2. * lg(10.),
                                centered: false,
                                similar: false,
                            },
                            window,
                        )),
                )
                .into_any_element()
        };
        let close = self.box_button(
            "examples-close",
            "Close",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        let body = div()
            .flex()
            .flex_col()
            .child(self.box_title("Examples"))
            .child(body);
        self.box_frame(WIDTH, body, vec![close]).into_any_element()
    }

    fn example_row(
        &self,
        i: usize,
        item: &DialogItem,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id: gpui::SharedString = format!("star-example-{i}").into();
        let over = self.hovered_button(&id);
        let font = scale::font(13.);
        let name_font = scale::font(14.);
        let room = width - lg(NAME_AT.0) - lg(PHOTO_AT.0);
        let (peer, app) = (item.peer, item.extra.main_app);
        let name = id.clone();
        div()
            .id(id)
            .flex_none()
            .relative()
            .w_full()
            .h(px(ROW))
            .cursor_pointer()
            .when(over, |d| d.bg(c(p.window_bg_over)))
            .child(
                div()
                    .absolute()
                    .left(px(PHOTO_AT.0))
                    .top(px(PHOTO_AT.1))
                    .child(self.chat_userpic(PHOTO, item)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(NAME_AT.0))
                    .top(px(NAME_AT.1))
                    .w(gpui::px(room))
                    .text_size(name_font.size)
                    .line_height(name_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(p.contacts_name_fg))
                    .child(self.name_sized(
                        (&item.name, item.badge, item.verification),
                        14.,
                        false,
                        2.,
                        window,
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(NAME_AT.0))
                    .top(px(STATUS_TOP))
                    .w(gpui::px(room))
                    .text_size(font.size)
                    .line_height(font.line_height())
                    .text_color(c(if over {
                        p.contacts_status_fg_over
                    } else {
                        p.contacts_status_fg
                    }))
                    .child(one_line(item.status.clone())),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.button_hovered = Some(name.clone());
                } else if this.button_hovered.as_ref() == Some(&name) {
                    this.button_hovered = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                if app {
                    this.open_mini_app();
                } else {
                    this.layers.close_box();
                    this.show_peer_info(peer, cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn render_top_apps(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let about = [
            Run::new(
                "This catalogue ranks mini apps based on their daily revenue, measured in Stars. \
                 To be listed, developers must set their main mini apps in ",
            ),
            self.url_link("@botfather", "https://t.me/botfather", cx),
            Run::new(" (as described "),
            self.url_link("here", WEB_APPS, cx),
            Run::new("), have over "),
            Run::new("1,000").bold(),
            Run::new(" daily users, and earn a daily revenue above "),
            Run::new("1,000").bold(),
            Run::new(" Stars, based on the weekly average."),
        ];
        let lines = Lines {
            size: 14.,
            height: 22.,
            room: lg(ABOUT_WIDTH) - 2. * lg(24.),
            centered: false,
            similar: false,
        };
        let body = div()
            .flex()
            .flex_col()
            .child(self.box_title("Top Mini Apps"))
            .child(
                div()
                    .px(px(24.))
                    .pt(px(4.))
                    .pb(px(16.))
                    .text_color(c(p.box_text_fg))
                    .child(words::text("top-apps", &about, lines, window)),
            );
        let ok = self.box_button(
            "top-apps-ok",
            "Understood",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        self.box_frame(ABOUT_WIDTH, body, vec![ok])
            .into_any_element()
    }
}
