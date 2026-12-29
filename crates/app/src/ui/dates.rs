//! The dates of the open chat (`HistoryInner::enumerateDates`): a day's date
//! stands over its first message, stays at the list's top while that day's
//! messages go on under it, and is pushed up by the next day's. Scrolled away
//! from its place it shows only while scrolling (`_scrollDateShown`).

use chrono::NaiveDate;
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, WeakEntity, canvas, point,
};

use super::{
    FONT_SIZE, MSG_MARGIN_BOTTOM, MainView, SERVICE_MARGIN_TOP, SERVICE_PADDING_BOTTOM,
    SERVICE_PADDING_TOP, div, lg, service_column, service_pill, text_width,
};
use crate::present;
use crate::scale;

/// A message's row in the list this frame; `first`: its day's date is over it.
#[derive(Clone, Copy, Debug)]
pub(super) struct DateSlot {
    pub day: NaiveDate,
    pub first: bool,
    pub top: f32,
    pub bottom: f32,
}

/// The dates' tops in a list whose visible part starts at `list_top`, and
/// whether each stands at its own place (always shown). `margin`: over a date,
/// `height`: its pill's, `below`: a message's bottom margin.
fn date_places(
    mut slots: Vec<DateSlot>,
    list_top: f32,
    margin: f32,
    height: f32,
    below: f32,
) -> Vec<(NaiveDate, f32, bool)> {
    slots.sort_by(|a, b| a.top.total_cmp(&b.top));
    slots.retain(|s| s.bottom > list_top);
    let mut places = Vec::new();
    let mut pack_bottom: Option<f32> = None;
    for slot in slots.iter().rev() {
        let lowest = *pack_bottom.get_or_insert(slot.bottom - below);
        if slot.first || slot.top <= list_top {
            let top = (slot.top.max(list_top) + margin).min(lowest - height);
            let in_place = slot.first && top < slot.top + margin + height;
            places.push((slot.day, top, in_place));
        }
        if slot.first {
            pack_bottom = None;
        }
    }
    places
}

impl MainView {
    /// Tells where a message's row is, each frame.
    pub(super) fn track_date(&self, day: NaiveDate, first: bool) -> impl IntoElement + use<> {
        let slots = self.date_slots.clone();
        canvas(
            move |bounds, _, _| {
                slots.borrow_mut().push(DateSlot {
                    day,
                    first,
                    top: f32::from(bounds.top()),
                    bottom: f32::from(bounds.bottom()),
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The dates over the list.
    pub(super) fn render_dates(&self, chat_width: f32, view: &WeakEntity<Self>) -> AnyElement {
        let slots = self.date_slots.clone();
        slots.borrow_mut().clear();
        let view = view.clone();
        let floating = self.scroll_date.value();
        canvas(
            move |bounds, window, cx| {
                let slots = std::mem::take(&mut *slots.borrow_mut());
                let height = lg(SERVICE_PADDING_TOP)
                    + scale::font(FONT_SIZE).height
                    + lg(SERVICE_PADDING_BOTTOM);
                let places = date_places(
                    slots,
                    f32::from(bounds.top()),
                    lg(SERVICE_MARGIN_TOP),
                    height,
                    lg(MSG_MARGIN_BOTTOM),
                );
                let Some(view) = view.upgrade() else {
                    return Vec::new();
                };
                let today = chrono::Local::now().date_naive();
                let column = service_column(chat_width);
                let mut elements = Vec::new();
                for (k, (day, top, in_place)) in places.into_iter().enumerate() {
                    let opacity = if in_place { 1. } else { floating };
                    if opacity <= 0. {
                        continue;
                    }
                    let text = present::day_divider(day, today);
                    let w = text_width(window, &text, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
                    let mut element = div()
                        .w(crate::scale::px(column))
                        .flex()
                        .justify_center()
                        .opacity(opacity)
                        .child(
                            service_pill(view.read(cx).palette(), text, w)
                                .id(("date", k))
                                .cursor_pointer()
                                .block_mouse_except_scroll()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                // `Window::DateClickHandler`.
                                .on_click({
                                    let view = view.downgrade();
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.show_calendar_at(day, cx);
                                        });
                                    }
                                }),
                        )
                        .into_any_element();
                    element.prepaint_as_root(
                        point(bounds.left(), gpui::px(top)),
                        gpui::size(
                            gpui::AvailableSpace::Definite(bounds.size.width),
                            gpui::AvailableSpace::MinContent,
                        ),
                        window,
                        cx,
                    );
                    elements.push(element);
                }
                elements
            },
            |bounds, elements, window, cx| {
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    for mut element in elements {
                        element.paint(window, cx);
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
    fn dates_stay_at_the_top() {
        let day = |d| NaiveDate::from_ymd_opt(2025, 12, d).unwrap();
        let slot = |d, first, top, bottom| DateSlot {
            day: day(d),
            first,
            top,
            bottom,
        };
        let places = |slots| date_places(slots, 0., 10., 20., 2.);
        // The top message's day floats, the last message's never does, even
        // with the list at its end.
        let list = vec![
            slot(18, false, -50., 100.),
            slot(18, false, 100., 200.),
            slot(28, true, 200., 300.),
        ];
        assert_eq!(places(list), [(day(28), 210., true), (day(18), 10., false)]);
        // The next day pushes it up.
        let list = vec![slot(18, false, -50., 22.), slot(28, true, 22., 90.)];
        assert_eq!(places(list), [(day(28), 32., true), (day(18), 0., false)]);
        // Scrolled a little, the date holds at the top as one pill.
        let list = vec![slot(18, true, -15., 300.)];
        assert_eq!(places(list), [(day(18), 10., true)]);
        let list = vec![slot(18, true, -35., 300.)];
        assert_eq!(places(list), [(day(18), 10., false)]);
    }
}
