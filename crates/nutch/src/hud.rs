//! The icons of the volume, microphone and brightness bars.

use nutch_core::store::Level;

pub const BRIGHTNESS: char = '\u{E706}';
const MUTE: char = '\u{E74F}';
const MICROPHONE: char = '\u{E720}';
const MICROPHONE_OFF: char = '\u{F781}';

pub fn volume(level: Level) -> char {
    match level.percent {
        _ if level.muted => MUTE,
        0 => '\u{E992}',
        1..=33 => '\u{E993}',
        34..=66 => '\u{E994}',
        _ => '\u{E995}',
    }
}

pub fn microphone(level: Level) -> char {
    if level.muted {
        MICROPHONE_OFF
    } else {
        MICROPHONE
    }
}
