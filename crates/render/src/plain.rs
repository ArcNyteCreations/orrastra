// SPDX-License-Identifier: GPL-3.0-or-later
//! Triangles, lines, dots and balls, as they come: what has no recipe. shaders/plain.slang is the other half.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_field::{Tree, V3, dot, long, scale, sub};

use orrastra_gpu::{Buffer, Card, TriangleTree, Triangles, Turns};

use crate::camera::{Projection, View};
use crate::paths::PlainOnCard;
use crate::placed::{sent, sent_all};
use crate::subject::{Form, Kind};

/// So many triangles, and so many trees of them, are built in one work. A tree of more takes a work of its own, which can't be cut up.
const TRIANGLES: u32 = 1 << 19;
const TREES: usize = 1 << 10;
/// So many bytes of small forms come together, and what is larger comes alone.
const TOGETHER: usize = 1 << 20;

/// A point of it, as the card reads it.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Point {
    pub at: V3,
    /// Which way a round surface faces there: `pack_way16` in shaders/paths.slang. Of a ball its radius.
    up: u32,
}

impl Point {
    /// Without a facing its triangles look flat.
    pub fn new(at: V3, up: Option<V3>) -> Point {
        // on an octahedron whose lower half is unfolded to a square
        let packed = up.map(|n| {
            let sum = n.iter().map(|x| x.abs()).sum::<f32>().max(f32::MIN_POSITIVE);
            let [x, y, z] = n.map(|x| x / sum);
            let fold = |a: f32, b: f32| if z < 0.0 { (1.0 - b.abs()).copysign(a) } else { a };
            let [x, y] = [fold(x, y), fold(y, x)].map(|x| (x * 32767.0).round() as i16 as u16);
            u32::from(x) | u32::from(y) << 16
        });
        Point {
            at,
            up: packed.unwrap_or(0x8000_8000),
        }
    }

    /// The middle of one of [`Kind::Balls`], and how far it is from there to its surface.
    pub fn ball(at: V3, radius: f32) -> Point {
        Point {
            at,
            up: radius.to_bits(),
        }
    }

    pub(crate) fn radius(&self) -> f32 {
        f32::from_bits(self.up)
    }
}

/// `Inside` in shaders/plain.slang.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Inside {
    low: V3,
    /// Times 4 the box it is in, and the side along which the two in it lie apart.
    outer: u32,
    high: V3,
    items: u32,
    /// The line or dot that may stand for all in it, and how far from it no part of any other is.
    one: u32,
    apart: f32,
}

/// The points of a form that is not marched, and what is between them.
#[derive(Clone, Debug)]
pub struct Plain {
    pub(crate) points: Arc<[Point]>,
    /// Three for a triangle, two for a line, one for a dot or a ball, in the order of the boxes.
    pub(crate) corners: Arc<[u32]>,
    pub(crate) boxes: Arc<[Inside]>,
    /// Three numbers of each column for each of `corners`, one corner after the other: what its material can read there.
    pub(crate) columns: Arc<[V3]>,
    /// How many of those corners there are.
    pub(crate) told: u32,
    /// Something can be inside of it: it is balls, or triangles without an open side.
    pub(crate) closed: bool,
}

impl Plain {
    /// Where its points and corners are. What columns say moves nothing.
    pub(crate) fn same(&self, other: &Plain) -> bool {
        (Arc::ptr_eq(&self.points, &other.points) || self.points == other.points)
            && (Arc::ptr_eq(&self.corners, &other.corners) || self.corners == other.corners)
    }
}

impl Kind {
    /// What it is made of, unless it is marched.
    fn plain(&self) -> Option<&Plain> {
        match self {
            Kind::Triangles(p) | Kind::Lines(p) | Kind::Dots(p) | Kind::Balls(p) | Kind::Strands(p) => Some(p),
            _ => None,
        }
    }

    /// Whether anything can be inside of it.
    pub(crate) fn is_closed(&self) -> bool {
        self.plain().is_none_or(|p| p.closed)
    }

    pub(crate) fn is_wire(&self) -> bool {
        matches!(self, Kind::Lines(_) | Kind::Dots(_))
    }

    /// Whether it may be drawn thicker than it is, by where the eye is. No [`crate::Crowd`] has such.
    pub fn is_thickened(&self) -> bool {
        self.is_wire() || matches!(self, Kind::Strands(_))
    }
}

impl Form {
    /// Triangles, lines, dots or balls between points, by the points of each. `kind` is the one of [`Kind`] it is to be. `None` when there is
    /// nothing of it.
    pub fn plain<const EACH: usize>(
        kind: fn(Plain) -> Kind,
        points: &[Point],
        corners: &[[u32; EACH]],
    ) -> Result<Option<Form>> {
        Form::with_columns(kind, points, corners, &[])
    }

    /// The same with numbers at each corner, in the order that [`crate::Material::reads_columns`] was told. Between corners they are mixed.
    pub fn with_columns<const EACH: usize>(
        kind: fn(Plain) -> Kind,
        points: &[Point],
        corners: &[[u32; EACH]],
        columns: &[Vec<V3>],
    ) -> Result<Option<Form>> {
        ensure!(
            columns.iter().all(|c| c.len() == EACH * corners.len()),
            "a column has another number of corners"
        );
        ensure!(
            corners.as_flattened().iter().all(|c| (*c as usize) < points.len()),
            "a corner is at a point that isn't there"
        );
        ensure!(corners.len() < 1 << 29, "it is too much for one form");
        let nothing = Plain {
            points: Arc::default(),
            corners: Arc::default(),
            boxes: Arc::default(),
            columns: Arc::default(),
            told: 0,
            closed: false,
        };
        let are_balls = matches!(kind(nothing), Kind::Balls(_));
        let around = corners.iter().map(|all| {
            let all = all.iter().map(|c| &points[*c as usize]);
            all.fold([[f32::MAX; 3], [f32::MIN; 3]], |[low, high], p| {
                let wide = if are_balls { f32::from_bits(p.up) } else { 0.0 };
                [
                    std::array::from_fn(|k| low[k].min(p.at[k] - wide)),
                    std::array::from_fn(|k| high[k].max(p.at[k] + wide)),
                ]
            })
        });
        let tree = Tree::new(&around.collect::<Vec<_>>(), &|| Ok(()))?;
        let Some((mut inside, [low, high])) = boxes_of(&tree) else {
            return Ok(None);
        };
        let sorted: Vec<u32> = tree.items().iter().flat_map(|i| corners[*i as usize]).collect();
        // a ball stands for no other, as it has a size that is its own
        if EACH < 3 && !are_balls {
            stand_ins(&tree, &mut inside, |i| {
                let all = &sorted[i as usize * EACH..][..EACH];
                ([points[all[0] as usize].at, points[all[EACH - 1] as usize].at], 0.0)
            });
        }
        let order = tree
            .items()
            .iter()
            .flat_map(|i| (0..EACH).map(|k| *i as usize * EACH + k));
        let columns_there = order.flat_map(|at| columns.iter().map(move |c| c[at]));
        let kind = kind(Plain {
            points: points.into(),
            corners: sorted.into(),
            boxes: inside.into(),
            columns: columns_there.collect(),
            told: (EACH * corners.len()) as u32,
            closed: are_balls || EACH == 3 && is_closed(points, corners),
        });
        let right = match kind {
            Kind::Triangles(_) => 3,
            Kind::Lines(_) => 2,
            Kind::Dots(_) | Kind::Balls(_) => 1,
            _ => 0,
        };
        ensure!(EACH == right, "one of this kind has {right} corners, not {EACH}");
        Ok(Some(Form {
            kind,
            low,
            high,
            shape: None,
        }))
    }
}

/// The boxes of a tree as the card reads them, and a box around all of them with a little room. None when there is nothing in it.
pub(crate) fn boxes_of(tree: &Tree) -> Option<(Vec<Inside>, [V3; 2])> {
    let boxes: Vec<_> = tree.steps().collect();
    let all = boxes.first()?;
    let long = (0..3).map(|k| all.high[k] - all.low[k]).fold(0.0, f32::max);
    if !long.is_finite() {
        return None;
    }
    // a flat one still has an inside for a ray to come into
    let more = long * 1e-4 + 1e-3;
    let mut inside: Vec<_> = boxes
        .iter()
        .map(|b| Inside {
            low: b.low,
            outer: 0,
            high: b.high,
            items: b.first << 3 | b.many,
            one: b.first,
            apart: f32::MAX,
        })
        .collect();
    for (i, b) in boxes.iter().enumerate().filter(|(_, b)| b.many == 0) {
        let two = [i + 1, b.first as usize];
        let middle = |i: usize, k: usize| boxes[i].low[k] + boxes[i].high[k];
        // the next one is the lower one along the side they were parted by
        let apart = |k: &usize| middle(two[1], *k) - middle(two[0], *k);
        let side = (0..3)
            .max_by(|a, b| apart(a).total_cmp(&apart(b)))
            .expect("three sides");
        inside[i].outer |= side as u32;
        two.iter().for_each(|two| inside[*two].outer |= (i as u32) << 2);
    }
    Some((inside, [all.low.map(|x| x - more), all.high.map(|x| x + more)]))
}

/// Which of all in a box stands for the others, seen from so far away that it is thicker than they lie apart. `line`: the ends of each, and how far
/// any part of it is from the line between them.
pub(crate) fn stand_ins(tree: &Tree, inside: &mut [Inside], line: impl Fn(u32) -> ([V3; 2], f32)) {
    let boxes: Vec<_> = tree.steps().collect();
    // no part of a line is farther from another one than its ends are
    let far = |from: u32, to: u32| {
        let to = line(to).0;
        line(from).0.map(|p| off_line(p, to)).into_iter().fold(0.0, f32::max)
    };
    for (i, b) in boxes.iter().enumerate().rev() {
        // what stands for each part of it, and how far that is from the part
        let parts: Vec<(u32, f32)> = match b.many {
            0 => [i + 1, b.first as usize]
                .map(|k| (inside[k].one, inside[k].apart))
                .into(),
            many => (b.first..b.first + many).map(|k| (k, line(k).1)).collect(),
        };
        // nor is anything in the box farther than its corners are
        let corner = |i: u32| std::array::from_fn(|k| if i >> k & 1 == 0 { b.low[k] } else { b.high[k] });
        let apart = |one: u32| {
            let to_parts = parts.iter().map(|(k, more)| far(*k, one) + more).fold(0.0, f32::max);
            let to_corners = (0..8).map(|i| off_line(corner(i), line(one).0)).fold(0.0, f32::max);
            to_parts.min(to_corners)
        };
        let all = parts.iter().map(|(one, _)| (*one, apart(*one)));
        let best = all.min_by(|a, b| a.1.total_cmp(&b.1)).expect("no box is empty");
        (inside[i].one, inside[i].apart) = best;
    }
}

/// Whether each side of a triangle has another one that goes the other way along it. By places, as what is flat or has a seam has several
/// points in one. All sides that cancel out add up to 0, and others don't but for one chance in 2^64.
fn is_closed<const EACH: usize>(points: &[Point], corners: &[[u32; EACH]]) -> bool {
    use std::hash::BuildHasher;
    let sure = std::collections::hash_map::RandomState::new();
    let place = |c: u32| points[c as usize].at.map(|x| (x + 0.0).to_bits());
    let side = |from: [u32; 3], to: [u32; 3]| match from.cmp(&to) {
        std::cmp::Ordering::Less => sure.hash_one((from, to)),
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => sure.hash_one((to, from)).wrapping_neg(),
    };
    let all = corners.iter().map(|c| {
        let sides = (0..EACH).map(|k| side(place(c[k]), place(c[(k + 1) % EACH])));
        sides.fold(0, u64::wrapping_add)
    });
    all.fold(0, u64::wrapping_add) == 0
}

impl Plain {
    /// Whether a place in the form's own space is inside of it: by the angle that all its triangles cover from there, or how far its balls
    /// are. Only of one that is `closed`.
    pub(crate) fn holds(&self, p: V3, are_balls: bool) -> bool {
        let point = |c: &u32| &self.points[*c as usize];
        if are_balls {
            return self
                .corners
                .iter()
                .map(point)
                .any(|b| long(sub(p, b.at)) < f32::from_bits(b.up));
        }
        let all = self.corners.as_chunks::<3>().0.iter().map(|c| {
            let [a, b, c]: [[f64; 3]; 3] =
                std::array::from_fn(|k| std::array::from_fn(|i| f64::from(point(&c[k]).at[i]) - f64::from(p[i])));
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let long = |a: [f64; 3]| dot(a, a).sqrt();
            let all = a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
            let (x, y, z) = (long(a), long(b), long(c));
            2.0 * all.atan2(x * y * z + dot(a, b) * z + dot(b, c) * x + dot(c, a) * y)
        });
        all.sum::<f64>().abs() > 2.0 * std::f64::consts::PI
    }
}

/// How far a place is from the line between two others.
pub(crate) fn off_line(p: V3, [a, b]: [V3; 2]) -> f32 {
    let (along, to) = (sub(b, a), sub(p, a));
    let share = (dot(along, to) / dot(along, along).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    long(sub(to, scale(along, share)))
}

/// Where a plain form lies on the card. It stays there as long as one of these does.
#[derive(Clone)]
pub(crate) struct PlainThere {
    /// Of its record.
    pub at: u64,
    /// If it is triangles that the ray hardware knows.
    pub tree: Option<Arc<TriangleTree>>,
    /// Small ones that came with it share these.
    _held: Arc<[Buffer; 5]>,
    /// This one's own, to tell who still has it.
    used: Arc<()>,
}

/// All plain forms that are on the card.
#[derive(Default)]
pub(crate) struct Plains {
    /// By where each form is kept.
    known: HashMap<usize, (Arc<Form>, PlainThere)>,
}

impl Plains {
    /// Puts these on the card, those that are not there yet, and lets go of all others. Gives one for each that is plain.
    pub fn ready(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        forms: &[Arc<Form>],
    ) -> Result<Vec<Option<PlainThere>>> {
        let mut old = std::mem::take(&mut self.known);
        let (mut new, mut seen) = (vec![], HashSet::new());
        for form in forms.iter().filter(|f| f.kind.plain().is_some()) {
            let at = key(form);
            match old.remove(&at) {
                Some(there) => drop(self.known.insert(at, there)),
                None if self.known.contains_key(&at) => {}
                None if seen.insert(at) => new.push(form),
                None => {}
            }
        }
        // first, or the card has to hold both. What is picked comes alone, and the others of its scene are still shown: they stay known
        old.retain(|_, (_, there)| Arc::strong_count(&there.used) > 1);
        // What came together goes together: a large one comes alone, or a small one beside it would keep it on the card.
        let (large, small): (Vec<_>, Vec<_>) = new.into_iter().partition(|f| bytes(f) >= TOGETHER);
        let mut loads: Vec<Vec<&Arc<Form>>> = large.into_iter().map(|f| vec![f]).collect();
        let mut room = 0;
        for form in small {
            if room < bytes(form) {
                loads.push(vec![]);
                room = TOGETHER;
            }
            room -= bytes(form);
            loads.last_mut().expect("the first had no room").push(form);
        }
        for load in loads {
            let there = sent_there(card, turns, &load)?;
            let load = load.into_iter().zip(there);
            self.known.extend(load.map(|(f, there)| (key(f), (f.clone(), there))));
        }
        self.known.extend(old);
        let there = |form| self.known.get(&key(form)).map(|(_, there)| there.clone());
        Ok(forms.iter().map(there).collect())
    }

    pub fn bytes(&self) -> u64 {
        let all = || self.known.values().map(|(_, there)| there);
        let trees = all().filter_map(|t| t.tree.as_ref()).map(|t| t.bytes()).sum::<u64>();
        let held: HashMap<_, _> = all().map(|t| (Arc::as_ptr(&t._held), &t._held)).collect();
        trees + held.values().flat_map(|h| h.iter()).map(Buffer::bytes).sum::<u64>()
    }
}

fn key(form: &Arc<Form>) -> usize {
    Arc::as_ptr(form).addr()
}

fn bytes(form: &Form) -> usize {
    let of = |p: &Plain| {
        size_of_val(&*p.points) + size_of_val(&*p.corners) + size_of_val(&*p.boxes) + size_of_val(&*p.columns)
    };
    form.kind.plain().map_or(0, of)
}

/// Puts plain forms on the card together.
pub(crate) fn sent_there(card: &Arc<Card>, turns: &mut Turns, forms: &[&Arc<Form>]) -> Result<Vec<PlainThere>> {
    let plain: Vec<&Plain> = forms.iter().filter_map(|f| f.kind.plain()).collect();
    let points: Vec<&[u8]> = plain.iter().map(|p| bytemuck::cast_slice(&p.points)).collect();
    let corners: Vec<&[u8]> = plain.iter().map(|p| bytemuck::cast_slice(&p.corners)).collect();
    let boxes: Vec<&[u8]> = plain.iter().map(|p| bytemuck::cast_slice(&p.boxes)).collect();
    let columns: Vec<&[u8]> = plain.iter().map(|p| bytemuck::cast_slice(&p.columns)).collect();
    let [points, corners, boxes, columns] = [&points, &corners, &boxes, &columns].map(|all| sent_all(card, turns, all));
    let (points, corners, boxes, columns) = (points?, corners?, boxes?, columns?);
    let mut next = [&points, &corners, &boxes, &columns].map(|b| b.address());
    let mut tables = Vec::with_capacity(plain.len());
    for p in &plain {
        tables.push(PlainOnCard {
            points: next[0],
            corners: next[1],
            boxes: next[2],
            columns: next[3],
            boxes_many: p.boxes.len() as u32,
            columns_many: p.columns.len() as u32 / p.told.max(1),
        });
        next[0] += size_of_val(&*p.points) as u64;
        next[1] += size_of_val(&*p.corners) as u64;
        next[2] += size_of_val(&*p.boxes) as u64;
        next[3] += size_of_val(&*p.columns) as u64;
    }
    let records = sent(card, turns, bytemuck::cast_slice(&tables))?;
    let mut trees: Vec<Option<Arc<TriangleTree>>> = vec![None; plain.len()];
    let mut triangles = vec![];
    for (i, ((form, plain), table)) in forms.iter().zip(&plain).zip(&tables).enumerate() {
        if matches!(form.kind, Kind::Triangles(_)) && card.asks_rays() {
            triangles.push((
                i,
                Triangles {
                    points: table.points,
                    many_points: plain.points.len() as u32,
                    corners: table.corners,
                    many: plain.corners.len() as u32 / 3,
                },
            ));
        }
    }
    let mut left = &triangles[..];
    while !left.is_empty() {
        let mut much = 0;
        let fit = left.iter().take(TREES).take_while(|(_, t)| {
            much += t.many;
            much <= TRIANGLES
        });
        let (now, rest) = left.split_at(fit.count().max(1));
        let of: Vec<Triangles> = now.iter().map(|(_, t)| *t).collect();
        let mut work = turns
            .begin(Duration::MAX)?
            .context("the graphics card did not finish")?;
        let made = TriangleTree::all(card, &mut work, &of)?;
        work.send()?;
        now.iter()
            .zip(made)
            .for_each(|((i, _), tree)| trees[*i] = Some(Arc::new(tree)));
        left = rest;
    }
    let first = records.address();
    let held = Arc::new([points, corners, boxes, columns, records]);
    let there = |(i, tree)| PlainThere {
        at: first + (i * size_of::<PlainOnCard>()) as u64,
        tree,
        _held: held.clone(),
        used: Arc::default(),
    };
    Ok(trees.into_iter().enumerate().map(there).collect())
}

/// How thick lines and dots are: half as wide, in meters, near the eye and more with each meter from it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wires {
    pub wide: f32,
    pub grows: f32,
}

impl Wires {
    /// A dot is so much thicker than a line: `DOT` in shaders/shapes.slang.
    const DOT: f32 = 1.5;

    /// A line is two pixels wide, and a little more in a large picture.
    pub fn of(view: &View, size: [u32; 2]) -> Wires {
        Wires::wide_as(view, size, view.pixel_wide(size))
    }

    /// As thick as the boxes of a subject have room for, so that they needn't be made anew whenever a hand zooms: with perspective for
    /// every view up to a very wide one, without for one that shows four times as much.
    pub fn roomy(view: &View, size: [u32; 2]) -> Wires {
        let pixel = view.pixel_wide(size);
        let roomy = match view.kind {
            Projection::Flat { .. } => 4.0 * pixel,
            _ => pixel.max(3.0 / f64::from(size[1])),
        };
        Wires::wide_as(view, size, roomy)
    }

    fn wide_as(view: &View, size: [u32; 2], pixel: f64) -> Wires {
        let half = ((f64::from(size[1]) / 1400.0).max(1.0) * pixel) as f32;
        match view.kind {
            Projection::Flat { .. } => Wires { wide: half, grows: 0.0 },
            _ => Wires { wide: 0.0, grows: half },
        }
    }

    pub fn holds(&self, other: &Wires) -> bool {
        other.wide <= self.wide && other.grows <= self.grows
    }

    /// No line or dot in a box around the middle that a subject is counted from is thicker, wherever the eye is that belongs to it.
    pub fn most(&self, [low, high]: [V3; 2]) -> f32 {
        let far: V3 = std::array::from_fn(|k| low[k].abs().max(high[k].abs()));
        self.at_most(far.iter().map(|x| x * x).sum::<f32>().sqrt() + View::OFF_MIDDLE)
    }

    /// The same for one that is so far from the eye.
    pub fn at_most(&self, far: f32) -> f32 {
        Wires::DOT * (self.wide + self.grows * far)
    }
}
