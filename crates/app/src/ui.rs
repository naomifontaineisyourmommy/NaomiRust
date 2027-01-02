//! The main window: custom title bar, chat list on the left, the open chat on the right.
//!
//! Sizes follow tdesktop's styles (`dialogs.style`, `ui/chat/chat.style`,
//! `chat_helpers.style`, `window/window.style`, `lib_ui/ui/widgets/widgets.style`),
//! colors come from its palette (`tdr-theme`), icons from its resources (`icons`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, ListAlignment, ListOffset,
    ListState, MouseButton, Pixels, RenderImage, Rgba, SharedString, TextRun, WeakEntity, Window,
    WindowControlArea, canvas, div, font, img, linear_color_stop, linear_gradient, list, point,
    prelude::*, rgba,
};
use tdr_data::describe::PeerKind as ChatKind;
use tdr_data::tdr_storage::PeerKey;
use tdr_theme::{Color, Palette};
use tokio::sync::mpsc;

use crate::bridge::{Command, DialogItem, FolderItem, MessageItem, Update};
use crate::icons::{Icon, icon, icon_width};
use crate::one_line::one_line;
use crate::placement::{COLUMN_MIN_LEFT, COLUMN_MIN_MAIN, Columns};
use crate::present;
use crate::scale::{self, dpx, lg, px};
use crate::text_input::{EmptyArrow, FieldMenu, Submit, TagSpan, TextInput};

pub(crate) use chrome::paint_radial;

mod ai_compose;
mod archive;
pub(crate) mod article;
mod autoscroll;
mod bot_commands;
mod bot_keyboard;
mod calls_settings;
mod cards;
mod chat_rows;
mod chat_switch;
mod chrome;
mod community;
mod corner_reaction;
mod country_box;
mod dates;
mod devices;
mod dictation;
mod dictation_header;
mod dissolve;
mod downloads;
mod emoji_panel;
mod emoji_preview;
mod emoji_set_box;
mod emoji_suggest_box;
mod focus;
mod forward_options;
mod gif_caption_box;
mod gifs_panel;
mod gift_card;
mod important_tooltip;
mod info;
mod interface_scale;
mod kira;
mod layers;
mod live_effects;
mod live_text;
mod main_menu;
mod media;
mod media_flight;
mod media_list;
mod menus;
mod message_actions;
mod message_text;
mod panel_search;
mod panel_send;
mod pinned_bar;
mod polls;
mod premium;
mod premium_fx;
mod reactions;
mod reactions_panel;
mod record_bar;
mod reply_box;
mod search;
mod search_in;
mod selection;
mod send_action;
mod send_as_box;
mod send_effects;
mod send_flight;
mod settings;
mod share_box;
mod skeleton;
mod star_chart;
mod star_ref;
pub(crate) use star_ref::StarRefAct;
mod stars;
mod status_panel;
mod stickers_panel;
mod stories;
mod threads;
mod todo;
mod transcripts;
mod userpics;

pub(crate) use info::{ListAct, Place};
pub(crate) use media_list::{ListId, RowAct};
pub(crate) use search::SearchAct;

gpui::actions!(main_view, [Escape, SearchHere]);

/// Window-wide keys (the text field's own keys are in `text_input::bind_keys`).
/// Ctrl+C anywhere copies selected message text; in the text field it copies the
/// field's selection, or bubbles up here when the field has none.
pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("escape", Escape, None),
        gpui::KeyBinding::new("secondary-f", SearchHere, None),
        gpui::KeyBinding::new("secondary-c", crate::text_input::Copy, None),
    ]);
}

// widgets.style: windowTitleHeight, windowTitleButtonWidth
pub(crate) const TITLE_HEIGHT: f32 = 24.;
const TITLE_BUTTON_WIDTH: f32 = 36.;
// dialogs.style: defaultDialogRow
const DIALOG_ROW_HEIGHT: f32 = 62.;
const DIALOG_PHOTO: f32 = 46.;
const DIALOG_PADDING_X: f32 = 10.;
const DIALOG_PADDING_Y: f32 = 8.;
const TOP_BAR_HEIGHT: f32 = 54.;
// dialogs.style: dialogsChatTypeSkip, dialogsUnread*
const CHAT_TYPE_SKIP: f32 = 3.;
/// `emojiSize`: the third-party verification icon's square.
const VERIFICATION_SIZE: f32 = 18.;
const UNREAD_HEIGHT: f32 = 19.;
const UNREAD_PADDING: f32 = 5.;
// window.style: adaptiveChatWideWidth
const CHAT_WIDE_WIDTH: f32 = 880.;
// chat.style: historyResizeWidth (the column edge you drag)
const RESIZE_WIDTH: f32 = 6.;
// chat.style
const MSG_MAX_WIDTH: f32 = 430.;
const MSG_PADDING_X: f32 = 11.;
const MSG_PADDING_Y: f32 = 8.;
const MSG_RADIUS_LARGE: f32 = 16.; // bubbleRadiusLarge
const MSG_RADIUS_SMALL: f32 = 6.; // bubbleRadiusSmall = roundRadiusLarge
const MSG_MARGIN_TOP: f32 = 6.;
const MSG_MARGIN_TOP_ATTACHED: f32 = 0.;
const MSG_SIDE: f32 = 16.;
const MSG_MARGIN_FAR: f32 = 56.;
const MSG_PHOTO_SIZE: f32 = 33.;
const MSG_PHOTO_SKIP: f32 = 40.;
/// A wide chat lays everything out in a column this wide at its left edge
/// (`HistoryView::WideChatWidth`: msgMaxWidth + 2 msgPhotoSkip + 2 msgMargin.left).
const WIDE_CHAT_COLUMN: f32 = MSG_MAX_WIDTH + 2. * MSG_PHOTO_SKIP + 2. * MSG_SIDE;
// msgServicePadding, msgServiceMargin
const SERVICE_PADDING_X: f32 = 12.;
const SERVICE_PADDING_TOP: f32 = 3.;
const SERVICE_PADDING_BOTTOM: f32 = 4.;
const SERVICE_MARGIN_TOP: f32 = 10.;
const SERVICE_MARGIN_BOTTOM: f32 = 2.;
/// `msgServiceMargin`'s sides.
const SERVICE_MARGIN_X: f32 = 10.;
// historyUnreadBarHeight, historyUnreadBarMargin
const UNREAD_BAR_HEIGHT: f32 = 32.;
const UNREAD_BAR_MARGIN: f32 = 8.;
// chat.style: msgDateSpace, msgDateDelta, historySendStateSpace,
// historySendStatePosition, msgShadow
const MSG_DATE_SPACE: f32 = 12.;
const MSG_DATE_DELTA_X: f32 = 2.;
const MSG_DATE_DELTA_Y: f32 = 5.;
const SEND_STATE_SPACE: f32 = 24.;
const SEND_STATE_X: f32 = -17.;
const SEND_STATE_Y: f32 = -19.;
const MSG_SHADOW: f32 = 2.;
const MSG_MARGIN_BOTTOM: f32 = 2.;
/// `historyPaddingBottom`.
const LIST_PADDING: f32 = 8.;
/// Messages of one author closer than this are drawn as a group
/// (tdesktop: `kAttachMessageToPreviousSecondsDelta`).
const ATTACH_SECONDS: i32 = 900;
// chat_helpers.style: historyToDown*
const TO_DOWN_WIDTH: f32 = 52.;
const TO_DOWN_HEIGHT: f32 = 62.;
const TO_DOWN_RIGHT: f32 = 12.;
const TO_DOWN_BOTTOM: f32 = 10.;
const TO_DOWN_ICON_TOP: f32 = 10.;
const TO_DOWN_SHOWN_AFTER: f32 = 480.;
/// `historyToDownBadgeSize`.
const TO_DOWN_BADGE_SIZE: f32 = 22.;
/// The chat list's "scroll to top" button sits this far above the list's bottom
/// (`connectingMargin.top`).
const TO_UP_BOTTOM: f32 = 2.;
// ScrollArea styles: deltax/deltat/deltab and minHeight are shared; width and round
// differ (`historyScroll` in the chat, `defaultScrollArea` in the chat list).
const SCROLL_DELTA: f32 = 3.;
const SCROLL_MIN_BAR: f32 = 20.;
const SCROLL_HIDE_AFTER: Duration = Duration::from_millis(1000);
// basic.style: fsize
const FONT_SIZE: f32 = 13.;
/// `msgDateFont` and `dialogsDateFont`: font(13px).
const DATE_FONT_SIZE: f32 = 13.;
/// `dialogsUnreadFont`: font(12px bold).
const UNREAD_FONT_SIZE: f32 = 12.;
// dialogs.style: defaultDialogRow nameLeft / nameTop / textTop, dialogsDateSkip,
// dialogsSendStateSkip, dialogsUnreadPadding
const DIALOG_NAME_LEFT: f32 = 68.;
const DIALOG_NAME_TOP: f32 = 10.;
const DIALOG_TEXT_TOP: f32 = 34.;
const DIALOG_DATE_SKIP: f32 = 5.;
const DIALOG_SEND_STATE_SKIP: f32 = 20.;
const FONT_FAMILY: &str = "Open Sans";
/// Ask for older messages when the top of the list is this close (in items).
const LOAD_OLDER_THRESHOLD: usize = 3;

fn c(color: Color) -> Rgba {
    rgba(color.rgba())
}

/// Width of the longest line of `text` when laid out without wrapping.
pub(crate) fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut f = font(FONT_FAMILY);
    f.weight = weight;
    text.split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let run = TextRun {
                len: line.len(),
                font: f.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .layout_line(line, px(size), &[run], None)
                    .width,
            )
        })
        .fold(0., f32::max)
}

/// A chat's icon before its name and the icon's offset (`ChatTypeIcon`).
fn chat_type_icon(item: &DialogItem) -> Option<(Icon, f32)> {
    match item.kind {
        _ if item.extra.community.is_some() => Some((Icon::ChatForum, 1.)),
        ChatKind::Group if item.rights.forum => Some((Icon::ChatForum, 1.)),
        ChatKind::Group => Some((Icon::ChatGroup, 1.)),
        ChatKind::Channel => Some((Icon::ChatChannel, 3.)),
        ChatKind::Bot => Some((Icon::ChatBot, 1.)),
        ChatKind::User => None,
    }
}

/// The colors of what stands by a name: the verified star and its check, the
/// Premium star, one-colored statuses and the verifications.
#[derive(Clone, Copy)]
struct BadgeColors {
    star: tdr_theme::Color,
    check: tdr_theme::Color,
    status: tdr_theme::Color,
}

/// The verification's icon in its square, `shift` to the side, and the width
/// it takes with `skip` after it (`CreateBotVerifiedEmoji`).
fn verification_icon(id: i64, color: tdr_theme::Color, shift: f32, skip: f32) -> (gpui::Div, f32) {
    let outer = scale::device(VERIFICATION_SIZE);
    let inner = (outer * 0.88).round();
    let inset = ((outer - inner) / 2.).floor() / scale::get();
    let width = outer / scale::get() + lg(skip);
    let color: gpui::Hsla = c(color).into();
    let icon = div()
        .flex_none()
        .w(gpui::px(width))
        .h(gpui::px(outer / scale::get()))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let at = point(
                        bounds.origin.x + gpui::px(shift + inset),
                        bounds.origin.y + gpui::px(inset),
                    );
                    crate::custom_emoji::paint_still_colored(id, at, inner as u32, color, window);
                },
            )
            .size_full(),
        );
    (icon, width)
}

/// [`text_width`] with emoji as the images they are drawn as (`emoji::shape_text`).
pub(crate) fn text_width_emoji(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut f = font(FONT_FAMILY);
    f.weight = weight;
    let emoji = crate::emoji::find_all(text);
    if emoji.is_empty() {
        return text_width(window, text, size, weight);
    }
    let run = TextRun {
        len: text.len(),
        font: f,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let (display, runs) = crate::emoji::shape_text(text, 0, &emoji, vec![run], px(size));
    f32::from(
        window
            .text_system()
            .shape_line(display.into(), px(size), &runs, None)
            .width,
    )
}

/// tdesktop's two-color userpic gradients, by color index
/// (`ColorIndexToPaletteIndex`: 0, 7, 4, 1, 6, 3, 5).
fn userpic_colors(p: &Palette, index: u8) -> (Color, Color) {
    [
        (p.history_peer1_userpic_bg, p.history_peer1_userpic_bg2),
        (p.history_peer8_userpic_bg, p.history_peer8_userpic_bg2),
        (p.history_peer5_userpic_bg, p.history_peer5_userpic_bg2),
        (p.history_peer2_userpic_bg, p.history_peer2_userpic_bg2),
        (p.history_peer7_userpic_bg, p.history_peer7_userpic_bg2),
        (p.history_peer4_userpic_bg, p.history_peer4_userpic_bg2),
        (p.history_peer6_userpic_bg, p.history_peer6_userpic_bg2),
    ][index as usize % 7]
}

fn name_color(p: &Palette, index: u8) -> Color {
    [
        p.history_peer1_name_fg,
        p.history_peer8_name_fg,
        p.history_peer5_name_fg,
        p.history_peer2_name_fg,
        p.history_peer7_name_fg,
        p.history_peer4_name_fg,
        p.history_peer6_name_fg,
    ][index as usize % 7]
}

/// An empty userpic: gradient circle with initials (`Ui::EmptyUserpic::paint`), or the
/// Saved Messages bookmark (`PaintSavedMessages`).
fn empty_userpic(p: &Palette, size: f32, initials: &str, color: u8, saved: bool) -> gpui::Div {
    let replies = initials == crate::bridge::REPLIES_USERPIC;
    let (top, bottom) = if saved || replies {
        (
            p.history_peer_saved_messages_bg,
            p.history_peer_saved_messages_bg2,
        )
    } else {
        userpic_colors(p, color)
    };
    let fg = p.history_peer_userpic_fg;
    let circle = div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(linear_gradient(
            180.,
            linear_color_stop(c(top), 0.),
            linear_color_stop(c(bottom), 1.),
        ))
        .flex()
        .items_center()
        .justify_center();
    if saved {
        circle.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_bookmark(bounds, size, fg, window),
            )
            .size_full(),
        )
    } else if replies {
        // `PaintRepliesMessagesInner`: the arrow, sized for 42 px rows.
        match crate::icons::tinted_image(crate::icons::Icon::RepliesUserpic, fg, scale::get()) {
            Some((image, w, h, pad)) => {
                let k = size / 42.;
                circle.child(
                    gpui::img(gpui::ImageSource::Render(image))
                        .w(px((w + 2. * pad) * k))
                        .h(px((h + 2. * pad) * k)),
                )
            }
            None => circle,
        }
    } else if initials == crate::bridge::INACCESSIBLE {
        // `PaintInaccessibleAccountInner`: the ghost, sized for 42 px rows.
        match crate::icons::tinted_image(crate::icons::Icon::InaccessibleUserpic, fg, scale::get())
        {
            Some((image, w, h, pad)) => {
                let k = size / 42.;
                circle.child(
                    gpui::img(gpui::ImageSource::Render(image))
                        .w(gpui::px((w + 2. * pad) * k))
                        .h(gpui::px((h + 2. * pad) * k)),
                )
            }
            None => circle,
        }
    } else {
        circle
            .text_color(c(fg))
            .text_size(px((size * 13. / 33.).floor()))
            .font_weight(FontWeight::SEMIBOLD)
            .child(initials.to_string())
    }
}

/// The bookmark of tdesktop's `PaintSavedMessagesInner`, computed like there in device
/// pixels of the userpic's size: a round-joined top half and a miter-joined bottom half
/// with the notch, flat caps.
fn paint_bookmark(bounds: gpui::Bounds<Pixels>, size: f32, fg: Color, window: &mut Window) {
    use crate::vector::{Join, Stroke, paint_strokes};
    let scale = window.scale_factor();
    let s = scale::device(size);
    let thickness = (s * 0.055).round();
    let increment = (thickness as i32 % 2 + s as i32 % 2) as f32;
    let width = (s * 0.15).round() * 2. + increment;
    let height = (s * 0.19).round() * 2. + increment;
    let add = (s * 0.064).round();
    let left = ((s - width) / 2.).floor();
    let top = ((s - height) / 2.).floor();
    let (right, bottom) = (left + width, top + height);
    let middle = ((left + right) / 2.).floor();
    let half = ((top + bottom) / 2.).floor();
    // Qt draws this pen so that each line covers whole pixels (a 3 px side is 3 solid
    // pixels in tdesktop): the outline sits half a pixel off the integer grid.
    let (bx, by) = (f32::from(bounds.left()), f32::from(bounds.top()));
    let at = |x: f32, y: f32| (bx + (x + 0.5) / scale, by + (y + 0.5) / scale);
    let upper = [
        at(left, half),
        at(left, top),
        at(right, top),
        at(right, half),
    ];
    let lower = [
        at(left, half),
        at(left, bottom),
        at(middle, bottom - add),
        at(right, bottom),
        at(right, half),
    ];
    let stroke = Stroke::new(thickness / scale);
    paint_strokes(&[&upper], stroke.join(Join::Round), c(fg), window);
    paint_strokes(&[&lower], stroke, c(fg), window);
}

/// `bubble_tail` in style pixels.
const TAIL_SIZE: (f32, f32) = (6., 10.);

/// The bubble tail filled in `bounds` (mirrored for the right side): an image of
/// the tail at its device size (`icons::bubble_tail_image`).
fn paint_tail(bounds: gpui::Bounds<Pixels>, right_side: bool, fill: Rgba, window: &mut Window) {
    if crate::profile::off("tails") {
        return;
    }
    let scale = window.scale_factor();
    let w = (f32::from(bounds.size.width) * scale).round().max(1.) as u32;
    let h = (f32::from(bounds.size.height) * scale).round().max(1.) as u32;
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    let rgba = (to(fill.r) << 24) | (to(fill.g) << 16) | (to(fill.b) << 8) | to(fill.a);
    let image = crate::icons::bubble_tail_image(right_side, rgba, w, h);
    let pad = crate::icons::TAIL_PAD as f32 / scale;
    // GPUI floors an image's place: a hair under a whole pixel it would leave a
    // gap between the tail and the bubble. The side at the bubble decides.
    let snap = |v: f32| ((v * scale).round() + 0.01) / scale;
    let left = if right_side {
        snap(f32::from(bounds.left()))
    } else {
        snap(f32::from(bounds.right())) - w as f32 / scale
    };
    let top = snap(f32::from(bounds.bottom())) - h as f32 / scale;
    let at = gpui::Bounds::new(
        point(gpui::px(left - pad), gpui::px(top - pad)),
        gpui::size(
            gpui::px((w + 2 * crate::icons::TAIL_PAD) as f32 / scale),
            gpui::px((h + 2 * crate::icons::TAIL_PAD) as f32 / scale),
        ),
    );
    let _ = window.paint_image(at, gpui::Corners::default(), image, 0, false);
}

/// A grey rounded "service" pill (dates, service messages, `msgServiceBg`).
fn service_pill(p: &Palette, text: impl IntoElement, width: f32) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .w(px(width + 2. * SERVICE_PADDING_X))
        .px(px(SERVICE_PADDING_X))
        .pt(px(SERVICE_PADDING_TOP))
        .pb(px(SERVICE_PADDING_BOTTOM))
        .rounded(px(11.))
        .bg(c(p.msg_service_bg))
        .text_color(c(p.msg_service_fg))
        .font_weight(FontWeight::SEMIBOLD)
        .text_center()
        .child(text)
}

// chat.style: historyFastShareSize (topPeersSelectorUserpicSize), historyFastShareLeft,
// historyFastShareBottom
/// `historyViewsWidth`, `historyViewsSpace`, `historyViewsTop`: the eye of a post's
/// views (its top from the date line's bottom).
const VIEWS_WIDTH: f32 = 20.;
/// `historyUnreadThingsSkip`: between the corner buttons.
const UNREAD_THINGS_SKIP: f32 = 4.;
/// `historyPinWidth`, `historyPinTop`.
const PIN_WIDTH: f32 = 24.;
const PIN_TOP: f32 = -18.;
const VIEWS_SPACE: f32 = 8.;
const VIEWS_TOP: f32 = -15.;
/// `historyCommentsButtonHeight`, `historyCommentsSkipLeft/Text/Right`.
const COMMENTS_HEIGHT: f32 = 40.;
const COMMENTS_SKIP_LEFT: f32 = 9.;
const COMMENTS_SKIP_TEXT: f32 = 10.;
const COMMENTS_SKIP_RIGHT: f32 = 8.;
const FAST_SHARE_SIZE: f32 = 31.;
const FAST_SHARE_LEFT: f32 = 13.;
const FAST_SHARE_BOTTOM: f32 = 5.;
/// The sender's userpic in "Forwarded from" (a userpic emoji with
/// `fwdTextUserpicPadding`: 1 px above, 3 px after it).
const FWD_USERPIC: f32 = 17.;
const FWD_USERPIC_SKIP: f32 = 3.;
// basic.style: activeFadeInDuration, activeFadeOutDuration (a jumped-to message)
const HIGHLIGHT_IN: Duration = Duration::from_millis(500);
const HIGHLIGHT_OUT: Duration = Duration::from_millis(3000);
/// `fadeWrapDuration`: the highlight gathers into the found words.
const HIGHLIGHT_COLLAPSE: Duration = Duration::from_millis(200);

/// `ElementHighlighter::AnimationManager` with a part of the text: how much the
/// highlight has gathered there and its opacity (`None`: over).
fn found_progress(t: Duration) -> Option<(f32, f32)> {
    let part = |from: Duration, long: Duration| {
        (t.saturating_sub(from).as_secs_f32() / long.as_secs_f32()).min(1.)
    };
    let gather = 2 * HIGHLIGHT_IN;
    let leave = gather + HIGHLIGHT_COLLAPSE + HIGHLIGHT_OUT;
    if t >= leave + HIGHLIGHT_IN {
        return None;
    }
    let shown = part(Duration::ZERO, HIGHLIGHT_IN) - part(leave, HIGHLIGHT_IN);
    Some((part(gather, HIGHLIGHT_COLLAPSE), shown))
}
/// basic.style: slideShift, how far the chat underneath moves while another slides in.
const SLIDE_SHIFT: f32 = 100.;
/// `historyTopBarBack`: 52 px wide, the arrow at `infoTopBarBack`'s 11 px.
const BACK_WIDTH: f32 = 52.;
const BACK_ICON_LEFT: f32 = 11.;

fn ease_out_circ(t: f32) -> f32 {
    (1. - (t - 1.) * (t - 1.)).max(0.).sqrt()
}

/// A chat set aside, with its list and scroll position: in the back stack
/// (`SessionController`'s section stack), or drawn while another slides over it.
#[derive(Clone)]
struct SavedPane {
    peer: PeerKey,
    messages: Vec<MessageItem>,
    state: ListState,
    history_complete: bool,
    stick_to_bottom: bool,
    unread_bar: Option<i32>,
    read_till: i32,
    newer_available: bool,
    thread: Option<threads::ThreadView>,
}

/// A chat sliding in from the right (forward) or out to the right (back), as
/// `Window::SlideAnimation` does.
struct Slide {
    /// The other chat: under the arriving one, or the one leaving.
    pane: SavedPane,
    forward: bool,
    start: Instant,
}

/// The message the field replies to: shown over the field ("Reply to Name").
#[derive(Clone)]
struct ReplyDraft {
    msg_id: i32,
    name: String,
    text: FieldLine,
    /// A part of the message ("Quote & Reply"): `text` shows it.
    quote: Option<tdr_data::OutQuote>,
}

/// What a message is in the bar over the field (`HistoryItem::inReplyText`):
/// its line, how many of its first bytes are in the service color (the media's
/// name), its picture (`historyReplyPreview`).
#[derive(Clone, Default)]
struct FieldLine {
    text: String,
    service: usize,
    image: Option<crate::bridge::PreviewImage>,
}

impl FieldLine {
    fn plain(text: String) -> Self {
        FieldLine {
            text,
            ..Default::default()
        }
    }

    /// As a reply's box in a message shows it (`bridge::reply_line`): a
    /// caption without the media's name.
    fn reply_text(self) -> String {
        match self.text.get(self.service + ", ".len()..) {
            Some(caption) if self.service > 0 => caption.to_string(),
            _ => self.text,
        }
    }

    fn of(item: &MessageItem, peer: PeerKey) -> Self {
        let (text, service) = crate::bridge::in_reply_text(item.media.as_deref(), &item.text);
        let image = item.media_view.as_deref().and_then(|v| {
            crate::bridge::preview_images(v, (peer, item.id))
                .into_iter()
                .next()
        });
        FieldLine {
            text,
            service,
            image,
        }
    }
}

/// `msgMinWidth`.
const MSG_MIN_WIDTH: f32 = 160.;
/// `kMaxForwardedBarLines`.
const MAX_FORWARDED_LINES: usize = 4;
/// `emojiSize`.
const EMOJI_SIZE: f32 = 18.;
/// `historyReplyPreview`.
const REPLY_PREVIEW: f32 = media::REPLY_PREVIEW;
/// `msgReplyPadding.left`: the gap between unwrapped media and its info.
const MSG_REPLY_PADDING_LEFT: f32 = 6.;
/// `maxSignatureSize`: a post author's name and the time at most this wide.
const MAX_SIGNATURE_SIZE: f32 = 144.;
/// `msgTagBadgePadding`'s sides.
const TAG_BADGE_PADDING_X: f32 = 5.;
/// `msgReplyPadding.right`, `.top`.
const MSG_REPLY_PADDING_RIGHT: f32 = 11.;
const MSG_REPLY_PADDING_TOP: f32 = 6.;
/// `historyReplyHeight`, `historyReplySkip`, `historyReplyIconPosition`,
/// `msgReplyPadding.top`: the bar over the field.
const REPLY_BAR_HEIGHT: f32 = 49.;
/// `historyReplyPreview` and `msgReplyBarSkip`: the message's picture there.
const REPLY_BAR_PREVIEW: f32 = 32.;
const REPLY_BAR_PREVIEW_SKIP: f32 = 10.;
const REPLY_BAR_SKIP: f32 = 53.;
const REPLY_BAR_ICON: (f32, f32) = (7., 7.);
const REPLY_BAR_TEXT_TOP: f32 = 6.;

/// `MainWindow::setupIntro` / `setupMain` with an animation: the login screens
/// arrive over the account ("Add Account"), or the account over the leaving ones
/// (back, logged in).
pub(crate) struct IntroSlide {
    pub start: Instant,
    pub leaving: Option<Entity<crate::intro::IntroView>>,
}

/// One column: the chat coming over the chat list, or going back
/// (`Window::SlideAnimation`, as `MainWidget` shows a chat in one column).
/// The chat list changing folders from the tabs (`startChatsFilterSlide`,
/// `Ui::SlideAnimation`): the old list's rows as they were shown.
struct FolderSlide {
    start: Instant,
    old: Vec<DialogItem>,
    old_skip: usize,
    old_offset: f32,
    /// The new folder stands left of the old one: the lists move right.
    left: bool,
}

/// `dialogsFilterSlideDuration`.
const FOLDER_SLIDE_DURATION: f32 = 200.;

#[derive(Clone, Copy)]
struct ColumnSlide {
    start: Instant,
    to_chat: bool,
}

/// `windowMinWidth`: the folder column shows from this plus its own width
/// (`enoughSpaceForFilters`), else the folders are tabs over the chat list.
const WINDOW_MIN_WIDTH: f32 = 380.;
/// `titleUnreadCounterTop`: the unread count over the back arrow in one column.
const BACK_UNREAD_TOP: f32 = 6.;

/// What a message list is drawn from: the open chat or a set-aside one.
#[derive(Clone, Copy)]
struct PaneRef<'a> {
    peer: Option<PeerKey>,
    messages: &'a [MessageItem],
    unread_bar: Option<i32>,
    /// The jumped-to message and its highlight's opacity.
    highlight: Option<(i32, f32)>,
    /// Clicks act (the open chat); a sliding copy only shows.
    live: bool,
    /// A page of a profile, its messages take reactions and open profiles.
    page: Option<info::Place>,
    /// The thread shown (its replies to the root show no reply box).
    thread_root: Option<i32>,
}

/// `slideDuration`: the "scroll to top" / "scroll down" animations.
const SLIDE_DURATION: Duration = Duration::from_millis(240);
/// `stickersRowDuration`: pinned chats sliding into place while one is dragged.
const PINNED_SHIFT_DURATION: Duration = Duration::from_millis(200);
/// `kStartReorderThreshold`: how far a pressed pinned chat moves before it is dragged.
const REORDER_THRESHOLD: f32 = 30.;

fn sine_in_out(t: f32) -> f32 {
    -((std::f32::consts::PI * t).cos() - 1.) / 2.
}

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// The pinned chats of `list` (its first rows) put in `order`.
fn apply_pinned_order(list: &mut [DialogItem], order: &[PeerKey]) {
    let pinned = list.iter().take_while(|d| d.pinned).count();
    list[..pinned].sort_by_key(|d| {
        order
            .iter()
            .position(|p| *p == d.peer)
            .unwrap_or(usize::MAX)
    });
}

/// A chat row pressed (left or right button): it may become a pinned-chat drag.
struct RowPress {
    peer: PeerKey,
    start_y: Pixels,
}

/// A pinned chat being dragged (`InnerWidget::_dragging`).
struct PinDrag {
    peer: PeerKey,
    /// The mouse position the row's slot corresponds to (moves with each swap).
    start_y: f32,
    /// The row's offset from its slot, following the mouse.
    yadd: f32,
    /// At the start the row slides from its slot to the mouse (`yadd` animated
    /// from `anim_from` since `anim_start`); swaps meanwhile keep it sliding.
    anim_from: f32,
    anim_start: Option<Instant>,
    start_order: Vec<PeerKey>,
}

impl PinDrag {
    /// The offset drawn now.
    fn shown_yadd(&self) -> f32 {
        match self.anim_start {
            Some(start) if start.elapsed() < PINNED_SHIFT_DURATION => {
                let t = start.elapsed().as_secs_f32() / PINNED_SHIFT_DURATION.as_secs_f32();
                self.anim_from + (self.yadd - self.anim_from) * sine_in_out(t)
            }
            _ => self.yadd,
        }
    }

    fn animating(&self) -> bool {
        self.anim_start
            .is_some_and(|s| s.elapsed() < PINNED_SHIFT_DURATION)
    }
}

/// A chat's own background drawn for a size.
struct ChatBackgroundImage {
    peer: PeerKey,
    size: (u32, u32),
    /// Drawn for the dark theme (pictures are dimmed there).
    dark: bool,
    image: Arc<RenderImage>,
}

/// How many chats keep their drawn background (a full-size image each).
const CHAT_BACKGROUNDS_KEPT: usize = 3;

/// An animated scroll (`_scrollToAnimation`).
struct ScrollAnim {
    area: Area,
    from: f32,
    to: f32,
    start: Instant,
    ease_out: bool,
    /// Bound for the list's end: the end moves while rows get measured (their
    /// heights were estimates), so the animation follows it and sticks there.
    to_end: bool,
}

/// The column edge being dragged: where it started.
struct ColumnDrag {
    start_mouse_x: Pixels,
    start_width: f32,
}

/// The width dates, service messages and the "Unread messages" text are centered in:
/// the whole chat, or in a wide chat (≥ 880 px) the message column at its left edge,
/// where every message is (`ServiceMessagePainter::PaintPreparedDate`,
/// `Service::countGeometry`).
fn service_column(chat_width: f32) -> f32 {
    if chat_width >= CHAT_WIDE_WIDTH {
        chat_width.min(WIDE_CHAT_COLUMN)
    } else {
        chat_width
    }
}

/// Scrollbar drag in progress: where it started.
/// Unlike tdesktop, where the thumb moves by the mouse's movement (so once more
/// history loads and the thumb shrinks away, it can't be dragged further), the thumb
/// stays under the mouse: the grabbed point follows it, also when the list grows.
struct ScrollDrag {
    /// Where in the thumb it was grabbed.
    grab: f32,
    /// The mouse's last position (window coordinates).
    mouse_y: Pixels,
    /// The scrollable height the position was last applied for.
    applied_max: f32,
}

/// One overlay scrollbar (tdesktop's `ScrollArea`): shown while scrolling and on hover.
#[derive(Default)]
/// A value moving linearly to its target (`Ui::Animations::Simple` with the default
/// linear transition).
#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: Option<Instant>,
    duration: Duration,
}

impl Fade {
    fn new(value: f32, duration: Duration) -> Self {
        Self {
            from: value,
            to: value,
            start: None,
            duration,
        }
    }

    fn value(&self) -> f32 {
        match self.start {
            Some(start) if start.elapsed() < self.duration => {
                let t = start.elapsed().as_secs_f32() / self.duration.as_secs_f32();
                self.from + (self.to - self.from) * t
            }
            _ => self.to,
        }
    }

    fn animating(&self) -> bool {
        self.start.is_some_and(|s| s.elapsed() < self.duration)
    }

    fn set(&mut self, to: f32) {
        if self.to != to {
            self.from = self.value();
            self.to = to;
            self.start = Some(Instant::now());
        }
    }
}

/// `ScrollArea::duration`: the scrollbar fades and its hover highlights.
const SCROLL_FADE: Duration = Duration::from_millis(150);
/// `historyScrollDateHideTimeout`, `historyDateFadeDuration`.
const SCROLL_DATE_HIDE_AFTER: Duration = Duration::from_millis(1000);
const SCROLL_DATE_FADE: Duration = Duration::from_millis(200);
/// `historyToDownDuration`: the round buttons slide in and out.
const TO_DOWN_DURATION: Duration = Duration::from_millis(150);

/// One overlay scrollbar, as lib_ui's `ScrollBar`: hidden until the mouse enters its
/// area or the area scrolls, then hidden again a second later (at once when the mouse
/// leaves the area), never while the mouse is over the bar; every change fades.
struct Scrollbar {
    /// Shown (1) or hidden (0); `_a_opacity`.
    opacity: Fade,
    /// When the hide timer fires (`_hideTimer`), and its interval (`_hideIn`).
    hide_at: Option<Instant>,
    hide_in: Duration,
    /// The mouse is over the bar's strip (`_over`), over the thumb (`_overbar`).
    over: bool,
    over_bar: bool,
    over_fade: Fade,
    bar_fade: Fade,
    /// The list last scrolled (the floating date goes with it).
    last_scroll: Option<Instant>,
    drag: Option<ScrollDrag>,
}

impl Default for Scrollbar {
    fn default() -> Self {
        Self {
            opacity: Fade::new(0., SCROLL_FADE),
            hide_at: None,
            hide_in: SCROLL_HIDE_AFTER,
            over: false,
            over_bar: false,
            over_fade: Fade::new(0., SCROLL_FADE),
            bar_fade: Fade::new(0., SCROLL_FADE),
            last_scroll: None,
            drag: None,
        }
    }
}

impl Scrollbar {
    fn hiding(&self) -> bool {
        self.opacity.to == 0.
    }

    /// `ScrollBar::hideTimeout`: show now (unless `dt` is zero) and hide after `dt`.
    fn hide_timeout(&mut self, dt: Duration) {
        if self.hiding() && !dt.is_zero() {
            self.opacity.set(1.);
        }
        self.hide_in = dt;
        if self.drag.is_none() {
            self.hide_at = Some(Instant::now() + dt);
        }
    }

    /// Fires the hide timer; true while something still animates or waits.
    fn tick(&mut self) -> bool {
        if let Some(at) = self.hide_at
            && Instant::now() >= at
        {
            self.hide_at = None;
            if !self.over && self.drag.is_none() {
                self.opacity.set(0.);
            }
        }
        let moving = self.drag.is_some();
        self.over_fade
            .set(if self.over || moving { 1. } else { 0. });
        self.bar_fade
            .set(if self.over_bar || moving { 1. } else { 0. });
        self.opacity.animating() || self.over_fade.animating() || self.bar_fade.animating()
    }

    /// `setOver`: the mouse entered or left the bar's strip.
    fn set_over(&mut self, over: bool) {
        if self.over == over {
            return;
        }
        self.over = over;
        if over {
            self.hide_at = None;
            if self.hiding() {
                self.opacity.set(1.);
            }
        } else {
            self.over_bar = false;
            if !self.hiding() && self.drag.is_none() {
                self.hide_at = Some(Instant::now() + self.hide_in);
            }
        }
    }
}

/// `anim::color`: a mix of two colors, then faded by `opacity`.
fn mix(a: Rgba, b: Rgba, t: f32, opacity: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: (a.a + (b.a - a.a) * t) * opacity,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    History,
    Dialogs,
    /// Settings (the layer or the section): every scrolled box of this kind.
    Settings,
    /// The emoji panel's list.
    Emoji,
    /// The emoji statuses' list.
    Status,
    /// The search over the chat list.
    Search,
    /// The chats of "Share to".
    Share,
    /// The profile in the third column.
    Info,
}

/// Where a chat's row stands.
#[derive(Clone, Copy)]
enum RowUse<'a> {
    List,
    /// The search: our chat by the query.
    Filtered(&'a crate::bridge::search::SearchPeer),
    /// The search: a found message.
    Found(&'a crate::bridge::search::FoundItem),
    /// The open list of a community: a chat we are not in.
    Community,
    /// A row of the community's box.
    Boxed,
    /// Saved Messages: what was saved from the chat.
    Sublist,
}

impl Area {
    /// The scrollbar's (width, corner radius).
    fn bar_style(self) -> (f32, f32) {
        match self {
            Area::History => (12., 3.),
            // The emoji panel's too: tdesktop's `emojiScroll` (7 px, a 3 px bar)
            // is too thin to grab (docs/ARCHITECTURE.md).
            Area::Dialogs
            | Area::Settings
            | Area::Emoji
            | Area::Status
            | Area::Search
            | Area::Share
            | Area::Info => (10., 2.),
        }
    }
}

pub struct MainView {
    dark: bool,
    dialogs: Vec<DialogItem>,
    dialogs_scroll: gpui::ScrollHandle,
    scale_ui: interface_scale::ScaleUi,
    selected: Option<PeerKey>,
    messages: Vec<MessageItem>,
    messages_state: ListState,
    history_complete: bool,
    loading_older: bool,
    /// Keep the newest message in view (true until the user scrolls up, and again once
    /// they scroll back to the bottom).
    stick_to_bottom: bool,
    /// New messages at the bottom slide in (`HistoryWidget::startItemRevealAnimations`).
    item_reveal: Option<ItemReveal>,
    /// When the shown chat list came after placeholders (it fades in), and
    /// since when they are shown.
    list_appear: Option<Instant>,
    list_wait: Instant,
    /// The sent text flying from the field into its bubble.
    send_flight: Option<send_flight::SendFlight>,
    /// A sticker or a GIF on its way from the panel; where the next one starts.
    media_flight: Option<media_flight::MediaFlight>,
    flight_from: Option<gpui::Bounds<Pixels>>,
    /// Voice messages' texts asked for in this session.
    transcripts: HashMap<(PeerKey, i32), transcripts::Transcript>,
    /// Until when the week's free server transcriptions are used up, when
    /// that is known (the button's lock).
    trials_over: Option<i64>,
    /// Natural heights of the messages coming in (measured in their slots).
    reveal_heights: std::rc::Rc<std::cell::RefCell<HashMap<i32, f32>>>,
    dissolve: dissolve::Dissolve,
    /// Our messages shown before the server has them (local ids below 0)
    /// and when they were sent.
    pending_sends: Vec<(PeerKey, MessageItem, Instant)>,
    next_local_id: i32,
    /// Set while the flying copy is drawn: where its text goes.
    flight_text_at: std::cell::RefCell<Option<send_flight::TextAt>>,
    /// Whom we may post as per chat, and whom we do (`Main::SendAsPeers`).
    send_as: HashMap<PeerKey, (Vec<crate::bridge::SendAsItem>, PeerKey)>,
    /// Pinned messages per chat (`pinned_bar`), and the newest pin each chat's
    /// bar was hidden at.
    pinned: HashMap<PeerKey, pinned_bar::Pinned>,
    pinned_hidden: HashMap<PeerKey, i32>,
    /// The pin box's checkbox ("Also pin for", "Notify all members").
    pin_option: bool,
    /// Loaded messages with unseen reactions per chat, oldest first.
    unread_reactions: HashMap<PeerKey, Vec<i32>>,
    /// Those already reported as seen (`markContentsRead`).
    reactions_seen: HashSet<(PeerKey, i32)>,
    reactions_button_shown: Fade,
    /// Where the reactions button goes while it hides.
    reactions_button_last: Option<i32>,
    /// The animated scroll to a message (the pinned bar's click).
    item_scroll: Option<pinned_bar::ItemScroll>,
    /// The reply keyboard hidden by its button (the keyboard's message).
    bot_keyboard_hidden: HashMap<PeerKey, i32>,
    history_bar: Scrollbar,
    dialogs_bar: Scrollbar,
    settings_bar: Scrollbar,
    emoji_bar: Scrollbar,
    status_bar: Scrollbar,
    /// The emoji panel or the docked selector.
    emoji_panel: emoji_panel::EmojiPanel,
    stickers: stickers_panel::StickersPanel,
    gifs: gifs_panel::GifsPanel,
    effects: send_effects::Effects,
    /// What the panel's open menu is for.
    panel_menu: Option<panel_send::PanelMenu>,
    gif_caption: Option<gif_caption_box::GifCaption>,
    /// The open emoji set box.
    emoji_set_box: Option<emoji_set_box::SetBox>,
    /// The held custom emoji's large preview.
    emoji_preview: emoji_preview::EmojiPreview,
    reactions_ui: reactions::ReactionsUi,
    premium_ui: premium::PremiumUi,
    reaction_fx: reactions::ReactionFx,
    corner_ui: corner_reaction::CornerUi,
    media_ui: media::MediaUi,
    /// Emoji suggestions over the message field (shared with it).
    emoji_suggest: std::rc::Rc<std::cell::RefCell<crate::emoji_suggest::Suggest>>,
    /// Custom emoji need Premium in the open chat (the field's paste reads it).
    custom_locked: std::rc::Rc<std::cell::Cell<bool>>,
    /// The set the "Remove" box asks about.
    /// The last: a set of stickers.
    emoji_set_removing: Option<(tdr_data::emoji_sets::SetRef, String, bool)>,
    /// The chat list's share of the window (tdesktop's dialogs width ratios).
    columns: Columns,
    columns_path: Option<PathBuf>,
    column_drag: Option<ColumnDrag>,
    row_press: Option<RowPress>,
    pin_drag: Option<PinDrag>,
    /// A wide table of an article moved by its bar.
    table_drag: Option<article::TableDrag>,
    /// Rows sliding into place after a reorder: offset at the start, start time.
    row_shifts: HashMap<PeerKey, (f32, Instant)>,
    /// The order just set by a drag, kept on incoming lists until they have it.
    pinned_override: Option<(Vec<PeerKey>, Instant)>,
    /// A drag ended with this mouse release: the click it makes must not open a chat.
    suppress_open: bool,
    scroll_anim: Option<ScrollAnim>,
    /// The list length when more chats were last asked for.
    more_dialogs_requested: usize,
    /// The archive's row (`None`: empty), whether it is open, its slide, and where
    /// the chat list was when it opened.
    archive: Option<crate::bridge::ArchiveInfo>,
    focus_ui: focus::FocusUi,
    /// The rows with userpics, as painted this frame.
    userpic_slots: std::rc::Rc<std::cell::RefCell<Vec<userpics::UserpicSlot>>>,
    /// Who is typing, by chat and thread (0 outside of threads).
    send_actions: HashMap<(PeerKey, i32), send_action::SendActions>,
    archive_open: bool,
    /// The community whose chats the list shows, and its item.
    community_open: Option<PeerKey>,
    community_title: Option<DialogItem>,
    communities: HashMap<PeerKey, crate::bridge::community::CommunityView>,
    /// "Do you want to join ...?" is about it.
    community_join: Option<DialogItem>,
    archive_slide: Option<archive::ArchiveSlide>,
    archive_row_slide: Option<archive::RowSlide>,
    /// Where the open chat's messages stand this frame (`ui/dates.rs`).
    date_slots: std::rc::Rc<RefCell<Vec<dates::DateSlot>>>,
    main_list_offset: f32,
    /// The main menu's "Night Mode" row is under the mouse.
    /// Header data of opened chats that are not in the loaded chat list.
    extra_chats: HashMap<PeerKey, DialogItem>,
    downloads_ui: downloads::DownloadsUi,
    search_ui: search::SearchUi,
    stories_ui: stories::StoriesUi,
    bot_commands: bot_commands::BotCommands,
    search_bar: Scrollbar,
    share_bar: Scrollbar,
    info_bar: Scrollbar,
    info: info::InfoUi,
    polls: polls::PollsUi,
    gift_cards: gift_card::GiftCards,
    stars: stars::StarsUi,
    star_ref: star_ref::StarRefUi,
    cards: cards::Cards,
    status: status_panel::StatusUi,
    /// The userpic beside the messages the mouse went down on.
    userpic_pressed: Option<PeerKey>,
    /// The middle button's scrolling.
    autoscroll: Option<autoscroll::Autoscroll>,
    autoscroll_serial: u64,
    /// "Also delete for ..." in the calendar's "Clear history".
    clear_revoke: bool,
    /// Ctrl+Tab.
    chat_switch: Option<chat_switch::ChatSwitch>,
    /// The chat and the thread in it that were open at the last frame.
    last_opened: Option<(PeerKey, Option<Option<i32>>)>,
    _chat_switch_keys: gpui::Subscription,
    /// The window this view was last drawn in.
    window_handle: Option<gpui::AnyWindowHandle>,
    /// Show this chat's row once the chat list has it (it joins it when opened).
    reveal_pending: Option<PeerKey>,
    /// Chats left this session with their place, as tdesktop keeps every history's
    /// `scrollTopItem`: opened again, a chat shows where it was. A chat left at its
    /// bottom is not kept (`forgetScrollState`): it opens as usual.
    remembered: HashMap<PeerKey, SavedPane>,
    /// Chats to go back to (`showBackFromStack`), the last on top.
    back_stack: Vec<SavedPane>,
    slide: Option<Slide>,
    /// The open chat shows a window around an older message: newer ones load at its
    /// bottom.
    newer_available: bool,
    loading_newer: bool,
    /// Show this message when the history arrives, and the highlighted one.
    /// What a message opened from the search was found by.
    highlight_query: Option<(i32, String)>,
    pending_focus: Option<i32>,
    highlight: Option<(i32, Instant)>,
    /// Center this list item once it is laid out.
    center_on: Option<usize>,
    /// The day wallpaper for a chat area of this many device pixels.
    day_background: Option<((u32, u32), Arc<RenderImage>)>,
    day_background_busy: bool,
    /// Chats' own backgrounds, and the open one's image at its size.
    chat_wallpapers: HashMap<PeerKey, Option<Arc<crate::wallpaper::ChatWallpaper>>>,
    /// Drawn chat backgrounds (the last few chats): for its size, of its
    /// wallpaper.
    chat_wallpaper_images: Vec<ChatBackgroundImage>,
    chat_wallpaper_busy: bool,
    /// This view, for handlers made where no `Context` is at hand (media).
    pub(super) me: gpui::WeakEntity<MainView>,
    /// Opening a chat with unread messages: its `read_inbox_max_id`, until the history
    /// arrives and the view is placed at the first unread message.
    unread_target: Option<i32>,
    /// The "Unread messages" bar goes above this message (while the chat is open).
    unread_bar: Option<i32>,
    /// The newest message id already reported as read.
    read_till: i32,
    /// The same in an open thread: (chat, root, message id).
    thread_read: Option<(PeerKey, i32, i32)>,
    window_active: bool,
    /// What the data thread was told of the window (online status).
    sent_active: Option<bool>,
    /// Posts counted as viewed in this session (`ViewsManager::_incremented`).
    viewed: HashSet<(PeerKey, i32)>,
    /// The history's scroll offset at the last frame: a wheel event tells
    /// its direction against it.
    scan_offset: f32,
    /// Member counts from full chat info ("906 members").
    members: HashMap<PeerKey, String>,
    /// Userpics by peer: photo id, file, and the decoded image while it is shown.
    userpics: HashMap<PeerKey, Userpic>,
    /// Photos already asked for.
    userpic_requests: RefCell<HashSet<i64>>,
    /// Draft edits made here or pushed from the server since the chat list was last
    /// loaded (`None`: cleared). They win over the list's own `DialogItem::draft`,
    /// which may lag behind the data thread.
    drafts: HashMap<PeerKey, Option<String>>,
    /// The formatting of a chat's unsent text, while that text stays the same (drafts
    /// keep plain text for now).
    draft_tags: HashMap<PeerKey, (String, Vec<TagSpan>)>,
    /// The text the input field had at the last check (to notice typing).
    input_text: String,
    /// Bumped on every edit: pending draft-save timers check it.
    draft_generation: u64,
    /// The first unsaved edit (tdesktop's `_saveDraftStart`).
    draft_dirty_since: Option<Instant>,
    /// The main menu, Settings and boxes over the window (`LayerStackWidget`).
    layers: layers::Layers,
    /// The login's country list, while open.
    country_box: Option<country_box::CountryBox>,
    /// "Local transcription languages" while open.
    /// The Transcription box (`ui/dictation.rs`).
    dictation: dictation::DictationUi,
    /// The AI Editor, the account's writing styles.
    ai: ai_compose::AiUi,
    /// The window's width at the last frame (the layout follows it).
    window_w: f32,
    /// The last chat list of each folder: a folder opens at once with it.
    folder_lists: HashMap<i32, Vec<DialogItem>>,
    column_slide: Option<ColumnSlide>,
    /// The folder tabs (`ChatsFiltersTabs`): the bar's move to the chosen tab, the
    /// tab chosen before the switch happens, the bar's range at the last frame.
    tabs_anim: Option<(Instant, f32, f32)>,
    tabs_chosen: Option<i32>,
    folder_slide: Option<FolderSlide>,
    /// When the main menu's accounts were last shown or hidden.
    menu_accounts_toggled: Option<Instant>,
    tabs_bar: std::cell::Cell<(f32, f32)>,
    /// The caption button under the mouse.
    title_hovered: Option<&'static str>,
    /// The "scroll down" / "scroll to top" button under the mouse.
    jump_hovered: Option<&'static str>,
    /// How far the round buttons have slid in (`CornerButton::animation`).
    to_down_shown: Fade,
    to_up_shown: Fade,
    /// The floating date's opacity (`_scrollDateOpacity`).
    scroll_date: Fade,
    input: Entity<TextInput>,
    /// The chat search field over the chat list.
    search: Entity<TextInput>,
    /// The accounts: their rows in the menu, switching, adding.
    accounts: Entity<crate::accounts::Accounts>,
    /// The login screens (no account yet, or "Add Account"), with the id the new
    /// account gets.
    intro: Option<(Entity<crate::intro::IntroView>, u32)>,
    /// A thread of the open chat shown instead of its history (comments, a topic).
    thread: Option<threads::ThreadView>,
    /// An open forum: its topics beside the narrowed chat list.
    forum: Option<threads::ForumView>,
    /// A closed forum's topics sliding out, and how far they were shown.
    forum_hiding: Option<(threads::ForumView, Instant, f32)>,
    /// Set while rows are drawn another way than the list's own.
    rows_view: std::cell::Cell<Option<chat_rows::RowsView>>,
    /// The message each chat's field replies to (`FullReplyTo` of the draft).
    reply_to: HashMap<PeerKey, ReplyDraft>,
    /// Messages selected with the mouse (`ui/selection.rs`).
    select: selection::Selection,
    /// The delete box, "Forward to…", the messages waiting over the fields and
    /// the message being edited (`ui/message_actions.rs`).
    deleting: Option<message_actions::Deleting>,
    forward_box: Option<message_actions::ForwardBox>,
    /// "Share to".
    share_box: Option<share_box::ShareBox>,
    /// The bar of a box's tabs.
    box_tabs: std::cell::Cell<chrome::BoxTabs>,
    forwarding: HashMap<PeerKey, forward_options::Forwarding>,
    forward_options: Option<forward_options::ForwardOptionsBox>,
    editing: Option<message_actions::Editing>,
    /// Edits the server has not answered yet, as they were in the field.
    edits_sent: Vec<(message_actions::Editing, String, Vec<TagSpan>)>,
    /// The login screens sliding in over the account or out under it, with the
    /// leaving login view while it goes.
    pub(crate) intro_slide: Option<IntroSlide>,
    /// The folder column (empty: the account has no folders) and the open folder.
    folders: Vec<FolderItem>,
    active_folder: i32,
    /// The home DC's connection and the "Connecting..." box.
    connection: chrome::Connection,
    /// The icon button under the mouse, and press ripples of buttons.
    button_hovered: Option<SharedString>,
    /// "Speakers and Camera"'s devices (`ui/devices.rs`).
    devices: devices::DevicesUi,
    button_ripples: Vec<chrome::ButtonRipple>,
    /// The button the mouse went down on last.
    pressed_button: Option<SharedString>,
    /// Inline bot buttons waiting for the bot's answer (chat, message, row,
    /// column), since when (`ReplyKeyboard`'s `requestId`).
    bot_loading: HashMap<(PeerKey, i32, usize, usize), Instant>,
    /// Where bot buttons were laid out: a press's ripple starts at its point.
    bot_button_bounds: std::rc::Rc<RefCell<HashMap<SharedString, gpui::Bounds<Pixels>>>>,
    /// What the send button shows (send: the field has text) and since when.
    send_switch: (bool, Instant),
    fatal: Option<String>,
    commands: mpsc::UnboundedSender<Command>,
    /// Recording voice messages (`ui/record_bar.rs`).
    record: record_bar::RecordUi,
    focus: FocusHandle,
    /// Font with the Windows caption-button glyphs.
    icon_font: SharedString,
    first_list_frame_logged: bool,
    /// Message texts: layouts, selection, clicks, toasts.
    text_ui: message_text::TextUi,
    /// Demo/screenshot helper: open the chat at this list index once the list arrives.
    pub open_on_start: Option<usize>,
}

/// The message field's margin.
const FIELD_MARGIN: f32 = crate::text_input::MARGIN;

impl MainView {
    /// The view of one account: `commands` go to its data thread; its updates come
    /// through `accounts` ([`Self::apply`]).
    pub fn new(
        commands: mpsc::UnboundedSender<Command>,
        accounts: Entity<crate::accounts::Accounts>,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&accounts, |_, _, cx| cx.notify()).detach();
        let palette = tdr_theme::palette(dark);
        let input = cx.new(|cx| TextInput::new("Write a message…", palette, cx));
        let emoji_suggest = std::rc::Rc::new(std::cell::RefCell::new(
            crate::emoji_suggest::Suggest::default(),
        ));
        let custom_locked = std::rc::Rc::new(std::cell::Cell::new(true));
        input.update(cx, |i, _| {
            i.enable_emoji_helpers(emoji_suggest.clone(), custom_locked.clone());
            i.enable_spelling();
        });
        if let Some(dir) = accounts
            .read(cx)
            .emoji_settings_path()
            .and_then(|p| p.parent().map(|d| d.join("emoji-keywords")))
        {
            crate::emoji_suggest::load_keywords(dir);
        }
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            this.search_text_changed(cx);
            cx.notify();
        })
        .detach();
        // Custom emoji animations and loads repaint the window when their next frame
        // is due (at most `FRAME_MS` apart), instead of on every vsync.
        cx.spawn(async move |this, cx| {
            loop {
                let wait = match crate::repaint::due() {
                    Some(due) => due.saturating_duration_since(Instant::now()),
                    None => Duration::from_millis(50),
                };
                cx.background_executor()
                    .timer(wait.max(Duration::from_millis(4)))
                    .await;
                if crate::repaint::due().is_some_and(|d| d <= Instant::now())
                    && this.update(cx, |_, cx| cx.notify()).is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&input, |this: &mut Self, _, cx| this.input_changed(cx))
            .detach();
        cx.subscribe(&input, |this: &mut Self, _, FieldMenu(at), cx| {
            this.open_field_menu(*at, cx);
        })
        .detach();
        cx.subscribe(&input, |this: &mut Self, _, EmptyArrow(by), cx| {
            this.empty_field_arrow(*by, cx);
        })
        .detach();
        cx.subscribe(
            &input,
            |this: &mut Self,
             _,
             Submit {
                 text,
                 tags,
                 languages,
             },
             cx| {
                if this.editing.is_some() {
                    this.save_editing(text, tags, languages, cx);
                    return;
                }
                if let Some(peer) = this.selected {
                    // `PrepareTextSending`: the text flies from where it was.
                    this.send_flight = this
                        .input
                        .read(cx)
                        .text_frame()
                        .filter(|_| !crate::profile::off("reveal"))
                        .map(|(from, width)| {
                            send_flight::SendFlight::new(text.clone(), from, width)
                        });
                    // Sending clears the draft (the data thread clears the stored one).
                    this.drafts.insert(peer, None);
                    this.draft_tags.remove(&peer);
                    this.input_text.clear();
                    this.draft_dirty_since = None;
                    this.draft_generation += 1;
                    this.stick_to_bottom = true;
                    // tdesktop drops the bar once you write.
                    this.unread_bar = None;
                    // Sending shows the end of the history (`HistoryWidget::send` scrolls
                    // to the bottom), so the new message is in view when it comes.
                    this.messages_state.scroll_to(ListOffset {
                        item_ix: this.messages.len(),
                        offset_in_item: px(0.),
                    });
                    if let Some(emoji) = tdr_data::stickers::dice(text).filter(|_| tags.is_empty())
                    {
                        this.send_flight = None;
                        this.send_dice(emoji.to_string(), true);
                        this.send_forwards(peer);
                        cx.notify();
                        return;
                    }
                    // In a thread every message replies to its root, or under it.
                    let root = this.thread.as_ref().and_then(|t| t.root);
                    let draft = this.reply_line_for_echo(peer);
                    let reply_to = match (this.reply_to.remove(&peer), root) {
                        (Some(r), root) => Some(tdr_data::OutReply {
                            msg_id: r.msg_id,
                            top_id: root,
                            quote: r.quote,
                        }),
                        (None, Some(root)) => Some(tdr_data::OutReply {
                            msg_id: root,
                            top_id: Some(root),
                            quote: None,
                        }),
                        (None, None) => None,
                    };
                    let entities = crate::text_input::out_entities_with(text, tags, languages);
                    // `HistoryWidget::send`: the message is in the history at
                    // once (a local id, the clock), the server's copy replaces it.
                    if this.thread.is_none() && !this.newer_available {
                        this.echo_sent(peer, text, &entities, draft);
                    }
                    let _ = this.commands.send(Command::Send {
                        peer,
                        text: text.clone(),
                        entities,
                        reply_to,
                        typed: true,
                    });
                    this.send_forwards(peer);
                }
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &input,
            |this: &mut Self, _, _: &crate::text_input::SubmitEmpty, cx| {
                if this.editing.is_some() {
                    this.save_editing("", &[], &[], cx);
                } else if let Some(peer) = this.selected {
                    this.send_forwards(peer);
                }
                cx.notify();
            },
        )
        .detach();

        // "last seen 5 minutes ago" moves on with the clock.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                // Also takes online dots off when their time is up.
                let alive = this.update(cx, |_, cx| cx.notify());
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        let messages_state = Self::new_messages_state(cx);

        let fonts = cx.text_system().all_font_names();
        let icon_font = ["Segoe Fluent Icons", "Segoe MDL2 Assets"]
            .into_iter()
            .find(|f| fonts.iter().any(|n| n == f))
            .unwrap_or("Segoe MDL2 Assets");

        let mut layers = layers::Layers::default();
        // `--demo --about`: the About box at once (screenshots).
        if accounts.read(cx).is_demo() && std::env::args().any(|a| a == "--about") {
            layers.show_layer(layers::LayerBox::About);
        }
        // `--demo --settings[=naomi|calls|premium|stars]`: Settings at once (that
        // page too); `--transcription`: the Transcription box.
        if accounts.read(cx).is_demo()
            && let Some(arg) = std::env::args().find(|a| a.starts_with("--settings"))
        {
            layers.show_special(layers::Special::Settings);
            let page = match arg.as_str() {
                "--settings=naomi" => Some(layers::Page::Naomi),
                "--settings=calls" => Some(layers::Page::Calls),
                "--settings=premium" => Some(layers::Page::Premium),
                "--settings=stars" => Some(layers::Page::Stars),
                _ => None,
            };
            layers.pages.borrow_mut().extend(page);
            let _ = commands.send(Command::LoadPremium);
        }
        if accounts.read(cx).is_demo() && std::env::args().any(|a| a == "--transcription") {
            layers.show_layer(layers::LayerBox::Transcription);
        }

        Self {
            dark,
            dialogs: Vec::new(),
            dialogs_scroll: gpui::ScrollHandle::new(),
            scale_ui: Default::default(),
            selected: None,
            messages: Vec::new(),
            messages_state,
            history_complete: false,
            loading_older: false,
            stick_to_bottom: true,
            item_reveal: None,
            send_flight: None,
            media_flight: None,
            flight_from: None,
            transcripts: HashMap::new(),
            trials_over: None,
            reveal_heights: Default::default(),
            dissolve: Default::default(),
            pending_sends: Vec::new(),
            next_local_id: -1,
            list_appear: None,
            list_wait: Instant::now(),
            flight_text_at: Default::default(),
            send_as: HashMap::new(),
            pinned: HashMap::new(),
            pinned_hidden: HashMap::new(),
            pin_option: false,
            unread_reactions: HashMap::new(),
            reactions_seen: HashSet::new(),
            reactions_button_shown: Fade::new(0., TO_DOWN_DURATION),
            reactions_button_last: None,
            item_scroll: None,
            bot_keyboard_hidden: HashMap::new(),
            history_bar: Scrollbar::default(),
            dialogs_bar: Scrollbar::default(),
            settings_bar: Scrollbar::default(),
            emoji_bar: Scrollbar::default(),
            status_bar: Scrollbar::default(),
            emoji_panel: emoji_panel::EmojiPanel::new(accounts.read(cx).emoji_settings_path()),
            stickers: stickers_panel::StickersPanel::new(),
            gifs: gifs_panel::GifsPanel::new(),
            effects: send_effects::Effects::default(),
            panel_menu: None,
            gif_caption: None,
            emoji_set_box: None,
            emoji_suggest,
            custom_locked,
            emoji_preview: Default::default(),
            reactions_ui: Default::default(),
            premium_ui: Default::default(),
            reaction_fx: Default::default(),
            corner_ui: Default::default(),
            media_ui: Default::default(),
            emoji_set_removing: None,
            columns: Columns::default(),
            columns_path: None,
            column_drag: None,
            row_press: None,
            pin_drag: None,
            table_drag: None,
            row_shifts: HashMap::new(),
            pinned_override: None,
            suppress_open: false,
            scroll_anim: None,
            more_dialogs_requested: 0,
            archive: None,
            focus_ui: Default::default(),
            userpic_slots: Default::default(),
            send_actions: HashMap::new(),
            archive_open: false,
            community_open: None,
            community_title: None,
            communities: HashMap::new(),
            community_join: None,
            archive_slide: None,
            archive_row_slide: None,
            date_slots: Default::default(),
            main_list_offset: 0.,
            extra_chats: HashMap::new(),
            downloads_ui: Default::default(),
            search_ui: Default::default(),
            stories_ui: Default::default(),
            bot_commands: Default::default(),
            search_bar: Default::default(),
            share_bar: Default::default(),
            info_bar: Default::default(),
            polls: Default::default(),
            gift_cards: Default::default(),
            stars: Default::default(),
            star_ref: Default::default(),
            cards: Default::default(),
            status: Default::default(),
            info: info::InfoUi::new(accounts.read(cx).is_demo()),
            userpic_pressed: None,
            autoscroll: None,
            autoscroll_serial: 0,
            clear_revoke: false,
            chat_switch: None,
            last_opened: None,
            _chat_switch_keys: Self::chat_switch_keys(cx),
            window_handle: None,
            reveal_pending: None,
            remembered: HashMap::new(),
            back_stack: Vec::new(),
            slide: None,
            newer_available: false,
            loading_newer: false,
            highlight_query: None,
            pending_focus: None,
            highlight: None,
            center_on: None,
            day_background: None,
            day_background_busy: false,
            chat_wallpapers: HashMap::new(),
            chat_wallpaper_images: Vec::new(),
            chat_wallpaper_busy: false,
            me: cx.entity().downgrade(),
            text_ui: Default::default(),
            unread_target: None,
            unread_bar: None,
            read_till: 0,
            thread_read: None,
            window_active: true,
            sent_active: None,
            viewed: HashSet::new(),
            scan_offset: 0.,
            members: HashMap::new(),
            userpics: HashMap::new(),
            userpic_requests: RefCell::new(HashSet::new()),
            drafts: HashMap::new(),
            draft_tags: HashMap::new(),
            input_text: String::new(),
            draft_generation: 0,
            draft_dirty_since: None,
            layers,
            country_box: None,
            dictation: Default::default(),
            ai: Default::default(),
            window_w: 0.,
            folder_lists: HashMap::new(),
            column_slide: None,
            tabs_anim: None,
            tabs_chosen: None,
            folder_slide: None,
            menu_accounts_toggled: None,
            tabs_bar: std::cell::Cell::new((0., 0.)),
            title_hovered: None,
            jump_hovered: None,
            to_down_shown: Fade::new(0., TO_DOWN_DURATION),
            to_up_shown: Fade::new(0., TO_DOWN_DURATION),
            scroll_date: Fade::new(0., SCROLL_DATE_FADE),
            input,
            search,
            accounts,
            intro: None,
            intro_slide: None,
            reply_to: HashMap::new(),
            select: Default::default(),
            deleting: None,
            forward_box: None,
            share_box: None,
            box_tabs: Default::default(),
            forward_options: None,
            forwarding: HashMap::new(),
            editing: None,
            edits_sent: Vec::new(),
            thread: None,
            forum: None,
            forum_hiding: None,
            rows_view: Default::default(),
            folders: Vec::new(),
            active_folder: 0,
            connection: chrome::Connection::new(),
            button_hovered: None,
            devices: Default::default(),
            button_ripples: Vec::new(),
            pressed_button: None,
            bot_loading: HashMap::new(),
            bot_button_bounds: Default::default(),
            send_switch: (false, Instant::now() - Duration::from_secs(1)),
            fatal: None,
            commands,
            record: Default::default(),
            focus: cx.focus_handle(),
            icon_font: icon_font.into(),
            first_list_frame_logged: false,
            open_on_start: None,
        }
    }

    fn palette(&self) -> &'static Palette {
        if self.select.painting() {
            return tdr_theme::palette_selected(self.dark);
        }
        tdr_theme::palette(self.dark)
    }

    /// A chat's message list: loads older messages near its top, newer ones (in a
    /// window around an older message) at its bottom.
    fn new_messages_state(cx: &mut Context<Self>) -> ListState {
        let state = ListState::new(0, ListAlignment::Bottom, px(600.));
        let view = cx.entity().downgrade();
        state.set_scroll_handler(move |event, _window, cx| {
            let near_top = event.visible_range.start <= LOAD_OLDER_THRESHOLD;
            let at_bottom = event.visible_range.end >= event.count;
            // At the very end now (`visible_range` is of the position before
            // this scroll: from the bottom the first step up still "reaches"
            // the end, and an update then threw the chat back down).
            let at_end_now = !event.is_scrolled;
            let visible_end = event.visible_range.end;
            let view = view.clone();
            cx.defer(move |cx| {
                let _ = view.update(cx, |v, cx| {
                    v.stick_to_bottom = at_end_now && !v.newer_available;
                    let (_, _, offset) = v.scroll_metrics(Area::History);
                    if offset > v.scan_offset + 0.5
                        && let Some(state) = v.selected.and_then(|p| v.pinned.get_mut(&p))
                    {
                        state.clicked = None;
                    }
                    v.stop_scroll_anim(Area::History);
                    v.scrolled(Area::History, cx);
                    v.mark_read(visible_end);
                    if near_top {
                        v.load_older();
                    }
                    if at_bottom {
                        v.load_newer();
                    }
                });
            });
        });
        state
    }

    fn load_newer(&mut self) {
        if self.loading_newer || !self.newer_available {
            return;
        }
        if let Some(peer) = self.selected {
            self.loading_newer = true;
            let _ = self.commands.send(Command::LoadNewer(peer));
        }
    }

    /// A chat's list row, or its header data when it is not in the loaded list.
    fn chat_item(&self, peer: PeerKey) -> Option<&DialogItem> {
        self.dialogs
            .iter()
            .find(|d| d.peer == peer)
            .or_else(|| self.extra_chats.get(&peer))
    }

    /// `InnerWidget::scrollToEntry`: the chat list scrolls just enough to show the
    /// open chat's row.
    fn reveal_in_list(&mut self, peer: PeerKey) {
        let narrow = self.forum.is_some();
        let Some((top, height)) = self.chat_row_place(peer, narrow) else {
            self.reveal_pending = Some(peer);
            return;
        };
        self.reveal_pending = None;
        let (viewport, _, offset) = self.scroll_metrics(Area::Dialogs);
        if viewport <= 0. {
            return;
        }
        if top < offset {
            self.set_scroll(Area::Dialogs, top);
        } else if top + height > offset + viewport {
            self.set_scroll(Area::Dialogs, top + height - viewport);
        }
    }

    /// The open chat, set aside with its list (a fresh list takes its place).
    fn take_current_pane(&mut self, cx: &mut Context<Self>) -> Option<SavedPane> {
        let peer = self.selected?;
        let state = std::mem::replace(&mut self.messages_state, Self::new_messages_state(cx));
        Some(SavedPane {
            peer,
            messages: std::mem::take(&mut self.messages),
            state,
            history_complete: self.history_complete,
            stick_to_bottom: self.stick_to_bottom,
            unread_bar: self.unread_bar.take(),
            read_till: self.read_till,
            newer_available: self.newer_available,
            thread: self.thread.take(),
        })
    }

    /// Keeps a chat's place for when it is opened again, unless it was left at its
    /// bottom.
    fn remember(&mut self, pane: SavedPane) {
        // A thread is not where its chat opens again.
        if pane.thread.is_some() {
            return;
        }
        if pane.stick_to_bottom {
            self.remembered.remove(&pane.peer);
        } else {
            self.remembered.insert(pane.peer, pane);
        }
    }

    /// The open chat is left (another one opens, or Esc): its place is kept.
    fn leave_current(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.take_current_pane(cx) {
            self.remember(pane);
        }
        self.selected = None;
        // A jump still loading is dropped with the chat (tdesktop goes to it
        // anyway once it loads).
        self.pending_focus = None;
        self.item_scroll = None;
    }

    /// A set-aside chat open again, where it was scrolled.
    fn restore_pane(&mut self, pane: SavedPane) {
        self.selected = Some(pane.peer);
        self.messages = pane.messages;
        self.messages_state = pane.state;
        self.history_complete = pane.history_complete;
        self.stick_to_bottom = pane.stick_to_bottom;
        self.unread_bar = pane.unread_bar;
        self.read_till = pane.read_till;
        self.newer_available = pane.newer_available;
        self.thread = pane.thread;
        self.unread_target = None;
        self.loading_older = false;
        self.loading_newer = false;
        self.pending_focus = None;
        self.highlight = None;
        self.center_on = None;
        self.scroll_anim = None;
        self.history_bar.drag = None;
    }

    /// The "go to original" button: the chat the message was saved from slides in,
    /// open at that message (`showPeerHistory(..., Way::Forward, msgId)`); the current
    /// one waits in the back stack.
    fn go_to_original(
        &mut self,
        peer: PeerKey,
        msg_id: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected == Some(peer) {
            if msg_id.is_some() {
                self.pending_focus = msg_id;
                self.stick_to_bottom = false;
                let _ = self.commands.send(Command::OpenChatAt { peer, msg_id });
                cx.notify();
            }
            return;
        }
        self.save_draft(cx);
        if let Some(pane) = self.take_current_pane(cx) {
            self.back_stack.push(pane.clone());
            self.slide = Some(Slide {
                pane,
                forward: true,
                start: Instant::now(),
            });
        }
        self.restore_draft(peer, cx);
        let read_till = self
            .dialogs
            .iter()
            .find(|d| d.peer == peer)
            .map_or(0, |d| d.read_inbox_max_id);
        self.selected = Some(peer);
        self.history_complete = false;
        self.loading_older = false;
        self.loading_newer = false;
        self.newer_available = false;
        self.stick_to_bottom = false;
        self.unread_target = None;
        self.unread_bar = None;
        self.read_till = read_till;
        self.pending_focus = msg_id;
        // At its latest messages when no message is asked for.
        self.stick_to_bottom = msg_id.is_none();
        self.highlight = None;
        self.scroll_anim = None;
        self.history_bar.drag = None;
        let _ = self.commands.send(Command::OpenChatAt { peer, msg_id });
        self.reveal_in_list(peer);
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// The header's back arrow (or Esc): the previous chat slides back in from the
    /// left, where it was, and this one leaves to the right.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_back(true, cx) {
            self.focus_chat(window, cx);
        }
    }

    /// The previous pane again (`tell_data`: the data side goes back too; not
    /// when it never left, as for comments that failed to open).
    fn step_back(&mut self, tell_data: bool, cx: &mut Context<Self>) -> bool {
        let Some(previous) = self.back_stack.pop() else {
            return false;
        };
        self.save_draft(cx);
        let closing = self.take_current_pane(cx);
        let peer = previous.peer;
        self.restore_pane(previous);
        if let Some(pane) = closing {
            self.remember(pane.clone());
            self.slide = Some(Slide {
                pane,
                forward: false,
                start: Instant::now(),
            });
        }
        self.restore_draft(peer, cx);
        // The data side gives back the same history: the list keeps its position.
        if tell_data {
            let _ = self.commands.send(Command::Back);
        }
        self.reveal_in_list(peer);
        cx.notify();
        true
    }

    /// The open chat at its newest messages again (from a window around an older one).
    fn jump_to_latest(&mut self) {
        if let Some(peer) = self.selected {
            self.stick_to_bottom = true;
            self.newer_available = false;
            let root = self.thread.as_ref().and_then(|t| t.root);
            let _ = self.commands.send(match root {
                Some(root) => Command::OpenThread {
                    peer,
                    root,
                    msg_id: None,
                },
                None => Command::OpenChat(peer),
            });
        }
    }

    /// The highlight of a jumped-to message (`ElementHighlighter`): fades in, then
    /// slowly out; a found message's gathers into the found words (`found_part`).
    fn highlight_opacity(&self) -> Option<(i32, f32)> {
        let (id, start) = self.highlight?;
        let t = start.elapsed();
        if self.found_range(id).is_some() {
            let (collapsion, opacity) = found_progress(t)?;
            return Some((id, opacity * (1. - collapsion)));
        }
        let opacity = if t < HIGHLIGHT_IN {
            t.as_secs_f32() / HIGHLIGHT_IN.as_secs_f32()
        } else if t < HIGHLIGHT_IN + HIGHLIGHT_OUT {
            1. - (t - HIGHLIGHT_IN).as_secs_f32() / HIGHLIGHT_OUT.as_secs_f32()
        } else {
            return None;
        };
        Some((id, opacity))
    }

    /// The words the message was found by (`SearchHighlightId`).
    fn found_range(&self, id: i32) -> Option<std::ops::Range<usize>> {
        let (_, query) = self.highlight_query.as_ref().filter(|q| q.0 == id)?;
        let item = self.messages.iter().find(|m| m.id == id)?;
        tdr_data::search::first_highlight(&item.text, query)
    }

    fn found_part(&self, id: i32) -> Option<crate::rich_text::FoundPart> {
        let (_, start) = self.highlight.filter(|h| h.0 == id)?;
        let (collapsion, opacity) = found_progress(start.elapsed())?;
        if collapsion <= 0. {
            return None;
        }
        Some(crate::rich_text::FoundPart {
            range: self.found_range(id)?,
            collapsion,
            opacity,
        })
    }

    /// Where the chat list widths are kept; loads them.
    pub fn set_columns_path(&mut self, path: PathBuf) {
        self.columns = Columns::load(&path);
        self.columns_path = Some(path);
    }

    /// The chat list's width in this window.
    /// The folder column's width (0 without folders).
    /// The folder column fits (`enoughSpaceForFilters`); else the folders are tabs.
    fn filters_vertical(&self) -> bool {
        !self.folders.is_empty() && self.window_w >= lg(WINDOW_MIN_WIDTH + chrome::FILTERS_WIDTH)
    }

    fn filters_width(&self) -> f32 {
        if self.filters_vertical() {
            lg(chrome::FILTERS_WIDTH)
        } else {
            0.
        }
    }

    /// `computeColumnLayout`: narrower than the two columns' minimums, the window
    /// shows the chat list or a chat (`Adaptive::WindowLayout::OneColumn`).
    fn one_column(&self) -> bool {
        self.window_w - self.filters_width() < lg(COLUMN_MIN_LEFT) + lg(COLUMN_MIN_MAIN)
    }

    fn dialogs_width(&self, window: &Window) -> f32 {
        let body = f32::from(window.viewport_size().width) - self.filters_width();
        if self.one_column() {
            return body;
        }
        self.columns.width(self.selected.is_none(), body)
    }

    /// The chat list shows userpics only (tdesktop's `narrow` row context; never in
    /// one column).
    fn narrow(&self, window: &Window) -> bool {
        if let Some(view) = self.rows_view.get() {
            return view.narrow;
        }
        // An open forum narrows the chat list to userpics beside its topics (once
        // they slid in: until then they cover the wide list).
        self.forum
            .as_ref()
            .is_some_and(|f| f.start.elapsed() >= SLIDE_DURATION)
            || (!self.one_column() && self.dialogs_width(window) < COLUMN_MIN_LEFT / 2.)
    }

    /// The open chat's width.
    fn chat_width(&self, window: &Window) -> f32 {
        let body = f32::from(window.viewport_size().width) - self.filters_width();
        if self.one_column() {
            return body;
        }
        body - self.dialogs_width(window)
            - self.emoji_section_width(window)
            - self.info_column_width(window)
    }

    /// In one column, the chat goes back to the list with the slide; the chat closes
    /// when it is done.
    fn start_column_back(&mut self) {
        if self.column_slide.is_some_and(|s| !s.to_chat) {
            return;
        }
        self.column_slide = Some(ColumnSlide {
            start: Instant::now(),
            to_chat: false,
        });
    }

    /// The back arrow over the chat: the previous chat, else (one column) the list.
    fn header_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.back_stack.is_empty() {
            self.go_back(window, cx);
        } else if self.one_column() {
            self.start_column_back();
            cx.notify();
        }
    }

    /// `unreadBadgeIgnoreOne`: the unread count of the other chats on the back arrow,
    /// and whether they are all muted.
    fn others_unread_badge(&self, chat: &DialogItem, cx: &gpui::App) -> Option<(u32, bool)> {
        let state = self.accounts.read(cx).active().map(|s| s.state)?;
        let own = chat.unread.max(0) as u32;
        let count = state.unread.saturating_sub(own);
        (count > 0).then_some((count, state.unread_muted))
    }

    /// The chat list during a folder change from the tabs: `Ui::SlideAnimation`'s
    /// frame, the arriving list moving with `easeOutCirc` and appearing with
    /// `easeInCirc`, the departing one the other way round.
    fn folder_slide_view(
        &mut self,
        live: AnyElement,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(slide) = self.folder_slide.take() else {
            return live;
        };
        let t = slide.start.elapsed().as_secs_f32() * 1000. / FOLDER_SLIDE_DURATION;
        if t >= 1. {
            return live;
        }
        window.request_animation_frame();
        let p = self.palette();
        let (out, inn) = (crate::anim::ease_out_circ(t), crate::anim::ease_in_circ(t));
        let (new_x, old_x) = if slide.left {
            (-width * (1. - out), width * inn)
        } else {
            (width * (1. - out), -width * inn)
        };
        let rows = self.render_old_rows(
            &slide.old,
            slide.old_skip > 0,
            slide.old_offset,
            false,
            window,
            cx,
        );
        self.folder_slide = Some(slide);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(c(p.dialogs_bg))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(old_x))
                    .w(gpui::px(width))
                    .h_full()
                    .opacity(1. - out)
                    .children(rows),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(new_x))
                    .w(gpui::px(width))
                    .h_full()
                    .opacity(inn)
                    .child(live),
            )
            .into_any_element()
    }

    /// The list under, the chat over it sliding in from the right or out
    /// (`Window::SlideAnimation` without fade: the list shifts `slideShift` and
    /// darkens, the chat casts its shadow).
    fn column_slide_view(
        &self,
        under: gpui::Div,
        over: gpui::Div,
        slide: ColumnSlide,
        width: f32,
        window: &mut Window,
    ) -> gpui::Div {
        let p = self.palette();
        let t = (slide.start.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.);
        let progress = if slide.to_chat {
            ease_out_circ(t)
        } else {
            1. - ease_out_circ(t)
        };
        let coord_over = width * (1. - progress);
        let coord_under = -lg(SLIDE_SHIFT) * progress;
        window.request_animation_frame();
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_under))
                    .w(gpui::px(width))
                    .h_full()
                    .flex()
                    .child(under),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(gpui::px(coord_over))
                    .h_full()
                    .bg(c(p.slide_fade_out_bg))
                    .opacity(progress),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_over))
                    .w(gpui::px(width))
                    .h_full()
                    .flex()
                    .child(over),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(
                        coord_over - crate::icons::icon_width(Icon::SlideShadow, window),
                    ))
                    .h_full()
                    .opacity(progress)
                    .child(crate::icons::stretched(
                        Icon::SlideShadow,
                        p.slide_fade_out_shadow_fg,
                        window,
                    )),
            )
    }

    fn dragging(&self) -> bool {
        self.layers.apple.borrow().dragged()
            || self.column_drag.is_some()
            || self.pin_drag.is_some()
            || self.history_bar.drag.is_some()
            || self.dialogs_bar.drag.is_some()
            || self.settings_bar.drag.is_some()
            || self.emoji_bar.drag.is_some()
            || self.status_bar.drag.is_some()
            || self.search_bar.drag.is_some()
            || self.share_bar.drag.is_some()
            || self.info_bar.drag.is_some()
            || self.table_drag.is_some()
            || self.record.held()
            || self.scale_held()
    }

    /// The mouse moved while something is dragged: wherever it is, like Qt's mouse grab
    /// in tdesktop.
    fn drag_moved(&mut self, e: &gpui::MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        if e.pressed_button.is_none() {
            // Released outside the window: no mouse up came.
            self.drag_ended(window, cx);
            return;
        }
        if self.pin_drag.is_some() {
            self.update_pin_drag(f32::from(e.position.y), cx);
        }
        self.apple_moved(e.position, cx);
        if let Some(drag) = &self.column_drag {
            let width = drag.start_width + f32::from(e.position.x - drag.start_mouse_x);
            // The width the column is shown in: without the folders (`MainWidget`).
            let body = f32::from(window.viewport_size().width) - self.filters_width();
            self.columns.drag_to(width, self.selected.is_none(), body);
            cx.notify();
        }
        self.drag_scrollbar(Area::History, e.position.y, cx);
        self.drag_scrollbar(Area::Dialogs, e.position.y, cx);
        self.drag_scrollbar(Area::Settings, e.position.y, cx);
        self.drag_scrollbar(Area::Search, e.position.y, cx);
        self.drag_scrollbar(Area::Share, e.position.y, cx);
        self.drag_scrollbar(Area::Info, e.position.y, cx);
        self.drag_scrollbar(Area::Emoji, e.position.y, cx);
        self.drag_scrollbar(Area::Status, e.position.y, cx);
        self.table_drag_moved(f32::from(e.position.x), cx);
        self.record_mouse_moved(e.position, cx);
        self.scale_moved(e.position.x, false, window, cx);
    }

    fn drag_ended(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.table_drag = None;
        self.row_press = None;
        self.apple_released(cx);
        self.finish_pin_drag(cx);
        if self.column_drag.take().is_some() {
            let body = f32::from(window.viewport_size().width) - self.filters_width();
            self.columns.drag_finished(self.selected.is_none(), body);
            if let Some(path) = &self.columns_path {
                self.columns.save(path);
            }
            cx.notify();
        }
        self.end_drag(Area::History, cx);
        self.end_drag(Area::Dialogs, cx);
        self.end_drag(Area::Settings, cx);
        self.end_drag(Area::Search, cx);
        self.end_drag(Area::Share, cx);
        self.end_drag(Area::Info, cx);
        self.end_drag(Area::Emoji, cx);
        self.end_drag(Area::Status, cx);
        self.record_released(cx);
        self.scale_released(window, cx);
    }

    fn pinned_order(&self) -> Vec<PeerKey> {
        self.dialogs
            .iter()
            .take_while(|d| d.pinned)
            .map(|d| d.peer)
            .collect()
    }

    fn row_pressed(&mut self, peer: PeerKey, y: Pixels) {
        self.row_press = Some(RowPress { peer, start_y: y });
        self.suppress_open = false;
    }

    /// `checkReorderPinnedStart`: a pressed pinned chat moved far enough vertically.
    fn row_press_moved(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(press) = &self.row_press else { return };
        if self.pin_drag.is_some()
            || self.community_open.is_some()
            || f32::from(y - press.start_y).abs() < REORDER_THRESHOLD
        {
            return;
        }
        let (peer, start_y) = (press.peer, f32::from(press.start_y));
        self.row_press = None;
        let order = self.pinned_order();
        if order.len() < 2 || !order.contains(&peer) {
            return;
        }
        // `startReorderPinned`: yadd animates from 0 to the mouse.
        self.pin_drag = Some(PinDrag {
            peer,
            start_y,
            yadd: 0.,
            anim_from: 0.,
            anim_start: Some(Instant::now()),
            start_order: order,
        });
        self.update_pin_drag(f32::from(y), cx);
    }

    /// The current offset of a row sliding into place.
    fn row_shift(&self, peer: PeerKey) -> f32 {
        match self.row_shifts.get(&peer) {
            Some((from, start)) => {
                let t = start.elapsed().as_secs_f32() / PINNED_SHIFT_DURATION.as_secs_f32();
                if t >= 1. {
                    0.
                } else {
                    from * (1. - sine_in_out(t))
                }
            }
            None => 0.,
        }
    }

    /// `updateReorderPinned`: the dragged chat swaps places with a neighbour once it
    /// covers half of it; the neighbour slides into the freed slot.
    fn update_pin_drag(&mut self, y: f32, cx: &mut Context<Self>) {
        let Some(mut drag) = self.pin_drag.take() else {
            return;
        };
        let pinned = self.dialogs.iter().take_while(|d| d.pinned).count();
        let Some(mut index) = self.dialogs[..pinned]
            .iter()
            .position(|d| d.peer == drag.peer)
        else {
            return;
        };
        // The dragged row's own height, and the one it jumps over (forums are higher).
        let narrow = f32::from(self.forum.is_some());
        let height = chat_rows::row_height(&self.dialogs[index], narrow);
        let now = Instant::now();
        let shown_was = drag.shown_yadd();
        let start_was = drag.start_y;
        while index > 0 {
            let over = chat_rows::row_height(&self.dialogs[index - 1], narrow);
            if drag.start_y - y < over / 2. {
                break;
            }
            self.dialogs.swap(index, index - 1);
            let displaced = self.dialogs[index].peer;
            let from = self.row_shift(displaced) - height;
            self.row_shifts.insert(displaced, (from, now));
            index -= 1;
            drag.start_y -= over;
        }
        while index + 1 < pinned {
            let over = chat_rows::row_height(&self.dialogs[index + 1], narrow);
            if y - drag.start_y < over / 2. {
                break;
            }
            self.dialogs.swap(index, index + 1);
            let displaced = self.dialogs[index].peer;
            let from = self.row_shift(displaced) + height;
            self.row_shifts.insert(displaced, (from, now));
            index += 1;
            drag.start_y += over;
        }
        drag.yadd = y - drag.start_y;
        // `yadd = anim::value(yaddWas - shiftHeight, ...)`: a running slide goes on
        // from where it was drawn.
        if drag.animating() {
            drag.anim_from = shown_was - (drag.start_y - start_was);
        }
        self.pin_drag = Some(drag);
        cx.notify();
    }

    /// The dragged chat is released: it slides into its slot, and a new order goes to
    /// the server (`savePinnedOrder`). No chat opens.
    fn finish_pin_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.pin_drag.take() else {
            return;
        };
        self.row_shifts
            .insert(drag.peer, (drag.shown_yadd(), Instant::now()));
        self.suppress_open = true;
        let order = self.pinned_order();
        if order != drag.start_order {
            self.pinned_override = Some((order.clone(), Instant::now()));
            let _ = self.commands.send(Command::ReorderPinned(order));
        }
        cx.notify();
    }

    /// Scrolls `area` to `to` the way tdesktop does: from at most one screen away, in
    /// `slideDuration` (a longer way jumps first).
    fn start_scroll_anim(&mut self, area: Area, to: f32) {
        let (viewport, max, offset) = self.scroll_metrics(area);
        let to_end = to >= max;
        let to = to.clamp(0., max.max(0.));
        let mut from = offset;
        let mut ease_out = false;
        if (to - from).abs() > viewport {
            from = if to > from {
                to - viewport
            } else {
                to + viewport
            };
            self.set_scroll(area, from);
            // The chat ends a jump with easeOutCubic, the chat list keeps sineInOut.
            ease_out = area == Area::History;
        }
        self.scroll_anim = Some(ScrollAnim {
            area,
            from,
            to,
            start: Instant::now(),
            ease_out,
            to_end,
        });
    }

    /// One frame of the scroll animation.
    fn tick_scroll_anim(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(a) = &self.scroll_anim else { return };
        let t = (a.start.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.);
        let eased = if a.ease_out {
            ease_out_cubic(t)
        } else {
            sine_in_out(t)
        };
        let (area, to_end) = (a.area, a.to_end);
        let to = if to_end {
            self.scroll_metrics(area).1.max(a.to)
        } else {
            a.to
        };
        self.set_scroll(area, a.from + (to - a.from) * eased);
        self.bar_mut(area).last_scroll = Some(Instant::now());
        if t < 1. {
            window.request_animation_frame();
            return;
        }
        self.scroll_anim = None;
        if area == Area::History {
            let (_, max, _) = self.scroll_metrics(area);
            if (to_end || to >= max - 1.) && !self.messages.is_empty() {
                self.stick_to_bottom = true;
                // Past the last item: the bottom-aligned list follows its real
                // end whatever heights its items turn out to have (revealing
                // the last item used its estimated height and stopped short).
                self.messages_state.scroll_to(ListOffset {
                    item_ix: self.messages.len(),
                    offset_in_item: px(0.),
                });
                self.mark_read(self.messages.len());
            }
        }
        self.scrolled(area, cx);
    }

    /// The user scrolled `area` by hand: an animation there stops.
    fn stop_scroll_anim(&mut self, area: Area) {
        if self.scroll_anim.as_ref().is_some_and(|a| a.area == area) {
            self.scroll_anim = None;
        }
        if area == Area::History {
            self.item_scroll = None;
        }
    }

    /// While dragging: one layer over the whole window takes the mouse (no hover effects
    /// underneath, the drag cursor everywhere), and window-level listeners follow the
    /// mouse even outside it.
    fn render_drag_capture(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.dragging() {
            return None;
        }

        let view = cx.entity().downgrade();
        let cursor = if self.column_drag.is_some() {
            gpui::CursorStyle::ResizeLeftRight
        } else {
            gpui::CursorStyle::Arrow
        };
        Some(
            div()
                .id("drag-capture")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .cursor(cursor)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let moved = view.clone();
                            window.on_mouse_event(
                                move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture {
                                        let _ = moved
                                            .update(cx, |this, cx| this.drag_moved(e, window, cx));
                                    }
                                },
                            );
                            let released = view.clone();
                            window.on_mouse_event(
                                move |e: &gpui::MouseUpEvent, phase, window, cx| {
                                    if phase == gpui::DispatchPhase::Capture
                                        && matches!(
                                            e.button,
                                            MouseButton::Left | MouseButton::Right
                                        )
                                    {
                                        let _ = released
                                            .update(cx, |this, cx| this.drag_ended(window, cx));
                                    }
                                },
                            );
                        },
                    )
                    .size_full(),
                ),
        )
    }

    /// The chat background (under messages and the empty-chat placeholder): the night
    /// theme's solid color, or the day wallpaper (`day_background`).
    fn with_chat_background(&self, d: gpui::Div, day: Option<AnyElement>) -> gpui::Div {
        match day {
            Some(day) => d.relative().overflow_hidden().child(day),
            None => d.bg(c(tdr_theme::NIGHT_CHAT_BACKGROUND)),
        }
    }

    /// The open chat's own background (`Data::WallPaper` set for the chat):
    /// drawn for the chat area (its width, the window's height under the
    /// title) and placed as tdesktop's `SectionWidget::PaintBackground`
    /// (a picture covering it from its center, a pattern tiled from its top
    /// and center). Kept per chat for the last few chats; while a new size
    /// is drawn the old picture is stretched.
    fn chat_background(
        &mut self,
        top: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let peer = self.selected?;
        let wallpaper = self.chat_wallpapers.get(&peer)?.clone()?;
        let viewport = window.viewport_size();
        let width = self.chat_width(window).max(1.);
        let height = (f32::from(viewport.height) - TITLE_HEIGHT).max(1.);
        let scale = window.scale_factor();
        let size = (
            (width * scale).ceil().max(1.) as u32,
            (height * scale).ceil().max(1.) as u32,
        );
        let found = self
            .chat_wallpaper_images
            .iter()
            .position(|i| i.peer == peer);
        let dark = self.dark;
        let fresh = found.is_some_and(|ix| {
            let drawn = &self.chat_wallpaper_images[ix];
            drawn.size == size && drawn.dark == dark
        });
        if !fresh && !self.chat_wallpaper_busy {
            self.chat_wallpaper_busy = true;
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move {
                        crate::wallpaper::render_chat(&wallpaper, dark, size.0, size.1)
                    })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.chat_wallpaper_busy = false;
                    let images = &mut view.chat_wallpaper_images;
                    if let Some(ix) = images.iter().position(|i| i.peer == peer) {
                        let old = images.remove(ix);
                        cx.drop_image(old.image, None);
                    }
                    images.push(ChatBackgroundImage {
                        peer,
                        size,
                        dark,
                        image: Arc::new(image),
                    });
                    while images.len() > CHAT_BACKGROUNDS_KEPT {
                        let old = images.remove(0);
                        cx.drop_image(old.image, None);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let image = self.chat_wallpaper_images[found?].image.clone();
        Some(
            img(image)
                .absolute()
                .left_0()
                .top(px(-top))
                .w(px(width))
                .h(px(height))
                .object_fit(gpui::ObjectFit::Fill)
                .into_any_element(),
        )
    }

    /// The day wallpaper, shown in the chat area from `top` down. Our own difference
    /// from tdesktop, which draws it for the chat area's exact size and stretches the
    /// old one while it resizes: it is drawn once for the whole screen (the window's
    /// display) and pinned to the window's top left, so resizing the window or the
    /// chat list only shows more or less of it, never stretches or moves it.
    fn day_background(
        &mut self,
        top: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.dark {
            return None;
        }
        let viewport = window.viewport_size();
        let screen = window
            .display(cx)
            .map(|d| d.bounds().size)
            .unwrap_or(viewport);
        let width = f32::from(screen.width).max(f32::from(viewport.width));
        let height = f32::from(screen.height).max(f32::from(viewport.height)) - TITLE_HEIGHT;
        let scale = window.scale_factor();
        let size = (
            (width * scale).ceil().max(1.) as u32,
            (height * scale).ceil().max(1.) as u32,
        );
        // Device pixels one to one.
        let (width, height) = (size.0 as f32 / scale, size.1 as f32 / scale);
        let left = self.filters_width()
            + if self.one_column() {
                0.
            } else {
                self.dialogs_width(window)
            };
        if self.day_background.as_ref().is_none_or(|(s, _)| *s != size) && !self.day_background_busy
        {
            self.day_background_busy = true;
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move { crate::wallpaper::day_background(size.0, size.1) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.day_background_busy = false;
                    if let Some((_, old)) = view.day_background.replace((size, Arc::new(image))) {
                        // Its texture would stay in the atlas otherwise.
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let element = match &self.day_background {
            Some((_, image)) => img(image.clone())
                .absolute()
                .left(px(-left))
                .top(px(-top))
                .w(px(width))
                .h(px(height))
                .object_fit(gpui::ObjectFit::Fill)
                .into_any_element(),
            None => div()
                .absolute()
                .left(px(-left))
                .top(px(-top))
                .w(px(width))
                .h(px(height))
                .overflow_hidden()
                .child(crate::wallpaper::default_gradient())
                .into_any_element(),
        };
        Some(element)
    }

    /// The day wallpaper as last drawn, from its top left, one to one.
    fn day_background_image(&self, window: &Window) -> Option<gpui::Img> {
        let (size, image) = self.day_background.as_ref()?;
        let scale = window.scale_factor();
        Some(
            img(image.clone())
                .absolute()
                .top_0()
                .left_0()
                .w(gpui::px(size.0 as f32 / scale))
                .h(gpui::px(size.1 as f32 / scale))
                .object_fit(gpui::ObjectFit::Fill),
        )
    }

    /// The window gained or lost focus: messages count as seen only in an active window.
    pub fn window_activation_changed(&mut self, active: bool) {
        self.window_active = active;
        if active && self.stick_to_bottom {
            self.mark_read(self.messages.len());
        }
    }

    pub(crate) fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Stories(view) => {
                self.stories_changed(view);
                cx.notify();
            }
            Update::Search(answer) => {
                self.search_answered(answer);
                cx.notify();
            }
            Update::Poll(answer) => self.poll_answered(answer),
            Update::Profile(answer) => self.profile_answered(answer, cx),
            Update::Community(view) => {
                self.community_came(*view, cx);
                cx.notify();
            }
            Update::BotMenu { peer, menu } => {
                let known = (self.dialogs.iter_mut())
                    .chain(self.extra_chats.values_mut())
                    .chain(self.folder_lists.values_mut().flatten());
                for d in known.filter(|d| d.peer == peer) {
                    d.extra.bot_menu = menu.clone();
                }
                cx.notify();
            }
            Update::CustomEmoji { doc, bytes } => {
                crate::custom_emoji::loaded(&doc, bytes);
                cx.notify();
            }
            Update::CustomEmojiFailed(id) => crate::custom_emoji::failed(id),
            Update::EmojiKeywords {
                remote,
                lang,
                version,
                changes,
            } => {
                let changes = changes
                    .into_iter()
                    .map(|c| {
                        if c.added {
                            tdr_emoji::keywords::Change::Add {
                                keyword: c.keyword,
                                emoticons: c.emoticons,
                            }
                        } else {
                            tdr_emoji::keywords::Change::Delete {
                                keyword: c.keyword,
                                emoticons: c.emoticons,
                            }
                        }
                    })
                    .collect();
                crate::emoji_suggest::apply_difference(remote, &lang, version, changes);
                self.emoji_keywords_came(cx);
            }
            Update::AvailableReactions {
                list,
                top,
                recent,
                tags,
                my_tags,
            } => {
                self.reactions_came(list, top, recent, (tags, my_tags));
                cx.notify();
            }
            Update::MediaImage { key, image, size } => {
                self.media_picture_came(key, Some((image, size)));
                cx.notify();
            }
            Update::MediaFailed(key) => {
                self.media_picture_came(key, None);
            }
            Update::MediaProgress { key, loaded } => {
                self.media_progress_came(key, loaded);
                cx.notify();
            }
            Update::VideoUserpic(found) => {
                self.video_userpic_came(found);
                cx.notify();
            }
            Update::VideoStream { key, file } => {
                self.video_stream_came(key, file);
                cx.notify();
            }
            Update::DocumentState { key, loaded, path } => {
                self.document_state_came(key.clone(), loaded);
                self.document_path_came(&key, path, cx);
                cx.notify();
            }
            Update::Downloads(items) => {
                self.downloads_came(items);
                cx.notify();
            }
            Update::DownloadStarted(item) => {
                self.download_started(item);
                cx.notify();
            }
            Update::DownloadDone(item) => {
                self.download_done(item, cx);
                cx.notify();
            }
            Update::DownloadGone { key, failed } => {
                self.download_gone(&key, failed, cx);
                cx.notify();
            }
            Update::Statuses(lists) => {
                self.statuses_came(lists);
                cx.notify();
            }
            Update::Dice(emoji, list) => {
                self.dice_came(emoji, list);
                cx.notify();
            }
            Update::Greetings(list) => {
                self.greetings_came(list);
                cx.notify();
            }
            Update::GiveawayInfo(info) => {
                self.giveaway_info_came(info);
                cx.notify();
            }
            Update::GiftBoxes(boxes) => {
                self.gift_boxes_came(boxes);
                cx.notify();
            }
            Update::AnimatedEmoji(list) => {
                self.animated_emoji_came(list);
                cx.notify();
            }
            Update::PremiumOptions(options) => {
                self.premium_ui.set_options(options);
                cx.notify();
            }
            Update::SavedTags(tags) => {
                self.reactions_ui.my_tags = tags;
                cx.notify();
            }
            Update::EmojiGroups(groups) => {
                self.emoji_panel.groups = groups;
                cx.notify();
            }
            Update::EmojiSets {
                installed,
                featured,
            } => {
                self.emoji_panel.set_sets(installed, featured);
                cx.notify();
            }
            Update::Stickers(answer) => self.stickers_answer(answer, cx),
            Update::EmojiSetLoaded { set, found } => {
                if let Some(found) = &found {
                    self.sticker_set_loaded(found);
                }
                self.status_set_came(&set, found.as_ref());
                self.emoji_set_loaded(set, found);
                cx.notify();
            }
            Update::Archive(info) => {
                // An emptied archive closes (`Widget::refreshFolderTopBar`).
                if info.is_none() && self.archive_open {
                    self.archive_open = false;
                    self.dialogs = self
                        .folder_lists
                        .get(&self.active_folder)
                        .cloned()
                        .unwrap_or_default();
                    let _ = self.commands.send(Command::CloseArchive);
                }
                self.archive = info;
            }
            Update::Dialogs { folder, mut list } => {
                // A list that was not there yet fades in over its placeholders.
                if folder == self.shown_list_id() && self.list_loading() {
                    self.list_appear = Some(Instant::now());
                }
                // `Data::ChatFilters`: every folder's list is kept; a list arriving for
                // another folder than the open one waits there.
                self.folder_lists.insert(folder, list.clone());
                if folder != self.shown_list_id() {
                    return;
                }
                // The open chat stays open when the list no longer has it (another
                // folder is shown): its header data is kept aside.
                if let Some(peer) = self.selected
                    && !list.iter().any(|d| d.peer == peer)
                    && let Some(item) = self.dialogs.iter().find(|d| d.peer == peer)
                {
                    self.extra_chats.insert(peer, item.clone());
                }
                if let Some((order, at)) = &self.pinned_override {
                    let current: Vec<PeerKey> = list
                        .iter()
                        .take_while(|d| d.pinned)
                        .map(|d| d.peer)
                        .collect();
                    if current == *order || at.elapsed() > Duration::from_secs(5) {
                        self.pinned_override = None;
                    } else {
                        apply_pinned_order(&mut list, order);
                    }
                }
                if self.pin_drag.is_some() {
                    apply_pinned_order(&mut list, &self.pinned_order());
                }
                if self.dialogs.is_empty() {
                    tracing::info!(elapsed = ?crate::STARTED.elapsed(), chats = list.len(), "ui: chat list received");
                }
                self.dialogs = list;
                if let Some(peer) = self.reveal_pending
                    && self.selected == Some(peer)
                {
                    self.reveal_in_list(peer);
                }
                if let Some(i) = self.open_on_start.take()
                    && let Some(peer) = self.dialogs.get(i).map(|d| d.peer)
                {
                    self.start_opening(peer);
                }
            }
            Update::CommentsFailed { channel } => {
                let opening = self.thread.as_ref().is_some_and(|t| {
                    t.root.is_none() && matches!(t.kind, threads::ThreadKind::Comments)
                });
                if opening && self.back_stack.last().is_some_and(|p| p.peer == channel) {
                    self.thread = None;
                    self.step_back(false, cx);
                }
            }
            Update::ThreadCount { peer, root, count } => {
                if self.selected == Some(peer)
                    && let Some(t) = &mut self.thread
                    && t.root.is_none_or(|r| r == root)
                {
                    t.count = Some(count);
                }
            }
            Update::Topics { peer, topics } => {
                if let Some(forum) = &mut self.forum
                    && forum.peer == peer
                {
                    if forum.topics.is_none() {
                        forum.appear = Some(Instant::now());
                    }
                    forum.topics = Some(topics);
                }
            }
            Update::History {
                peer,
                messages,
                complete,
                newer,
                focus,
                thread,
            } => {
                // A thread's history goes to the thread view, the chat's to the chat.
                let view_root = self.thread.as_ref().map(|t| t.root);
                let ours = match (&mut self.thread, thread) {
                    (None, None) => true,
                    (Some(t), Some(root)) if t.root.is_none_or(|r| r == root) => {
                        t.root = Some(root);
                        true
                    }
                    _ => false,
                };
                if crate::profile::thread_log() {
                    eprintln!(
                        "[thread] history peer={peer:?} thread={thread:?} view={view_root:?}                          selected={} ours={ours} n={} complete={complete} newer={newer}",
                        self.selected == Some(peer),
                        messages.len()
                    );
                }
                if self.selected == Some(peer) && ours {
                    self.history_complete = complete;
                    self.loading_older = false;
                    self.loading_newer = false;
                    self.newer_available = newer;
                    if newer {
                        self.stick_to_bottom = false;
                    }
                    if let Some(id) = focus {
                        if messages.iter().any(|m| m.id == id) {
                            self.pending_focus = Some(id);
                            self.unread_target = None;
                            self.stick_to_bottom = false;
                        } else {
                            // `countInitialScrollTop`: shown as usual, with a toast.
                            self.pending_focus = None;
                            self.show_toast("Message doesn't exist.", None);
                        }
                    }
                    self.polls_came(&messages);
                    let mut messages = self.merge_pending(peer, messages);
                    self.apply_transcripts(&mut messages, true);
                    self.set_messages(messages);
                    // A short chat may not fill the view, so no scroll would ever ask for more.
                    if self.messages.len() < 20 {
                        self.load_older();
                    }
                }
            }
            Update::Draft { peer, text } => {
                // tdesktop's `applyCloudDraft`: the open chat's field shows it at once.
                self.drafts.insert(peer, text.clone());
                if self.selected == Some(peer) {
                    self.draft_generation += 1;
                    self.draft_dirty_since = None;
                    let text = text.unwrap_or_default();
                    let tags = self.tags_of(peer, &text);
                    self.set_draft_text(text, tags, cx);
                }
            }
            Update::ChatInfo(item) => {
                if crate::profile::thread_log() {
                    eprintln!("[thread] chat info peer={:?}", item.peer);
                }
                self.extra_chats.insert(item.peer, *item);
            }
            Update::Pinned { peer, list } => self.set_pinned(peer, list),
            Update::OpenUrl(url) => cx.open_url(&url),
            Update::SendAction {
                peer,
                root,
                user,
                name,
                action,
            } => self.send_action_came(peer, root, user, name, action, cx),
            Update::Transcript {
                peer,
                msg_id,
                state,
            } => self.transcript_came(peer, msg_id, state),
            Update::TranscribeTrials { left, until } => self.trials_came(left, until),
            Update::SendFailed { peer, text } => self.send_failed(peer, text, cx),
            Update::Edited { peer, id, error } => self.edited(peer, id, error, cx),
            Update::ForwardTargets { list, folders } => {
                self.share_targets_came(&list, folders);
                self.forward_targets_came(list);
            }
            Update::ShareTopics { peer, topics } => self.share_topics_came(peer, topics),
            Update::PostLink(url) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                let icon = Some(crate::toast::ToastIcon::Copy);
                self.show_toast("Link copied to clipboard.", icon);
            }
            Update::UnreadReactions { peer, ids } => {
                let seen = &self.reactions_seen;
                let ids: Vec<i32> = ids
                    .into_iter()
                    .filter(|id| !seen.contains(&(peer, *id)))
                    .collect();
                self.unread_reactions.insert(peer, ids);
            }
            Update::BotAnswered { peer, msg_id } => {
                self.bot_loading
                    .retain(|&(p, m, _, _), _| !(p == peer && m == msg_id));
            }
            Update::Wallpaper { peer, wallpaper } => {
                // The cache's copy first, the server's after: the same one
                // keeps its picture.
                let same =
                    self.chat_wallpapers
                        .get(&peer)
                        .is_some_and(|old| match (old, &wallpaper) {
                            (Some(a), Some(b)) => a == b,
                            (None, None) => true,
                            _ => false,
                        });
                if !same {
                    self.chat_wallpapers.insert(peer, wallpaper);
                    if let Some(ix) = self
                        .chat_wallpaper_images
                        .iter()
                        .position(|i| i.peer == peer)
                    {
                        let old = self.chat_wallpaper_images.remove(ix);
                        cx.drop_image(old.image, None);
                    }
                }
            }
            Update::SendAs { peer, list, chosen } => {
                self.send_as.insert(peer, (list, chosen));
            }
            Update::Members { peer, text } => {
                self.members.insert(peer, text);
            }
            Update::Userpic {
                peer,
                photo_id,
                image,
                bytes,
            } => {
                self.userpics.insert(
                    peer,
                    Userpic {
                        photo_id,
                        bytes,
                        image: RefCell::new(Some(image)),
                        used: std::cell::Cell::new(Instant::now()),
                    },
                );
            }
            Update::Connected(connected) => self.set_connected(connected, cx),
            // The accounts keep these (the menu reads them there).
            Update::Me(_) | Update::AccountState(_) => {}
            Update::Folders(list) => {
                if !list.iter().any(|f| f.id == self.active_folder) {
                    self.active_folder = 0;
                }
                self.folders = list;
            }
            Update::Deleted { peer, ids } => {
                self.info_deleted(peer, &ids);
                if self.selected == Some(peer) {
                    self.dissolve.deleted(ids);
                }
            }
            Update::Toast(text) => self.show_toast(&text, None),
            Update::AiComposed { serial, result } => self.ai_composed(serial, result, cx),
            Update::AiTones(tones) => self.ai_tones_updated(tones, cx),
            Update::AiToneCreated(result) => self.ai_tone_created(result, cx),
            Update::AiToneUpdated(result) => self.ai_tone_updated(result, cx),
            Update::AiToneResolved { slug, result } => self.ai_tone_resolved(slug, result, cx),
            Update::AiToneExample { serial, result } => self.ai_tone_example(serial, result, cx),
            Update::AiToneSaved(result) => self.ai_tone_saved(result, cx),
            Update::PhoneResolved { phone, user } => self.phone_resolved(&phone, user),
            Update::BankCard { number, data } => self.bank_card_resolved(&number, data),
            Update::Resolved {
                peer,
                profile: true,
                ..
            } => self.show_peer_info(peer, cx),
            Update::Resolved { peer, msg_id, .. } => {
                // From a profile's text: the chat takes its place.
                if self.layers.special() == Some(layers::Special::Profile) {
                    self.layers.hide_all();
                }
                self.text_ui.pending_open = Some((peer, msg_id));
                // The Premium bot's chat opens from its page.
                if self.layers.settings_shown() && self.layers.page() == layers::Page::Premium {
                    self.layers.hide_all();
                }
            }
            Update::Fatal(e) => self.fatal = Some(e),
            // `Accounts` takes the account away.
            Update::LoggedOut => {}
        }
        cx.notify();
    }

    /// Replaces the shown messages, keeping the scroll position (or the bottom). The
    /// first history of a chat with unread messages opens at the first unread one with
    /// the "Unread messages" bar, as in tdesktop.
    fn set_messages(&mut self, new: Vec<MessageItem>) {
        let mut reveal = None;
        // A jumped-to message: shown in the middle, highlighted.
        if let Some(id) = self.pending_focus
            && let Some(ix) = new.iter().position(|m| m.id == id)
        {
            self.pending_focus = None;
            self.highlight = Some((id, Instant::now()));
            self.center_on = Some(ix);
            reveal = Some(ix);
        }
        if let Some(read_till) = self.unread_target
            && !new.is_empty()
        {
            self.unread_target = None;
            if let Some(ix) = new.iter().position(|m| m.id > read_till && !m.out) {
                self.unread_bar = Some(new[ix].id);
                self.stick_to_bottom = false;
                reveal = Some(ix);
            }
        }
        // `newItemAdded` at the bottom: the new messages slide in.
        let old_last = self.messages.last().map(|m| m.id);
        let appended = old_last
            .and_then(|id| new.iter().position(|m| m.id == id))
            .map_or(0, |at| new.len() - at - 1);
        self.update_list(new);
        let revealing = reveal.is_none()
            && self.stick_to_bottom
            && (1..=ITEM_REVEAL_MAX).contains(&appended)
            && self.messages.len() > appended
            && !crate::profile::off("reveal");
        if revealing {
            // Our message just sent flies from the field.
            // Only a text in its bubble: large emoji and media just appear.
            let last = (self.messages.last())
                .filter(|m| m.out && !m.text.is_empty() && self.media_plan(m, &[m]).is_none());
            let flight = match (&mut self.send_flight, last) {
                (Some(f), Some(m)) if f.matches(&m.text) || (f.msg_id.is_none() && !f.late()) => {
                    f.arrived(m.id);
                    true
                }
                _ => false,
            };
            let len = self.messages.len();
            self.item_reveal = Some(ItemReveal {
                ids: self.messages[len - appended..]
                    .iter()
                    .map(|m| m.id)
                    .collect(),
                start: None,
                shown: 0.,
                flight,
            });
            self.reveal_heights.borrow_mut().clear();
            self.messages_state.scroll_to(ListOffset {
                item_ix: len,
                offset_in_item: px(0.),
            });
            self.mark_read(len);
        }
        if revealing {
        } else if let Some(ix) = reveal {
            self.messages_state.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
        } else if self.stick_to_bottom && !self.messages.is_empty() {
            // Past the last item: the bottom-aligned list then follows its end, also
            // while the new items get their real heights (revealing the last item
            // would use its estimated height and cut it).
            self.messages_state.scroll_to(ListOffset {
                item_ix: self.messages.len(),
                offset_in_item: px(0.),
            });
            self.mark_read(self.messages.len());
        }
    }

    /// What the list showed at its last layout: posts there count as viewed
    /// (`markingAsViewed && hasViews`), and the pinned bar follows the
    /// message at the bottom edge (`findViewForPinnedTracking`).
    fn scan_visible(&mut self) {
        let Some(peer) = self.selected else { return };
        let (_, _, offset) = self.scroll_metrics(Area::History);
        self.scan_offset = offset;
        let len = self.messages.len();
        let viewport = self.messages_state.viewport_bounds();
        if len == 0 || viewport.size.height <= gpui::px(0.) {
            return;
        }
        let first = self
            .messages_state
            .logical_scroll_top()
            .item_ix
            .min(len - 1);
        let mut views = Vec::new();
        let mut reactions_seen = Vec::new();
        let mut bottom_id = None;
        let mut polls = Vec::new();
        for ix in first..len {
            let Some(bounds) = self.messages_state.bounds_for_item(ix) else {
                break;
            };
            if bounds.top() >= viewport.bottom() {
                break;
            }
            let m = &self.messages[ix];
            if bounds.bottom() <= viewport.top() || m.id <= 0 {
                continue;
            }
            bottom_id = Some(m.id);
            if self.window_active
                && let Some(tdr_data::media::MediaView::Poll(p)) = m.media_view.as_deref()
            {
                polls.push((m.id, p.id));
            }
            // `withReaction`: read once the reactions (at the bubble's
            // bottom) are on screen.
            if self.window_active
                && m.reactions.as_ref().is_some_and(|r| r.unread)
                && bounds.bottom() <= viewport.bottom()
                && self.reactions_seen.insert((peer, m.id))
            {
                reactions_seen.push(m.id);
            }
            let has_views =
                m.views_text.is_some() || m.post.as_ref().is_some_and(|p| p.views.is_some());
            if has_views && self.window_active && self.viewed.insert((peer, m.id)) {
                views.push(m.id);
            }
        }
        for (id, poll) in polls {
            self.refresh_poll(peer, id, poll);
        }
        if !views.is_empty() {
            let _ = self
                .commands
                .send(Command::ViewMessages { peer, ids: views });
        }
        if !reactions_seen.is_empty() {
            if let Some(list) = self.unread_reactions.get_mut(&peer) {
                list.retain(|id| !reactions_seen.contains(id));
            }
            let _ = self.commands.send(Command::ReadContents {
                peer,
                ids: reactions_seen,
            });
        }
        if self.thread.is_none() {
            let less_than = bottom_id.map_or(i32::MAX, |id| id.saturating_add(1));
            self.track_pinned(less_than, false);
        }
    }

    /// `revealItemsCallback`: the list stays at its end less what is left of
    /// the new messages' height, so they rise from under the field. Their
    /// height is known once they were laid out.
    fn step_item_reveal(&mut self, window: &mut Window) {
        let Some(reveal) = self.item_reveal.as_mut() else {
            return;
        };
        if !self.stick_to_bottom {
            self.item_reveal = None;
            return;
        }
        window.request_animation_frame();
        // The new messages' heights, measured inside their growing slots.
        let total: Option<f32> = {
            let heights = self.reveal_heights.borrow();
            reveal.ids.iter().map(|id| heights.get(id).copied()).sum()
        };
        if reveal.start.is_none() && total.is_some() {
            reveal.start = Some(Instant::now());
        }
        // `revealItemsCallback`: easeOutCirc over `itemRevealDuration`, or
        // the flight's own curve (`MessageSendingReveal`).
        let (progress, done) = if reveal.flight {
            match &self.send_flight {
                Some(f) => (f.reveal_progress().unwrap_or(0.), f.done()),
                None => (1., true),
            }
        } else {
            match reveal.start {
                Some(start) => {
                    let t = start.elapsed().as_secs_f32() / ITEM_REVEAL.as_secs_f32();
                    (crate::anim::ease_out_circ(t.min(1.)), t >= 1.)
                }
                None => (0., false),
            }
        };
        if done {
            self.item_reveal = None;
            self.reveal_heights.borrow_mut().clear();
        } else {
            reveal.shown = total.unwrap_or(0.) * progress;
        }
    }

    /// While new messages come in (`_itemsRevealHeight`): how much of message
    /// `id` the list shows, its height growing from nothing (the list stays
    /// at its end, so what is above moves up with it).
    fn reveal_clip(&self, id: i32) -> Option<f32> {
        let reveal = self.item_reveal.as_ref()?;
        let at = reveal.ids.iter().position(|i| *i == id)?;
        let heights = self.reveal_heights.borrow();
        let before: f32 = reveal.ids[..at]
            .iter()
            .map(|i| heights.get(i).copied().unwrap_or(0.))
            .sum();
        let own = heights.get(&id).copied().unwrap_or(0.);
        Some((reveal.shown - before).clamp(0., own))
    }

    /// Tells the list exactly what changed: older messages prepended, new ones appended,
    /// edits in place. (A full reset would lose the position.) Neighbours of changed
    /// messages are re-measured too: grouping and date dividers depend on them.
    fn update_list(&mut self, new: Vec<MessageItem>) {
        let old = std::mem::take(&mut self.messages);
        if let Some(peer) = self.selected {
            self.diff_reactions(peer, &old, &new);
        }
        self.dissolve_removed(&old, &new);
        // Scrolled up, the message at the top stays where it is, whatever comes
        // or goes around it (re-measuring it would put its top at the top, a
        // window of history dropping its oldest message would shift the rest).
        let top = self.messages_state.logical_scroll_top();
        // Deleted itself, its space is now over the next message.
        let anchor = (old.get(top.item_ix..).unwrap_or_default().iter())
            .find(|m| new.iter().any(|n| n.id == m.id))
            .map(|m| (m.id, top.offset_in_item));
        self.splice_list(old, new);
        if let Some((id, offset_in_item)) = anchor
            && let Some(ix) = self.messages.iter().position(|m| m.id == id)
        {
            self.messages_state.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item,
            });
        }
        self.forget_deleted_selected();
    }

    fn splice_list(&mut self, mut old: Vec<MessageItem>, new: Vec<MessageItem>) {
        // Messages deleted from what is shown: the others keep their heights.
        if let (Some(first), Some(last)) = (new.first(), new.last()) {
            let kept: std::collections::HashSet<i32> = new.iter().map(|m| m.id).collect();
            let inside = first.id..=last.id.max(old.last().map_or(0, |m| m.id));
            for i in (0..old.len()).rev() {
                let id = old[i].id;
                if kept.contains(&id) || !inside.contains(&id) || !self.dissolve.was_deleted(id) {
                    continue;
                }
                self.messages_state.splice(i..i + 1, 0);
                old.remove(i);
                // Its neighbours' groups and dates change.
                for at in [i.checked_sub(1), Some(i)].into_iter().flatten() {
                    if at < old.len() {
                        self.messages_state.splice(at..at + 1, 1);
                    }
                }
            }
        }
        // The newest messages shown, a new one came: the oldest went away.
        if let Some(dropped) = new
            .first()
            .and_then(|first| old.iter().position(|m| m.id == first.id))
            .filter(|&d| d > 0)
            && new.len() >= old.len() - dropped
            && new.iter().zip(&old[dropped..]).all(|(a, b)| a.id == b.id)
        {
            self.messages_state.splice(0..dropped, 0);
            old.drain(..dropped);
            if !old.is_empty() {
                // The new first message gets its date and its own header.
                self.messages_state.splice(0..1, 1);
            }
        }
        let same_block = old.first().and_then(|first| {
            let k = new.iter().position(|m| m.id == first.id)?;
            let matches = new.len() >= k + old.len()
                && new[k..k + old.len()]
                    .iter()
                    .zip(&old)
                    .all(|(a, b)| a.id == b.id);
            matches.then_some(k)
        });
        match same_block {
            Some(prepended) => {
                let changed: Vec<usize> = (0..old.len())
                    .filter(|&i| new[prepended + i] != old[i])
                    .collect();
                let appended = new.len() - prepended - old.len();
                let old_len = old.len();
                self.messages = new;
                if prepended > 0 {
                    // The old first message may now be attached to the new previous one.
                    self.messages_state.splice(0..0, prepended);
                    self.messages_state.splice(prepended..prepended + 1, 1);
                }
                for i in changed {
                    let at = prepended + i;
                    self.messages_state.splice(at..at + 1, 1);
                }
                if appended > 0 {
                    let at = prepended + old_len;
                    // The old last message loses its avatar if the new one continues the group.
                    if at > 0 {
                        self.messages_state.splice(at - 1..at, 1);
                    }
                    self.messages_state.splice(at..at, appended);
                }
            }
            None => {
                let top = self.messages_state.logical_scroll_top();
                let at_bottom = top.item_ix >= old.len();
                let len = new.len();
                self.messages = new;
                self.messages_state.reset(len);
                // (`update_list` moves it to the same message when it is still there.)
                if !at_bottom && len > 0 {
                    self.messages_state.scroll_to(ListOffset {
                        item_ix: top.item_ix.min(len - 1),
                        offset_in_item: top.offset_in_item,
                    });
                }
            }
        }
    }

    /// The messages before `visible_end` were seen: tell the server (tdesktop's
    /// `readInboxTill`), if the window is active.
    fn mark_read(&mut self, visible_end: usize) {
        let Some(peer) = self.selected else { return };
        if !self.window_active || visible_end == 0 {
            return;
        }
        if let Some(thread) = &self.thread {
            // `RepliesList::readTill`: comments and topics are read by
            // their own request.
            let Some(root) = thread.root.filter(|r| *r > 0) else {
                return;
            };
            let Some(last) = self.messages[..visible_end.min(self.messages.len())]
                .iter()
                .rev()
                .find(|m| m.id > 0)
            else {
                return;
            };
            let sent = match self.thread_read {
                Some((p, r, max)) if p == peer && r == root => max,
                _ => 0,
            };
            if last.id > sent {
                self.thread_read = Some((peer, root, last.id));
                let _ = self.commands.send(Command::ReadThread {
                    peer,
                    root,
                    max_id: last.id,
                });
            }
            return;
        }
        let Some(last) = self.messages.get(visible_end.min(self.messages.len()) - 1) else {
            return;
        };
        let has_unread = self.messages[..visible_end.min(self.messages.len())]
            .iter()
            .any(|m| !m.out && m.id > self.read_till);
        if last.id > self.read_till && has_unread {
            self.read_till = last.id;
            let _ = self.commands.send(Command::Read {
                peer,
                max_id: last.id,
            });
        }
    }

    fn load_older(&mut self) {
        if self.loading_older || self.history_complete || self.messages.is_empty() {
            return;
        }
        if crate::profile::thread_log() {
            eprintln!("[thread] load older sent: n={}", self.messages.len());
        }
        if let Some(peer) = self.selected {
            self.loading_older = true;
            let _ = self.commands.send(Command::LoadOlder(peer));
        }
    }

    fn bar_mut(&mut self, area: Area) -> &mut Scrollbar {
        match area {
            Area::History => &mut self.history_bar,
            Area::Dialogs => &mut self.dialogs_bar,
            Area::Settings => &mut self.settings_bar,
            Area::Emoji => &mut self.emoji_bar,
            Area::Status => &mut self.status_bar,
            Area::Search => &mut self.search_bar,
            Area::Share => &mut self.share_bar,
            Area::Info => &mut self.info_bar,
        }
    }

    fn bar(&self, area: Area) -> &Scrollbar {
        match area {
            Area::History => &self.history_bar,
            Area::Dialogs => &self.dialogs_bar,
            Area::Settings => &self.settings_bar,
            Area::Emoji => &self.emoji_bar,
            Area::Status => &self.status_bar,
            Area::Search => &self.search_bar,
            Area::Share => &self.share_bar,
            Area::Info => &self.info_bar,
        }
    }

    /// A list scrolled: show its scrollbar (and the floating date) for a moment
    /// (`ScrollArea::scrolled` -> `hideTimeout(st.hiding)`).
    fn scrolled(&mut self, area: Area, cx: &mut Context<Self>) {
        let bar = self.bar_mut(area);
        bar.last_scroll = Some(Instant::now());
        bar.hide_timeout(SCROLL_HIDE_AFTER);
        cx.notify();
        Self::wake_after(SCROLL_HIDE_AFTER, cx);
    }

    /// The mouse entered or left a list (`ScrollArea::enterEventHook/leaveEventHook`):
    /// its scrollbar shows for a second, or hides at once.
    fn area_hovered(&mut self, area: Area, hovered: bool, cx: &mut Context<Self>) {
        let bar = self.bar_mut(area);
        if hovered {
            bar.hide_timeout(SCROLL_HIDE_AFTER);
            Self::wake_after(SCROLL_HIDE_AFTER, cx);
        } else if bar.drag.is_none() {
            bar.hide_timeout(Duration::ZERO);
        }
        cx.notify();
    }

    /// A render after `delay` (timers are checked while rendering).
    fn wake_after(delay: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(delay + Duration::from_millis(20))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The draft of a chat as this view knows it.
    fn draft_of(&self, peer: PeerKey) -> Option<String> {
        match self.drafts.get(&peer) {
            Some(text) => text.clone(),
            None => self
                .dialogs
                .iter()
                .find(|d| d.peer == peer)
                .and_then(|d| d.draft.clone()),
        }
        .filter(|t| !t.trim().is_empty())
    }

    /// Keeps the unsent text of the open chat as its draft, locally and (shortly) in
    /// the cloud: tdesktop saves both when a chat is left.
    fn save_draft(&mut self, cx: &mut Context<Self>) {
        // A message's text being edited is not a draft.
        self.end_editing(cx);
        let text = self.input.read(cx).text();
        if let Some(prev) = self.selected {
            let tags = self.input.read(cx).tags();
            if tags.is_empty() {
                self.draft_tags.remove(&prev);
            } else {
                self.draft_tags.insert(prev, (text.clone(), tags));
            }
            self.drafts
                .insert(prev, (!text.trim().is_empty()).then(|| text.clone()));
            self.draft_dirty_since = None;
            self.draft_generation += 1;
            let _ = self.commands.send(Command::SaveDraft {
                peer: prev,
                text,
                cloud: true,
            });
        }
    }

    /// Replaces the field's text without treating it as typing.
    fn set_input_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.set_input_text_with_tags(text, Vec::new(), cx);
    }

    fn set_input_text_with_tags(
        &mut self,
        text: String,
        tags: Vec<TagSpan>,
        cx: &mut Context<Self>,
    ) {
        self.input_text = text.clone();
        self.input
            .update(cx, |input, cx| input.set_text_with_tags(text, tags, cx));
    }

    /// Quotes in the field have the user's own color (`coloredQuoteCache` of the
    /// session user's color index): the color of our messages' author.
    fn update_quote_color(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter().find(|m| m.out && m.service.is_none()) {
            let color = name_color(self.palette(), m.author.color);
            self.input.update(cx, |i, cx| i.set_quote_color(color, cx));
        }
    }

    /// The field gets the draft of `peer` (with its formatting).
    fn restore_draft(&mut self, peer: PeerKey, cx: &mut Context<Self>) {
        let text = self.draft_of(peer).unwrap_or_default();
        let tags = self.tags_of(peer, &text);
        self.set_input_text_with_tags(text, tags, cx);
    }

    fn tags_of(&self, peer: PeerKey, text: &str) -> Vec<TagSpan> {
        match self.draft_tags.get(&peer) {
            Some((saved, tags)) if saved == text => tags.clone(),
            _ => Vec::new(),
        }
    }

    /// The field may have changed: tdesktop's draft timers. The local draft is saved a
    /// second after typing stops (at the latest every 5 s while typing on), the cloud
    /// one after 14 s without typing.
    fn input_changed(&mut self, cx: &mut Context<Self>) {
        const SAVE_DRAFT: Duration = Duration::from_millis(1000); // kSaveDraftTimeout
        const SAVE_DRAFT_ANYWAY: Duration = Duration::from_secs(5); // kSaveDraftAnywayTimeout
        const SAVE_CLOUD_DRAFT_IDLE: Duration = Duration::from_secs(14); // kSaveCloudDraftIdleTimeout
        let text = self.input.read(cx).text();
        self.update_send_state(!text.is_empty() || self.sends_empty());
        if !text.is_empty() {
            self.refresh_emoji_keywords();
        }
        if text == self.input_text {
            return;
        }
        self.input_text = text.clone();
        if self.editing.is_some() {
            return;
        }
        let Some(peer) = self.selected else { return };
        self.drafts
            .insert(peer, (!text.trim().is_empty()).then(|| text.clone()));
        self.draft_generation += 1;
        let generation = self.draft_generation;
        let since = *self.draft_dirty_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= SAVE_DRAFT_ANYWAY {
            self.draft_dirty_since = Some(Instant::now());
            let _ = self.commands.send(Command::SaveDraft {
                peer,
                text: text.clone(),
                cloud: false,
            });
        }
        for (delay, cloud) in [(SAVE_DRAFT, false), (SAVE_CLOUD_DRAFT_IDLE, true)] {
            let text = text.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |this, _| {
                    if this.draft_generation == generation && this.selected == Some(peer) {
                        if !cloud {
                            this.draft_dirty_since = None;
                        }
                        let _ = this.commands.send(Command::SaveDraft { peer, text, cloud });
                    }
                });
            })
            .detach();
        }
    }

    /// Esc: closes the main menu, or else the open chat (back to "Select a chat"), as
    /// in tdesktop.
    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.autoscroll_stop() {
            cx.notify();
            return;
        }
        if self.text_ui.menu.is_none() && (self.hide_effect() || self.hide_box_panel()) {
            cx.notify();
            return;
        }
        if self.text_ui.menu.is_none() && self.panel_search_escape(window, cx) {
            cx.notify();
            return;
        }
        if self.text_ui.menu.is_none() && self.status.shown() {
            self.hide_status_panel(window, cx);
            return;
        }
        // The field's emoji suggestions first (`SuggestionsController`'s Escape).
        if self.emoji_suggest.borrow().visible() {
            self.emoji_suggest.borrow_mut().hide();
            cx.notify();
            return;
        }
        if !self.layers.any() && self.hide_bot_commands(cx) {
            cx.notify();
            return;
        }
        if self.hide_menu() || (!self.layers.any() && self.hide_place_menu()) {
        } else if self.layers.any() {
            if !self.calendar_cancel_selection() && !self.info_escape(window, cx) {
                self.layers.hide_current();
            }
        } else if self.search_focused() {
            // `Widget::escape`: the search field has the focus.
            self.cancel_search(window, cx);
        } else if self.clear_messages_selection(window, cx)
            || self.clear_text_selection()
            || self.cancel_editing(cx)
            || self.cancel_forward()
        {
            // `HistoryWidget::escape`: the selection, then the field's bars.
        } else if self.record_escape() {
            // `VoiceRecordBar::showDiscardBox`.
        } else if let Some(peer) = self.selected
            && self.reply_to.remove(&peer).is_some()
        {
            // `HistoryWidget::escape`: the reply goes first (`cancelReply`).
        } else if !self.back_stack.is_empty() {
            self.go_back(window, cx);
            return;
        } else if self.selected.is_some() {
            if self.one_column() {
                self.start_column_back();
            } else {
                self.close_chat(window, cx);
            }
        } else if self.cancel_search(window, cx) {
            // The results that stayed without the focus.
        } else if self.forum.is_some() {
            self.close_forum(cx);
        } else if self.archive_open {
            // `Widget::escape` with an open folder: `closeFolder`.
            self.close_archive(cx);
        } else if self.community_open.is_some() {
            self.close_community(cx);
        } else {
            return;
        }
        cx.notify();
    }

    /// No chat open any more ("Select a chat", or the list in one column).
    fn close_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_draft(cx);
        self.set_input_text(String::new(), cx);
        self.leave_current(cx);
        self.history_bar.drag = None;
        self.unread_target = None;
        let _ = self.commands.send(Command::CloseChat);
        // One column: the search in it took its place.
        if !self.search_focused() {
            window.focus(&self.focus);
        }
    }

    /// Selects a chat and asks for its history.
    fn start_opening(&mut self, peer: PeerKey) {
        self.preload_panel_groups();
        if self.one_column() && self.selected.is_none() {
            self.column_slide = Some(ColumnSlide {
                start: Instant::now(),
                to_chat: true,
            });
        }
        let dialog = self.dialogs.iter().find(|d| d.peer == peer);
        let read_till = dialog.map_or(0, |d| d.read_inbox_max_id);
        self.unread_target = dialog.filter(|d| d.unread > 0).map(|_| read_till);
        self.unread_bar = None;
        self.read_till = read_till;
        self.selected = Some(peer);
        self.messages.clear();
        self.messages_state.reset(0);
        self.history_complete = false;
        self.loading_older = false;
        self.loading_newer = false;
        self.newer_available = false;
        self.pending_focus = None;
        self.highlight = None;
        self.stick_to_bottom = true;
        let _ = self.commands.send(Command::OpenChat(peer));
    }

    fn open(&mut self, peer: PeerKey, window: &mut Window, cx: &mut Context<Self>) {
        // A forum shows its topics instead (`Widget::openForum`).
        if self.chat_item(peer).is_some_and(|c| c.rights.forum) {
            self.open_forum(peer, cx);
            return;
        }
        // So does a community with its chats.
        if (self.chat_item(peer)).is_some_and(|c| c.extra.community.is_some()) {
            self.toggle_community_list(peer, cx);
            return;
        }
        // From the chat list: the back stack is cleared (`Way::ClearStack`); its chats
        // keep their places like any chat left.
        for pane in std::mem::take(&mut self.back_stack) {
            self.remember(pane);
        }
        self.slide = None;
        if self.selected == Some(peer) {
            self.focus_chat(window, cx);
            return;
        }
        // Keep the unsent text of the chat we leave; restore the one of the chat we open.
        self.save_draft(cx);
        self.restore_draft(peer, cx);
        self.leave_current(cx);
        // Opened again: where it was (`showHistory` prefers the saved scroll state to
        // the unread bar), else at the first unread message or the end.
        match self.remembered.remove(&peer) {
            Some(pane) => {
                self.restore_pane(pane);
                let _ = self.commands.send(Command::ReopenChat(peer));
            }
            None => self.start_opening(peer),
        }
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// The login screens over this view: for the first account (no way back) or for
    /// "Add Account" (`Main::Domain::addActivated`).
    pub fn show_intro(&mut self, can_back: bool, cx: &mut Context<Self>) {
        let accounts = self.accounts.read(cx);
        let (id, session) = accounts.new_account();
        let login = accounts
            .config()
            .filter(|_| !accounts.is_demo())
            .map(|config| crate::accounts::start_login(config.clone(), session, can_back));
        let palette = self.palette();
        let intro =
            cx.new(|cx| crate::intro::IntroView::new(palette, can_back, !can_back, login, cx));
        cx.subscribe(
            &intro,
            |this: &mut Self, _, event: &crate::intro::IntroEvent, cx| {
                match event {
                    crate::intro::IntroEvent::Back => {
                        if let Some((view, id)) = this.intro.take() {
                            this.intro_slide = Some(IntroSlide {
                                start: Instant::now(),
                                leaving: Some(view),
                            });
                            // A login left halfway leaves nothing behind.
                            let base = this.accounts.read(cx).base().to_path_buf();
                            if id != 1 && !crate::accounts::logged_in(&base, id) {
                                let _ = std::fs::remove_dir_all(crate::accounts::account_dir(
                                    &base, id,
                                ));
                            }
                        }
                        cx.notify();
                    }
                    crate::intro::IntroEvent::ChooseCountry => this.open_country_box(cx),
                    crate::intro::IntroEvent::Settings => {
                        this.layers.show_special(layers::Special::IntroSettings);
                        cx.notify();
                    }
                    crate::intro::IntroEvent::Done => {
                        if let Some((_, id)) = this.intro.as_ref() {
                            let id = *id;
                            this.accounts.update(cx, |a, cx| a.logged_in(id, cx));
                        }
                    }
                }
            },
        )
        .detach();
        self.intro = Some((intro, id));
        cx.notify();
    }

    fn start_add_account(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.layers.reset();
        self.show_intro(true, cx);
        self.intro_slide = Some(IntroSlide {
            start: Instant::now(),
            leaving: None,
        });
    }

    /// The login view shown now (taken over by the next view of the window).
    pub(crate) fn intro_view(&self) -> Option<Entity<crate::intro::IntroView>> {
        self.intro.as_ref().map(|(i, _)| i.clone())
    }

    /// "Add Account" (the main menu, Settings' menu): the login, or the toast about
    /// the limit (`AccountsLimitBox`).
    fn add_account_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let accounts = self.accounts.read(cx);
        if accounts.slots.len() >= accounts.max_accounts() {
            self.show_toast("You have reached the limit of connected accounts.", None);
        } else {
            self.start_add_account(window, cx);
        }
    }

    /// Light or dark.
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let palette = self.palette();
        self.input
            .update(cx, |input, cx| input.set_palette(palette, cx));
        self.search
            .update(cx, |input, cx| input.set_palette(palette, cx));
        if let Some((intro, _)) = &self.intro {
            intro.update(cx, |v, cx| v.set_palette(palette, cx));
        }
        cx.notify();
    }

    /// Viewport height, scrollable height and offset of a list (the history counts
    /// loaded messages only, as in tdesktop).
    fn scroll_metrics(&self, area: Area) -> (f32, f32, f32) {
        if let Some(polls) = self.polls_of(area) {
            let (viewport, max, offset) = polls.metrics();
            return (viewport, max, offset.clamp(0., max.max(0.)));
        }
        let (viewport, max, offset) = match area {
            Area::History => (
                f32::from(self.messages_state.viewport_bounds().size.height),
                f32::from(self.messages_state.max_offset_for_scrollbar().height),
                -f32::from(self.messages_state.scroll_px_offset_for_scrollbar().y),
            ),
            Area::Dialogs => {
                let base = &self.dialogs_scroll;
                (
                    f32::from(base.bounds().size.height),
                    f32::from(base.max_offset().height),
                    -f32::from(base.offset().y),
                )
            }
            Area::Settings => {
                let s = &self.layers.settings_scroll;
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Share => {
                // Of the community's box, when it is open.
                let s = match &self.share_box {
                    Some(b) => b.scroll.0.borrow().base_handle.clone(),
                    None => self.box_scroll().clone(),
                };
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Info => {
                let s = self.info.side_scroll();
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Search => {
                let s = self.search_scroll();
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
            Area::Emoji | Area::Status => {
                let s = if area == Area::Emoji {
                    self.panel_scroll()
                } else {
                    &self.status.scroll
                };
                (
                    f32::from(s.bounds().size.height),
                    f32::from(s.max_offset().height),
                    -f32::from(s.offset().y),
                )
            }
        };
        (viewport, max, offset.clamp(0., max.max(0.)))
    }

    fn set_scroll(&mut self, area: Area, target: f32) {
        if let Some(polls) = self.polls_of(area) {
            polls
                .list
                .set_offset_from_scrollbar(point(px(0.), px(-target)));
            return;
        }
        match area {
            Area::History => {
                self.messages_state
                    .set_offset_from_scrollbar(point(px(0.), px(-target)));
            }
            Area::Dialogs => {
                self.dialogs_scroll.set_offset(point(px(0.), px(-target)));
            }
            Area::Info => {
                let scroll = self.info.side_scroll();
                scroll.set_offset(point(px(0.), px(-target)));
            }
            Area::Search => {
                self.search_scroll().set_offset(point(px(0.), px(-target)));
            }
            Area::Share => {
                if let Some(b) = &self.share_box {
                    let base = b.scroll.0.borrow().base_handle.clone();
                    base.set_offset(point(px(0.), px(-target)));
                } else {
                    let scroll = self.box_scroll();
                    scroll.set_offset(point(px(0.), px(-target)));
                }
            }
            Area::Emoji => {
                self.panel_scroll().set_offset(point(px(0.), px(-target)));
            }
            Area::Status => self.status.scroll.set_offset(point(px(0.), px(-target))),
            Area::Settings => {
                self.layers
                    .settings_scroll
                    .set_offset(point(px(0.), px(-target)));
            }
        }
    }

    /// A userpic: the photo when it is loaded (asked for on first sight), the empty
    /// userpic meanwhile.
    fn userpic(
        &self,
        size: f32,
        peer: Option<PeerKey>,
        photo: Option<(i64, i32)>,
        initials: &str,
        color: u8,
        saved: bool,
    ) -> AnyElement {
        self.userpic_rounded(size, size / 2., peer, photo, initials, color, saved)
    }

    /// A chat's userpic: a forum's is a square with round corners
    /// (`ForumUserpicRadiusMultiplier`).
    pub(super) fn chat_userpic(&self, size: f32, item: &DialogItem) -> AnyElement {
        // `PeerData::userpicShape`.
        let square = item.rights.forum
            || item.extra.community.is_some()
            || self.communities.contains_key(&item.peer);
        let radius = size * if square { 0.3 } else { 0.5 };
        self.userpic_rounded(
            size,
            radius,
            Some(item.peer),
            item.photo,
            &item.initials,
            item.color,
            item.is_saved,
        )
    }

    /// The list of the box on top that scrolls: a gift's traits, a community.
    fn box_scroll(&self) -> &gpui::ScrollHandle {
        match self.layers.current() {
            Some(layers::LayerBox::GiftTraits) => self.info.traits_scroll(),
            _ => &self.layers.community_scroll,
        }
    }

    /// `EmptyUserpic::PaintHiddenAuthor`: of one who hid the name.
    pub(super) fn hidden_userpic(&self, size: f32, window: &Window) -> AnyElement {
        let p = self.palette();
        let colors = (p.premium_button_bg2, p.premium_button_bg3);
        sign_userpic(
            size,
            Icon::HiddenAuthor,
            p.premium_button_fg,
            colors,
            window,
        )
    }

    /// `EmptyUserpic::PaintMyNotes`.
    fn notes_userpic(&self, size: f32, window: &Window) -> AnyElement {
        let p = self.palette();
        let colors = (
            p.history_peer_saved_messages_bg,
            p.history_peer_saved_messages_bg2,
        );
        sign_userpic(
            size,
            Icon::MyNotes,
            p.history_peer_userpic_fg,
            colors,
            window,
        )
    }

    /// The same among people: ours is our own, not Saved Messages'.
    pub(super) fn own_userpic(&self, size: f32, item: &DialogItem) -> AnyElement {
        if !item.is_saved {
            return self.chat_userpic(size, item);
        }
        self.userpic(
            size,
            Some(item.peer),
            item.photo,
            &item.initials,
            item.color,
            false,
        )
    }

    /// The userpic as a square with round corners of `radius`.
    pub(super) fn square_userpic(&self, size: f32, radius: f32, item: &DialogItem) -> AnyElement {
        self.userpic_rounded(
            size,
            radius,
            Some(item.peer),
            item.photo,
            &item.initials,
            item.color,
            item.is_saved,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn userpic_rounded(
        &self,
        size: f32,
        radius: f32,
        peer: Option<PeerKey>,
        photo: Option<(i64, i32)>,
        initials: &str,
        color: u8,
        saved: bool,
    ) -> AnyElement {
        let p = self.palette();
        if !saved && let (Some(peer), Some((photo_id, dc_id))) = (peer, photo) {
            if let Some(pic) = self.userpics.get(&peer)
                && pic.photo_id == photo_id
                && let Some(image) = pic.image()
            {
                return img(image)
                    .flex_none()
                    .size(px(size))
                    .rounded(px(radius))
                    .into_any_element();
            }
            if self.userpic_requests.borrow_mut().insert(photo_id) {
                let _ = self.commands.send(Command::LoadUserpic {
                    peer,
                    photo_id,
                    dc_id,
                });
            }
        }
        // `PeerData::userpicCloudImage`: "Telegram" without a loaded photo shows the
        // app's logo (`Window::LogoNoMargin`).
        if !saved && peer == Some(PeerKey::user(tdr_data::SERVICE_NOTIFICATIONS_ID)) {
            return img(crate::icons::telegram_logo())
                .flex_none()
                .size(px(size))
                .rounded_full()
                .into_any_element();
        }
        empty_userpic(p, size, initials, color, saved)
            .rounded(px(radius))
            .into_any_element()
    }

    /// An organization's own verification before a name (`PeerBadge::
    /// drawVerified`): the still icon at `kBotVerifiedScale` in an
    /// `emojiSize` square moved 1 px to the left, and `skip` after it.
    /// Nothing with "Hide Third-Party Verification".
    pub(super) fn verification(
        &self,
        id: Option<i64>,
        active: bool,
        skip: f32,
    ) -> Option<(gpui::Div, f32)> {
        self.verification_in(id, self.badge_colors(active).star, skip)
    }

    fn verification_in(
        &self,
        id: Option<i64>,
        color: tdr_theme::Color,
        skip: f32,
    ) -> Option<(gpui::Div, f32)> {
        let id = id.filter(|_| !crate::app_settings::hide_third_party_verification())?;
        Some(verification_icon(id, color, -lg(1.), skip))
    }

    /// The same before the author's name in a bubble, in the name's color.
    fn author_verification(&self, item: &MessageItem, color: u8) -> Option<(gpui::Div, f32)> {
        let id = (item.author.verification)
            .filter(|_| !crate::app_settings::hide_third_party_verification())?;
        Some(verification_icon(
            id,
            name_color(self.palette(), color),
            0.,
            3.,
        ))
    }

    /// The star or the emoji status after an author's name in a bubble, in the
    /// name's color (`Message::paintFromName`).
    fn render_name_status(
        &self,
        badge: crate::bridge::PeerBadge,
        color: Color,
        window: &Window,
    ) -> gpui::Div {
        let color = Color(color.rgba() & !0xff | 115);
        let w = icon_width(Icon::PremiumStar, window);
        let place = div().flex_none().w(gpui::px(w)).h_full();
        match badge {
            crate::bridge::PeerBadge::Status { id, .. } => {
                let side = crate::custom_emoji::size_normal();
                // `AdjustCustomEmojiSize`: larger than `emojiSize`.
                let skip = (lg(EMOJI_SIZE) - side as f32 / scale::get()) / 2.;
                place.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let at = point(
                                bounds.origin.x - gpui::px(2. * skip),
                                bounds.origin.y + gpui::px(skip),
                            );
                            crate::custom_emoji::paint(id, at, side, c(color).into(), window);
                        },
                    )
                    .size_full(),
                )
            }
            _ => place.child(icon(Icon::PremiumStar, color, window)),
        }
    }

    /// [`Self::name_with_badge`] with the verification before it.
    pub(super) fn name_with_verification(
        &self,
        (name, badge, verification): (&str, crate::bridge::PeerBadge, Option<i64>),
        active: bool,
        skip: f32,
        window: &Window,
    ) -> AnyElement {
        self.name_sized((name, badge, verification), FONT_SIZE, active, skip, window)
    }

    /// [`Self::name_with_verification`] in a font of another size.
    fn name_sized(
        &self,
        (name, badge, verification): (&str, crate::bridge::PeerBadge, Option<i64>),
        size: f32,
        active: bool,
        skip: f32,
        window: &Window,
    ) -> AnyElement {
        self.name_line(
            (name, badge, verification),
            size,
            self.badge_colors(active),
            skip,
            false,
            window,
        )
    }

    /// The same, but a name that doesn't fit runs (`Ui::MarqueeLabel`), and the
    /// badges may have the colors of what is under them.
    fn name_running(
        &self,
        name: (&str, crate::bridge::PeerBadge, Option<i64>),
        size: f32,
        colors: Option<BadgeColors>,
        skip: f32,
        window: &Window,
    ) -> AnyElement {
        let colors = colors.unwrap_or_else(|| self.badge_colors(false));
        self.name_line(name, size, colors, skip, true, window)
    }

    fn badge_colors(&self, active: bool) -> BadgeColors {
        let p = self.palette();
        let (star, check) = if active {
            (
                p.dialogs_verified_icon_bg_active,
                p.dialogs_verified_icon_fg_active,
            )
        } else {
            (p.dialogs_verified_icon_bg, p.dialogs_verified_icon_fg)
        };
        BadgeColors {
            star,
            check,
            status: star,
        }
    }

    fn name_line(
        &self,
        (name, badge, verification): (&str, crate::bridge::PeerBadge, Option<i64>),
        size: f32,
        colors: BadgeColors,
        skip: f32,
        running: bool,
        window: &Window,
    ) -> AnyElement {
        let name = self.badge_after(name, badge, size, colors, running, window);
        match self.verification_in(verification, colors.status, skip) {
            Some((icon, _)) => div()
                .w_full()
                .flex()
                .child(icon)
                .child(div().flex_1().min_w(gpui::px(0.)).child(name))
                .into_any_element(),
            None => name,
        }
    }

    /// A name cut to leave room for its badge, the badge right after it
    /// (`PeerBadge::drawGetWidth`: the icon at `min(nameWidth, width - iconWidth)`).
    fn name_with_badge(
        &self,
        name: &str,
        badge: crate::bridge::PeerBadge,
        active: bool,
        window: &Window,
    ) -> AnyElement {
        self.badge_after(
            name,
            badge,
            FONT_SIZE,
            self.badge_colors(active),
            false,
            window,
        )
    }

    /// What stands after a name, without the name.
    fn badge_alone(
        &self,
        badge: crate::bridge::PeerBadge,
        size: f32,
        window: &Window,
    ) -> AnyElement {
        self.badge_after("", badge, size, self.badge_colors(false), false, window)
    }

    fn badge_after(
        &self,
        name: &str,
        badge: crate::bridge::PeerBadge,
        size: f32,
        colors: BadgeColors,
        running: bool,
        window: &Window,
    ) -> AnyElement {
        let line = |name: &str| {
            let line = one_line(name.to_string());
            if running { line.running() } else { line }
        };
        let (bg, fg) = (colors.star, colors.check);
        let icon_el = match badge {
            crate::bridge::PeerBadge::None => return line(name).into_any_element(),
            crate::bridge::PeerBadge::Verified => div()
                .relative()
                .child(icon(Icon::VerifiedStar, bg, window))
                .child(div().absolute().left_0().top_0().child(icon(
                    Icon::VerifiedCheck,
                    fg,
                    window,
                ))),
            crate::bridge::PeerBadge::Premium => {
                div().child(icon(Icon::PremiumStar, colors.status, window))
            }
            crate::bridge::PeerBadge::Status { id, verified } => {
                // The status's custom emoji in the star's place; text colored
                // ones take the star's color (`premiumFg`).
                let side = crate::custom_emoji::size_normal();
                let side_l = side as f32 / scale::get();
                let line_h = f32::from(scale::font(size).line_height());
                let color: gpui::Hsla = c(colors.status).into();
                let status = div()
                    .w(gpui::px(side_l + lg(4.)))
                    .h(gpui::px(line_h))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let at = point(
                                    bounds.origin.x + gpui::px(lg(2.)),
                                    bounds.origin.y + gpui::px(((line_h - side_l) / 2.).floor()),
                                );
                                crate::custom_emoji::paint(id, at, side, color, window);
                            },
                        )
                        .size_full(),
                    );
                let check = verified.then(|| {
                    div()
                        .relative()
                        .child(icon(Icon::VerifiedStar, bg, window))
                        .child(div().absolute().left_0().top_0().child(icon(
                            Icon::VerifiedCheck,
                            fg,
                            window,
                        )))
                });
                div().flex().children(check).child(status)
            }
        };
        let name_w = text_width_emoji(window, name, size, FontWeight::SEMIBOLD);
        div()
            .w_full()
            .flex()
            .items_start()
            .child(
                div()
                    .flex_shrink()
                    .min_w(gpui::px(0.))
                    .w(gpui::px(name_w.ceil() + 1.))
                    .child(one_line(name.to_string())),
            )
            .child(icon_el.flex_none())
            .into_any_element()
    }

    /// The custom title bar of tdesktop on Windows: no text, caption buttons on the right.
    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let active = window.is_window_active();
        let bg = if active {
            p.title_bg_active
        } else {
            p.title_bg
        };
        let button =
            |id: &'static str, glyph: &'static str, area: WindowControlArea, close: bool| {
                let (fg, bg_over, fg_over) = match (close, active) {
                    (true, true) => (
                        p.title_button_close_fg_active,
                        p.title_button_close_bg_active_over,
                        p.title_button_close_fg_active_over,
                    ),
                    (true, false) => (
                        p.title_button_close_fg,
                        p.title_button_close_bg_over,
                        p.title_button_close_fg_over,
                    ),
                    (false, true) => (
                        p.title_button_fg_active,
                        p.title_button_bg_active_over,
                        p.title_button_fg_active_over,
                    ),
                    (false, false) => (
                        p.title_button_fg,
                        p.title_button_bg_over,
                        p.title_button_fg_over,
                    ),
                };
                // GPUI 0.2.2 applies `hover` styles at paint time, after text was shaped with
                // its color, so a hover text color never shows: track the hover ourselves.
                let hovered = self.title_hovered == Some(id);
                div()
                    .id(id)
                    .w(px(TITLE_BUTTON_WIDTH))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(self.icon_font.clone())
                    .text_size(px(10.))
                    .text_color(c(if hovered { fg_over } else { fg }))
                    .when(hovered, |d| d.bg(c(bg_over)))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.title_hovered = Some(id);
                        } else if this.title_hovered == Some(id) {
                            this.title_hovered = None;
                        }
                        cx.notify();
                    }))
                    .window_control_area(area)
                    .child(glyph)
            };
        let max_glyph = if window.is_maximized() {
            "\u{E923}"
        } else {
            "\u{E922}"
        };
        div()
            .h(px(TITLE_HEIGHT))
            .w_full()
            .flex_none()
            .flex()
            .bg(c(bg))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(button(
                "title-min",
                "\u{E921}",
                WindowControlArea::Min,
                false,
            ))
            .child(button(
                "title-max",
                max_glyph,
                WindowControlArea::Max,
                false,
            ))
            .child(button(
                "title-close",
                "\u{E8BB}",
                WindowControlArea::Close,
                true,
            ))
    }

    /// A chat-list row (`Dialogs::Ui::PaintRow`).
    /// `floating`: the dragged pinned chat, drawn over the list (pressed, so with the
    /// hover background); its own slot in the list stays empty.
    fn render_dialog(
        &self,
        item: &DialogItem,
        floating: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_dialog_row(item, floating, RowUse::List, window, cx)
    }

    fn render_dialog_row(
        &self,
        item: &DialogItem,
        floating: bool,
        place: RowUse<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let listed = matches!(place, RowUse::List);
        let boxed = matches!(place, RowUse::Boxed | RowUse::Sublist);
        // A topic's search is a column of its own beside the narrow list.
        let searched = matches!(place, RowUse::Filtered(_) | RowUse::Found(_));
        let beside = !boxed && !(searched && self.searching_topic());
        let narrow = beside && self.narrow(window);
        let ratio = if beside { self.rows_ratio(window) } else { 0. };
        // A found message's row is an ordinary one, whatever its chat is.
        let ordinary = matches!(place, RowUse::Found(_));
        let topics = (item.extra.topics.as_ref()).filter(|_| !ordinary && !narrow);
        let row_height = if ordinary {
            lg(DIALOG_ROW_HEIGHT)
        } else {
            chat_rows::row_height(item, ratio)
        };
        let text_top = if topics.is_some() {
            chat_rows::FORUM_TEXT_TOP
        } else {
            DIALOG_TEXT_TOP
        };
        if listed && !floating && self.pin_drag.as_ref().is_some_and(|d| d.peer == item.peer) {
            return div().h(gpui::px(row_height)).w_full().into_any_element();
        }
        let p = self.palette();
        // Only the chat list itself gets lighter beside a forum's topics.
        let list_bg = match place {
            RowUse::Filtered(_) | RowUse::Found(_) | RowUse::Boxed | RowUse::Sublist => {
                p.dialogs_bg
            }
            RowUse::List | RowUse::Community => self.list_bg(),
        };
        // A found message's row may show its sender: it is told by its chat.
        let opened = |f: &crate::bridge::search::FoundItem| {
            let chat = f.chat.item.peer;
            self.selected == Some(chat) && self.search_opened() == Some((chat, f.message.id))
        };
        // A forum with an open topic: the topic is the active one (`isRowActive`).
        let in_topic = item.rights.forum
            && (self.thread.as_ref())
                .is_some_and(|t| matches!(t.kind, threads::ThreadKind::Topic { .. }));
        let active = matches!(place, RowUse::Found(f) if opened(f))
            || self.selected == Some(item.peer)
                && !(in_topic && !searched)
                && match place {
                    RowUse::List => true,
                    RowUse::Filtered(_) => self.search_opened().is_none(),
                    RowUse::Found(_) | RowUse::Boxed | RowUse::Sublist => false,
                    RowUse::Community => true,
                };
        let (bg, name_fg, text_fg, date_fg, draft_fg, service_fg, icon_fg, sent_fg) = if active {
            (
                p.dialogs_bg_active,
                p.dialogs_name_fg_active,
                p.dialogs_text_fg_active,
                p.dialogs_date_fg_active,
                p.dialogs_draft_fg_active,
                p.dialogs_text_fg_service_active,
                p.dialogs_chat_icon_fg_active,
                p.dialogs_sent_icon_fg_active,
            )
        } else {
            (
                list_bg,
                p.dialogs_name_fg,
                p.dialogs_text_fg,
                p.dialogs_date_fg,
                p.dialogs_draft_fg,
                p.dialogs_text_fg_service,
                p.dialogs_chat_icon_fg,
                p.dialogs_sent_icon_fg,
            )
        };
        let bg = if floating && !active {
            p.dialogs_bg_over
        } else {
            bg
        };
        let peer = item.peer;
        let shift = if listed { self.row_shift(peer) } else { 0. };
        let found = match place {
            RowUse::Found(f) => Some(f.message.id),
            _ => None,
        };
        let draft = (!active && found.is_none())
            .then(|| self.draft_of(peer))
            .flatten();
        let has_draft = draft.is_some();
        // Unread badge: grey for muted chats (`UnreadBadgeStyle::muted`), the number as
        // `FormatUnreadCounter` writes it.
        let text_font = scale::font(FONT_SIZE);
        let unread_font = scale::font(UNREAD_FONT_SIZE);
        let badge_text = if narrow && item.unread > 999_999 {
            "99999+".to_string()
        } else {
            item.unread.to_string()
        };
        // `PaintUnreadBadge`: at least as wide as it is high, the number centered.
        let badge_width = (text_width(window, &badge_text, UNREAD_FONT_SIZE, FontWeight::BOLD)
            .ceil()
            + 2. * lg(UNREAD_PADDING))
        .max(lg(UNREAD_HEIGHT));
        // A community's counter is not for the narrow list.
        let counted = item.unread > 0 && !(narrow && item.extra.community.is_some());
        let badge = counted.then(|| {
            let badge_bg = match (active, item.muted || item.extra.archived) {
                (true, true) => p.dialogs_unread_bg_muted_active,
                (true, false) => p.dialogs_unread_bg_active,
                (false, true) => p.dialogs_unread_bg_muted,
                (false, false) => p.dialogs_unread_bg,
            };
            let badge_fg = if active {
                p.dialogs_unread_fg_active
            } else {
                p.dialogs_unread_fg
            };
            div()
                .w(dpx((badge_width * scale::get()).round()))
                .h(px(UNREAD_HEIGHT))
                .rounded(px(UNREAD_HEIGHT / 2.))
                .bg(c(badge_bg))
                .text_color(c(badge_fg))
                .text_size(unread_font.size)
                .line_height(unread_font.line_height())
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(badge_text)
        });
        let row = div()
            .id(SharedString::from(format!(
                "dialog-{:?}-{}-{listed}-{boxed}-{found:?}",
                peer.kind, peer.id
            )))
            .h(gpui::px(row_height))
            .w_full()
            .relative()
            .top(gpui::px(shift))
            .when(!boxed, |d| d.bg(c(bg)))
            .when(!boxed && !active && self.pin_drag.is_none(), |d| {
                d.hover(|s| s.bg(c(p.dialogs_bg_over)))
            })
            .cursor_pointer()
            .map(|row| self.row_clicks(row, item, place, cx))
            .children(
                (listed && !active)
                    .then(|| self.render_topics_bar(peer))
                    .flatten(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(DIALOG_PADDING_X))
                    .top(px(DIALOG_PADDING_Y))
                    .child(
                        self.with_story_ring(
                            self.stories_ui
                                .of(peer)
                                .filter(|_| listed && !item.is_saved),
                            active,
                            |size| match &item.extra.community {
                                Some(_) => self.community_userpic(size, item),
                                None if item.extra.notes => self.notes_userpic(size, window),
                                None if peer
                                    == PeerKey::user(tdr_data::saved::HIDDEN_AUTHOR_ID) =>
                                {
                                    self.hidden_userpic(size, window)
                                }
                                None => self.chat_userpic(size, item),
                            },
                        ),
                    ),
            );
        // The online dot on the userpic's corner (`PaintCornerBadgeFrame`): a
        // `dialogsOnlineBadgeSize` circle at `dialogsOnlineBadgeSkip` from the corner,
        // its `dialogsOnlineBadgeStroke` outline cut out of the userpic (the row's
        // background shows). Not under a narrow row's counter.
        let counter_on_userpic = narrow && counted && !has_draft;
        let online = item
            .lastseen
            .is_some_and(|l| present::is_online(l, chrono::Local::now()));
        let row = if online && !counter_on_userpic {
            let photo = scale::device(DIALOG_PHOTO);
            let size = scale::device(10.);
            let stroke = scale::device(2.);
            let (x, y) = (photo - size, photo - scale::device(2.) - size);
            let ring_bg = if active {
                p.dialogs_bg_active
            } else if floating {
                p.dialogs_bg_over
            } else {
                list_bg
            };
            let dot_fg = if active {
                p.dialogs_online_badge_fg_active
            } else {
                p.dialogs_online_badge_fg
            };
            let left = scale::device(DIALOG_PADDING_X) + x - stroke / 2.;
            let top = scale::device(DIALOG_PADDING_Y) + y - stroke / 2.;
            row.group("dialog-row").child(
                div()
                    .absolute()
                    .left(dpx(left))
                    .top(dpx(top))
                    .size(dpx(size + stroke))
                    .rounded_full()
                    .bg(c(ring_bg))
                    .when(!active && !floating, |d| {
                        d.group_hover("dialog-row", |s| s.bg(c(p.dialogs_bg_over)))
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(dpx(size - stroke)).rounded_full().bg(c(dot_fg))),
            )
        } else if let Some(community) = item.extra.linked.filter(|key| {
            matches!(place, RowUse::List | RowUse::Filtered(_))
                && self.community_open != Some(*key)
                && !counter_on_userpic
        }) {
            let ring = if active {
                p.dialogs_bg_active
            } else if floating {
                p.dialogs_bg_over
            } else {
                list_bg
            };
            row.child(self.render_community_badge(ring, lg(DIALOG_PADDING_X)))
                // The userpic with the badge opens the community.
                .child(
                    div()
                        .id(SharedString::from(format!("linked-{}", peer.id)))
                        .absolute()
                        .left(px(DIALOG_PADDING_X))
                        .top(px(DIALOG_PADDING_Y))
                        .size(px(DIALOG_PHOTO))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !std::mem::take(&mut this.suppress_open) {
                                this.show_community(community);
                                cx.notify();
                            }
                        })),
                )
        } else {
            row
        };
        // The unread top of the badge, aligned to the text line's baseline
        // (`PaintWideCounter` / `PaintNarrowCounter`).
        let badge_top = |text_top: f32| {
            let top = scale::device(text_top) + text_font.ascent * scale::get()
                - unread_font.ascent * scale::get()
                - ((scale::device(UNREAD_HEIGHT) - unread_font.height * scale::get()) / 2.).floor();
            dpx(top.round())
        };
        if narrow {
            // Userpics only; the counter sits on the userpic's bottom right corner
            // (`PaintNarrowCounter`), hidden while there is a draft.
            return row
                .children(badge.filter(|_| !has_draft).map(|b| {
                    div()
                        .absolute()
                        .top(px(DIALOG_PADDING_Y + DIALOG_PHOTO - UNREAD_HEIGHT))
                        .left(dpx(scale::device(DIALOG_PADDING_X)
                            + scale::device(DIALOG_PHOTO)
                            - (badge_width * scale::get()).round()))
                        .child(b)
                }))
                .into_any_element();
        }
        // Right of the name: the date at the padding, the send state in
        // `dialogsSendStateSkip` before it (`PaintRowTopRight`, `sendStateIcon`).
        let date_width = text_width(window, &item.time, DATE_FONT_SIZE, FontWeight::NORMAL).ceil();
        let date_right = lg(DIALOG_PADDING_X);
        let mut name_right = date_right + date_width + lg(DIALOG_DATE_SKIP);
        let send_state = item.last_read.filter(|_| !has_draft).map(|read| {
            // dialogsSentIcon / dialogsReceivedIcon: offsets (10, 4) and (5, 4).
            let (kind, offset_x) = if read {
                (Icon::DialogsReceived, 5.)
            } else {
                (Icon::DialogsSent, 10.)
            };
            name_right += lg(DIALOG_SEND_STATE_SKIP);
            let left_from_right = name_right - lg(offset_x);
            let icon = icon(kind, sent_fg, window);
            div()
                .absolute()
                .top(gpui::px(lg(DIALOG_NAME_TOP) + lg(4.)))
                .right(gpui::px(left_from_right - icon_width(kind, window)))
                .child(icon)
        });
        // Group / channel / bot icon at the name's left (`ChatTypeIcon`, offsets
        // (1, 4) and (3, 4)); the name follows after `dialogsChatTypeSkip`.
        // An organization's verification takes its place.
        let verified = self.verification(item.verification, active, CHAT_TYPE_SKIP);
        let type_icon = chat_type_icon(item)
            .filter(|_| verified.is_none() && !item.is_saved && !item.is_replies);
        let name_left = lg(DIALOG_NAME_LEFT)
            + type_icon.map_or(0., |(kind, offset)| {
                lg(offset) + icon_width(kind, window) + lg(CHAT_TYPE_SKIP)
            })
            + verified.as_ref().map_or(0., |(_, w)| *w);
        let verified = verified.map(|(icon, _)| {
            icon.absolute()
                .left(px(DIALOG_NAME_LEFT))
                .top(px(DIALOG_NAME_TOP))
        });
        let type_icon = type_icon.map(|(kind, offset)| {
            div()
                .absolute()
                .left(gpui::px(lg(DIALOG_NAME_LEFT) + lg(offset)))
                .top(gpui::px(lg(DIALOG_NAME_TOP) + lg(4.)))
                .child(icon(kind, icon_fg, window))
        });
        // "Open" of a bot with a mini app, in place of the pin (`MaybeBotWithApp`).
        let app = (item.extra.main_app && item.unread == 0 && found.is_none()).then(|| {
            self.render_open_app(active, format!("open-app-{}-{listed}", peer.id), window, cx)
        });
        // The text line ends before the badge or the pin.
        let pinned = item.unread == 0 && item.pinned && app.is_none();
        let first_w = if let Some((_, w)) = &app {
            w + lg(UNREAD_PADDING)
        } else if badge.is_some() {
            badge_width + lg(UNREAD_PADDING)
        } else if pinned {
            icon_width(Icon::DialogsPinned, window) + lg(UNREAD_PADDING)
        } else {
            0.
        };
        // `PaintBadges`: the reaction's heart left of the counter
        // (`dialogsUnreadReaction`, grey in a muted chat).
        let heart = (item.unread_reactions > 0).then(|| {
            let color = if active {
                p.dialogs_name_fg_active
            } else if item.muted || item.extra.archived {
                // `adjustBadgesStateByFolder`: all of the archive is muted.
                p.dialogs_unread_bg_muted
            } else {
                p.dialogs_reaction_icon_fg
            };
            div()
                .absolute()
                .right(gpui::px(lg(DIALOG_PADDING_X) + first_w))
                .top(badge_top(text_top))
                .child(icon(Icon::DialogsUnreadReaction, color, window))
        });
        let text_right = lg(DIALOG_PADDING_X)
            + first_w
            + if heart.is_some() {
                icon_width(Icon::DialogsUnreadReaction, window) + lg(UNREAD_PADDING)
            } else {
                0.
            };
        // A forum's row has no "typing...".
        let action = (topics.is_none())
            .then(|| self.render_row_action(item, service_fg, window))
            .flatten();
        let plain = draft.is_none();
        let last_line = match draft {
            _ if action.is_some() => div().children(action),
            Some(d) => div()
                .flex()
                .child(div().flex_none().text_color(c(draft_fg)).child("Draft: "))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_color(c(text_fg))
                        .child(one_line(d)),
                ),
            None if item.extra.community.is_some() => {
                let (text, marked) = archive::community_text(item.extra.community.as_ref());
                let mark = if active {
                    p.dialogs_text_fg_active
                } else {
                    p.dialogs_archive_fg
                };
                div()
                    .text_color(c(text_fg))
                    .child(one_line(text).marked(marked, mark))
            }
            // In a forum the sender's name has the names' color
            // (`dialogsTextPaletteInTopic`).
            None if topics.is_some() => self.render_last_line(&item.last, text_fg, name_fg, window),
            None => self.render_last_line(&item.last, text_fg, service_fg, window),
        };
        let line_room = self.row_room(boxed, window) - lg(DIALOG_NAME_LEFT) - text_right;
        let last_line = match topics {
            Some(topics) => self.render_forum_lines(
                item,
                topics,
                (last_line, plain && !boxed),
                active,
                line_room,
                window,
                cx,
            ),
            None => last_line,
        };
        let pin_fg = if active {
            p.dialogs_unread_bg_muted_active
        } else {
            p.dialogs_unread_bg_muted
        };
        row.children(type_icon)
            .children(verified)
            .child(
                div()
                    .absolute()
                    .left(gpui::px(name_left))
                    .right(gpui::px(name_right))
                    .top(px(DIALOG_NAME_TOP))
                    .h(text_font.line_height())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(name_fg))
                    .child(self.name_with_badge(&item.name, item.badge, active, window)),
            )
            .children(send_state)
            .child(
                div()
                    .absolute()
                    .right(gpui::px(date_right))
                    .top(px(DIALOG_NAME_TOP))
                    .text_size(scale::font(DATE_FONT_SIZE).size)
                    .text_color(c(date_fg))
                    .child(item.time.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(DIALOG_NAME_LEFT))
                    .right(gpui::px(text_right))
                    .top(px(text_top))
                    .when(topics.is_none(), |d| d.h(text_font.line_height()))
                    .when(topics.is_some(), |d| d.bottom_0())
                    .child(last_line),
            )
            .children(badge.map(|b| {
                div()
                    .absolute()
                    .right(px(DIALOG_PADDING_X))
                    .top(badge_top(text_top))
                    .child(b)
            }))
            .children(app.map(|(button, _)| {
                button
                    .absolute()
                    .right(px(DIALOG_PADDING_X))
                    .top(px(Self::OPEN_APP_TOP))
            }))
            .children(heart)
            .when(pinned, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(DIALOG_PADDING_X))
                        .top(px(text_top))
                        .child(icon(Icon::DialogsPinned, pin_fg, window)),
                )
            })
            .into_any_element()
    }

    /// The width of a chat's row.
    fn row_room(&self, boxed: bool, window: &Window) -> f32 {
        if boxed {
            let size = window.viewport_size();
            let (_, _, width, _) =
                Self::settings_geometry(f32::from(size.width), f32::from(size.height));
            width - lg(12.) - lg(8.)
        } else {
            self.dialogs_width(window)
        }
    }

    /// What the mouse does to a chat's row.
    fn row_clicks(
        &self,
        row: gpui::Stateful<gpui::Div>,
        item: &DialogItem,
        place: RowUse<'_>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let peer = item.peer;
        match place {
            RowUse::Boxed => row,
            RowUse::Sublist => {
                let over = self.palette().window_bg_over;
                row.hover(move |s| s.bg(c(over))).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.open_saved_from(peer, window, cx);
                    },
                ))
            }
            RowUse::Community => {
                let menu = item.clone();
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.open_row_menu(&menu, false, e.position);
                        cx.notify();
                    }),
                )
            }
            RowUse::List => row
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, _| {
                        this.row_pressed(peer, e.position.y)
                    }),
                )
                .on_mouse_down(MouseButton::Right, {
                    let menu = item.clone();
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.open_row_menu(&menu, true, e.position);
                        cx.notify();
                    })
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !std::mem::take(&mut this.suppress_open) {
                        this.open(peer, window, cx);
                    }
                })),
            RowUse::Filtered(chat) => {
                let (chosen, menu) = (chat.clone(), chat.clone());
                row.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            window.prevent_default();
                            this.open_list_menu(&menu, false, e.position);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_filtered_peer(&chosen, window, cx);
                    }))
            }
            RowUse::Found(found) => {
                let (chosen, menu) = (found.clone(), found.chat.clone());
                row.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            window.prevent_default();
                            this.open_list_menu(&menu, true, e.position);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_found_message(&chosen, window, cx);
                    }))
            }
        }
    }

    /// Whether messages `a` and `b` (in this order) belong to one group: same author,
    /// close in time, same day, no service message or unread bar between.
    fn attached(pane: PaneRef, a: &MessageItem, b: &MessageItem) -> bool {
        a.service.is_none()
            && b.service.is_none()
            && a.post.is_none()
            && b.post.is_none()
            && a.out == b.out
            && a.author == b.author
            && (b.date - a.date).abs() < ATTACH_SECONDS
            && present::day_of(a.date) == present::day_of(b.date)
            && pane.unread_bar != Some(b.id)
    }

    /// The open chat's message `i`.
    fn render_message(&self, i: usize, window: &Window, view: &WeakEntity<Self>) -> AnyElement {
        let pane = PaneRef {
            peer: self.selected,
            messages: &self.messages,
            unread_bar: self.unread_bar,
            highlight: self.highlight_opacity(),
            live: true,
            page: None,
            thread_root: self.thread.as_ref().and_then(|t| t.root),
        };
        let element = self.render_message_in(pane, i, window, view);
        let element = self.with_gaps(i, element);
        let Some(id) = self.messages.get(i).map(|m| m.id) else {
            return element;
        };
        // The flying copy stands for it (`hasAnimatedMessage`).
        let element = if self.flying_id() == Some(id) {
            div().opacity(0.).child(element).into_any_element()
        } else if let Some(f) = self.media_flight.as_ref().filter(|f| f.msg_id == id) {
            let round = f.surrounding();
            div().opacity(round).child(element).into_any_element()
        } else {
            element
        };
        match self.reveal_clip(id) {
            Some(clip) => {
                let heights = self.reveal_heights.clone();
                div()
                    .h(gpui::px(clip))
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        heights
                                            .borrow_mut()
                                            .insert(id, f32::from(bounds.size.height));
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(element),
                    )
                    .into_any_element()
            }
            None => element,
        }
    }

    /// Message `i` of the chat drawn beside the open one during a slide.
    fn render_slide_message(
        &self,
        i: usize,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let Some(slide) = &self.slide else {
            return div().into_any_element();
        };
        let pane = PaneRef {
            peer: Some(slide.pane.peer),
            messages: &slide.pane.messages,
            unread_bar: slide.pane.unread_bar,
            highlight: None,
            live: false,
            page: None,
            thread_root: slide.pane.thread.as_ref().and_then(|t| t.root),
        };
        self.render_message_in(pane, i, window, view)
    }

    /// A message row: a date divider when the day changes, the "Unread messages" bar,
    /// then the message — a bubble or a service line.
    fn render_message_in(
        &self,
        pane: PaneRef,
        i: usize,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        self.render_message_wide(pane, i, self.chat_width(window), window, view)
    }

    /// Under the messages: what an empty chat shows stands in the middle of it.
    fn about_padding(&self) -> f32 {
        let about = (self.messages.iter()).all(|m| crate::bridge::about::is_about(m.id));
        if self.messages.is_empty() || !about {
            return lg(LIST_PADDING);
        }
        let heights: Option<f32> = (0..self.messages.len())
            .map(|i| {
                Some(f32::from(
                    self.messages_state.bounds_for_item(i)?.size.height,
                ))
            })
            .sum();
        let room = f32::from(self.messages_state.viewport_bounds().size.height);
        match heights {
            Some(h) => ((room - h) / 2.).round().max(lg(LIST_PADDING)),
            None => {
                crate::repaint::after_ms(1);
                lg(LIST_PADDING)
            }
        }
    }

    /// The same in a list `chat_width` wide.
    fn render_message_wide(
        &self,
        pane: PaneRef,
        i: usize,
        chat_width: f32,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let Some(item) = pane.messages.get(i) else {
            return div().into_any_element();
        };
        let p = self.palette();
        let column = service_column(chat_width);
        let about = crate::bridge::about::is_about(item.id);
        let day = present::day_of(item.date).filter(|_| !about);
        let new_day = i == 0 || present::day_of(pane.messages[i - 1].date) != day;
        let today = chrono::Local::now().date_naive();
        let divider = new_day.then_some(day).flatten().map(|day| {
            let text = present::day_divider(day, today);
            let w = text_width(window, &text, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
            div()
                .w(px(column))
                .flex()
                .justify_center()
                .pt(px(SERVICE_MARGIN_TOP))
                .pb(px(SERVICE_MARGIN_BOTTOM))
                // The open chat's float over the list (`render_dates`).
                .child(service_pill(p, text, w).when(pane.live, |d| d.invisible()))
        });
        // The bar spans the chat; its text is centered in the service column.
        let unread_bar = (pane.unread_bar == Some(item.id)).then(|| {
            div()
                .w_full()
                .mt(px(UNREAD_BAR_MARGIN))
                .h(px(UNREAD_BAR_HEIGHT))
                .flex()
                .items_center()
                .bg(c(p.history_unread_bar_bg))
                .border_t_1()
                .border_b_1()
                .border_color(c(p.history_unread_bar_border))
                .text_color(c(p.history_unread_bar_fg))
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .w(px(column))
                        .flex()
                        .justify_center()
                        .child("Unread messages"),
                )
        });
        let body = match &item.service {
            Some(text) => {
                let w = column - 2. * SERVICE_MARGIN_X - 2. * SERVICE_PADDING_X;
                div()
                    .relative()
                    .w(px(column))
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(SERVICE_MARGIN_TOP))
                    .pb(px(SERVICE_MARGIN_BOTTOM))
                    .child(match &item.community {
                        _ if item.gift.is_some() => {
                            let card = item.gift.as_ref().map(Arc::as_ref);
                            div().children(card.map(|card| {
                                self.render_gift_message(
                                    item, card, text, w, pane.live, window, view,
                                )
                            }))
                        }
                        // `hideServiceText`: a card has the text in it.
                        None if let Some(crate::bridge::card::MessageCard::Parts(card)) =
                            item.card.as_deref() =>
                        {
                            let key = (pane.peer.unwrap_or(PeerKey::user(0)), item.id);
                            self.render_service_card(card, key, window, view)
                        }
                        Some(card) => self.render_community_card(item.id, card, window, view),
                        None => self.service_text(item, text, w, pane.live, window, view),
                    })
                    .children(self.render_service_reactions(
                        (pane.peer, pane.live),
                        item,
                        lg(column - 2. * MSG_SIDE),
                        window,
                        view,
                    ))
                    .when(pane.live, |d| {
                        d.child(self.select.track(item.id, selection::Part::Row))
                    })
                    .into_any_element()
            }
            None => {
                let selected = pane.live && self.select.shows(item.id);
                self.with_selected_colors(selected, || {
                    self.render_bubble(pane, i, item, chat_width, window, view)
                })
            }
        };
        let body = if pane.live && item.service.is_none() {
            self.note_painted(item.id, body)
        } else {
            body
        };
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .children(
                day.filter(|_| pane.live)
                    .map(|day| self.track_date(day, new_day)),
            )
            .children(divider)
            .children(unread_bar)
            .child(body)
            .into_any_element()
    }

    /// A message bubble. tdesktop's layouts: in a wide chat (≥ 880 px) every message is
    /// on the left with userpics; in a narrow one outgoing messages go right and userpics
    /// are shown for group members only. Consecutive messages of one author form a
    /// group: no gap, small corners on the group side, userpic and name once.
    ///
    /// Bubbles get an explicit width from the measured text: GPUI 0.2.2 otherwise
    /// measures wrapped text at one width and paints it at another.
    fn render_bubble(
        &self,
        pane: PaneRef,
        i: usize,
        item: &MessageItem,
        chat_width: f32,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> AnyElement {
        let p = self.palette();
        // Albums (`GroupedMedia`): the album's last message draws it, the
        // others nothing, with the first message's info: tdesktop's album is
        // its first item's view (`Element::refreshMedia`), and the date, the
        // views, the comments and the reactions are that message's.
        let Some(group) = media::album_of(pane.messages, i) else {
            return div().into_any_element();
        };
        let start = i + 1 - group.len();
        // The row's key for the mouse: its last message.
        let row_id = item.id;
        let selected = self.select.painting();
        let item: &MessageItem = group.first().copied().unwrap_or(item);
        let chat = pane.peer.and_then(|peer| self.chat_item(peer));
        let is_group = chat.is_some_and(|d| d.is_group());
        let is_saved = chat.is_some_and(|d| d.is_saved);
        let is_replies = chat.is_some_and(|d| d.is_replies);
        let wide = chat_width >= CHAT_WIDE_WIDTH;
        // `isCommentsRootView`: a post's copy over its comments is centered, as
        // wide as a message can be, without a userpic or a name.
        // So is a bot's description (`FakeAboutView`), without a time too.
        let about = crate::bridge::about::is_about(item.id);
        let comments_root = about || (pane.thread_root == Some(item.id) && item.original.is_some());
        let right_side = item.out && !wide && !comments_root;
        // `hasFromPhoto`: groups, and forwards from others in Saved Messages; posts
        // hide their author (`isPostHidingAuthor`).
        let post = item.post.as_ref();
        let with_userpic = post.is_none()
            && !comments_root
            && (wide || ((is_group || is_saved || is_replies) && !item.out));

        let prev_attached = start > 0 && Self::attached(pane, &pane.messages[start - 1], item);
        let next_attached = pane
            .messages
            .get(i + 1)
            .is_some_and(|n| Self::attached(pane, item, n));
        let plan = self.media_plan(item, &group);
        // The caption: an album's text is on one of its messages.
        let text_item = group
            .iter()
            .rev()
            .find(|m| !m.text.is_empty())
            .copied()
            .unwrap_or(item);

        let (bg, fg, date_fg) = if item.out {
            (p.msg_out_bg, p.history_text_out_fg, p.msg_out_date_fg)
        } else {
            (p.msg_in_bg, p.history_text_in_fg, p.msg_in_date_fg)
        };
        // The round button beside the bubble takes `msgPhotoSkip` more
        // (`countGeometry`: `contentWidth -= size + (msgPhotoSkip - size)`).
        // `displayGoToOriginal`: not inside a thread (`Context::Replies`).
        // In Replies "View in chat" under the bubble does it instead.
        // (media without a bubble keeps the round button).
        let unwrapped_plan = plan.as_ref().is_some_and(|p| p.unwrapped());
        let original = item.original.filter(|_| {
            pane.thread_root.is_none_or(crate::bridge::is_saved_root)
                && (!is_replies || unwrapped_plan)
        });
        let view_in_chat =
            (item.original).filter(|_| is_replies && post.is_none() && !unwrapped_plan);
        // The userpic only shifts the bubble (`contentLeft`): it takes nothing
        // from the width.
        let reserved = MSG_SIDE
            + MSG_MARGIN_FAR
            + if original.is_some() && with_userpic {
                MSG_PHOTO_SKIP
            } else {
                0.
            };
        let (pad_x, pad_y) = (lg(MSG_PADDING_X), lg(MSG_PADDING_Y));
        let max_text =
            (lg(MSG_MAX_WIDTH).min(chat_width - lg(reserved)) - 2. * pad_x).max(lg(120.));
        let text_font = scale::font(FONT_SIZE);
        let date_font = scale::font(DATE_FONT_SIZE);
        let sender = item.sender.as_ref().filter(|_| !prev_attached);
        // Media is not drawn yet: its caption stands in ("Photo", "Voice message").
        // Media not drawn yet: its caption stands in ("Photo", "Voice message").
        let media = item.media.as_ref().filter(|_| plan.is_none());
        // A text of only emoji is drawn large instead (`LargeEmoji`).
        let hides_text = matches!(
            plan,
            Some(media::Plan::Large(_))
                | Some(media::Plan::CustomEmoji { .. })
                | Some(media::Plan::Sticker { emoji: true, .. })
        );
        let unsupported = matches!(
            item.media_view.as_deref(),
            Some(tdr_data::media::MediaView::Unsupported)
        );
        let text = if hides_text {
            String::new()
        } else if unsupported {
            media::UNSUPPORTED.to_string()
        } else if text_item.text.is_empty() {
            media.cloned().unwrap_or_default()
        } else {
            text_item.text.clone()
        };
        let media_line = media.filter(|_| !item.text.is_empty());
        // `drawBubble`: stickers and the like never have one; a photo or a
        // video only with something else to show (`needsBubble`).
        let shown_reply = item
            .reply
            .as_ref()
            .filter(|r| pane.thread_root != Some(r.msg_id));
        let bubbleless = plan.as_ref().is_some_and(|p| {
            p.unwrapped()
                || (p.bubble_optional()
                    && text.is_empty()
                    && sender.is_none()
                    && item.forwarded.is_none()
                    && shown_reply.is_none()
                    && post.is_none_or(|p| p.comments.is_none())
                    && !comments_root)
        });
        // `UnwrappedMedia`: stickers and round videos have no bubble, so no
        // name; the forward, `via` and the reply go in a panel beside them
        // (`drawSurrounding`).
        let unwrapped_side = bubbleless && plan.as_ref().is_some_and(|p| p.unwrapped());
        let sender = sender.filter(|_| !unwrapped_side);
        let time_text = if item.edited {
            format!("edited {}", item.time)
        } else {
            item.time.clone()
        };
        // `BottomInfo::layoutDateText`: "Author, edited 12:30".
        let time_text = match post.and_then(|p| p.signature.as_ref()) {
            // `maxSignatureSize`: the author is cut to fit with the rest.
            Some(author) => {
                let after = format!(", {time_text}");
                let after_w = text_width(window, &after, DATE_FONT_SIZE, FontWeight::NORMAL);
                let room = lg(MAX_SIGNATURE_SIZE) - after_w;
                let fits =
                    |t: &str| text_width(window, t, DATE_FONT_SIZE, FontWeight::NORMAL) <= room;
                let name = if fits(author) {
                    author.clone()
                } else {
                    let mut chars: Vec<char> = author.chars().collect();
                    loop {
                        chars.pop();
                        let cut: String =
                            chars.iter().collect::<String>().trim_end().to_string() + "…";
                        if chars.is_empty() || fits(&cut) {
                            break cut;
                        }
                    }
                };
                format!("{name}{after}")
            }
            None => time_text,
        };
        // The views before it: the eye (`historyViewsWidth`) and the count, then
        // `historyViewsSpace`.
        let views = post
            .and_then(|p| p.views.clone())
            .or_else(|| item.views_text.clone());
        let views_w = views.as_ref().map_or(0., |v| {
            lg(VIEWS_WIDTH)
                + text_width(window, v, DATE_FONT_SIZE, FontWeight::NORMAL).ceil()
                + lg(VIEWS_SPACE)
        });
        // `displayRightActionComments`: media without a bubble (stickers,
        // round videos) get the round comments button beside them instead of
        // the bar under them.
        let right_comments = post
            .filter(|p| unwrapped_plan && p.comments.is_some())
            .map(|p| p.comments_small.clone());
        // `lng_replies_view_original`: Replies show the bar to their chat.
        let comments = post
            .and_then(|p| p.comments.clone())
            .filter(|_| !unwrapped_plan)
            .or_else(|| view_in_chat.map(|_| "View in chat".to_string()));
        // The button is as wide as its parts at least (less the bubble's padding).
        let repliers = post.map_or(&[][..], |p| p.repliers.as_slice());
        let comments_w = comments.as_ref().map_or(0., |t| {
            text_width(window, t, FONT_SIZE, FontWeight::SEMIBOLD)
                + lg(COMMENTS_SKIP_LEFT + COMMENTS_SKIP_TEXT + COMMENTS_SKIP_RIGHT)
                + if repliers.is_empty() {
                    icon_width(Icon::HistoryComments, window)
                } else {
                    threads::commenters_width(repliers.len())
                }
                + icon_width(Icon::HistoryCommentsOpen, window)
                - 2. * lg(MSG_PADDING_X)
        });
        let comments_h = if comments.is_some() {
            lg(COMMENTS_HEIGHT)
        } else {
            0.
        };
        // `BottomInfo`: the date, then `historySendStateSpace` for the checks. The text
        // ends with a skip block that size (`skipBlockWidth/Height`): on its last line
        // when it fits there, otherwise on a line of its own.
        let date_w = text_width(window, &time_text, DATE_FONT_SIZE, FontWeight::NORMAL).ceil();
        // `Flag::Pinned`: the pin between the views and the date
        // (`historyPinWidth`).
        let pin_w = if item.pinned { lg(PIN_WIDTH) } else { 0. };
        let info_w = views_w
            + pin_w
            + date_w
            + if item.read.is_some() {
                lg(SEND_STATE_SPACE)
            } else {
                0.
            };
        let skip_w = lg(MSG_DATE_SPACE) + info_w - lg(MSG_DATE_DELTA_X);
        let skip_h = date_font.height - lg(MSG_DATE_DELTA_Y);
        let (skip_w, skip_h) = if about { (0., 0.) } else { (skip_w, skip_h) };
        // `Poll::Footer::centeredOverlapsInfo`: a poll at the bubble's bottom.
        let plan = plan.map(|plan| match plan {
            media::Plan::Poll(mut poll) => {
                let pills = item.reactions.as_ref();
                let last = pills.is_none_or(|r| r.buttons.is_empty())
                    && (text.is_empty() || !text_item.invert_media);
                poll.info = if last { skip_w } else { 0. };
                media::Plan::Poll(poll)
            }
            plan => plan,
        });
        // The text (`rich_text`): its natural width has the skip block at its end.
        let text_key = (pane.peer.unwrap_or(PeerKey::user(0)), text_item.id);
        let caption_only = text_item.text.is_empty() || hides_text;
        let entities: &[crate::rich_text::TextEntity] = if caption_only {
            &[]
        } else {
            &text_item.entities
        };
        // Texts inside media (`Plan::Card`) keep their layout under the message's key.
        let measure_key = if text.is_empty() {
            (text_key.0, 0)
        } else {
            text_key
        };
        let measured = self.rich_measured(measure_key, &text, entities, window);
        // `refreshInfoSkipBlock`: with reactions the text has no skip block,
        // the reactions take it.
        // Pills going away stay until they are gone.
        let shown_reactions = self.shown_reactions(
            pane.peer,
            item.id,
            item.reactions.as_ref().filter(|r| !r.buttons.is_empty()),
        );
        let reactions = shown_reactions.as_ref().map(|(r, _)| r);
        let reactions_fx: &[reactions::PillFx] = shown_reactions
            .as_ref()
            .map_or(&[], |(_, fx)| fx.as_slice());
        // What acts in a profile's page too.
        let (page, touch) = (pane.page, pane.live || pane.page.is_some());
        // A link preview under the text takes the time after itself.
        // `Message::_invertMedia`: `invert_media` puts a caption above the
        // media (and a link preview above its text).
        let media_on_top = plan
            .as_ref()
            .map(|p| p.above_text() != (text_item.invert_media && !text.is_empty()));
        let media_below_text = !bubbleless && media_on_top == Some(false);
        // `embedReactionsInBubble`: media with the time over it at the
        // bubble's bottom has its reactions under the bubble.
        let reactions_outside = !bubbleless
            && plan.as_ref().is_some_and(|p| p.info_over())
            && !(media_on_top == Some(true) && !text.is_empty());
        let text_skip =
            if (reactions.is_some() && !reactions_outside) || text.is_empty() || media_below_text {
                (0., 0.)
            } else {
                (skip_w, skip_h)
            };
        let text_w = measured.natural_width(text_skip.0);
        let reactions_w = reactions.map_or(0., |r| {
            Self::reactions_max_width(r, skip_w, window).min(max_text)
        });
        // `HistoryMessageVia`: "via @bot" after the name, or alone when there
        // is no name; in the forward line when it is a forward.
        let via = item.via.as_ref().filter(|_| !unwrapped_side);
        // `RightBadge`: "channel" is not shown in the post's own thread.
        let badge = item
            .badge
            .as_ref()
            .filter(|b| !(b.channel && pane.thread_root.is_some()))
            .filter(|_| sender.is_some());
        let via_in_name = via.filter(|_| item.forwarded.is_none());
        let name_line = sender.is_some() || via_in_name.is_some();
        let via_w = via_in_name.map_or(0., |v| {
            text_width(
                window,
                &format!(" via {v}"),
                FONT_SIZE,
                FontWeight::SEMIBOLD,
            )
        });
        let badge_w = badge.map_or(0., |b| {
            let text_w = text_width(window, &b.text, FONT_SIZE, FontWeight::NORMAL);
            lg(MSG_PADDING_X)
                + match b.role {
                    crate::bridge::BadgeRole::User => text_w,
                    _ => (lg(TAG_BADGE_PADDING_X) * 2. + text_w).max(text_font.height - lg(1.)),
                }
        });
        // `_fromNameStatus`: not a channel's own on its posts.
        let name_status = sender
            .map(|_| item.author.badge)
            .filter(|b| *b != crate::bridge::PeerBadge::None)
            .filter(|_| item.author.key != pane.peer);
        let name_w = sender.map_or(0., |(name, _)| {
            text_width_emoji(window, name, FONT_SIZE, FontWeight::SEMIBOLD)
        }) + sender
            .and_then(|(_, color)| self.author_verification(item, *color))
            .map_or(0., |(_, w)| w)
            + name_status.map_or(0., |_| icon_width(Icon::PremiumStar, window))
            + via_w
            + badge_w;
        // "Forwarded from [userpic] Name" (`HistoryMessageForwarded::text`).
        // `lng_forwarded_story`: of a story, "Story from".
        let forwarded_from = match &item.forwarded {
            Some(f) if f.story => "Story from ",
            _ => "Forwarded from ",
        };
        let side_forwarded = item.forwarded.as_ref().filter(|_| unwrapped_side);
        let forwarded = item.forwarded.as_ref().filter(|_| !unwrapped_side);
        let forwarded_w = forwarded.map_or(0., |f| {
            text_width(window, forwarded_from, FONT_SIZE, FontWeight::SEMIBOLD)
                + f.author
                    .as_ref()
                    .map_or(0., |_| lg(FWD_USERPIC) + lg(FWD_USERPIC_SKIP))
                + text_width(window, &f.name, FONT_SIZE, FontWeight::SEMIBOLD)
        });
        let fwd_name = forwarded.map(|f| match via {
            Some(v) => format!("{} via {v}", f.name),
            None => f.name.clone(),
        });
        let media_w =
            media_line.map_or(0., |m| text_width(window, m, FONT_SIZE, FontWeight::NORMAL));
        // `Reply`: inside a thread its reply to the root is not shown.
        let reply = item
            .reply
            .as_ref()
            .filter(|r| pane.thread_root != Some(r.msg_id));
        let side_reply = reply.filter(|_| unwrapped_side);
        let reply = reply.filter(|_| !unwrapped_side);
        let reply_w = side_reply
            .or(reply)
            .map_or(0., |r| reply_box::max_width(r, window));
        // The media's width counts as the text's (it spans the whole bubble).
        let media_inner = plan.as_ref().filter(|_| !bubbleless).map_or(0., |p| {
            self.media_max_width(p, text_item, skip_w, window) - 2. * pad_x
        });
        // `performCountOptimalSize`: with media in the bubble the name, the
        // forward and the reply don't widen it (they are cut); photos,
        // videos and albums set its width (`enforceBubbleWidth`).
        let media_in_bubble = plan.as_ref().filter(|_| !bubbleless);
        let parts_w = if media_in_bubble.is_some() {
            0.
        } else {
            name_w.max(forwarded_w).max(reply_w)
        };
        let min_for_media = (info_w
            + 2. * (lg(media::DATE_IMG_DELTA) + lg(media::DATE_IMG_PADDING.0)))
        .max(if comments.is_some() {
            comments_w + 2. * pad_x
        } else {
            0.
        });
        let caption_w = if text.is_empty() {
            0.
        } else {
            text_w + 2. * pad_x
        };
        self.media_ui.avail.set(max_text + 2. * pad_x);
        let enforced = media_in_bubble.and_then(|p| {
            self.media_bubble_width(p, max_text + 2. * pad_x, caption_w, min_for_media)
        });
        let narrows = !text.is_empty() && media_in_bubble.is_some_and(Self::narrows_text);
        let least_text = if narrows {
            let least = media_inner.max(lg(MSG_MIN_WIDTH) - 2. * pad_x);
            self.narrow_width(measure_key, &measured, (least, text_w.min(max_text)))
        } else {
            text_w
        };
        // Whole device pixels; the text is laid out at this width.
        let inner = match enforced {
            Some(w) => w - 2. * pad_x,
            None => least_text
                .max(if reactions_outside { 0. } else { reactions_w })
                .max(parts_w)
                .max(media_w)
                .max(comments_w)
                .max(media_inner)
                .max(if comments_root { max_text } else { 0. })
                .min(max_text),
        };
        let inner = (inner * scale::get()).ceil() / scale::get();
        // `paintForwardedInfo`: on two lines when it does not fit on one.
        let fwd_lines: Vec<String> = fwd_name.as_ref().map_or(Vec::new(), |name| {
            let semibold = |t: &str| text_width(window, t, FONT_SIZE, FontWeight::SEMIBOLD);
            let userpic = lg(FWD_USERPIC) + lg(FWD_USERPIC_SKIP);
            let pic = forwarded
                .and_then(|f| f.author.as_ref())
                .map_or(0., |_| userpic);
            let first = inner - semibold(forwarded_from) - pic + 0.5;
            if semibold(name) <= first {
                return vec![name.clone()];
            }
            let mut lines = reply_box::wrap(name, (first, inner), 2, semibold);
            if lines
                .last()
                .is_some_and(|r| semibold(&name[r.clone()]) > inner)
            {
                // `breakEverywhere`.
                let fits = (name.char_indices().map(|(i, ch)| i + ch.len_utf8()))
                    .take_while(|end| semibold(&name[..*end]) <= first)
                    .last()
                    .unwrap_or(0);
                lines = vec![0..fits, fits..name.len()];
            }
            lines
                .into_iter()
                .map(|r| name[r].trim_start().to_string())
                .collect()
        });
        // Without a bubble the media has its own size (`UnwrappedMedia`).
        let bubbleless_size = plan.as_ref().filter(|_| bubbleless).map(|p| {
            let (w, h) = self.bubbleless_size(p, chat_width - lg(reserved));
            // `UnwrappedMedia::countCurrentSize`: on the right side the
            // time goes under small content.
            if right_side && p.unwrapped() {
                let info_h = 2. * lg(media::DATE_IMG_PADDING.1)
                    + f32::from(scale::font(media::DATE_FONT).line_height());
                let minimal = (lg(media::LARGE_EMOJI) + 2. * lg(media::LARGE_EMOJI_OUTLINE)).min(h);
                (w, h.max(minimal + lg(media::DATE_IMG_DELTA) + info_h))
            } else {
                (w, h)
            }
        });
        // `UnwrappedMedia::countCurrentSize`: the forward and the reply beside
        // the media, or over it when there is little place.
        let has_action = original.is_some() || post.is_some();
        let info_full = lg(MSG_REPLY_PADDING_LEFT) + info_w + 2. * lg(media::DATE_IMG_PADDING.0);
        let surrounding = bubbleless_size
            .filter(|_| side_forwarded.is_some() || side_reply.is_some())
            .map(|(media_w, media_h)| {
                let round = matches!(plan, Some(media::Plan::Round(_)));
                let pad = lg(MSG_REPLY_PADDING_LEFT);
                let fwd_pad = pad + lg(MSG_REPLY_PADDING_RIGHT);
                let fwd_text = side_forwarded.map(|f| format!("{forwarded_from}{}", f.name));
                let semibold =
                    |t: &str| text_width_emoji(window, t, FONT_SIZE, FontWeight::SEMIBOLD);
                let additional = info_full
                    .max(
                        fwd_text
                            .as_ref()
                            .map_or(0., |t| pad + fwd_pad + semibold(t)),
                    )
                    .max(side_reply.map_or(0., |_| pad + reply_w));
                let avail = chat_width - lg(reserved);
                let full = avail.min(lg(MSG_MAX_WIDTH)).min(media_w + additional);
                let least = additional.min(pad + lg(MSG_MIN_WIDTH) / 2.);
                let on_top = !round && media_w + least > full;
                let width = if on_top {
                    (full - pad).min(additional)
                } else {
                    let room = if round { avail } else { full };
                    (room - media_w - pad).min(additional).max(lg(60.))
                };
                let forwarded = fwd_text.map_or(Vec::new(), |t| {
                    let room = width - fwd_pad + 0.5;
                    reply_box::wrap(&t, (room, room), MAX_FORWARDED_LINES, semibold)
                        .into_iter()
                        .map(|r| t[r].to_string())
                        .collect()
                });
                let reply = side_reply.map(|r| reply_box::layout(r, width, window));
                let mut height = 0.;
                if !forwarded.is_empty() {
                    height += forwarded.len() as f32 * text_font.height + lg(MSG_REPLY_PADDING_TOP);
                    height += if reply.is_some() {
                        lg(reply_box::TOP) + lg(MSG_REPLY_PADDING_TOP)
                    } else {
                        lg(MSG_REPLY_PADDING_TOP)
                    };
                }
                height += reply.as_ref().map_or(0., |l| l.height);
                // Its height and the time under it; the media is at the bottom.
                let info_h = 2. * lg(media::DATE_IMG_PADDING.1) + date_font.height;
                let least_h = height + lg(media::DATE_IMG_DELTA) + info_h;
                let added = if on_top {
                    height + lg(MSG_MARGIN_BOTTOM)
                } else if round {
                    0.
                } else {
                    (least_h - media_h).max(0.)
                };
                Surrounding {
                    on_top,
                    added,
                    width,
                    height,
                    forwarded,
                    reply,
                }
            });
        // On the right the media stays at the top, the time under the panel.
        let bubbleless_size = match &surrounding {
            Some(s) if right_side && !s.on_top => bubbleless_size.map(|(w, h)| (w, h + s.added)),
            _ => bubbleless_size,
        };
        let top_added = surrounding
            .as_ref()
            .filter(|s| s.on_top || !right_side)
            .map_or(0., |s| s.added);
        let inner = bubbleless_size.map_or(inner, |(w, _)| w);
        let flush_top = !name_line && forwarded.is_none() && reply.is_none();
        let text_layout =
            self.rich_layout_flush(measure_key, &measured, inner, text_skip, flush_top);
        // `Message::resizeContentGetHeight`: a wrapped text without media
        // shrinks its bubble to its widest line, not under what else is in
        // the bubble (`_nonTextMaxWidth`).
        let (inner, text_layout) = {
            let non_text = reactions_w
                .max(parts_w)
                .max(media_w)
                .max(comments_w)
                .max(if comments_root { max_text } else { 0. });
            let shrunk = ((text_layout.real_width.max(non_text) * scale::get()).ceil()
                / scale::get())
            .min(inner);
            match (plan.is_none() && !text.is_empty() && shrunk < inner)
                .then(|| text_layout.narrowed(shrunk))
                .flatten()
            {
                Some(narrowed) => (shrunk, std::rc::Rc::new(narrowed)),
                None => (inner, text_layout),
            }
        };
        let text_h = if text.is_empty() {
            0.
        } else {
            text_layout.height
        };
        let reply = reply.map(|r| (r, reply_box::layout(r, inner, window)));
        let reply_h = reply.as_ref().map_or(0., |(_, l)| {
            lg(reply_box::TOP) + l.height + lg(reply_box::BOTTOM)
        });
        let reactions_layout = reactions.map(|r| {
            let layout = if reactions_outside {
                Self::layout_reactions(r, inner + 2. * pad_x, (0., 0.), false, window)
            } else {
                // Under unwrapped media they take the width of all there is
                // beside it too (`UnwrappedMedia::countCurrentSize`).
                let room = if unwrapped_side && !right_side {
                    let all = inner + info_full.max(surrounding.as_ref().map_or(0., |s| s.width));
                    all.max(reactions_w)
                        .min(chat_width - lg(reserved))
                        .min(lg(MSG_MAX_WIDTH))
                } else {
                    inner
                };
                let skip = if bubbleless {
                    (0., 0.)
                } else {
                    (skip_w, skip_h)
                };
                Self::layout_reactions(r, room, skip, !bubbleless, window)
            };
            (r, layout)
        });
        let reactions_h = reactions_layout
            .as_ref()
            .map_or(0., |(_, l)| lg(reactions::MEDIA_IN_BUBBLE_SKIP) + l.height);
        // Under the bubble: not in it.
        let (reactions_layout, outside_reactions, reactions_h) = if reactions_outside {
            (None, reactions_layout, 0.)
        } else {
            (reactions_layout, None, reactions_h)
        };

        let small = px(MSG_RADIUS_SMALL);
        let large = px(MSG_RADIUS_LARGE);
        // The group side is the one with the userpic (left) or, for outgoing messages in
        // a narrow chat, the right side. The last message of a group has a tail there,
        // where its bottom corner is square (`countMessageRounding`, `Corner::Tail`).
        // `skipTail`: the comments root has none.
        // Nor have messages with buttons under them: their bottom corners are
        // small (`countBubbleRounding`).
        let inline_keyboard = matches!(
            item.markup.as_deref(),
            Some(tdr_data::describe::Markup::Inline(rows)) if !rows.is_empty()
        );
        let no_tail = comments_root || inline_keyboard;
        let tail_corner = if next_attached {
            small
        } else if no_tail {
            large
        } else {
            px(0.)
        };
        let (tl, tr, bl, br) = if right_side {
            (
                large,
                if prev_attached { small } else { large },
                large,
                tail_corner,
            )
        } else {
            (
                if prev_attached { small } else { large },
                large,
                tail_corner,
                large,
            )
        };
        let (bl, br) = if inline_keyboard {
            (small, small)
        } else {
            (bl, br)
        };
        let shadow = if item.out {
            p.msg_out_shadow
        } else {
            p.msg_in_shadow
        };

        // The media (`Message::draw`'s `paintMedia`): the bubble's whole width,
        // its corners where it touches the bubble's edges, `mediaInBubbleSkip`
        // from what is around it.
        let info_line = media::InfoLine {
            views: views.clone(),
            pinned: item.pinned,
            time: time_text.clone(),
            read: item.read,
            sending: item.sending,
        };
        let media_key = (pane.peer.unwrap_or(PeerKey::user(0)), item.id);
        self.media_ui.unread.set(item.media_unread);
        self.media_ui
            .transcript
            .set(self.transcript_of(item.id).map(|t| {
                (
                    matches!(t.state, crate::bridge::TranscriptState::Done(_)) && t.shown,
                    t.running().then_some(t.started),
                )
            }));
        self.media_ui.item.set(Some(media_key));
        let last_self =
            item.out && !is_saved && !self.newer_available && i + 1 == pane.messages.len();
        self.media_ui.last_self.set(last_self && bubbleless);
        self.media_ui
            .locked
            .set(self.transcribe_locked(media_key.0));
        self.media_ui.skip_w.set(skip_w);
        let mut info_over: Option<media::InfoOver> = None;
        let mut media_h = 0.;
        let mut media_sticker_w = 0.;
        let mut media_above: Option<AnyElement> = None;
        let mut media_below: Option<AnyElement> = None;
        if let Some(plan) = &plan {
            if let Some((w, h)) = bubbleless_size {
                let unwrapped = plan.unwrapped();
                // `skipBubbleTail`: without a bubble no tail, the free
                // bottom corners are large (`countBubbleRounding`).
                let corners = gpui::Corners {
                    top_left: tl,
                    top_right: tr,
                    bottom_left: if next_attached { bl } else { large },
                    bottom_right: if next_attached { br } else { large },
                };
                let corners = if unwrapped {
                    gpui::Corners::default()
                } else {
                    corners
                };
                media_h = h;
                media_sticker_w = w;
                info_over = Some(if unwrapped {
                    media::InfoOver::Background
                } else {
                    media::InfoOver::Image
                });
                let element = self.render_media(
                    plan,
                    media_key,
                    (w, h),
                    corners,
                    (item.out, true, true),
                    window,
                );
                let round = matches!(plan, media::Plan::Round(_));
                media_above = Some(match (selected, unwrapped && !round) {
                    (false, _) => element,
                    // Stickers and large emoji are tinted (`msgStickerOverlay`):
                    // paler here.
                    (true, true) => div().opacity(0.6).child(element).into_any_element(),
                    (true, false) => div()
                        .relative()
                        .child(element)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .w(gpui::px(w))
                                .h(gpui::px(if round { w } else { h }))
                                .bg(c(p.msg_select_overlay))
                                .map(|d| {
                                    if round {
                                        d.rounded_full()
                                    } else {
                                        d.rounded_tl(corners.top_left)
                                            .rounded_tr(corners.top_right)
                                            .rounded_bl(corners.bottom_left)
                                            .rounded_br(corners.bottom_right)
                                    }
                                }),
                        )
                        .into_any_element(),
                });
            } else {
                let above = media_on_top.unwrap_or(true);
                let has_text = !text.is_empty();
                let something_above =
                    name_line || forwarded.is_some() || reply.is_some() || (!above && has_text);
                // `updateMediaInBubbleState`: the comments bar does not count
                // (the media stays at the bottom, its corners square above it).
                let something_below =
                    (reactions.is_some() && !reactions_outside) || (above && has_text);
                let (top, bottom) = (!something_above, !something_below);
                let round_bottom = bottom && comments.is_none();
                let w = inner + 2. * pad_x;
                let mut h = self.media_height(plan, w, (top, bottom), inner, window);
                let long_info =
                    views.is_some() || item.edited || post.is_some_and(|p| p.signature.is_some());
                if bottom && self.file_info_line(plan, w, (info_w, long_info), window) {
                    h += skip_h;
                }
                media_h = h;
                let zero = gpui::px(0.);
                let corners = gpui::Corners {
                    top_left: if top { tl } else { zero },
                    top_right: if top { tr } else { zero },
                    bottom_left: if round_bottom { bl } else { zero },
                    bottom_right: if round_bottom { br } else { zero },
                };
                if bottom && plan.info_over() {
                    info_over = Some(media::InfoOver::Image);
                }
                let skip = lg(media::MEDIA_IN_BUBBLE_SKIP);
                // Over the bubble's padding where it touches its edges: laid
                // out shorter, drawn shifted (GPUI's layout mismeasures
                // negative margins in the list's rows).
                let cut_top = if top { pad_y } else { 0. };
                let cut_bottom = if bottom { pad_y } else { 0. };
                let element = div()
                    .relative()
                    .flex_none()
                    .left(gpui::px(-pad_x))
                    .w(gpui::px(w))
                    .h(gpui::px((h - cut_top - cut_bottom).max(0.)))
                    .mt(gpui::px(if top { 0. } else { skip }))
                    .mb(gpui::px(if !bottom && above && has_text {
                        skip
                    } else {
                        0.
                    }))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(gpui::px(-cut_top))
                            .w(gpui::px(w))
                            .h(gpui::px(h))
                            .child(self.render_media(
                                plan,
                                media_key,
                                (w, h),
                                corners,
                                (item.out, top, bottom),
                                window,
                            ))
                            // `FillRoundRect` of `msgSelectOverlay` on pictures.
                            .when(selected && plan.bubble_optional(), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full()
                                        .rounded_tl(corners.top_left)
                                        .rounded_tr(corners.top_right)
                                        .rounded_bl(corners.bottom_left)
                                        .rounded_br(corners.bottom_right)
                                        .bg(c(p.msg_select_overlay)),
                                )
                            }),
                    )
                    .into_any_element();
                if above {
                    media_above = Some(element);
                } else {
                    media_below = Some(element);
                }
            }
        }
        // `calculateFullRight`: the right edge of the time beside unwrapped
        // media; it goes over the media when there is no place.
        let info_right = (media_sticker_w + info_full).min(
            chat_width
                - if has_action {
                    2. * lg(FAST_SHARE_LEFT) + lg(FAST_SHARE_SIZE)
                } else {
                    0.
                }
                - pad_x
                - if with_userpic {
                    lg(MSG_MARGIN_FAR)
                } else {
                    pad_x
                },
        );
        // `needInfoDisplay` (`Photo`, `Gif`, `UnwrappedMedia`): the time over
        // media at the bubble's bottom and beside stickers shows under the
        // mouse or on the last own message; beside unwrapped media also with
        // a button beside it or, on the right, for some contents; a round
        // video always shows it.
        let show_pill = self.media_ui.hovered == Some(media_key)
            || last_self
            || match &plan {
                Some(media::Plan::Round(_)) => true,
                Some(plan) if info_over == Some(media::InfoOver::Background) => {
                    original.is_some()
                        || post.is_some()
                        || (right_side && plan.always_out_timestamp())
                }
                _ => false,
            };
        // `Gif::draw` for a round video (`isUnwrapped`), in the round's
        // coordinates: on the left the info's right edge is put "at some
        // arbitrary point" (`infoWidth - normalFont->height` past the round),
        // so the info starts under its right edge; up to `maxRight`.
        let is_round = matches!(plan, Some(media::Plan::Round(_)));
        let media_left = lg(MSG_SIDE) + if with_userpic { lg(MSG_PHOTO_SKIP) } else { 0. };
        let round_max_right = if with_userpic {
            chat_width - lg(MSG_SIDE) - lg(MSG_MARGIN_FAR)
        } else {
            chat_width - 2. * lg(MSG_SIDE)
        } - media_left;
        let round_fit_right = if with_userpic {
            round_max_right
        } else {
            chat_width - media_left
        };
        let round_info_right = (is_round && !right_side)
            .then(|| (media_sticker_w + info_w - text_font.height).min(round_max_right));
        // A GIF's "GIF" too (`needCornerStatusDisplay`).
        let is_gif =
            matches!(&plan, Some(media::Plan::Video(d)) if d.kind == tdr_data::media::DocKind::Gif);
        let hover_row = pane.live && (info_over.is_some() || is_gif);
        let info_pill = info_over.filter(|_| show_pill).map(|kind| {
            let pill = media::render_info_pill(&info_line, kind, p, window)
                .absolute()
                .when(pane.live, |d| {
                    d.child(self.select.track(row_id, selection::Part::Date))
                });
            match kind {
                // Over the picture: above the reactions under it when there is
                // no bubble.
                media::InfoOver::Image => {
                    pill.right(gpui::px(lg(media::DATE_IMG_DELTA)))
                        .bottom(gpui::px(
                            // Over the media, above the comments bar under it.
                            lg(media::DATE_IMG_DELTA)
                                + if bubbleless { reactions_h } else { comments_h },
                        ))
                }
                // `UnwrappedMedia::calculateFullRight`: beside the sticker.
                // A round's: `msgDateImgDelta` over its bottom, right-aligned
                // at `round_info_right` (at the round's edge on the right).
                media::InfoOver::Background if is_round => {
                    let pill = pill.bottom(gpui::px(reactions_h + lg(media::DATE_IMG_DELTA)));
                    match round_info_right {
                        Some(right) => pill.left(gpui::px(
                            right - info_w - 2. * lg(media::DATE_IMG_PADDING.0),
                        )),
                        None => pill.right(gpui::px(0.)),
                    }
                }
                media::InfoOver::Background => {
                    let pill = pill.bottom(gpui::px(reactions_h));
                    if right_side {
                        pill.right(gpui::px(0.))
                    } else {
                        // `msgReplyPadding.left` after the content, or over it.
                        pill.left(gpui::px(
                            info_right - info_w - 2. * lg(media::DATE_IMG_PADDING.0),
                        ))
                    }
                }
            }
        });
        // The info sits in the bubble's corner: `msgPadding - msgDateDelta` from its
        // right and bottom edges; the checks at `historySendStatePosition` from the
        // info's right end and the date line's bottom.
        let info = div()
            .absolute()
            .right(gpui::px(pad_x - lg(MSG_DATE_DELTA_X)))
            .bottom(gpui::px(pad_y - lg(MSG_DATE_DELTA_Y) + comments_h))
            .w(gpui::px(info_w))
            .h(date_font.line_height())
            .flex()
            .text_size(date_font.size)
            .line_height(date_font.line_height())
            .text_color(c(date_fg))
            .children(views.map(|v| {
                div()
                    .flex_none()
                    .flex()
                    .pr(px(VIEWS_SPACE))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(VIEWS_WIDTH))
                            .h(date_font.line_height())
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(gpui::px(date_font.height + lg(VIEWS_TOP)))
                                    .child(icon(Icon::HistoryViews, date_fg, window)),
                            ),
                    )
                    .child(v)
            }))
            .when(item.pinned, |d| {
                // `historyPinInIcon` in the date's color, `historyPinOutIcon`
                // in the checks' one, `historyPinTop` over the line's bottom.
                let color = if item.out {
                    p.history_out_icon_fg
                } else {
                    date_fg
                };
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(PIN_WIDTH))
                        .h(date_font.line_height())
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(gpui::px(date_font.height + lg(PIN_TOP)))
                                .child(icon(Icon::HistoryPin, color, window)),
                        ),
                )
            })
            .child(time_text)
            .when(pane.live, |d| {
                d.child(self.select.track(row_id, selection::Part::Date))
            })
            .children(item.read.map(|read| {
                // historyReceivedIcon / historySentIcon are offset by (2, 4),
                // the clock of one being sent (`historySendingIcon`) by (5, 5).
                let (kind, (dx, dy), color) = if item.sending {
                    (
                        Icon::HistorySending,
                        (5., 5.),
                        p.history_sending_out_icon_fg,
                    )
                } else if read {
                    (Icon::HistoryReceived, (2., 4.), p.history_out_icon_fg)
                } else {
                    (Icon::HistorySent, (2., 4.), p.history_out_icon_fg)
                };
                div()
                    .absolute()
                    .left(gpui::px(info_w + lg(SEND_STATE_X) + lg(dx)))
                    .top(gpui::px(date_font.height + lg(SEND_STATE_Y) + lg(dy)))
                    .child(icon(kind, color, window))
            }));
        // Captions stand in for media: in the date color when they are the whole text.
        let text_colors = self.text_colors(item, item.text.is_empty() && media.is_some());
        let (mut text_state, text_dragging) = self.text_state(text_key);
        text_state.found = self.found_part(item.id);
        // An article's pictures and buttons over their places in the text.
        let article = self.render_article_objects(
            &text_layout,
            media_key,
            item.out,
            pane.live,
            flush_top.then_some((tl, tr)),
            window,
            view,
        );
        let text_view = {
            let view = view.clone();
            let layout = text_layout.clone();
            let live = pane.live;
            crate::rich_text::view(
                SharedString::from(format!(
                    "msg-text-{}-{}-{}",
                    text_key.0.id, item.id, live as u8
                )),
                text_layout,
                text_colors,
                if live { text_state } else { Default::default() },
                live && text_dragging,
                move |event, window, cx| {
                    if live {
                        let _ = view.update(cx, |this, cx| {
                            this.on_text_event(text_key, &layout, event, window, cx);
                        });
                    }
                },
            )
        };
        let text_view = div().relative().child(text_view).when(pane.live, |d| {
            let part = selection::Part::Text(text_key);
            d.child(self.select.track(row_id, part))
        });
        let text_view = text_view.children(article);
        let unwrapped = plan.as_ref().is_some_and(|p| p.unwrapped());
        let bubble_w = bubbleless_size.map_or(inner + 2. * pad_x, |(w, _)| w);
        if !pane.live {
            self.effects.bubble_w.set(bubble_w);
        }
        // The local recognizer at work: the dictation glow around the bubble.
        let glow = if pane.live {
            self.transcript_glow(item.id)
        } else {
            None
        };
        // A round video draws its own circular glow (`render_round`).
        let glow_rim = glow.as_ref().map(|(_, rim)| *rim).filter(|_| !unwrapped);
        let bubble = div()
            .relative()
            .flex_none()
            // `msgShadow` under the bubble and its rounded corners.
            .when(!crate::profile::off("shadows") && !unwrapped, |d| {
                let mut shadows = vec![gpui::BoxShadow {
                    color: c(shadow).into(),
                    offset: point(gpui::px(0.), px(MSG_SHADOW)),
                    blur_radius: gpui::px(0.),
                    spread_radius: gpui::px(0.),
                }];
                if let Some((lights, _)) = &glow {
                    shadows.extend(lights.iter().cloned());
                }
                d.shadow(shadows)
            })
            .children(glow_rim.map(|rim| {
                let corners = gpui::Corners {
                    top_left: tl,
                    top_right: tr,
                    bottom_left: bl,
                    bottom_right: br,
                };
                let tail = (!next_attached && !bubbleless && !no_tail).then_some(right_side);
                transcripts::glow_rim(rim, corners, tail)
            }))
            .w(gpui::px(bubble_w))
            .when(!bubbleless, |d| {
                d.px(gpui::px(pad_x)).py(gpui::px(pad_y)).bg(c(bg))
            })
            .rounded_tl(tl)
            .rounded_tr(tr)
            .rounded_bl(if bubbleless && !next_attached {
                large
            } else {
                bl
            })
            .rounded_br(if bubbleless && !next_attached {
                large
            } else {
                br
            })
            .text_color(c(fg))
            .flex()
            .flex_col()
            .when(name_line, |d| {
                let service_fg = if item.out {
                    p.msg_out_service_fg
                } else {
                    p.msg_in_service_fg
                };
                let badge_el = badge.map(|b| {
                    let color = match b.role {
                        crate::bridge::BadgeRole::Creator => p.rank_owner_fg,
                        crate::bridge::BadgeRole::Admin => p.rank_admin_fg,
                        crate::bridge::BadgeRole::User => p.rank_user_fg,
                    };
                    let pill = b.role != crate::bridge::BadgeRole::User;
                    let mut tint = c(color);
                    tint.a = 0.15;
                    div()
                        .flex_none()
                        .ml(px(MSG_PADDING_X))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(c(color))
                        .when(pill, |d| {
                            d.px(px(TAG_BADGE_PADDING_X))
                                .h(gpui::px(text_font.height - lg(1.)))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .bg(tint)
                        })
                        .child(b.text.clone())
                });
                d.child(
                    div()
                        .w(gpui::px(inner))
                        .h(text_font.line_height())
                        .flex()
                        .items_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(
                            sender
                                .and_then(|(_, color)| self.author_verification(item, *color))
                                .map(|(icon, _)| icon),
                        )
                        .children(sender.map(|(name, color)| {
                            // `one_line` takes its parent's width: the name's own.
                            let w = text_width_emoji(window, name, FONT_SIZE, FontWeight::SEMIBOLD)
                                .ceil()
                                + 1.;
                            div()
                                .w(gpui::px(w))
                                .flex_shrink()
                                .min_w(px(0.))
                                .text_color(c(name_color(p, *color)))
                                .child(one_line(name.clone()))
                                .id(SharedString::from(format!(
                                    "from-{}-{}",
                                    text_key.0.id, item.id
                                )))
                                .when_some(item.author.key.filter(|_| touch), |d, peer| {
                                    let view = view.clone();
                                    d.cursor_pointer().on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| match page {
                                            Some(place) => {
                                                this.show_page_peer(place, peer, window, cx);
                                            }
                                            None => this.show_peer(peer, window, cx),
                                        });
                                    })
                                })
                        }))
                        .children(sender.zip(name_status).map(|((_, color), status)| {
                            self.render_name_status(status, name_color(p, *color), window)
                        }))
                        .children(via_in_name.map(|v| {
                            div()
                                .flex_none()
                                .text_color(c(service_fg))
                                .child(if sender.is_some() {
                                    format!("\u{a0}via {v}")
                                } else {
                                    format!("via {v}")
                                })
                        }))
                        .child(div().flex_1())
                        .children(badge_el),
                )
            })
            .children(forwarded.map(|f| {
                let fwd_fg = if item.out {
                    p.msg_out_service_fg
                } else {
                    p.msg_in_service_fg
                };
                let line = || {
                    div()
                        .w(gpui::px(inner))
                        .h(text_font.line_height())
                        .flex()
                        .items_center()
                };
                let mut lines = fwd_lines.iter();
                let first = line()
                    .child(div().flex_none().child(forwarded_from))
                    .children(f.author.as_ref().map(|a| {
                        div()
                            .flex_none()
                            .mr(px(FWD_USERPIC_SKIP))
                            .child(self.userpic(
                                FWD_USERPIC,
                                a.key,
                                a.photo,
                                &a.initials,
                                a.color,
                                false,
                            ))
                    }))
                    .children(
                        lines
                            .next()
                            .map(|t| div().flex_1().min_w(px(0.)).child(one_line(t.clone()))),
                    );
                div()
                    .w(gpui::px(inner))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(fwd_fg))
                    .child(first)
                    .children(lines.map(|t| line().child(one_line(t.clone()))))
                    // The channel's post opens there (`JumpToMessageClickHandler`).
                    .id(SharedString::from(format!(
                        "fwd-{}-{}",
                        text_key.0.id, item.id
                    )))
                    .when_some(f.opens().filter(|_| touch), |d, (peer, post)| {
                        let view = view.clone();
                        d.cursor_pointer().on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                // `JumpToMessageClickHandler`, or a name's click.
                                if let Some(place) = page {
                                    if post.is_some() {
                                        this.open_from_info(peer, post, window, cx);
                                    } else {
                                        this.show_page_peer(place, peer, window, cx);
                                    }
                                } else if post.is_some() {
                                    this.go_to_original(peer, post, window, cx);
                                } else {
                                    this.show_peer(peer, window, cx);
                                }
                            });
                        })
                    })
            }))
            .children(reply.as_ref().map(|(r, layout)| {
                let look = if item.out {
                    reply_box::ReplyLook::Out
                } else {
                    reply_box::ReplyLook::In
                };
                div()
                    .pt(px(reply_box::TOP))
                    .pb(px(reply_box::BOTTOM))
                    .child(self.render_reply_box(r, layout, look, pane.live, window, view))
            }))
            .children(media_line.map(|m| {
                div()
                    .w(gpui::px(inner))
                    .h(text_font.line_height())
                    .text_color(c(date_fg))
                    .child(one_line(m.clone()))
            }))
            .children(media_above)
            .when(!text.is_empty(), |d| {
                let marked = self.flight_text_at.borrow().clone();
                d.child(match marked {
                    Some(at) => send_flight::mark_text(text_view.into_any_element(), at),
                    None => text_view.into_any_element(),
                })
            })
            .children(media_below)
            .children(reactions_layout.as_ref().map(|(r, layout)| {
                div()
                    .w(gpui::px(inner))
                    .pt(gpui::px(lg(reactions::MEDIA_IN_BUBBLE_SKIP)))
                    .child(self.render_reactions(
                        pane.peer,
                        item.id,
                        r,
                        reactions_fx,
                        layout,
                        item.out,
                        !bubbleless,
                        touch,
                        view,
                    ))
            }))
            // `Call::customInfoLayout`: a call shows its time in its status.
            .when(info_over.is_none() && item.call.is_none(), |d| {
                d.child(info)
            })
            .children(info_pill)
            .when(comments_h > 0., |d| d.pb(gpui::px(pad_y + comments_h)))
            .children(comments.map(|text| {
                let discussion = post.and_then(|p| p.discussion);
                let channel = pane.peer;
                let post_id = item.id;
                let live = pane.live;
                let view = view.clone();
                self.render_comments_button(item.id, text, repliers, bg, inner + 2. * pad_x, window)
                    .on_click(move |_, window, cx| {
                        if !live {
                            return;
                        }
                        if let Some((peer, msg_id)) = view_in_chat {
                            let _ = view.update(cx, |this, cx| {
                                this.go_to_original(peer, Some(msg_id), window, cx);
                            });
                        } else if let Some(channel) = channel {
                            let _ = view.update(cx, |this, cx| {
                                this.open_comments(channel, post_id, discussion, cx);
                            });
                        }
                    })
            }));
        // The tail (`bubble_tail`) hangs outside the square corner; the shadow line
        // continues under it (`PaintBubbleGeneric`).
        let tail = (!next_attached && !bubbleless && !no_tail).then(|| {
            let (tail_w, tail_h) = (lg(TAIL_SIZE.0), lg(TAIL_SIZE.1));
            let fill = c(bg);
            div()
                .absolute()
                .bottom(-px(MSG_SHADOW))
                .when(right_side, |d| d.right(gpui::px(-tail_w)))
                .when(!right_side, |d| d.left(gpui::px(-tail_w)))
                .w(gpui::px(tail_w))
                .flex()
                .flex_col()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_tail(bounds, right_side, fill, window);
                        },
                    )
                    .w(gpui::px(tail_w))
                    .h(gpui::px(tail_h)),
                )
                .child(div().w_full().h(px(MSG_SHADOW)).bg(c(shadow)))
        });
        // The bubble's height, for the button beside it.
        let bubble_h = if bubbleless { 0. } else { 2. * pad_y }
            + media_h
            + comments_h
            + reply_h
            + text_h
            + reactions_h
            + text_font.height
                * (name_line as u8 + fwd_lines.len() as u8 + media_line.is_some() as u8) as f32;
        // "Go to original" (`drawRightAction`): a round button beside the bubble, at
        // its bottom (`historyFastShareBottom` up, centered on short bubbles).
        // `displayFastShare`: channel posts get the round "share" button there.
        // They go away while messages are selected.
        let action_opacity = if pane.live {
            1. - self.selection_bar_shown()
        } else {
            1.
        };
        let acts = action_opacity > 0.;
        let side_panel = surrounding.as_ref().map(|s| {
            let left = if s.on_top {
                0.
            } else {
                media_sticker_w + lg(MSG_REPLY_PADDING_LEFT)
            };
            div()
                .absolute()
                .top_0()
                .w(gpui::px(s.width))
                .h(gpui::px(s.height))
                .when(right_side, |d| d.right(gpui::px(left)))
                .when(!right_side, |d| d.left(gpui::px(left)))
                .rounded(px(MSG_RADIUS_SMALL))
                .bg(c(p.msg_service_bg))
                .text_color(c(p.msg_service_fg))
                .children((!s.forwarded.is_empty()).then(|| {
                    div()
                        .pt(px(MSG_REPLY_PADDING_TOP))
                        .pl(px(MSG_REPLY_PADDING_LEFT))
                        .pr(px(MSG_REPLY_PADDING_RIGHT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .children(s.forwarded.iter().map(|line| {
                            div()
                                .h(text_font.line_height())
                                .child(one_line(line.clone()))
                        }))
                }))
                .children(side_reply.zip(s.reply.as_ref()).map(|(r, layout)| {
                    div()
                        .when(!s.forwarded.is_empty(), |d| {
                            d.pt(gpui::px(lg(MSG_REPLY_PADDING_TOP) + lg(reply_box::TOP)))
                        })
                        .child(self.render_reply_box(
                            r,
                            layout,
                            reply_box::ReplyLook::Service,
                            pane.live,
                            window,
                            view,
                        ))
                }))
        });
        // `Gif::draw` for a round video: the action beside the info's right edge;
        // when it does not fit there it goes over the round, above the info.
        let mut round_lift = 0.;
        let round_action_left = round_info_right.map(|full_right| {
            let size = lg(FAST_SHARE_SIZE);
            let left = full_right + lg(FAST_SHARE_LEFT);
            if left + size > round_fit_right {
                let delta = lg(media::DATE_IMG_DELTA);
                round_lift = delta + 2. * lg(media::DATE_IMG_PADDING.1) + date_font.height;
                full_right - size - delta
            } else {
                left
            }
        });
        if is_round {
            // From the round's bottom, over the reactions under it.
            round_lift += reactions_h;
        }
        let action_left = (unwrapped_side && !right_side).then(|| {
            if let Some(left) = round_action_left {
                return left;
            }
            // `calculateFastActionPosition`: after the reply where it is as
            // high as the button.
            let panel_right = surrounding.as_ref().and_then(|s| {
                let left = if s.on_top {
                    0.
                } else {
                    media_sticker_w + lg(MSG_REPLY_PADDING_LEFT)
                };
                let reply_h = lg(reply_box::TOP) + s.reply.as_ref()?.height + lg(reply_box::BOTTOM);
                let top = media_h + top_added - lg(FAST_SHARE_BOTTOM) - lg(FAST_SHARE_SIZE);
                (top < reply_h).then_some(left + s.width)
            });
            panel_right.unwrap_or(info_right) + lg(FAST_SHARE_LEFT)
        });
        // `Gif::paintTranscribe` for a round video: on the right side just
        // left of the circle at its bottom; else after the time, above the
        // share (or comments) button when there is one.
        let round_transcribe = matches!(plan, Some(media::Plan::Round(_))).then(|| {
            let size = lg(FAST_SHARE_SIZE);
            let delta = lg(media::DATE_IMG_DELTA);
            let action_h = if let Some(small) = &right_comments {
                Some(if small.is_some() {
                    size + lg(FAST_SHARE_BOTTOM) + scale::font(FONT_SIZE).height
                } else {
                    size
                })
            } else if original.is_some() || post.is_some() {
                Some(size)
            } else {
                None
            };
            let button = div().absolute();
            let button = if right_side {
                button
                    .left(gpui::px(-size))
                    .bottom(gpui::px(round_lift + delta))
            } else {
                let skip = ((bubble_h - size) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
                button
                    .left(gpui::px(
                        action_left.unwrap_or(media_sticker_w + lg(FAST_SHARE_LEFT)),
                    ))
                    .bottom(gpui::px(
                        round_lift + skip + action_h.map_or(0., |h| h + delta).max(delta),
                    ))
            };
            button.child(self.render_round_transcribe(window))
        });
        let right_comments_button = right_comments.filter(|_| acts).map(|small| {
            let size = lg(FAST_SHARE_SIZE);
            let font = scale::font(FONT_SIZE);
            let small_w = small.as_ref().map_or(0., |t| {
                text_width(window, t, FONT_SIZE, FontWeight::SEMIBOLD)
            });
            // `rightActionSize`: taller with the count under the icon.
            let (bw, bh) = if small.is_some() {
                (
                    size.max(2. * lg(FAST_SHARE_BOTTOM) + small_w),
                    size + lg(FAST_SHARE_BOTTOM) + font.height,
                )
            } else {
                (size, size)
            };
            let skip = ((bubble_h - bh) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
            let side = gpui::px(-(bw + lg(FAST_SHARE_LEFT)));
            let discussion = post.and_then(|p| p.discussion);
            let (channel, post_id, live) = (pane.peer, item.id, pane.live);
            let view = view.clone();
            div()
                .id(SharedString::from(format!("fast-comments-{}", item.id)))
                .opacity(action_opacity)
                .absolute()
                .bottom(gpui::px(round_lift + skip))
                .when(right_side, |d| d.left(side))
                .when(!right_side, |d| match action_left {
                    Some(x) => d.left(gpui::px(x)),
                    None => d.right(side),
                })
                .w(gpui::px(bw))
                .h(gpui::px(bh))
                .rounded(gpui::px(size / 2.))
                .bg(c(p.msg_service_bg))
                .flex()
                .flex_col()
                .items_center()
                .cursor_pointer()
                .child(
                    div()
                        .h(gpui::px(size))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::FastComments, p.msg_service_fg, window)),
                )
                .children(small.map(|t| {
                    div()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.msg_service_fg))
                        .child(t)
                }))
                .on_click(move |_, _, cx| {
                    if let (true, Some(channel)) = (live, channel) {
                        let _ = view.update(cx, |this, cx| {
                            this.open_comments(channel, post_id, discussion, cx);
                        });
                    }
                })
        });
        // `Message::displayFastShare`.
        use tdr_data::describe::PeerKind;
        let fast_share = !item.perms.noforwards
            && item.id > 0
            && match chat.map(|d| (d.kind, d.is_saved || d.is_replies)) {
                _ if post.is_some() => true,
                Some((PeerKind::User | PeerKind::Bot, false)) if item.out => false,
                Some((kind @ (PeerKind::User | PeerKind::Bot), false)) => match &item.forwarded {
                    // Forwarded from a channel.
                    Some(f) => f.link.is_some(),
                    None => {
                        kind == PeerKind::Bot
                            && plan.as_ref().is_some_and(media::Plan::allows_fast_share)
                    }
                },
                _ => false,
            };
        let share = (acts && original.is_none() && fast_share && right_comments_button.is_none())
            .then(|| {
                let size = lg(FAST_SHARE_SIZE);
                let skip = ((bubble_h - size) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
                let side = gpui::px(-(size + lg(FAST_SHARE_LEFT)));
                div()
                    .id(SharedString::from(format!("fast-share-{}", item.id)))
                    .opacity(action_opacity)
                    .absolute()
                    .bottom(gpui::px(round_lift + skip))
                    .when(right_side, |d| d.left(side))
                    .when(!right_side, |d| match action_left {
                        Some(x) => d.left(gpui::px(x)),
                        None => d.right(side),
                    })
                    .size(gpui::px(size))
                    .rounded_full()
                    .bg(c(p.msg_service_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(icon(Icon::FastShare, p.msg_service_fg, window))
                    .on_click({
                        let view = view.clone();
                        let (id, live) = (item.id, pane.live);
                        move |_, window, cx| {
                            if live {
                                let _ = view.update(cx, |this, cx| this.fast_share(id, window, cx));
                            }
                        }
                    })
            });
        let go_to = original.filter(|_| acts).map(|(peer, msg_id)| {
            let size = lg(FAST_SHARE_SIZE);
            let skip = ((bubble_h - size) / 2.).clamp(0., lg(FAST_SHARE_BOTTOM));
            let side = gpui::px(-(size + lg(FAST_SHARE_LEFT)));
            let view = view.clone();
            let live = pane.live;
            div()
                .id(SharedString::from(format!("go-to-original-{}", item.id)))
                .opacity(action_opacity)
                .absolute()
                .bottom(gpui::px(round_lift + skip))
                .when(right_side, |d| d.left(side))
                .when(!right_side, |d| match action_left {
                    Some(x) => d.left(gpui::px(x)),
                    None => d.right(side),
                })
                .size(gpui::px(size))
                .rounded_full()
                .bg(c(p.msg_service_bg))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(icon(Icon::GoToOriginal, p.msg_service_fg, window))
                .on_click(move |_, window, cx| {
                    if live {
                        let _ = view.update(cx, |this, cx| {
                            this.go_to_original(peer, Some(msg_id), window, cx);
                        });
                    }
                })
        });
        // "Click to copy" beside the bubble, at the hovered line of one-line code.
        let code_pill = pane
            .live
            .then(|| {
                let text_top = pad_y
                    + reply_h
                    + text_font.height
                        * (name_line as u8 + fwd_lines.len() as u8 + media_line.is_some() as u8)
                            as f32;
                let gap = lg(FAST_SHARE_LEFT)
                    + if original.is_some() || post.is_some() {
                        lg(FAST_SHARE_SIZE) + lg(FAST_SHARE_LEFT)
                    } else {
                        0.
                    };
                // Where the bubble stands in the chat (the row's padding, the
                // userpic column, the right side for outgoing).
                let bubble_w = inner + 2. * pad_x;
                let bubble_left = if right_side {
                    chat_width - lg(MSG_SIDE) - bubble_w
                } else {
                    lg(MSG_SIDE) + if with_userpic { lg(MSG_PHOTO_SKIP) } else { 0. }
                };
                self.code_hint_pill(
                    text_key,
                    text_top,
                    (bubble_left, bubble_w, chat_width),
                    gap,
                    right_side,
                    window,
                )
            })
            .flatten();
        let menu_view = view.clone();
        let live = pane.live;
        // The reaction button at the bubble's corner (`reactionButtonParameters`).
        // `Gif::reactionButtonCenterOverride`: a round's button stands left of
        // its info (`3 * msgDateImgPadding.x` before the info's text), at the
        // round's bottom.
        let round_corner = is_round.then(|| {
            let right = round_info_right.unwrap_or(media_sticker_w);
            (right - info_w - 4. * lg(media::DATE_IMG_PADDING.0), media_h)
        });
        let corner = self.render_corner(
            pane.peer.filter(|_| touch),
            item.id,
            (inner + 2. * pad_x, bubble_h),
            right_side,
            original.is_some() || post.is_some(),
            round_corner,
            view,
        );
        let (move_view, leave_view) = (view.clone(), view.clone());
        let corner_peer = pane.peer;
        let msg_id = item.id;
        let bubble = div()
            .id(SharedString::from(format!(
                "bubble-{}-{}-{}",
                text_key.0.id, item.id, live as u8
            )))
            .relative()
            .flex_none()
            .pt(gpui::px(top_added))
            .child(bubble)
            .children(tail)
            .children(side_panel)
            .children(go_to)
            .children(share)
            .children(right_comments_button)
            .children(round_transcribe)
            .children(code_pill)
            .children(corner)
            .when(live, |d| {
                d.child(self.select.track(row_id, selection::Part::Bubble))
            })
            .when(touch, |d| {
                d.on_mouse_move(move |_, _, cx| {
                    if let Some(peer) = corner_peer {
                        let _ = move_view.update(cx, |this, _| this.corner_moved(peer, msg_id));
                    }
                })
                .on_hover(move |over, _, cx| {
                    if !*over && let Some(peer) = corner_peer {
                        let _ = leave_view.update(cx, |this, cx| {
                            this.corner_left(peer, msg_id);
                            cx.notify();
                        });
                    }
                })
            })
            // The message's menu (over the text the text answers it, with links).
            .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                if live {
                    let _ = menu_view.update(cx, |this, cx| {
                        this.open_message_menu(text_key, None, None, e.position);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            });
        // The jumped-to message's highlight (`paintHighlight`): the row, from
        // `min(marginTop, marginBottom)` above the bubble to as much below it.
        let top_margin = if prev_attached {
            MSG_MARGIN_TOP_ATTACHED
        } else {
            MSG_MARGIN_TOP
        };
        let highlight = pane
            .highlight
            .filter(|(id, _)| *id == item.id)
            .map(|(_, opacity)| {
                let fill = lg(top_margin).min(lg(MSG_MARGIN_BOTTOM));
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(gpui::px(lg(top_margin) - fill))
                    .bottom_0()
                    .bg(c(p.msg_select_overlay))
                    .opacity(opacity)
            });

        // The selection's round check at the bubble's bottom, and the place our
        // messages make for it.
        let under = lg(MSG_MARGIN_BOTTOM)
            + outside_reactions
                .as_ref()
                .map_or(0., |(_, l)| lg(reactions::MEDIA_IN_BUBBLE_SKIP) + l.height);
        let check = pane
            .live
            .then(|| self.render_selection_check(item, chat_width, under, window))
            .flatten();
        let check_shift = if pane.live && right_side {
            self.selection_shift(item)
        } else {
            0.
        };
        // `!embedReactionsInBubble`: the reactions under the bubble, at its
        // left, `mediaInBubbleSkip` below it.
        let bubble = match outside_reactions {
            Some((r, layout)) => div()
                .flex_none()
                .flex()
                .flex_col()
                .when(right_side, |d| d.items_end())
                .child(bubble)
                .child(
                    div()
                        .w(gpui::px(inner + 2. * pad_x))
                        .pt(gpui::px(lg(reactions::MEDIA_IN_BUBBLE_SKIP)))
                        .child(self.render_reactions(
                            pane.peer,
                            item.id,
                            r,
                            reactions_fx,
                            &layout,
                            item.out,
                            false,
                            touch,
                            view,
                        )),
                ),
            None => div().flex_none().child(bubble),
        };
        // `ReplyKeyboard`: a bot's inline buttons under the bubble.
        let bubble = match item.markup.as_deref() {
            Some(tdr_data::describe::Markup::Inline(rows)) if !rows.is_empty() => div()
                .flex_none()
                .flex()
                .flex_col()
                .when(right_side, |d| d.items_end())
                .child(bubble)
                .child(self.render_inline_keyboard(
                    (pane.peer, item.id),
                    rows,
                    bubble_w,
                    // The group's side is small when attached to the next.
                    (next_attached && !right_side, next_attached && right_side),
                    pane.live,
                    window,
                    view,
                )),
            _ => bubble,
        };
        let live_userpics = pane.live || self.flight_text_at.borrow().is_some();
        let userpic_place = (with_userpic && pane.live).then(|| {
            let slots = self.userpic_slots.clone();
            let author = item.author.clone();
            let top = lg(top_margin);
            canvas(
                move |bounds, _, _| {
                    slots.borrow_mut().push(userpics::UserpicSlot {
                        author,
                        left: f32::from(bounds.left()) + lg(MSG_SIDE),
                        top: f32::from(bounds.top()) + top,
                        bottom: f32::from(bounds.bottom()) - lg(MSG_MARGIN_BOTTOM),
                        attached: (prev_attached, next_attached),
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let avatar_slot = with_userpic.then(|| {
            let author = &item.author;
            div()
                .flex_none()
                .w(px(MSG_PHOTO_SKIP))
                .flex()
                .items_end()
                // The open chat's float over the list (`render_userpics`).
                .when(!next_attached && !live_userpics, |d| {
                    let picture = self.userpic(
                        MSG_PHOTO_SIZE,
                        author.key,
                        author.photo,
                        &author.initials,
                        author.color,
                        false,
                    );
                    let opens = author.key.zip(page);
                    let view = view.clone();
                    d.child(
                        div()
                            .id(SharedString::from(format!("page-photo-{}", item.id)))
                            .child(picture)
                            .when_some(opens, |d, (peer, place)| {
                                d.cursor_pointer().on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.show_page_peer(place, peer, window, cx);
                                    });
                                })
                            }),
                    )
                })
        });
        let row_view = view.clone();
        let row = div()
            .relative()
            .w_full()
            .flex()
            .items_end()
            .pt(px(top_margin))
            .pb(px(MSG_MARGIN_BOTTOM))
            .children(highlight)
            .px(px(MSG_SIDE))
            .when(right_side, |d| d.justify_end())
            // Centered in the messages' column, as the service lines are.
            .when(comments_root, |d| {
                d.justify_center()
                    .max_w(gpui::px(service_column(chat_width)))
            })
            .children(userpic_place)
            .children(avatar_slot)
            .child(
                div()
                    .flex_none()
                    .relative()
                    .left(gpui::px(-check_shift))
                    .child(bubble),
            )
            .children(check)
            .when(live, |d| {
                d.child(self.select.track(row_id, selection::Part::Row))
            });
        if !hover_row {
            return row.into_any_element();
        }
        div()
            .id(SharedString::from(format!(
                "row-{}-{}",
                media_key.0.id, media_key.1
            )))
            .w_full()
            .on_hover(move |over, _, cx| {
                let _ = row_view.update(cx, |this, cx| {
                    let hovered = &mut this.media_ui.hovered;
                    if *over {
                        *hovered = Some(media_key);
                    } else if *hovered == Some(media_key) {
                        *hovered = None;
                    }
                    cx.notify();
                });
            })
            .child(row)
            .into_any_element()
    }

    /// A chat list row's last message (`MessageView::paint`): the sender, the
    /// media's mini pictures, then the media kind (or a service text) in the
    /// accent color and the text, cut on one line.
    pub(super) fn render_last_line(
        &self,
        last: &crate::bridge::LastLine,
        text_fg: tdr_theme::Color,
        service_fg: tdr_theme::Color,
        window: &Window,
    ) -> gpui::Div {
        let (full, colored, spoilers, custom, formats) = match &last.accent {
            Some(accent) if last.text.is_empty() => (
                accent.clone(),
                std::iter::once(0..accent.len()).collect(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            Some(accent) => {
                let shift = accent.len() + 1;
                (
                    format!("{accent} {}", last.text),
                    std::iter::once(0..last.accent_colored()).collect(),
                    last.spoilers
                        .iter()
                        .map(|r| r.start + shift..r.end + shift)
                        .collect(),
                    last.custom
                        .iter()
                        .map(|(r, id)| (r.start + shift..r.end + shift, *id))
                        .collect(),
                    last.formats
                        .iter()
                        .map(|(r, f)| (r.start + shift..r.end + shift, *f))
                        .collect(),
                )
            }
            None => (
                last.text.clone(),
                Vec::new(),
                last.spoilers.clone(),
                last.custom.clone(),
                last.formats.clone(),
            ),
        };
        let shift = full.len() - last.text.len();
        // `_hasPlainLinkAtBegin`: the first colored range is the first of the
        // entities (a found word may be further in the line).
        let colored_first = last.accent.is_some() || !last.marks.is_empty();
        let colored: Vec<_> = Iterator::chain(
            colored.into_iter(),
            last.marks.iter().map(|r| r.start + shift..r.end + shift),
        )
        .collect();
        let with_images = !last.images.is_empty();
        let images = with_images.then(|| {
            div()
                .flex_none()
                .flex()
                .gap(px(media::MINI_PREVIEW_SKIP))
                .pt(px(media::MINI_PREVIEW_TOP))
                // After the sender `dialogsMiniPreviewSkip + Right` (unless
                // the forward arrow is there), after the pictures `Skip + Right`.
                .when(last.prefix.is_some() && !last.forwarded, |d| {
                    d.ml(px(media::MINI_PREVIEW_SKIP + media::MINI_PREVIEW_RIGHT))
                })
                .mr(px(media::MINI_PREVIEW_SKIP + media::MINI_PREVIEW_RIGHT))
                .children(
                    last.images
                        .iter()
                        .map(|image| self.preview_mini(image, window)),
                )
        });
        // `dialogsMiniForward`: the arrow, in the link color before a colored
        // start (`_hasPlainLinkAtBegin`), `skipText` / `skipMedia` after it.
        let forward = last.forwarded.then(|| {
            let color = if colored_first && !with_images {
                service_fg
            } else {
                text_fg
            };
            div()
                .flex_none()
                .pt(px(1.))
                .mr(px(if with_images { 2. } else { 1. }))
                .child(icon(Icon::MiniForward, color, window))
        });
        // `dialogsMiniAudioIcon` / `dialogsMiniFileIcon` before the name
        // (`IconEmoji` with `margins(0, 1, 3, 0)`), and the unplayed voice
        // message's dot (`dialogsUnreadMediaDotEmoji`: 6 px, `margins(1, 7, 2, 0)`).
        let type_icon = last.type_icon.map(|kind| {
            let kind = match kind {
                crate::bridge::TypeIcon::Audio => Icon::MiniAudio,
                crate::bridge::TypeIcon::File => Icon::MiniFile,
                crate::bridge::TypeIcon::Invoice => Icon::MiniInvoice,
                crate::bridge::TypeIcon::Poll => Icon::MiniPoll,
                crate::bridge::TypeIcon::Gift => Icon::MiniGift,
            };
            div()
                .flex_none()
                .pt(px(1.))
                .mr(px(3.))
                .child(icon(kind, service_fg, window))
        });
        let dot = last.unread_dot.then(|| {
            div()
                .flex_none()
                .ml(px(1.))
                .mt(px(7.))
                // `padding.right` and the space after the emoji.
                .mr(gpui::px(
                    lg(2.) + text_width(window, " ", FONT_SIZE, FontWeight::NORMAL),
                ))
                .size(px(6.))
                .rounded_full()
                .bg(c(service_fg))
        });
        div()
            .flex()
            .children(last.prefix.as_ref().map(|name| {
                // A short first name: plain text (one_line needs a sized parent),
                // unless it has emoji, which are images.
                let text = if with_images && !last.forwarded {
                    format!("{name}:")
                } else {
                    format!("{name}:\u{a0}")
                };
                let prefix = div().flex_none().text_color(c(service_fg));
                if crate::emoji::find_all(&text).is_empty() {
                    prefix.child(text)
                } else {
                    let w = text_width_emoji(window, &text, FONT_SIZE, FontWeight::NORMAL);
                    prefix.w(gpui::px(w.ceil() + 1.)).child(one_line(text))
                }
            }))
            .children(forward)
            .children(images)
            .children(type_icon)
            .children(dot)
            .child(
                div().flex_1().min_w(px(0.)).text_color(c(text_fg)).child(
                    one_line(full)
                        .colored(colored, service_fg)
                        .spoilers(spoilers, text_fg)
                        .custom_emoji(custom)
                        .formatted(formats),
                ),
            )
    }

    /// "Reply" in a message's menu: the field replies to it, the bar over the field
    /// says to whom (`HistoryWidget::replyToMessage`).
    fn start_reply(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.messages.iter().find(|m| m.id == msg_id) else {
            return;
        };
        let name = match &item.sender {
            Some((name, _)) => name.clone(),
            None if item.out => self
                .accounts
                .read(cx)
                .active()
                .and_then(|s| s.me.as_ref().map(|m| m.name.clone()))
                .unwrap_or_default(),
            None => self
                .chat_item(peer)
                .map(|c| c.name.clone())
                .unwrap_or_default(),
        };
        let mut own = self.own_text(item);
        if own.text.is_empty() {
            own.text = item.service.clone().unwrap_or_default();
        }
        let text = FieldLine::of(&own, peer);
        self.reply_to.insert(
            peer,
            ReplyDraft {
                msg_id,
                name,
                text,
                quote: None,
            },
        );
        self.forwarding.remove(&peer);
        self.end_editing(cx);
        self.clear_messages_selection(window, cx);
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    /// A bar over the field (`HistoryWidget::drawField`): its icon, a line in the
    /// active color (its start in the regular weight), a line of the message and
    /// the cancel cross.
    #[allow(clippy::too_many_arguments)]
    fn field_bar(
        &self,
        glyph: Icon,
        (prefix, title): (Option<&'static str>, String),
        line: FieldLine,
        window: &Window,
        cx: &mut Context<Self>,
        on_cancel: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Div {
        let p = self.palette();
        let font = scale::font(FONT_SIZE);
        let close = self
            .icon_button(
                "reply-cancel",
                Icon::BoxButtonClose,
                (REPLY_BAR_HEIGHT, REPLY_BAR_HEIGHT),
                None,
                ((4., 4.), 40.),
                (p.history_reply_cancel_fg, p.history_reply_cancel_fg_over),
                window,
                cx,
                move |this, _, cx| {
                    on_cancel(this, cx);
                    cx.stop_propagation();
                    cx.notify();
                },
            )
            .absolute()
            .right_0()
            .top_0();
        let service = p.history_compose_area_fg_service;
        let left = REPLY_BAR_SKIP
            + if line.image.is_some() {
                REPLY_BAR_PREVIEW + REPLY_BAR_PREVIEW_SKIP
            } else {
                0.
            };
        let image = line.image.as_ref().map(|image| {
            div()
                .absolute()
                .left(px(REPLY_BAR_SKIP))
                .top(px((REPLY_BAR_HEIGHT - REPLY_BAR_PREVIEW) / 2.))
                .size(px(REPLY_BAR_PREVIEW))
                .child(self.reply_preview(image, window))
        });
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(REPLY_BAR_HEIGHT))
            .bg(c(p.history_reply_bg))
            .child(
                div()
                    .absolute()
                    .left(px(REPLY_BAR_ICON.0))
                    .top(px(REPLY_BAR_ICON.1))
                    .child(icon(glyph, p.history_reply_icon_fg, window)),
            )
            .children(image)
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .right(px(REPLY_BAR_HEIGHT))
                    .top(px(REPLY_BAR_TEXT_TOP))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(font.line_height())
                            .flex()
                            .text_color(c(p.window_active_text_fg))
                            .children(prefix.map(|t| div().flex_none().child(t)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(one_line(title)),
                            ),
                    )
                    .child(
                        div()
                            .h(font.line_height())
                            .text_color(c(p.history_compose_area_fg))
                            .child(one_line(line.text).colored_start(line.service, service)),
                    ),
            )
            .child(close)
    }

    /// A post's comments button (`Message::paintCommentsButton`): a faint line over
    /// it, the bubble icon, "N comments" / "Leave a comment" in semibold and the
    /// arrow at the right. Opening the comments is not done yet (a stub).
    fn render_comments_button(
        &self,
        id: i32,
        text: String,
        repliers: &[crate::bridge::Author],
        bubble_bg: tdr_theme::Color,
        width: f32,
        window: &Window,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let fg = p.msg_file_thumb_link_in_fg;
        let font = scale::font(FONT_SIZE);
        let height = lg(COMMENTS_HEIGHT);
        div()
            .id(SharedString::from(format!("comments-{id}")))
            .absolute()
            .left_0()
            .bottom_0()
            .w(gpui::px(width))
            .h(gpui::px(height))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(gpui::px(lg(1.)))
                    .bg(c(p.msg_in_date_fg))
                    .opacity(0.3),
            )
            .child(
                div()
                    .absolute()
                    .left(px(COMMENTS_SKIP_LEFT))
                    .right(px(COMMENTS_SKIP_RIGHT))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(if repliers.is_empty() {
                        icon(Icon::HistoryComments, fg, window).into_any_element()
                    } else {
                        self.render_commenters(repliers, bubble_bg)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .pl(px(COMMENTS_SKIP_TEXT))
                            .text_size(font.size)
                            .line_height(font.line_height())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(fg))
                            .child(one_line(text)),
                    )
                    .child(icon(Icon::HistoryCommentsOpen, fg, window)),
            )
    }

    /// An overlay scrollbar (`historyScroll` in the chat, the default `ScrollArea` style
    /// in the chat list): shown while scrolling and on hover.
    fn render_scrollbar(
        &self,
        area: Area,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let p = self.palette();
        let (viewport, max, offset) = self.scroll_metrics(area);
        if max <= 1. || viewport <= 0. {
            return None;
        }
        let bar_state = self.bar(area);
        let opacity = bar_state.opacity.value();
        let (bg, bg_over, bar_bg, bar_bg_over) = match area {
            Area::History => (
                p.history_scroll_bg,
                p.history_scroll_bg_over,
                p.history_scroll_bar_bg,
                p.history_scroll_bar_bg_over,
            ),
            Area::Dialogs
            | Area::Settings
            | Area::Emoji
            | Area::Status
            | Area::Search
            | Area::Share
            | Area::Info => (
                p.scroll_bg,
                p.scroll_bg_over,
                p.scroll_bar_bg,
                p.scroll_bar_bg_over,
            ),
        };
        let track_color = mix(c(bg), c(bg_over), bar_state.over_fade.value(), opacity);
        let bar_color = mix(
            c(bar_bg),
            c(bar_bg_over),
            bar_state.bar_fade.value(),
            opacity,
        );
        // Each style size converted on its own, as tdesktop does: at 125 % the chat
        // list's bar is 12 - 2 * 4 = 4 px wide, not (10 - 6) * 1.25 = 5.
        let (width, round) = area.bar_style();
        let delta = lg(SCROLL_DELTA);
        let track = viewport - 2. * delta;
        let bar = (track * viewport / (viewport + max)).max(lg(SCROLL_MIN_BAR));
        let bar_top = delta + (track - bar) * (offset / max);
        let id = match area {
            Area::History => "history-scroll",
            Area::Dialogs => "dialogs-scroll",
            Area::Settings => "settings-scrollbar",
            Area::Emoji => "emoji-scrollbar",
            Area::Status => "status-scrollbar",
            Area::Search => "search-scrollbar",
            Area::Share => "share-scrollbar",
            Area::Info => "info-scrollbar",
        };
        Some(
            div()
                .id(id)
                .absolute()
                .top_0()
                .right_0()
                .w(px(width))
                .h_full()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.bar_mut(area).set_over(*hovered);
                    let delay = this.bar(area).hide_in;
                    Self::wake_after(delay, cx);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                        if matches!(area, Area::Search | Area::Share) {
                            // The field keeps the focus, else the search closes.
                            window.prevent_default();
                        }
                        let (_, bar, bar_top) = this.bar_geometry(area);
                        let local = f32::from(e.position.y) - this.area_top(area);
                        // On the thumb: hold it there; on the track: by its middle.
                        let grab = if (bar_top..=bar_top + bar).contains(&local) {
                            local - bar_top
                        } else {
                            bar / 2.
                        };
                        this.bar_mut(area).drag = Some(ScrollDrag {
                            grab,
                            mouse_y: e.position.y,
                            applied_max: -1.,
                        });
                        this.bar_mut(area).hide_at = None;
                        this.apply_scrollbar_drag(area);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .when(opacity > 0., |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(gpui::px(delta))
                            .left(gpui::px(delta))
                            .w(gpui::px(lg(width) - 2. * delta))
                            .h(gpui::px(track))
                            .rounded(px(round))
                            .bg(track_color),
                    )
                    .child(
                        div()
                            .id(match area {
                                Area::History => "history-scroll-bar",
                                Area::Dialogs => "dialogs-scroll-bar",
                                Area::Settings => "settings-scroll-bar",
                                Area::Emoji => "emoji-scroll-bar",
                                Area::Status => "status-scroll-bar",
                                Area::Search => "search-scroll-bar",
                                Area::Share => "share-scroll-bar",
                                Area::Info => "info-scroll-bar",
                            })
                            .absolute()
                            .top(gpui::px(bar_top))
                            .left(gpui::px(delta))
                            .w(gpui::px(lg(width) - 2. * delta))
                            .h(gpui::px(bar))
                            .rounded(px(round))
                            .bg(bar_color)
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                this.bar_mut(area).over_bar = *hovered;
                                cx.notify();
                            })),
                    )
                }),
        )
    }

    /// The open chat's column during a slide (`Window::SlideAnimation`, without fade):
    /// the arriving chat comes from the right edge over the other one, which moves
    /// `slideShift` to the left and darkens (`slideFadeOutBg`), a shadow at the
    /// arriving chat's edge; going back plays it in reverse.
    fn with_slide(
        &mut self,
        live: gpui::Div,
        border: Rgba,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(slide) = &self.slide else {
            return live;
        };
        let t = (slide.start.elapsed().as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.);
        let forward = slide.forward;
        // Back animates from 1 to 0 with the same curve.
        let progress = if forward {
            ease_out_circ(t)
        } else {
            1. - ease_out_circ(t)
        };
        let peer = slide.pane.peer;
        let still_back = if forward {
            self.back_stack.len() > 1
        } else {
            true
        };
        let p = self.palette();
        let Some(other_chat) = self.chat_item(peer).cloned() else {
            return live;
        };
        let header = self.render_header(&other_chat, border, still_back, window, cx);
        let view = cx.entity();
        let weak = view.downgrade();
        let state = slide.pane.state.clone();
        let messages = list(state, move |i, window, cx| {
            view.read(cx).render_slide_message(i, window, &weak)
        })
        .size_full()
        .pb(px(LIST_PADDING));
        let day = self
            .chat_background(TOP_BAR_HEIGHT, window, cx)
            .or_else(|| self.day_background(TOP_BAR_HEIGHT, window, cx));
        let feed = self
            .with_chat_background(div(), day)
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_h(px(0.))
            .child(messages);
        // The other chat's field, as it was (no caret, no typing).
        let composer = div()
            .flex_none()
            .min_h(px(46.))
            .flex()
            .items_center()
            .pl(px(chrome::COMPOSE_BUTTON_WIDTH))
            .bg(c(p.history_compose_area_bg))
            .border_t_1()
            .border_color(border)
            .text_color(c(p.history_compose_area_fg))
            .child(
                div().text_color(c(p.placeholder_fg)).child(
                    self.draft_of(peer)
                        .unwrap_or_else(|| "Write a message…".into()),
                ),
            );
        let still = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(p.window_bg))
            .child(header)
            .child(feed)
            .child(composer);
        let live = live.size_full();
        let (under, over) = if forward {
            (still.into_any_element(), live.into_any_element())
        } else {
            (live.into_any_element(), still.into_any_element())
        };
        let width = self.chat_width(window);
        let coord_over = width * (1. - progress);
        let coord_under = -lg(SLIDE_SHIFT) * progress;
        window.request_animation_frame();
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_under))
                    .w(gpui::px(width))
                    .h_full()
                    .child(under),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(gpui::px(coord_over))
                    .h_full()
                    .bg(c(p.slide_fade_out_bg))
                    .opacity(progress),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(coord_over))
                    .w(gpui::px(width))
                    .h_full()
                    .child(over),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(gpui::px(
                        coord_over - crate::icons::icon_width(Icon::SlideShadow, window),
                    ))
                    .h_full()
                    .opacity(progress)
                    .child(crate::icons::stretched(
                        Icon::SlideShadow,
                        p.slide_fade_out_shadow_fg,
                        window,
                    )),
            )
    }

    /// The counter over a corner button (`HistoryDownButton::setUnreadCount`,
    /// `ComputeUnreadBadgeText` with four digits).
    fn jump_badge(&self, count: i32, window: &Window) -> gpui::Div {
        let p = self.palette();
        let count = count.to_string();
        let text = if count.len() > 5 {
            format!("..{}", &count[count.len() - 4..])
        } else {
            count
        };
        let font = scale::font(FONT_SIZE);
        let w = (text_width(window, &text, FONT_SIZE, FontWeight::SEMIBOLD).ceil()
            + 2. * lg(UNREAD_PADDING))
        .max(lg(TO_DOWN_BADGE_SIZE));
        div()
            .absolute()
            .top_0()
            .left(gpui::px(((lg(TO_DOWN_WIDTH) - w) / 2.).floor()))
            .w(gpui::px(w))
            .h(px(TO_DOWN_BADGE_SIZE))
            .rounded(px(TO_DOWN_BADGE_SIZE / 2.))
            .bg(c(p.dialogs_unread_bg))
            .text_color(c(p.dialogs_unread_fg))
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(text)
    }

    /// `CornerButtons::_reactions` (`historyUnreadReactions`): over the
    /// "down" button while the chat has messages with reactions we have not
    /// seen, sliding in from the right; a click shows the oldest of them.
    fn render_unread_reactions_button(
        &mut self,
        down_shown: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let peer = self.selected?;
        let count = self.chat_item(peer).map_or(0, |d| d.unread_reactions);
        let first = self
            .unread_reactions
            .get(&peer)
            .and_then(|ids| ids.first().copied());
        // `cornerButtonsUnreadMayBeShown`: not while the record bar's lock is up.
        let show = self.thread.is_none() && count > 0 && first.is_some() && !self.record.active();
        self.reactions_button_shown.set(if show { 1. } else { 0. });
        let shown = self.reactions_button_shown.value();
        if shown <= 0. {
            return None;
        }
        let first = first.or(self.reactions_button_last)?;
        self.reactions_button_last = Some(first);
        let right = lg(TO_DOWN_RIGHT) * shown - lg(TO_DOWN_WIDTH) * (1. - shown);
        let bottom =
            lg(TO_DOWN_BOTTOM) + (lg(TO_DOWN_HEIGHT) + lg(UNREAD_THINGS_SKIP)) * down_shown;
        Some(
            self.render_jump_button(
                "history-unread-reactions",
                Icon::HistoryUnreadReaction,
                0.,
                window,
                cx,
            )
            .children((count > 0).then(|| self.jump_badge(count, window)))
            .right(gpui::px(right))
            .bottom(gpui::px(bottom))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_message(peer, first, window, cx);
                cx.notify();
            })),
        )
    }

    /// The round "scroll down" button of the chat (`historyToDown`), or the chat list's
    /// "scroll to top" one (`dialogsToUp`: the same with the arrow flipped, 1 px lower).
    fn render_jump_button(
        &self,
        id: &'static str,
        arrow: Icon,
        arrow_shift: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let p = self.palette();
        let hovered = self.jump_hovered == Some(id);
        let (bg, fg) = if hovered {
            (p.history_to_down_bg_over, p.history_to_down_fg_over)
        } else {
            (p.history_to_down_bg, p.history_to_down_fg)
        };
        let layer =
            |top: f32, element: gpui::Div| div().absolute().top(px(top)).left_0().child(element);
        div()
            .id(id)
            .absolute()
            .right(px(TO_DOWN_RIGHT))
            .w(px(TO_DOWN_WIDTH))
            .h(px(TO_DOWN_HEIGHT))
            // Clicks stay on the button; the wheel still scrolls the list under it.
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.jump_hovered = Some(id);
                } else if this.jump_hovered == Some(id) {
                    this.jump_hovered = None;
                }
                cx.notify();
            }))
            .child(layer(
                TO_DOWN_ICON_TOP,
                icon(Icon::DownShadow, p.history_to_down_shadow, window),
            ))
            .child(layer(TO_DOWN_ICON_TOP, icon(Icon::DownCircle, bg, window)))
            .child(layer(
                TO_DOWN_ICON_TOP + arrow_shift,
                icon(arrow, fg, window),
            ))
    }

    /// The list's top in window coordinates.
    fn area_top(&self, area: Area) -> f32 {
        if let Some(polls) = self.polls_of(area) {
            return f32::from(polls.list.viewport_bounds().origin.y);
        }
        match area {
            Area::History => f32::from(self.messages_state.viewport_bounds().origin.y),
            Area::Dialogs => f32::from(self.dialogs_scroll.bounds().origin.y),
            Area::Settings => f32::from(self.layers.settings_scroll.bounds().origin.y),
            Area::Emoji => f32::from(self.panel_scroll().bounds().origin.y),
            Area::Status => f32::from(self.status.scroll.bounds().origin.y),
            Area::Search => f32::from(self.search_scroll().bounds().origin.y),
            Area::Info => f32::from(self.info.side_scroll().bounds().origin.y),
            Area::Share => f32::from(match &self.share_box {
                Some(b) => b.scroll.0.borrow().base_handle.bounds().origin.y,
                None => self.layers.community_scroll.bounds().origin.y,
            }),
        }
    }

    /// The scrollbar's track height, thumb height and thumb top (in the list).
    fn bar_geometry(&self, area: Area) -> (f32, f32, f32) {
        let (viewport, max, offset) = self.scroll_metrics(area);
        let delta = lg(SCROLL_DELTA);
        let track = viewport - 2. * delta;
        let bar = (track * viewport / (viewport + max)).max(lg(SCROLL_MIN_BAR));
        let top = delta + (track - bar) * if max > 0. { offset / max } else { 0. };
        (track, bar, top)
    }

    fn drag_scrollbar(&mut self, area: Area, mouse_y: Pixels, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.bar_mut(area).drag else {
            return;
        };
        drag.mouse_y = mouse_y;
        self.apply_scrollbar_drag(area);
        cx.notify();
    }

    /// Puts the grabbed point of the thumb under the mouse. Near the top of the chat
    /// older messages load (also while the mouse stands still: the next frames apply
    /// the position again as the list grows).
    fn apply_scrollbar_drag(&mut self, area: Area) {
        let Some((grab, mouse_y)) = self.bar(area).drag.as_ref().map(|d| (d.grab, d.mouse_y))
        else {
            return;
        };
        let (_, max, _) = self.scroll_metrics(area);
        let (track, bar, _) = self.bar_geometry(area);
        let local = f32::from(mouse_y) - self.area_top(area);
        let movable = (track - bar).max(1.);
        let share = ((local - grab - lg(SCROLL_DELTA)) / movable).clamp(0., 1.);
        let target = share * max;
        self.set_scroll(area, target);
        if let Some(drag) = &mut self.bar_mut(area).drag {
            drag.applied_max = max;
        }
        if area == Area::History {
            self.stick_to_bottom = target >= max - 1.;
            if self.messages_state.logical_scroll_top().item_ix <= LOAD_OLDER_THRESHOLD {
                self.load_older();
            }
        }
        self.bar_mut(area).last_scroll = Some(Instant::now());
    }

    fn end_drag(&mut self, area: Area, cx: &mut Context<Self>) {
        if self.bar_mut(area).drag.take().is_some() {
            let bar = self.bar_mut(area);
            if !bar.over {
                bar.hide_at = Some(Instant::now() + bar.hide_in);
                let delay = bar.hide_in;
                Self::wake_after(delay, cx);
            }
            cx.notify();
        }
    }

    fn render_header(
        &self,
        chat: &DialogItem,
        border: Rgba,
        back: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let thread_header = self.thread_header();
        // Saved Messages from a chat stand under its name.
        let saved = self.saved_from();
        let info_peer = saved.unwrap_or(chat.peer);
        let named =
            (saved.filter(|_| self.saved_title().is_none())).and_then(|p| self.chat_item(p));
        let status = match (&thread_header, chat.lastseen) {
            (Some((_, status)), _) => status.clone(),
            (None, Some(lastseen)) => present::lastseen_text(lastseen, chrono::Local::now()),
            (None, None) => self
                .members
                .get(&chat.peer)
                .cloned()
                .unwrap_or_else(|| chat.status.clone()),
        };
        let action = {
            let root = self.thread.as_ref().map_or(0, |t| t.root.unwrap_or(-1));
            let person = chat.peer.kind == tdr_data::tdr_storage::PeerKind::User;
            self.render_send_action(chat.peer, root, !person, p.window_active_text_fg, window)
        };
        let status_fg = if status == "online" {
            p.window_active_text_fg
        } else {
            p.window_sub_text_fg
        };
        // The back arrow (`TopBarWidget::_back`) when there is a chat to go back to,
        // and always in one column, with the other chats' unread count over it.
        let back = back || self.one_column();
        let unread = self
            .one_column()
            .then(|| self.others_unread_badge(chat, cx))
            .flatten();
        let back_button = back.then(|| {
            self.bar_back("chat-back", unread, window, cx, |this, window, cx| {
                this.header_back(window, cx);
            })
        });
        // The selection's buttons come from above and push the rest down
        // (`TopBarWidget::toggleSelectedControls`).
        let shown = self.selection_bar_shown();
        let selection = self.render_selection_bar(self.chat_width(window), window, cx);
        let contents = div()
            .relative()
            .top(gpui::px(shown * lg(TOP_BAR_HEIGHT)))
            .size_full()
            .flex()
            .children(back_button)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .pl(px(if back { 0. } else { 16. }))
                    .pr(px(16.))
                    // `TopBarWidget::mousePressEvent`: the chat's info.
                    .id("chat-header-info")
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.header_clicked(info_peer, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.window_bold_fg))
                            .child(match &thread_header {
                                Some((title, _)) if named.is_none() => {
                                    one_line(title.clone()).into_any_element()
                                }
                                _ => self.name_with_verification(
                                    {
                                        let chat = named.unwrap_or(chat);
                                        (&chat.name, chat.badge, chat.verification)
                                    },
                                    false,
                                    CHAT_TYPE_SKIP,
                                    window,
                                ),
                            }),
                    )
                    .map(|d| match action {
                        Some(action) => d.child(action),
                        None if status.is_empty() => d,
                        None => d.child(div().text_color(c(status_fg)).child(one_line(status))),
                    }),
            )
            .child(self.render_top_bar_buttons(chat, window, cx));
        div()
            .relative()
            .h(px(TOP_BAR_HEIGHT))
            .flex_none()
            .overflow_hidden()
            .bg(c(p.window_bg))
            .border_b_1()
            .border_color(border)
            .when(shown < 1., |d| d.child(contents))
            .children(selection)
    }
}

/// A userpic with a sign in place of a photo.
fn sign_userpic(
    size: f32,
    sign: Icon,
    fg: Color,
    (top, bottom): (Color, Color),
    window: &Window,
) -> AnyElement {
    /// `defaultDialogRow.photoSize`: the icon is drawn for it.
    const FULL: f32 = 46.;
    let (w, h) = crate::icons::style_size(sign);
    let k = size / FULL;
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(c(top), 0.),
            gpui::linear_color_stop(c(bottom), 1.),
        ))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(gpui::px(lg(w * k)))
                .h(gpui::px(lg(h * k)))
                .child(crate::icons::fitted(sign, fg, window)),
        )
        .into_any_element()
}

impl MainView {
    /// A service message's pill, no wider than `most`: each name in it opens its
    /// owner (`PeerClickHandler`).
    fn service_text(
        &self,
        item: &MessageItem,
        text: &str,
        most: f32,
        live: bool,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> gpui::Div {
        use info::words::{self, Lines, Run};
        let p = self.palette();
        let mut runs = Vec::new();
        let mut from = 0;
        for (range, peer) in item.service_names.iter().filter(|_| live) {
            let (Some(before), Some(name)) = (text.get(from..range.start), text.get(range.clone()))
            else {
                continue;
            };
            let (view, peer) = (view.clone(), *peer);
            runs.push(Run::new(before).bold());
            runs.push(
                Run::new(name)
                    .bold()
                    .link(c(p.msg_service_fg), move |window, cx| {
                        let _ = view.update(cx, |this, cx| this.show_peer(peer, window, cx));
                    }),
            );
            from = range.end;
        }
        let rest = &text[from..];
        // Of a greeting somebody made: what it is a part of.
        let how = "How?";
        match rest
            .strip_suffix(how)
            .filter(|_| crate::bridge::about::is_about(item.id))
        {
            Some(rest) => {
                let view = view.clone();
                runs.push(Run::new(rest).bold());
                runs.push(
                    Run::new(how)
                        .bold()
                        .link(c(p.msg_service_fg), move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.show_premium();
                                cx.notify();
                            });
                        }),
                );
            }
            None => runs.push(Run::new(rest).bold()),
        }
        let natural = words::natural_width(&runs, FONT_SIZE, window);
        let room = (natural + 1.).min(most).ceil();
        let lines = Lines {
            size: FONT_SIZE,
            height: scale::font(FONT_SIZE).height,
            room,
            centered: true,
            similar: false,
        };
        let id = format!("service-{}", item.id);
        service_pill(p, words::text(id, &runs, lines, window), room)
    }
}

/// What is beside or over media without a bubble
/// (`UnwrappedMedia::surroundingInfo`).
struct Surrounding {
    on_top: bool,
    /// How much higher than its media the message is.
    added: f32,
    width: f32,
    height: f32,
    /// The lines of "Forwarded from ...".
    forwarded: Vec<String>,
    reply: Option<reply_box::ReplyLayout>,
}

impl Focusable for MainView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The account shown no more (switched away, logged out): offline.
impl Drop for MainView {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::WindowActive(false));
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `Updates::updateOnline`: online while the window is active.
        let active = window.is_window_active();
        if self.sent_active != Some(active) {
            self.sent_active = Some(active);
            let _ = self.commands.send(Command::WindowActive(active));
        }
        self.custom_locked.set(self.custom_emoji_locked(cx));
        self.step_download_bar(window);
        self.step_info(window, cx);
        self.step_focus(window, cx);
        self.step_chat_switch(window, cx);
        self.step_search(window, cx);
        self.step_stories(window);
        self.step_dissolve(window);
        self.ask_reactions();
        self.reactions_ui.premium = self
            .accounts
            .read(cx)
            .active()
            .and_then(|s| s.me.as_ref())
            .is_some_and(|m| m.premium);
        if crate::profile::off("view") {
            // Performance experiment: an empty frame, every vsync.
            window.request_animation_frame();
            return div()
                .size_full()
                .bg(c(self.palette().window_bg))
                .into_any_element();
        }
        crate::profile::time("MainView::render", || self.render_view(window, cx))
    }
}

impl MainView {
    fn render_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        // The sent text's flight, over the whole window.
        let mut flight_el: Option<AnyElement> = None;
        // Every size below is converted for this scale as tdesktop does.
        if scale::get() != window.scale_factor() {
            scale::set(window.scale_factor());
            self.scale_changed();
        }
        self.update_quote_color(cx);
        // Custom emoji: last frame's replaced images leave the GPU atlas; the next
        // animation frame (or a look at a loading emoji) is a timer, not every
        // vsync.
        crate::repaint::begin();
        self.step_send_actions();
        crate::repaint::set_paused(!window.is_window_active());
        crate::custom_emoji::begin_frame(window);
        crate::emoji::begin_frame(window);
        crate::spoiler::begin_frame(window);
        self.trim_userpics(window);
        crate::video::drop_replaced(window);
        self.record_tick(window, cx);
        self.trim_text_cache();
        crate::vector::begin_frame(window);
        self.flush_media(window);
        self.update_emoji_suggest(window, cx);
        self.update_bot_commands(window, cx);
        self.update_emoji_preview(window);
        // Custom emoji painted in the last frame and not known yet.
        let wanted = crate::custom_emoji::take_wanted();
        if !wanted.is_empty() {
            let _ = self.commands.send(Command::LoadCustomEmoji(wanted));
        }
        if !self.first_list_frame_logged && !self.dialogs.is_empty() {
            self.first_list_frame_logged = true;
            tracing::info!(
                elapsed = ?crate::STARTED.elapsed(),
                chats = self.dialogs.len(),
                "first frame with the chat list"
            );
        }
        self.window_w = f32::from(window.viewport_size().width);
        // The one-column slide: back to the list closes the chat when done; out of
        // one column there is nothing to slide.
        if let Some(slide) = self.column_slide
            && (slide.start.elapsed() >= SLIDE_DURATION || !self.one_column())
        {
            self.column_slide = None;
            if !slide.to_chat && self.selected.is_some() {
                self.close_chat(window, cx);
            }
        }
        self.tick_scroll_anim(window, cx);
        if let Some((peer, msg_id)) = self.text_ui.pending_open.take() {
            self.go_to_original(peer, msg_id, window, cx);
        }
        self.hide_spoilers_on_chat_change();
        #[cfg(windows)]
        crate::tray_menu::DARK.store(self.dark, std::sync::atomic::Ordering::Relaxed);
        if self.tick_code_hint() | self.tick_ripple() | self.tick_reaction_fx() | self.tick_corner()
        {
            window.request_animation_frame();
        }
        self.tick_chrome(window);
        if self
            .text_ui
            .toast
            .as_ref()
            .is_some_and(|t| t.level().is_none())
        {
            self.text_ui.toast = None;
        }
        if self
            .slide
            .as_ref()
            .is_some_and(|s| s.start.elapsed() >= SLIDE_DURATION)
        {
            self.slide = None;
        }
        if self.highlight.is_some() {
            if self.highlight_opacity().is_some() {
                window.request_animation_frame();
            } else {
                self.highlight = None;
                self.highlight_query = None;
            }
        }
        // A jumped-to message goes to the middle once it is laid out
        // (`itemTopForHighlight`).
        if let Some(ix) = self.center_on
            && let Some(item) = self.messages_state.bounds_for_item(ix)
        {
            self.center_on = None;
            let viewport = self.messages_state.viewport_bounds();
            let target = viewport.top() + (viewport.size.height - item.size.height) / 2.;
            let delta = item.top() - target;
            if delta.abs() > gpui::px(1.) {
                self.messages_state.scroll_by(delta);
            }
        }
        // A dragged scrollbar keeps its thumb under the mouse as the list grows.
        for area in [
            Area::History,
            Area::Dialogs,
            Area::Settings,
            Area::Emoji,
            Area::Status,
            Area::Search,
            Area::Share,
            Area::Info,
        ] {
            let (_, max, _) = self.scroll_metrics(area);
            if self
                .bar(area)
                .drag
                .as_ref()
                .is_some_and(|d| (d.applied_max - max).abs() > 0.5)
            {
                self.apply_scrollbar_drag(area);
            }
        }
        let bars_busy = self.history_bar.tick()
            | self.dialogs_bar.tick()
            | self.settings_bar.tick()
            | self.search_bar.tick()
            | self.share_bar.tick()
            | self.info_bar.tick();
        // The floating date: shown while scrolling, hidden a second later, fading.
        let date_on = self
            .history_bar
            .last_scroll
            .is_some_and(|t| t.elapsed() < SCROLL_DATE_HIDE_AFTER);
        self.scroll_date.set(if date_on { 1. } else { 0. });
        if bars_busy
            || self.pin_drag.as_ref().is_some_and(PinDrag::animating)
            || self.scroll_date.animating()
            || self.to_down_shown.animating()
            || self.reactions_button_shown.animating()
            || self.to_up_shown.animating()
        {
            window.request_animation_frame();
        }
        self.row_shifts
            .retain(|_, (_, start)| start.elapsed() < PINNED_SHIFT_DURATION);
        if !self.row_shifts.is_empty() {
            window.request_animation_frame();
        }
        let p = self.palette();
        let border = c(p.shadow_fg);
        let dialogs_width = self.dialogs_width(window);
        let narrow = self.narrow(window);

        let top_bar = self.render_dialogs_header(dialogs_width, narrow, window, cx);

        let appear = skeleton::appear_opacity(self.list_appear);
        if appear < 1. {
            window.request_animation_frame();
        }
        let loading = self.list_loading();
        if !loading && self.list_appear.is_none() {
            self.list_wait = Instant::now();
        }
        let placeholders = loading.then(|| {
            self.skeleton_rows(
                &skeleton::RowShape {
                    height: DIALOG_ROW_HEIGHT,
                    photo: (DIALOG_PADDING_X, DIALOG_PADDING_Y, DIALOG_PHOTO),
                    text_left: DIALOG_NAME_LEFT,
                    name_top: DIALOG_NAME_TOP,
                    text_top: DIALOG_TEXT_TOP,
                },
                dialogs_width,
                f32::from(window.viewport_size().height),
                self.list_wait,
                window,
            )
        });
        let dialogs = div()
            .id("dialogs")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.dialogs_scroll)
            .child(self.render_list_rows(appear, window, cx));

        // "Scroll to top" (`Dialogs::Widget::_scrollToTop`): once the list is scrolled
        // down by half of `historyToDownShownAfter`, and not at its very end; never in
        // the narrow column.
        let (dialogs_viewport, dialogs_max, dialogs_offset) = self.scroll_metrics(Area::Dialogs);
        // More chats when the end of the list is near (tdesktop preloads a few screens).
        if !self.dialogs.is_empty()
            && self.community_open.is_none()
            && dialogs_max - dialogs_offset < 2. * dialogs_viewport
            && self.more_dialogs_requested != self.dialogs.len()
        {
            self.more_dialogs_requested = self.dialogs.len();
            let _ = self.commands.send(Command::LoadMoreDialogs);
        }
        // The dragged pinned chat, over the list.
        let floating_row = self.pin_drag.as_ref().and_then(|drag| {
            let index = self.dialogs.iter().position(|d| d.peer == drag.peer)?;
            let item = self.dialogs[index].clone();
            let (top, _) = self.chat_row_place(item.peer, narrow)?;
            let top = top + drag.shown_yadd() - dialogs_offset;
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top(px(top))
                    .w_full()
                    .child(self.render_dialog(&item, true, window, cx)),
            )
        });
        let show_to_up = !narrow
            && dialogs_offset > TO_DOWN_SHOWN_AFTER / 2.
            && dialogs_offset < dialogs_max - 0.5;
        if narrow {
            // `startScrollUpButtonAnimation`: no animation in the small column.
            self.to_up_shown = Fade::new(0., TO_DOWN_DURATION);
        } else {
            self.to_up_shown.set(if show_to_up { 1. } else { 0. });
        }
        let up_shown = self.to_up_shown.value();
        let to_up = (up_shown > 0.).then(|| {
            // `updateScrollUpPosition`: top = height - (button + margin) * shown.
            let slide = (lg(TO_DOWN_HEIGHT) + lg(TO_UP_BOTTOM)) * up_shown;
            self.render_jump_button("dialogs-to-up", Icon::UpArrow, 1., window, cx)
                .bottom(gpui::px(slide - lg(TO_DOWN_HEIGHT)))
                .on_click(cx.listener(|this, _, _, cx| {
                    // `scrollToDefaultChecked`: not again while it runs.
                    if this.scroll_anim.is_none() {
                        this.start_scroll_anim(Area::Dialogs, 0.);
                    }
                    cx.notify();
                }))
        });

        let dialogs = self.archive_row_slide_view(dialogs.into_any_element(), window, cx);
        let dialogs_area = div()
            .id("dialogs-area")
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.area_hovered(Area::Dialogs, *hovered, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                this.stop_scroll_anim(Area::Dialogs);
                this.scrolled(Area::Dialogs, cx);
            }))
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                this.row_press_moved(e.position.y, cx);
            }))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.row_press = None),
            )
            .child(
                self.folder_slide_view(
                    match placeholders {
                        Some(rows) => div()
                            .size_full()
                            .overflow_hidden()
                            .child(rows)
                            .into_any_element(),
                        None => dialogs,
                    },
                    dialogs_width,
                    window,
                    cx,
                ),
            )
            .children(floating_row)
            .children(self.render_scrollbar(Area::Dialogs, cx))
            .children(to_up)
            .children(self.render_connecting(window, cx));

        let one_column = self.one_column();
        let sub_list = self.sub_list();
        let tabs = if sub_list.is_some() {
            None
        } else {
            self.render_folder_tabs(window, cx)
        };
        let tabs_height = if tabs.is_some() {
            lg(chrome::TABS_HEIGHT)
        } else {
            0.
        };
        let forum_shown = self.forum_shown();
        let forum_view = self
            .forum
            .clone()
            .or_else(|| self.forum_hiding.as_ref().map(|h| h.0.clone()));
        // Settled: the narrowed list and the topics side by side; else the topics
        // slide over the wide list.
        let forum_open = self.forum.is_some() && forum_shown >= 1.;
        let top_bar = if forum_open {
            self.render_forum_strip_header(sub_list, 1., window, cx)
        } else if self.archive_open {
            self.render_archive_bar(window, cx)
        } else if let Some(peer) = self.community_open {
            self.render_community_bar(peer, window, cx)
        } else {
            top_bar
        };
        let strip = lg(threads::FORUM_STRIP_WIDTH).min(dialogs_width);
        let searching_community = self.searching_community().is_some();
        let search_panel = if forum_open || sub_list.is_some() && !searching_community {
            None
        } else {
            self.render_search_panel(dialogs_width, window, cx)
        };
        let plain = !forum_open && !narrow && self.forum.is_none();
        let stories = (plain && forum_view.is_none() && self.community_open.is_none())
            .then(|| self.render_stories(self.archive_open, dialogs_width, window, cx))
            .flatten();
        // The stories open over the list, that goes down; under the opening
        // search it goes down too (`Widget::updateSuggestions`).
        let above = if stories.is_some() {
            self.stories_ui.height()
        } else {
            0.
        };
        let shift = if search_panel.is_some() {
            self.search_list_shift()
        } else {
            0.
        };
        // Not over a search that opens instead of the forum.
        let strip_rows = search_panel.is_none() && !loading;
        let live_list = div()
            .relative()
            .when(forum_open, |d| d.w(gpui::px(strip)).flex_none().h_full())
            .when(!forum_open, |d| d.size_full())
            .flex()
            .flex_col()
            .bg(c(p.dialogs_bg))
            .child(top_bar)
            .child(
                div()
                    .relative()
                    .bg(c(self.list_bg()))
                    .flex_1()
                    .min_h(gpui::px(0.))
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .top(gpui::px(shift))
                            .size_full()
                            .pt(gpui::px(above))
                            .flex()
                            .flex_col()
                            .children(tabs.filter(|_| !forum_open))
                            .child(dialogs_area),
                    )
                    .children(search_panel),
            )
            .children(stories)
            .children(
                (!forum_open)
                    .then(|| self.render_place_menu(lg(TOP_BAR_HEIGHT), window, cx))
                    .flatten(),
            );
        let topics_width = (dialogs_width - strip).max(0.);
        let live_list = match forum_view {
            Some(forum) if forum_open => {
                let topics = self.render_topics_column(&forum, 1., topics_width, window, cx);
                div().size_full().flex().child(live_list).child(topics)
            }
            Some(forum) => {
                let topics =
                    self.render_topics_column(&forum, forum_shown, topics_width, window, cx);
                let view = chat_rows::RowsView {
                    narrow: self.forum.is_some(),
                    ratio: chat_rows::narrow_ratio(
                        dialogs_width,
                        strip,
                        lg(COLUMN_MIN_LEFT),
                        forum_shown,
                    ),
                    shown: forum_shown,
                };
                let strip_header = self.render_forum_strip_header(sub_list, view.ratio, window, cx);
                let rows = strip_rows.then(|| {
                    // The folders' tabs give their place to the list.
                    let top = lg(TOP_BAR_HEIGHT) + (tabs_height * (1. - view.ratio)).round();
                    self.render_strip_rows(view, strip, dialogs_width, window, cx)
                        .top(gpui::px(top))
                });
                div()
                    .relative()
                    .size_full()
                    .child(live_list)
                    .children(rows)
                    // The narrow top fades in over the wide one; the archive's back
                    // arrow only moves.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(gpui::px(strip))
                            .when(sub_list.is_none(), |d| d.opacity(forum_shown))
                            .child(strip_header),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(gpui::px(strip))
                            .h_full()
                            .child(topics),
                    )
            }
            None => live_list,
        };
        let list_content = self.archive_slide_view(live_list, dialogs_width, narrow, window, cx);
        let left = div()
            .w(gpui::px(dialogs_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(p.dialogs_bg))
            .child(div().flex_1().min_h(gpui::px(0.)).child(list_content))
            .children(self.render_download_bar(window, cx));

        let day = {
            // Under the header and the pinned bar: the background stays
            // where it is when the bar comes or goes.
            let top = if self.selected.is_some() {
                TOP_BAR_HEIGHT + self.pinned_bar_height()
            } else {
                0.
            };
            self.chat_background(top, window, cx)
                .or_else(|| self.day_background(top, window, cx))
        };
        let right = match self.selected.and_then(|peer| self.chat_item(peer)) {
            None => self
                .with_chat_background(div(), day)
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                // Over the place of the message field, as in tdesktop.
                .pb(px(38.))
                .child(
                    div()
                        .px(px(12.))
                        .py(px(4.))
                        .rounded(px(12.))
                        .bg(c(p.msg_service_bg))
                        .text_color(c(p.msg_service_fg))
                        .child(
                            self.fatal
                                .clone()
                                .unwrap_or_else(|| "Select a chat to start messaging".into()),
                        ),
                ),
            Some(chat) => {
                let chat = chat.clone();
                let header =
                    self.render_header(&chat, border, !self.back_stack.is_empty(), window, cx);
                self.step_item_reveal(window);
                self.step_item_scroll(window);
                self.step_send_flight(window);
                self.step_transcripts();
                self.step_selection(window);
                self.scan_visible();
                let view = cx.entity();
                let weak = view.downgrade();
                let messages = list(self.messages_state.clone(), move |i, window, cx| {
                    view.read(cx).render_message(i, window, &weak)
                })
                .size_full()
                .pb(gpui::px(self.about_padding()));
                let userpics = self.render_userpics(&cx.weak_entity());
                let dates = self.render_dates(self.chat_width(window), &cx.weak_entity());
                let (_, max, offset) = self.scroll_metrics(Area::History);
                // `cornerButtonsDownShown`: hidden while the record bar's lock
                // (or its Play Once button) is up.
                let show_to_down = max - offset > TO_DOWN_SHOWN_AFTER && !self.record.active();
                self.to_down_shown.set(if show_to_down { 1. } else { 0. });
                let down_shown = self.to_down_shown.value();
                let to_down = (down_shown > 0.).then(|| {
                    let slide = (lg(TO_DOWN_HEIGHT) + lg(TO_DOWN_BOTTOM)) * down_shown;
                    // `JumpDownButton`: the chat's unread counter over the
                    // button (`chatListBadgesState().unreadCounter`), none in
                    // forums.
                    let unread = self
                        .selected
                        .and_then(|peer| self.chat_item(peer))
                        .filter(|d| !d.rights.forum)
                        .map_or(0, |d| d.unread);
                    let badge = (unread > 0).then(|| self.jump_badge(unread, window));
                    self.render_jump_button("history-to-down", Icon::DownArrow, 0., window, cx)
                        .children(badge)
                        .bottom(gpui::px(slide - lg(TO_DOWN_HEIGHT)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            // From a window around an older message: the newest ones.
                            if this.newer_available {
                                this.jump_to_latest();
                            } else {
                                this.start_scroll_anim(Area::History, f32::MAX);
                            }
                            cx.notify();
                        }))
                });
                let scrollbar = self.render_scrollbar(Area::History, cx);
                // Over the whole window: it starts over the field.
                flight_el = {
                    let weak = cx.entity().downgrade();
                    self.render_send_flight(Default::default(), window, &weak)
                        .or_else(|| self.render_media_flight(window))
                };
                let feed = self
                    .with_chat_background(div(), day)
                    .id("history")
                    .relative()
                    .overflow_hidden()
                    .flex_1()
                    .min_h(px(0.))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        this.area_hovered(Area::History, *hovered, cx);
                    }))
                    .child(
                        self.with_selection_mouse(
                            div().id("history-messages").relative().size_full(),
                            cx,
                        )
                        .child(messages),
                    )
                    .child(userpics)
                    .children(self.render_selection_layer(cx))
                    .child(dates);
                let feed = self
                    .with_autoscroll(feed, cx)
                    .children(scrollbar)
                    .children(to_down)
                    .children(self.render_unread_reactions_button(down_shown, window, cx))
                    .children(self.render_bot_commands(window, cx));
                let chat_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
                let feed = feed.children(self.render_emoji_panel(chat_h, window, cx));
                let placeholder = self.field_placeholder();
                self.input
                    .update(cx, |i, cx| i.set_placeholder(placeholder, cx));
                let has_text = !self.input.read(cx).is_empty();
                self.update_send_state(has_text || self.sends_empty());
                let record_els = self.render_record(window, cx);
                let field_extras = self.render_field_extras(self.chat_width(window), window, cx);
                let listening = self.record.listening();
                let mut send_button =
                    Some(self.render_send(has_text || listening || self.sends_empty(), window, cx));
                let reply_bar = self.render_field_bar(window, cx);
                let reply_keyboard =
                    self.render_reply_keyboard(self.chat_width(window), window, cx);
                let replying = reply_bar.is_some();
                // `_botKeyboardHide` stands in the emoji button's place.
                let kb_shown = reply_keyboard.is_some();
                let composer = div()
                    .relative()
                    .flex_none()
                    .min_h(px(46.))
                    .flex()
                    .items_end()
                    .bg(c(p.history_compose_area_bg))
                    .text_color(c(p.history_compose_area_fg))
                    // The top line as a child under the others: GPUI paints a
                    // border over the children, across the raised record button.
                    .when(!replying, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(gpui::px(1.))
                                .bg(border),
                        )
                    })
                    .children(self.render_bot_menu_button(&chat, window, cx))
                    .child(self.render_attach(window, cx))
                    .children(self.render_send_as_button(cx))
                    .child(
                        div()
                            .id("composer-field")
                            .flex_1()
                            .min_w(px(0.))
                            // `historySendPadding` and the field's margin. The
                            // lines stand at the top: one line is a little higher
                            // against the buttons than the last of several.
                            .min_h(px(46.))
                            .py(gpui::px(lg(9.) + lg(FIELD_MARGIN)))
                            .px(px(FIELD_MARGIN))
                            .cursor(gpui::CursorStyle::IBeam)
                            // The whole field area takes presses, not just its text
                            // lines (tdesktop's field fills the composer's height). The
                            // default is prevented: the history's focus tracking would
                            // take the focus back.
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                                    window.prevent_default();
                                    window.focus(&this.input.focus_handle(cx));
                                    let (position, shift, count) =
                                        (e.position, e.modifiers.shift, e.click_count);
                                    this.input
                                        .update(cx, |i, cx| i.press_at(position, shift, count, cx));
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                                    window.prevent_default();
                                    window.focus(&this.input.focus_handle(cx));
                                    this.open_field_menu(e.position, cx);
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.input.update(cx, |i, _| i.release());
                                }),
                            )
                            .child(self.input.clone()),
                    )
                    .children(self.render_bot_keyboard_toggle(window, cx))
                    .children(self.render_silent(
                        self.selected.and_then(|peer| self.chat_item(peer)),
                        window,
                        cx,
                    ))
                    .when(!kb_shown, |d| {
                        d.child(
                            // `TabbedPanel::eventFilter`: the panel follows the mouse over
                            // the button.
                            div()
                                .id("compose-emoji-hover")
                                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                    this.emoji_button_hovered(*hovered, cx);
                                }))
                                .child(self.render_emoji(window, cx)),
                        )
                    })
                    .when(!listening, |d| d.child(send_button.take().expect("send")))
                    .children(field_extras)
                    .children(record_els)
                    // `VoiceRecordBar` spans the whole width under the raised
                    // send button: while listening the button sends.
                    .children(send_button);
                let live = div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .children(
                        self.thread
                            .is_none()
                            .then(|| self.render_pinned_bar(&chat, window, cx))
                            .flatten(),
                    )
                    .child(feed)
                    .child(
                        self.render_topic_closed()
                            .or_else(|| {
                                (self.thread.is_none() || self.saved_from().is_some())
                                    .then(|| {
                                        self.render_compose_bar(
                                            &chat,
                                            self.chat_width(window),
                                            window,
                                            cx,
                                        )
                                    })
                                    .flatten()
                            })
                            .unwrap_or_else(|| {
                                div()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .when(replying, |d| d.border_t_1().border_color(border))
                                    .children(reply_bar)
                                    .child(composer)
                                    .children(reply_keyboard)
                                    .into_any_element()
                            }),
                    );
                self.with_slide(live, border, window, cx)
            }
        };
        // One column: the list or the chat, or both while one slides over the other.
        let main_columns: Vec<AnyElement> = if one_column {
            match self.column_slide {
                Some(slide) => {
                    let over = div().size_full().flex().child(right);
                    let width = f32::from(window.viewport_size().width) - self.filters_width();
                    vec![
                        self.column_slide_view(
                            div().size_full().child(left),
                            over,
                            slide,
                            width,
                            window,
                        )
                        .into_any_element(),
                    ]
                }
                None if self.selected.is_some() => vec![right.into_any_element()],
                None => vec![left.into_any_element()],
            }
        } else {
            let body_h = f32::from(window.viewport_size().height) - lg(TITLE_HEIGHT);
            let mut columns = vec![left.into_any_element(), right.into_any_element()];
            if let Some(section) = self.render_emoji_section(body_h, window, cx) {
                columns.push(section);
            }
            if let Some(column) = self.render_info_column(body_h, window, cx) {
                columns.push(column);
            }
            columns
        };
        let layers = self.render_layers(window, cx);
        let painted_end = self.wallet_frame_end();
        // The login screens and the account slide over each other
        // (`Window::SlideAnimation` from the right, `MainWindow::setupIntro` /
        // `setupMain`): the arriving one over, the other shifting under it.
        let slide = self
            .intro_slide
            .take()
            .filter(|s| s.start.elapsed() < SLIDE_DURATION);
        let intro_view = self.intro.as_ref().map(|(i, _)| i.clone());
        let leaving_intro = slide.as_ref().and_then(|s| s.leaving.clone());
        let show_main = intro_view.is_none() || slide.is_some();
        // Focus tracking stays below the title bar: a focusable element swallows mouse
        // downs (prevent_default), and GPUI then skips the native caption-button
        // handling (minimize / maximize / close / drag would do nothing).
        let main_body = if show_main {
            Some(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .track_focus(&self.focus)
                    // Enter sends a locked recording (the field is not focused then).
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                        if this.record_key(e, cx) || this.zoom_key(e, window, cx) {
                            cx.stop_propagation();
                        } else if matches!(e.keystroke.key.as_str(), "delete" | "backspace")
                            && this.focus.is_focused(window)
                            && this.select.any()
                            && !this.layers.any()
                        {
                            // `HistoryInner::keyPressEvent`.
                            this.ask_delete_selected(window, cx);
                            cx.stop_propagation();
                        } else if this.stray_key(e, window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.keep_focus_layer(dialogs_width + self.filters_width(), cx))
                    .children(self.render_folders(window, cx))
                    .children(main_columns)
                    // The column edge (`_firstColumnResizeArea`): at the chat's left
                    // side, under the line over the chat (`_sideShadow`).
                    .when(!one_column, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(gpui::px(dialogs_width + self.filters_width()))
                                .w(px(1.))
                                .h_full()
                                .bg(border),
                        )
                        .child(
                            div()
                                .id("column-resize")
                                .absolute()
                                .top_0()
                                .left(px(dialogs_width + self.filters_width()))
                                .w(px(RESIZE_WIDTH))
                                .h_full()
                                .cursor(gpui::CursorStyle::ResizeLeftRight)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                        this.column_drag = Some(ColumnDrag {
                                            start_mouse_x: e.position.x,
                                            start_width: dialogs_width,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        )
                    }),
            )
        } else {
            None
        };
        let intro_body = |intro: Entity<crate::intro::IntroView>| {
            div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .child(div().size_full().child(intro))
        };
        let width = f32::from(window.viewport_size().width);
        let body: AnyElement = match (intro_view, main_body, slide.as_ref()) {
            // "Add Account": the login over the account.
            (Some(intro), Some(main), Some(s)) => {
                let start = s.start;
                self.column_slide_view(
                    main,
                    intro_body(intro),
                    ColumnSlide {
                        start,
                        to_chat: true,
                    },
                    width,
                    window,
                )
                .into_any_element()
            }
            (Some(intro), _, _) => intro_body(intro).into_any_element(),
            // Back, or logged in: the account over the login screens.
            (None, Some(main), Some(s)) => match &leaving_intro {
                Some(old) => self
                    .column_slide_view(
                        intro_body(old.clone()),
                        main,
                        ColumnSlide {
                            start: s.start,
                            to_chat: true,
                        },
                        width,
                        window,
                    )
                    .into_any_element(),
                None => main.into_any_element(),
            },
            (None, Some(main), None) => main.into_any_element(),
            (None, None, _) => div().into_any_element(),
        };
        self.intro_slide = slide;

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .text_size(scale::font(FONT_SIZE).size)
            .line_height(scale::font(FONT_SIZE).line_height())
            .bg(c(p.window_bg))
            .text_color(c(p.window_fg))
            // On the root: with nothing focused, GPUI dispatches keys to the root only.
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(|this, _: &SearchHere, window, cx| {
                if !this.layers.any() {
                    this.search_in_open_chat(window, cx);
                }
            }))
            .on_modifiers_changed(cx.listener(
                |this, e: &gpui::ModifiersChangedEvent, window, cx| {
                    this.chat_switch_modifiers(e.modifiers, window, cx);
                },
            ))
            // The AI apply hotkey (and its recorder) before the field sees the keys.
            .capture_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if this.ai_hotkey_key(e, window, cx) {
                    cx.stop_propagation();
                } else if e.keystroke.key == "enter"
                    && this.layers.current_box() == Some(layers::LayerBox::DeleteMessages)
                {
                    this.delete_confirmed(window, cx);
                    cx.stop_propagation();
                } else if e.keystroke.key == "enter"
                    && this.layers.current_box() == Some(layers::LayerBox::ForwardOptions)
                {
                    this.save_forward_options(cx);
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::text_input::Copy, _, cx| {
                if !this.copy_selected_messages(cx) {
                    this.copy_selected_text(cx);
                }
            }))
            .child(self.render_title_bar(window, cx))
            .child(body)
            .children(self.render_chat_switch(window, cx))
            .children(flight_el)
            .children(self.render_dissolve())
            .children(layers)
            .child(painted_end)
            // Over everything painted before (images included).
            .children(
                self.render_emoji_suggestions(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(1)),
            )
            .children(
                self.render_box_emoji_panel(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(1)),
            )
            .children(
                self.render_effect_preview(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(1)),
            )
            .children(
                self.render_emoji_tooltip(window)
                    .map(|e| gpui::deferred(e).with_priority(2)),
            )
            .children(
                self.render_emoji_preview(window, cx)
                    .map(|e| gpui::deferred(e).with_priority(3)),
            )
            .children(self.render_drag_capture(cx))
            .children(self.render_status_panel(window, cx))
            .children(self.render_menu(window, cx))
            .children(self.render_dice_toast(window))
            .children(self.text_ui.toast.as_ref().and_then(|t| {
                let size = window.viewport_size();
                let title = lg(TITLE_HEIGHT);
                let view = cx.entity().downgrade();
                let whole = (
                    0.,
                    title,
                    f32::from(size.width),
                    f32::from(size.height) - title,
                );
                // About a message: at the top of the list it is in.
                let (left, top, w, h) = if t.at_top() {
                    self.messages_area().unwrap_or(whole)
                } else {
                    whole
                };
                crate::toast::render(
                    t,
                    p,
                    left,
                    top,
                    w,
                    h,
                    move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.show_premium();
                            cx.notify();
                        });
                    },
                    window,
                )
            }))
            .into_any_element()
    }
}

/// A loaded userpic: its file stays, the decoded image only while it is shown
/// (`USERPIC_KEEP`), so hundreds of chats seen once cost their small files, not
/// their images in memory and in the GPU atlas.
struct Userpic {
    photo_id: i64,
    bytes: Arc<[u8]>,
    image: RefCell<Option<Arc<RenderImage>>>,
    used: std::cell::Cell<Instant>,
}

/// Decoded userpics not shown for this long are dropped.
const USERPIC_KEEP: Duration = Duration::from_secs(60);

impl Userpic {
    /// The image, decoded again if it was dropped (a millisecond).
    fn image(&self) -> Option<Arc<RenderImage>> {
        self.used.set(Instant::now());
        let mut image = self.image.borrow_mut();
        if image.is_none() {
            *image = crate::bridge::userpic_image(&self.bytes);
        }
        image.clone()
    }
}

impl MainView {
    /// The window's part of the memory report (`TDR_MEMORY`), every few seconds.
    fn report_memory(&self) {
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        if !crate::memory::on() {
            return;
        }
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) {
            return;
        }
        *last = Some(Instant::now());
        let decoded: Vec<usize> = self
            .userpics
            .values()
            .filter_map(|p| {
                p.image
                    .borrow()
                    .as_ref()
                    .and_then(|i| i.as_bytes(0))
                    .map(<[u8]>::len)
            })
            .collect();
        let files: usize = self.userpics.values().map(|p| p.bytes.len()).sum();
        crate::memory::set_ui_stats(format!(
            "userpics {} (decoded {}, {:.1} MB; files {:.1} MB), message layouts {},              chats {}, messages {}, extra chats {}",
            self.userpics.len(),
            decoded.len(),
            decoded.iter().sum::<usize>() as f64 / 1048576.,
            files as f64 / 1048576.,
            self.text_ui.cache.borrow().len(),
            self.dialogs.len(),
            self.messages.len(),
            self.extra_chats.len(),
        ));
    }

    /// Drops the decoded userpics not shown lately (with their atlas places).
    fn trim_userpics(&mut self, window: &mut Window) {
        self.report_memory();
        for pic in self.userpics.values() {
            if pic.used.get().elapsed() > USERPIC_KEEP
                && let Some(image) = pic.image.borrow_mut().take()
            {
                let _ = window.drop_image(image);
            }
        }
    }
}

/// A slide of new messages in (`Ui::ItemRevealAnimation`): how many at the
/// end, since when, their height.
struct ItemReveal {
    /// The messages coming in, oldest first.
    ids: Vec<i32>,
    start: Option<Instant>,
    /// How much of them is shown.
    shown: f32,
    /// Ours sent from the field: it follows the flight.
    flight: bool,
}

/// `itemRevealDuration`; more messages at once just appear.
const ITEM_REVEAL: std::time::Duration = std::time::Duration::from_millis(150);
const ITEM_REVEAL_MAX: usize = 3;
