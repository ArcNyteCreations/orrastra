// SPDX-License-Identifier: GPL-3.0-or-later
//! Words burned into a picture, so that whoever sees it knows what it is: scene, frame, camera and more, at the bottom.

use orrastra_scene::Scene;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;
use swash::{FontRef, GlyphId};

/// Every letter is as wide as every other, so nothing jumps from one frame to the next.
static FONT: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono.ttf");
/// How dark the box is, and how bright the letters are.
const BOX: f32 = 0.6;
const LETTER: f32 = 0.95;
/// Between two words, in letters.
const GAP: usize = 3;

/// What a picture says of itself, by name.
pub type About = Vec<(&'static str, String)>;

/// In a picture file's own words: this is burned into it already.
pub const BURNED: &str = "Burned In";

/// Which words, and how they look.
#[derive(Clone)]
pub struct Burn {
    what: String,
    /// Of the height of the picture.
    size: f32,
    back: bool,
}

/// One number of a pixel.
pub trait Level: Copy {
    fn mixed(self, to: f32, share: f32) -> Self;
}

impl Level for u8 {
    fn mixed(self, to: f32, share: f32) -> u8 {
        (f32::from(self) * (1.0 - share) + to * 255.0 * share).round() as u8
    }
}

impl Level for u16 {
    fn mixed(self, to: f32, share: f32) -> u16 {
        (f32::from(self) * (1.0 - share) + to * 65535.0 * share).round() as u16
    }
}

impl Burn {
    /// None when the scene wants none.
    pub fn of(scene: &Scene) -> Option<Burn> {
        let get = |id| scene.render_setting(id);
        (*get("burn_in") == true.into()).then(|| Burn {
            what: get("burn_what").text().unwrap_or_default().to_owned(),
            size: get("burn_size").number().unwrap_or(2.4) as f32 / 100.0,
            back: *get("burn_back") == true.into(),
        })
    }

    /// What is wanted of all that is known, in words. What nobody knows is left out.
    pub fn words(&self, about: &[(&str, String)]) -> Vec<String> {
        let get = |name: &str| about.iter().find(|(n, _)| *n == name).map(|(_, text)| text.clone());
        let all = self.what.split([',', ' ']).filter(|w| !w.is_empty());
        all.filter_map(|what| match what {
            "scene" => get("Scene"),
            "date" => get("Date"),
            "time" => get("Time"),
            "frame" => Some(format!("Frame {:>4}", get("Frame")?)),
            "camera" => get("Camera"),
            "lens" => get("Lens"),
            "focus" => Some(format!("Focus {}", get("Focus")?)),
            "size" => get("Size"),
            "samples" => Some(format!("{} samples", get("Samples")?)),
            "seconds" => get("RenderTime"),
            "note" => get("Note"),
            _ => None,
        })
        .collect()
    }

    /// Writes them into rows of pixels that are `wide` and have `each` numbers, the fourth being how solid it is. `within` is where the
    /// camera's picture lies in there: from, and to.
    pub fn into<T: Level>(
        &self,
        pixels: &mut [T],
        wide: usize,
        each: usize,
        within: [[usize; 2]; 2],
        words: &[String],
    ) {
        let [[x0, y0], [x1, y1]] = within;
        let (across, high) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let size = (self.size * high as f32).max(6.0);
        let font = FontRef::from_index(FONT, 0).expect("our own font can be read");
        let glyphs = font.glyph_metrics(&[]).scale(size);
        let step = glyphs.advance_width(font.charmap().map('0')).max(1.0);
        let metrics = font.metrics(&[]).scale(size);
        let line = (metrics.ascent + metrics.descent).ceil();
        let edge = (size * 0.4).round();
        let fit = ((across as f32 - 4.0 * edge) / step).floor().max(1.0) as usize;
        let lines = lines(words, fit);
        let Some(longest) = lines.iter().map(|l| l.chars().count()).max() else {
            return;
        };
        // the box stands as far from the edges as the letters from its own
        let tall = line * lines.len() as f32 + edge;
        let top = (y1 as f32 - edge - tall).max(y0 as f32) as usize;
        let left = x0 + edge as usize;
        let mut mix = |x: usize, y: usize, to: f32, share: f32| {
            if x < x1 && (y0..y1).contains(&y) {
                let pixel = &mut pixels[(y * wide + x) * each..][..each];
                pixel[..3].iter_mut().for_each(|c| *c = c.mixed(to, share));
                if let Some(solid) = pixel.get_mut(3) {
                    *solid = solid.mixed(1.0, share);
                }
            }
        };
        if self.back {
            let right = left + (longest as f32 * step + 2.0 * edge).ceil() as usize;
            for y in top..top + tall as usize {
                (left..right).for_each(|x| mix(x, y, 0.0, BOX));
            }
        }
        let mut context = ScaleContext::new();
        let mut scaler = context.builder(font).size(size).hint(true).build();
        for (row, text) in lines.iter().enumerate() {
            let base = top as f32 + edge / 2.0 + row as f32 * line + metrics.ascent;
            for (i, letter) in text.chars().enumerate() {
                let glyph: GlyphId = font.charmap().map(letter);
                let drawn = Render::new(&[Source::Outline])
                    .format(Format::Alpha)
                    .render(&mut scaler, glyph);
                let Some(drawn) = drawn else { continue };
                let place = drawn.placement;
                let from = [
                    (left as f32 + edge + i as f32 * step).round() as i64 + i64::from(place.left),
                    base.round() as i64 - i64::from(place.top),
                ];
                for (n, cover) in drawn.data.iter().enumerate().filter(|(_, c)| **c > 0) {
                    let n = n as u32;
                    let at = [
                        from[0] + i64::from(n % place.width),
                        from[1] + i64::from(n / place.width),
                    ];
                    if let [Ok(x), Ok(y)] = at.map(usize::try_from) {
                        mix(x, y, LETTER, f32::from(*cover) / 255.0);
                    }
                }
            }
        }
    }
}

/// Puts the words into as few lines as they fit in, so many letters to a line. A single one that is longer is cut into pieces.
fn lines(words: &[String], fit: usize) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for word in words {
        let letters: Vec<char> = word
            .split(char::is_control)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .collect();
        for piece in letters.chunks(fit) {
            let piece: String = piece.iter().collect();
            let many = |text: &str| text.chars().count();
            match all.last_mut() {
                Some(last) if many(last) + GAP + many(&piece) <= fit => *last += &(" ".repeat(GAP) + &piece),
                _ => all.push(piece),
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_words_go_on_in_the_next_line() {
        let words = ["Hall", "Frame 12", "a very long note"].map(String::from);
        assert_eq!(lines(&words, 100), ["Hall   Frame 12   a very long note"]);
        assert_eq!(lines(&words, 15), ["Hall   Frame 12", "a very long not", "e"]);
        assert!(lines(&[], 9).is_empty());
    }
}
