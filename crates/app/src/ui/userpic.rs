//! Userpics: pictures, letters, the special ones; their images in memory.

use super::*;

/// tdesktop's two-color userpic gradients, by color index
/// (`ColorIndexToPaletteIndex`: 0, 7, 4, 1, 6, 3, 5).
pub(super) fn userpic_colors(p: &Palette, index: u8) -> (Color, Color) {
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

pub(super) fn name_color(p: &Palette, index: u8) -> Color {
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
pub(super) fn empty_userpic(
    p: &Palette,
    size: f32,
    initials: &str,
    color: u8,
    saved: bool,
) -> gpui::Div {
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
pub(super) fn paint_bookmark(
    bounds: gpui::Bounds<Pixels>,
    size: f32,
    fg: Color,
    window: &mut Window,
) {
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

/// A userpic with a sign in place of a photo.
pub(super) fn sign_userpic(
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

/// A loaded userpic: its file stays, the decoded image only while it is shown
/// (`USERPIC_KEEP`), so hundreds of chats seen once cost their small files, not
/// their images in memory and in the GPU atlas.
pub(super) struct Userpic {
    pub(super) photo_id: i64,
    pub(super) bytes: Arc<[u8]>,
    pub(super) image: RefCell<Option<Arc<RenderImage>>>,
    pub(super) used: std::cell::Cell<Instant>,
}

/// Decoded userpics not shown for this long are dropped.
pub(super) const USERPIC_KEEP: Duration = Duration::from_secs(60);

impl Userpic {
    /// The image, decoded again if it was dropped (a millisecond).
    pub(super) fn image(&self) -> Option<Arc<RenderImage>> {
        self.used.set(Instant::now());
        let mut image = self.image.borrow_mut();
        if image.is_none() {
            *image = crate::bridge::userpic_image(&self.bytes);
        }
        image.clone()
    }
}

impl MainView {
    /// A userpic: the photo when it is loaded (asked for on first sight), the empty
    /// userpic meanwhile.
    pub(super) fn userpic(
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
    pub(super) fn notes_userpic(&self, size: f32, window: &Window) -> AnyElement {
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
    pub(super) fn userpic_rounded(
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

    /// Drops the decoded userpics not shown lately (with their atlas places).
    pub(super) fn trim_userpics(&mut self, window: &mut Window) {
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
