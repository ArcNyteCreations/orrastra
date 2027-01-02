// SPDX-License-Identifier: GPL-3.0-or-later
//! From the points of a stroke to its dabs: how big, how strong and turned which way each is, and where its copies lie.

use std::f64::consts::{FRAC_PI_4, SQRT_2, TAU};
use std::ops::{Bound, RangeBounds};
use std::sync::Arc;

use orrastra_scene::{Matrix, STILL, Turn, V3, after, back, flipped, minus, plus, unit, way};

use crate::stroke::on_grid;
use crate::{Brush, Curve, Point, Stroke};

/// One touch of the brush. What it does there is for sculpting, painting or hair to say.
#[derive(Clone, Debug, PartialEq)]
pub struct Dab {
    /// The point of the stroke it lies at.
    pub point: usize,
    /// Which of the mirrored and turned copies it is. 0 is the one under the hand.
    pub copy: usize,
    /// Its middle, in the shape's own space.
    pub at: V3,
    /// Turns a way in the shape's space into the brush's own, in meters of the world: along the tip, across it, and out of the
    /// surface.
    pub frame: Turn,
    /// The way to the person's eye, in the brush's own space.
    pub toward: V3,
    /// In meters of the world.
    pub radius: f64,
    /// The most one stroke does to a place, unless the brush accumulates.
    pub strength: f64,
    /// How much of the strength this dab lays, before `share`.
    pub flow: f64,
    /// What part of it falls to each dab, because they lie over each other. All the dabs that go over a place add up to 1.
    pub share: f64,
    pub hardness: f64,
    tip: Arc<Tip>,
}

/// What all dabs of a stroke have in common.
#[derive(Debug, PartialEq)]
struct Tip {
    roundness: f64,
    /// How wide it is, as a part of its length.
    width: f64,
    through: bool,
    falloff: Falloff,
    /// What faces away further than this is left alone, in degrees.
    front: Option<f64>,
}

#[derive(Debug, PartialEq)]
enum Falloff {
    Smooth,
    Sphere,
    Root,
    Sharp,
    Linear,
    Constant,
    Curve(Curve),
}

impl Falloff {
    fn of(brush: &Brush) -> Falloff {
        match brush.get("falloff").text() {
            Some("sphere") => Falloff::Sphere,
            Some("root") => Falloff::Root,
            Some("sharp") => Falloff::Sharp,
            Some("linear") => Falloff::Linear,
            Some("constant") => Falloff::Constant,
            Some("curve") => Falloff::Curve(brush.curve("falloff_curve")),
            _ => Falloff::Smooth,
        }
    }

    /// From 1 in the middle to 0 at the rim, where `t` is 1.
    fn at(&self, t: f64) -> f64 {
        match self {
            _ if t >= 1.0 => 0.0,
            Falloff::Smooth => 1.0 - t * t * (3.0 - 2.0 * t),
            Falloff::Sphere => (1.0 - t * t).sqrt(),
            Falloff::Root => 1.0 - t.sqrt(),
            Falloff::Sharp => (1.0 - t) * (1.0 - t),
            Falloff::Linear => 1.0 - t,
            Falloff::Constant => 1.0,
            Falloff::Curve(curve) => curve.at(t),
        }
    }

    /// All of it from the middle to the rim.
    fn whole(&self) -> f64 {
        match self {
            Falloff::Smooth | Falloff::Linear => 0.5,
            Falloff::Sphere => FRAC_PI_4,
            Falloff::Root | Falloff::Sharp => 1.0 / 3.0,
            Falloff::Constant => 1.0,
            Falloff::Curve(curve) => (0..64).map(|i| curve.at((f64::from(i) + 0.5) / 64.0)).sum::<f64>() / 64.0,
        }
    }
}

impl Tip {
    /// How far out a place of the tip's plane is: 1 at the rim, whatever its shape.
    fn out(&self, [x, y]: [f64; 2]) -> f64 {
        let (a, b) = (x.abs(), y.abs() / self.width);
        let (long, short) = if a > b { (a, b) } else { (b, a) };
        let straight = 1.0 - self.roundness;
        if short <= long * straight {
            return long;
        }
        // in the round of a corner: how much smaller a tip has this place on its rim
        let (sum, both) = (straight * (a + b), a * a + b * b);
        let grows = 2.0 * straight * straight - self.roundness * self.roundness;
        both / (sum + (sum * sum - grows * both).max(0.0).sqrt())
    }
}

impl Dab {
    /// How much of it reaches this place of the shape, from 0 to 1. Programs for the card are held to this.
    pub fn reaches(&self, at: V3) -> f64 {
        let [x, y, z] = way(&self.frame, minus(at, self.at)).map(|x| x / self.radius);
        let z = if self.tip.through { 0.0 } else { z };
        let round = x * x + y * y + z * z;
        // no tip reaches beyond its own corner
        if round > 2.0 {
            return 0.0;
        }
        let far = if self.tip.roundness == 1.0 && self.tip.width == 1.0 {
            round.sqrt()
        } else {
            self.tip.out([x, y]).hypot(z)
        };
        if far <= self.hardness {
            1.0
        } else if far >= 1.0 {
            0.0
        } else {
            self.tip.falloff.at((far - self.hardness) / (1.0 - self.hardness))
        }
    }

    /// Whether it can reach anything at most this far from a place, in the shape's own space. Sometimes it says so where it can't.
    pub fn reaches_near(&self, at: V3, far: f64) -> bool {
        let wide = self.frame.iter().flatten().map(|x| x * x).sum::<f64>().sqrt();
        let [x, y, z] = way(&self.frame, minus(at, self.at));
        let most = self.radius * if self.tip.roundness < 1.0 { SQRT_2 } else { 1.0 } + far * wide;
        x * x + y * y <= most * most && (self.tip.through || z.abs() <= most)
    }

    /// How far from its middle it can reach at most, in the shape's own space.
    pub fn reach(&self) -> f64 {
        let Some(back) = back(&self.frame).filter(|_| !self.tip.through) else {
            return f64::INFINITY;
        };
        let wide = back.iter().flatten().map(|x| x * x).sum::<f64>().sqrt();
        self.radius * if self.tip.roundness < 1.0 { SQRT_2 } else { 1.0 } * wide
    }

    /// How much of it counts where the shape faces this way, because of *Front Faces Only*.
    pub fn faces(&self, out: V3) -> f64 {
        const FADES: f64 = 10.0; // degrees
        let Some(front) = self.tip.front else { return 1.0 };
        // what faces out goes by the turned inverse, or a flattened object would face the wrong way
        let out = back(&self.frame).and_then(|back| unit(way(&flipped(&back), out)));
        let Some(out) = out else { return 0.0 };
        let away = dot(out, self.toward).clamp(-1.0, 1.0).acos().to_degrees();
        ((front - away) / FADES).clamp(0.0, 1.0)
    }

    /// The same where what it lies on went there. None where nothing could be found again, because that was made flat.
    pub fn moved(&self, by: &Matrix) -> Option<Dab> {
        Some(Dab {
            at: by.point(self.at),
            frame: after(&self.frame, &back(&by.turn)?),
            ..self.clone()
        })
    }

    /// The step in the shape's space that goes one meter of the world out of the brush.
    pub fn out(&self) -> V3 {
        let back = back(&self.frame).expect("a stroke lies on something with a size");
        way(&back, [0.0, 0.0, 1.0])
    }
}

/// What a brush is at one point.
pub(crate) struct Rules {
    pub spacing: f64,
    sized: Option<Curve>,
    stronger: Option<Curve>,
    flows: Option<Curve>,
    harder: Option<Curve>,
    apart: Option<Curve>,
    scatters: Option<Curve>,
}

impl Rules {
    pub fn of(brush: &Brush) -> Rules {
        let curve = |switch: &str| brush.is(switch).then(|| brush.curve(&format!("{switch}_curve")));
        Rules {
            spacing: brush.number("spacing"),
            sized: curve("pressure_size"),
            stronger: curve("pressure_strength"),
            flows: curve("pressure_flow"),
            harder: curve("pressure_hardness"),
            apart: curve("pressure_spacing"),
            scatters: curve("pressure_place"),
        }
    }

    /// Never nothing: such a dab would have no middle and no rim.
    fn size(&self, pressure: f64) -> f64 {
        by(&self.sized, pressure).max(0.001)
    }

    /// From a dab to the next, as a part of the radius it has there.
    fn apart(&self, pressure: f64) -> f64 {
        (self.spacing * by(&self.apart, pressure)).max(0.01)
    }

    /// The same in meters, for a brush with this radius before pressure.
    pub fn next(&self, radius: f64, pressure: f64) -> f64 {
        radius * self.size(pressure) * self.apart(pressure)
    }
}

fn by(curve: &Option<Curve>, pressure: f64) -> f64 {
    curve.as_ref().map_or(1.0, |c| c.at(pressure))
}

/// What a chance decides. The numbers go into it, so they stay as they are.
#[derive(Clone, Copy)]
enum Chance {
    Far = 0,
    Around = 1,
    Size = 2,
    Strength = 3,
    Angle = 4,
}

/// From 0 to 1, the same on every PC (splitmix64).
fn chance(seed: u32, dab: u64, what: Chance) -> f64 {
    let mut x = (u64::from(seed) << 32 | u64::from(seed)) ^ dab.wrapping_mul(8) ^ what as u64;
    for _ in 0..2 {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
    }
    (x >> 11) as f64 / (1_u64 << 53) as f64
}

impl Stroke {
    /// The dabs of these points, each followed by its copies. They are the same whether asked for at once or point by point
    /// while the hand goes on, as far as [`crate::Laying::ready`] says. There can be a thousand for each point, so a long
    /// stroke is asked for a part at a time.
    pub fn dabs(&self, points: impl RangeBounds<usize>) -> Vec<Dab> {
        let from = match points.start_bound() {
            Bound::Included(i) => *i,
            Bound::Excluded(i) => i + 1,
            Bound::Unbounded => 0,
        };
        let to = match points.end_bound() {
            Bound::Included(i) => i + 1,
            Bound::Excluded(i) => *i,
            Bound::Unbounded => usize::MAX,
        };
        let to = to.min(self.points.len());
        if from >= to {
            return vec![];
        }
        let left = &self.points[from..to];
        let brush = &self.brush;
        let number = |id| brush.number(id);
        let rules = Rules::of(brush);
        let tip = Arc::new(Tip {
            roundness: number("roundness"),
            width: number("flatness"),
            through: brush.has("reach", "through"),
            falloff: Falloff::of(brush),
            front: brush.is("front_only").then(|| number("front_angle")),
        });
        let whole = tip.falloff.whole();
        let turns = brush.get("turns");
        let anchored = brush.has("method", "anchored");
        // only dabs that follow each other at the spacing share a place
        let shares = brush.is("even") && ["space", "airbrush", "line"].iter().any(|m| brush.has("method", m));
        let per_stroke = brush.has("random_per", "stroke");
        let (dash, drawn) = (number("dash") as usize, number("dash_share"));
        // a short one draws something too
        let drawn = ((dash as f64 * drawn).round() as usize).max(usize::from(drawn > 0.0));
        let world_back = back(&self.world).expect("a stroke lies on something with a size");
        let facing = flipped(&world_back);
        let copies = self.copies();
        let mut dabs = Vec::with_capacity(left.len() * copies.len());
        let mut goes = self.goes_at(from);
        for (i, point) in left.iter().enumerate().map(|(i, p)| (from + i, p)) {
            if i > from {
                goes = self.step(i - 1, i).or(goes);
            }
            if dash > 0 && i % dash >= drawn {
                continue;
            }
            let chance = |what: Chance| {
                let own = !per_stroke || matches!(what, Chance::Far | Chance::Around);
                chance(self.seed, if own { i as u64 + 1 } else { 0 }, what)
            };
            let pressure = point.pressure;
            let toward = self.toward(point);
            let pen = self.pen(point, toward);
            let skin = unit(way(&facing, point.out)).unwrap_or(toward);
            let out = if tip.through {
                toward
            } else {
                let lean = number("lean");
                unit(plus(skin.map(|x| x * (1.0 - lean)), pen.map(|x| x * lean))).unwrap_or(skin)
            };
            let on_tip = |w: V3| on_plane(w, out);
            let seen = on_tip(self.eye.right)
                .or_else(|| on_tip(toward))
                .unwrap_or_else(|| any(out));
            let mut along = match turns.text() {
                Some("stroke") => goes.and_then(on_tip).unwrap_or(seen),
                // upright it leans nowhere
                Some("tilt") if dot(pen, toward) < 0.9998 => on_tip(minus(pen, toward)).unwrap_or(seen),
                _ => seen,
            };
            let mut turn = number("angle") + (chance(Chance::Angle) - 0.5) * number("random_angle");
            if anchored || turns.text() == Some("pen") {
                turn += point.turn;
            }
            if turn != 0.0 {
                let (sin, cos) = turn.to_radians().sin_cos();
                let side = across(out, along);
                along = std::array::from_fn(|i| along[i] * cos + side[i] * sin);
            }
            let tip_way: Turn = [along, across(out, along), out];
            let radius = point.radius * rules.size(pressure);
            let hardness = (number("hardness") * by(&rules.harder, pressure)).min(1.0);
            let share = if shares {
                // how long the tip is the way the stroke goes
                let long = goes.and_then(on_tip).map_or(1.0, |goes| {
                    let [x, y, _] = way(&tip_way, goes);
                    1.0 / tip.out([x, y])
                });
                let over = 2.0 * long * (hardness + (1.0 - hardness) * whole);
                (point.apart / radius / over).min(1.0)
            } else {
                1.0
            };
            let mut at = point.at;
            let far = number("random_place") * by(&rules.scatters, pressure);
            if far > 0.0 {
                let (sin, cos) = (chance(Chance::Around) * TAU).sin_cos();
                let far = far * radius * chance(Chance::Far).sqrt();
                let side = across(out, along);
                let step = std::array::from_fn(|i| (along[i] * cos + side[i] * sin) * far);
                at = on_grid(plus(at, way(&world_back, step)));
            }
            let lies = dot(pen, toward).clamp(-1.0, 1.0).acos().to_degrees() / 90.0;
            let strength = number("strength")
                * by(&rules.stronger, pressure)
                * (1.0 - number("tilt_strength") * lies)
                * (1.0 - number("random_strength") * chance(Chance::Strength));
            let radius = radius * (1.0 - number("random_size") * chance(Chance::Size)).max(0.001);
            let frame = after(&tip_way, &self.world);
            for (copy, lies) in copies.iter().enumerate() {
                dabs.push(Dab {
                    point: i,
                    copy,
                    at: lies.place(at),
                    frame: after(&frame, &lies.back()),
                    toward: way(&tip_way, toward),
                    radius,
                    strength,
                    flow: number("flow") * by(&rules.flows, pressure),
                    share,
                    hardness,
                    tip: tip.clone(),
                });
            }
        }
        dabs
    }

    /// From this place to the eye, one long.
    fn toward(&self, point: &Point) -> V3 {
        let at = self.eye.at.and_then(|eye| unit(way(&self.world, minus(eye, point.at))));
        at.unwrap_or(self.eye.toward)
    }

    /// From the tip of the pen to its other end, one long.
    fn pen(&self, point: &Point, toward: V3) -> V3 {
        let up = across(self.eye.toward, self.eye.right);
        // flat on the screen it would lean without end
        let [x, y] = point.tilt.map(|t| t.clamp(-89.0, 89.0).to_radians().tan());
        let pen = std::array::from_fn(|i| toward[i] + self.eye.right[i] * x + up[i] * y);
        unit(pen).unwrap_or(toward)
    }

    /// The way from one point to another in the world, if there is one.
    fn step(&self, from: usize, to: usize) -> Option<V3> {
        unit(way(&self.world, minus(self.points[to].at, self.points[from].at)))
    }

    /// The way the stroke goes at a point: from the last other place to it. At the start, to the first other place.
    fn goes_at(&self, i: usize) -> Option<V3> {
        let before = (0..i).rev().find_map(|j| self.step(j, j + 1));
        before.or_else(|| (i + 1..self.points.len()).find_map(|j| self.step(j - 1, j)))
    }

    /// Whether the stroke has gone anywhere yet.
    pub(crate) fn goes(&self) -> bool {
        self.goes_at(0).is_some()
    }

    /// Where its mirrored and turned copies lie, from the one under the hand: [`Dab::copy`] is a place in it.
    pub fn sides(&self) -> Vec<Matrix> {
        let all = self.copies().into_iter();
        let one = |copy: Copy| Matrix {
            turn: flipped(&copy.back()),
            at: copy.place([0.0; 3]),
        };
        all.map(one).collect()
    }

    fn copies(&self) -> Vec<Copy> {
        let (axis, count) = self.symmetry.around;
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let count = count.max(1);
        // two mirrors along the axis are half a turn: where that is there too, half the turns lay everything once
        let halves = self.symmetry.mirror[a] && self.symmetry.mirror[b] && count.is_multiple_of(2);
        let mut all: Vec<Copy> = vec![];
        for k in 0..if halves { count / 2 } else { count } {
            let (sin, cos) = (TAU * f64::from(k) / f64::from(count)).sin_cos();
            let mut turn = STILL;
            if k > 0 {
                (turn[a][a], turn[a][b], turn[b][a], turn[b][b]) = (cos, -sin, sin, cos);
            }
            for sides in 0..8_u8 {
                let flips = [0, 1, 2].map(|i| sides >> i & 1 == 1);
                if (0..3).any(|i| flips[i] && !self.symmetry.mirror[i]) {
                    continue;
                }
                all.push(Copy {
                    turn,
                    flips,
                    origin: on_grid(self.symmetry.origin),
                });
            }
        }
        all
    }
}

/// Turned about the axis, then mirrored.
struct Copy {
    turn: Turn,
    flips: [bool; 3],
    origin: V3,
}

impl Copy {
    fn place(&self, at: V3) -> V3 {
        let o = self.origin;
        let at = if self.turn == STILL {
            at
        } else {
            on_grid(plus(way(&self.turn, minus(at, o)), o))
        };
        // on the grid this is exact, and so are both sides to each other
        std::array::from_fn(|i| if self.flips[i] { 2.0 * o[i] - at[i] } else { at[i] })
    }

    /// From a step in the copy to the same step in the one under the hand.
    fn back(&self) -> Turn {
        let back = flipped(&self.turn);
        std::array::from_fn(|r| std::array::from_fn(|c| if self.flips[c] { -back[r][c] } else { back[r][c] }))
    }
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn across(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

/// What of a way lies in the plane that faces `out`. None when next to nothing does.
fn on_plane(w: V3, out: V3) -> Option<V3> {
    let up = dot(w, out);
    let flat = std::array::from_fn(|i| w[i] - up * out[i]);
    (dot(flat, flat) > 1e-9).then(|| unit(flat)).flatten()
}

/// Some way in that plane.
fn any(out: V3) -> V3 {
    let least = (0..3)
        .min_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()))
        .unwrap_or(0);
    on_plane(STILL[least], out).unwrap_or(STILL[0])
}
