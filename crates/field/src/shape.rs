// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::bevel::Bevel;
use crate::cage::Cage;
use crate::deform::Deform;
use crate::gauge::{Face, Gauge};
use crate::handles::{Rims, Twin, drawn_lines};
use crate::hang::mark;
use crate::loft::Loft;
use crate::nurbs::Surface;
use crate::outline::LinePoint;
use crate::sweep::Sweep;
use crate::tiles::{Tiles, Within};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

/// What runs through a wire that carries a shape: how it is made, step by step, in meters and 64 bits. Nothing is worked out
/// here and nothing has a limit. A [`crate::Gauge`] measures it, and what the card can draw is made into
/// [`crate::Recipe`]s.
pub struct Shape {
    pub kind: ShapeKind,
    /// The id of the node that made it. Its faces go by this name.
    pub by: Arc<str>,
    /// What its node does is not here yet, and left out.
    pub partly: bool,
    /// [`crate::Gauge::whole`], once somebody asked: of many parts along a curve it takes half a second.
    pub(crate) whole: OnceLock<[[f64; 3]; 2]>,
    /// A box that surely holds it, once somebody asked.
    hold: OnceLock<[[f64; 3]; 2]>,
    /// The lines around faces that were asked for, see [`Shape::rims`].
    rims: Mutex<Vec<Asked>>,
    /// The bevels that it was asked for, see [`Shape::bevels`].
    pub(crate) bevels: Mutex<Vec<Arc<crate::handles::AskedBevels>>>,
    /// The marks of all steps in it: one whose mark is not there is not in it. See [`crate::hang`].
    pub(crate) holds: u64,
    tiled: bool,
    /// A face was drawn on another somewhere in it.
    has_drawn: bool,
    /// A free shape is in it.
    caged: bool,
}

/// A face, where on its solid and where in the shape, and what came of it.
type Asked = (Face, Option<Box<[Face]>>, [[f64; 3]; 2], Option<Arc<Rims>>);

#[derive(Debug)]
pub enum ShapeKind {
    Pulled(Pulled),
    /// Bottom and top radius, half the height.
    Cone {
        at: [f64; 3],
        degrees: [f64; 3],
        size: [f64; 3],
        /// As [`Pulled::off`].
        off: [f64; 3],
    },
    /// Ring and tube.
    Torus {
        at: [f64; 3],
        degrees: [f64; 3],
        size: [f64; 2],
    },
    Cage(Arc<Cage>),
    Placed(Spot, Arc<Shape>),
    /// All of `b`, one after the other.
    Joined {
        a: Arc<Shape>,
        b: Vec<Arc<Shape>>,
        how: Operation,
        seam: Seam,
    },
    /// Everything on the side a plane doesn't face. The plane is this far from the middle, the way it faces.
    HalfSpace {
        normal: [f64; 3],
        offset: f64,
    },
    /// An outline of distances from Z and heights, turned all the way round Z. Of what is cut out, its lowest and its highest end have so
    /// much air past them, as in [`Ends::Open`]; 0 for all else.
    Revolved(Vec<[f64; 2]>, [f64; 2]),
    /// A rod along Z with a thread, or what cuts one. In the middle a ridge begins where X points.
    Thread(Thread),
    Sweep(Sweep),
    Loft(Loft),
    Surface(Surface),
    /// Walls or bars without an end.
    Lattice {
        pattern: Pattern,
        cell: f64,
        thickness: f64,
    },
    /// The rounding or bevel of one edge between two flat faces: what is cut off, or filled in where the edge is an inside
    /// one. Each face has a normal and a point; the edge ends at the two ends.
    Edge {
        faces: [[[f64; 3]; 2]; 2],
        ends: [[f64; 3]; 2],
        size: f64,
        flat: bool,
        outside: bool,
    },
    /// The same along the rim where a round wall meets a flat face, which has a normal and a point. The wall goes round the
    /// line through `middle`, along the normal.
    Rim {
        face: [[f64; 3]; 2],
        middle: [f64; 3],
        radius: f64,
        /// The wall of a hole.
        hole: bool,
        size: f64,
        flat: bool,
        outside: bool,
    },
    /// What a bevel along an edge takes off, or fills in.
    Bevel(Box<Bevel>),
    /// Between two shapes: `amount` 0 is `a`, 1 is `b`. `grown` moves the surface out.
    Between {
        a: Arc<Shape>,
        b: Arc<Shape>,
        amount: f64,
        grown: f64,
    },
    Changed {
        of: Arc<Shape>,
        change: Change,
    },
    /// Made by a node that Orrastra can't work out yet.
    Unknown,
}

/// The names are Blender's, but for Difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Union,
    Subtract,
    Intersect,
}

/// What stands where the surfaces of two joined shapes meet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seam {
    pub kind: SeamKind,
    pub size: f64,
    /// Of columns and stairs.
    pub steps: u32,
}

/// The profile of ISO 68-1, which metric and unified threads share: ridges of 60 degrees, an eighth of the pitch wide at the top and
/// a quarter at the bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thread {
    /// To the top of the ridges.
    pub radius: f64,
    /// From one ridge to the next. Below 0 it is a left-hand thread.
    pub pitch: f64,
    /// Half of how long it is.
    pub tall: f64,
    /// As in [`Ends::Open`], of one that is cut into something.
    pub air: [f64; 2],
}

impl Thread {
    /// To the bottom between two ridges: five eighths of a sharp triangle deep.
    pub fn core(&self) -> f64 {
        self.radius - 0.625 * 0.75f64.sqrt() * self.pitch.abs()
    }

    /// How fast the distance to its profile would change beside the slope of the ridges, at most.
    pub(crate) fn steep(&self) -> f64 {
        let climbs = self.pitch / (std::f64::consts::TAU * self.core());
        (1.0 + 0.75 * climbs * climbs).sqrt()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeamKind {
    Sharp,
    Round,
    Chamfer,
    Smooth,
    Columns,
    Stairs,
    Pipe,
    /// These three only follow where the second surface crosses the first: a V, a channel, a rib.
    Engrave,
    Groove,
    Tongue,
    /// These three sink what the second shape covers into the first, by as much everywhere, however that is bent: as deep as the size
    /// with upright walls; or a V and a round, as deep as the size in the middle of a line that is twice as wide.
    Sunk,
    SunkV,
    SunkRound,
    /// Nothing is taken out or put on: what the top of the second shape covers of the first is a face of its own, see [`Ends::Drawn`].
    /// The top counts as lying in the surface where it is no farther than the size from it.
    Drawn,
}

impl SeamKind {
    /// Whether the second shape is only a guide, and the first stays on both sides of it.
    pub(crate) fn marks(self) -> bool {
        use SeamKind::*;
        matches!(self, Engrave | Groove | Tongue | Drawn) || self.sinks()
    }

    pub fn sinks(self) -> bool {
        matches!(self, SeamKind::Sunk | SeamKind::SunkV | SeamKind::SunkRound)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Gyroid,
    SchwarzP,
    Cubic,
}

/// What happens to one shape.
#[derive(Clone, Debug)]
pub enum Change {
    /// Hollow, with a wall this thick, half of it on each side of the surface.
    Shell(f64),
    /// The surface moved out.
    Offset(f64),
    /// What is on the positive side of an axis, on both sides.
    Mirror(usize),
    Array {
        count: u32,
        step: [f64; 3],
    },
    /// Evenly all the way round an axis.
    Radial {
        count: u32,
        axis: usize,
    },
    /// Each with an id that stays when others are left out.
    Copies(Vec<(i64, Spot)>),
    Relief {
        relief: Relief,
        depth: f64,
        scale: f64,
    },
    Deform(Deform),
    /// Where each point goes: X, Y and Z of the shape, then where its middle is. Scale of any kind, mirrored and slanted too.
    Matrix([[f64; 3]; 4]),
    /// Distances a filter worked out near the surface, one after the other. What gets larger stays in `room`, in the shape's space.
    Tiles {
        all: Vec<(Within, Arc<Tiles>)>,
        room: [[f64; 3]; 2],
    },
    /// Says what it is made of. What is inside it and says so itself keeps its own.
    Material(Arc<Material>),
    /// Every part in it that says what it is made of has these rings or layers, but for the bars. One that has some keeps them.
    Inside(Inside),
}

impl Change {
    /// Where the shape stands when the change only puts it in several places.
    pub fn spots(&self) -> Option<Vec<Spot>> {
        Some(match self {
            Change::Array { count, step } => {
                let spot = |i: u32| Spot {
                    at: scale(*step, f64::from(i)),
                    ..Spot::HERE
                };
                (0..*count).map(spot).collect()
            }
            Change::Radial { count, axis } => {
                let spot = |i: u32| {
                    let mut degrees = [0.0; 3];
                    degrees[*axis] = 360.0 * f64::from(i) / f64::from(*count);
                    Spot::new([0.0; 3], degrees, 1.0)
                };
                (0..*count).map(spot).collect()
            }
            Change::Copies(spots) => spots.iter().map(|(_, spot)| *spot).collect(),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relief {
    Knurl,
    Ripples,
    Bumps,
}

/// Where something is put: scaled, turned about X, then Y, then Z, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: [f64; 3],
    pub size: f64,
    /// Where its own X, Y and Z point.
    pub axes: [[f64; 3]; 3],
}

impl Spot {
    pub const HERE: Spot = Spot {
        at: [0.0; 3],
        size: 1.0,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    pub fn new(at: [f64; 3], degrees: [f64; 3], size: f64) -> Spot {
        let axes = turned(degrees);
        Spot { at, size, axes }
    }

    /// `p` as seen from this place.
    pub fn inside(&self, p: [f64; 3]) -> [f64; 3] {
        let to = sub(p, self.at);
        self.axes.map(|a| dot(to, a) / self.size)
    }

    /// The other way round.
    pub fn outside(&self, p: [f64; 3]) -> [f64; 3] {
        add(self.at, scale(self.turn(p), self.size))
    }

    /// A place that is seen from this one.
    pub fn then(&self, of: &Spot) -> Spot {
        Spot {
            at: self.outside(of.at),
            size: self.size * of.size,
            axes: of.axes.map(|a| self.turn(a)),
        }
    }

    /// Only turned.
    pub fn turn(&self, p: [f64; 3]) -> [f64; 3] {
        (0..3).fold([0.0; 3], |all, k| add(all, scale(self.axes[k], p[k])))
    }
}

/// What a part of a shape is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// The node that says so.
    pub by: Arc<str>,
    pub name: String,
    /// A thin wall this thick. None: solid.
    pub thickness: Option<f64>,
    /// Which way wood grows. All 0: along its longest side.
    pub grain: [f64; 3],
    pub bar: Option<Bar>,
}

/// A bar or a core that is cast into other parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub size: f64,
    pub long: f64,
    pub is_core: bool,
}

/// What shows where a part is cut open: a ring or a layer ends at every whole number.
#[derive(Clone, Debug, PartialEq)]
pub struct Inside {
    /// Around the axis. Off: layers along it.
    pub rings: bool,
    pub axis: [f64; 3],
    pub origin: [f64; 3],
    pub spacing: f64,
}

/// An outline pulled along Z or another of its axes, up and down from its middle.
#[derive(Clone, Debug)]
pub struct Pulled {
    /// Where its middle is.
    pub at: [f64; 3],
    pub degrees: [f64; 3],
    /// Where its middle lies from its own axes, along them. A side that is pulled moves the middle and leaves the axes where they
    /// are, and a place on another side is told from them: so what hangs there stays.
    pub off: [f64; 3],
    pub outline: Contour,
    /// Half the width and height of a box. The others use the first, from the middle to a corner.
    pub half: [f64; 2],
    pub tall: f64,
    pub corner: Bend,
    pub low: Bend,
    pub high: Bend,
    /// Radians round Z, of the outline alone.
    pub turn: f64,
    /// Not with [`Ends::Block`].
    pub lean: Lean,
    pub ends: Ends,
    /// Only this much inside the outline is kept. 0: all of it.
    pub wall: f64,
    /// For each point of a drawn outline, what the side that starts there is called. Where there is none, its number. A side of what was
    /// a box keeps its name, `+x` to `-z`, and the edge between two of them has none of its own.
    pub names: Vec<Arc<str>>,
    /// The ids of the points themselves, which stay when the outline is turned round.
    pub points: Vec<Arc<str>>,
    /// Which of its own axes it is pulled along: 2 is Z. The outline lies in the two that come after it, so along X it is drawn in Y
    /// and Z.
    pub along: usize,
}

impl Pulled {
    /// Which of its own axes its outline is wide and high along, and which it is pulled along.
    pub fn ways(&self) -> [usize; 3] {
        [1, 2, 3].map(|i| (self.along + i) % 3)
    }

    /// Where it is, with the outline in X and Y.
    pub fn spot(&self) -> Spot {
        let own = Spot::new(self.at, self.degrees, 1.0);
        Spot {
            axes: self.ways().map(|k| own.axes[k]),
            ..own
        }
    }

    /// The side a name like `s3` or `s` and the id of a point speaks of, by the number of the point it starts at.
    pub fn side(&self, name: &str) -> Option<usize> {
        if name.starts_with(['+', '-']) {
            return self.names.iter().position(|n| **n == *name);
        }
        let id = name.strip_prefix('s')?;
        self.names.iter().position(|n| **n == *id).or_else(|| id.parse().ok())
    }
}

/// How the sides and the ends of what is pulled lean.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lean {
    /// How far they move out with each meter up.
    pub rate: f64,
    /// How high the outline is as it was drawn.
    pub level: f64,
    /// How much higher the bottom and the top lie with each meter along X and along Y.
    pub ends: [[f64; 2]; 2],
}

impl Lean {
    /// How far the sides have moved out at this height.
    pub(crate) fn grows(self, z: f64) -> f64 {
        self.rate * (z - self.level)
    }

    /// How much nearer a side is than it looks along the outline.
    pub(crate) fn nearer(self) -> f64 {
        1.0 / (1.0 + self.rate * self.rate).sqrt()
    }

    pub(crate) fn is_upright(self) -> bool {
        self.rate == 0.0 && self.ends == [[0.0; 2]; 2]
    }

    /// How far a place is outside of the bottom and the top, which are this far from the middle.
    pub(crate) fn past_ends(self, [x, y, z]: [f64; 3], tall: f64) -> [f64; 2] {
        let [low, high] = self.ends.map(|[u, v]| u * x + v * y);
        let [a, b] = self.ends.map(level);
        [(low - tall - z) * a, (z - tall - high) * b]
    }

    /// How fast values grow at least with the distance from a box around it. Not for sides that run along with an end.
    pub(crate) fn grows_outside(self) -> f64 {
        let (side, steep) = (self.rate.abs(), self.ends.map(|[u, v]| u.hypot(v)));
        let (steep, flat) = (steep[0].max(steep[1]), self.nearer());
        let (up, end) = (std::f64::consts::SQRT_2 * steep, 1.0 / (1.0 + steep * steep).sqrt());
        // as far beside the box and over it as a value of 1 goes
        let free = (1.0 - side * up).max(0.05);
        let (beside, over) = ((1.0 / flat + side / end) / free, (1.0 / end + up / flat) / free);
        1.0 / (2.0 * beside * beside + over * over).sqrt()
    }

    /// How fast values can grow where an edge is round, for sides and ends that aren't square to each other.
    pub(crate) fn slope(self) -> f64 {
        let steep = self.ends.map(|e| (1.0 - level(e) * level(e)).sqrt());
        // at a round corner two sides move out at once
        let side = self.rate.abs() * self.nearer();
        let corner = 1.0 + side * side;
        let along = (std::f64::consts::SQRT_2 * side + steep[0].max(steep[1])).min(corner.sqrt());
        (0.5 * (corner + 1.0 + libm::hypot(corner - 1.0, 2.0 * along))).sqrt()
    }
}

/// How level a slope is: 1 when it is.
fn level([u, v]: [f64; 2]) -> f64 {
    1.0 / (1.0 + u * u + v * v).sqrt()
}

/// How an outline ends at its top and bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ends {
    /// The edges there have what `low` and `high` say.
    Edged,
    /// Every edge has the same flat bevel, so three of them meet at a corner. Only with [`Contour::Box`]: around any other outline
    /// its distances are too long.
    Block,
    /// As [`Ends::Edged`], but an offset keeps the corners there sharp: it was cut to length by two planes.
    Cut,
    /// As [`Ends::Edged`], of what is cut out. Its low and its high end have so much air past them: 0 at one that is a wall of the
    /// cut, or is in the part anywhere. An end in the air is a mouth, and an offset of the part leaves it open, see
    /// [`Shape::with_mouths`].
    Open([f64; 2]),
    /// As [`Ends::Edged`], of a face that was drawn on another: only its top is there, as part of the surface. The walls are where that
    /// ends, and have no height. Only with [`SeamKind::Drawn`].
    Drawn,
    /// As [`Ends::Open`], of a drawn face that was pushed in: its floor is called `+z`, as the face was.
    Pushed([f64; 2]),
}

impl Ends {
    /// How much air is past the low and the high end of what is cut out.
    pub fn air(self) -> Option<[f64; 2]> {
        match self {
            Ends::Open(air) | Ends::Pushed(air) => Some(air),
            _ => None,
        }
    }

    /// The same with other air, where there is some.
    pub fn with_air(self, air: [f64; 2]) -> Ends {
        match self {
            Ends::Open(_) => Ends::Open(air),
            Ends::Pushed(_) => Ends::Pushed(air),
            other => other,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Contour {
    Box,
    Circle,
    Sides(u32),
    /// From point to point and back to the first, straight or round. Its round corners go on outside of it. With a corner below 0 the sides
    /// lie that far inside of the line.
    Drawn(Vec<LinePoint>),
}

/// How an edge is taken off: sharp at size 0, else rounded, or with a flat bevel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bend {
    pub size: f64,
    pub flat: bool,
}

impl fmt::Debug for Shape {
    /// Without `whole`, which is there or not and says nothing new.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut all = f.debug_struct("Shape");
        all.field("kind", &self.kind).field("by", &self.by);
        all.field("partly", &self.partly).finish()
    }
}

impl Shape {
    /// The plane that the last step of this shape mirrors it across: a point on it, and which way it faces. Of a mirror that keeps one
    /// half that is to this half. None when the last step is no mirror.
    pub fn mirror(&self) -> Option<[[f64; 3]; 2]> {
        let fold = |s: &Shape| match s.kind {
            ShapeKind::Changed {
                change: Change::Mirror(axis),
                ..
            } => Some(axis),
            _ => None,
        };
        let image = |s: &Shape| match &s.kind {
            ShapeKind::Changed {
                of,
                change: Change::Copies(_),
            } => match &of.kind {
                ShapeKind::Changed {
                    change: Change::Matrix(to),
                    ..
                } if of.by == self.by => Some(*to),
                _ => None,
            },
            _ => None,
        };
        if let Some(axis) = fold(self) {
            return Some([[0.0; 3], Spot::HERE.axes[axis]]);
        }
        match &self.kind {
            ShapeKind::Placed(spot, of) if of.by == self.by => Some([spot.at, spot.axes[fold(of)?]]),
            // where a mirror image is twice as far away as the plane, and what its axes lost shows which way that faces
            ShapeKind::Joined { b, .. } => {
                let to = image(b.first()?)?;
                let lost: [[f64; 3]; 3] = std::array::from_fn(|k| sub(Spot::HERE.axes[k], to[k]));
                let most = lost.into_iter().max_by(|a, b| long(*a).total_cmp(&long(*b)))?;
                (long(most) > 1e-9).then(|| [scale(to[3], 0.5), unit(most)])
            }
            _ => None,
        }
    }

    /// The planes it is mirrored across: a point on each, and which way it faces, of length 1. None of what is bent after that, for there
    /// the plane is bent too. Of a shape of very many steps and copies only some.
    pub fn mirrors(self: &Arc<Shape>) -> Vec<[[f64; 3]; 2]> {
        const STEPS: usize = 4000;
        const PLANES: usize = 32;
        // where X, Y and Z point there, and where its middle is
        type There = [[f64; 3]; 4];
        let goes = |there: &There, p: [f64; 3]| (0..3).fold([0.0; 3], |all, k| add(all, scale(there[k], p[k])));
        let within = |there: &There, own: &There| -> There {
            let at = add(there[3], goes(there, own[3]));
            [goes(there, own[0]), goes(there, own[1]), goes(there, own[2]), at]
        };
        let spot = |s: &Spot| {
            [
                scale(s.axes[0], s.size),
                scale(s.axes[1], s.size),
                scale(s.axes[2], s.size),
                s.at,
            ]
        };
        let mut all: Vec<[[f64; 3]; 2]> = vec![];
        let mut next = vec![(self, spot(&Spot::HERE))];
        let mut left = STEPS;
        while let Some((shape, there)) = next.pop()
            && left > 0
            && all.len() < PLANES
        {
            left -= 1;
            match &shape.kind {
                ShapeKind::Placed(at, of) => next.push((of, within(&there, &spot(at)))),
                ShapeKind::Joined { a, b, .. } => next.extend(b.iter().chain([a]).map(|of| (of, there))),
                ShapeKind::Changed { of, change } => match change {
                    Change::Mirror(axis) => {
                        // square to the two ways that lie in the plane, also when they are slanted
                        let out = unit(cross(there[(axis + 1) % 3], there[(axis + 2) % 3]));
                        let same = |[at, n]: &[[f64; 3]; 2]| {
                            let off = sub(there[3], *at);
                            dot(*n, out).abs() > 1.0 - 1e-12 && dot(off, *n).abs() <= 1e-9 * (1.0 + long(off))
                        };
                        if !all.iter().any(same) {
                            all.push([there[3], out]);
                        }
                        let mut beyond = there;
                        beyond[*axis] = scale(beyond[*axis], -1.0);
                        next.extend([(of, beyond), (of, there)]);
                    }
                    Change::Matrix(own) => next.push((of, within(&there, own))),
                    Change::Deform(_) => {}
                    change => match change.spots() {
                        Some(spots) => next.extend(spots.iter().take(PLANES).map(|s| (of, within(&there, &spot(s))))),
                        None => next.push((of, there)),
                    },
                },
                _ => {}
            }
        }
        all
    }

    /// How many solids it is made of, those that cut too. Counts no further than a million.
    pub fn many(self: &Arc<Shape>) -> u64 {
        let (mut left, mut many) = (vec![self], 0u64);
        while let Some(shape) = left.pop().filter(|_| many < 1_000_000) {
            let from = shape.from();
            many += u64::from(from.is_empty());
            left.extend(from);
        }
        many
    }

    /// Boxes around all places where this is not as the other, when they differ in nothing but their tiles, as after a stroke. None: they may
    /// differ anywhere.
    pub fn unlike(self: &Arc<Shape>, other: &Arc<Shape>) -> Option<Vec<[[f64; 3]; 2]>> {
        if Arc::ptr_eq(self, other) {
            return Some(vec![]);
        }
        let tiled = |shape: &Arc<Shape>| match &shape.kind {
            ShapeKind::Changed {
                of,
                change: Change::Tiles { all, .. },
            } if !shape.partly => Some((of.clone(), all.clone())),
            _ => None,
        };
        // one without any is as if none of them lay over it
        let bare = |shape: &Arc<Shape>| (shape.clone(), vec![]);
        let ((below, mut old), (other_below, mut new)) = match (tiled(self), tiled(other)) {
            (Some(_), Some(b)) if Arc::ptr_eq(&b.0, self) => (bare(self), b),
            (Some(a), Some(_)) if Arc::ptr_eq(&a.0, other) => (a, bare(other)),
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, bare(other)),
            (None, Some(b)) => (bare(self), b),
            (None, None) => return None,
        };
        let mut all = below.unlike(&other_below)?;
        // those of one size belong together
        let fits = |a: &(Within, Arc<Tiles>), b: &(Within, Arc<Tiles>)| {
            (a.0, a.1.cell, a.1.stretch) == (b.0, b.1.cell, b.1.stretch)
        };
        while let Some(one) = old.pop() {
            let none = || (one.0, Arc::new(Tiles::new(one.1.cell)));
            let same = new.iter().position(|b| fits(&one, b)).map(|i| new.remove(i));
            all.extend(one.1.unlike(&same.unwrap_or_else(none).1));
        }
        all.extend(new.iter().flat_map(|(_, tiles)| tiles.unlike(&Tiles::new(tiles.cell))));
        Some(all)
    }

    pub fn new(kind: ShapeKind, by: &Arc<str>) -> Arc<Shape> {
        Shape::made(kind, by, false)
    }

    /// Stands for what a node makes that is not here yet.
    pub fn partly(kind: ShapeKind, by: &Arc<str>) -> Arc<Shape> {
        Shape::made(kind, by, true)
    }

    fn made(kind: ShapeKind, by: &Arc<str>, partly: bool) -> Arc<Shape> {
        let mut shape = Shape {
            kind,
            by: by.clone(),
            partly,
            whole: OnceLock::new(),
            hold: OnceLock::new(),
            rims: Mutex::default(),
            bevels: Mutex::default(),
            holds: 0,
            tiled: false,
            has_drawn: false,
            caged: false,
        };
        let inside = shape.from().into_iter().fold(0, |all, s| all | s.holds);
        shape.holds = inside | mark(by);
        let has_own = matches!(
            &shape.kind,
            ShapeKind::Changed {
                change: Change::Tiles { .. },
                ..
            }
        );
        shape.tiled = has_own || shape.from().iter().any(|s| s.tiled);
        let is_drawn = matches!(&shape.kind, ShapeKind::Joined { seam, .. } if seam.kind == SeamKind::Drawn);
        shape.has_drawn = is_drawn || shape.from().iter().any(|s| s.has_drawn);
        shape.caged = matches!(shape.kind, ShapeKind::Cage(_)) || shape.from().iter().any(|s| s.caged);
        Arc::new(shape)
    }

    /// Whether tiles are in it: it can take hundreds of megabytes then, and little without.
    pub fn is_tiled(&self) -> bool {
        self.tiled
    }

    /// What a flat face is bounded by, see [`Twin::rims`]. None when it is gone, or isn't flat. While something is dragged that was made
    /// out of the face, the same is asked for each picture, so the last ones are kept.
    pub fn rims(self: &Arc<Shape>, face: &Face, rest: [f64; 3], near: [f64; 3], with: &[Face]) -> Option<Arc<Rims>> {
        self.lines_around(face, rest, near, Some(with))
    }

    /// The same as if no face in its plane were parted from another, by a loop cut or by what was drawn there.
    pub fn whole_rims(self: &Arc<Shape>, face: &Face, rest: [f64; 3], near: [f64; 3]) -> Option<Arc<Rims>> {
        self.lines_around(face, rest, near, None)
    }

    fn lines_around(
        self: &Arc<Shape>,
        face: &Face,
        rest: [f64; 3],
        near: [f64; 3],
        with: Option<&[Face]>,
    ) -> Option<Arc<Rims>> {
        const KEPT: usize = 32;
        let known = || self.rims.lock().unwrap_or_else(PoisonError::into_inner);
        let asked = [rest, near];
        if let Some((.., made)) = known()
            .iter()
            .find(|(f, w, at, _)| f == face && w.as_deref() == with && *at == asked)
        {
            return made.clone();
        }
        let made = Twin::new(self).lines_around(face, rest, near, with).ok().flatten();
        // all of it is covered by something now
        let made = made.filter(|rims| !rims.all.is_empty()).map(Arc::new);
        let mut all = known();
        if all.len() == KEPT {
            all.remove(0);
        }
        all.push((face.clone(), with.map(Into::into), asked, made.clone()));
        made
    }

    /// A box that surely holds all of it, perhaps with room. Quick for a shape with many cuts: what is cut out makes it no larger,
    /// and what was asked once is known.
    pub fn hold(self: &Arc<Shape>) -> [[f64; 3]; 2] {
        let mut of = self;
        while of.hold.get().is_none()
            && let ShapeKind::Joined { a, how, seam, .. } = &of.kind
            && *how == Operation::Subtract
            && seam.kind != SeamKind::Tongue
        {
            of = a;
        }
        let hold = *of.hold.get_or_init(|| Gauge::new(of).hold());
        *self.hold.get_or_init(|| hold)
    }

    /// The same shape somewhere else: scaled, turned about X, then Y, then Z, then moved.
    pub fn placed(self: &Arc<Shape>, at: [f64; 3], degrees: [f64; 3], size: f64) -> Arc<Shape> {
        let spot = Spot::new(at, degrees, size);
        Shape::new(ShapeKind::Placed(spot, self.clone()), &self.by)
    }

    /// Where the cages in it go through themselves, by lines. Those in copies and bent ones are left out.
    pub fn crossings(&self) -> Vec<[[f64; 3]; 2]> {
        let all = self.cages().into_iter();
        all.flat_map(|(cage, spot)| {
            let lines = cage.crossings.iter();
            lines.map(move |ends| ends.map(|p| spot.outside(p)))
        })
        .collect()
    }

    /// The edges of these that can't be seen on the surface, as the faces beside them lie in one plane, and the way out of it. Also the
    /// lines around faces that were drawn on others.
    pub fn partings(self: &Arc<Shape>) -> Vec<([[f64; 3]; 2], [f64; 3])> {
        let all = self.cages().into_iter();
        let all = all.flat_map(|(cage, spot)| {
            let lines = cage.partings();
            lines.map(move |(ends, out)| (ends.map(|p| spot.outside(p)), spot.turn(out)))
        });
        let drawn = match self.has_drawn {
            true => drawn_lines(&Gauge::new(self)),
            false => vec![],
        };
        self.on_surface(all.collect()).into_iter().chain(drawn).collect()
    }

    /// What is left of lines on its free shapes where they are its surface: not over a pocket, past a round, or inside of what was joined on.
    pub fn on_surface<T: Copy>(self: &Arc<Shape>, lines: Vec<([[f64; 3]; 2], T)>) -> Vec<([[f64; 3]; 2], T)> {
        let mut of = self;
        while let ShapeKind::Placed(_, inner)
        | ShapeKind::Changed {
            of: inner,
            change: Change::Material(_) | Change::Inside(_),
        } = &of.kind
        {
            of = inner;
        }
        if lines.is_empty() || matches!(of.kind, ShapeKind::Cage(_)) {
            return lines;
        }
        let gauge = Gauge::new(self);
        let [low, high] = gauge.size();
        let size = long(sub(high, low));
        let mut probe = gauge.probe();
        let mut left = vec![];
        for ([a, b], what) in lines {
            let at = |part: f64| add(a, scale(sub(b, a), part));
            let mut shows = |part: f64| probe.value(at(part)).abs() <= 1e-5 * size;
            // a gap shorter than a step is not seen
            let steps = (64.0 * long(sub(b, a)) / size).ceil().clamp(2.0, 64.0);
            let mut from = shows(0.0).then_some(0.0);
            for i in 1..=steps as u32 {
                let (before, here) = (f64::from(i - 1) / steps, f64::from(i) / steps);
                let is = shows(here);
                if is != from.is_some() {
                    let (mut on, mut off) = if is { (here, before) } else { (before, here) };
                    for _ in 0..20 {
                        let middle = 0.5 * (on + off);
                        *(if shows(middle) { &mut on } else { &mut off }) = middle;
                    }
                    match from.take() {
                        None => from = Some(on),
                        Some(from) => left.push(([at(from), at(on)], what)),
                    }
                }
            }
            left.extend(from.map(|from| ([at(from), b], what)));
        }
        left
    }

    fn cages(&self) -> Vec<(&Cage, Spot)> {
        let mut all = vec![];
        let mut left = vec![(self, Spot::new([0.0; 3], [0.0; 3], 1.0))];
        // a file can hold a shape made of itself twice, over and over: the same at the same place is looked at once
        let mut seen = HashSet::new();
        while let Some((shape, spot)) = left.pop() {
            let place = [&[spot.at], &spot.axes[..]].concat().concat();
            let place: Vec<u64> = place.iter().chain([&spot.size]).map(|x| x.to_bits()).collect();
            if !shape.caged || !seen.insert((std::ptr::from_ref(shape), place)) {
                continue;
            }
            match &shape.kind {
                ShapeKind::Cage(cage) => all.push((&**cage, spot)),
                ShapeKind::Placed(at, of) => left.push((of, spot.then(at))),
                ShapeKind::Joined { .. }
                | ShapeKind::Changed {
                    change: Change::Material(_) | Change::Inside(_),
                    ..
                } => left.extend(shape.from().into_iter().map(|of| (&**of, spot))),
                _ => {}
            }
        }
        all
    }

    /// The shapes it is made from.
    pub fn from(&self) -> Vec<&Arc<Shape>> {
        match &self.kind {
            ShapeKind::Placed(_, of) | ShapeKind::Changed { of, .. } => vec![of],
            ShapeKind::Joined { a, b, .. } => std::iter::once(a).chain(b).collect(),
            ShapeKind::Between { a, b, .. } => vec![a, b],
            _ => vec![],
        }
    }

    /// The same step made from other shapes. None when they are the same.
    pub(crate) fn made_of(&self, of: &dyn Fn(&Arc<Shape>) -> Arc<Shape>) -> Option<ShapeKind> {
        if self.from().into_iter().all(|s| Arc::ptr_eq(&of(s), s)) {
            return None;
        }
        Some(match &self.kind {
            ShapeKind::Placed(spot, a) => ShapeKind::Placed(*spot, of(a)),
            ShapeKind::Joined { a, b, how, seam } => ShapeKind::Joined {
                a: of(a),
                b: b.iter().map(of).collect(),
                how: *how,
                seam: *seam,
            },
            ShapeKind::Between { a, b, amount, grown } => ShapeKind::Between {
                a: of(a),
                b: of(b),
                amount: *amount,
                grown: *grown,
            },
            ShapeKind::Changed { of: a, change } => ShapeKind::Changed {
                of: of(a),
                change: change.clone(),
            },
            _ => return None,
        })
    }
}

impl Inside {
    /// Which ring or layer a place lies in.
    pub fn number(&self, p: [f64; 3]) -> f64 {
        let to = sub(p, self.origin);
        let along = dot(to, self.axis);
        match self.rings {
            true => long(sub(to, scale(self.axis, along))) / self.spacing,
            false => along / self.spacing,
        }
    }
}

impl Seam {
    pub const SHARP: Seam = Seam {
        kind: SeamKind::Sharp,
        size: 0.0,
        steps: 0,
    };
}

impl ShapeKind {
    fn take(&mut self) -> Vec<Arc<Shape>> {
        match std::mem::replace(self, ShapeKind::Unknown) {
            ShapeKind::Placed(_, of) | ShapeKind::Changed { of, .. } => vec![of],
            ShapeKind::Between { a, b, .. } => vec![a, b],
            ShapeKind::Joined { a, mut b, .. } => {
                b.push(a);
                b
            }
            _ => vec![],
        }
    }
}

impl Drop for Shape {
    /// Without calling itself for each shape inside another, for which a long chain has too many.
    fn drop(&mut self) {
        let mut left = self.kind.take();
        while let Some(shape) = left.pop() {
            if let Some(mut shape) = Arc::into_inner(shape) {
                left.extend(shape.kind.take());
            }
        }
    }
}

/// Where X, Y and Z point after turning about X, then Y, then Z. To the bit the same on every PC.
pub fn turned(degrees: [f64; 3]) -> [[f64; 3]; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(|d| match d {
        d if d % 90.0 == 0.0 => [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(d / 90.0).rem_euclid(4.0) as usize],
        d => libm::sincos(d.to_radians()),
    });
    [
        [cz * cy, sz * cy, -sy],
        [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
        [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx],
    ]
}
