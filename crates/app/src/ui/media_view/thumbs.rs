//! The small pictures of an album under the shown one (`View::GroupThumbs`): the current
//! one at its full width in the middle, the others narrower beside it, sliding when
//! another is shown.

use crate::anim::{Simple, linear};

/// `mediaviewGroup...`.
pub const HEIGHT: f32 = 80.;
pub const PADDING: f32 = 14.;
const WIDTH: f32 = 56.;
const WIDTH_MAX: f32 = 160.;
const SKIP: f32 = 3.;
const SKIP_CURRENT: f32 = 12.;
const DURATION: f32 = 150.;
/// `kThumbOpacity`.
const OPACITY: f32 = 0.7;

/// One of the small pictures; `key`: what it shows.
pub struct Thumb<K> {
    pub key: K,
    left: Simple,
    width: Simple,
    opacity: Simple,
    full: f32,
    dying: bool,
}

pub struct Placed<'a, K> {
    pub key: &'a K,
    /// From the middle of the window.
    pub left: f32,
    pub width: f32,
    /// The picture's own width: cut at its sides while narrower.
    pub full: f32,
    pub opacity: f32,
    pub dying: bool,
}

pub struct Thumbs<K> {
    list: Vec<Thumb<K>>,
}

impl<K> Default for Thumbs<K> {
    fn default() -> Self {
        Self { list: Vec::new() }
    }
}

fn still(value: f32) -> Simple {
    Simple::new(value, value, 0., linear)
}

fn to(from: &Simple, value: f32) -> Simple {
    if from.to() == value && !from.animating() {
        still(value)
    } else {
        Simple::new(from.value(), value, DURATION, linear)
    }
}

/// How wide a picture of this size is at the row's height.
fn full_width((w, h): (f32, f32), lg: fn(f32) -> f32) -> f32 {
    (w * lg(HEIGHT) / h.max(1.))
        .round()
        .clamp(lg(WIDTH), lg(WIDTH_MAX))
}

/// How many are shown on each side of the current one in `available`.
pub fn limit(available: f32, lg: fn(f32) -> f32) -> usize {
    let current = lg(WIDTH_MAX) + 2. * lg(SKIP_CURRENT);
    let one = lg(WIDTH) + 2. * lg(SKIP);
    (((available - current - 2. * one) / (2. * one)) as i32).max(1) as usize
}

impl<K: PartialEq + Clone> Thumbs<K> {
    /// Shows these (with their pictures' sizes), `current` in the middle. Those of
    /// another album come at once.
    pub fn show(&mut self, items: &[(K, (f32, f32))], current: usize, lg: fn(f32) -> f32) {
        let known = (self.list.iter()).any(|t| !t.dying && items.iter().any(|i| i.0 == t.key));
        let mut old = std::mem::take(&mut self.list);
        if !known {
            old.clear();
        }
        let narrow = lg(WIDTH);
        // Where they stand in the end.
        let wide = items.get(current).map_or(0., |i| full_width(i.1, lg));
        let mut ends = vec![(0., narrow); items.len()];
        if let Some(c) = ends.get_mut(current) {
            *c = (-(wide / 2.).round(), wide);
        }
        let gap = |near: bool| lg(SKIP) + lg(if near { SKIP_CURRENT } else { SKIP });
        for i in (0..current.min(items.len())).rev() {
            ends[i].0 = ends[i + 1].0 - narrow - gap(i + 1 == current);
        }
        for i in current + 1..items.len() {
            ends[i].0 = ends[i - 1].0 + ends[i - 1].1 + gap(i - 1 == current);
        }
        let mut list = Vec::with_capacity(items.len());
        for (i, (key, size)) in items.iter().enumerate() {
            let (left, width) = ends[i];
            let opacity = if i == current { 1. } else { OPACITY };
            let full = full_width(*size, lg);
            list.push(match old.iter().position(|t| t.key == *key) {
                Some(at) => {
                    let was = old.remove(at);
                    Thumb {
                        key: key.clone(),
                        left: to(&was.left, left),
                        width: to(&was.width, width),
                        opacity: to(&was.opacity, opacity),
                        full,
                        dying: false,
                    }
                }
                None if known => Thumb {
                    key: key.clone(),
                    left: still(left),
                    width: still(width),
                    opacity: Simple::new(0., opacity, DURATION, linear),
                    full,
                    dying: false,
                },
                None => Thumb {
                    key: key.clone(),
                    left: still(left),
                    width: still(width),
                    opacity: still(opacity),
                    full,
                    dying: false,
                },
            });
        }
        // The rest fade where they are.
        for mut gone in old {
            if !gone.dying {
                gone.dying = true;
                gone.opacity = Simple::new(gone.opacity.value(), 0., DURATION, linear);
            }
            list.push(gone);
        }
        self.list = list;
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn animating(&self) -> bool {
        (self.list.iter())
            .any(|t| t.left.animating() || t.width.animating() || t.opacity.animating())
    }

    /// Drops those that have faded.
    pub fn trim(&mut self) {
        self.list.retain(|t| !t.dying || t.opacity.animating());
    }

    pub fn placed(&self) -> impl Iterator<Item = Placed<'_, K>> {
        self.list.iter().map(|t| Placed {
            key: &t.key,
            left: t.left.value().round(),
            width: t.width.value().round(),
            full: t.full,
            opacity: t.opacity.value(),
            dying: t.dying,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(v: f32) -> f32 {
        v
    }

    fn ends(t: &Thumbs<i32>) -> Vec<(i32, f32, f32)> {
        t.list
            .iter()
            .filter(|t| !t.dying)
            .map(|t| (t.key, t.left.to(), t.width.to()))
            .collect()
    }

    #[test]
    fn the_current_one_is_in_the_middle() {
        let mut t = Thumbs::default();
        let items = [(1, (80., 80.)), (2, (160., 80.)), (3, (10., 80.))];
        t.show(&items, 1, same);
        assert_eq!(ends(&t), [(1, -151., 56.), (2, -80., 160.), (3, 95., 56.)]);
        assert!(!t.animating());
        t.show(&items, 2, same);
        assert!(t.animating());
        // The narrowest one is as wide as the others; the next ones stand left of it.
        assert_eq!(ends(&t), [(1, -161., 56.), (2, -99., 56.), (3, -28., 56.)]);
    }

    #[test]
    fn another_album_comes_at_once() {
        let mut t = Thumbs::default();
        t.show(&[(1, (80., 80.)), (2, (80., 80.))], 0, same);
        t.show(&[(5, (80., 80.)), (6, (80., 80.))], 0, same);
        assert_eq!(t.list.len(), 2);
        assert!(!t.animating());
        // A shorter part of the same one: the rest fade.
        t.show(&[(6, (80., 80.))], 0, same);
        assert_eq!(t.list.iter().filter(|t| t.dying).count(), 1);
    }

    #[test]
    fn as_many_as_there_is_room_for() {
        assert_eq!(limit(300., same), 1);
        assert_eq!(limit(1000., same), 5);
    }
}
