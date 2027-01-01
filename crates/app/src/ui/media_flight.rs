//! A sticker or a GIF flying from the panel (or a set's box) to its message
//! (`MessageSendingAnimationController`'s `Content`): it grows from its cell to its
//! place in the list, what is round it in the message (the bubble, the time) appears
//! on the second half of the way (`kSurroundingProgress`).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Corners, IntoElement, ParentElement, Pixels, Styled, Window, canvas,
    deferred, div, point, px as gpx, size,
};
use tdr_data::tdr_storage::PeerKey;

use super::MainView;
use super::panel_send::PanelItem;
use crate::anim::ease_out_quint;

/// `st::itemRevealDuration`.
const DURATION_MS: u64 = 150;
/// It never got its place (another chat was opened): the message just appears.
const GIVE_UP: Duration = Duration::from_millis(300);
/// `kSurroundingProgress`.
const SURROUNDING: f32 = 0.5;

pub(super) struct MediaFlight {
    item: PanelItem,
    from: Bounds<Pixels>,
    /// The message (its local copy's id, then the server's).
    pub(super) msg_id: i32,
    sent: Instant,
    start: Option<Instant>,
    /// Where the message's media ends up and its corners, as of the last frame.
    target: Target,
}

/// How long it takes; `TDR_SLOW_FLIGHT=ms` makes it slower to look at.
fn duration() -> Duration {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    Duration::from_millis(*MS.get_or_init(|| {
        (std::env::var("TDR_SLOW_FLIGHT").ok())
            .and_then(|v| v.parse().ok())
            .filter(|ms| *ms > 0)
            .unwrap_or(DURATION_MS)
    }))
}

type Target = Rc<Cell<Option<(Bounds<Pixels>, Corners<Pixels>)>>>;

impl MediaFlight {
    pub(super) fn new(item: PanelItem, from: Bounds<Pixels>, msg_id: i32) -> Self {
        Self {
            item,
            from,
            msg_id,
            sent: Instant::now(),
            start: None,
            target: Rc::default(),
        }
    }

    /// How far it is: 0 to 1, eased.
    fn progress(&self) -> f32 {
        self.start.map_or(0., |s| {
            ease_out_quint((s.elapsed().as_secs_f32() / duration().as_secs_f32()).min(1.))
        })
    }

    /// The opacity of what is round the media in the message.
    pub(super) fn surrounding(&self) -> f32 {
        ((self.progress() - SURROUNDING) / (1. - SURROUNDING)).clamp(0., 1.)
    }

    fn over(&self) -> bool {
        match self.start {
            Some(s) => s.elapsed() >= duration(),
            None => self.sent.elapsed() > GIVE_UP,
        }
    }
}

/// The flying picture's place at `v`: its middle goes straight down and faster
/// sideways; one cut by its cell (`crop`) opens by the half of the way.
pub(super) fn place(from: Bounds<Pixels>, to: Bounds<Pixels>, v: f32) -> Bounds<Pixels> {
    let f = |p: Pixels| f32::from(p);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let (a, b) = (from.center(), to.center());
    let (tw, th) = (f(to.size.width).max(1.), f(to.size.height).max(1.));
    let h = mix(f(from.size.height), th, v);
    let full = h * tw / th;
    let cut = full.min(h * f(from.size.width) / f(from.size.height).max(1.));
    let w = mix(cut, full, (v / SURROUNDING).min(1.));
    let x = mix(f(a.x), f(b.x), ease_out_quint(v));
    let y = mix(f(a.y), f(b.y), v);
    Bounds::new(
        point(gpx(x - w / 2.), gpx(y - h / 2.)),
        size(gpx(w), gpx(h)),
    )
}

impl MainView {
    /// The message's own media while its copy flies: unseen, it tells where it is.
    pub(super) fn hide_flying_media(
        &self,
        key: (PeerKey, i32),
        corners: Corners<Pixels>,
        media: AnyElement,
    ) -> AnyElement {
        let Some(flight) = (self.media_flight.as_ref())
            .filter(|f| f.msg_id == key.1 && self.selected == Some(key.0))
        else {
            return media;
        };
        let target = flight.target.clone();
        // The list still makes room for it: how much lower it is than it will be.
        let left = self.reveal_clip(key.1).map_or(0., |clip| {
            let own = self.reveal_heights.borrow().get(&key.1).copied();
            own.unwrap_or(0.) - clip
        });
        div()
            .relative()
            .child(
                canvas(
                    move |b, _, _| {
                        let at = point(b.origin.x, b.origin.y - gpx(left));
                        target.set(Some((Bounds::new(at, b.size), corners)));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(div().opacity(0.).child(media))
            .into_any_element()
    }

    /// The copy on its way, over everything.
    pub(super) fn render_media_flight(&mut self, window: &mut Window) -> Option<AnyElement> {
        if self.media_flight.as_ref()?.over() {
            self.media_flight = None;
            return None;
        }
        window.request_animation_frame();
        let measured = (self.media_flight.as_ref())
            .is_some_and(|f| !self.reveal_heights.borrow().contains_key(&f.msg_id));
        let flight = self.media_flight.as_mut()?;
        let target = flight.target.get();
        // Its slot is not measured yet: the place is not known.
        if flight.start.is_none() && target.is_some() && !(measured && self.item_reveal.is_some()) {
            flight.start = Some(Instant::now());
        }
        let (at, corners) = match target {
            Some((to, corners)) if flight.start.is_some() => {
                (place(flight.from, to, flight.progress()), corners)
            }
            _ => (flight.from, Corners::default()),
        };
        let picture = match &flight.item {
            PanelItem::Sticker(doc) => {
                let id = doc.id;
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        crate::custom_emoji::paint_any(id, b, window);
                    },
                )
                .size_full()
                .into_any_element()
            }
            PanelItem::Gif(doc) | PanelItem::Found { doc, .. } => {
                let doc = doc.clone();
                let size = (f32::from(at.size.width), f32::from(at.size.height));
                self.gif_flying(&doc, size, corners)
            }
        };
        Some(
            deferred(
                div()
                    .absolute()
                    .left(at.origin.x)
                    .top(at.origin.y)
                    .w(at.size.width)
                    .h(at.size.height)
                    .child(picture),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(gpx(x), gpx(y)), size(gpx(w), gpx(h)))
    }

    #[test]
    fn it_goes_from_the_cell_to_the_message() {
        let (from, to) = (rect(500., 400., 60., 60.), rect(100., 200., 200., 100.));
        let start = place(from, to, 0.);
        assert_eq!(start.center(), from.center());
        assert_eq!(start.size, from.size);
        assert_eq!(place(from, to, 1.), to);
        // Uncut from the half of the way.
        let half = place(from, to, 0.5).size;
        assert!((f32::from(half.width) / f32::from(half.height) - 2.).abs() < 0.01);
    }
}
