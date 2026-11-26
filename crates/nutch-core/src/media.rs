//! What is playing, and the math around it.

use std::sync::Arc;
use std::time::Instant;

use crate::store::Pixels;
use crate::tokens::Rgb;

/// The session Windows considers current.
#[derive(Clone, Debug)]
pub struct Media {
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
            && self.art_small == other.art_small
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    PlayPause,
    Next,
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
            title: "a".into(),
            artist: "b".into(),
            playing: false,
            position_ms: 5000,
            duration_ms: 4000,
            read_at: Instant::now(),
            art_small: None,
            art_large: None,
            tint: None,
        };
        assert_eq!(media.position_now(), 4000);
    }
}
