//! How the player is set (`Core::Settings`): the songs' order and volume, the speeds.

use super::{Kind, Order, Repeat, Rules};
use crate::device_settings::{pref, set_pref};

/// `Core::Settings::kDefaultVolume`.
const VOLUME: f32 = 0.9;
/// `PlaybackSpeed::value` when nothing was chosen.
const FAST: f64 = 2.;

const REPEAT: &str = "player_repeat";
const ORDER: &str = "player_order";
const SONG_VOLUME: &str = "song_volume";
/// The volume before it was muted (`rememberedSongVolume`).
const KEPT_VOLUME: &str = "song_volume_kept";

/// The corner of a round video played beside its message: right and bottom
/// (`floatPlayerCorner`).
const FLOAT_CORNER: &str = "float_player_corner";

pub fn float_corner() -> (bool, bool) {
    match pref(FLOAT_CORNER).as_str() {
        "top_left" => (false, false),
        "bottom_left" => (false, true),
        "bottom_right" => (true, true),
        _ => (true, false),
    }
}

pub fn set_float_corner(corner: (bool, bool)) {
    let value = match corner {
        (false, false) => "top_left",
        (false, true) => "bottom_left",
        (true, true) => "bottom_right",
        (true, false) => "",
    };
    set_pref(FLOAT_CORNER, value);
}

/// The rules of a row: voice messages always go one after another.
pub fn rules(kind: Kind) -> Rules {
    match kind {
        Kind::Voice => Rules::default(),
        Kind::Song => Rules {
            repeat: match pref(REPEAT).as_str() {
                "one" => Repeat::One,
                "all" => Repeat::All,
                _ => Repeat::None,
            },
            order: match pref(ORDER).as_str() {
                "reverse" => Order::Reverse,
                "shuffle" => Order::Shuffle,
                _ => Order::Default,
            },
        },
    }
}

/// The button's next one.
pub fn next_repeat() {
    let value = match rules(Kind::Song).repeat {
        Repeat::None => "one",
        Repeat::One => "all",
        Repeat::All => "",
    };
    set_pref(REPEAT, value);
}

/// A chosen order chosen again is the usual one.
pub fn toggle_order(order: Order) {
    let value = match order {
        _ if rules(Kind::Song).order == order => "",
        Order::Default => "",
        Order::Reverse => "reverse",
        Order::Shuffle => "shuffle",
    };
    set_pref(ORDER, value);
}

fn volume_of(key: &str) -> f32 {
    let value = pref(key).parse::<f32>().ok().filter(|v| v.is_finite());
    value.map_or(VOLUME, |v| v.clamp(0., 1.))
}

pub fn volume() -> f32 {
    volume_of(SONG_VOLUME)
}

pub fn set_volume(volume: f32) {
    let text = |v: f32| format!("{:.3}", v.clamp(0., 1.));
    set_pref(SONG_VOLUME, &text(volume));
    if volume > 0. {
        set_pref(KEPT_VOLUME, &text(volume));
    }
}

/// The button: silence and back.
pub fn toggle_mute() {
    let volume = if volume() > 0. {
        0.
    } else {
        volume_of(KEPT_VOLUME)
    };
    set_volume(volume);
}

fn speed_keys(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Song => ("audio_speed", "audio_speed_on"),
        Kind::Voice => ("voice_speed", "voice_speed_on"),
    }
}

fn chosen_speed(kind: Kind) -> f64 {
    let value = pref(speed_keys(kind).0).parse::<f64>().ok();
    let value = value.filter(|v| v.is_finite()).unwrap_or(FAST);
    value.clamp(tdr_audio::SPEED_MIN, tdr_audio::SPEED_MAX)
}

pub fn speed(kind: Kind) -> f64 {
    if pref(speed_keys(kind).1) == "1" {
        chosen_speed(kind)
    } else {
        1.
    }
}

pub fn set_speed(kind: Kind, speed: f64) {
    let (value, on) = speed_keys(kind);
    if same_speed(speed, 1.) {
        set_pref(on, "");
    } else {
        set_pref(value, &format!("{speed:.2}"));
        set_pref(on, "1");
    }
}

/// The button: the usual speed and the one chosen last.
pub fn toggle_speed(kind: Kind) {
    let next = if same_speed(speed(kind), 1.) {
        chosen_speed(kind)
    } else {
        1.
    };
    set_speed(kind, next);
}

/// `Media::EqualSpeeds`.
pub fn same_speed(a: f64, b: f64) -> bool {
    (a * 10.).round() == (b * 10.).round()
}
