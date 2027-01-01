// SPDX-License-Identifier: GPL-3.0-or-later
//! One stroke, ready to be asked what it does to a place.

use std::f64::consts::SQRT_2;

use anyhow::{Result, ensure};
use half::f16;
use orrastra_scene::{V3, Value, back};
use orrastra_strokes::{Dab, Stroke};

/// What a brush can paint, and how many numbers each has. A brush has them in its setting `paint`, and only those it changes.
pub const CHANNELS: [(&str, usize); 9] = [
    ("albedo", 3),
    ("roughness", 1),
    ("metal", 1),
    ("specular", 1),
    ("height", 1),
    ("emission", 3),
    ("opacity", 1),
    ("coat", 1),
    ("anisotropy", 1),
];

/// A dab with what the coat asks it over and over.
#[derive(Clone)]
pub(crate) struct Press {
    pub dab: Dab,
    /// Which sides of the shape it can be on, one bit each: see [`crate::SIDES`].
    pub sides: u8,
    /// How much paint a place gets that it goes over once, as the exponent of what is left. Without end for all of it.
    thins: f64,
}

/// A stroke and what it lays.
#[derive(Clone)]
pub struct Laid {
    pub(crate) dabs: Vec<Press>,
    /// What it paints: which of [`CHANNELS`], and the numbers.
    pub(crate) paints: Vec<(usize, [f32; 3])>,
    /// It takes away what the layer has, of these channels or of all when there are none.
    pub(crate) erases: bool,
    /// Going over a place again adds more, without end.
    builds: bool,
    /// How far its tiles have to be apart so that its rim stays as it is, in the shape's own space.
    pub(crate) cell: f64,
    /// Whether some dabs ask which way the surface faces.
    pub(crate) asks_out: bool,
    /// Of the old app, which kept no side.
    all_sides: bool,
    detail: f64,
    /// The radius of its smallest dab, in the shape's own space.
    thin: f64,
}

/// The narrowest rim that is drawn, as a part of the radius. Less would show the tiles.
const RIM: f64 = 1.0 / 16.0;
/// So many cells across a rim.
const ACROSS: f64 = 6.0;
/// And across the radius of the smallest dab, however much paint there is.
const FEWEST: f64 = 4.0;

impl Laid {
    /// `detail`: 1 is as fine as the brush needs, 2 twice as fine.
    pub fn new(stroke: &Stroke, detail: f64) -> Result<Laid> {
        ensure!(detail > 0.0 && detail.is_finite(), "the detail has to be above 0");
        let brush = &stroke.brush;
        let erases = brush.has("does", "erase") != stroke.invert;
        let paint = brush.get("paint");
        let mut paints = vec![];
        let most = f16::MAX.to_f32(); // tiles keep halves
        for (name, value) in paint.map().into_iter().flat_map(|all| all.iter()) {
            let Some(channel) = CHANNELS.iter().position(|(c, _)| **c == **name) else {
                continue; // of a later build
            };
            let many = CHANNELS[channel].1;
            let numbers = match value {
                Value::List(all) => all.iter().filter_map(Value::number).collect(),
                one => one.number().into_iter().collect::<Vec<_>>(),
            };
            ensure!(
                numbers.len() == many && numbers.iter().all(|x| x.is_finite()),
                "a brush has {value:?} for {name}, which takes {many} numbers"
            );
            paints.push((
                channel,
                [0, 1, 2].map(|i| numbers.get(i).map_or(0.0, |x| most.min(*x as f32).max(-most))),
            ));
        }
        paints.sort_by_key(|p| p.0);
        let builds = brush.is("build_up");
        let dabs = stroke.dabs(..).into_iter().filter(|dab| dab.strength * dab.flow > 0.0);
        let dabs = dabs.map(|dab| {
            let lays = if builds { dab.flow * dab.strength } else { dab.flow };
            let thins = -(1.0 - lays.min(1.0)).ln() * dab.share;
            Press { sides: 0, thins, dab }
        });
        let laid = Laid {
            dabs: dabs.collect(),
            paints,
            erases,
            builds,
            cell: 0.0,
            asks_out: false,
            all_sides: brush.is("all_sides"),
            detail,
            thin: 0.0,
        };
        Ok(laid.looked())
    }

    /// With all that goes by how its dabs lie and how fine they are to be.
    fn looked(mut self) -> Laid {
        let rim = (RIM / self.detail).min(1.0);
        (self.cell, self.thin, self.asks_out) = (f64::INFINITY, f64::INFINITY, false);
        for Press { dab, sides, .. } in &mut self.dabs {
            dab.hardness = dab.hardness.min(1.0 - rim);
            let radius = dab.radius * shortest(dab);
            self.thin = self.thin.min(radius);
            self.cell = self.cell.min(radius * (1.0 - dab.hardness) / ACROSS / self.detail);
            self.asks_out |= dab.faces([0.0, 0.0, 1.0]) < 1.0 || dab.faces([0.0, 0.0, -1.0]) < 1.0;
            let out = dab.out();
            let long = out.iter().map(|x| x * x).sum::<f64>().sqrt();
            // what looks the other way is another surface: the back of a thin wall
            let on = |side: usize| out[side / 2] * if side.is_multiple_of(2) { 1.0 } else { -1.0 } > -0.5 * long;
            *sides = if self.all_sides {
                0b11_1111
            } else {
                (0..6).filter(|s| on(*s)).fold(0, |all, s| all | 1 << s)
            };
        }
        self
    }

    /// No cell of it can be larger.
    pub(crate) fn coarsest(&self) -> f64 {
        self.thin / FEWEST
    }

    /// The same with cells of this size at least, and so a softer rim. Never so large that its dabs would fall between them.
    pub(crate) fn coarser(&self, cell: f64) -> Laid {
        let mut now = self.clone();
        loop {
            let detail = now.detail / SQRT_2;
            let next = Laid { detail, ..now.clone() }.looked();
            if now.cell >= cell || next.cell > now.coarsest() {
                return now;
            }
            now = next;
        }
    }

    /// How much of its paint lies at a place once all these dabs went over it, from 0 to 1. One that isn't to build up ends at its
    /// strength, however slowly the hand went.
    pub(crate) fn covers<'a>(&self, dabs: impl Iterator<Item = &'a Press>, at: V3, out: Option<V3>) -> f64 {
        let (mut most, mut strong, mut thins) = (0f64, 0f64, 0.0);
        for press in dabs {
            let mut much = press.dab.reaches(at);
            if much <= 0.0 {
                continue;
            }
            if let Some(out) = out {
                much *= press.dab.faces(out);
            }
            most = most.max(much);
            strong = strong.max(if self.builds { much } else { much * press.dab.strength });
            thins += much * press.thins;
        }
        if most <= 0.0 {
            return 0.0;
        }
        strong * (1.0 - (-thins / most).exp())
    }
}

/// The shortest that a meter of the brush can be in the shape's own space.
fn shortest(dab: &Dab) -> f64 {
    let back = back(&dab.frame).expect("a stroke lies on something with a size");
    let long = |i: usize| (0..3).map(|k| back[k][i] * back[k][i]).sum::<f64>().sqrt();
    (0..3).map(long).fold(f64::INFINITY, f64::min)
}
