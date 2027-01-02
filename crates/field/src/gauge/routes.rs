// SPDX-License-Identifier: GPL-3.0-or-later
//! The ways from a finished shape down to the solids it is made of. A side of a solid, followed along such a way, is a plain
//! function of the place, also where the shape itself has long been cut away: that is what edges and corners are worked out from.

use std::sync::Arc;

use super::{Face, Gauge, Group, Node, P3, Probe, Which};
use crate::leaf::Leaf;
use crate::vec3::{dot, sub};

/// More solids at one place are not looked at. Only a shape made of itself again and again comes there.
const MOST: usize = 4096;

/// How one solid gets into the shape: each node on the way from the finished shape down, and which of the shapes it is made of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Route {
    way: Vec<(u32, u32)>,
    pub leaf: u32,
}

/// A place as a solid on some way sees it.
pub(crate) struct Back {
    pub at: P3,
    /// The value of the shape there is `by` times that of the solid, plus `plus`.
    pub by: f64,
    pub plus: f64,
    /// The place is on the side of all mirrors that this way is for.
    pub here: bool,
}

/// What took the thing away that a name stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The node of this id makes no such solid in this shape.
    Solid(Arc<str>),
    /// The solid has no such side.
    Side(Face),
    /// This step doesn't make that many copies, or is not there.
    Copy(Arc<str>, Which),
    /// They are all there but don't meet.
    Apart,
}

impl Probe<'_> {
    /// What the face is called that a place on the surface lies on.
    pub fn face(&mut self, p: P3) -> Option<Face> {
        let (v, who) = self.owner(p);
        let near = self.of.routes(p, 2.0 * v.abs() + 1e-6 * self.of.long());
        let route = near
            .into_iter()
            .find(|r| r.leaf == who.leaf && self.of.copy(r) == who.copy)?;
        Some(self.of.name(&route, self.of.leaf(&route).side_at(who.at)))
    }
}

impl Gauge {
    /// The longest side of the box around it, at most a kilometer.
    pub(crate) fn long(&self) -> f64 {
        let [low, high] = self.hold;
        (0..3).fold(0.0, |a: f64, i| a.max(high[i] - low[i])).min(1e3)
    }

    /// The ways to all solids whose surface comes within `d` of a place, and perhaps some more.
    pub(crate) fn routes(&self, p: P3, d: f64) -> Vec<Route> {
        let mut all = vec![];
        let near = |solid: &Leaf, p, d| solid.value(p).abs() <= d;
        self.go(&near, self.root, p, d, &mut vec![], &mut all);
        all
    }

    /// Whether a bevel has a say within `d` of a place. Perhaps also when none has.
    pub fn has_bevel_near(&self, p: P3, d: f64) -> bool {
        let mut all = vec![];
        self.go(&Leaf::is_bevel_near, self.root, p, d, &mut vec![], &mut all);
        !all.is_empty()
    }

    fn go(
        &self,
        near: &dyn Fn(&Leaf, P3, f64) -> bool,
        node: usize,
        p: P3,
        d: f64,
        way: &mut Vec<(u32, u32)>,
        all: &mut Vec<Route>,
    ) {
        if all.len() >= MOST {
            return;
        }
        let mut next = |to: usize, choice: u32, p: P3, d: f64| {
            way.push((node as u32, choice));
            // shapes in shapes can be deeper than a thread has room for
            match way.len() % 64 {
                0 => stacker::maybe_grow(1 << 18, 1 << 22, || self.go(near, to, p, d, way, all)),
                _ => self.go(near, to, p, d, way, all),
            }
            way.pop();
        };
        match &self.nodes[node] {
            Node::Nothing => {}
            Node::Leaf(leaf, solid) => {
                if near(solid, p, d) {
                    let (way, leaf) = (way.clone(), *leaf);
                    all.push(Route { way, leaf });
                }
            }
            Node::Placed(f, of) => next(*of, 0, f.inside(p), d / f.size),
            Node::Material(of, _) | Node::Inside(of, _) => next(*of, 0, p, d),
            // it is not known how far these move a surface
            Node::Tiles(of, _) => next(*of, 0, p, f64::INFINITY),
            Node::Drawn(a, b, _, around) => {
                next(*a, 0, p, d);
                if around.least(p, 0.0) <= d {
                    next(*b, 1, p, d);
                }
            }
            Node::Between(a, b, ..) => [a, b]
                .into_iter()
                .zip(0..)
                .for_each(|(of, i)| next(*of, i, p, f64::INFINITY)),
            Node::Offset(of, by) => next(*of, 0, p, d + by.abs()),
            Node::Relief(of, _, depth, _) => next(*of, 0, p, d + depth.abs()),
            Node::Shell(of, half) => (0..2).for_each(|i| next(*of, i, p, d + half)),
            Node::Mirror(of, axis, ..) => {
                for (i, sign) in [(0, 1.0), (1, -1.0)] {
                    if p[*axis] * sign >= -d {
                        let mut q = p;
                        q[*axis] *= sign;
                        next(*of, i, q, d);
                    }
                }
            }
            Node::Deform(of, deform, _) => {
                let mut first = None;
                let [_, most] = deform.back(p, d.min(1e6), &mut |q, d| {
                    first.get_or_insert((q, d));
                });
                let (q, far) = first.unwrap_or((p, d * most));
                next(*of, 0, q, far + deform.height());
            }
            Node::Matrix(of, at, back, least) => {
                let to = sub(p, *at);
                next(*of, 0, back.map(|r| dot(to, r)), d / least);
            }
            Node::Least(group) => self.go_all(group, 0, p, d, &mut next),
            Node::Without(a, cuts) => {
                next(*a, 0, p, d);
                self.go_all(cuts, 1, p, d, &mut next);
            }
            Node::Chain(a, steps) => {
                next(*a, 0, p, d);
                for (step, i) in steps.iter().zip(1..) {
                    if step.around.least(p, 0.0) <= d {
                        next(step.node, i, p, d);
                    }
                }
            }
        }
    }

    fn go_all(&self, group: &Group, first: u32, p: P3, d: f64, next: &mut dyn FnMut(usize, u32, P3, f64)) {
        let mut look = |i: u32| {
            let item = &group.items[i as usize];
            if item.around.least(p, 0.0) <= d {
                match &item.spot {
                    Some(copy) => next(item.node, first + i, copy.at.inside(p), d / copy.at.size),
                    None => next(item.node, first + i, p, d),
                }
            }
        };
        group.rest.iter().for_each(|i| look(*i));
        let far = |low, high| {
            let grows = group.grows;
            super::Around { low, high, grows }.least(p, 0.0)
        };
        group.tree.search(d.next_up(), far, |i, most| {
            look(group.sorted[i as usize]);
            most
        });
    }

    /// Where the solid at the end of a way has a place of the shape.
    pub(crate) fn back(&self, route: &Route, p: P3) -> Back {
        let (mut at, mut by, mut plus, mut here) = (p, 1.0, 0.0, true);
        for (node, choice) in &route.way {
            match &self.nodes[*node as usize] {
                Node::Placed(f, _) => (at, by) = (f.inside(at), by * f.size),
                Node::Offset(_, more) => plus -= by * more,
                Node::Shell(_, half) => {
                    plus -= by * half;
                    if *choice == 1 {
                        by = -by;
                    }
                }
                Node::Mirror(_, axis, ..) => {
                    if *choice == 1 {
                        at[*axis] = -at[*axis];
                    }
                    here &= at[*axis] >= 0.0;
                }
                Node::Deform(_, deform, _) => {
                    let mut first = None;
                    deform.back(at, 0.0, &mut |q, _| {
                        first.get_or_insert(q);
                    });
                    at = first.unwrap_or(at);
                }
                Node::Matrix(_, middle, back, least) => {
                    let to = sub(at, *middle);
                    (at, by) = (back.map(|r| dot(to, r)), by * least);
                }
                Node::Least(group) | Node::Without(_, group) => {
                    if let Some(item) = self.item(*node, *choice, group) {
                        if let Some(copy) = &item.spot {
                            (at, by) = (copy.at.inside(at), by * copy.at.size);
                        }
                        if matches!(self.nodes[*node as usize], Node::Without(..)) {
                            by = -by; // what is cut out is outside
                        }
                    }
                }
                _ => {}
            }
        }
        Back { at, by, plus, here }
    }

    /// Whether something on a way makes planes round.
    pub(crate) fn bends(&self, route: &Route) -> bool {
        let bends = |node: &Node| {
            matches!(
                node,
                Node::Deform(..) | Node::Relief(..) | Node::Tiles(..) | Node::Between(..)
            )
        };
        route.way.iter().any(|(node, _)| bends(&self.nodes[*node as usize]))
    }

    /// Which of a group a way takes. None for what the group is cut from.
    fn item<'a>(&self, node: u32, choice: u32, group: &'a Group) -> Option<&'a super::Item> {
        let first = u32::from(matches!(self.nodes[node as usize], Node::Without(..)));
        group.items.get(choice.checked_sub(first)? as usize)
    }

    /// The steps that copied the solid on a way, from the solid outward: the number of the step, the copy, and both in one.
    fn taken(&self, route: &Route) -> impl Iterator<Item = (u32, i64, u64)> {
        route.way.iter().rev().filter_map(|(node, choice)| {
            let copy = match &self.nodes[*node as usize] {
                Node::Mirror(_, _, copy, by) => (*by, i64::from(*choice), if *choice == 1 { *copy } else { 0 }),
                Node::Least(group) | Node::Without(_, group) => {
                    let copy = self.item(*node, *choice, group)?.spot?;
                    (copy.by, copy.id, copy.copy)
                }
                _ => return None,
            };
            (copy.1 != 0 || self.copied[copy.0 as usize].1).then_some(copy)
        })
    }

    /// As [`super::Owner::copy`] has it.
    pub(crate) fn copy(&self, route: &Route) -> u64 {
        self.taken(route).fold(0, |all, (.., copy)| all.wrapping_add(copy))
    }

    /// Whether two solids were made by the same step.
    pub(crate) fn is_one_step(&self, a: u32, b: u32) -> bool {
        self.leaves[a as usize] == self.leaves[b as usize]
    }

    pub(crate) fn leaf(&self, route: &Route) -> &Leaf {
        self.solid(route.leaf)
    }

    /// A solid by its place in the list of them.
    pub(crate) fn solid(&self, leaf: u32) -> &Leaf {
        match &self.nodes[self.places[leaf as usize] as usize] {
            Node::Leaf(_, leaf) => leaf,
            _ => unreachable!("a solid stays where it was put"),
        }
    }

    /// A place as the solid on a way has it, told from the solid's own axes.
    pub(crate) fn rest(&self, route: &Route, at: P3) -> P3 {
        let (off, ways) = (self.offs[route.leaf as usize], self.leaf(route).ways());
        let mut all = off;
        (0..3).for_each(|k| all[ways[k]] = at[k] + off[ways[k]]);
        all
    }

    /// The other way round.
    pub(crate) fn lies_at(&self, route: &Route, rest: P3) -> P3 {
        let own = sub(rest, self.offs[route.leaf as usize]);
        self.leaf(route).ways().map(|k| own[k])
    }

    /// Which of the solids of its node a solid is.
    fn number(&self, leaf: u32) -> u32 {
        let by = &self.leaves[leaf as usize];
        self.leaves[..leaf as usize].iter().filter(|b| *b == by).count() as u32
    }

    /// What a side of the solid on a way is called.
    pub(crate) fn name(&self, route: &Route, side: u32) -> Face {
        self.called(route, self.leaf(route).side_name(side))
    }

    pub(crate) fn called(&self, route: &Route, side: String) -> Face {
        let copies = self.taken(route);
        Face {
            by: self.leaves[route.leaf as usize].clone(),
            solid: self.number(route.leaf),
            side,
            copies: copies
                .map(|(by, id, _)| (self.copied[by as usize].0.clone(), Which::Copy(id)))
                .collect(),
        }
    }

    /// All ways to the solid that a name speaks of, and the sides it can mean there: see [`Leaf::named`].
    pub(crate) fn find(&self, face: &Face) -> Result<(Vec<Route>, Vec<Vec<u32>>), Gone> {
        let mut own = (0..).zip(&self.leaves).filter(|(_, by)| **by == face.by);
        let leaf = own
            .nth(face.solid as usize)
            .ok_or_else(|| Gone::Solid(face.by.clone()))?
            .0;
        let sides = self.solid(leaf).named(&face.side);
        if sides.is_empty() {
            return Err(Gone::Side(face.clone()));
        }
        // what is made of it: everything comes after what it is made from
        let mut holds = vec![false; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            let mut has = i == self.places[leaf as usize] as usize;
            node.from(&mut |of| has |= holds[of]);
            holds[i] = has;
        }
        let mut routes = vec![];
        if holds[self.root] {
            self.down(self.root, &holds, leaf, &face.copies, &mut vec![], &mut routes);
        }
        if !routes.is_empty() {
            return Ok((routes, sides));
        }
        if !holds[self.root] {
            return Err(Gone::Solid(face.by.clone()));
        }
        Err(match face.copies.last() {
            Some((by, i)) => Gone::Copy(by.clone(), *i),
            None => Gone::Solid(face.by.clone()),
        })
    }

    /// The ways to all solids there are, and whether these are all: no more than `most` are given.
    pub(crate) fn all_routes(&self, most: usize) -> (Vec<Route>, bool) {
        let mut all = vec![];
        self.each(self.root, most, &mut vec![], &mut all);
        let whole = all.len() <= most;
        all.truncate(most);
        (all, whole)
    }

    fn each(&self, node: usize, most: usize, way: &mut Vec<(u32, u32)>, all: &mut Vec<Route>) {
        if all.len() > most {
            return;
        }
        let mut next = |to: usize, choice: u32| {
            way.push((node as u32, choice));
            match way.len() % 64 {
                0 => stacker::maybe_grow(1 << 18, 1 << 22, || self.each(to, most, way, all)),
                _ => self.each(to, most, way, all),
            }
            way.pop();
        };
        match &self.nodes[node] {
            Node::Leaf(leaf, _) => {
                let (way, leaf) = (way.clone(), *leaf);
                all.push(Route { way, leaf });
            }
            Node::Shell(of, _) | Node::Mirror(of, ..) => (0..2).for_each(|i| next(*of, i)),
            other => {
                let mut i = 0;
                other.from(&mut |of| {
                    next(of, i);
                    i += 1;
                });
            }
        }
    }

    /// Whether nothing on a way bends the solid at its end: then straight lines stay straight.
    pub(crate) fn is_straight(&self, route: &Route) -> bool {
        let bends = |node: &Node| matches!(node, Node::Deform(..));
        !route.way.iter().any(|(node, _)| bends(&self.nodes[*node as usize]))
    }

    /// Every way down to a solid that goes through these copies, the outermost last. Where they say nothing it goes through the
    /// first, or where the copies have ids, through all.
    fn down(
        &self,
        node: usize,
        holds: &[bool],
        leaf: u32,
        copies: &[(Arc<str>, Which)],
        way: &mut Vec<(u32, u32)>,
        all: &mut Vec<Route>,
    ) {
        if all.len() >= MOST {
            return;
        }
        // which copy of this step, and what is left of the name below it
        let named = |by: u32| match (copies.split_last(), &self.copied[by as usize]) {
            (Some(((name, which), rest)), (step, _)) if name == step => (*which, rest),
            (_, (_, true)) => (Which::Every, copies),
            _ => (Which::Copy(0), copies),
        };
        let is_it = |which: Which, id: i64| which == Which::Every || which == Which::Copy(id);
        let mut next = |to: usize, choice: u32, copies: &[(Arc<str>, Which)]| {
            if !holds[to] {
                return;
            }
            way.push((node as u32, choice));
            match way.len() % 64 {
                0 => stacker::maybe_grow(1 << 18, 1 << 22, || self.down(to, holds, leaf, copies, way, all)),
                _ => self.down(to, holds, leaf, copies, way, all),
            }
            way.pop();
        };
        let mut each = |group: &Group, first: u32| {
            for (item, i) in group.items.iter().zip(first..) {
                match &item.spot {
                    Some(copy) => {
                        let (wanted, rest) = named(copy.by);
                        if is_it(wanted, copy.id) {
                            next(item.node, i, rest);
                        }
                    }
                    None => next(item.node, i, copies),
                }
            }
        };
        match &self.nodes[node] {
            Node::Leaf(id, _) => {
                if *id == leaf && copies.is_empty() {
                    let way = way.clone();
                    all.push(Route { way, leaf });
                }
            }
            Node::Least(group) => each(group, 0),
            Node::Without(a, cuts) => {
                each(cuts, 1);
                next(*a, 0, copies);
            }
            Node::Mirror(of, .., by) => {
                let (wanted, rest) = named(*by);
                (0..2)
                    .filter(|i| is_it(wanted, i64::from(*i)))
                    .for_each(|i| next(*of, i, rest));
            }
            Node::Shell(of, _) => (0..2).for_each(|i| next(*of, i, copies)),
            Node::Chain(a, steps) => {
                next(*a, 0, copies);
                steps.iter().zip(1..).for_each(|(step, i)| next(step.node, i, copies));
            }
            other => {
                let mut i = 0;
                other.from(&mut |of| {
                    next(of, i, copies);
                    i += 1;
                });
            }
        }
    }
}
