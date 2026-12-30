//! The userpics beside the open chat's messages: they float over the list
//! (`HistoryInner::enumerateUserpics`), so one stays where it is while its
//! author's messages are scrolled or a new one comes.

use gpui::{
    AnyElement, Bounds, CursorStyle, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent,
    MouseUpEvent, Styled, WeakEntity, canvas, point,
};

use super::{LIST_PADDING, MSG_MARGIN_BOTTOM, MSG_PHOTO_SIZE, MainView, lg};
use crate::bridge::Author;

/// Where a message with its author's userpic stands in the list this frame.
pub(super) struct UserpicSlot {
    pub author: Author,
    pub left: f32,
    pub top: f32,
    pub bottom: f32,
    /// To the previous message, to the next one.
    pub attached: (bool, bool),
}

/// The left and the top of the userpics; `lowest`: how low they go.
fn userpic_places(mut slots: Vec<UserpicSlot>, lowest: f32, size: f32) -> Vec<(Author, f32, f32)> {
    slots.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut places = Vec::new();
    let mut pack: Option<f32> = None;
    let count = slots.len();
    for (i, slot) in slots.into_iter().enumerate() {
        // The first message drawn may go on something above the list.
        let first = if slot.attached.0 && i == 0 {
            f32::MIN
        } else {
            slot.top
        };
        let top = *pack.get_or_insert(first);
        if !slot.attached.1 || i + 1 == count {
            let bottom = slot.bottom.min(lowest).max(top + size);
            places.push((slot.author, slot.left, bottom - size));
            pack = None;
        }
    }
    places
}

impl MainView {
    /// The userpics of the open chat (`HistoryInner::enumerateUserpics`): each
    /// stands at the bottom of its author's messages, floating at the list's
    /// bottom while they go on under it, never over the first of them.
    pub(super) fn render_userpics(&self, view: &WeakEntity<Self>) -> AnyElement {
        let slots = self.userpic_slots.clone();
        slots.borrow_mut().clear();
        let made = view.clone();
        let clicked = view.clone();
        canvas(
            move |bounds, window, cx| {
                let slots = std::mem::take(&mut *slots.borrow_mut());
                let bottom = f32::from(bounds.bottom()) - lg(LIST_PADDING) - lg(MSG_MARGIN_BOTTOM);
                let size = lg(MSG_PHOTO_SIZE);
                let Some(view) = made.upgrade() else {
                    return Vec::new();
                };
                let mut elements = Vec::new();
                for (author, left, top) in userpic_places(slots, bottom, size) {
                    let mut element = view.read(cx).userpic(
                        MSG_PHOTO_SIZE,
                        author.key,
                        author.photo,
                        &author.initials,
                        author.color,
                        false,
                    );
                    let side = gpui::AvailableSpace::Definite(gpui::px(size));
                    element.prepaint_as_root(
                        point(gpui::px(left), gpui::px(top)),
                        gpui::size(side, side),
                        window,
                        cx,
                    );
                    let place = Bounds::new(
                        point(gpui::px(left), gpui::px(top)),
                        gpui::size(gpui::px(size), gpui::px(size)),
                    )
                    .intersect(&bounds);
                    let button = (author.key)
                        .map(|peer| (peer, window.insert_hitbox(place, HitboxBehavior::Normal)));
                    elements.push((element, button));
                }
                elements
            },
            move |bounds, elements, window, cx| {
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    for (mut element, button) in elements {
                        element.paint(window, cx);
                        let Some((peer, hitbox)) = button else {
                            continue;
                        };
                        // `HistoryInner`: a click on a userpic shows its owner.
                        window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                        let (view, over) = (clicked.clone(), hitbox.clone());
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                            if phase.bubble()
                                && e.button == MouseButton::Left
                                && over.is_hovered(window)
                            {
                                window.prevent_default();
                                cx.stop_propagation();
                                let _ = view.update(cx, |this, _| {
                                    this.userpic_pressed = Some(peer);
                                });
                            }
                        });
                        let view = clicked.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                            if phase.bubble() && hitbox.is_hovered(window) {
                                let _ = view.update(cx, |this, cx| {
                                    if this.userpic_pressed.take() == Some(peer) {
                                        this.show_peer(peer, window, cx);
                                    }
                                });
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userpics_float() {
        let slot = |top: f32, bottom: f32, attached| UserpicSlot {
            author: Author {
                key: None,
                initials: String::new(),
                color: 0,
                photo: None,
                verification: None,
                badge: crate::bridge::PeerBadge::None,
            },
            left: 0.,
            top,
            bottom,
            attached,
        };
        let tops = |slots, lowest| -> Vec<f32> {
            (userpic_places(slots, lowest, 30.).into_iter())
                .map(|p| p.2)
                .collect()
        };
        // Two packs; the second goes on under the list.
        let list = || {
            vec![
                slot(0., 50., (true, true)),
                slot(52., 100., (true, false)),
                slot(110., 150., (false, true)),
                slot(152., 260., (true, true)),
            ]
        };
        assert_eq!(tops(list(), 200.), [70., 170.]);
        // Never over the first message of the pack.
        assert_eq!(tops(list(), 120.), [70., 110.]);
        // A new message being revealed at the end: the userpic keeps its place.
        assert_eq!(
            tops(
                vec![
                    slot(100., 150., (false, true)),
                    slot(155., 230., (true, false))
                ],
                160.
            ),
            [130.]
        );
    }
}
