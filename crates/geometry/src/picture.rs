// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::{Arc, LazyLock};

/// What is outside a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    Repeat,
    /// Its edge goes on.
    Extend,
    /// Nothing, see-through.
    Clip,
    Mirror,
}

/// A picture's points, red, green, blue and how solid, row after row from the bottom.
pub struct Picture {
    wide: usize,
    dots: Dots,
}

/// As few bytes as the file had.
pub enum Dots {
    /// 0 to 255. `screen`: the colors are as a screen gets them, and count as the light it gives.
    Bytes { all: Arc<Vec<[u8; 4]>>, screen: bool },
    /// The light itself, or any numbers.
    Reals(Vec<[f32; 4]>),
}

/// The light a screen gives for a color of 0 to 255.
static LIGHT: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|x| light(x as f32 / 255.0)));

/// The light a screen gives for a color of 0 to 1.
pub fn light(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        libm::powf((x + 0.055) / 1.055, 2.4)
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [wide, high] = self.size();
        write!(f, "a picture of {wide} by {high}")
    }
}

impl Picture {
    /// `wide` dots in a row, at least one row.
    pub fn new(wide: usize, dots: Dots) -> Picture {
        let many = match &dots {
            Dots::Bytes { all, .. } => all.len(),
            Dots::Reals(all) => all.len(),
        };
        assert!(wide > 0 && many > 0 && many.is_multiple_of(wide), "full rows of dots");
        Picture { wide, dots }
    }

    /// The same dots, read as plain numbers. None for one that keeps no bytes.
    pub fn plain(&self) -> Option<Picture> {
        let Dots::Bytes { all, .. } = &self.dots else {
            return None;
        };
        let (all, screen) = (all.clone(), false);
        Some(Picture::new(self.wide, Dots::Bytes { all, screen }))
    }

    pub fn dots(&self) -> &Dots {
        &self.dots
    }

    /// Dots across and up.
    pub fn size(&self) -> [usize; 2] {
        let many = match &self.dots {
            Dots::Bytes { all, .. } => all.len(),
            Dots::Reals(all) => all.len(),
        };
        [self.wide, many / self.wide]
    }

    /// Whether some of it can be seen through.
    pub fn see_through(&self) -> bool {
        match &self.dots {
            Dots::Bytes { all, .. } => all.iter().any(|d| d[3] < 255),
            Dots::Reals(all) => all.iter().any(|d| d[3] < 1.0),
        }
    }

    fn dot(&self, i: i64, j: i64, wrap: Wrap) -> [f32; 4] {
        let [wide, high] = self.size().map(|n| n as i64);
        let (i, j) = match wrap {
            Wrap::Repeat => (i.rem_euclid(wide), j.rem_euclid(high)),
            Wrap::Mirror => {
                let (i, j) = (i.rem_euclid(2 * wide), j.rem_euclid(2 * high));
                (i.min(2 * wide - 1 - i), j.min(2 * high - 1 - j))
            }
            Wrap::Clip if i < 0 || j < 0 || i >= wide || j >= high => return [0.0; 4],
            _ => (i.clamp(0, wide - 1), j.clamp(0, high - 1)),
        };
        let at = (j * wide + i) as usize;
        match &self.dots {
            Dots::Reals(all) => all[at],
            Dots::Bytes { all, screen } => {
                let dot = all[at];
                let plain = dot.map(|x| f32::from(x) / 255.0);
                if !screen {
                    return plain;
                }
                let [r, g, b, _] = dot.map(|x| LIGHT[usize::from(x)]);
                [r, g, b, plain[3]]
            }
        }
    }

    /// What is at `u` across and `v` up, 0 to 1. `smooth`: mixed between the four dots around it.
    pub fn at(&self, [u, v]: [f32; 2], wrap: Wrap, smooth: bool) -> [f32; 4] {
        let [wide, high] = self.size().map(|n| n as f32);
        let held = |x: f32| if x.is_nan() { 0.0 } else { x.clamp(-1e9, 1e9) };
        if !smooth {
            let at = [u * wide, v * high].map(|x| held(x.floor()) as i64);
            return self.dot(at[0], at[1], wrap);
        }
        let [x, y] = [u * wide - 0.5, v * high - 0.5].map(held);
        let (i, j) = (x.floor(), y.floor());
        let (a, b) = (x - i, y - j);
        let (i, j) = (i as i64, j as i64);
        let row = |j| {
            let (left, right) = (self.dot(i, j, wrap), self.dot(i + 1, j, wrap));
            std::array::from_fn::<f32, 4, _>(|k| left[k] * (1.0 - a) + right[k] * a)
        };
        let (low, high) = (row(j), row(j + 1));
        std::array::from_fn(|k| low[k] * (1.0 - b) + high[k] * b)
    }
}
