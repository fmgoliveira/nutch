//! What is playing, and the math around it.

use std::sync::Arc;
use std::time::Instant;

use crate::store::Pixels;
use crate::tokens::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    Track,
    All,
}

impl Repeat {
    /// The order the button goes through.
    pub fn next(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::Track,
            Repeat::Track => Repeat::Off,
        }
    }
}

/// Which players to pause: when one that was not playing starts, those that
/// were. Nothing is paused when none or several start at once.
pub fn to_pause<'a>(before: &'a [String], now: &[String]) -> &'a [String] {
    let started = now.iter().filter(|player| !before.contains(player)).count();
    if started == 1 { before } else { &[] }
}

/// The session Windows considers current.
#[derive(Clone, Debug)]
pub struct Media {
    /// The application user model id of the player; may be empty.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Where it was at `read_at`.
    pub position_ms: u64,
    /// 0 when the player does not say.
    pub duration_ms: u64,
    pub read_at: Instant,
    /// Album art at the compact and the expanded size.
    pub art_small: Option<Arc<Pixels>>,
    pub art_large: Option<Arc<Pixels>>,
    /// A color taken from the art that reads well on the island.
    pub tint: Option<Rgb>,
    /// `None` where the player cannot shuffle or repeat.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    /// Whether the position can be set.
    pub can_seek: bool,
}

impl Media {
    /// Whether two reports are about the same piece.
    pub fn same_track(&self, other: &Media) -> bool {
        self.title == other.title && self.artist == other.artist
    }

    /// The position now, allowing for the time since it was read.
    pub fn position_now(&self) -> u64 {
        let elapsed = if self.playing {
            self.read_at.elapsed().as_millis() as u64
        } else {
            0
        };
        let position = self.position_ms.saturating_add(elapsed);
        if self.duration_ms > 0 {
            position.min(self.duration_ms)
        } else {
            position
        }
    }
}

impl PartialEq for Media {
    fn eq(&self, other: &Self) -> bool {
        self.same_track(other)
            && self.playing == other.playing
            && self.position_ms == other.position_ms
            && self.duration_ms == other.duration_ms
            && self.shuffle == other.shuffle
            && self.repeat == other.repeat
            && self.can_seek == other.can_seek
            && self.app == other.app
            && self.art_small == other.art_small
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    PlayPause,
    Next,
    Shuffle(bool),
    Repeat(Repeat),
    /// Milliseconds from the start.
    Seek(u64),
}

/// Lightness and saturation limits that keep a tint readable on dark glass.
const LIGHTNESS: (f32, f32) = (0.58, 0.78);
const MIN_SATURATION: f32 = 0.35;

/// The average color of the opaque pixels, made light enough to read. `None`
/// for art that is fully transparent.
pub fn tint(pixels: &Pixels) -> Option<Rgb> {
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    for pixel in pixels.data.chunks(4) {
        if let [b, g, r, 255] = *pixel {
            sum[0] += u64::from(r);
            sum[1] += u64::from(g);
            sum[2] += u64::from(b);
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let [r, g, b] = sum.map(|channel| (channel / count) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.0;
    let chroma = max - min;
    let saturation = if chroma == 0.0 {
        0.0
    } else {
        chroma / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let hue = if chroma == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    };
    let lightness = lightness.clamp(LIGHTNESS.0, LIGHTNESS.1);
    // Grey art stays grey; colored art keeps enough color to be seen.
    let saturation = if saturation < 0.05 {
        saturation
    } else {
        saturation.max(MIN_SATURATION)
    };
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation.min(1.0);
    let x = chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    let byte = |value: f32| ((value + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(Rgb(u32::from_be_bytes([0, byte(r), byte(g), byte(b)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(r: u8, g: u8, b: u8) -> Pixels {
        Pixels {
            width: 2,
            height: 1,
            data: [[b, g, r, 255], [b, g, r, 255]].concat(),
        }
    }

    #[test]
    fn dark_colors_are_lightened_and_keep_their_hue() {
        let (r, g, b) = tint(&solid(60, 0, 0)).unwrap().channels();
        assert!(r > 180 && g < r && b < r && g == b, "{r} {g} {b}");
    }

    #[test]
    fn greys_stay_grey_within_the_limits() {
        for (value, expected) in [(0, 148), (255, 199), (170, 170)] {
            let (r, g, b) = tint(&solid(value, value, value)).unwrap().channels();
            assert_eq!((r, g, b), (expected, expected, expected), "{value}");
        }
    }

    #[test]
    fn a_player_that_starts_pauses_the_others() {
        let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let music = list(&["music"]);
        assert_eq!(to_pause(&music, &list(&["music", "video"])), music);
        assert!(to_pause(&music, &music).is_empty());
        assert!(to_pause(&music, &list(&[])).is_empty());
        assert!(to_pause(&[], &list(&["a", "b"])).is_empty());
    }

    #[test]
    fn repeat_cycles() {
        assert_eq!(Repeat::Off.next().next().next(), Repeat::Off);
    }

    #[test]
    fn transparent_art_has_no_tint() {
        let clear = Pixels {
            width: 1,
            height: 1,
            data: vec![0; 4],
        };
        assert_eq!(tint(&clear), None);
    }

    #[test]
    fn the_position_does_not_move_while_paused() {
        let media = Media {
            app: String::new(),
            title: "a".into(),
            artist: "b".into(),
            playing: false,
            position_ms: 5000,
            duration_ms: 4000,
            read_at: Instant::now(),
            art_small: None,
            art_large: None,
            tint: None,
            shuffle: None,
            repeat: None,
            can_seek: false,
        };
        assert_eq!(media.position_now(), 4000);
    }
}
