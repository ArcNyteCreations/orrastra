// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutters in the ring: a shape with settings to start from.

use orrastra_field::{Edge, Outline, Place};

use crate::part::{Cut, Kind};

pub struct Setup {
    pub name: &'static str,
    kind: Kind,
    outline: Outline,
    corner: f32,
    depth: f32,
    copies: u32,
}

const fn setup(name: &'static str, kind: Kind, outline: Outline, corner: f32, depth: f32, copies: u32) -> Setup {
    Setup {
        name,
        kind,
        outline,
        corner,
        depth,
        copies,
    }
}

/// Round from the top, clockwise.
pub const SETUPS: [Setup; 8] = [
    setup("Box", Kind::Cut, Outline::Box, 0.0, 10.0, 1),
    setup("Rounded box", Kind::Cut, Outline::Box, 6.0, 10.0, 1),
    setup("Slot", Kind::Cut, Outline::Box, 1000.0, 10.0, 1),
    setup("Circle", Kind::Cut, Outline::Circle, 0.0, 10.0, 1),
    setup("Six sides", Kind::Cut, Outline::Sides(6), 0.0, 10.0, 1),
    setup("Panel line", Kind::Groove, Outline::Box, 6.0, 2.0, 1),
    setup("Vent", Kind::Cut, Outline::Box, 1000.0, 10.0, 6),
    setup("Raised block", Kind::Raise, Outline::Box, 3.0, 10.0, 1),
];

impl Setup {
    /// The cut that a drag over the face from `a` to `b` draws, both as seen from `place`. A box goes from corner to
    /// corner, or from its middle with `middle`; the round ones always go from their middle. `even` makes a box square.
    pub fn drawn(&self, place: Place, a: [f32; 2], b: [f32; 2], even: bool, middle: bool) -> Cut {
        let mut to = [b[0] - a[0], b[1] - a[1]];
        if even {
            let most = to[0].abs().max(to[1].abs());
            to = to.map(|x| most.copysign(x));
        }
        let boxed = self.outline == Outline::Box;
        let (at, mut half) = if !boxed {
            (a, [to[0].hypot(to[1]); 2])
        } else if middle {
            (a, to.map(f32::abs))
        } else {
            ([a[0] + 0.5 * to[0], a[1] + 0.5 * to[1]], to.map(|x| 0.5 * x.abs()))
        };
        half = half.map(|x| x.max(0.05));
        let (mut at, mut spacing) = ([at[0], at[1], 0.0], 2.5 * half[0]);
        if self.copies > 1 {
            // the drag covers all of them, with gaps as wide as the cuts
            let wide = half[0];
            half[0] = wide / (2 * self.copies - 1) as f32;
            spacing = 4.0 * half[0];
            at[0] -= wide - half[0];
        }
        Cut {
            place: Place {
                at: place.outside(at),
                ..place
            },
            kind: self.kind,
            outline: self.outline,
            half,
            depth: self.depth,
            bevel: Edge { size: 0.5, flat: true },
            corner: Edge {
                size: self.corner,
                flat: false,
            },
            floor: Edge::SHARP,
            width: 1.5,
            turn: 0.0,
            copies: self.copies,
            spacing,
        }
    }
}
