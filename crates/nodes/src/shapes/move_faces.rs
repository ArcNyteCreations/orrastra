// SPDX-License-Identifier: GPL-3.0-or-later
//! Flat faces moved out or in or tilted, with the faces beside them carried on until they meet. All of it is one step, and it goes along
//! with the faces.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Face, Gauge, Operation, Rim, RimSide, Rims, Shape, ShapeKind, dot};

use super::beneath::Beneath;
use super::cut::{OFF, OVER};
use super::extrude::{One, SQUARE, deepest, ends, is_all, is_same, joined, wide};
use super::{P3, shape};
use crate::{Anchor, Call, Data};

/// Farther than this, in degrees, nothing tilts.
const STEEPEST: f64 = 80.0;

/// A face, and where its plane goes.
pub(super) struct Moved {
    /// It, and those that go with it as one.
    pub faces: Vec<Face>,
    /// Where the first was picked: in its solid's own axes, and in the shape.
    at: [P3; 2],
    pub rims: Arc<Rims>,
    /// Who made what lies beside it.
    pub beside: HashSet<Arc<str>>,
    /// The lowest and the highest place of the new plane over it.
    pub goes: [f64; 2],
    /// How high over the face the new plane is, at its middle and for each meter along X and Y.
    pub plane: P3,
    /// It can go in the shape as it is. Else only beneath what stands in it: a pocket in it leans.
    pub carries: bool,
}

impl Moved {
    /// The lowest and the highest place of the new plane over a box, as heights over the face.
    pub fn under(&self, hold: [P3; 2]) -> [f64; 2] {
        let corners = (0..8).map(|i| {
            let [x, y, _] = self.rims.at.inside(std::array::from_fn(|k| hold[i >> k & 1][k]));
            self.plane[0] + self.plane[1] * x + self.plane[2] * y
        });
        corners.fold([f64::MAX, f64::MIN], |[low, high], h| [low.min(h), high.max(h)])
    }

    /// The same in the shape as it was before some of its steps. None when the face isn't there, or has an outline there that can't go.
    pub fn beneath(&self, base: &Arc<Shape>) -> Option<Moved> {
        let rims = base
            .rims(&self.faces[0], self.at[0], self.at[1], &self.faces)
            .filter(|rims| carries(rims))?;
        let high = |p: P3| {
            let [x, y, z] = self.rims.at.inside(rims.at.outside(p));
            self.plane[0] + self.plane[1] * x + self.plane[2] * y - z
        };
        let middle = high([0.0; 3]);
        let plane = [middle, high([1.0, 0.0, 0.0]) - middle, high([0.0, 1.0, 0.0]) - middle];
        Some(Moved {
            faces: self.faces.clone(),
            at: self.at,
            goes: [-1.0, 1.0].map(|way| highest(&plane, rims.all.iter(), way)),
            plane,
            beside: beside(&rims),
            rims,
            carries: true,
        })
    }
}

fn beside(rims: &Rims) -> HashSet<Arc<str>> {
    let sides = rims
        .all
        .iter()
        .flat_map(|rim| rim.sides.chunk_by(|a, b| a.beside == b.beside));
    sides.map(|same| same[0].beside.by.clone()).collect()
}

/// Where a face turns about.
#[derive(Clone, Copy, PartialEq)]
pub enum Hinge {
    Middle,
    Low,
    High,
}

pub(super) fn moved(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let picked = call.setting("faces").list().unwrap_or_default();
    // one that a script or a later build wrote in another way costs only itself
    let picked: Vec<_> = picked.iter().filter_map(|p| Anchor::read(p).ok()).collect();
    let tilt = ["tilt_x", "tilt_y"].map(|id| call.number(id));
    let hinge = match call.word("hinge") {
        "low" => Hinge::Low,
        "high" => Hinge::High,
        _ => Hinge::Middle,
    };
    let mut all = planes(&of, &picked, call.number("distance"), tilt, hinge);
    if all.is_empty() {
        return Ok(vec![Data::Field(of)]);
    }
    // beneath the cuts too, or a post would stand where the face goes down past the floor of one. Else beneath the bevels alone
    let cuts = Beneath::of(&of, &all, true, false).filter(|cuts| !cuts.loses(&all));
    if let Some(beneath) = cuts.or_else(|| Beneath::of(&of, &all, false, false))
        && let Some(lower) = beneath.lower(&of, &all)
    {
        let made = made(call, beneath.base, &lower, beneath.seam);
        return Ok(vec![Data::Field(beneath.again(made, &all))]);
    }
    all.retain(|face| face.carries);
    Ok(vec![Data::Field(made(call, &of, &all, 0.0))])
}

/// The shape with its faces in their new planes. A seam as large as `seam` comes on it, so what is filled in goes down far enough for that.
fn made(call: &Call, of: &Arc<Shape>, all: &[Moved], seam: f64) -> Arc<Shape> {
    let gauge = OnceCell::new();
    let (mut cuts, mut fills) = (vec![], vec![]);
    for face in all {
        let one = Tilted {
            call,
            of,
            gauge: &gauge,
            face,
            all,
            seam,
        };
        let (cut, fill) = one.made();
        cuts.extend(cut);
        fills.extend(fill);
    }
    let mut made = of.clone();
    for (solids, how) in [(cuts, Operation::Subtract), (fills, Operation::Union)] {
        if !solids.is_empty() {
            made = joined(call, made, solids, how);
        }
    }
    made
}

/// Whether a face can go at all, together with these, or the reason when not.
pub fn can_move(of: &Arc<Shape>, face: &Anchor, with: &[Face]) -> Result<(), &'static str> {
    let Some(rims) = of.rims(&face.handle.of[0], face.rest, face.at, with) else {
        return Err("The outline of this face can't be read, so it can't be moved");
    };
    let goes_beneath = || {
        let all = planes(
            of,
            std::slice::from_ref(face),
            SQUARE * wide(&rims.all[0]),
            [0.0; 2],
            Hinge::Middle,
        );
        let beneath = Beneath::of(of, &all, true, false);
        beneath.is_some_and(|beneath| beneath.lower(of, &all).is_some())
    };
    match carries(&rims) || goes_beneath() {
        true => Ok(()),
        false => Err(
            "A wall beside this face is slanted and round, or slanted in a corner that goes in, and can't be carried on yet",
        ),
    }
}

/// The faces that go, each once, with their planes.
pub(super) fn planes(of: &Arc<Shape>, picked: &[Anchor], distance: f64, tilt: [f64; 2], hinge: Hinge) -> Vec<Moved> {
    let mut all: Vec<Moved> = vec![];
    if distance == 0.0 && tilt == [0.0; 2] {
        return all;
    }
    let [about_x, about_y] = tilt.map(|t| libm::tan(t.clamp(-STEEPEST, STEEPEST).to_radians()));
    let with: Vec<Face> = picked.iter().map(|p| p.handle.of[0].clone()).collect();
    for face in picked {
        let Some(rims) = of.rims(&face.handle.of[0], face.rest, face.at, &with) else {
            continue;
        };
        if let Some(known) = all.iter_mut().find(|known| is_same(&known.rims, &rims)) {
            known.faces.push(face.handle.of[0].clone());
            continue;
        }
        let carries = carries(&rims);
        if !carries && !carries_around(&rims) {
            continue;
        }
        // about X the side of +Y goes up, about Y that of -X
        let slope = [-about_y, about_x];
        let at = [0, 1].map(|k| {
            let own = rims.all.iter().flat_map(|r| &r.points).map(|p| p[k]);
            let (low, high) = (own.clone().fold(f64::MAX, f64::min), own.fold(f64::MIN, f64::max));
            match hinge {
                Hinge::Middle => 0.5 * (low + high),
                Hinge::Low => low,
                Hinge::High => high,
            }
        });
        let mut plane = [distance - slope[0] * at[0] - slope[1] * at[1], slope[0], slope[1]];
        // the whole end of a part: something of it stays
        if is_all(of, &rims) {
            let most = highest(&plane, rims.all.iter(), 1.0);
            plane[0] += (-deepest(of, &rims) - most).max(0.0);
        }
        all.push(Moved {
            faces: vec![face.handle.of[0].clone()],
            at: [face.rest, face.at],
            goes: [-1.0, 1.0].map(|way| highest(&plane, rims.all.iter(), way)),
            beside: beside(&rims),
            rims,
            plane,
            carries,
        });
    }
    all
}

/// The highest place of a plane over these lines, or with -1 the lowest.
fn highest<'a>(plane: &P3, rims: impl Iterator<Item = &'a Rim>, way: f64) -> f64 {
    let all = rims.flat_map(|r| &r.points);
    let over = all.map(|p| way * (plane[0] + plane[1] * p[0] + plane[2] * p[1]));
    way * over.fold(f64::MIN, f64::max)
}

/// How much the wall beside a face takes it in as it goes up. Below 0 the face gets larger.
fn narrows(side: &RimSide) -> f64 {
    if is_flush(side) {
        return 0.0;
    }
    let up = if side.rises { -side.leans } else { side.leans };
    up / (1.0 - up * up).max(1e-12).sqrt()
}

/// Another face goes on in the same plane there, as beside a loop cut: no wall is carried on, and a new one stands straight.
fn is_flush(side: &RimSide) -> bool {
    side.leans > 1.0 - 1e-9
}

fn is_square(side: &RimSide) -> bool {
    narrows(side).abs() < SQUARE
}

/// Whether the walls beside a face can go on: all are square to it, or flat and nothing of the face lies past them.
fn carries(rims: &Rims) -> bool {
    rims.all.iter().all(goes_on)
}

/// The same for those around it, not for what stands in it.
fn carries_around(rims: &Rims) -> bool {
    rims.all.iter().filter(|rim| !rim.is_hole).all(goes_on)
}

fn goes_on(rim: &Rim) -> bool {
    let n = rim.points.len();
    let size = wide(rim);
    (0..n).all(|i| {
        let side = &rim.sides[i];
        if side.leans.abs() < 1e-9 || is_flush(side) {
            return true;
        }
        let (a, b) = (rim.points[i], rim.points[(i + 1) % n]);
        let to = [b[0] - a[0], b[1] - a[1]];
        let long = libm::hypot(to[0], to[1]);
        let past = |p: &[f64; 2]| (p[0] - a[0]) * to[1] - (p[1] - a[1]) * to[0] > 1e-6 * size * long;
        !rim.is_hole && rim.circle.is_none() && !side.beside.side.contains("wall") && !rim.points.iter().any(past)
    })
}

struct Tilted<'a> {
    call: &'a Call<'a>,
    of: &'a Arc<Shape>,
    gauge: &'a OnceCell<Gauge>,
    face: &'a Moved,
    all: &'a [Moved],
    seam: f64,
}

type Solids = Vec<Arc<Shape>>;

impl Tilted<'_> {
    /// What goes away and what comes on.
    fn made(&self) -> (Solids, Solids) {
        let Moved { rims, plane, .. } = self.face;
        let size = wide(&rims.all[0]);
        let none = 1e-9 * size;
        let (high, low) = (self.reaches(1.0, size), self.reaches(-1.0, size));
        // the new face is called by this, which is the first solid of the step
        let solid = self.under(plane, rims, 1.0, 0.0);
        let (mut cuts, mut fills) = (vec![], vec![]);
        if low < -none {
            let over = if ends(self.of, rims, None).1 < OFF * size {
                OVER
            } else {
                OFF
            } * size;
            let grows = |side: &RimSide| self.grows(side, low, size);
            let bodies = self.one(&grows).pushed(-low + over);
            // all that there is comes first, and then the solid is taken out of it, so the face has its name here too
            let air = self.under(plane, rims, -1.0, size);
            let all = self.both(Operation::Union, solid.clone(), vec![air]);
            let air = self.both(Operation::Subtract, all, vec![solid.clone()]);
            let mut ends = vec![air];
            ends.extend(self.walls(false, OFF * size));
            cuts.extend(bodies.into_iter().map(|one| self.cut(&ends, one)));
        }
        if high > none {
            let grows = |side: &RimSide| self.grows(side, high, size);
            let bodies = self.one(&grows).pulled(high + OFF * size);
            let mut ends = vec![solid];
            ends.extend(self.walls(true, 0.0));
            fills.extend(bodies.into_iter().map(|one| self.cut(&ends, one)));
        }
        (cuts, fills)
    }

    fn one<'b>(&'b self, grows: &'b dyn Fn(&RimSide) -> f64) -> One<'b> {
        One {
            call: self.call,
            of: self.of,
            gauge: self.gauge,
            rims: &self.face.rims,
            beside: &[],
            inset: 0.0,
            grows: Some(grows),
            holds: 2.0 * self.seam,
        }
    }

    fn both(&self, how: Operation, a: Arc<Shape>, b: Solids) -> Arc<Shape> {
        joined(self.call, a, b, how)
    }

    /// What of a solid lies within all of these.
    fn cut(&self, ends: &[Arc<Shape>], one: Arc<Shape>) -> Arc<Shape> {
        let mut rest = ends[1..].to_vec();
        rest.push(one);
        self.both(Operation::Intersect, ends[0].clone(), rest)
    }

    /// Of the faces that go, the one beside this side.
    fn beside(&self, side: &RimSide) -> Option<&Moved> {
        let mut others = self.all.iter().filter(|other| !std::ptr::eq(*other, self.face));
        others.find(|other| other.faces.contains(&side.beside))
    }

    /// How far a side has to go out for a plane that is so high over the face, or so far under it.
    fn grows(&self, side: &RimSide, high: f64, size: f64) -> f64 {
        if high > 0.0 && self.beside(side).is_some() {
            return size;
        }
        match is_square(side) {
            true => 0.0,
            false => (-high * narrows(side)).max(0.0) + if high > 0.0 { 0.0 } else { OFF * size },
        }
    }

    /// The highest place of the new plane over all that comes on, or with -1 the lowest over all that goes.
    fn reaches(&self, way: f64, size: f64) -> f64 {
        let Moved { rims, plane, .. } = self.face;
        let mut far = highest(plane, rims.all.iter(), way);
        // where the walls beside it lean out it gets larger, and the plane may go on up there
        for _ in 0..6 {
            if far * way <= 0.0 {
                break;
            }
            let by = |_: &Rim, side: &RimSide| -self.grows(side, far, size);
            let grown = rims.moved(&by).0;
            let now = highest(plane, grown.iter().flatten(), way);
            if (now - far) * way <= 1e-9 * size {
                break;
            }
            far = now;
        }
        far
    }

    /// All on one side of a plane over a face.
    fn under(&self, [at, x, y]: &P3, rims: &Rims, way: f64, past: f64) -> Arc<Shape> {
        let long = (1.0 + x * x + y * y).sqrt();
        let normal = [-x, -y, 1.0].map(|n| way * n / long);
        let solid = shape(
            self.call,
            ShapeKind::HalfSpace {
                normal,
                offset: way * at / long + past,
            },
        );
        shape(self.call, ShapeKind::Placed(rims.at, solid))
    }

    /// Where what is made ends: in the walls beside it, and in the new planes of those that go too, with the walls beside these.
    fn walls(&self, comes: bool, past: f64) -> Solids {
        let rims = &self.face.rims;
        let mut all = self.leaning(rims, if comes { 0.0 } else { past });
        let mut known: Vec<&Face> = vec![];
        for side in rims.all.iter().filter(|r| comes && !r.is_hole).flat_map(|r| &r.sides) {
            if let Some(other) = self.beside(side).filter(|other| !known.contains(&&other.faces[0])) {
                known.push(&other.faces[0]);
                all.push(self.under(&other.plane, &other.rims, 1.0, 0.0));
                all.extend(self.leaning(&other.rims, 0.0));
            }
        }
        all
    }

    /// What lies under each wall beside a face that leans and stays. Of another face only those that all of this one lies under.
    fn leaning(&self, rims: &Rims, past: f64) -> Solids {
        let own = &self.face.rims;
        let other = !std::ptr::eq(rims, &**own);
        let size = wide(&own.all[0]);
        let mut all: Vec<Arc<Shape>> = vec![];
        let mut known: Vec<&RimSide> = vec![];
        for rim in rims.all.iter().filter(|r| !r.is_hole) {
            let n = rim.points.len();
            for (i, side) in rim.sides.iter().enumerate() {
                let goes = self.all.iter().any(|m| m.faces.contains(&side.beside));
                if is_flush(side)
                    || (goes && (past == 0.0 || other))
                    || (side.leans.abs() < 1e-9 && !other)
                    || known.contains(&side)
                {
                    continue;
                }
                known.push(side);
                let (a, b) = (rim.points[i], rim.points[(i + 1) % n]);
                let long = libm::hypot(b[0] - a[0], b[1] - a[1]);
                let up = if side.rises { -side.leans } else { side.leans };
                let flat = (1.0 - up * up).sqrt();
                let normal = [flat * (b[1] - a[1]) / long, flat * (a[0] - b[0]) / long, up];
                let offset = dot(normal, [a[0], a[1], 0.0]);
                let over = |p: &[f64; 2]| {
                    let there = rims.at.inside(own.at.outside([p[0], p[1], 0.0]));
                    dot(normal, there) - offset > 1e-6 * size
                };
                if other && own.all[0].points.iter().any(over) {
                    continue;
                }
                // the wall of something that stands there is never cut
                let offset = offset + if side.rises { 0.0 } else { past };
                let solid = shape(self.call, ShapeKind::HalfSpace { normal, offset });
                all.push(shape(self.call, ShapeKind::Placed(rims.at, solid)));
            }
        }
        all
    }
}
