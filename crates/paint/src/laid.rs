// SPDX-License-Identifier: GPL-3.0-or-later
//! One stroke, ready to be asked what it does to a place.

use std::f64::consts::SQRT_2;
use std::sync::LazyLock;

use anyhow::{Result, ensure};
use half::f16;
use orrastra_scene::{Matrix, V3, Value, back, minus};
use orrastra_strokes::{Brush, Dab, Stroke};

/// What a brush can paint, and how many numbers each has. A brush has them in its setting `paint`, and only those it changes.
pub const CHANNELS: [(&str, usize); 10] = [
    ("albedo", 3),
    ("roughness", 1),
    ("metal", 1),
    ("specular", 1),
    ("height", 1),
    ("emission", 3),
    ("opacity", 1),
    ("coat", 1),
    ("anisotropy", 1),
    (MASK, 1),
];
/// What is painted on a mask in place of all others: how much shows.
pub const MASK: &str = "mask";

/// The brushes that Orrastra comes with, those in sight first.
pub fn brushes() -> &'static [Brush] {
    static ALL: LazyLock<Vec<Brush>> = LazyLock::new(|| {
        let all = Value::read(include_str!("brushes.json")).expect("it is JSON");
        let read = |v: &Value| Brush::read(v.map().expect("each is a map")).expect("its settings fit");
        all.list().expect("it is a list").iter().map(read).collect()
    });
    &ALL
}

/// A dab with what the coat asks it over and over.
#[derive(Clone, PartialEq)]
pub(crate) struct Press {
    pub dab: Dab,
    /// Which sides of the shape it can be on, one bit each: see [`crate::SIDES`].
    pub sides: u8,
    /// How much paint a place gets that it goes over once, as the exponent of what is left. Without end for all of it.
    thins: f64,
    /// How far from its middle it reaches at most.
    far: f64,
}

impl Press {
    /// Whether it can reach anything at most this far from a place. Sometimes it says so where it can't.
    pub fn is_near(&self, at: V3, far: f64) -> bool {
        let way = minus(at, self.dab.at);
        way.iter().map(|x| x * x).sum::<f64>() <= (self.far + far).powi(2)
    }
}

/// A box, from its lowest corner to its highest.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Room([V3; 2]);

impl Room {
    fn around(dabs: &[Press]) -> Room {
        let mut room = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for Press { dab, far, .. } in dabs {
            for k in 0..3 {
                room[0][k] = room[0][k].min(dab.at[k] - far);
                room[1][k] = room[1][k].max(dab.at[k] + far);
            }
        }
        Room(room)
    }

    /// Whether any of it is at most this far from a place along each axis.
    pub fn is_near(&self, at: V3, far: f64) -> bool {
        let [low, high] = &self.0;
        (0..3).all(|k| low[k] <= at[k] + far && high[k] >= at[k] - far)
    }
}

/// A stroke and what it lays.
#[derive(Clone, PartialEq)]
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
    /// Where its copies lie, from the one under the hand.
    copies: Vec<Matrix>,
    /// Of the old app, which kept no side.
    all_sides: bool,
    detail: f64,
    /// The radius of its smallest dab, in the shape's own space.
    pub(crate) thin: f64,
    /// What all of it can reach, and what each [`RUN`] of its dabs can.
    pub(crate) room: Room,
    pub(crate) rooms: Vec<Room>,
}

/// Where what a stroke lies on went since: from this of its points on.
pub type Went = (usize, Matrix);

/// The narrowest rim that is drawn, as a part of the radius. Less would show the tiles.
const RIM: f64 = 1.0 / 16.0;
/// So many cells across a rim.
const ACROSS: f64 = 6.0;
/// And across the radius of the smallest dab, however much paint there is.
const FEWEST: f64 = 4.0;
/// So many dabs, one after the other, are looked for together.
pub(crate) const RUN: usize = 16;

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
            Press {
                sides: 0,
                thins,
                far: 0.0,
                dab,
            }
        });
        let laid = Laid {
            dabs: dabs.collect(),
            paints,
            erases,
            builds,
            cell: 0.0,
            asks_out: false,
            copies: stroke.sides(),
            all_sides: brush.is("all_sides"),
            detail,
            thin: 0.0,
            room: Room::around(&[]),
            rooms: vec![],
        };
        Ok(laid.looked())
    }

    /// With all that goes by how its dabs lie and how fine they are to be.
    fn looked(mut self) -> Laid {
        let rim = (RIM / self.detail).min(1.0);
        (self.cell, self.thin, self.asks_out) = (f64::INFINITY, f64::INFINITY, false);
        for Press { dab, sides, far, .. } in &mut self.dabs {
            *far = dab.reach();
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
        self.room = Room::around(&self.dabs);
        self.rooms = self.dabs.chunks(RUN).map(Room::around).collect();
        self
    }

    /// The same stroke where what it lies on is now. Its copies go as their own side does: when a box becomes wider, both ends go
    /// out. None when something can't be followed.
    pub fn moved(&self, went: &[Went]) -> Option<Laid> {
        let copies: Option<Vec<[Matrix; 2]>> = self.copies.iter().map(|c| Some([*c, c.back()?])).collect();
        let copies = copies?;
        let dabs = self.dabs.iter().map(|press| {
            let by = went.iter().rev().find(|(from, _)| *from <= press.dab.point);
            let dab = match by {
                Some((_, by)) => {
                    let [there, back] = &copies[press.dab.copy];
                    press.dab.moved(&there.of(by).of(back))?
                }
                None => press.dab.clone(),
            };
            Some(Press { dab, ..*press })
        });
        let dabs = dabs.collect::<Option<_>>()?;
        let laid = Laid {
            dabs,
            paints: self.paints.clone(),
            copies: self.copies.clone(),
            rooms: vec![],
            ..*self
        };
        Some(laid.looked())
    }

    /// The same stroke with each of its dabs moved by what this says of its middle and the way it faces there.
    pub fn led(&self, by: impl Fn(V3, V3) -> Matrix) -> Option<Laid> {
        let one = |press: &Press| {
            let dab = press.dab.moved(&by(press.dab.at, press.dab.out()))?;
            Some(Press { dab, ..*press })
        };
        let laid = Laid {
            dabs: self.dabs.iter().map(one).collect::<Option<_>>()?,
            paints: self.paints.clone(),
            copies: self.copies.clone(),
            rooms: vec![],
            ..*self
        };
        Some(laid.looked())
    }

    /// Whether it makes no difference that can be seen which of two ways it went.
    pub fn lies_alike(&self, a: &[Went], b: &[Went]) -> bool {
        // from the middle of the shape to the farthest dab, in cells
        let reach = self
            .dabs
            .iter()
            .flat_map(|p| p.dab.at)
            .fold(1e-3, |all: f64, x| all.max(x.abs()));
        let fine = 1e-3 * self.cell;
        let alike = |(a, b): (&Went, &Went)| {
            let turn = (0..9).map(|i| (a.1.turn[i / 3][i % 3] - b.1.turn[i / 3][i % 3]).abs());
            let goes = (0..3).map(|i| (a.1.at[i] - b.1.at[i]).abs());
            a.0 == b.0 && turn.fold(0.0, f64::max) * reach < fine && goes.fold(0.0, f64::max) < fine
        };
        a.len() == b.len() && a.iter().zip(b).all(alike)
    }

    /// The dabs that only one of two states of a stroke has, by their places. None when they differ in more than that.
    pub(crate) fn unlike(&self, o: &Laid) -> Option<[Vec<u32>; 2]> {
        let same = self.paints == o.paints
            && (self.erases, self.builds, self.asks_out) == (o.erases, o.builds, o.asks_out)
            && self.copies.len() == o.copies.len();
        if !same {
            return None;
        }
        // those of each copy come in the order they were laid
        let by_copy = |laid: &Laid| {
            let mut all = vec![vec![]; laid.copies.len().max(1)];
            for (i, press) in laid.dabs.iter().enumerate() {
                all.get_mut(press.dab.copy)?.push(i as u32);
            }
            Some(all)
        };
        let mut unlike = [vec![], vec![]];
        for (a, b) in by_copy(self)?.into_iter().zip(by_copy(o)?) {
            let both = a.iter().zip(&b);
            let same = both.take_while(|(a, b)| self.dabs[**a as usize] == o.dabs[**b as usize]);
            let same = same.count();
            unlike[0].extend(&a[same..]);
            unlike[1].extend(&b[same..]);
        }
        Some(unlike)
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
    /// strength, however slowly the hand went. `wider`: each dab counts as so much wider.
    pub(crate) fn covers<'a>(&self, dabs: impl Iterator<Item = &'a Press>, at: V3, out: Option<V3>, wider: f64) -> f64 {
        let (mut most, mut strong, mut thins) = (0f64, 0f64, 0.0);
        for press in dabs {
            if !press.is_near(at, wider.max(0.0)) {
                continue;
            }
            let at = if wider == 0.0 {
                at
            } else {
                let way = minus(at, press.dab.at);
                let far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
                let part = (1.0 - wider / far.max(1e-12)).max(0.0);
                std::array::from_fn(|k| press.dab.at[k] + part * way[k])
            };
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
            if strong >= 1.0 && thins == f64::INFINITY {
                return 1.0; // no more can lie there
            }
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
