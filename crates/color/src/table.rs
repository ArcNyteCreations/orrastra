// SPDX-License-Identifier: GPL-3.0-or-later
//! A view as a table: what light of so much red, green and blue looks like, and what lies between by the four nearest.

/// Entries along each side.
pub const SIDE: usize = 65;
/// The steps are even in the logarithm of light above this, and even in light itself far below it, so dark colors get enough of them.
pub const DARK: f32 = 0.002;
/// The last entry. Brighter light is made this bright first, its color kept.
pub const MOST: f32 = 256.0;

/// Red runs fastest, then green, then blue.
#[derive(Clone, PartialEq)]
pub struct Table(Vec<[f32; 3]>);

/// Where light lies along a side: 0 to `SIDE - 1`.
fn place(x: f32) -> f32 {
    (1.0 + x / DARK).log2() * ((SIDE - 1) as f32 / (1.0 + MOST / DARK).log2())
}

/// Light at an entry.
fn light(i: usize) -> f32 {
    DARK * ((i as f32 / (SIDE - 1) as f32 * (1.0 + MOST / DARK).log2()).exp2() - 1.0)
}

impl Table {
    pub(crate) fn of(shows: impl Fn([f32; 3]) -> [f32; 3]) -> Table {
        let lights: Vec<f32> = (0..SIDE).map(light).collect();
        let at = |i: usize| [i % SIDE, i / SIDE % SIDE, i / SIDE / SIDE].map(|k| lights[k]);
        Table((0..SIDE * SIDE * SIDE).map(|i| shows(at(i))).collect())
    }

    /// Its colors, for the card.
    pub fn all(&self) -> &[[f32; 3]] {
        &self.0
    }

    /// For light from 0 to [`MOST`].
    pub(crate) fn at(&self, light: [f32; 3]) -> [f32; 3] {
        between(light, |i| self.0[i])
    }
}

/// Goes from the lowest corner of the cell to the highest along its sides, the channel that is furthest first: grays then come only from
/// grays.
fn between(light: [f32; 3], entry: impl Fn(usize) -> [f32; 3]) -> [f32; 3] {
    const STEPS: [usize; 3] = [1, SIDE, SIDE * SIDE];
    let place = light.map(place);
    let cell = place.map(|p| (p as usize).min(SIDE - 2));
    let part: [f32; 3] = std::array::from_fn(|k| (place[k] - cell[k] as f32).clamp(0.0, 1.0));
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| part[*b].total_cmp(&part[*a]));
    let mut at = (0..3).map(|k| cell[k] * STEPS[k]).sum();
    let mut last = entry(at);
    let mut color = last;
    for k in order {
        at += STEPS[k];
        let next = entry(at);
        color = std::array::from_fn(|c| color[c] + part[k] * (next[c] - last[c]));
        last = next;
    }
    color
}

/// Made by OpenColorIO (`tables/make.py`), whole numbers of 16 bits.
static ACES: &[u8; 6 * SIDE * SIDE * SIDE] = include_bytes!("../tables/aces-2.0.table");

pub(crate) fn aces(light: [f32; 3], _: f32) -> [f32; 3] {
    let entry = |i: usize| {
        std::array::from_fn(|c| {
            let at = 6 * i + 2 * c;
            f32::from(u16::from_le_bytes([ACES[at], ACES[at + 1]])) / 65535.0
        })
    };
    between(light.map(|x| x.min(MOST)), entry)
}
