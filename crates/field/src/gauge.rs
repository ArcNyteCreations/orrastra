// SPDX-License-Identifier: GPL-3.0-or-later
//! Measures a shape: how far a place is from its surface, where a ray meets it, and who made that spot.
//!
//! The steps of a shape give a value: 0 on the surface, below it inside. Seams, bends and halfway shapes make it grow faster or
//! slower than the distance. So no question trusts the value alone: [`Probe::look`] gives the least and the most of it within a
//! ball, and a ball in which it keeps its sign holds no surface.

mod routes;

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};

use crate::deform::{Deform, Deformed};
use crate::leaf::{HIGH, Leaf};
use crate::loft::Lofted;
use crate::nurbs::Smooth;
use crate::outline::straight_line;
use crate::shape::{Change, Inside, Material, Operation, Pulled, Relief, Seam, SeamKind, Shape, ShapeKind, Spot};
use crate::solid::both;
use crate::sweep::{Swept, beside, outward};
use crate::tiles::{Tiles, Within};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};
use crate::{Tree, V3};

pub use routes::Gone;
pub(crate) use routes::Route;

type P3 = [f64; 3];
pub(crate) type Box3 = [P3; 2];

/// Farther than anything is.
const FAR: f64 = 1e6;
/// How many steps one question may look at. Only a shape that is made of itself again and again, in the same place, comes there.
const MOST: u32 = 1 << 22;

/// A shape made ready to be measured, however many steps it has.
#[derive(Debug)]
pub struct Gauge {
    pub(crate) shape: Arc<Shape>,
    pub(crate) nodes: Vec<Node>,
    /// Around each node that is a shape: [`Gauge::bounds`] with what seams add past it, [`Gauge::hold`] and [`Gauge::bounds`] of it.
    pub(crate) boxes: Vec<[Box3; 3]>,
    /// How many use each.
    users: Vec<u32>,
    pub(crate) root: usize,
    leaves: Vec<Arc<str>>,
    /// Where the middle of each lies from the axes it is told by.
    offs: Vec<P3>,
    /// The node of each.
    places: Vec<u32>,
    materials: Vec<Arc<Material>>,
    /// The steps that copy, by the number the copies have them under, and whether these have ids.
    copied: Vec<(Arc<str>, bool)>,
    said: Box3,
    seams: Box3,
    hold: Box3,
}

/// Whose surface is nearest to a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owner {
    /// In [`Gauge::leaves`]: the solid it lies on.
    pub leaf: u32,
    /// Which copy of it: 0 for the first, else made of the ids and numbers of the steps that copied it.
    pub copy: u64,
    /// In [`Gauge::materials`].
    pub material: Option<u32>,
    /// The place as the solid's own axes see it.
    pub at: P3,
    /// Which ring or layer it lies in, where a part has some.
    pub ring: Option<f64>,
}

/// What a face of a shape is called for good. It holds when steps, copies or points are added elsewhere.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Face {
    /// The id of the node that made the solid.
    pub by: Arc<str>,
    /// Which of the solids of that node.
    pub solid: u32,
    /// `+x` to `-z`, `s` and what the side of a drawn outline is called, or `wall` for a round one. `p` and the id of a point
    /// of the outline stands for the edge there.
    pub side: String,
    /// The steps that copied it, from the solid outward, and which copy it is. The first goes without, except where the copies
    /// have ids of their own.
    pub copies: Vec<(Arc<str>, Which)>,
}

/// Which of the copies a step made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Which {
    /// By its number, or by the id of the point it is on.
    Copy(i64),
    /// However many there are.
    Every,
}

/// The number for one copy of a step, the same on every PC and in every version (FNV-1a).
fn nth(by: &str, id: i64) -> u64 {
    if id == 0 {
        return 0;
    }
    let bytes = by.bytes().chain(id.to_le_bytes());
    bytes.fold(0xcbf2_9ce4_8422_2325, |all, b| {
        (all ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[derive(Clone, Copy, Debug)]
struct Seen {
    low: f64,
    high: f64,
    who: Owner,
}

/// Where a ray meets the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub far: f64,
    pub at: P3,
    pub who: Owner,
}

#[derive(Debug)]
pub(crate) enum Node {
    Nothing,
    Leaf(u32, Box<Leaf>),
    Placed(Spot, usize),
    /// The nearest of many.
    Least(Group),
    /// The first without the others.
    Without(usize, Group),
    /// Joined one after the other, with seams.
    Chain(usize, Vec<Joined>),
    Between(usize, usize, f64, f64),
    Shell(usize, f64),
    Offset(usize, f64),
    /// What is mirrored, the axis, the number of the copy and the step in [`Gauge::copied`].
    Mirror(usize, usize, u64, u32),
    Relief(usize, Relief, f64, f64),
    /// And the box that holds what comes out.
    Deform(usize, Box<Deformed>, Box3),
    /// The way back from the world, and how much nearer things are there at least.
    Matrix(usize, P3, [P3; 3], f64),
    Tiles(usize, Vec<(Within, Arc<Tiles>)>),
    Material(usize, u32),
    Inside(usize, Inside),
    /// The first, where the top of the second is a face of its own that lies in its surface, no farther than this from it.
    Drawn(usize, usize, f64, Around),
}

/// A box that holds all of a node, and how fast the value grows outside of it with the distance to it, at least.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Around {
    low: V3,
    high: V3,
    grows: f64,
}

impl Around {
    /// The least a value can be within `d` of a place.
    fn least(&self, p: P3, d: f64) -> f64 {
        let far = beside(p, self.low.map(f64::from), self.high.map(f64::from));
        if far > d {
            self.grows * (far - d)
        } else {
            f64::NEG_INFINITY
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Group {
    pub items: Vec<Item>,
    /// Those that grow at all, to be found by their boxes.
    tree: Tree,
    sorted: Vec<u32>,
    rest: Vec<u32>,
    grows: f64,
}

#[derive(Debug)]
pub(crate) struct Item {
    pub node: usize,
    pub spot: Option<Copied>,
    around: Around,
}

/// Where a copy is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Copied {
    pub at: Spot,
    /// As it goes into [`Owner::copy`].
    copy: u64,
    /// The step in [`Gauge::copied`], and which of its copies.
    by: u32,
    id: i64,
}

#[derive(Debug)]
pub(crate) struct Joined {
    pub how: Operation,
    pub seam: Seam,
    pub node: usize,
    around: Around,
}

/// What is known about a shape while it is made ready.
#[derive(Clone, Copy)]
struct Known {
    node: usize,
    /// The box the old app gives, which people see, the same with what seams add past it, and one that surely holds it.
    said: Box3,
    seams: Box3,
    hold: Box3,
    grows: f64,
    /// The same close to it, also where it is bent, for the room a seam needs.
    near: f64,
    /// How far along each axis the surface may move out for each meter the value drops, as long as it stays within `hold`.
    far: P3,
    /// The same in the direction in which it is the most.
    farthest: f64,
}

impl Known {
    /// `seams` when the value drops by this much. The value of what is bent is right again outside of `hold`, so the surface moves
    /// no farther past that than the value says.
    fn seams_after(&self, by: f64) -> Box3 {
        common(self.out(self.seams, by), grown(self.hold, self.room(by)))
    }

    /// This box with what the surface may move along each axis.
    fn out(&self, [low, high]: Box3, by: f64) -> Box3 {
        let far = self.far.map(|far| if by > 0.0 { (by * far).min(ENDLESS) } else { 0.0 });
        [sub(low, far), add(high, far)]
    }

    /// How far the surface may move out when the value drops by this much.
    fn room(&self, by: f64) -> f64 {
        match by / self.near {
            _ if by <= 0.0 => 0.0,
            far if far <= ENDLESS => far,
            _ => ENDLESS,
        }
    }

    fn around(&self) -> Around {
        let [low, high] = outward(self.hold[0], self.hold[1]);
        Around {
            low,
            high,
            grows: self.grows,
        }
    }
}

/// Farther than anything is, but not so far that its box can't be turned.
const ENDLESS: f64 = 1e9;
const EMPTY: Box3 = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];

fn round_both([a, b]: Box3, [c, d]: Box3) -> Box3 {
    [
        std::array::from_fn(|i| a[i].min(c[i])),
        std::array::from_fn(|i| b[i].max(d[i])),
    ]
}

fn with_room([low, high]: Box3) -> Box3 {
    let long = (0..3).fold(f64::NEG_INFINITY, |a, i| a.max(high[i] - low[i]));
    grown([low, high], 0.01 * long)
}

pub(crate) fn grown([low, high]: Box3, by: f64) -> Box3 {
    [low.map(|x| x - by), high.map(|x| x + by)]
}

fn corners([low, high]: Box3) -> impl Iterator<Item = P3> {
    (0..8).map(move |i| std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] }))
}

fn round_all(points: impl Iterator<Item = P3>) -> Box3 {
    points.fold(EMPTY, |all, p| round_both(all, [p, p]))
}

impl Gauge {
    pub fn new(shape: &Arc<Shape>) -> Gauge {
        let mut gauge = Gauge {
            shape: shape.clone(),
            nodes: vec![],
            boxes: vec![],
            users: vec![],
            root: 0,
            leaves: vec![],
            offs: vec![],
            places: vec![],
            materials: vec![],
            copied: vec![],
            said: EMPTY,
            seams: EMPTY,
            hold: EMPTY,
        };
        let key = |s: &Arc<Shape>| Arc::as_ptr(s) as usize;
        // what a shape is made from comes before it
        let (mut order, mut used) = (vec![], HashMap::<usize, u32>::new());
        let mut stack = vec![(shape, false)];
        while let Some((next, done)) = stack.pop() {
            if done {
                order.push(next);
                continue;
            }
            let many = used.entry(key(next)).or_default();
            *many += 1;
            if *many == 1 {
                stack.push((next, true));
                stack.extend(next.from().into_iter().rev().map(|s| (s, false)));
            }
        }
        let mut known = HashMap::<usize, Known>::new();
        for shape in order {
            let of = |s: &Arc<Shape>| (known[&key(s)], used[&key(s)] == 1);
            let made = gauge.add(shape, &of);
            gauge.boxes.resize(gauge.nodes.len(), [EMPTY; 3]);
            let bounds = with_room(made.said);
            gauge.boxes[made.node] = [round_both(bounds, made.seams), made.hold, bounds];
            known.insert(key(shape), made);
        }
        let Known {
            node,
            said,
            seams,
            hold,
            ..
        } = known[&key(shape)];
        (gauge.root, gauge.said, gauge.seams, gauge.hold) = (node, said, seams, hold);
        let mut users = vec![0; gauge.nodes.len()];
        for node in &mut gauge.nodes {
            node.finish();
            node.from(&mut |i| users[i] += 1);
        }
        gauge.users = users;
        gauge
    }

    /// Solids, by the id of the node that made each. What was used first comes first.
    pub fn leaves(&self) -> &[Arc<str>] {
        &self.leaves
    }

    pub fn materials(&self) -> &[Arc<Material>] {
        &self.materials
    }

    /// Whether a part of it has rings or layers inside.
    pub fn has_rings(&self) -> bool {
        self.nodes.iter().any(|node| matches!(node, Node::Inside(..)))
    }

    /// Whether a part of it is a bevel: its numbers say how far the surface is only on the surface.
    pub fn has_bevels(&self) -> bool {
        let is_bevel = |node: &Node| matches!(node, Node::Leaf(_, leaf) if leaf.is_bevel());
        self.nodes.iter().any(is_bevel)
    }

    /// Whether a part of it is stretched or bent: its numbers are smaller than distances all over that part.
    pub fn is_stretched(&self) -> bool {
        let is = |node: &Node| {
            matches!(
                node,
                Node::Matrix(..) | Node::Deform(..) | Node::Relief(..) | Node::Between(..)
            )
        };
        self.nodes.iter().any(is)
    }

    /// Whether a face was drawn on it, so that it lies in the surface of another.
    pub(crate) fn has_drawn(&self) -> bool {
        self.nodes.iter().any(|node| matches!(node, Node::Drawn(..)))
    }

    /// Whether there is anything.
    /// What it measures.
    pub fn shape(&self) -> &Arc<Shape> {
        &self.shape
    }

    pub fn is_empty(&self) -> bool {
        matches!(self.nodes[self.root], Node::Nothing)
    }

    /// Whether it goes on without an end, like a half space, or is as good as endless.
    pub fn is_endless(&self) -> bool {
        const LONG: f64 = 500.0; // meters
        let [low, high] = self.bounds();
        (0..3).any(|k| high[k] - low[k] > LONG)
    }

    /// A box around it, as its steps say it. Of what is bent or blended it can be a little larger than it has to be.
    pub fn size(&self) -> Box3 {
        self.said
    }

    /// A box around it with a little room, as the old app gives it.
    pub fn bounds(&self) -> Box3 {
        with_room(self.said)
    }

    /// The same without that room.
    pub fn said(&self) -> Box3 {
        self.said
    }

    /// For whoever says how large it is: what its steps say of copies goes by the balls around them, and is larger than what holds them.
    pub fn told(&self) -> Box3 {
        let ([low, high], [least, most]) = (self.said, self.hold);
        [0, 1].map(|end| {
            std::array::from_fn(|k| match end {
                0 => low[k].max(least[k]),
                _ => high[k].min(most[k]),
            })
        })
    }

    /// [`Gauge::bounds`], larger where the surface is past it: a seam that bulges, or something bent and then made thicker. For
    /// whoever goes through all of the shape: what is outside is cut off.
    /// The first time it can take half a second for a large shape, so not on the window's thread.
    pub fn whole(&self) -> Box3 {
        *self.shape.whole.get_or_init(|| self.look_around())
    }

    /// Works [`Gauge::whole`] out.
    fn look_around(&self) -> Box3 {
        let (small, large) = (self.bounds(), round_both(self.bounds(), self.seams));
        let size = |[low, high]: Box3| long(sub(high, low));
        if size(large) <= 1.2 * size(small) || size(large) >= ENDLESS {
            return large;
        }
        // It can be far too large, and then a mesh has few faces where the shape is. So look where there surely is nothing.
        let mut found = small;
        self.probe().search(large, 5, &mut found);
        found
    }

    /// The same without the room: for whoever measures it, for a plain box then ends where the shape does.
    pub fn tight(&self) -> Box3 {
        round_both(self.size(), self.seams)
    }

    /// A box that surely holds all of it. Of what is bent it can be far too large.
    pub fn hold(&self) -> Box3 {
        self.hold
    }

    /// To ask it many questions in a row. Each thread needs its own.
    pub fn probe(&self) -> Probe<'_> {
        Probe {
            of: self,
            memo: match self.users.iter().any(|n| *n > 1) {
                true => vec![None; self.nodes.len()],
                false => vec![],
            },
            looked: 0,
            asked: 0,
            rough: false,
            deep: 0,
            lost: false,
        }
    }

    fn put(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn nothing(&mut self) -> Known {
        Known {
            node: self.put(Node::Nothing),
            said: EMPTY,
            seams: EMPTY,
            hold: EMPTY,
            grows: 1.0,
            near: 1.0,
            far: [1.0; 3],
            farthest: 1.0,
        }
    }

    fn is_nothing(&self, k: &Known) -> bool {
        matches!(self.nodes[k.node], Node::Nothing)
    }

    fn add(&mut self, shape: &Arc<Shape>, of: &dyn Fn(&Arc<Shape>) -> (Known, bool)) -> Known {
        let frame = |at: &P3, degrees: &P3, size: f64| Spot::new(*at, *degrees, size);
        let whole = Spot::new([0.0; 3], [0.0; 3], 1.0);
        let leaf = |gauge: &mut Gauge, leaf: Leaf, f: Spot, grows: f64| {
            let [said, hold] = leaf.bounds();
            let id = gauge.leaves.len() as u32;
            gauge.leaves.push(shape.by.clone());
            gauge.offs.push(match &shape.kind {
                ShapeKind::Pulled(Pulled { off, .. }) | ShapeKind::Cone { off, .. } => *off,
                _ => [0.0; 3],
            });
            let mut node = gauge.put(Node::Leaf(id, Box::new(leaf)));
            gauge.places.push(node as u32);
            if f.at != whole.at || f.axes != whole.axes {
                node = gauge.put(Node::Placed(f, node));
            }
            let there = |b: Box3| round_all(corners(b).map(|c| f.outside(c)));
            Known {
                node,
                said: there(said),
                seams: there(said),
                hold: there(hold),
                grows,
                near: grows,
                far: [(1.0 / grows).min(ENDLESS); 3],
                farthest: (1.0 / grows).min(ENDLESS),
            }
        };
        match &shape.kind {
            ShapeKind::Unknown => self.nothing(),
            ShapeKind::Pulled(p) => {
                let made = Leaf::pulled(p);
                let mut f = p.spot();
                if p.turn != 0.0 {
                    let (sin, cos) = libm::sincos(p.turn);
                    let [x, y, z] = f.axes;
                    let x2 = add(scale(x, cos), scale(y, sin));
                    f.axes = [x2, sub(scale(y, cos), scale(x, sin)), z];
                }
                let grows = made.grows();
                leaf(self, made, f, grows)
            }
            ShapeKind::Cone { at, degrees, size, .. } => leaf(self, Leaf::Cone(*size), frame(at, degrees, 1.0), 1.0),
            ShapeKind::Torus { at, degrees, size } => leaf(self, Leaf::Torus(*size), frame(at, degrees, 1.0), 1.0),
            ShapeKind::Cage(cage) if cage.is_empty() => self.nothing(),
            ShapeKind::Cage(cage) => leaf(self, Leaf::Cage(cage.clone()), whole, 1.0),
            ShapeKind::HalfSpace { normal, offset } => leaf(self, Leaf::HalfSpace(unit(*normal), *offset), whole, 1.0),
            ShapeKind::Revolved(points, _) => {
                leaf(self, Leaf::Revolved(straight_line(points.iter().copied())), whole, 1.0)
            }
            ShapeKind::Sweep(sweep) => {
                let made = Swept::new(sweep);
                let grows = 1.0 / made.grows;
                leaf(self, Leaf::Sweep(made), whole, grows)
            }
            ShapeKind::Loft(loft) => {
                let made = Lofted::new(loft);
                let grows = made.grows;
                leaf(self, Leaf::Loft(made), whole, grows)
            }
            ShapeKind::Surface(surface) => leaf(self, Leaf::Surface(Smooth::new(surface)), whole, 1.0),
            ShapeKind::Thread(thread) => leaf(self, Leaf::Thread(*thread), whole, 1.0),
            ShapeKind::Lattice {
                pattern,
                cell,
                thickness,
            } => leaf(self, Leaf::Lattice(*pattern, *cell, *thickness), whole, 0.0),
            ShapeKind::Edge {
                faces,
                ends,
                size,
                flat,
                outside,
            } => leaf(self, Leaf::edge(*faces, *ends, *size, *flat, *outside), whole, 1.0),
            ShapeKind::Rim {
                face,
                middle,
                radius,
                hole,
                size,
                flat,
                outside,
            } => {
                let made = Leaf::Rim {
                    face: *face,
                    middle: *middle,
                    radius: *radius,
                    hole: *hole,
                    size: *size,
                    flat: *flat,
                    outside: *outside,
                };
                leaf(self, made, whole, 1.0)
            }
            ShapeKind::Bevel(bevel) => leaf(self, Leaf::bevel(bevel), whole, 1.0),
            ShapeKind::Placed(f, a) => {
                let (a, _) = of(a);
                if self.is_nothing(&a) {
                    return a;
                }
                let there = |b: Box3| round_all(corners(b).map(|c| f.outside(c)));
                Known {
                    node: self.put(Node::Placed(*f, a.node)),
                    said: there(a.said),
                    seams: there(a.seams),
                    hold: there(a.hold),
                    far: [a.farthest; 3],
                    ..a
                }
            }
            ShapeKind::Joined { a, b, how, seam } => {
                let b: Vec<_> = b.iter().map(of).collect();
                let said = b.iter().fold(of(a).0.said, |all, (b, _)| round_both(all, b.said));
                let mut made = b.into_iter().fold(of(a), |a, b| (self.join(a, b, *how, *seam), true)).0;
                if *how == Operation::Union && !self.is_nothing(&made) {
                    // others bulge too where two sides are level, but people read this one as the size: `seams` has them
                    let smooth = if seam.kind == SeamKind::Smooth {
                        0.25 * seam.size
                    } else {
                        0.0
                    };
                    made.said = grown(said, smooth);
                }
                made
            }
            ShapeKind::Between { a, b, amount, grown: g } => {
                let ((a, _), (b, _)) = (of(a), of(b));
                if self.is_nothing(&a) || self.is_nothing(&b) {
                    return if *amount > 0.5 { b } else { a };
                }
                let near = a.near.min(b.near);
                let both = Known {
                    seams: round_both(a.seams, b.seams),
                    hold: round_both(a.hold, b.hold),
                    near,
                    far: larger(a.far, b.far),
                    farthest: a.farthest.max(b.farthest),
                    ..a
                };
                Known {
                    node: self.put(Node::Between(a.node, b.node, *amount, *g)),
                    said: grown(round_both(a.said, b.said), g.max(0.0)),
                    seams: both.seams_after(g.max(0.0)),
                    hold: grown(both.hold, both.room(g.max(0.0))),
                    grows: a.grows.min(b.grows),
                    ..both
                }
            }
            ShapeKind::Changed { of: a, change } => {
                let (a, _) = of(a);
                if self.is_nothing(&a) {
                    return a;
                }
                self.change(a, change, &shape.by)
            }
        }
    }

    /// `once`: nothing else uses the shape, so what it is made of can be taken over.
    fn join(&mut self, (a, once): (Known, bool), (b, b_once): (Known, bool), how: Operation, seam: Seam) -> Known {
        let marks = seam.kind.marks() && seam.size > 0.0;
        if self.is_nothing(&b) {
            return if how == Operation::Intersect && !marks { b } else { a };
        }
        if self.is_nothing(&a) {
            return if how == Operation::Union && !marks { b } else { a };
        }
        if seam.kind == SeamKind::Drawn {
            let node = self.put(Node::Drawn(a.node, b.node, seam.size, b.around()));
            return Known { node, ..a };
        }
        let sharp = seam.kind == SeamKind::Sharp || seam.size <= 0.0;
        let r = if sharp { 0.0 } else { seam.size };
        let mut near = a.near.min(b.near);
        let (mut far, mut farthest) = (larger(a.far, b.far), a.farthest.max(b.farthest));
        if how == Operation::Intersect && !marks {
            // what is cut out of a lattice moves out no farther than what cut it: it stays in both
            let is_in = |a: &Known, b: &Known| common(a.hold, b.hold) == a.hold && common(a.seams, b.seams) == a.seams;
            if let Some((one, _)) = [(&a, &b), (&b, &a)].iter().find(|(a, b)| is_in(a, b)) {
                (near, far, farthest) = (one.near, one.far, one.farthest);
            }
        }
        let pad = r * match seam.kind {
            SeamKind::Sharp => 0.0,
            SeamKind::Round => 1.0 - std::f64::consts::FRAC_1_SQRT_2,
            SeamKind::Chamfer => 0.5,
            SeamKind::Smooth => 0.25,
            _ => 1.0,
        };
        let tongue = if seam.kind == SeamKind::Tongue { r } else { 0.0 };
        let made = Known {
            node: 0,
            said: match how {
                Operation::Union => round_both(a.said, b.said),
                Operation::Subtract => a.said,
                Operation::Intersect => [
                    std::array::from_fn(|i| a.said[0][i].max(b.said[0][i])),
                    std::array::from_fn(|i| a.said[1][i].min(b.said[1][i])),
                ],
            },
            seams: match how {
                Operation::Union => {
                    // it bulges only where both are within the size of the seam: a rivet on one side doesn't make all sides larger.
                    // The boxes that surely hold them, for beside a bend the value grows slower than the distance
                    let (all, past) = (round_both(a.seams, b.seams), Known { near, far, ..a });
                    let [a, b] = [a.hold, b.hold].map(|one| grown(one, past.room(r)));
                    match (0..3).all(|i| a[0][i].max(b[0][i]) <= a[1][i].min(b[1][i])) {
                        true => round_both(all, common(common(a, b), past.out(all, pad))),
                        false => all,
                    }
                }
                Operation::Subtract => a.seams_after(tongue),
                Operation::Intersect if marks => a.seams_after(tongue), // the second surface cuts nothing off
                Operation::Intersect => common(a.seams, b.seams),
            },
            hold: match how {
                Operation::Union => grown(round_both(a.hold, b.hold), Known { near, ..a }.room(pad)),
                Operation::Subtract => grown(a.hold, a.room(tongue)),
                Operation::Intersect if marks => grown(a.hold, a.room(tongue)),
                Operation::Intersect => common(a.hold, b.hold),
            },
            grows: match how {
                Operation::Union => a.grows.min(b.grows),
                Operation::Subtract => a.grows,
                Operation::Intersect => a.grows.min(b.grows) * std::f64::consts::FRAC_1_SQRT_2,
            },
            near: if how == Operation::Subtract { a.near } else { near },
            far: if how == Operation::Subtract { a.far } else { far },
            farthest: if how == Operation::Subtract {
                a.farthest
            } else {
                farthest
            },
        };
        let item = |k: &Known| Item {
            node: k.node,
            spot: None,
            around: k.around(),
        };
        let take = |gauge: &mut Gauge, k: usize, once: bool| match &mut gauge.nodes[k] {
            Node::Least(group) if once => Some(std::mem::take(&mut group.items)),
            _ => None,
        };
        let node = match how {
            Operation::Union if sharp => {
                let mut items = take(self, a.node, once).unwrap_or_else(|| vec![item(&a)]);
                match take(self, b.node, b_once) {
                    Some(more) => items.extend(more),
                    None if items.iter().any(|i| i.node == b.node && i.spot.is_none()) => {}
                    None => items.push(item(&b)),
                }
                self.put(Node::Least(Group::of(items)))
            }
            Operation::Subtract if sharp && !matches!(self.nodes[a.node], Node::Chain(..)) => {
                let (of, mut cuts) = match &mut self.nodes[a.node] {
                    Node::Without(of, cuts) if once => (*of, std::mem::take(&mut cuts.items)),
                    _ => (a.node, vec![]),
                };
                match take(self, b.node, b_once) {
                    Some(more) => cuts.extend(more),
                    None => cuts.push(item(&b)),
                }
                self.put(Node::Without(of, Group::of(cuts)))
            }
            _ => {
                let (first, mut steps) = match &mut self.nodes[a.node] {
                    Node::Chain(first, steps) if once => (*first, std::mem::take(steps)),
                    _ => (a.node, vec![]),
                };
                steps.push(Joined {
                    how,
                    seam: if sharp { Seam::SHARP } else { seam },
                    node: b.node,
                    around: b.around(),
                });
                self.put(Node::Chain(first, steps))
            }
        };
        Known { node, ..made }
    }

    fn copies_of(&mut self, by: &str, has_ids: bool) -> u32 {
        self.copied.push((by.into(), has_ids));
        self.copied.len() as u32 - 1
    }

    fn copies(&mut self, a: Known, spots: Vec<(i64, Spot)>, has_ids: bool, said: Box3, by: &str) -> Known {
        let (mut hold, mut seams) = (EMPTY, EMPTY);
        let step = self.copies_of(by, has_ids);
        let items = spots.into_iter().map(|(id, f)| {
            let there = |b: Box3| round_all(corners(b).map(|c| f.outside(c)));
            let own = there(a.hold);
            (hold, seams) = (round_both(hold, own), round_both(seams, there(a.seams)));
            let around = Known { hold: own, ..a }.around();
            Item {
                node: a.node,
                spot: Some(Copied {
                    at: f,
                    copy: nth(by, id),
                    by: step,
                    id,
                }),
                around,
            }
        });
        let items: Vec<Item> = items.collect();
        if items.is_empty() {
            return self.nothing();
        }
        Known {
            node: self.put(Node::Least(Group::of(items))),
            said,
            seams,
            hold,
            far: [a.farthest; 3],
            ..a
        }
    }

    fn change(&mut self, a: Known, change: &Change, by: &str) -> Known {
        let of = a.node;
        let mut more = |node: Node, by: f64| Known {
            node: self.put(node),
            said: grown(a.said, by),
            seams: a.seams_after(by),
            hold: grown(a.hold, a.room(by)),
            ..a
        };
        match change {
            Change::Shell(thick) => more(Node::Shell(of, 0.5 * thick), 0.5 * thick),
            Change::Offset(by) => more(Node::Offset(of, *by), by.max(0.0)),
            Change::Relief { relief, depth, scale } => more(Node::Relief(of, *relief, *depth, *scale), depth.abs()),
            Change::Material(material) => {
                self.materials.push(material.clone());
                let id = self.materials.len() as u32 - 1;
                Known {
                    node: self.put(Node::Material(of, id)),
                    ..a
                }
            }
            Change::Inside(inside) => Known {
                node: self.put(Node::Inside(of, inside.clone())),
                ..a
            },
            Change::Mirror(axis) => {
                let both = |[mut low, mut high]: Box3| {
                    let k = *axis;
                    (low[k], high[k]) = (low[k].min(-high[k]), high[k].max(-low[k]));
                    [low, high]
                };
                let step = self.copies_of(by, false);
                Known {
                    node: self.put(Node::Mirror(of, *axis, nth(by, 1), step)),
                    said: both(a.said),
                    seams: both(a.seams),
                    hold: both(a.hold),
                    ..a
                }
            }
            Change::Array { count, step } => {
                let last = scale(*step, f64::from(*count) - 1.0);
                let said = round_both(a.said, a.said.map(|c| add(c, last)));
                self.copies(
                    a,
                    (0..).zip(change.spots().expect("it has them")).collect(),
                    false,
                    said,
                    by,
                )
            }
            Change::Radial { axis, .. } => {
                let mut said = a.said;
                let far = corners(a.said).map(|mut c| {
                    c[*axis] = 0.0;
                    long(c)
                });
                let far = far.fold(0.0, f64::max);
                for k in (0..3).filter(|k| k != axis) {
                    (said[0][k], said[1][k]) = (-far, far);
                }
                self.copies(
                    a,
                    (0..).zip(change.spots().expect("it has them")).collect(),
                    false,
                    said,
                    by,
                )
            }
            Change::Copies(spots) => {
                let [low, high] = a.said;
                let (middle, r) = (scale(add(low, high), 0.5), 0.5 * long(sub(high, low)));
                let said = match &spots[..] {
                    // it is where it was, and only has other names
                    [(_, here)] if *here == Spot::HERE => a.said,
                    _ => spots.iter().fold(EMPTY, |all, (_, f)| {
                        let c = f.outside(middle);
                        round_both(all, grown([c, c], f.size * r))
                    }),
                };
                self.copies(a, spots.clone(), true, said, by)
            }
            Change::Deform(deform) => {
                let made = Deformed::new(deform);
                if let Deform::Noise { height, .. } | Deform::Picture { height, .. } = deform {
                    let slows = made.slows();
                    let made = Node::Deform(of, Box::new(made), [[f64::NEG_INFINITY; 3], [f64::INFINITY; 3]]);
                    return Known {
                        grows: 0.0,
                        near: a.near / slows,
                        far: a.far.map(|far| far * slows),
                        farthest: a.farthest * slows,
                        ..more(made, height.abs())
                    };
                }
                let farthest = a.farthest * made.slows_in(a.seams);
                let hold = made.bounds(a.hold[0], a.hold[1])[1];
                let said = made.bounds(a.said[0], a.said[1])[0];
                let seams = made.whole(a.seams[0], a.seams[1], hold);
                Known {
                    node: self.put(Node::Deform(of, Box::new(made), hold)),
                    said,
                    seams,
                    hold,
                    grows: 1.0,
                    near: 1.0,
                    far: [farthest; 3],
                    farthest,
                }
            }
            Change::Matrix([x, y, z, at]) => {
                let all = dot(*x, cross(*y, *z));
                let size = long(*x) * long(*y) * long(*z);
                if size == 0.0 || all.abs() <= 1e-12 * size {
                    return self.nothing(); // squashed flat
                }
                let back = [cross(*y, *z), cross(*z, *x), cross(*x, *y)].map(|v| scale(v, 1.0 / all));
                let (least, most) = (1.0 / longest(back), longest([*x, *y, *z]));
                // How far it goes along each axis has two limits: the box and the ball that hold it before.
                let far = |row: P3| {
                    let of_box: f64 = (0..3).map(|k| (row[k] * a.far[k]).abs()).sum();
                    of_box.min(long(row) * a.farthest) / least
                };
                let there = |b: Box3| {
                    round_all(corners(b).map(|c| {
                        let turned = add(add(scale(*x, c[0]), scale(*y, c[1])), scale(*z, c[2]));
                        add(*at, turned)
                    }))
                };
                Known {
                    node: self.put(Node::Matrix(of, *at, back, least)),
                    said: there(a.said),
                    seams: there(a.seams),
                    hold: there(a.hold),
                    grows: a.grows * least / most,
                    near: a.near * least / most,
                    far: std::array::from_fn(|i| far([x[i], y[i], z[i]])),
                    farthest: a.farthest * most / least,
                }
            }
            Change::Tiles { all, room } => {
                let mut hold = a.hold;
                for (within, tiles) in all {
                    match within {
                        Within::Cut => {}
                        // the surface is in there, however far the tiles go on past it
                        Within::Laid => hold = *room,
                        _ => hold = round_both(hold, tiles.bounds()),
                    }
                }
                Known {
                    node: self.put(Node::Tiles(of, all.clone())),
                    said: round_both(a.said, *room),
                    hold,
                    grows: 0.0,
                    ..a
                }
            }
        }
    }
}

/// The larger number along each axis.
fn larger(a: P3, b: P3) -> P3 {
    std::array::from_fn(|i| a[i].max(b[i]))
}

/// What is in both boxes. Where they are apart, the middle between them.
fn common(a: Box3, b: Box3) -> Box3 {
    let mut all: Box3 = [
        std::array::from_fn(|i| a[0][i].max(b[0][i])),
        std::array::from_fn(|i| a[1][i].min(b[1][i])),
    ];
    for i in 0..3 {
        if all[0][i] > all[1][i] {
            let middle = 0.5 * (all[0][i] + all[1][i]);
            (all[0][i], all[1][i]) = (middle, middle);
        }
    }
    all
}

/// How long the longest vector gets that has length 1 before (the largest singular value), rounded up.
pub(crate) fn longest(m: [P3; 3]) -> f64 {
    let s: [P3; 3] = std::array::from_fn(|i| std::array::from_fn(|k| dot(m[i], m[k])));
    let q = (s[0][0] + s[1][1] + s[2][2]) / 3.0;
    let off = s[0][1] * s[0][1] + s[0][2] * s[0][2] + s[1][2] * s[1][2];
    let on: f64 = (0..3).map(|i| (s[i][i] - q) * (s[i][i] - q)).sum();
    let p = ((on + 2.0 * off) / 6.0).sqrt();
    let angle = if p > 1e-150 {
        let b: [P3; 3] = std::array::from_fn(|i| std::array::from_fn(|k| (s[i][k] - if i == k { q } else { 0.0 }) / p));
        libm::acos((0.5 * dot(b[0], cross(b[1], b[2]))).clamp(-1.0, 1.0)) / 3.0
    } else {
        0.0
    };
    // the rounding is that of the angle, so there is next to none when nothing is stretched
    (q + 2.0 * p * libm::cos(angle)).sqrt() * (1.0 + 1e-15 + 1e-8 * p / q.max(1e-300))
}

impl Group {
    fn of(items: Vec<Item>) -> Group {
        Group {
            items,
            ..Group::default()
        }
    }

    fn finish(&mut self) {
        let all = 0..self.items.len() as u32;
        let grows = |i: &u32| self.items[*i as usize].around.grows > 0.0;
        (self.sorted, self.rest) = all.partition(grows);
        let of = |i: &u32| &self.items[*i as usize].around;
        self.grows = self.sorted.iter().fold(1.0, |a, i| of(i).grows.min(a));
        let boxes: Vec<_> = self.sorted.iter().map(|i| [of(i).low, of(i).high]).collect();
        self.tree = Tree::new(&boxes, &|| Ok(())).expect("nothing stops it");
    }
}

impl Node {
    fn finish(&mut self) {
        if let Node::Least(group) | Node::Without(_, group) = self {
            group.finish();
        }
    }

    pub fn from(&self, each: &mut dyn FnMut(usize)) {
        match self {
            Node::Nothing | Node::Leaf(..) => {}
            Node::Placed(_, a)
            | Node::Shell(a, _)
            | Node::Offset(a, _)
            | Node::Mirror(a, ..)
            | Node::Relief(a, ..)
            | Node::Deform(a, ..)
            | Node::Matrix(a, ..)
            | Node::Tiles(a, _)
            | Node::Material(a, _)
            | Node::Inside(a, _) => each(*a),
            Node::Between(a, b, ..) | Node::Drawn(a, b, ..) => [*a, *b].into_iter().for_each(each),
            Node::Least(group) => group.items.iter().for_each(|i| each(i.node)),
            Node::Without(a, group) => {
                each(*a);
                group.items.iter().for_each(|i| each(i.node));
            }
            Node::Chain(a, steps) => {
                each(*a);
                steps.iter().for_each(|s| each(s.node));
            }
        }
    }
}

/// Asks a [`Gauge`].
pub struct Probe<'a> {
    of: &'a Gauge,
    /// The last answer of each node, for those with more than one user. Empty when there are none.
    memo: Vec<Option<(P3, f64, Seen)>>,
    looked: u32,
    /// Questions since a line began.
    asked: usize,
    /// The last line went on in even steps, so it can have missed something thin.
    pub rough: bool,
    deep: u32,
    lost: bool,
}

impl<'a> Probe<'a> {
    pub(crate) fn gauge(&self) -> &'a Gauge {
        self.of
    }

    fn ask(&mut self, p: P3, d: f64) -> Seen {
        self.looked = 0;
        self.asked += 1;
        self.node(self.of.root, p, d)
    }

    /// 0 on the surface, below it inside. Farther away it is only a guide.
    pub fn value(&mut self, p: P3) -> f64 {
        self.ask(p, 0.0).low
    }

    /// The value, and whose surface is the nearest.
    pub fn owner(&mut self, p: P3) -> (f64, Owner) {
        let seen = self.ask(p, 0.0);
        (seen.low, seen.who)
    }

    /// The value is nowhere below the first or above the second within `d` of a place.
    pub fn look(&mut self, p: P3, d: f64) -> [f64; 2] {
        let Seen { low, high, .. } = self.ask(p, d);
        [low, high]
    }

    /// Makes a box hold all of the shape that is in another one, which is halved this many times.
    fn search(&mut self, [low, high]: Box3, halve: u32, found: &mut Box3) {
        if (0..3).all(|i| found[0][i] <= low[i] && high[i] <= found[1][i]) {
            return;
        }
        let middle = scale(add(low, high), 0.5);
        if self.look(middle, 0.5 * long(sub(high, low)))[0] > 0.0 {
            return;
        }
        if halve == 0 {
            *found = round_both(*found, [low, high]);
            return;
        }
        for i in 0..8 {
            let part = std::array::from_fn(|k| {
                if i >> k & 1 == 0 {
                    [low[k], middle[k]]
                } else {
                    [middle[k], high[k]]
                }
            });
            let [x, y, z]: [[f64; 2]; 3] = part;
            self.search([[x[0], y[0], z[0]], [x[1], y[1], z[1]]], halve - 1, found);
        }
    }

    /// Fails when a question took too long to answer it well.
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.lost,
            "this shape is made of itself too many times in the same place. Use fewer copies of copies"
        );
        Ok(())
    }

    /// How far a place is from the surface, below 0 inside. Never more than it really is.
    pub fn distance(&mut self, p: P3) -> f64 {
        let v = self.value(p);
        self.far(p, v)
    }

    fn far(&mut self, p: P3, v: f64) -> f64 {
        let (size, sign) = (v.abs(), v.signum());
        let mut d = size;
        for i in 0..60 {
            if d == 0.0 || !d.is_finite() {
                break;
            }
            let [low, high] = self.look(p, d);
            let left = if v > 0.0 { low } else { -high };
            if left >= -1e-12 * size {
                break;
            }
            // as if it went straight down, and after a few tries by halves
            d *= (size / (size - left)).clamp(0.25, if i < 8 { 0.99 } else { 0.5 });
        }
        let [low, high] = self.of.hold;
        if v > 0.0 && low[0] <= high[0] {
            d = d.max(beside(p, low, high));
        }
        sign * d * (1.0 - 1e-9)
    }

    /// The first spot where a ray meets the surface, no more than `most` away. `way` has length 1.
    pub fn hit(&mut self, from: P3, way: P3, most: f64) -> Option<Found> {
        self.hit_in(20_000, from, way, most)
    }

    /// The same in so many steps at most. Then it gives the place it has come to, though no surface is there: the value says so.
    pub fn hit_in(&mut self, steps: usize, from: P3, way: P3, most: f64) -> Option<Found> {
        let [low, high] = self.of.hold;
        let (mut far, mut end) = (0f64, most);
        for i in 0..3 {
            if way[i] == 0.0 {
                if from[i] < low[i] || from[i] > high[i] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low[i] - from[i]) / way[i], (high[i] - from[i]) / way[i]);
            (far, end) = (far.max(a.min(b)), end.min(a.max(b)));
        }
        let near = 1e-9 * long(sub(high, low)).min(1e3);
        let found = |probe: &mut Probe, far: f64| {
            let at = add(from, scale(way, far));
            let (_, who) = probe.owner(at);
            Some(Found { far, at, who })
        };
        for i in 0..steps {
            if far > end + near {
                return None;
            }
            let at = add(from, scale(way, far));
            let v = self.value(at);
            // along a surface it comes nearer and nearer and never there
            if v <= near * if i < 5_000 { 1.0 } else { 1e3 } {
                return found(self, far);
            }
            far += self.far(at, v).max(1e-15 * far);
        }
        found(self, far)
    }

    /// Every place where a line goes through the surface, from outside to inside and back, as far as `most`. It starts outside.
    /// Each is right to within `near`, and what is thinner than that along the line can be missed. Beside a surface, or where the
    /// value is as good as 0 all along, a line would take a step for each bit of the gap. So after many questions without a crossing
    /// that stands well apart from the last, it goes on in even steps and is `rough`: what is thinner than one of those can be missed.
    pub fn crossings(&mut self, from: P3, way: P3, most: f64, near: f64) -> Vec<f64> {
        const QUESTIONS: usize = 1000;
        const ALL: usize = 40_000; // some hundreds of walls
        const STEPS: f64 = 500.0;
        let mut all = vec![];
        let (mut far, mut before) = (0.0, 0.0);
        let (mut met, mut total) = (0.0, 0);
        (self.asked, self.rough) = (0, false);
        while far <= most {
            let at = add(from, scale(way, far));
            let v = self.value(at);
            let even = self.asked > QUESTIONS;
            self.rough |= even;
            let least = if even { near.max(most / STEPS) } else { near };
            if (v < 0.0) != (all.len() % 2 == 1) {
                let (mut a, mut b) = (before, far);
                while b - a > least * 0.1 {
                    let middle = 0.5 * (a + b);
                    if (self.value(add(from, scale(way, middle))) < 0.0) == (v < 0.0) {
                        b = middle;
                    } else {
                        a = middle;
                    }
                }
                all.push(0.5 * (a + b));
                if !even && far - met > 1000.0 * near && total < ALL {
                    total += std::mem::take(&mut self.asked);
                }
                met = far;
            }
            before = far;
            far += if even { least } else { self.far(at, v).abs().max(near) };
            if self.lost {
                break;
            }
        }
        if all.len() % 2 == 1 {
            all.push(most);
        }
        all
    }

    /// Which way the surface faces, from four places this far away.
    pub fn normal(&mut self, p: P3, eps: f64) -> P3 {
        const FOUR: [P3; 4] = [[1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, 1.0]];
        let all = FOUR.map(|k| scale(k, self.value(add(p, scale(k, eps)))));
        let all = all.into_iter().fold([0.0; 3], add);
        scale(all, 1.0 / long(all).max(1e-18))
    }

    fn node(&mut self, i: usize, p: P3, d: f64) -> Seen {
        self.looked += 1;
        if self.looked > MOST {
            self.lost = true;
        }
        if self.lost {
            return NONE;
        }
        let shared = !self.memo.is_empty() && self.of.users[i] > 1;
        if shared
            && let Some((q, e, seen)) = self.memo[i]
            && q == p
            && e == d
        {
            return seen;
        }
        self.deep += 1;
        // a long chain of steps needs more room than a thread has
        let seen = match self.deep % 64 {
            0 => stacker::maybe_grow(1 << 18, 1 << 22, || self.work(i, p, d)),
            _ => self.work(i, p, d),
        };
        self.deep -= 1;
        if shared {
            self.memo[i] = Some((p, d, seen));
        }
        seen
    }

    fn work(&mut self, i: usize, p: P3, d: f64) -> Seen {
        let gauge = self.of;
        match &gauge.nodes[i] {
            Node::Nothing => NONE,
            Node::Leaf(id, leaf) => {
                let v = leaf.value(p);
                let d = d * leaf.slope(p, d);
                let who = Owner {
                    leaf: *id,
                    at: p,
                    ..NONE.who
                };
                Seen {
                    low: v - d,
                    high: v + d,
                    who,
                }
            }
            Node::Placed(f, of) => {
                let seen = self.node(*of, f.inside(p), d / f.size);
                seen.times(f.size)
            }
            Node::Least(group) => self.least(group, p, d, f64::INFINITY).unwrap_or(NONE),
            Node::Without(a, cuts) => {
                let mut seen = self.node(*a, p, d);
                if let Some(cut) = self.least(cuts, p, d, -seen.low) {
                    if -cut.high > seen.low {
                        seen.who = cut.who;
                    }
                    (seen.low, seen.high) = (seen.low.max(-cut.high), seen.high.max(-cut.low));
                }
                seen
            }
            Node::Chain(first, steps) => {
                let mut seen = self.node(*first, p, d);
                for step in steps {
                    if step.how != Operation::Intersect {
                        let least = step.around.least(p, d);
                        let past = match (step.seam.kind, step.how) {
                            (SeamKind::Sharp, Operation::Union) => seen.high,
                            (SeamKind::Sharp, _) => -seen.low,
                            _ => seen.low.abs().max(seen.high.abs()) + step.seam.size,
                        };
                        if least >= past {
                            continue;
                        }
                    }
                    let other = self.node(step.node, p, d);
                    seen = step.join(seen, other);
                }
                seen
            }
            Node::Between(a, b, t, grown) => {
                let (a, b) = (self.node(*a, p, d), self.node(*b, p, d));
                let mix = |x: f64, y: f64| (1.0 - t) * x + t * y - grown;
                Seen {
                    low: mix(a.low, b.low),
                    high: mix(a.high, b.high),
                    who: if *t > 0.5 { b.who } else { a.who },
                }
            }
            Node::Shell(of, half) => {
                let seen = self.node(*of, p, d);
                let (a, b) = (seen.low.abs(), seen.high.abs());
                let low = if seen.low <= 0.0 && seen.high >= 0.0 {
                    0.0
                } else {
                    a.min(b)
                };
                let high = a.max(b) - half;
                Seen {
                    low: if d == 0.0 { high } else { low - half },
                    high,
                    ..seen
                }
            }
            Node::Offset(of, by) => {
                let seen = self.node(*of, p, d);
                Seen {
                    low: seen.low - by,
                    high: seen.high - by,
                    ..seen
                }
            }
            Node::Mirror(of, axis, copy, _) => {
                let mut q = p;
                q[*axis] = q[*axis].abs();
                // what a ball holds on the other side lies in the ball around the mirrored place too
                let mut seen = self.node(*of, q, d);
                if p[*axis] < 0.0 {
                    seen.who.copy = seen.who.copy.wrapping_add(*copy);
                }
                seen
            }
            Node::Relief(of, relief, depth, size) => {
                let seen = self.node(*of, p, d);
                let (h, slope) = relief.at(scale(p, 1.0 / size));
                let by = slope * d / size;
                let [a, b] = [(h - by).max(-1.0) * depth, (h + by).min(1.0) * depth];
                Seen {
                    low: seen.low - a.max(b),
                    high: seen.high - a.min(b),
                    ..seen
                }
            }
            Node::Deform(of, deform, hold) => {
                let mut all: Option<Seen> = None;
                let [least, most] = deform.back(p, d, &mut |q, r| {
                    let seen = self.node(*of, q, r);
                    all = Some(match all {
                        None => seen,
                        Some(all) => Seen {
                            low: all.low.min(seen.low),
                            high: all.high.max(seen.high),
                            ..all
                        },
                    });
                });
                let seen = all.unwrap_or(NONE);
                let low = seen.low / if seen.low > 0.0 { most } else { least };
                let high = seen.high / if seen.high > 0.0 { least } else { most };
                let [low, high] = match deform.pushes() {
                    true => deform.pushed(p, d, [low, high]),
                    false => [low, high],
                };
                // Where it stretches without end, as in the middle of a bend, the value would drop to nothing far from the shape.
                // So out there it is no less than what is left to the box around the shape.
                let far = match beside(p, hold[0], hold[1]) {
                    0.0 => (0..3)
                        .map(|i| (hold[0][i] - p[i]).max(p[i] - hold[1][i]))
                        .fold(f64::NEG_INFINITY, f64::max),
                    far => far,
                };
                Seen {
                    low: if far > d { low.max(far - d) } else { low },
                    high: if far > -d { high.max(far + d) } else { high },
                    ..seen
                }
            }
            Node::Matrix(of, at, back, least) => {
                let to = sub(p, *at);
                let seen = self.node(*of, back.map(|r| dot(to, r)), d / least);
                seen.times(*least)
            }
            Node::Tiles(of, all) => {
                let seen = self.node(*of, p, d);
                let [low, high] = all.iter().fold([seen.low, seen.high], |now, (within, tiles)| {
                    within.join(tiles, p, d, now)
                });
                Seen { low, high, ..seen }
            }
            Node::Material(of, id) => {
                let mut seen = self.node(*of, p, d);
                if seen.who.material.is_none() {
                    seen.who.material = Some(*id);
                }
                seen
            }
            Node::Drawn(..) => {
                // many can be drawn on one part, and all of them leave it as it was
                let (mut of, mut all) = (i, i);
                while let Node::Drawn(next, ..) = &gauge.nodes[of] {
                    of = *next;
                }
                let mut seen = self.node(of, p, d);
                let v = 0.5 * (seen.low + seen.high);
                // the last one drawn lies over the others
                while let Node::Drawn(next, face, near, around) = &gauge.nodes[all] {
                    all = *next;
                    if around.least(p, 0.0) > near + 2.0 * v.abs() {
                        continue;
                    }
                    let drawn = self.node(*face, p, 0.0);
                    let (solid, at, own) = (gauge.solid(drawn.who.leaf), drawn.who.at, drawn.low);
                    // how far over its plane, and under or over the face itself. An offset can make a surface of both
                    let size = own / solid.value(at);
                    let high = solid.side(HIGH, at) * if size.is_finite() { size } else { 1.0 };
                    let is_in = own < 0.0 || own <= high * (1.0 + 1e-9) + near;
                    // beside the surface both only say about how far it is
                    if is_in && (v - high).abs() <= near + 0.5 * v.abs() {
                        (seen.who.leaf, seen.who.copy, seen.who.at) = (drawn.who.leaf, drawn.who.copy, drawn.who.at);
                        break;
                    }
                }
                seen
            }
            Node::Inside(of, inside) => {
                let mut seen = self.node(*of, p, d);
                let part = seen.who.material.map(|id| &gauge.materials[id as usize]);
                if seen.who.ring.is_none() && part.is_some_and(|part| part.bar.is_none()) {
                    seen.who.ring = Some(inside.number(p));
                }
                seen
            }
        }
    }

    /// The nearest of a group. None when nothing in it is below `most`.
    fn least(&mut self, group: &'a Group, p: P3, d: f64, most: f64) -> Option<Seen> {
        let (mut best, mut left, mut most) = (None::<(Seen, u32)>, most.next_up(), most);
        let mut look = |i: u32| {
            let item = &group.items[i as usize];
            if item.around.least(p, d) >= most.next_up() {
                return most.next_up();
            }
            let mut seen = match &item.spot {
                Some(Copied { at, .. }) => self.node(item.node, at.inside(p), d / at.size).times(at.size),
                None => self.node(item.node, p, d),
            };
            if let Some(Copied { copy, .. }) = item.spot {
                seen.who.copy = seen.who.copy.wrapping_add(copy);
            }
            best = Some(match best {
                None => (seen, i),
                Some((old, k)) => {
                    let new = seen.high < old.high || seen.high == old.high && i < k;
                    let (who, k) = if new { (seen.who, i) } else { (old.who, k) };
                    let (low, high) = (old.low.min(seen.low), old.high.min(seen.high));
                    (Seen { low, high, who }, k)
                }
            });
            most = most.min(seen.high);
            most.next_up()
        };
        const FEW: usize = 4;
        if group.items.len() <= FEW {
            (0..group.items.len() as u32).for_each(|i| {
                look(i);
            });
        } else {
            for i in &group.rest {
                left = look(*i);
            }
            let around = |low: V3, high: V3| {
                Around {
                    low,
                    high,
                    grows: group.grows,
                }
                .least(p, d)
            };
            group.tree.search(left, around, |i, _| look(group.sorted[i as usize]));
        }
        best.map(|(seen, _)| seen)
    }
}

const NONE: Seen = Seen {
    low: FAR,
    high: FAR,
    who: Owner {
        leaf: 0,
        copy: 0,
        material: None,
        at: [0.0; 3],
        ring: None,
    },
};

impl Seen {
    fn times(self, by: f64) -> Seen {
        Seen {
            low: self.low * by,
            high: self.high * by,
            ..self
        }
    }
}

impl Joined {
    fn join(&self, a: Seen, b: Seen) -> Seen {
        let ([low, high], add) = match self.how {
            Operation::Union => ([b.low, b.high], true),
            Operation::Subtract => ([-b.high, -b.low], false),
            Operation::Intersect => ([b.low, b.high], false),
        };
        let one = |a: f64, b: f64| match add {
            true => self.seam.union(a, b),
            false => self.seam.intersect(a, b),
        };
        // it only ever grows with both, or it changes no faster than they do
        let steady = match self.seam.kind {
            SeamKind::Sunk | SeamKind::SunkV => true,
            SeamKind::Columns | SeamKind::Pipe => false,
            kind => !kind.marks(),
        };
        let exact = a.low == a.high && low == high;
        let [new_low, new_high] = if steady || exact {
            [one(a.low, low), one(a.high, high)]
        } else {
            let wide = 0.5 * (a.high - a.low).max(high - low);
            let more = if let SeamKind::Pipe | SeamKind::SunkRound = self.seam.kind {
                std::f64::consts::SQRT_2
            } else {
                1.0
            };
            let v = one(0.5 * (a.low + a.high), 0.5 * (low + high));
            [v - wide * more, v + wide * more]
        };
        let taken = if add { low < a.low } else { low > a.low };
        Seen {
            low: new_low,
            high: new_high,
            who: if taken { b.who } else { a.who },
        }
    }
}

impl Seam {
    /// The formulas are those of the hg_sdf library (Mercury, MIT licence), made steady where it jumps.
    fn union(&self, a: f64, b: f64) -> f64 {
        const S: f64 = std::f64::consts::FRAC_1_SQRT_2;
        let r = self.size;
        let sharp = a.min(b);
        match self.kind {
            SeamKind::Sharp => sharp,
            SeamKind::Round => -both(-a, -b, r, false),
            SeamKind::Chamfer => -both(-a, -b, r, true),
            SeamKind::Smooth => {
                let h = (r - (a - b).abs()).max(0.0) / r;
                sharp - h * h * r * 0.25
            }
            SeamKind::Columns if self.steps >= 2 => {
                let cr = self.column();
                let x = (a + b) * S - S * r + cr * std::f64::consts::SQRT_2;
                let y = self.beside_column((b - a) * S + if self.steps % 2 == 1 { cr } else { 0.0 });
                let column = ((x * x + y * y).sqrt() - cr).min(x) * S;
                sharp.min(column.max(a.max(b) - r))
            }
            SeamKind::Columns | SeamKind::Stairs => {
                let n = if self.kind == SeamKind::Stairs {
                    self.steps.max(1)
                } else {
                    1
                };
                let (s, u) = (r / f64::from(n), b - r);
                sharp.min(0.5 * (u + a + (wrap(u - a + s, 2.0 * s) - s).abs()))
            }
            SeamKind::Pipe => sharp.min((a * a + b * b).sqrt() - r),
            _ => self.guided(a, b),
        }
    }

    fn intersect(&self, a: f64, b: f64) -> f64 {
        const S: f64 = std::f64::consts::FRAC_1_SQRT_2;
        let r = self.size;
        match self.kind {
            SeamKind::Columns if self.steps >= 2 => {
                let (a, b) = (-a, -b);
                let cr = self.column();
                let x = (a + b) * S - S * r - cr * S;
                let y = self.beside_column((b - a) * S + cr + if self.steps % 2 == 1 { cr } else { 0.0 });
                let column = (cr - (x * x + y * y).sqrt()).max(x) * S;
                -a.min(b).min(column.max(a.max(b) - r))
            }
            SeamKind::Pipe => a.max(b).max(r - (a * a + b * b).sqrt()),
            kind if kind.marks() => self.guided(a, b),
            _ => -self.union(-a, -b),
        }
    }

    /// The second surface only marks a line on the first, or is sunk into it: then `b` is above 0 inside of it.
    fn guided(&self, a: f64, b: f64) -> f64 {
        let (r, into) = (self.size, b);
        let b = b.abs();
        match self.kind {
            SeamKind::Sunk => a.max((a + r).min(into)),
            SeamKind::SunkV => a.max((a + into) * 0.5),
            SeamKind::SunkRound => a.max(r - libm::hypot(a, r - into)),
            SeamKind::Engrave => a.max((a + r - b) * 0.5),
            SeamKind::Groove => a.max((a + r).min(r - b)),
            _ => a.min((a - r).max(b - r)),
        }
    }

    /// The radius of a column.
    fn column(&self) -> f64 {
        let two = std::f64::consts::SQRT_2;
        self.size * two / (f64::from(self.steps - 1) * 2.0 + two)
    }

    fn beside_column(&self, y: f64) -> f64 {
        let cr = self.column();
        wrap(y + cr, 2.0 * cr) - cr
    }
}

fn wrap(x: f64, by: f64) -> f64 {
    x - by * (x / by).floor()
}

impl Relief {
    /// How high it is, from -1 to 1, and how steep at most.
    fn at(self, [x, y, z]: P3) -> (f64, f64) {
        const TURN: f64 = 2.0 * std::f64::consts::PI;
        match self {
            Relief::Knurl => {
                let ridge = |t: f64| libm::sin(0.5 * TURN * t).abs();
                (
                    ridge(x + z).min(ridge(y - z)) * 2.0 - 1.0,
                    TURN * std::f64::consts::SQRT_2,
                )
            }
            Relief::Ripples => (libm::sin(TURN * z), TURN),
            Relief::Bumps => ([x, y, z].map(|x| libm::sin(TURN * x)).iter().product(), TURN),
        }
    }
}
