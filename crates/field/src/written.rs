// SPDX-License-Identifier: GPL-3.0-or-later
//! A shape written out for the graphics card: a flat list of steps that shaders/recipe.slang goes through one after the other. It has
//! the same nodes as the [`Gauge`] that it is made from, and the card has to give the same answers.
//!
//! The list works like a pocket calculator with a memory. There is always one value in hand. A solid is joined to it at once; what is
//! more than a solid is worked out with the hand's value put aside, and then the two are joined. Places, turns and scales are not steps:
//! they are worked into the solids. What folds space (a mirror, a bend) is a step before and one after what it folds.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Error, Result, anyhow, bail, ensure};

use crate::V3;
use crate::cage::Cage;
use crate::deform::{Deform, Deformed};
use crate::gauge::{Box3, Copied, Gauge, Group, Joined, Node, grown};
use crate::grid::grid;
use crate::leaf::{Along, Leaf, Outline, Outlined};
use crate::loft::{Floor, Lofted, SectionForm};
use crate::nurbs::Smooth;
use crate::outline::{LinePoint, scaled};
use crate::shape::{Ends, Operation, Pattern, Relief, SeamKind, Spot};
use crate::sweep::{Profile, Swept};
use crate::tiles::{Tile, Tiles, Within};
use crate::vec3::{add, cross, dot, long, scale, sub};

type P3 = [f64; 3];

/// A step as the card reads it (`Step` in recipe.slang).
pub type StepOnCard = [[f32; 4]; 6];

/// A shape in a unit of its own, so that the card's numbers are as fine for a hall as for a screw: its longest side is 500 to 1,000.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub steps: Vec<StepOnCard>,
    /// Outlines, sweeps, cages and pictures that steps read.
    pub data: Vec<[f32; 4]>,
    /// The box around all of it.
    pub low: V3,
    pub high: V3,
    /// Of the first cells that steps are sorted into: the side of one, and how many each way. They begin at `low`.
    pub size: f32,
    pub count: [u32; 3],
    /// What one step costs at most, in plain solids.
    pub cost: u32,
    /// Where its 0 is in the shape's space, and how long its unit is, in meters.
    pub middle: P3,
    pub unit: f64,
    /// What the shape says this is made of.
    pub made_of: Option<String>,
    /// So many units under the surface the value is right everywhere, and not only next to it. Below that it only says which side it is.
    pub deep: f32,
    /// The same as it was before anything was cut out of its layers, in the same units: [`Shape::uncut`]. It says how deep a place lies
    /// under them, and no ray looks for it.
    pub uncut: Option<Arc<Written>>,
}

/// More steps than this and one cell alone would be too much work at once.
const STEPS: usize = 1 << 16;
/// Values that can be put aside at once, and folds inside each other. The same as in recipe.slang.
const ASIDE: u32 = 12;
const FOLDS: u32 = 4;
/// A curve of more parts than the first has balls around them, and of more than the second it has no steps. The same as in recipe.slang.
const LEGS: [usize; 2] = [256, 4096];
/// So many parts between sections can a flow have.
const FLOORS: usize = 64;
const IN_BALLS: u32 = 1 << 20;
/// Rows of numbers in one recipe.
const MOST_DATA: usize = 1 << 24;
/// Layers can be as deep as this part of the longest side of what they lie on. What lies deeper is taken to be as deep as that.
const LAYERS: f32 = 0.05;
/// So often a shape can stand somewhere as a thing of its own.
const COPIES: usize = 1 << 20;

/// What a step is. The same as in recipe.slang.
#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
enum Kind {
    Box,
    Circle,
    Sides,
    Drawn,
    Cone,
    Torus,
    HalfSpace,
    Revolved,
    Tube,
    Sweep,
    Gyroid,
    SchwarzP,
    Cubic,
    Edge,
    Rim,
    Sheets,
    Bevel,
    /// One of the first four whose sides lean.
    Leaned,
    /// A triangle of a cage.
    Facet,
    Thread,
    /// A round wire along a part of a circle.
    Arc,
    Loft,
    /// Joins what was put aside with what is in hand.
    Join = 32,
    Shell,
    Offset,
    Knurl,
    Ripples,
    Bumps,
    Noise,
    Picture,
    Tiles,
    /// From here on space is folded, up to the `Back` that belongs to it.
    Mirror = 48,
    Bend,
    Twist,
    Taper,
    Wave,
    Cage,
    Curve,
    Flow,
    Back = 63,
}

/// What a value does to the one in hand.
#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
enum How {
    /// The one in hand is put aside, and this one is in hand.
    Begins,
    Union,
    Subtract,
    Intersect,
    Between,
    /// The one nearer to 0: parts of one surface, each with a side of its own that is inside.
    Nearest,
}

const SWAPPED: u32 = 1 << 15;
const FLAT: [u32; 3] = [1 << 16, 1 << 17, 1 << 18];
const CUT: u32 = 1 << 19;
const BLOCK: u32 = 1 << 20;

/// How one value is joined to another: with a seam of a size in units.
#[derive(Clone, Copy)]
struct Joint {
    how: How,
    kind: SeamKind,
    size: f64,
    steps: u32,
    /// How far from 0 the value that comes out still matters to what comes after.
    deep: f64,
    swapped: bool,
}

impl Joint {
    fn sharp(how: How, deep: f64) -> Joint {
        let (kind, size, steps, swapped) = (SeamKind::Sharp, 0.0, 0, false);
        Joint {
            how,
            kind,
            size,
            steps,
            deep,
            swapped,
        }
    }

    /// How far from 0 the values that go in matter: `room` in cells.slang goes by the same.
    fn deep_in(&self) -> f64 {
        let (m, r) = (self.deep, self.size);
        if self.how == How::Between {
            return f64::INFINITY;
        }
        match self.kind {
            SeamKind::Sharp => m,
            SeamKind::Round => m.max(r),
            SeamKind::Chamfer => m.max(1.7072 * r),
            SeamKind::Smooth | SeamKind::Columns | SeamKind::Stairs | SeamKind::Pipe => m + r,
            kind if kind.marks() => 2.0 * (m + r),
            _ => unreachable!("all others are above"),
        }
    }

    fn bits(&self) -> u32 {
        (self.how as u32) << 8 | (self.kind as u32) << 11 | self.steps << 24 | if self.swapped { SWAPPED } else { 0 }
    }
}

/// The way from the space that rays are in to that of a node: `rows` of what is counted from `at`, and how much nearer to each other
/// things are there at least.
#[derive(Clone, Copy)]
struct Frame {
    rows: [P3; 3],
    /// The way back, by where each axis goes.
    axes: [P3; 3],
    at: P3,
    /// What a value there is multiplied by. All lengths are, too, and with them the rows: so a solid's own numbers are in units.
    by: f64,
}

impl Frame {
    fn even(at: P3, size: f64) -> Frame {
        let one = |by: f64| std::array::from_fn(|r| std::array::from_fn(|c| if r == c { by } else { 0.0 }));
        Frame {
            rows: one(1.0 / size),
            axes: one(size),
            at,
            by: size,
        }
    }

    fn out(&self, p: P3) -> P3 {
        (0..3).fold([0.0; 3], |all, k| add(all, scale(self.axes[k], p[k])))
    }

    fn inside(&self, p: P3) -> P3 {
        let to = sub(p, self.at);
        self.rows.map(|row| dot(row, to))
    }

    /// Of a node whose places are `back` times what is counted from `at` here.
    fn then(&self, at: P3, back: [P3; 3], by: f64) -> Frame {
        let columns = |r: P3| (0..3).fold([0.0; 3], |all, k| add(all, scale(self.rows[k], r[k])));
        let whole = dot(back[0], cross(back[1], back[2]));
        let axes = [
            cross(back[1], back[2]),
            cross(back[2], back[0]),
            cross(back[0], back[1]),
        ];
        Frame {
            rows: back.map(columns),
            axes: axes.map(|a| self.out(scale(a, 1.0 / whole))),
            at: add(self.at, self.out(at)),
            by: self.by * by,
        }
    }

    fn spot(&self, spot: &Spot) -> Frame {
        self.then(spot.at, spot.axes.map(|a| scale(a, 1.0 / spot.size)), spot.size)
    }

    /// Another place and other axes of length 1, for a solid that is simpler there.
    fn turned(&self, at: P3, axes: [P3; 3]) -> Frame {
        self.then(at, axes, 1.0)
    }
}

/// How many values are put aside while something is worked out: alone, and joined to what is in hand.
#[derive(Clone, Copy, Default)]
struct Needs {
    alone: u32,
    joined: u32,
    /// It is a solid, or stands for one.
    solid: bool,
}

struct Writer<'a> {
    of: &'a Gauge,
    needs: &'a [Needs],
    parts: &'a [Parts],
    /// Of what is being written. `None`: all of it.
    wanted: Option<Wanted>,
    steps: Vec<StepOnCard>,
    data: Vec<[f32; 4]>,
    /// The same outline is kept once.
    known: HashMap<Vec<u32>, usize>,
    cost: u32,
    folds: u32,
}

/// Of a shape without an end so many meters are there to each side of its middle.
const SHOWN: f64 = 50.0;

impl Written {
    /// All of a shape: what stands in it several times is written once, with every place. And why some of it is left out, in plain words:
    /// what the card has no steps for. A step with parts of several materials is left out with all of them if one of them has to be, so
    /// that a mesh can stand for it.
    pub fn all(of: &Gauge) -> (Vec<(Written, Vec<Spot>)>, Vec<Error>) {
        if of.is_empty() {
            return (vec![], vec![]);
        }
        // what is written once: some nodes beside each other, with all their places, in the order they are met
        let mut all = Vec::<(Vec<usize>, Vec<Spot>, Wanted)>::new();
        let parts = parts(of);
        let mut known = HashMap::new();
        let mut left = vec![(of.root, Spot::HERE, None)];
        let mut many = 0;
        while let Some((node, spot, said)) = left.pop() {
            many += 1;
            if many > COPIES {
                return (vec![], vec![anyhow!("it has more than a million copies")]);
            }
            let nodes = match &of.nodes[node] {
                Node::Placed(at, a) => {
                    left.push((*a, spot.then(at), said));
                    continue;
                }
                Node::Material(a, said) => {
                    left.push((*a, spot, Some(*said)));
                    continue;
                }
                Node::Inside(a, _) | Node::Drawn(a, ..) => {
                    left.push((*a, spot, said));
                    continue;
                }
                Node::Least(group) => {
                    // only what is made of the same is written together
                    let same = |i: usize| parts[i].iter().all(|part| part.or(said) == said);
                    let mut beside = vec![];
                    for item in group.items.iter().rev() {
                        match &item.spot {
                            Some(copy) => left.push((item.node, spot.then(&copy.at), said)),
                            None if of.has_copies(item.node) || !same(item.node) => left.push((item.node, spot, said)),
                            None => beside.push(item.node),
                        }
                    }
                    beside.reverse();
                    beside
                }
                _ => vec![node],
            };
            if nodes.is_empty() {
                continue;
            }
            let mut made_of: Vec<_> = nodes
                .iter()
                .flat_map(|n| &parts[*n])
                .map(|part| part.or(said))
                .collect();
            made_of.dedup();
            if made_of.is_empty() {
                made_of.push(said);
            }
            for part in made_of {
                let wanted = Wanted { said, part };
                let i = *known.entry((nodes.clone(), wanted)).or_insert_with(|| {
                    all.push((nodes.clone(), vec![], wanted));
                    all.len() - 1
                });
                all[i].1.push(spot);
            }
        }
        let needs = needs(of);
        let (mut written, mut left_out) = (vec![], vec![]);
        let mut missing = HashSet::new();
        for (nodes, spots, wanted) in &all {
            let made_of = wanted.part.map(|id| of.materials()[id as usize].name.clone());
            let mut put = |nodes: &[usize]| {
                let made = Written::of(of, &needs, &parts, *wanted, nodes)?;
                let made_of = made_of.clone();
                written.push((
                    (nodes.to_vec(), wanted.said),
                    (Written { made_of, ..made }, spots.clone()),
                ));
                Ok(())
            };
            match put(nodes) {
                Ok(()) => {}
                Err(e) if nodes.len() == 1 => {
                    missing.insert((nodes.clone(), wanted.said));
                    left_out.push(e);
                }
                // then each by itself, so that only those are missing that can't be there
                Err(_) => left_out.extend(nodes.iter().filter_map(|node| put(&[*node]).err())),
            }
        }
        written.retain(|(step, _)| !missing.contains(step));
        if let Some(whole) = of.shape.uncut().map(|whole| Gauge::new(&whole)) {
            let (needs, parts) = (self::needs(&whole), self::parts(&whole));
            for (_, (made, spots)) in &mut written {
                // what the card has no steps for shows no layers where it is cut
                made.uncut = spots
                    .first()
                    .and_then(|spot| made.under(&whole, &needs, &parts, spot).ok())
                    .map(Arc::new);
            }
        }
        let written = written.into_iter().map(|(_, made)| made).collect();
        (written, left_out)
    }

    /// These nodes beside each other, or what is wanted of them.
    fn of(of: &Gauge, needs: &[Needs], parts: &[Parts], wanted: Wanted, nodes: &[usize]) -> Result<Written> {
        let nodes_in = wanted.within(of, parts, nodes);
        let all = |k: usize| {
            let boxes = nodes_in.iter().map(|n| match &of.nodes[*n] {
                Node::Leaf(_, leaf) => leaf.bounds()[k % 2],
                _ => of.boxes[*n][k],
            });
            boxes.reduce(|[a, b], [c, d]| {
                let (low, high) = (|i: usize| a[i].min(c[i]), |i: usize| b[i].max(d[i]));
                [std::array::from_fn(low), std::array::from_fn(high)]
            })
        };
        let [whole, hold, bounds] = [all(0), all(1), all(2)].map(|b| b.expect("there is a node"));
        let long = |b: Box3| (0..3).map(|k| b[1][k] - b[0][k]).fold(0.0, f64::max);
        // How far a seam beside something bent bulges may not be known at all, and then this is larger than anything is: nothing in it
        // would be seen.
        let known = long(whole) < 1e6 || (0..3).any(|k| bounds[0][k] >= bounds[1][k]);
        let near = if known { whole } else { bounds };
        // The box that surely holds it, but for bent things, where that can be far too large: no more than half as far again there.
        let by = 0.5 * long(near);
        let mut held: Box3 = [
            std::array::from_fn(|k| hold[0][k].max(near[0][k] - by)),
            std::array::from_fn(|k| hold[1][k].min(near[1][k] + by)),
        ];
        // a solid without an end says so by a box for whoever looks at it, and one some hundred times as large that surely holds it
        if long(near) > 2.0 * SHOWN && long(hold) > 100.0 * long(near) || long(near) >= 1e6 {
            let shown = [near[0].map(|x| x.max(-SHOWN)), near[1].map(|x| x.min(SHOWN))];
            if (0..3).all(|k| shown[0][k] < shown[1][k]) {
                held = shown;
            }
        }
        let [low, high] = held;
        let longest = long([low, high]);
        ensure!(longest.is_finite() && longest > 0.0, "it has no size");
        let unit = (longest.max(1e-6) / 1000.0).log2().ceil().exp2();
        let middle: P3 = std::array::from_fn(|k| (0.5 * (low[k] + high[k]) / unit).round() * unit);
        let frame = Frame::even(scale(middle, -1.0 / unit), 1.0 / unit);
        let mut writer = Writer {
            of,
            needs,
            parts,
            wanted: Some(wanted),
            steps: vec![],
            data: vec![],
            known: HashMap::new(),
            cost: 1,
            folds: 0,
        };
        let hard = nodes
            .iter()
            .rev()
            .max_by_key(|n| needs[**n].alone)
            .expect("there is a node");
        let rest = nodes.iter().map(|n| needs[*n].joined).max().unwrap_or(0);
        ensure!(
            needs[*hard].alone.max(if nodes.len() > 1 { rest } else { 0 }) <= ASIDE,
            "its joins are too deep inside each other"
        );
        writer.node(*hard, &frame, 0.0)?;
        for node in nodes.iter().filter(|n| *n != hard) {
            writer.join(*node, &frame, &Joint::sharp(How::Union, 0.0))?;
        }
        let [low, high] = [low, high].map(|p| -> P3 { std::array::from_fn(|k| (p[k] - middle[k]) / unit) });
        // A hair more, so that its sides lie in the open. No more than that: a ray low over a flat top is done once it left the box
        let more = 2e-3;
        let (low, high) = (low.map(|x| x - more), high.map(|x| x + more));
        let most = if writer.steps.len() > 4 { 8.0 } else { 4.0 };
        let size = (longest / unit + 2.0 * more) / most;
        Ok(Written {
            steps: writer.steps,
            data: writer.data,
            low: low.map(|x| x as f32),
            high: high.map(|x| x as f32),
            size: size as f32,
            count: std::array::from_fn(|k| (((high[k] - low[k]) / size - 1e-6).ceil() as u32).clamp(1, most as u32)),
            cost: writer.cost,
            middle,
            unit,
            made_of: None,
            deep: 0.0,
            uncut: None,
        })
    }

    /// What is there of another shape where this one is when it stands at `spot` of that.
    fn under(&self, of: &Gauge, needs: &[Needs], parts: &[Parts], spot: &Spot) -> Result<Written> {
        let (unit, middle) = (self.unit, self.middle);
        let longest = (0..3).map(|k| self.high[k] - self.low[k]).fold(0.0, f32::max);
        let deep = LAYERS * longest;
        let frame = Frame::even(scale(middle, -1.0 / unit), 1.0 / unit).spot(&spot.back());
        // only what is near. A copy among thousands has to know of itself, and not of all others
        let is_near = |node: usize, spot: &Spot| {
            let [low, high] = match &of.nodes[node] {
                Node::Leaf(_, leaf) => leaf.bounds()[1],
                _ => of.boxes[node][1],
            };
            // a ball around it is right however it is turned. Of what has no end the box has to do
            let (around, half) = (scale(add(low, high), 0.5), 0.5 * long(sub(high, low)));
            let f = frame.spot(spot);
            let (at, half) = (add(f.at, f.out(around)), half * f.by);
            !half.is_finite()
                || (0..3).all(|k| {
                    let (low, high) = (f64::from(self.low[k] - deep), f64::from(self.high[k] + deep));
                    at[k] + half >= low && at[k] - half <= high
                })
        };
        let (mut all, mut left, mut many) = (vec![], vec![(of.root, Spot::HERE)], 0);
        while let Some((node, spot)) = left.pop() {
            many += 1;
            ensure!(many <= COPIES, "it has more than a million copies");
            match &of.nodes[node] {
                Node::Placed(at, a) => left.push((*a, spot.then(at))),
                Node::Material(a, _) | Node::Inside(a, _) | Node::Drawn(a, ..) => left.push((*a, spot)),
                Node::Least(group) => left.extend(group.items.iter().map(|item| {
                    let at = item.spot.as_ref().map_or(spot, |copy| spot.then(&copy.at));
                    (item.node, at)
                })),
                _ if is_near(node, &spot) => all.push((node, spot)),
                _ => {}
            }
        }
        let hard = (0..all.len())
            .max_by_key(|i| needs[all[*i].0].alone)
            .context("nothing was there")?;
        let first = all.swap_remove(hard);
        let rest = all.iter().map(|(n, _)| needs[*n].joined).max().unwrap_or(0);
        ensure!(
            needs[first.0].alone.max(rest) <= ASIDE,
            "its joins are too deep inside each other"
        );
        let mut writer = Writer {
            of,
            needs,
            parts,
            wanted: None,
            steps: vec![],
            data: vec![],
            known: HashMap::new(),
            cost: 1,
            folds: 0,
        };
        writer.node(first.0, &frame.spot(&first.1), deep.into())?;
        for (node, spot) in &all {
            writer.join(*node, &frame.spot(spot), &Joint::sharp(How::Union, deep.into()))?;
        }
        let most = if writer.steps.len() > 4 { 8.0 } else { 4.0 };
        let size = longest / most;
        let count = |k: usize| (((self.high[k] - self.low[k]) / size - 1e-5).ceil() as u32).clamp(1, most as u32);
        Ok(Written {
            steps: writer.steps,
            data: writer.data,
            size,
            count: std::array::from_fn(count),
            cost: writer.cost,
            deep,
            made_of: None,
            uncut: None,
            ..*self
        })
    }

    /// Whether it has steps that read many pieces, bevels, sides that lean or lofts: only programs with `PIECES` in recipe.slang know them.
    pub fn has_pieces(&self) -> bool {
        let of_pieces = [
            Kind::Sheets,
            Kind::Tiles,
            Kind::Bevel,
            Kind::Leaned,
            Kind::Loft,
            Kind::Flow,
        ]
        .map(|kind| kind as u32);
        let own = self
            .steps
            .iter()
            .chain(self.uncut.iter().flat_map(|uncut| &uncut.steps));
        own.map(|step| step[0][3].to_bits())
            .any(|bits| of_pieces.contains(&(bits & 0xff)) || bits & 0xff == Kind::Curve as u32 && bits & IN_BALLS != 0)
    }

    /// Whether each ray takes long in it, as in bevels. Those with a sculpt over them don't count: only the picture engine shows a stroke at
    /// once and as it is.
    pub fn is_slow(&self) -> bool {
        let has = |kind: Kind| self.steps.iter().any(|step| step[0][3].to_bits() & 0xff == kind as u32);
        has(Kind::Bevel) && !has(Kind::Tiles)
    }

    /// Where it stands in the shape's space, for a copy at `spot`: rows that bring its units to meters.
    pub fn place(&self, spot: &Spot) -> [[f64; 4]; 3] {
        let at = spot.outside(self.middle);
        let by = spot.size * self.unit;
        std::array::from_fn(|r| {
            let on = |c: usize| spot.axes[c][r] * by;
            [on(0), on(1), on(2), at[r]]
        })
    }
}

impl Gauge {
    /// Whether it stands for several copies, not for one thing.
    fn has_copies(&self, mut node: usize) -> bool {
        loop {
            match &self.nodes[node] {
                Node::Placed(_, a) | Node::Material(a, _) | Node::Inside(a, _) | Node::Drawn(a, ..) => node = *a,
                Node::Least(group) => return group.items.iter().any(|i| i.spot.is_some()),
                _ => return false,
            }
        }
    }
}

/// What the parts of a node are made of, each material once. `None`: nothing in it says so.
type Parts = Vec<Option<u32>>;

/// For each node. With several inside each other the innermost counts. What is cut has the parts of what it was cut from; where two parts can't
/// be told apart any more, as with a round seam between them, all is of what the first is.
fn parts(of: &Gauge) -> Vec<Parts> {
    let mut all = Vec::<Parts>::with_capacity(of.nodes.len());
    for node in &of.nodes {
        let first = |a: usize| all[a].iter().take(1).copied().collect();
        let mut made: Parts = match node {
            Node::Nothing => vec![],
            Node::Leaf(..) => vec![None],
            Node::Least(group) => group.items.iter().flat_map(|i| all[i.node].iter().copied()).collect(),
            Node::Material(a, id) => all[*a].iter().map(|part| part.or(Some(*id))).collect(),
            Node::Chain(a, steps) if steps.iter().any(|s| s.how == Operation::Union) => first(*a),
            Node::Shell(a, _) | Node::Between(a, ..) | Node::Tiles(a, _) => first(*a),
            Node::Placed(_, a)
            | Node::Inside(a, _)
            | Node::Drawn(a, ..)
            | Node::Without(a, _)
            | Node::Chain(a, _)
            | Node::Offset(a, _)
            | Node::Mirror(a, ..)
            | Node::Relief(a, ..)
            | Node::Deform(a, ..)
            | Node::Matrix(a, ..) => all[*a].clone(),
        };
        let mut seen = HashSet::new();
        made.retain(|part| seen.insert(*part));
        all.push(made);
    }
    all
}

/// Of nodes with parts of several materials, those of one. A cut, a bend or a thicker skin of several things beside each other is the same as
/// that of each by itself, so the others only have to be left out where they stand beside each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Wanted {
    /// What a part is of that says nothing itself.
    said: Option<u32>,
    part: Option<u32>,
}

impl Wanted {
    fn takes(self, parts: &Parts) -> bool {
        parts.iter().any(|part| part.or(self.said) == self.part)
    }

    /// Nodes that hold what is wanted, as closely as the nodes themselves tell.
    fn within(self, of: &Gauge, parts: &[Parts], nodes: &[usize]) -> Vec<usize> {
        let (mut left, mut all) = (nodes.to_vec(), vec![]);
        while let Some(node) = left.pop() {
            match &of.nodes[node] {
                _ if parts[node].len() < 2 => all.push(node),
                Node::Without(a, _) | Node::Inside(a, _) | Node::Drawn(a, ..) => left.push(*a),
                Node::Least(group) if group.items.iter().all(|i| i.spot.is_none()) => {
                    left.extend(group.items.iter().map(|i| i.node).filter(|i| self.takes(&parts[*i])));
                }
                _ => all.push(node),
            }
        }
        all
    }
}

/// For each node. What a node is made of comes before it.
fn needs(of: &Gauge) -> Vec<Needs> {
    let mut all: Vec<Needs> = Vec::with_capacity(of.nodes.len());
    for node in &of.nodes {
        let of = |i: usize| all[i];
        // the most of what is joined one after the other, but for the one that is worked out first
        let most = |group: &Group, but: Option<usize>| {
            let rest = group.items.iter().enumerate().filter(|(i, _)| Some(*i) != but);
            rest.map(|(_, item)| of(item.node).joined).max().unwrap_or(0)
        };
        let alone = |alone: u32| Needs {
            alone,
            joined: alone + 1,
            solid: false,
        };
        let made = match node {
            Node::Nothing => Needs::default(),
            Node::Least(group) | Node::Without(_, group) if group.items.is_empty() => Needs::default(),
            Node::Leaf(..) => Needs {
                solid: true,
                ..Needs::default()
            },
            Node::Placed(_, a) | Node::Material(a, _) | Node::Inside(a, _) | Node::Drawn(a, ..) => of(*a),
            Node::Shell(a, _)
            | Node::Offset(a, _)
            | Node::Mirror(a, ..)
            | Node::Relief(a, ..)
            | Node::Deform(a, ..)
            | Node::Matrix(a, ..)
            | Node::Tiles(a, _) => match (node, of(*a)) {
                (Node::Matrix(..), needs) => needs,
                (_, needs) => alone(needs.alone),
            },
            Node::Between(a, b, ..) => {
                let (a, b) = (of(*a).alone, of(*b).alone);
                alone(a.max(b + 1).min(b.max(a + 1)))
            }
            Node::Least(group) => {
                let first = hardest(group, &all);
                let rest = most(group, Some(first));
                Needs {
                    joined: most(group, None),
                    ..alone(of(group.items[first].node).alone.max(rest))
                }
            }
            Node::Without(a, group) => {
                let hard = hardest(group, &all);
                let plain = of(*a).alone.max(most(group, None));
                let swapped = of(group.items[hard].node)
                    .alone
                    .max(of(*a).alone + 1)
                    .max(most(group, Some(hard)));
                alone(plain.min(swapped))
            }
            Node::Chain(a, steps) if steps.is_empty() => of(*a),
            Node::Chain(a, steps) => {
                let cost = |s: &Joined| {
                    let needs = of(s.node);
                    match needs.solid {
                        true => 0,
                        false if s.seam.kind == SeamKind::Sharp && s.how != Operation::Intersect => needs.joined,
                        false => needs.alone + 1,
                    }
                };
                let rest = steps.iter().skip(1).map(cost).max().unwrap_or(0);
                let (first, a) = (&steps[0], of(*a).alone);
                let swapped = of(first.node).alone.max(a + 1);
                alone(rest.max(a.max(cost(first)).min(swapped)))
            }
        };
        all.push(made);
    }
    all
}

/// The item that puts the most aside.
fn hardest(group: &Group, needs: &[Needs]) -> usize {
    let all = 0..group.items.len();
    // of those alike the first
    all.rev().max_by_key(|i| needs[group.items[*i].node].alone).unwrap_or(0)
}

impl Writer<'_> {
    fn push(&mut self, step: StepOnCard, cost: u32) -> Result<()> {
        ensure!(self.steps.len() < STEPS, "it has more than {STEPS} steps");
        self.steps.push(step);
        self.steps.last_mut().expect("just put there")[5][2] = cost as f32;
        self.cost = self.cost.max(cost);
        Ok(())
    }

    /// Rows of numbers for a step to read; gives the first one's place.
    fn data(&mut self, rows: Vec<[f32; 4]>) -> f64 {
        let word: Vec<u32> = rows.iter().flatten().map(|x| x.to_bits()).collect();
        let at = *self.known.entry(word).or_insert_with(|| {
            self.data.extend(&rows);
            self.data.len() - rows.len()
        });
        at as f64
    }

    /// What is wanted inside of this node, for as long as it is written. Gives what was wanted before.
    fn narrow(&mut self, node: usize) -> Option<Wanted> {
        let before = self.wanted;
        if self.parts[node].len() < 2 {
            self.wanted = None;
        } else if let (Some(wanted), Node::Material(_, id)) = (&mut self.wanted, &self.of.nodes[node]) {
            wanted.said = Some(*id);
        }
        before
    }

    fn takes(&self, node: usize) -> bool {
        self.wanted.is_none_or(|wanted| wanted.takes(&self.parts[node]))
    }

    /// Writes what puts a node's value in hand.
    fn node(&mut self, node: usize, frame: &Frame, deep: f64) -> Result<()> {
        let before = self.narrow(node);
        let made = stacker::maybe_grow(1 << 17, 1 << 21, || self.alone(node, frame, deep));
        self.wanted = before;
        made
    }

    fn alone(&mut self, node: usize, f: &Frame, deep: f64) -> Result<()> {
        let of = self.of;
        let needs = |w: &Self, i: usize| w.needs[i].alone;
        let item = |f: &Frame, spot: &Option<Copied>| spot.as_ref().map_or(*f, |copy| f.spot(&copy.at));
        match &of.nodes[node] {
            Node::Nothing => bail!("there is nothing of it"),
            Node::Leaf(..) => self.join(node, f, &Joint::sharp(How::Begins, deep)),
            Node::Placed(at, a) => self.node(*a, &f.spot(at), deep),
            Node::Material(a, _) | Node::Inside(a, _) | Node::Drawn(a, ..) => self.node(*a, f, deep),
            Node::Matrix(a, at, back, least) => self.node(*a, &f.then(*at, *back, *least), deep),
            Node::Least(group) => {
                let taken: Vec<_> = group.items.iter().filter(|i| self.takes(i.node)).collect();
                let hard = |i: &usize| self.needs[taken[*i].node].alone;
                let first = (0..taken.len()).rev().max_by_key(hard).unwrap_or(0);
                let one = taken.get(first).context("there is nothing of it")?;
                self.node(one.node, &item(f, &one.spot), deep)?;
                for (_, one) in taken.iter().enumerate().filter(|(i, _)| *i != first) {
                    self.join(one.node, &item(f, &one.spot), &Joint::sharp(How::Union, deep))?;
                }
                Ok(())
            }
            Node::Without(a, group) => {
                let hard = hardest(group, self.needs);
                let mut joint = Joint::sharp(How::Subtract, deep);
                let swaps = needs(self, group.items[hard].node) > needs(self, *a);
                let wanted = self.wanted;
                if swaps {
                    let one = &group.items[hard];
                    joint.swapped = true;
                    self.wanted = None;
                    self.node(one.node, &item(f, &one.spot), deep)?;
                    self.wanted = wanted;
                    self.node(*a, f, deep)?;
                    self.joins(&joint)?;
                    joint.swapped = false;
                } else {
                    self.node(*a, f, deep)?;
                }
                self.wanted = None;
                for (_, one) in group.items.iter().enumerate().filter(|(i, _)| !(swaps && *i == hard)) {
                    self.join(one.node, &item(f, &one.spot), &joint)?;
                }
                Ok(())
            }
            Node::Chain(a, steps) if steps.is_empty() => self.node(*a, f, deep),
            Node::Chain(a, steps) => {
                // from the last to the first: how far from 0 what goes into each still matters
                let mut joints = vec![];
                let mut deep = deep;
                for step in steps.iter().rev() {
                    ensure!(step.seam.steps < 256, "a seam has more than 255 steps");
                    let joint = Joint {
                        how: match step.how {
                            Operation::Union => How::Union,
                            Operation::Subtract => How::Subtract,
                            Operation::Intersect => How::Intersect,
                        },
                        kind: step.seam.kind,
                        size: step.seam.size * f.by,
                        steps: step.seam.steps,
                        deep,
                        swapped: false,
                    };
                    deep = joint.deep_in();
                    joints.push(joint);
                }
                joints.reverse();
                let first = &mut joints[0];
                first.swapped = needs(self, steps[0].node) > needs(self, *a);
                let wanted = self.wanted;
                if first.swapped {
                    self.wanted = None;
                    self.node(steps[0].node, f, deep)?;
                    self.wanted = wanted;
                    self.node(*a, f, deep)?;
                    self.joins(&joints[0])?;
                } else {
                    self.node(*a, f, deep)?;
                    self.wanted = None;
                    self.join(steps[0].node, f, &joints[0])?;
                }
                self.wanted = None;
                for (step, joint) in steps.iter().zip(&joints).skip(1) {
                    self.join(step.node, f, joint)?;
                }
                Ok(())
            }
            Node::Between(a, b, amount, grown) => {
                let mut joint = Joint::sharp(How::Between, deep);
                joint.swapped = needs(self, *b) > needs(self, *a);
                let (one, two) = if joint.swapped { (*b, *a) } else { (*a, *b) };
                self.node(one, f, joint.deep_in())?;
                self.node(two, f, joint.deep_in())?;
                let numbers = [*amount, grown * f.by];
                self.push(step(Kind::Join as u32 | joint.bits(), f, &numbers, 0.0, deep), 1)
            }
            Node::Shell(a, half) => {
                let half = half * f.by;
                self.node(*a, f, deep + half)?;
                self.push(step(Kind::Shell as u32, f, &[half], 0.0, deep), 1)
            }
            Node::Offset(a, by) => {
                let by = by * f.by;
                self.node(*a, f, deep + by.abs())?;
                self.push(step(Kind::Offset as u32, f, &[by], 0.0, deep), 1)
            }
            Node::Relief(a, relief, depth, size) => {
                let depth = depth * f.by;
                self.node(*a, f, deep + depth.abs())?;
                let kind = match relief {
                    Relief::Knurl => Kind::Knurl,
                    Relief::Ripples => Kind::Ripples,
                    Relief::Bumps => Kind::Bumps,
                };
                self.push(step(kind as u32, f, &[depth, size * f.by], 0.0, deep), 1)
            }
            Node::Mirror(a, axis, ..) => {
                self.fold(&step(Kind::Mirror as u32 | (*axis as u32) << 16, f, &[], 0.0, 0.0), 1)?;
                self.node(*a, &Frame::even([0.0; 3], f.by), deep)?;
                self.back(f, deep)
            }
            Node::Deform(a, deform, hold) => self.deform(*a, deform, hold, f, deep),
            Node::Tiles(a, all) => {
                let shift = |(within, tiles): &(Within, Arc<Tiles>)| match within {
                    Within::Shift | Within::Blend => tiles
                        .whole()
                        .map_or(0.0, |all| all.low.abs().max(all.high.abs()) * tiles.times.abs() * f.by),
                    _ => 0.0,
                };
                self.node(*a, f, deep + all.iter().map(shift).sum::<f64>())?;
                all.iter()
                    .try_for_each(|(within, tiles)| self.tiles(*within, tiles, f, deep))
            }
        }
    }

    fn tiles(&mut self, within: Within, tiles: &Tiles, f: &Frame, deep: f64) -> Result<()> {
        if tiles.is_empty() {
            return Ok(());
        }
        // a number of 32 bits counts no farther without gaps. Asked first, as writing them down takes much memory
        let rows = |tiles: &Tiles| {
            let of_one = |tile: &Tile| if tile.weights().is_some() { 128 } else { 64 };
            tiles.iter().map(|(_, tile)| of_one(tile)).sum::<usize>()
        };
        let all = self.data.len() + rows(tiles) + tiles.ends.as_ref().map_or(0, |ends| rows(ends));
        ensure!(all < MOST_DATA, "its tiles are too many");
        let mut put = |made: Vec<[f32; 4]>| {
            let first = self.data.len();
            self.data.extend(made);
            first as f64
        };
        let made = tiles.on_card(f.by, None);
        let own = put(made.rows);
        let ends = tiles.ends.as_ref().filter(|ends| !ends.is_empty());
        // the large cells of these are as large as a tile, and counted from the same place
        let beside = match within {
            Within::Laid => made.low.map(|x| x / Tiles::CELLS as i64),
            _ => made.low,
        };
        let end = ends.map_or(-1.0, |ends| put(ends.on_card(f.by, Some(beside)).rows));
        ensure!(self.data.len() < MOST_DATA, "its tiles are too many");
        let steepest = |tiles: &Tiles| tiles.whole().map_or(0.0, |all| all.steep);
        // what is stretched most has axes of length 1, so nothing is farther there than here
        let most = tiles.stretch.into_iter().fold(0.0, f64::max);
        let cell = tiles.cell / most;
        // large cells say for themselves how steep they are
        let of_ends = ends
            .filter(|_| within != Within::Laid)
            .map_or(0.0, |ends| steepest(ends));
        let steep = of_ends.max(steepest(tiles)) * tiles.times.abs() / cell;
        let at = f.turned(
            std::array::from_fn(|k| made.low[k] as f64 * tiles.cell / tiles.stretch[k]),
            std::array::from_fn(|k| std::array::from_fn(|i| if i == k { tiles.stretch[k] / most } else { 0.0 })),
        );
        // how far these reach, all of it filled
        let all = ends.and_then(|ends| ends.reach()).unwrap_or([0; 3]).map(|x| x as f64);
        let numbers = [
            own,
            1.0 / (cell * f.by),
            steep,
            f64::from(within as u8),
            end,
            all[0],
            all[1],
            all[2],
        ];
        self.push(step(Kind::Tiles as u32, &at, &numbers, 0.0, deep), 4)
    }

    fn fold(&mut self, step: &StepOnCard, cost: u32) -> Result<()> {
        self.folds += 1;
        ensure!(
            self.folds <= FOLDS,
            "it is bent inside something bent more than {FOLDS} times"
        );
        self.push(*step, cost)
    }

    fn back(&mut self, f: &Frame, deep: f64) -> Result<()> {
        self.folds -= 1;
        self.push(step(Kind::Back as u32, f, &[], 0.0, deep), 1)
    }

    /// What was put aside and what is in hand.
    fn joins(&mut self, joint: &Joint) -> Result<()> {
        let f = Frame::even([0.0; 3], 1.0);
        self.push(
            step(Kind::Join as u32 | joint.bits(), &f, &[], joint.size, joint.deep),
            1,
        )
    }

    /// Joins a node to what is in hand.
    fn join(&mut self, node: usize, f: &Frame, joint: &Joint) -> Result<()> {
        let before = self.narrow(node);
        let made = self.joined(node, f, joint);
        self.wanted = before;
        made
    }

    fn joined(&mut self, node: usize, f: &Frame, joint: &Joint) -> Result<()> {
        let of = self.of;
        match &of.nodes[node] {
            Node::Leaf(_, leaf) => self.solid(leaf, f, joint),
            Node::Placed(at, a) => self.join(*a, &f.spot(at), joint),
            Node::Material(a, _) | Node::Inside(a, _) | Node::Drawn(a, ..) => self.join(*a, f, joint),
            Node::Matrix(a, at, back, least) => self.join(*a, &f.then(*at, *back, *least), joint),
            // one after the other is the same, without a seam
            Node::Least(group) if joint.kind == SeamKind::Sharp && matches!(joint.how, How::Union | How::Subtract) => {
                stacker::maybe_grow(1 << 17, 1 << 21, || {
                    for item in &group.items {
                        if !self.takes(item.node) {
                            continue;
                        }
                        let f = item.spot.as_ref().map_or(*f, |copy| f.spot(&copy.at));
                        self.join(item.node, &f, joint)?;
                    }
                    Ok(())
                })
            }
            _ => {
                self.node(node, f, joint.deep_in())?;
                self.joins(joint)
            }
        }
    }

    fn deform(&mut self, a: usize, made: &Deformed, hold: &Box3, f: &Frame, deep: f64) -> Result<()> {
        let k = f.by;
        // what pushes the surface folds nothing
        match &made.of {
            Deform::Noise {
                height,
                scale,
                octaves,
                seed,
            } => {
                self.node(a, f, made.slows() * deep + height.abs() * k)?;
                let steep = made.steep * height.abs();
                let numbers = [
                    height * k,
                    scale * k,
                    f64::from(*octaves),
                    0.0,
                    0.0,
                    made.slows(),
                    steep,
                ];
                let mut made = step(Kind::Noise as u32, f, &numbers, 0.0, deep);
                [made[4][0], made[4][1]] = [*seed as u32, (*seed >> 32) as u32].map(f32::from_bits);
                return self.push(made, 1 + 2 * *octaves);
            }
            Deform::Picture {
                height,
                picture,
                wide,
                axis,
            } => {
                ensure!(picture.all.len() <= 1 << 22, "its picture has more than 4 million dots");
                self.node(a, f, made.slows() * deep + height.abs() * k)?;
                let rows = picture.all.chunks(4).map(|four| {
                    let mut row = [0.0; 4];
                    row[..four.len()].copy_from_slice(four);
                    row
                });
                let first = self.data(rows.collect());
                let across = picture.wide as f64;
                let numbers = [
                    height * k,
                    wide * k,
                    first,
                    across,
                    (picture.all.len() / picture.wide) as f64,
                    made.slows(),
                    made.steep * height.abs(),
                ];
                return self.push(
                    step(Kind::Picture as u32 | (*axis as u32) << 16, f, &numbers, 0.0, deep),
                    1,
                );
            }
            // A shape made longer is only another place for it. Its value there is less than the distance; for whoever goes by that, it
            // is no less than what is left to its box, as in the gauge.
            Deform::Stretch { axis, along, across } => {
                let by = |i: usize| if i == *axis { 1.0 / along } else { 1.0 / across };
                let back = std::array::from_fn(|r| std::array::from_fn(|c| if r == c { by(r) } else { 0.0 }));
                self.node(a, &f.then([0.0; 3], back, along.min(*across)), deep)?;
                let [low, high] = *hold;
                if deep == 0.0 || !low.iter().chain(&high).all(|x| x.is_finite()) {
                    return Ok(());
                }
                let even = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
                let at = f.turned(scale(add(low, high), 0.5), even);
                let bits = Kind::Box as u32 | Joint::sharp(How::Intersect, deep).bits() | BLOCK;
                return self.push(step(bits, &at, &scale(sub(high, low), 0.5 * k), 0.0, deep), 1);
            }
            _ => {}
        }
        let row = |p: P3, w: f64| [p[0], p[1], p[2], w].map(|x| x as f32);
        let from = self.of.boxes[a][1];
        let mut rows = vec![];
        for p in hold.iter().chain(&from) {
            rows.push(row(scale(*p, k), 0.0));
        }
        let axes = |axis: usize, toward: usize| (axis as u32) << 16 | (toward as u32) << 18;
        let (kind, numbers, cost) = match &made.of {
            Deform::Bend { axis, toward, radius } => (Kind::Bend as u32 | axes(*axis, *toward), vec![radius * k], 1),
            Deform::Twist { axis, rate } => (Kind::Twist as u32 | axes(*axis, 0), vec![rate / k], 1),
            Deform::Taper { axis, rate } => (Kind::Taper as u32 | axes(*axis, 0), vec![rate / k], 1),
            Deform::Wave {
                axis,
                toward,
                height,
                length,
                phase,
            } => (
                Kind::Wave as u32 | axes(*axis, *toward),
                vec![height * k, length * k, *phase],
                1,
            ),
            Deform::Cage {
                low,
                high,
                counts,
                moved,
            } => {
                let old = made.much.min(0.9);
                let goes = if old > 0.5 { 12 } else { 6 };
                // a cage that turns part of the shape inside out could move things without end: there it is only nearly right
                let reach = (0..goes).fold(1.0, |reach, _| 1.0 + made.steep * reach).min(32.0);
                rows.push(row(scale(*low, k), f64::from(goes)));
                rows.push(row(scale(*high, k), 1.0 / (1.0 - old)));
                rows.push(row(counts.map(|c| c as f64), reach));
                rows.extend(moved.iter().map(|p| row(scale(*p, k), 0.0)));
                (Kind::Cage as u32, vec![], goes * moved.len() as u32 / 4)
            }
            Deform::Curve { axis, .. } => {
                let many = made.legs.len();
                ensure!(many <= LEGS[1], "it follows a curve of more than {} parts", LEGS[1]);
                rows.push([made.legs.len() as f32, (made.much / k) as f32, 0.0, 0.0]);
                for leg in &made.legs {
                    rows.push(row(scale(leg.at, k), leg.long * k));
                    rows.push(row(leg.axes[0], leg.before * k));
                    rows.push(row(leg.axes[1], 0.0));
                    rows.push(row(leg.axes[2], 0.0));
                }
                let in_balls = many > LEGS[0];
                for some in made.legs.chunks(16).filter(|_| in_balls) {
                    let ends = || {
                        some.iter()
                            .flat_map(|leg| [leg.at, add(leg.at, scale(leg.axes[0], leg.long))])
                    };
                    let middle = scale(ends().fold([0.0; 3], add), 0.5 / some.len() as f64);
                    let around = ends().map(|p| long(sub(p, middle))).fold(0.0, f64::max);
                    rows.push(row(scale(middle, k), around * k * (1.0 + 1e-5) + 1e-3));
                }
                let bits = Kind::Curve as u32 | axes(*axis, 0);
                match in_balls {
                    true => (bits | IN_BALLS, vec![], 8 + many as u32 / 32),
                    false => (bits, vec![], 1 + many as u32 / 4),
                }
            }
            Deform::Flow { axis, .. } => {
                let flow = made.flow.as_ref().expect("a flow is made with it");
                ensure!(
                    flow.floors.len() <= FLOORS,
                    "it flows through more than {} sections",
                    FLOORS + 1
                );
                let [u, v] = flow.middle;
                rows.push([flow.floors.len() as f64, u * k, v * k, 0.0].map(|x| x as f32));
                for floor in &flow.floors {
                    let of = &floor.bounds;
                    let ([m, a, b], [dm, da, db, aside], [low, high]) = (of.most, of.change, of.aside);
                    rows.push([floor.low * k, 1.0 / (floor.tall * k), floor.tall * k, of.least].map(|x| x as f32));
                    rows.push([m, a, b / k, aside].map(|x| x as f32));
                    rows.push([dm / k, da / k, db / (k * k), 0.0].map(|x| x as f32));
                    rows.push([low[0] * k, low[1] * k, high[0] * k, high[1] * k].map(|x| x as f32));
                    let [x, y, w, h, turn] = &floor.ways;
                    rows.extend((0..6).map(|i| [x[i] * k, y[i] * k, w[i], h[i]].map(|x| x as f32)));
                    let turn = turn.map(|x| (x / std::f64::consts::TAU) as f32);
                    rows.push([turn[0], turn[1], turn[2], turn[3]]);
                    rows.push([turn[4], turn[5], 0.0, 0.0]);
                    let [w, h, turn] = of.ranges;
                    rows.push([1.0 / w[1], 1.0 / w[0], 1.0 / h[1], 1.0 / h[0]].map(|x| x as f32));
                    rows.push([turn[0], turn[1], 0.0, 0.0].map(|x| x as f32));
                }
                (Kind::Flow as u32 | axes(*axis, 0), vec![], 4)
            }
            Deform::Stretch { .. } | Deform::Noise { .. } | Deform::Picture { .. } => unreachable!("done above"),
        };
        let first = self.data(rows);
        let numbers: Vec<f64> = std::iter::once(first).chain(numbers).collect();
        // A value out here comes from one that is as many times as large as the stretch: what matters is within `deep` of the shape. In
        // the middle of a bend, and for what has no end, that is anything
        let [low, high] = grown(*hold, deep / k);
        let part: P3 = std::array::from_fn(|c| (high[c] - low[c]) / 10.0);
        let stretch = |i: usize| {
            let at = [i % 5, i / 5 % 5, i / 25].map(|x| f64::from(2 * x as u32 + 1));
            let p = std::array::from_fn(|c| low[c] + at[c] * part[c]);
            made.back(p, long(part), &mut |_, _| {})[1]
        };
        let inside = if deep == 0.0 {
            0.0
        } else if long(part) < 1e6 {
            deep * (0..125).map(stretch).fold(1.0, f64::max)
        } else {
            f64::INFINITY
        };
        self.fold(&step(kind, f, &numbers, 0.0, 0.0), cost)?;
        self.node(a, &Frame::even([0.0; 3], k), inside)?;
        self.back(f, deep)
    }

    fn solid(&mut self, leaf: &Leaf, f: &Frame, joint: &Joint) -> Result<()> {
        let k = f.by;
        let mut bits = joint.bits();
        let on = |yes: bool| if yes { 1.0 } else { 0.0 };
        let (mut cost, mut at) = (1, *f);
        let (kind, numbers) = match leaf {
            Leaf::Pulled(pulled) => {
                for (bend, bit) in [pulled.corner, pulled.low, pulled.high].iter().zip(FLAT) {
                    if bend.flat && bend.size > 0.0 {
                        bits |= bit;
                    }
                }
                if pulled.ends == Ends::Cut {
                    bits |= CUT;
                }
                let Outlined {
                    half,
                    tall,
                    corner,
                    low,
                    high,
                    wall,
                    lean,
                    ..
                } = pulled;
                let mut n = [half[0], half[1], *tall, corner.size, low.size, high.size, *wall].map(|x| x * k);
                let mut last = 0.0;
                let kind = match &pulled.outline {
                    _ if pulled.ends == Ends::Block => {
                        bits |= BLOCK;
                        Kind::Box
                    }
                    Outline::Box => Kind::Box,
                    Outline::Circle => Kind::Circle,
                    Outline::Sides(sides) if *sides <= 32 => {
                        let sides = (*sides).max(3);
                        cost += sides / 8;
                        n[1] = f64::from(sides);
                        last = libm::cos(std::f64::consts::PI / f64::from(sides));
                        Kind::Sides
                    }
                    outline => {
                        // many sides are a line like any other, drawn inside of their round corners
                        let points: Vec<LinePoint> = match outline {
                            Outline::Drawn(points) => scaled(points, k),
                            Outline::Sides(sides) => {
                                let slice = std::f64::consts::PI / f64::from(*sides);
                                n[3] = n[3].min(0.999 * n[0] * libm::cos(slice));
                                let far = n[0] - n[3] / libm::cos(slice);
                                (0..*sides)
                                    .map(|i| {
                                        let (sin, cos) = libm::sincos(2.0 * slice * f64::from(i));
                                        [far * sin, far * cos, 0.0]
                                    })
                                    .collect()
                            }
                            _ => unreachable!("done above"),
                        };
                        let edges = n[3].abs().max(n[4]).max(n[5]);
                        // beside a wall that leans the distance along the outline is larger than the one to the wall
                        let exact = (1.75 * edges + n[6] + joint.deep_in()) / lean.nearer() + pulled.most_moved() * k;
                        let (first, many, near) = self.outline(&points, exact);
                        cost += if near < 0.0 { points.len() as u32 / 4 } else { 1 };
                        (n[0], n[1], last) = (first, many, near);
                        Kind::Drawn
                    }
                };
                let mut n = [n[0], n[1], n[2], n[3], n[4], n[5], n[6], last];
                if lean.is_upright() {
                    (kind, n.to_vec())
                } else {
                    let level = lean.level * k;
                    let [[u, v], [s, t]] = lean.ends;
                    let rows = [
                        [n[0], n[1], lean.rate, level],
                        [f64::from(kind as u32), lean.nearer(), 0.0, 0.0],
                        [u, v, s, t],
                    ];
                    (n[0], n[1]) = (self.data(rows.map(|row| row.map(|x| x as f32)).into()), lean.slope());
                    cost += 1;
                    (Kind::Leaned, n.to_vec())
                }
            }
            Leaf::Cone(size) => (Kind::Cone, size.map(|x| x * k).to_vec()),
            Leaf::Torus(size) => (Kind::Torus, size.map(|x| x * k).to_vec()),
            Leaf::HalfSpace(n, offset) => (Kind::HalfSpace, vec![n[0], n[1], n[2], offset * k]),
            Leaf::Revolved(points) => {
                let points = scaled(points, k);
                let (first, many, near) = self.outline(&points, joint.deep_in());
                cost += if near < 0.0 { points.len() as u32 / 4 } else { 1 };
                (Kind::Revolved, vec![first, many, 0.0, 0.0, 0.0, 0.0, 0.0, near])
            }
            Leaf::Thread(t) => {
                let of = [t.radius, t.core(), t.pitch, t.tall].map(|x| x * k);
                (Kind::Thread, [of.to_vec(), vec![1.0 / t.steep()]].concat())
            }
            Leaf::Sweep(swept) => return self.sweep(swept, f, joint),
            Leaf::Loft(loft) => {
                let first = self.loft(loft, k);
                let most = |f: &Floor| f.forms.iter().map(|i| loft.forms[*i].many()).sum::<usize>();
                cost += 3 + loft.floors.iter().map(most).max().unwrap_or(0) as u32 / 4;
                (Kind::Loft, vec![first, loft.slope(0.0, f64::INFINITY)])
            }
            Leaf::Surface(smooth) => return self.smooth(smooth, f, joint),
            Leaf::Cage(cage) => return self.cage(cage, f, joint),
            Leaf::Lattice(pattern, cell, thick) => {
                let kind = match pattern {
                    Pattern::Gyroid => Kind::Gyroid,
                    Pattern::SchwarzP => Kind::SchwarzP,
                    Pattern::Cubic => Kind::Cubic,
                };
                (kind, vec![cell * k, thick * k])
            }
            Leaf::Edge(edge) => {
                let Along {
                    normals,
                    from,
                    middle,
                    axes,
                    half,
                    size,
                    flat,
                    outside,
                } = &**edge;
                at = f.turned(*middle, *axes);
                let own = |v: P3| axes.map(|a| dot(a, v));
                let row = |p: P3, w: f64| [p[0], p[1], p[2], w].map(|x| x as f32);
                let to = own(sub(*from, *middle)).map(|x| x * k);
                let first = self.data(vec![row(own(normals[0]), 0.0), row(own(normals[1]), 0.0), row(to, 0.0)]);
                let [a, b, c] = half.map(|x| x * k);
                (Kind::Edge, vec![first, a, b, c, size * k, on(*flat), on(*outside)])
            }
            Leaf::Rim {
                face: [normal, on_it],
                middle,
                radius,
                hole,
                size,
                flat,
                outside,
            } => {
                // around the axis, with the face at 0
                let x = if normal[2].abs() < 0.9 {
                    [0.0, 0.0, 1.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                let x = cross(x, *normal);
                let x = scale(x, 1.0 / long(x));
                let foot = add(*middle, scale(*normal, dot(sub(*on_it, *middle), *normal)));
                at = f.turned(foot, [x, cross(*normal, x), *normal]);
                (
                    Kind::Rim,
                    vec![radius * k, size * k, on(*hole), on(*flat), on(*outside)],
                )
            }
            Leaf::Bevel(bevel) => {
                let middle = bevel.of.middle();
                at = f.turned(middle, Spot::HERE.axes);
                cost += 6 + bevel.of.stops.len() as u32 / 4;
                let rows = bevel.of.rows(middle, k);
                let first = self.data(rows.into_iter().map(|row| row.map(|x| x as f32)).collect());
                // farther away than the seam looks, a bevel is not worked out
                (Kind::Bevel, vec![first, bevel.of.slope(), joint.deep_in().min(1e6)])
            }
        };
        self.push(step(kind as u32 | bits, &at, &numbers, joint.size, joint.deep), cost)
    }

    /// The points of an outline: the first, how many, and where the grid over them begins, -1 when there is none. Nearer than `exact` its
    /// distances have to be right.
    fn outline(&mut self, points: &[LinePoint], exact: f64) -> (f64, f64, f64) {
        let points: Vec<[f32; 4]> = points
            .iter()
            .map(|[x, y, bend]| [*x as f32, *y as f32, 0.0, *bend as f32])
            .collect();
        // which way the surface faces is read a little beside it
        let near = match exact < 1e4 {
            true => grid(&points, exact.max(0.0) as f32 + 0.1),
            false => None,
        };
        let near = near.map_or(-1.0, |rows| self.data(rows));
        let many = points.len() as f64;
        (self.data(points), many, near)
    }

    /// The numbers of a loft: `Floor` in recipe.slang is one from one section to the next.
    fn loft(&mut self, of: &Lofted, k: f64) -> f64 {
        let forms: Vec<[[f64; 4]; 2]> = (of.forms.iter())
            .map(|form| {
                let (kind, points) = match &form.form {
                    SectionForm::Circle => (0.0, &vec![]),
                    SectionForm::Box => (1.0, &vec![]),
                    SectionForm::Drawn(points) => (2.0, points),
                };
                // in a box of its own, so its numbers are as fine whatever it was drawn in
                let by = 1.0 / form.half[0].max(form.half[1]);
                let (many, [a, b]) = (points.len() as f64, form.half.map(|x| x * by));
                let row = |[x, y, bend]: &LinePoint| [x * by, y * by, 0.0, *bend].map(|x| x as f32);
                let first = match points.is_empty() {
                    true => 0.0,
                    false => self.data(points.iter().map(row).collect()),
                };
                [[kind, first, many, 0.0], [a, b, 0.0, 0.0]]
            })
            .collect();
        let [low, high] = of.ends();
        let mut rows = vec![
            [of.floors.len() as f64, of.far, of.exact * k, of.least],
            [low * k, high * k, 0.0, 0.0],
        ];
        for floor in &of.floors {
            let mixes = if floor.forms[0] == floor.forms[1] { 0.0 } else { 1.0 };
            rows.push([floor.z * k, 1.0 / (floor.tall * k), mixes, floor.slope]);
            let [x, y, w, h, turn] = &floor.ways;
            rows.extend((0..6).map(|i| [x[i], y[i], w[i], h[i]].map(|x| x * k)));
            rows.extend((0..6).map(|i| [turn[i] / std::f64::consts::TAU, floor.mix[i], floor.nearer[i], 0.0]));
            rows.push([floor.tall * k, floor.steep, 0.0, 0.0]);
            rows.extend(floor.forms.iter().flat_map(|i| forms[*i]));
        }
        self.data(rows.into_iter().map(|row| row.map(|x| x as f32)).collect())
    }

    /// Its sheets, some that lie beside each other in one step, so a ray asks only for the near ones.
    fn smooth(&mut self, of: &Smooth, f: &Frame, joint: &Joint) -> Result<()> {
        let k = f.by;
        let half = of.half();
        // several are one solid first, and that is joined: the cells look at them together, and only the nearest knows what is inside
        let groups = of.groups();
        let joins = groups.len() == 1;
        let begins = joint.how == How::Begins;
        let how = if half.is_ok() { How::Union } else { How::Nearest };
        let each = if joins {
            *joint
        } else {
            Joint::sharp(how, joint.deep_in())
        };
        let mut joint_of = if joins {
            each
        } else {
            Joint {
                how: How::Begins,
                ..each
            }
        };
        for sheets in groups {
            let [u, v] = sheets[0].order;
            let balls: Vec<_> = sheets.iter().map(|sheet| sheet.ball()).collect();
            let middle = scale(
                balls.iter().fold([0.0; 3], |a, b| add(a, b.0)),
                1.0 / balls.len() as f64,
            );
            let around = balls
                .iter()
                .map(|(at, around)| long(sub(*at, middle)) + around)
                .fold(0.0, f64::max);
            // The card keeps fewer digits of where it is. The points go by those it has, or two sheets would not meet at their edge
            let mut at = f.turned(middle, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
            at.at = at.at.map(|x| f64::from(x as f32));
            let from = f.inside(at.at);
            let roomy = |around: f64| around * k * (1.0 + 1e-5) + 1e-3;
            let reaches = balls.iter().map(|(at, around)| {
                let p = scale(sub(*at, from), k);
                [p[0], p[1], p[2], roomy(*around)]
            });
            let slabs = sheets.iter().zip(&balls).map(|(sheet, (at, _))| {
                let (up, off) = sheet.slab(*at);
                [up[0], up[1], up[2], roomy(off)]
            });
            // each one's points, and of a solid which way its corners face
            let points = sheets.iter().flat_map(|sheet| {
                let points = sheet.points.iter().map(|[x, y, z, w]| {
                    let p = scale(sub([*x, *y, *z], scale(from, *w)), k);
                    [p[0], p[1], p[2], *w]
                });
                let corners = sheet.corners.iter().filter(|_| half.is_err());
                points.chain(corners.map(|[x, y, z]| [*x, *y, *z, 0.0]))
            });
            let first = self.data(
                reaches
                    .chain(slabs)
                    .chain(points)
                    .map(|row| row.map(|x| x as f32))
                    .collect(),
            );
            let (half, out) = match half {
                Ok(half) => (half * k, 0.0),
                Err(out) => (0.0, out),
            };
            let many = sheets.len();
            let numbers = [first, u as f64, v as f64, half, out, roomy(around) + half, many as f64];
            let made = step(
                Kind::Sheets as u32 | joint_of.bits(),
                &at,
                &numbers,
                joint_of.size,
                joint_of.deep,
            );
            // two or three of them are looked at closely, the others only passed
            self.push(made, 4 + (u * v) as u32 + many as u32 / 4)?;
            joint_of = each;
        }
        match joins || begins {
            true => Ok(()),
            false => self.joins(joint),
        }
    }

    /// Each triangle is a step of its own, so a ray asks only for the near ones. The nearest says what is inside.
    fn cage(&mut self, of: &Cage, f: &Frame, joint: &Joint) -> Result<()> {
        let k = f.by;
        let each = Joint::sharp(How::Nearest, joint.deep_in());
        let mut joint_of = Joint {
            how: How::Begins,
            ..each
        };
        for facet in of.surface() {
            let [a, b, c] = facet.corners;
            let x = scale(sub(b, a), 1.0 / long(sub(b, a)));
            let axes = [x, cross(facet.normal, x), facet.normal];
            let mut at = f.turned(a, axes);
            // the card keeps fewer digits of where it is: the corners go by those it has, or two triangles would not meet at their edge
            at.at = at.at.map(|x| f64::from(x as f32));
            let own = |v: P3| axes.map(|a| dot(a, v));
            let from = f.inside(at.at);
            let corners = [a, b, c].map(|p| scale(own(sub(p, from)), k));
            let row = |v: P3, w: f64| [v[0], v[1], v[2], w].map(|x| x as f32);
            // which way its sides face, then its corners
            let out = facet.sides.iter().chain(&facet.tips);
            let out = out.map(|v| row(own(scale(*v, 1.0 / long(*v).max(1e-300))), 0.0));
            let first = self.data(out.collect());
            let [a, b, c] = corners;
            let made = step(
                Kind::Facet as u32 | joint_of.bits(),
                &at,
                &[first, b[0], b[1], c[0], c[1], a[0], a[1], a[2]],
                joint_of.size,
                joint_of.deep,
            );
            self.push(made, 1)?;
            joint_of = each;
        }
        match joint.how == How::Begins {
            true => Ok(()),
            false => self.joins(joint),
        }
    }

    /// Each leg is a solid of its own, so a ray asks only for the near ones.
    fn sweep(&mut self, swept: &Swept, f: &Frame, joint: &Joint) -> Result<()> {
        let (k, of, many) = (f.by, &swept.of, swept.legs.len());
        let grows = 1.0 / swept.grows;
        let joins = joint.kind == SeamKind::Sharp && matches!(joint.how, How::Union | How::Subtract);
        let begins = joint.how == How::Begins;
        // all of them together are one value, which other joins need
        let each = if joins {
            *joint
        } else {
            Joint::sharp(How::Union, joint.deep_in())
        };
        let own = |i: usize| match i {
            0 if !joins => Joint {
                how: How::Begins,
                ..each
            },
            _ => each,
        };
        if let Profile::Round(r) = &of.profile {
            for (i, leg) in swept.legs.iter().enumerate() {
                let ends = [false, true].map(|after| {
                    if swept.neighbor(i, after).is_none() && of.flat {
                        1.0
                    } else {
                        0.0
                    }
                });
                let numbers = [
                    leg.long * k,
                    r * leg.from.size * k,
                    r * leg.to.size * k,
                    ends[0],
                    ends[1],
                    grows,
                ];
                let joint = own(i);
                if let Some(bend) = &leg.bend {
                    let numbers = [
                        bend.round / k,
                        bend.end[0] * k,
                        bend.end[1] * k,
                        numbers[1],
                        numbers[2],
                        grows,
                        ends[0] + 2.0 * ends[1],
                    ];
                    let at = f.turned(bend.middle, [bend.out, leg.axes[0], bend.side]);
                    self.push(
                        step(Kind::Arc as u32 | joint.bits(), &at, &numbers, joint.size, joint.deep),
                        1,
                    )?;
                    continue;
                }
                let [z, x, y] = leg.axes;
                let at = f.turned(leg.from.at, [x, y, z]);
                self.push(
                    step(Kind::Tube as u32 | joint.bits(), &at, &numbers, joint.size, joint.deep),
                    1,
                )?;
            }
        } else {
            let row = |p: P3, w: f64| [p[0], p[1], p[2], w].map(|x| x as f32);
            let (profile, points) = match &of.profile {
                Profile::Box([x, y], round) => ([x * k, y * k, round * k], vec![]),
                Profile::Drawn(points) => ([points.len() as f64, 0.0, 0.0], points.clone()),
                Profile::Round(_) => unreachable!("done above"),
            };
            let drawn = !points.is_empty();
            let mut rows = vec![
                [
                    many as f32,
                    f32::from(u8::from(of.closed)),
                    grows as f32,
                    f32::from(u8::from(drawn)),
                ],
                row(profile, 0.0),
            ];
            for leg in &swept.legs {
                rows.push(row(scale(leg.from.at, k), leg.long * k));
                rows.push(row(scale(leg.to.at, k), leg.from.size));
                rows.push(row(leg.axes[0], leg.to.size));
                rows.push(row(leg.axes[1], leg.from.tilt));
                rows.push(row(leg.axes[2], leg.to.tilt));
                let bends = leg.bend.as_ref().map(|b| (scale(b.out, b.round / k), -b.end[0] * k));
                let (round, high) = bends.unwrap_or_default();
                rows.push(row(round, high));
            }
            rows.extend(points.iter().map(|[x, y, bend]| row([x * k, y * k, 0.0], *bend)));
            let first = self.data(rows);
            for i in 0..many {
                let joint = own(i);
                let made = step(
                    Kind::Sweep as u32 | joint.bits(),
                    f,
                    &[first, i as f64],
                    joint.size,
                    joint.deep,
                );
                self.push(made, 8 + 2 * points.len() as u32)?;
            }
        }
        match joins || begins {
            true => Ok(()),
            false => self.joins(joint),
        }
    }
}

/// One step: the way to its space and its numbers, eight at most.
fn step(bits: u32, f: &Frame, numbers: &[f64], seam: f64, deep: f64) -> StepOnCard {
    let n = |i: usize| numbers.get(i).copied().unwrap_or(0.0) as f32;
    let row = |r: usize| {
        let [x, y, z] = f.rows[r].map(|x| (x * f.by) as f32);
        [x, y, z, n(r)]
    };
    let [x, y, z] = f.at.map(|x| x as f32);
    [
        [x, y, z, f32::from_bits(bits)],
        row(0),
        row(1),
        row(2),
        [n(3), n(4), n(5), n(6)],
        [n(7), seam as f32, 0.0, deep.min(1e30) as f32],
    ]
}
