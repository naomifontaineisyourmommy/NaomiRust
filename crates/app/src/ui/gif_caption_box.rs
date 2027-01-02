//! "Send GIF with caption" (`SendGifWithCaptionBox`): the GIF, its "⋮" menu ("Hide with
//! Spoiler"), the caption with the emoji panel of its own, "Send" with the send menu.

use crate::ui::EmojiLayer;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Corners, Entity, Focusable, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point,
    StatefulInteractiveElement, Styled, Window, canvas, div, point, px as gpx,
};
use tdr_data::media::{DocRef, MediaView};
use tdr_data::stickers::{Known, Options, Outgoing};

use super::layers::LayerBox;
use super::{MainView, c};
use crate::icons::{Icon, icon};
use crate::popup_menu::{Entry, MenuAction, PanelAct, PopupMenu};
use crate::scale::{self, lg, px};
use crate::text_input::{FieldMenu, Submit, SubmitEmpty, TextInput};

/// boxWidth, boxRowPadding.
const WIDTH: f32 = 320.;
const ROW_PADDING: f32 = 24.;
/// defaultComposeFilesField.
const FIELD_TOP: f32 = 26.;
const FIELD_RIGHT: f32 = 31.;
const FIELD_BOTTOM: f32 = 4.;
const FIELD_MAX: f32 = 128.;
const LABEL_TOP: f32 = 4.;
/// boxAttachEmoji, sendGifWithCaptionEmojiPosition.
const EMOJI_SIDE: f32 = 30.;
const EMOJI_TOP: f32 = 23.;
/// editMediaButtonSize, sendBoxAlbumGroupSkip.
const MORE_SIZE: f32 = 32.;
const MORE_SKIP: f32 = 5.;
const BOX_MARGIN: f32 = 10.;
/// The buttons, the title and the field under and over the picture.
const AROUND: f32 = 210.;

pub(super) struct GifCaption {
    doc: Arc<DocRef>,
    field: Entity<TextInput>,
    spoiler: bool,
    silent: bool,
    sent: bool,
    focus_pending: bool,
    /// The emoji button's place in the window.
    emoji_at: Rc<Cell<Bounds<Pixels>>>,
    emoji_over: bool,
}

impl MainView {
    /// The message field's text becomes the caption; it comes back when the box is
    /// closed without sending.
    pub(super) fn open_gif_caption(
        &mut self,
        doc: Arc<DocRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let palette = self.palette();
        let (text, tags) = {
            let input = self.input.read(cx);
            (input.text(), input.tags())
        };
        let field = cx.new(|cx| {
            let mut field = TextInput::new("", palette, cx);
            field.set_max_height(FIELD_MAX);
            field.set_text_with_tags(text, tags, cx);
            let end = field.text().len();
            field.set_cursor(end, cx);
            field
        });
        cx.observe(&field, |_: &mut Self, _, cx| cx.notify())
            .detach();
        cx.subscribe(&field, |this: &mut Self, _, e: &Submit, cx| {
            let entities = crate::text_input::out_entities_with(&e.text, &e.tags, &e.languages);
            let over = this.caption_over(&e.text, cx);
            if over > 0 {
                let characters = if over == 1 { "character" } else { "characters" };
                this.show_toast(
                    &format!(
                        "You've reached the message text limit. \
                         Please make the text shorter by {over} {characters}."
                    ),
                    None,
                );
                if let Some(b) = &this.gif_caption {
                    let (text, tags) = (e.text.clone(), e.tags.clone());
                    b.field
                        .update(cx, |f, cx| f.set_text_with_tags(text, tags, cx));
                }
                return;
            }
            this.gif_caption_done(e.text.clone(), entities, cx);
        })
        .detach();
        cx.subscribe(&field, |this: &mut Self, _, _: &SubmitEmpty, cx| {
            this.gif_caption_done(String::new(), Vec::new(), cx);
        })
        .detach();
        cx.subscribe(&field, |this: &mut Self, field, e: &FieldMenu, cx| {
            this.open_field_menu_for(Some(field), e.0, cx);
            cx.notify();
        })
        .detach();
        window.focus(&field.focus_handle(cx));
        self.emoji_panel.hide_after_sending();
        self.gif_caption = Some(GifCaption {
            doc,
            field,
            spoiler: false,
            silent: false,
            sent: false,
            focus_pending: true,
            emoji_at: Rc::default(),
            emoji_over: false,
        });
        self.layers
            .show_layer(LayerBox::Emoji(EmojiLayer::GifCaption));
    }

    /// How much longer a caption is than `PremiumLimits::captionLengthCurrent`.
    pub(super) fn caption_over(&self, text: &str, cx: &Context<Self>) -> i64 {
        let limit = tdr_data::send_files::caption_limit(self.have_premium(cx));
        text.encode_utf16().count() as i64 - limit as i64
    }

    /// The "Send" button, or its menu's "Send without sound".
    pub(super) fn send_gif_caption(
        &mut self,
        silent: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(b) = self.gif_caption.as_mut().filter(|b| !b.sent) {
            b.silent = silent;
            let field = b.field.clone();
            field.update(cx, |f, cx| f.submit(cx));
        }
    }

    fn gif_caption_done(
        &mut self,
        caption: String,
        entities: Vec<tdr_data::OutEntity>,
        cx: &mut Context<Self>,
    ) {
        let Some(b) = self.gif_caption.as_mut().filter(|b| !b.sent) else {
            return;
        };
        b.sent = true;
        let (doc, spoiler, silent) = (b.doc.clone(), b.spoiler, b.silent);
        self.layers.hide_layer();
        self.set_draft_text(String::new(), Vec::new(), cx);
        self.gifs.sent(&doc);
        self.send_media(
            Outgoing::Document {
                known: Known::gif(&doc),
                caption,
                entities,
            },
            MediaView::Document {
                doc: (*doc).clone(),
                spoiler,
            },
            Options {
                silent,
                effect: None,
                spoiler,
            },
        );
        cx.notify();
    }

    pub(super) fn toggle_caption_spoiler(&mut self) {
        if let Some(b) = &mut self.gif_caption {
            b.spoiler = !b.spoiler;
        }
    }

    /// The box is gone: what was written without sending is the field's again.
    pub(super) fn gif_caption_settled(&mut self, cx: &mut Context<Self>) {
        let shown = |b: Option<LayerBox>| b == Some(LayerBox::Emoji(EmojiLayer::GifCaption));
        if self.gif_caption.is_none() || shown(self.layers.current()) {
            return;
        }
        self.emoji_panel.leave_box();
        if shown(self.layers.drawn()) {
            return;
        }
        if let Some(b) = self.gif_caption.take().filter(|b| !b.sent) {
            let field = b.field.read(cx);
            let (text, tags) = (field.text(), field.tags());
            if !text.is_empty() {
                self.set_draft_text(text, tags, cx);
            }
        }
    }

    fn open_caption_menu(&mut self, at: Point<Pixels>, from_button: bool) {
        let spoiler = self.gif_caption.as_ref().is_some_and(|b| b.spoiler);
        let entries = vec![Entry::checked(
            "Hide with Spoiler",
            Icon::MenuSpoiler,
            MenuAction::Panel(PanelAct::CaptionSpoiler),
            spoiler,
        )];
        let menu = PopupMenu::new(entries, true, at);
        self.open_popup(if from_button {
            menu.top_right_origin()
        } else {
            menu
        });
    }

    pub(super) fn render_gif_caption(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let Some(b) = &mut self.gif_caption else {
            return div().into_any_element();
        };
        let field = b.field.clone();
        if std::mem::take(&mut b.focus_pending) {
            window.focus(&field.focus_handle(cx));
        }
        let (doc, spoiler, emoji_at, emoji_over) =
            (b.doc.clone(), b.spoiler, b.emoji_at.clone(), b.emoji_over);
        // The picture, as wide as the box lets it.
        let w = lg(WIDTH) - 2. * lg(ROW_PADDING);
        let h = (w * doc.h.max(1) as f32 / doc.w.max(1) as f32).round();
        let room = f32::from(window.viewport_size().height)
            - lg(super::TITLE_HEIGHT)
            - 2. * lg(BOX_MARGIN)
            - lg(AROUND);
        self.media_ui.set_origin(None);
        let playing = (!spoiler).then(|| self.gif_cell(&doc, (w, h))).flatten();
        let picture = playing.unwrap_or_else(|| {
            let stripped = (doc.stripped.clone()).map(|b| (format!("stripped:doc:{}", doc.id), b));
            self.cover_canvas(
                doc.thumb().map(|t| doc.thumb_file(t)),
                stripped,
                p.window_bg_over,
                Corners::default(),
                spoiler,
                None,
            )
        });
        let particles = spoiler.then(|| {
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    let frame = crate::spoiler::current_frame();
                    let white = tdr_theme::Color(0xffff_ffff);
                    crate::spoiler::fill(bounds, bounds.origin, white, frame, window);
                    crate::spoiler::schedule();
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let more = div()
            .id("gif-caption-more")
            .absolute()
            .top(px(MORE_SKIP))
            .right(px(MORE_SKIP))
            .size(px(MORE_SIZE))
            .rounded(px(MORE_SIZE / 2.))
            .bg(c(p.video_play_icon_bg))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(icon(Icon::SendMediaMore, p.video_play_icon_fg, window))
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                this.open_caption_menu(e.position(), true);
                cx.stop_propagation();
                cx.notify();
            }));
        let picture = div()
            .id("gif-caption-scroll")
            .max_h(gpx(room.max(lg(80.))))
            .overflow_y_scroll()
            .child(
                div()
                    .id("gif-caption-picture")
                    .relative()
                    .flex_none()
                    .w(gpx(w))
                    .h(gpx(h))
                    .child(div().absolute().top_0().left_0().size_full().child(picture))
                    .children(particles)
                    .child(more)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.open_caption_menu(e.position, false);
                            cx.notify();
                        }),
                    ),
            );

        let look = CaptionLook {
            id: "gif-caption-emoji",
            width: w,
            font: 14.,
            emoji_top: EMOJI_TOP,
            emoji_at,
            emoji_over,
        };
        let caption = self
            .render_caption_field(&field, look, window, cx, |this, over, cx| {
                if let Some(b) = &mut this.gif_caption {
                    b.emoji_over = over;
                    let (field, at) = (b.field.clone(), b.emoji_at.get());
                    this.box_emoji_hovered(over, field, at, cx);
                }
            })
            .mt(px(8.));
        let title = self.box_title("Send GIF with caption");
        let body = div()
            .flex()
            .flex_col()
            .child(title)
            .child(div().px(px(ROW_PADDING)).child(picture).child(caption));
        let send = self
            .box_button(
                "gif-caption-send",
                "Send",
                false,
                window,
                cx,
                |this, w, cx| {
                    this.send_gif_caption(false, w, cx);
                },
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    let saved =
                        (this.selected.and_then(|p| this.chat_item(p))).is_some_and(|c| c.is_saved);
                    let (later, mut entries) = if saved {
                        ("Set a reminder", Vec::new())
                    } else {
                        let silent = MenuAction::Panel(PanelAct::CaptionSilent);
                        let entry = Entry::action("Send without sound", Icon::MenuMute, silent);
                        ("Schedule message", vec![entry])
                    };
                    entries.push(Entry::action(later, Icon::MenuCalendar, MenuAction::None));
                    this.open_popup(PopupMenu::new(entries, true, e.position));
                    cx.notify();
                }),
            );
        let cancel = self.box_button(
            "gif-caption-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        self.box_frame(WIDTH, body, vec![send, cancel])
            .into_any_element()
    }

    /// The caption of a box: its label, the field and the emoji button, which opens the
    /// panel over the box (`hover`).
    pub(super) fn render_caption_field(
        &self,
        field: &Entity<TextInput>,
        look: CaptionLook,
        window: &Window,
        cx: &mut Context<Self>,
        hover: fn(&mut Self, bool, &mut Context<Self>),
    ) -> gpui::Div {
        let p = self.palette();
        // The field: its label over the text while it is active or not empty.
        let active = field.focus_handle(cx).is_focused(window);
        let empty = field.read(cx).is_empty();
        let up = active || !empty;
        let label = scale::font(if up { 12.6 } else { 14. });
        let text = scale::font(look.font);
        let line_h = if active { 2. } else { 1. };
        let smile = if look.emoji_over || self.emoji_panel.in_box() {
            p.history_compose_icon_fg_over
        } else {
            p.history_compose_icon_fg
        };
        div()
            .relative()
            .w(gpx(look.width))
            .pt(px(FIELD_TOP))
            .pl(px(1.))
            .pr(px(FIELD_RIGHT))
            .pb(px(FIELD_BOTTOM + 2.))
            .cursor_text()
            .text_size(text.size)
            .line_height(text.line_height())
            .on_mouse_down(MouseButton::Left, {
                let field = field.clone();
                move |_, window, cx| {
                    window.prevent_default();
                    window.focus(&field.focus_handle(cx));
                }
            })
            .child(
                div()
                    .absolute()
                    .left(px(1.))
                    .top(px(if up { LABEL_TOP } else { FIELD_TOP }))
                    .text_size(label.size)
                    .line_height(label.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(if active {
                        p.window_active_text_fg
                    } else {
                        p.window_sub_text_fg
                    }))
                    .child("Caption"),
            )
            .child(field.clone())
            .child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .w_full()
                    .h(px(line_h))
                    .bg(c(if active {
                        p.active_line_fg
                    } else {
                        p.input_border_fg
                    })),
            )
            .child(
                div()
                    .id(look.id)
                    .absolute()
                    .right_0()
                    .top(px(look.emoji_top))
                    .size(px(EMOJI_SIDE))
                    .cursor_pointer()
                    .child(emoji_button(smile, look.emoji_at, window))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        hover(this, *over, cx);
                        cx.notify();
                    })),
            )
    }
}

/// How a box's caption looks: the emoji button's id and place, the text's font.
pub(super) struct CaptionLook {
    pub(super) id: &'static str,
    pub(super) width: f32,
    pub(super) font: f32,
    pub(super) emoji_top: f32,
    pub(super) emoji_at: Rc<Cell<Bounds<Pixels>>>,
    pub(super) emoji_over: bool,
}

/// `EmojiButton::paintEvent`: the smile in the middle, the circle around it.
fn emoji_button(
    color: tdr_theme::Color,
    at: Rc<Cell<Bounds<Pixels>>>,
    window: &Window,
) -> AnyElement {
    let s = scale::get();
    let w = (crate::icons::icon_width(Icon::InputSmile, window) * s).round();
    let h = (crate::icons::icon_height(Icon::InputSmile, window) * s).round();
    let side = scale::device(EMOJI_SIDE);
    let (x, y) = (((side - w) / 2.).floor(), ((side - h) / 2.).floor());
    let (skip_x, skip_y) = ((w / 4.).floor(), (h / 4.).floor());
    let size = (w - 2. * skip_x) / s;
    div()
        .relative()
        .size_full()
        .child(
            div()
                .absolute()
                .left(gpx(x / s))
                .top(gpx(y / s))
                .child(icon(Icon::InputSmile, color, window)),
        )
        .child(
            canvas(
                move |bounds, _, _| at.set(bounds),
                move |bounds, _, window, _| {
                    let circle = Bounds::new(
                        point(
                            bounds.left() + gpx((x + skip_x) / s),
                            bounds.top() + gpx((y + skip_y) / s),
                        ),
                        gpui::size(gpx(size), gpx(size)),
                    );
                    super::chrome::paint_arc(circle, size, 1.5, (0., 5760.), color, window);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}
