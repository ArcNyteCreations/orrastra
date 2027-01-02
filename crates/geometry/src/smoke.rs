// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke as numbers: how thick it is at the corners of cells, in bricks, and only where there is any.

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
}

/// A brick with something in it.
pub struct Brick {
    most: f32,
    corners: Vec<u32>,
}

impl Brick {
    /// Of how thick it is at each corner. Less than nothing, or no number, counts as nothing. None without anything in it.
    pub fn of(thick: &[f32; IN_BRICK]) -> Option<Brick> {
        let clean = |t: f32| if t > 0.0 { t.min(1e12) } else { 0.0 };
        let most = thick.iter().fold(0f32, |m, t| m.max(clean(*t)));
        let part = |t: f32| (clean(t) / most * 65535.0).round() as u32;
        let two = |two: &[f32]| part(two[0]) | two.get(1).map_or(0, |t| part(*t)) << 16;
        (most > 0.0).then(|| Brick {
            most,
            corners: thick.chunks(2).map(two).collect(),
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
        for brick in all.into_iter().take(bricks.iter().product()) {
            places.push(brick.as_ref().map_or(NOTHING, |_| most.len() as u32));
            if let Some(brick) = brick {
                most.push(brick.most);
                corners.extend(brick.corners);
            }
        }
        places.resize(bricks.iter().product(), NOTHING);
        Smoke {
            bricks,
            places,
            most,
            corners,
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

    pub fn is_empty(&self) -> bool {
        self.most.is_empty()
    }

    pub fn bytes(&self) -> usize {
        4 * (self.places.len() + self.most.len() + self.corners.len())
    }
}
