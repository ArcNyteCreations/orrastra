// SPDX-License-Identifier: GPL-3.0-or-later
//! The part being cut, and a cut as a person sets it: every number stays, and can be changed later.

use orrastra_field::{Edge, Join, Outline, Place, Recipe, Solid, Step};

/// How far a cutter reaches past the face it was drawn on, so no skin is left there.
const PAST: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Cut,
    /// Only a line along the outline.
    Groove,
    /// The other way: a block on the face.
    Raise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// On the face, `out` pointing away from the part.
    pub place: Place,
    pub kind: Kind,
    pub outline: Outline,
    pub half: [f32; 2],
    pub depth: f32,
    /// The edge between the cut and the face, or the top edge of a raised block.
    pub bevel: Edge,
    pub corner: Edge,
    /// Where the walls meet the floor, or a raised block meets the face.
    pub floor: Edge,
    /// Width of the line of a groove.
    pub width: f32,
    /// In degrees.
    pub turn: f32,
    pub copies: u32,
    pub spacing: f32,
}

impl Cut {
    /// What the cut does to the part. Edges too big for the cut are held back here and not in the cut itself, so they come
    /// back when it grows.
    pub fn step(&self) -> Step {
        let short = match self.outline {
            Outline::Box => self.half[0].min(self.half[1]),
            Outline::Circle => self.half[0],
            Outline::Sides(n) => self.half[0] * (std::f32::consts::PI / n as f32).cos(),
            _ => unreachable!("cuts are only made with the three above"),
        };
        let fit = |e: Edge, most: f32| Edge {
            size: e.size.min(most).max(0.0),
            ..e
        };
        let groove = self.kind == Kind::Groove;
        let floor = fit(
            self.floor,
            0.98 * self.depth.min(if groove { 0.5 * self.width } else { short }),
        );
        let bevel = fit(self.bevel, 0.98 * self.depth);
        let raise = self.kind == Kind::Raise;
        let (low, high) = if raise {
            (-PAST, self.depth)
        } else {
            (-self.depth, PAST + bevel.size)
        };
        Step {
            solid: Solid {
                place: self.turned(),
                outline: self.outline,
                half: self.half,
                corner: fit(self.corner, short),
                low,
                high,
                low_edge: if raise { Edge::SHARP } else { floor },
                high_edge: if raise { fit(bevel, 0.98 * short) } else { Edge::SHARP },
                wall: if groove { self.width } else { 0.0 },
                copies: self.copies,
                spacing: self.spacing,
                block: false,
            },
            join: if raise { Join::Add } else { Join::Cut },
            seam: if raise { self.floor } else { bevel },
        }
    }

    pub fn turned(&self) -> Place {
        self.place.turned(self.turn.to_radians())
    }

    /// Half the outline's size as drawn on the face.
    pub fn reach(&self) -> [f32; 2] {
        match self.outline {
            Outline::Box => self.half,
            _ => [self.half[0]; 2],
        }
    }
}

/// A made-up block to cut: flat faces, a round tower and a rounded bar. 400 mm long.
pub fn block() -> Vec<Step> {
    let up = |at| Place::on(at, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let round = |size| Edge { size, flat: false };
    let solid = |place, outline, half, corner, low, high, edge| Solid {
        place,
        outline,
        half,
        corner,
        low,
        high,
        low_edge: edge,
        high_edge: edge,
        wall: 0.0,
        copies: 1,
        spacing: 0.0,
        block: false,
    };
    let add = |solid, seam| Step {
        solid,
        join: Join::Add,
        seam,
    };
    let bevel = Edge { size: 3.0, flat: true };
    vec![
        add(
            solid(
                up([0.0; 3]),
                Outline::Box,
                [200.0, 130.0],
                round(24.0),
                -40.0,
                40.0,
                bevel,
            ),
            Edge::SHARP,
        ),
        add(
            solid(
                up([110.0, 0.0, 0.0]),
                Outline::Circle,
                [62.0; 2],
                Edge::SHARP,
                0.0,
                105.0,
                round(6.0),
            ),
            round(10.0),
        ),
        add(
            solid(
                Place::on([-200.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                Outline::Box,
                [90.0, 22.0],
                round(12.0),
                -20.0,
                30.0,
                round(4.0),
            ),
            round(6.0),
        ),
    ]
}

/// The block with these cuts.
pub fn recipe(cuts: &[Cut]) -> Recipe {
    let mut steps = block();
    steps.extend(cuts.iter().map(Cut::step));
    Recipe {
        steps,
        ..Recipe::default()
    }
}

/// The first `many` of 50 cuts of every kind, spread over the block as someone making a sci-fi panel might.
pub fn example(many: usize) -> Vec<Cut> {
    let top = |x: f32, y: f32| Place::on([x, y, 40.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let front = |x: f32, z: f32| Place::on([x, -130.0, z], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]);
    let small = Edge { size: 0.8, flat: true };
    let cut = |place, outline, half, depth| Cut {
        place,
        kind: Kind::Cut,
        outline,
        half,
        depth,
        bevel: small,
        corner: Edge { size: 3.0, flat: false },
        floor: Edge::SHARP,
        width: 1.5,
        turn: 0.0,
        copies: 1,
        spacing: 10.0,
    };
    let mut all = vec![
        cut(top(-95.0, 0.0), Outline::Box, [75.0, 95.0], 6.0),
        Cut {
            kind: Kind::Groove,
            depth: 3.0,
            ..cut(top(0.0, 0.0), Outline::Box, [190.0, 120.0], 3.0)
        },
        Cut {
            place: Place::on([110.0, 0.0, 105.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            ..cut(top(0.0, 0.0), Outline::Circle, [45.0; 2], 30.0)
        },
        Cut {
            copies: 9,
            spacing: 14.0,
            corner: Edge {
                size: 99.0,
                flat: false,
            },
            ..cut(front(-60.0, 0.0), Outline::Box, [3.0, 24.0], 18.0)
        },
    ];
    for i in 0..46 {
        let (column, row) = ((i % 8) as f32, (i / 8) as f32);
        let place = Place::on(
            [-156.0 + 17.4 * column, -77.0 + 30.0 * row, 34.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        );
        let size = 5.0 + (i * 7 % 5) as f32 * 0.5;
        all.push(match i % 5 {
            0 => cut(place, Outline::Circle, [size; 2], 12.0),
            1 => cut(place, Outline::Sides(6), [size; 2], 8.0),
            2 => Cut {
                kind: Kind::Groove,
                width: 1.0,
                ..cut(place, Outline::Box, [size, size + 5.0], 1.5)
            },
            3 => Cut {
                kind: Kind::Raise,
                ..cut(place, Outline::Box, [size, size + 4.0], 5.0)
            },
            _ => Cut {
                turn: 30.0,
                floor: Edge { size: 1.5, flat: false },
                ..cut(place, Outline::Box, [size, size + 3.0], 9.0)
            },
        });
    }
    all.truncate(many);
    all
}
