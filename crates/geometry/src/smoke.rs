// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke as numbers: how thick it is at the corners of cells, and how it glows, in bricks, and only where there is any.

use crate::light_picture::packed;

/// Cells along each side of a brick.
pub const CELLS: usize = 8;
/// Corners along each side: neighbors both have those between them, so that a place needs only one brick.
pub const CORNERS: usize = CELLS + 1;
/// Of a whole brick, x first.
pub const IN_BRICK: usize = CORNERS * CORNERS * CORNERS;

/// Said for a brick that isn't there.
pub const NOTHING: u32 = u32::MAX;

/// How thick smoke is, from place to place, packed for the card. Lengths are cells.
#[derive(Clone, PartialEq)]
pub struct Smoke {
    bricks: [usize; 3],
    places: Vec<u32>,
    most: Vec<f32>,
    corners: Vec<u32>,
    fires: Vec<Fire>,
    glow: Vec<u32>,
}

/// Red, green and blue.
type Light = [f32; 3];

/// A brick with something in it.
pub struct Brick {
    most: f32,
    corners: Vec<u32>,
    /// Its parts that glow, and how all its corners do. None: nothing does.
    glow: Option<(Vec<Part>, Vec<u32>)>,
}

/// Its first cell in the brick, how many it is long, and how it glows on the whole.
type Part = ([usize; 3], usize, Light);

/// A cube of cells that glows, all in one brick. Small where one place in it is far brighter than others, so that whoever looks for light finds
/// it there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fire {
    /// Its first cell.
    pub at: [usize; 3],
    /// How many it is long.
    pub cells: usize,
    /// How it glows on the whole.
    pub mean: Light,
    /// Which of the bricks that glow it is in.
    pub glow: usize,
}

/// Adds the parts that glow of a cube of cells in a brick.
fn parts(glow: &[Light], at: [usize; 3], cells: usize, all: &mut Vec<Part>) {
    const PEAK: f32 = 3.0;
    let (mut mean, mut most) = (Light::default(), 0f32);
    for i in 0..(cells + 1).pow(3) {
        let c = [i % (cells + 1), i / (cells + 1) % (cells + 1), i / (cells + 1).pow(2)];
        let light = glow[(0..3).rev().fold(0, |i, k| i * CORNERS + at[k] + c[k])];
        // a corner on a side is half in it
        let share = c.iter().fold(1.0, |s, c| if c % cells == 0 { s * 0.5 } else { s }) / cells.pow(3) as f32;
        (0..3).for_each(|k| mean[k] += light[k] * share);
        most = most.max(light.iter().sum());
    }
    if most <= 0.0 {
        return;
    }
    if cells > 1 && most > PEAK * mean.iter().sum::<f32>() {
        let half = cells / 2;
        for i in 0..8 {
            parts(glow, std::array::from_fn(|k| at[k] + (i >> k & 1) * half), half, all);
        }
    } else {
        all.push((at, cells, mean));
    }
}

impl Brick {
    /// Of how thick it is at each corner, and how it glows there: how much light comes from each meter on a way through it. Less than nothing, or no number, counts as nothing. None without anything in it.
    pub fn of(thick: &[f32; IN_BRICK], glow: Option<&[Light; IN_BRICK]>) -> Option<Brick> {
        let clean = |t: f32| if t > 0.0 { t.min(1e12) } else { 0.0 };
        let most = thick.iter().fold(0f32, |m, t| m.max(clean(*t)));
        let part = |t: f32| (clean(t) / most.max(f32::MIN_POSITIVE) * 65535.0).round() as u32;
        let two = |two: &[f32]| part(two[0]) | two.get(1).map_or(0, |t| part(*t)) << 16;
        let glow = glow.and_then(|glow| {
            let glow = glow.map(|light| light.map(clean));
            let mut all = vec![];
            parts(&glow, [0; 3], CELLS, &mut all);
            (!all.is_empty()).then(|| (all, glow.map(packed).into()))
        });
        (most > 0.0 || glow.is_some()).then(|| Brick {
            most,
            corners: thick.chunks(2).map(two).collect(),
            glow,
        })
    }
}

impl std::fmt::Debug for Smoke {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a smoke of {} bricks in {:?}", self.most.len(), self.bricks)
    }
}

impl Smoke {
    /// So many bricks along each side, from all of them, x first.
    pub fn new(bricks: [usize; 3], all: impl IntoIterator<Item = Option<Brick>>) -> Smoke {
        let (mut places, mut most, mut corners) = (vec![], vec![], vec![]);
        let (mut fires, mut glow) = (vec![], vec![]);
        for brick in all.into_iter().take(bricks.iter().product()) {
            places.push(brick.as_ref().map_or(NOTHING, |_| most.len() as u32));
            if let Some(brick) = brick {
                most.push(brick.most);
                corners.extend(brick.corners);
                if let Some((parts, all)) = brick.glow {
                    let i = places.len() - 1;
                    let first = [i % bricks[0], i / bricks[0] % bricks[1], i / (bricks[0] * bricks[1])];
                    fires.extend(parts.into_iter().map(|(at, cells, mean)| Fire {
                        at: std::array::from_fn(|k| first[k] * CELLS + at[k]),
                        cells,
                        mean,
                        glow: glow.len() / IN_BRICK,
                    }));
                    glow.extend(all);
                }
            }
        }
        places.resize(bricks.iter().product(), NOTHING);
        Smoke {
            bricks,
            places,
            most,
            corners,
            fires,
            glow,
        }
    }

    pub fn bricks(&self) -> [usize; 3] {
        self.bricks
    }

    /// Of each brick, x first, which one of those that are there it is, or [`NOTHING`].
    pub fn places(&self) -> &[u32] {
        &self.places
    }

    /// The thickest in each that is there.
    pub fn most(&self) -> &[f32] {
        &self.most
    }

    /// Two to a number, from 0 to the thickest of their brick.
    pub fn corners(&self) -> &[u32] {
        &self.corners
    }

    /// All of it that glows.
    pub fn fires(&self) -> &[Fire] {
        &self.fires
    }

    /// How bricks that do glow at their corners, [`IN_BRICK`] numbers for each.
    pub fn glow(&self) -> &[u32] {
        &self.glow
    }

    pub fn is_empty(&self) -> bool {
        self.most.is_empty()
    }

    pub fn bytes(&self) -> usize {
        4 * (self.places.len() + self.most.len() + self.corners.len() + self.glow.len()) + size_of_val(&self.fires[..])
    }
}
