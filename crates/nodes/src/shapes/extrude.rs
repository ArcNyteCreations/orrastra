// SPDX-License-Identifier: GPL-3.0-or-later
//! Flat faces pulled out of a shape or pushed into it, the whole of each or with a rim left around it. All of it is one step, so it
//! stays changeable, and it goes along with the faces.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{
    Bend, Contour, Ends, Face, Gauge, Operation, Pulled, Rim, RimSide, Rims, Seam, Shape, ShapeKind, dot, long,
    outline, scale, sub,
};

use super::arcs::round;
use super::beneath::Beneath;
use super::cut::{OFF, OVER, air, over};
use super::move_faces::{Hinge, planes};
use super::outline::corner_limit;
use super::{P3, shape, straight};
use crate::{Anchor, Call, Data};

type P2 = [f64; 2];

type Solids = Vec<Arc<Shape>>;

/// What is left at the least of a part that is pushed away as a whole.
const LEFT: f64 = 1e-3;
/// Nothing stands over it.
const FREE: f64 = f64::INFINITY;
/// Two walls that face nearly this way count as square.
pub(super) const SQUARE: f64 = 0.01;
/// So many places around a face are looked at, or along a side as long as all of it.
const LOOKS: usize = 24;
/// So much of a face's size a pocket goes out over its open sides, or a wall of no thickness would be left there. Little, as it takes that
/// much of something thin beside it that no look met.
const BESIDE: [f64; 2] = [2e-3, 2e-4];
/// The same over sides where the whole part ends: from afar the view takes half a pixel for the surface, and a gap of that for a wall.
const WELL_OVER: f64 = 2e-2;

pub(super) fn extrude(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let far = call.number("distance");
    let picked = call.setting("faces").list().unwrap_or_default();
    // one that a script or a later build wrote in another way costs only itself
    let picked: Vec<_> = picked.iter().filter_map(|p| Anchor::read(p).ok()).collect();
    let mut all: Vec<Arc<Rims>> = vec![];
    let with: Vec<Face> = picked.iter().map(|p| p.handle.of[0].clone()).collect();
    for anchor in picked.iter().filter(|_| far != 0.0) {
        let Some(rims) = of.rims(&anchor.handle.of[0], anchor.rest, anchor.at, &with) else {
            continue;
        };
        // two that lie flush and touch are one face already
        if !all.iter().any(|known| is_same(known, &rims)) {
            all.push(rims);
        }
    }
    if call.number("inset") == 0.0
        && let Some(made) = beneath(call, &of, &picked, all.len(), far)
    {
        return Ok(vec![Data::Field(made)]);
    }
    Ok(vec![Data::Field(extruded(call, &of, &all, &with, far))])
}

/// Faces that go out or in as a whole go beneath what came after them. So the bevels around them are where they are then, or a round
/// corner would end in a square one, and a pocket is gone where the face goes in farther than that is deep. None when there is nothing of
/// that, or something would be lost.
fn beneath(call: &Call, of: &Arc<Shape>, picked: &[Anchor], many: usize, far: f64) -> Option<Arc<Shape>> {
    let all = planes(of, picked, far, [0.0; 2], Hinge::Middle);
    let leans = |is_hole: bool| {
        let rims = all.iter().flat_map(|face| &face.rims.all);
        let mut sides = rims.filter(|rim| rim.is_hole == is_hole).flat_map(|rim| &rim.sides);
        sides.any(|side| side.leans.abs() > SQUARE)
    };
    let beneath = Beneath::of(of, &all, far < 0.0 || leans(true), far < 0.0)?;
    // a bevel is not found again beside a wall that leans, as what comes out stands straight. A pocket that leans goes on only beneath
    let stays = leans(false) && (!leans(true) || beneath.has_bevels());
    if all.len() < many || stays || beneath.loses(&all) {
        return None;
    }
    let lower = beneath.lower(of, &all)?;
    let rims: Vec<_> = lower.iter().map(|face| face.rims.clone()).collect();
    let with: Vec<_> = lower.iter().flat_map(|face| face.faces.iter().cloned()).collect();
    Some(beneath.again(extruded(call, beneath.base, &rims, &with, far), &all))
}

fn extruded(call: &Call, of: &Arc<Shape>, all: &[Arc<Rims>], with: &[Face], far: f64) -> Arc<Shape> {
    let faces: Vec<&Face> = with.iter().collect();
    let gauge = OnceCell::new();
    let bodies = all.iter().flat_map(|rims| {
        let one = One {
            call,
            of,
            gauge: &gauge,
            rims,
            beside: if call.on("together") { &faces } else { &[] },
            inset: call.number("inset"),
            grows: None,
            holds: 0.0,
        };
        if far > 0.0 { one.pulled(far) } else { one.pushed(-far) }
    });
    let b: Vec<_> = bodies.collect();
    let how = if far > 0.0 {
        Operation::Union
    } else {
        Operation::Subtract
    };
    match b.is_empty() {
        true => of.clone(),
        false => joined(call, of.clone(), b, how),
    }
}

/// How far these faces of a shape let themselves be taken: the widest rim before its lines cross, when they go together, and how deep a
/// face can be pushed that is the whole end of a part. None without a flat one.
pub fn face_room(of: &Arc<Shape>, faces: &[Anchor]) -> Option<(f64, Option<f64>)> {
    let all: Vec<Face> = faces.iter().map(|a| a.handle.of[0].clone()).collect();
    let each = faces.iter().filter_map(|face| {
        let rims = of.rims(&face.handle.of[0], face.rest, face.at, &all)?;
        let size = wide(&rims.all[0]);
        let (_, share) = rims.moved(&|_, side| if all.contains(&side.beside) { 0.0 } else { size });
        Some((share * size, is_all(of, &rims).then(|| deepest(of, &rims))))
    });
    each.reduce(|(a, d), (b, e)| (a.min(b), d.into_iter().chain(e).reduce(f64::min)))
}

pub(super) fn joined(call: &Call, a: Arc<Shape>, b: Vec<Arc<Shape>>, how: Operation) -> Arc<Shape> {
    let seam = Seam::SHARP;
    shape(call, ShapeKind::Joined { a, b, how, seam })
}

pub(super) fn is_same(a: &Rims, b: &Rims) -> bool {
    let of = |r: &Rims| {
        r.all
            .first()
            .map(|rim| r.at.outside([rim.points[0][0], rim.points[0][1], 0.0]))
    };
    let (Some(p), Some(q)) = (of(a), of(b)) else {
        return false;
    };
    let size = wide(&a.all[0]);
    dot(a.at.axes[2], b.at.axes[2]) > 1.0 - 1e-9 && long(sub(p, q)) <= 1e-6 * size
}

/// How large it is, across.
pub(super) fn wide(rim: &Rim) -> f64 {
    let side = |k: usize| {
        let all = rim.points.iter().map(|p| p[k]);
        all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
    };
    side(0).max(side(1))
}

/// One face, with all that lies flush with it.
pub(super) struct One<'a> {
    pub call: &'a Call<'a>,
    pub of: &'a Arc<Shape>,
    /// Made when the first is asked.
    pub gauge: &'a OnceCell<Gauge>,
    pub rims: &'a Rims,
    /// The faces that go together with it.
    pub beside: &'a [&'a Face],
    pub inset: f64,
    /// How far each side goes out, when what is made is cut to its shape later.
    pub grows: Option<&'a dyn Fn(&RimSide) -> f64>,
    /// What is pulled out begins at least so far down.
    pub holds: f64,
}

impl One<'_> {
    fn is_shared(&self, side: &RimSide) -> bool {
        self.beside.contains(&&*side.beside)
    }

    /// Lines moved into the face, each side as far as `by` says.
    fn moved(&self, by: &dyn Fn(&Rim, &RimSide) -> f64) -> Arc<Vec<Option<Rim>>> {
        self.rims.moved(by).0
    }

    /// As wide a rim as asked for. Between two that go together there is none, and they grow into the corner between them, where the
    /// edge opens up: outside edges do when they go out.
    fn main(&self, out: bool, far: f64) -> Arc<Vec<Option<Rim>>> {
        self.moved(&|_, side| match self.is_shared(side) {
            true if side.rises != out => -far * libm::tan(0.5 * side.leans.clamp(-1.0, 1.0).acos()).min(50.0),
            true => 0.0,
            false => self.grows.map_or(self.inset, |grows| -grows(side)),
        })
    }

    /// Pulled out of the shape.
    pub fn pulled(&self, far: f64) -> Vec<Arc<Shape>> {
        let main = self.main(true, far);
        let foot = self.begins();
        let larger = self.inset < 0.0;
        // what hangs over the rim starts right in the plane, and the rest holds on
        let mut all = self.bodies(&main, if larger { 0.0 } else { -foot }, far, true);
        if larger {
            let own: Vec<_> = self.rims.all.iter().cloned().map(Some).collect();
            all.extend(self.bodies(&own, -foot, 0.5 * far, true));
        }
        all
    }

    /// How far under the face what is pulled out of it starts: over what is rounded at the rim, as far down as that goes.
    pub fn begins(&self) -> f64 {
        let size = wide(&self.rims.all[0]);
        let told = self.rims.once([0, self.inset.to_bits(), self.holds.to_bits(), 0], || {
            let near = self.moved(&|_, _| self.inset.max(0.0) + 1e-5 * size);
            Some(vec![self.foot(&near)])
        });
        told.map_or(0.0, |told| told[0])
    }

    /// Pushed into it.
    pub fn pushed(&self, far: f64) -> Vec<Arc<Shape>> {
        let first = &self.rims.all[0];
        let size = wide(first);
        let (_, high) = ends(self.of, self.rims, None);
        let from = if high < OFF * size { OVER } else { OFF } * size;
        let mut far = far;
        // the whole end of a part: something of it stays
        if self.grows.is_none() && self.inset <= 0.0 && is_all(self.of, self.rims) {
            far = far.min(deepest(self.of, self.rims));
        }
        let main = self.main(false, far);
        // a floor right in the other side would leave a skin there
        let more = match self.comes_out(&main, far) {
            true => 0.5 * OFF * size,
            false => 0.0,
        };
        let floor = -far - more;
        let larger = self.inset < 0.0;
        let out = main.iter().flatten().filter(|_| more > 0.0);
        let under = out.map(|rim| self.air(rim, floor, -1.0)).fold(f64::INFINITY, f64::min);
        let down = |rims: &[Option<Rim>], from: f64, to: f64| {
            let all = self.bodies(rims, from, to, false);
            match to == floor && more > 0.0 {
                true => all.iter().map(|solid| through(solid, under)).collect(),
                false => all,
            }
        };
        let mut all = down(&main, if larger { 0.0 } else { from }, floor);
        // a wall right in a side of the part would leave one there
        let open = |rim: &Rim, side: &RimSide| {
            let own = self.inset <= 0.0 || self.is_shared(side);
            own && !rim.is_hole && !side.rises && side.leans < SQUARE
        };
        let edges: Vec<_> = self
            .rims
            .all
            .iter()
            .filter(|r| r.sides.iter().any(|s| open(r, s)))
            .collect();
        if !edges.is_empty() {
            let keeps = |side: &RimSide| match self.grows {
                Some(grows) => -grows(side),
                None if self.is_shared(side) => 0.0,
                None => self.inset.max(0.0),
            };
            let Room { grows, sides, ends } = self.room(&edges, &open, from, far);
            // beside some nothing stands, all the way down. Beside the others it goes only as far as what stands there
            let free: Vec<_> = sides.iter().filter(|s| s.1 >= far).collect();
            let all_open: Vec<_> = sides.iter().filter(|s| s.1 > 0.0).collect();
            let least = all_open.iter().map(|s| s.1).fold(far, f64::min);
            for (some, floor) in [(free, floor), (if least < far { all_open } else { vec![] }, -least)] {
                if some.is_empty() {
                    continue;
                }
                let some: HashSet<*const RimSide> = some.iter().map(|s| std::ptr::from_ref(s.0)).collect();
                let goes = |side: &RimSide| some.contains(&std::ptr::from_ref(side));
                let by = |side: &RimSide, over: f64| match goes(side) {
                    true if ends.contains(&std::ptr::from_ref(side)) => -over,
                    true => -grows,
                    false => keeps(side),
                };
                let out = |over: f64| self.rims.moved(&|_, side| by(side, over));
                let wide = out(grows.max(WELL_OVER * size));
                let grown = if wide.1 < 1.0 { out(grows).0 } else { wide.0 };
                all.extend(down(&grown, from, floor));
            }
        } else if larger {
            let own: Vec<_> = self.rims.all.iter().cloned().map(Some).collect();
            all.extend(self.bodies(&own, from, 0.5 * floor, false));
        }
        all
    }

    /// The solids of these lines between two heights over the face, with the holes in them taken out.
    fn bodies(&self, rims: &[Option<Rim>], from: f64, to: f64, out: bool) -> Vec<Arc<Shape>> {
        let mut all: Vec<(&Rim, Solids, Solids)> = vec![];
        let deep = (to - from).abs();
        let mut more = vec![];
        let holes = self.rims.all.iter().filter(|rim| rim.is_hole);
        let back = OFF * holes.map(wide).fold(f64::INFINITY, f64::min);
        for (i, (rim, was)) in rims.iter().zip(&self.rims.all).enumerate() {
            if !was.is_hole {
                let Some(rim) = rim else { continue };
                let over = if out { 0.0 } else { self.air(rim, from, 1.0) };
                all.push((was, vec![self.solid(rim, from, to, over)], self.corners(was, out, to)));
                continue;
            }
            let Some(around) = all.iter().rposition(|(around, ..)| around.has(was.points[0])) else {
                continue;
            };
            let (is_closed, body) = (rim.is_none(), &mut all[around].1);
            let over = 0.1 * deep;
            let (start, end) = if to > from {
                (from - over, to + over)
            } else {
                (from + over, to - over)
            };
            let way = to - from;
            let rim = rim.as_ref().unwrap_or(was);
            // with a rim the walls of a hole are its own. Else some lie right in those of the shape, and these count only past their end:
            // over the top of a block that stands there, or under the floor of a pocket. One that never ends stays out of it
            let lies_in = |side: &RimSide| self.inset <= 0.0 && side.rises == out;
            let some = was.sides.iter().any(lies_in);
            if !some && !is_closed {
                body.push(self.solid(rim, start, end, FREE));
                continue;
            }
            let ends = || Some(vec![self.ends_at(was, out)?]);
            let past = self.rims.once([1, i as u64, out.into(), 0], ends);
            let past = past.filter(|_| !is_closed).map(|past| past[0]);
            let (begins, ends) = match past {
                Some(past) if (end - past) * way > 0.0 => (past, end),
                _ => (end + way, end + 2.0 * way),
            };
            body.push(self.solid(rim, begins, ends, FREE));
            if !is_closed {
                // what stands there can be a pipe, or a hole have a pin in it. Up to there it stands back from the walls it shares
                let less = self.moved(&|rim, side| if rim.is_hole && lies_in(side) { -back } else { 0.0 });
                if let Some(less) = &less[i] {
                    let until = if (end - begins) * way > 0.0 {
                        begins + back * way.signum()
                    } else {
                        end
                    };
                    more.push((around, self.solid(less, start, until, FREE)));
                }
            }
        }
        more.into_iter().for_each(|(around, solid)| all[around].1.push(solid));
        let made = all.into_iter().map(|(_, mut body, corners)| {
            let mut one = body.remove(0);
            if !corners.is_empty() {
                one = joined(self.call, one, corners, Operation::Intersect);
            }
            match body.is_empty() {
                true => one,
                false => joined(self.call, one, body, Operation::Subtract),
            }
        });
        made.collect()
    }

    /// Where two that go together meet at a sharp angle, each ends where the other one does.
    fn corners(&self, rim: &Rim, out: bool, to: f64) -> Vec<Arc<Shape>> {
        let n = rim.points.len();
        let sharp =
            |i: &usize| self.is_shared(&rim.sides[*i]) && rim.sides[*i].rises != out && rim.sides[*i].leans < -1e-6;
        let planes = (0..n).filter(sharp).map(|i| {
            let (a, b) = (rim.points[i], rim.points[(i + 1) % n]);
            let long_side = libm::hypot(b[0] - a[0], b[1] - a[1]);
            let side = [(b[1] - a[1]) / long_side, (a[0] - b[0]) / long_side];
            let (up, along) = (rim.sides[i].leans, (1.0 - rim.sides[i].leans.powi(2)).sqrt());
            let along = if out { along } else { -along };
            let faces = self.rims.at.turn([side[0] * along, side[1] * along, up]);
            let normal = if out { faces } else { scale(faces, -1.0) };
            let offset = dot(normal, self.rims.at.outside([a[0], a[1], 0.0])) + to.abs();
            shape(self.call, ShapeKind::HalfSpace { normal, offset })
        });
        planes.collect()
    }

    /// How much air there is over the outline at this height, or under it.
    fn air(&self, rim: &Rim, at: f64, way: f64) -> f64 {
        let around = match rim.circle {
            Some(([x, y], r)) => (0..32)
                .map(|i| libm::sincos(f64::from(i) * std::f64::consts::TAU / 32.0))
                .map(|(sin, cos)| [x + r * cos, y + r * sin])
                .collect(),
            None => rim.points.clone(),
        };
        air(self.of, self.gauge, &|p| over(self.rims.at, p, at), &around, way)
    }

    /// `air` is how much there is over where it starts, if it goes down.
    fn solid(&self, rim: &Rim, from: f64, to: f64, air: f64) -> Arc<Shape> {
        let (middle, tall) = (0.5 * (from + to), 0.5 * (to - from).abs());
        let none = Bend::default();
        let stands = |mut made: Pulled, [x, y]: P2, tall: f64| {
            let at = [x, y, middle];
            (made.at, made.off, made.tall) = (at, at, tall);
            if to < from {
                made.ends = Ends::Open([0.0, air]);
            }
            let solid = shape(self.call, ShapeKind::Pulled(made));
            shape(self.call, ShapeKind::Placed(self.rims.at, solid))
        };
        let cylinder = |center: P2, radius: f64, tall: f64| {
            let made = straight(Contour::Circle, [radius; 2], 0.0, none);
            stands(made, center, tall)
        };
        if let Some((center, radius)) = rim.circle {
            return cylinder(center, radius, tall);
        }
        let drawn = |line: Vec<outline::LinePoint>, names: Vec<Arc<str>>| {
            let mut made = straight(Contour::Drawn(line), [0.0; 2], 0.0, none);
            made.names = names.clone();
            made.points = names;
            made
        };
        if rim.corner > 0.0 {
            let line = outline::straight_line(rim.points.iter().copied());
            let size = rim.corner.min(corner_limit(&line, true));
            let names = rim.sides.iter().map(|s| s.name.clone()).collect();
            let mut made = drawn(outline::moved(&line, size), names);
            made.corner.size = size;
            return stands(made, [0.0; 2], tall);
        }
        let (points, names, rounds) = round(rim);
        let mut made = stands(drawn(outline::straight_line(points), names), [0.0; 2], tall);
        for (is_kept, how) in [(false, Operation::Subtract), (true, Operation::Intersect)] {
            let all = rounds.iter().filter(|r| r.is_kept == is_kept);
            let all: Vec<_> = all.map(|r| cylinder(r.center, r.radius, 1.1 * tall)).collect();
            if !all.is_empty() {
                made = joined(self.call, made, all, how);
            }
        }
        made
    }

    /// Places on lines, in the plane of the face.
    fn places<'b>(&self, rims: impl Iterator<Item = &'b Rim>) -> Vec<P2> {
        self.looks(rims, &[0.0])
    }

    /// The same, each so far from its line into the face.
    fn looks<'b>(&self, rims: impl Iterator<Item = &'b Rim>, off: &[f64]) -> Vec<P2> {
        let lines = rims.flat_map(|rim| {
            let n = rim.points.len();
            (0..n).map(move |i| (rim, rim.points[i], rim.points[(i + 1) % n]))
        });
        let lines: Vec<_> = lines.collect();
        let every = (off.len() * lines.len()).div_ceil(LOOKS).max(1);
        let some = lines.into_iter().step_by(every).flat_map(|(rim, a, b)| {
            let long = libm::hypot(b[0] - a[0], b[1] - a[1]).max(f64::MIN_POSITIVE);
            let side = if rim.is_hole { -1.0 } else { 1.0 } / long;
            let into = [side * (a[1] - b[1]), side * (b[0] - a[0])];
            off.iter()
                .map(move |off| [0, 1].map(|k| 0.5 * (a[k] + b[k]) + off * into[k]))
        });
        some.collect()
    }

    /// Where a line down into the shape goes through its surface, as heights over the face. It starts a little over it. A drag asks at the
    /// same places for each picture.
    fn down(&self, [x, y]: P2, above: f64) -> Option<Arc<[f64]>> {
        let at = [2, x.to_bits(), y.to_bits(), above.to_bits()];
        self.rims.once(at, || self.goes_through([x, y], above))
    }

    fn goes_through(&self, [x, y]: P2, above: f64) -> Option<Vec<f64>> {
        let mut probe = self.gauge.get_or_init(|| Gauge::new(self.of)).probe();
        let start = self.rims.at.outside([x, y, above]);
        if probe.value(start) <= 0.0 {
            return None; // something stands there
        }
        let [low, high] = self.of.hold();
        let far = above + long(sub(high, low));
        let met = probe.crossings(start, scale(self.rims.at.axes[2], -1.0), far, 1e-6 * far);
        Some(met.into_iter().map(|far| above - far).collect())
    }

    /// How far down what is pulled out has to begin.
    fn foot(&self, near: &[Option<Rim>]) -> f64 {
        let size = wide(&self.rims.all[0]);
        let above = 1e-3 * size;
        let (mut sinks, mut thick) = (0.0f64, f64::INFINITY);
        for p in self.places(near.iter().flatten()) {
            if let Some([begins, ends, ..]) = self.down(p, above).as_deref()
                && -begins < size
                && *ends < -2.0 * above
            {
                sinks = sinks.max(-begins);
                thick = thick.min(-ends);
            }
        }
        // under a wall that leans inward it would stick out
        let hangs = |side: &RimSide| !side.rises && side.leans < -SQUARE;
        if self.inset <= 0.0 && self.rims.all.iter().any(|r| !r.is_hole && r.sides.iter().any(hangs)) {
            return above.min(0.5 * thick);
        }
        // a rounding runs out so flat that its last bit isn't seen
        (1.05 * sinks + (OFF * size).min(OFF * thick).max(self.holds)).min((1.0 - OFF) * thick)
    }

    /// Where a hole in the face ends that goes on into the shape, or a block that stands on it, as a height over the face. None when it
    /// goes all the way.
    fn ends_at(&self, hole: &Rim, out: bool) -> Option<f64> {
        let size = wide(hole);
        let line = Rim {
            is_hole: false,
            ..hole.clone()
        };
        let inner = Rims::new(self.rims.at, vec![line]).moved(&|_, _| 0.05 * size).0;
        let mut places = self.places(inner.iter().flatten());
        // one round wall has one end
        if hole.circle.is_some() {
            places = places.into_iter().step_by(LOOKS / 4).collect();
        }
        let near = 1e-6 * size;
        if out {
            let above = ends(self.of, self.rims, None).1.max(0.0) + size;
            let tops = places.iter().filter_map(|p| self.down(*p, above)?.first().copied());
            return tops.filter(|top| *top > near).reduce(f64::min);
        }
        let floors = places
            .iter()
            .filter_map(|p| Some(self.down(*p, near)?.first().copied()));
        let floors: Option<Vec<f64>> = floors.collect();
        floors?.into_iter().reduce(f64::min)
    }

    /// Whether the floor lies right in the far side of something.
    fn comes_out(&self, main: &[Option<Rim>], far: f64) -> bool {
        let size = wide(&self.rims.all[0]);
        let near = 1e-3 * size;
        let places = match self.inset > 0.0 {
            // on the lines and a little inside, each look beside the one it belongs to
            true => self.looks(main.iter().flatten(), &[0.0, near]),
            false => self.places(self.moved(&|_, _| near).iter().flatten()),
        };
        let met = places.iter().filter_map(|p| self.down(*p, 1e-3 * size));
        let is_there = |h: &f64| (h + far).abs() < 1e-4 * size;
        met.into_iter().any(|met| met.iter().skip(1).step_by(2).any(is_there))
    }

    /// How far a pocket can go out over the open sides of the face without touching anything else, and how deep it can beside each.
    fn room<'b>(&self, edges: &[&'b Rim], open: &dyn Fn(&Rim, &RimSide) -> bool, from: f64, far: f64) -> Room<'b> {
        let size = wide(&self.rims.all[0]);
        let sides = edges.iter().flat_map(|rim| {
            let n = rim.points.len();
            (0..n).filter(|i| open(rim, &rim.sides[*i])).map(move |i| {
                let (a, b) = (rim.points[i], rim.points[(i + 1) % n]);
                let long = libm::hypot(b[0] - a[0], b[1] - a[1]);
                (&rim.sides[i], a, b, [(b[1] - a[1]) / long, (a[0] - b[0]) / long])
            })
        });
        let sides: Vec<_> = sides.collect();
        // where the whole part ends with a side nothing can stand beside it
        let is_end = |(_, a, _, out): &(&RimSide, P2, P2, P2)| {
            let way = self.rims.at.turn([out[0], out[1], 0.0]);
            beyond(self.of, way) - dot(way, self.rims.at.outside([a[0], a[1], 0.0])) <= 1e-6 * size
        };
        if sides.iter().all(is_end) {
            let sides = sides.iter().map(|s| (s.0, far)).collect();
            return Room {
                grows: OVER * size,
                sides,
                ends: HashSet::new(),
            };
        }
        let ends = sides.iter().filter(|s| is_end(s));
        let ends: HashSet<_> = ends.map(|s| std::ptr::from_ref(s.0)).collect();
        // the pieces of a round wall are many, and alike
        let every = sides.len().div_ceil(4 * LOOKS);
        let room = |share: f64| {
            let grows = share * size;
            let looked = sides.iter().step_by(every).map(|(_, a, b, out)| {
                let deep = |on: f64| {
                    let p = [0, 1].map(|k| a[k] + on * (b[k] - a[k]) + grows * out[k]);
                    match self.down(p, from) {
                        None => 0.0,
                        Some(met) => met.first().map_or(far, |h| (-h - 0.01 * grows).clamp(0.0, far)),
                    }
                };
                let many = (LOOKS as f64 * libm::hypot(b[0] - a[0], b[1] - a[1]) / size)
                    .ceil()
                    .max(1.0) as usize;
                let on = |i: usize| match many {
                    1 => 0.5,
                    _ => 0.02 + 0.96 * i as f64 / (many - 1) as f64,
                };
                let all = (0..many).map(|i| (i, deep(on(i))));
                let (i, mut least) = all.min_by(|a, b| a.1.total_cmp(&b.1)).expect("there is one");
                // the highest place of something round lies between two
                let (mut low, mut high) = (on(i.saturating_sub(1)), on((i + 1).min(many - 1)));
                for _ in 0..if many > 1 && least > 0.0 && least < far { 16 } else { 0 } {
                    let two = [2.0 * low + high, low + 2.0 * high].map(|x| x / 3.0);
                    let [x, y] = two.map(&deep);
                    least = least.min(x).min(y);
                    if x < y {
                        high = two[1];
                    } else {
                        low = two[0];
                    }
                }
                least
            });
            let looked: Vec<f64> = looked.collect();
            let sides = sides.iter().enumerate().map(|(i, s)| {
                let next = i.div_ceil(every) % looked.len();
                match ends.contains(&std::ptr::from_ref(s.0)) {
                    true => (s.0, far),
                    false => (s.0, looked[i / every].min(looked[next])),
                }
            });
            Room {
                grows,
                sides: sides.collect(),
                ends: ends.clone(),
            }
        };
        let free = |room: &Room| room.sides.iter().map(|s| s.1).sum::<f64>();
        let first = room(BESIDE[0]);
        if first.sides.iter().all(|s| s.1 >= far) {
            return first;
        }
        let less = room(BESIDE[1]);
        // what `room` keeps off is no gain. So near to the part the view would take the gap for a wall, so only where it is needed
        let gain = 0.01 * first.grows * first.sides.len() as f64;
        if free(&less) > free(&first) + gain { less } else { first }
    }
}

/// What is free beside the open sides of a face.
struct Room<'a> {
    /// So far out over each.
    grows: f64,
    /// The sides, each with how deep nothing stands there.
    sides: Vec<(&'a RimSide, f64)>,
    /// Those where the whole part ends, where nothing of it can be in the way.
    ends: HashSet<*const RimSide>,
}

/// How far a shape goes along a way, at the most.
fn beyond(of: &Arc<Shape>, way: P3) -> f64 {
    let hold = of.hold();
    (0..3).map(|k| (way[k] * hold[0][k]).max(way[k] * hold[1][k])).sum()
}

/// From the lowest to the highest of a shape over the plane of a face. With a way in the plane, along that.
pub(super) fn ends(of: &Arc<Shape>, rims: &Rims, along: Option<usize>) -> (f64, f64) {
    let way: P3 = rims.at.axes[along.unwrap_or(2)];
    let on = dot(way, rims.at.at);
    (-beyond(of, scale(way, -1.0)) - on, beyond(of, way) - on)
}

/// Whether the whole part is under this face.
pub(super) fn is_all(of: &Arc<Shape>, rims: &Rims) -> bool {
    let around = rims.all.iter().filter(|r| !r.is_hole).flat_map(|r| &r.points);
    (0..2).all(|k| {
        let (low, high) = ends(of, rims, Some(k));
        let own = around.clone().map(|p| p[k]);
        let (a, b) = (own.clone().fold(f64::MAX, f64::min), own.fold(f64::MIN, f64::max));
        let near = 1e-3 * (high - low);
        a <= low + near && b >= high - near
    })
}

/// How far such a face can go in. Something stays of the part.
pub(super) fn deepest(of: &Arc<Shape>, rims: &Rims) -> f64 {
    let thick = -ends(of, rims, None).0;
    (thick - LEFT.min(0.01 * thick)).max(0.0)
}

/// The same solid, which comes out on the other side, where there is so much air.
fn through(solid: &Arc<Shape>, air: f64) -> Arc<Shape> {
    let through = |solid| through(solid, air);
    let kind = match &solid.kind {
        ShapeKind::Joined { a, b, how, seam } => ShapeKind::Joined {
            a: through(a),
            b: b.iter().map(&through).collect(),
            how: *how,
            seam: *seam,
        },
        ShapeKind::Placed(spot, of) => ShapeKind::Placed(*spot, through(of)),
        ShapeKind::Pulled(pulled) => ShapeKind::Pulled(Pulled {
            ends: match pulled.ends {
                Ends::Open([_, high]) => Ends::Open([air, high]),
                other => other,
            },
            ..pulled.clone()
        }),
        _ => return solid.clone(),
    };
    Shape::new(kind, &solid.by)
}
