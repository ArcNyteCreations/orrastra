// SPDX-License-Identifier: GPL-3.0-or-later
//! How a window opens: what is there of it while it is between closed and open.

use std::collections::HashMap;

use super::frame::{Frame, apart, settle};
use super::sheets::{Ink, LAYERS, Layer, Lit, P3, Sheet, Sheets, ink, rect};
use super::writing::{Style, chance};

/// From 0 to 1, soft at both ends.
fn ease(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A window of half the size `a` by `b`, this far open.
pub(super) struct Opening<'a> {
    pub style: &'a Style<'a>,
    pub frame: &'a Frame<'a>,
    pub half: [f64; 2],
    pub open: f64,
    pub how: &'a str,
    pub seed: u64,
}

impl Opening<'_> {
    pub fn apply(&self, sheets: &mut Sheets) {
        let (open, look, [a, b]) = (self.open, &self.style.look, self.half);
        // what shines where it opens
        let mut edge = Sheets::default();
        let thick = self.frame.line.max(0.002 * self.frame.width);
        let reach = self.frame.glow + 1e-6;
        let bar = |edge: &mut Sheets, wide: f64, y: f64, level: f64| {
            let bar = rect(-wide, -thick, wide, thick);
            let ink = |color| ink(color, level, [0.0, y], "opening");
            edge.area(Layer::Bars, &bar, ink(look.text));
            edge.glow(&bar, 6.0 * thick, false, false, ink(look.main));
        };
        match self.how {
            // a line runs out from the middle, then opens into the box
            "unfold" => {
                let wide = (ease(open / 0.4) * a).max(1e-4);
                let high = (ease((open - 0.3) / 0.7) * b).max(thick);
                for layer in LAYERS {
                    // the glow round it comes in at the end
                    let more = if layer == Layer::Halo {
                        reach * ease((open - 0.75) / 0.25)
                    } else {
                        0.0
                    };
                    let sheet = sheets.on(layer);
                    sheet.clip(0, -wide - more, wide + more);
                    sheet.clip(1, -high - more, high + more);
                }
                let level = (3.0 * (1.0 - open)).min(1.0);
                [-high, high].iter().for_each(|y| bar(&mut edge, wide, *y, level));
            }
            "roll down" | "scan" => {
                let scans = self.how == "scan";
                let done = if scans { open } else { ease(open) };
                let (y, top) = (b + reach - 2.0 * (b + reach) * done, b + 2.0 * reach);
                for layer in LAYERS {
                    let sheet = sheets.on(layer);
                    let rest = (scans && layer == Layer::Panel).then(|| sheet.clone());
                    sheet.clip(1, y, top);
                    if let Some(mut rest) = rest {
                        // the whole panel is there first, faint
                        rest.clip(1, -b - 2.0 * reach, y);
                        rest.points.iter_mut().for_each(|p| p.level *= 0.4 * ease(5.0 * open));
                        sheet.join(rest);
                    }
                }
                if y > -b && y < b {
                    let level = (8.0 * (1.0 - open)).min(1.0);
                    bar(&mut edge, a, y, level);
                    if scans {
                        let tail = y + (0.25 * b).min(b - y);
                        let corners = [[-a, y], [a, y], [a, tail], [-a, tail]];
                        let ink: Ink = ink(look.main, level, [0.0; 2], "opening");
                        edge.four(Layer::Halo, corners, [1.0, 1.0, 0.0, 0.0], ink);
                    }
                }
            }
            "grow" => {
                let size = 1.0 - (1.0 - open).powi(3);
                for p in sheets.of.iter_mut().flat_map(|sheet| &mut sheet.points) {
                    p.at = [p.at[0] * size, p.at[1] * size, p.at[2]];
                    p.level *= (2.0 * open).min(1.0);
                }
            }
            "tiles" => self.tiles(sheets, reach),
            "glitch" => self.glitch(sheets, reach),
            _ => {
                let points = sheets.of.iter_mut().flat_map(|sheet| &mut sheet.points);
                points.for_each(|p| p.level *= open);
            }
        }
        settle(&mut edge, self.frame.depth);
        for (sheet, mut edge) in sheets.of.iter_mut().zip(edge.of) {
            edge.points
                .iter_mut()
                .for_each(|p| p.at[2] += 0.3 * apart(self.frame.depth));
            sheet.join(edge);
        }
    }

    /// Squares pop in, no two at once.
    fn tiles(&self, sheets: &mut Sheets, reach: f64) {
        let [a, b] = self.half;
        let step = 2.0 * b / (2.0 * b / (2.2 * self.style.size)).round().clamp(3.0, 1000.0);
        let step = step.max(2.0 * a / 40.0);
        let many = [a, b].map(|half| ((half + reach) / step).ceil() as i64);
        let mut begins: HashMap<[i64; 2], f64> = HashMap::new();
        for sheet in &mut sheets.of {
            for (axis, many) in many.into_iter().enumerate() {
                let lines: Vec<f64> = (-many..=many).map(|i| i as f64 * step).collect();
                sheet.split(axis, &lines);
            }
            *sheet = each(sheet, |middle, mut corner| {
                let cell = [0, 1].map(|k| (middle[k] / step).floor() as i64);
                let begins = *begins
                    .entry(cell)
                    .or_insert_with(|| 0.7 * chance(&[4, self.seed, cell[0] as u64, cell[1] as u64]));
                let now = ease((self.open - begins) / 0.3);
                for k in 0..2 {
                    let middle = ((cell[k] as f64 + 0.5) * step).clamp(-self.half[k], self.half[k]);
                    corner.at[k] = middle + (corner.at[k] - middle) * (0.5 + 0.5 * now);
                }
                corner.level *= now;
                (now > 0.0).then_some(corner)
            });
        }
    }

    /// Strips that jump aside and blink.
    fn glitch(&self, sheets: &mut Sheets, reach: f64) {
        const STRIPS: usize = 14;
        let (open, [a, b]) = (self.open, self.half);
        let tick = (open * 24.0) as u64;
        let roll = |of: [u64; 3]| chance(&[5, self.seed, of[0], of[1], of[2]]);
        let mut cuts: Vec<f64> = (1..STRIPS).map(|i| roll([0, tick / 3, i as u64])).collect();
        cuts.sort_by(f64::total_cmp);
        let cuts: Vec<f64> = cuts.iter().map(|y| (b + reach) * (2.0 * y - 1.0)).collect();
        let strips: Vec<(f64, bool)> = (0..STRIPS as u64)
            .map(|i| {
                let jumps = roll([1, tick, i]) < 0.75 * (1.0 - open) + 0.1;
                let far = if jumps { roll([2, tick, i]) - 0.5 } else { 0.0 };
                (0.8 * a * (1.0 - open) * far, roll([3, tick, i]) < 0.25 + 1.1 * open)
            })
            .collect();
        for sheet in &mut sheets.of {
            sheet.split(1, &cuts);
            *sheet = each(sheet, |middle, mut corner| {
                let (far, seen) = strips[cuts.partition_point(|y| *y < middle[1])];
                corner.at[0] += far;
                corner.level *= (0.35 + open).min(1.0);
                seen.then_some(corner)
            });
        }
    }
}

/// Each face on its own, with its corners changed by where its middle is. None leaves it out.
fn each(sheet: &Sheet, mut change: impl FnMut(P3, Lit) -> Option<Lit>) -> Sheet {
    let mut made = Sheet::default();
    for (i, face) in sheet.faces.iter().enumerate() {
        let middle = sheet.middle(i);
        let corners = face.map(|p| change(middle, sheet.points[p]));
        if let [Some(a), Some(b), Some(c)] = corners {
            made.add([a, b, c], [[0, 1, 2]], sheet.parts[i]);
        }
    }
    made
}
