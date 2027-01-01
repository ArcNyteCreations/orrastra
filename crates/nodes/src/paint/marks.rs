// SPDX-License-Identifier: GPL-3.0-or-later
//! What a tool leaves in metal: brushed, turned, milled and weld marks.

use orrastra_geometry::vector::{cross, dot, plus, unit};
use orrastra_geometry::{Compare, Formula, Math};

use super::{grain, ground, seed};
use crate::Call;
use crate::values::mixed;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pattern {
    /// Brushed one way.
    Linear,
    /// Rings around an axis.
    Turned,
    /// Arcs of a cutter that moves on.
    Milled,
    /// Ripples of a weld.
    Weld,
}

pub(super) struct Marks {
    pattern: Pattern,
    /// Waves of one height, not brushing by chance.
    even: bool,
    axis: [f64; 3],
    /// The way the cutter or the weld goes on, and what lies square to that and to the tool.
    feed: [f64; 3],
    aside: [f64; 3],
    center: [f64; 3],
    radius: f64,
    /// From one mark to the next.
    pitch: f64,
    /// How far one goes on.
    streak: f64,
    jitter: f64,
    bands: f64,
    band: f64,
    seed: u32,
}

impl Marks {
    pub fn of(call: &Call) -> Marks {
        let pattern = match call.word("pattern") {
            "turned" => Pattern::Turned,
            "milled" => Pattern::Milled,
            "weld" => Pattern::Weld,
            _ => Pattern::Linear,
        };
        let axis = unit(call.numbers("axis"), [1.0, 0.0, 0.0]);
        let square = |to: [f64; 3]| {
            let other = if to[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            unit(cross(other, to), [1.0, 0.0, 0.0])
        };
        let [feed, aside] = match pattern {
            Pattern::Milled => {
                let feed = call.numbers("feed");
                let feed = unit(plus(feed, axis, -dot(feed, axis)), square(axis));
                [feed, cross(axis, feed)]
            }
            Pattern::Weld => [axis, square(axis)],
            _ => [square(axis), cross(axis, square(axis))],
        };
        Marks {
            pattern,
            even: match call.word("profile") {
                "auto" => matches!(pattern, Pattern::Milled | Pattern::Weld),
                profile => profile == "periodic",
            },
            axis,
            feed,
            aside,
            center: call.numbers("centre"),
            radius: call.number("radius"),
            pitch: call.number("pitch"),
            streak: call.number("streak"),
            jitter: call.number("jitter"),
            bands: call.number("bands"),
            band: call.number("band"),
            seed: seed(call),
        }
    }

    /// How far across the marks a place is, in marks, and how far along them, in streaks; and the way that goes across them.
    fn frame(&self, place: &Formula) -> [Formula; 2] {
        let from = place - Formula::vector(self.center);
        let [axis, feed, aside] = [self.axis, self.feed, self.aside].map(Formula::vector);
        match self.pattern {
            Pattern::Linear => {
                let [a, b] = [&feed, &aside].map(|way| from.dot(way) / self.pitch);
                [Formula::join([a, b, from.dot(&axis) / self.streak]), feed]
            }
            Pattern::Turned => {
                let up = from.dot(&axis);
                let out = &from - &axis * &up;
                let far = ground::vector(out.clone()).length();
                let rings = Formula::join([&far / self.pitch, up / self.pitch, 0.0.into()]);
                [rings + from / self.streak, out / far.max(1e-12) + axis]
            }
            Pattern::Milled | Pattern::Weld => {
                let (x, side) = (from.dot(&feed), from.dot(&aside));
                let root = (self.radius * self.radius - &side * &side).max(0.0).math(Math::Root);
                let other = Formula::vector(cross(self.feed, self.aside));
                let q = [
                    (x - &root) / self.pitch,
                    &side / self.streak,
                    from.dot(&other) / self.streak,
                ];
                let slope = root
                    .is(Compare::Greater, 1e-9)
                    .choose(&(&side / root.max(1e-9)), &0.0.into());
                [Formula::join(q), feed + aside * slope]
            }
        }
    }

    /// How high the marks are, -0.5 to 0.5.
    fn relief(&self, q: &Formula) -> Formula {
        let by = |x: f64, y: f64, z: f64| q * Formula::vector([x, y, z]);
        let marks = match self.even {
            true => {
                let sway = grain(&by(0.25, 1.0, 1.0), self.seed) - 0.5;
                let turn = (q.pick(0) + sway * self.jitter) * std::f64::consts::TAU;
                turn.math(Math::Cosine) * 0.5
            }
            false => {
                let fine = grain(&(by(2.0, 2.0, 2.0) + 7.1), self.seed.wrapping_add(1));
                grain(q, self.seed) * 0.65 + fine * 0.35 - 0.5
            }
        };
        if self.bands == 0.0 {
            return marks;
        }
        let wide = 1.0 / self.band;
        let bands = grain(&(by(wide, wide, 1.0) + 3.3), self.seed.wrapping_add(2)) - 0.5;
        mixed(&marks, &bands, &self.bands.into())
    }

    /// 0 to 1, 1 between two marks.
    pub fn height(&self) -> Formula {
        self.relief(&self.frame(&ground::place())[0]) + 0.5
    }

    /// The way the marks go, along the surface.
    pub fn along(&self) -> Formula {
        let place = ground::place();
        let way = match self.pattern {
            Pattern::Turned => {
                let from = place - Formula::vector(self.center);
                ground::along(&Formula::vector(self.axis).cross(&ground::vector(from)))
            }
            _ => ground::facing().cross(&ground::vector(self.frame(&place)[1].clone())),
        };
        way.unit()
    }

    /// Which way the surface faces with the marks in it. At a strength of 1 a mark is about as deep as it is wide.
    pub fn normal(&self, strength: f64) -> Formula {
        let (n, place) = (ground::facing(), ground::place());
        let across = self.along().cross(&n).unit();
        let near = 0.25 * self.pitch;
        let [a, b] = [near, -near].map(|far| self.relief(&self.frame(&(&place + &across * far))[0]));
        let slope = (a - b) / (2.0 * near) * self.pitch;
        ground::vector(n - across * (slope * strength)).unit()
    }
}
