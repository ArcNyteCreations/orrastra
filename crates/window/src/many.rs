// SPDX-License-Identifier: GPL-3.0-or-later
//! Many points, edges and faces at once with the Shape tool: what a box, a lasso or the brush takes, the rules that begin under the
//! pointer, and their keys. What the rules do is in the core.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use orrastra_core::{Ask, Job, Known, Look, Nets, On, Outline, PickParts, command};
use orrastra_field::{Eye, Face, Handle, HandleKind, Kinds, Reached};
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, V3, Value};
use orrastra_tools::PART_KEYS;
use orrastra_ui::{Ui, theme as t};
use orrastra_view::{Part, Parts, Region};

use crate::Inside;
use crate::grab::{Found, anchor_of, part_of};
use crate::picking::Spot;
use crate::view::eye_of;
use orrastra_tools::eye_in;

/// So many edges or points in one piece of the work, and so many faces.
const LINES: usize = 1000;
const FACES: usize = 500;
/// An edge is looked at in so many places at most, to see whether something hides it.
const PLACES: usize = 24;
/// Rays this way and that over the region, for faces that none of their known places shows.
const RAYS: usize = 16;
const ROWS: usize = 4; // in one piece of the work

/// What a region means for one shape.
struct Sweep {
    spot: Spot,
    region: Region,
    wholly: bool,
    /// Hidden ones too.
    through: bool,
    part: Arc<Part>,
    known: Arc<Known>,
    eye: Eye,
    /// What can hide it.
    others: Vec<Arc<Part>>,
    /// The person has put these out of the way.
    away: HashSet<(Handle, u32)>,
}

/// What a region has of an edge.
#[derive(Clone, Copy, PartialEq)]
enum Has {
    Nothing,
    /// Some of it, but all that is in there is hidden.
    Hidden,
    Seen,
}

impl Sweep {
    /// Where a place of the shape is in the view. None behind the eye.
    fn place(&self, p: V3) -> Option<[f64; 2]> {
        let ahead: f64 = (0..3).map(|i| (p[i] - self.eye.from[i]) * self.eye.ahead[i]).sum();
        let is_ahead = self.eye.flat || ahead > 1e-6;
        is_ahead.then(|| self.eye.sees(p).map(|x| x * self.spot.point))
    }

    /// Whether other objects leave this place to be seen.
    fn is_free(&self, p: V3) -> bool {
        if self.others.is_empty() {
            return true;
        }
        let at = self.part.place.point(p);
        let [x, y, _] = self.spot.camera.place(at);
        let [from, way] = self.spot.camera.ray([x, y]);
        let far: f64 = (0..3).map(|i| (at[i] - from[i]) * way[i]).sum();
        let least = far - 2.0 * self.spot.point * self.spot.camera.half_at(at);
        let hides = |o: &Arc<Part>| o.hit(from, way, [0.0; 2]).is_some_and(|hit| hit < least);
        !self.others.iter().any(hides)
    }

    /// Whether a flat face looks away from the eye. None when it is round.
    fn looks_away(&self, face: u32) -> Option<bool> {
        let face = &self.known.net.faces[face as usize];
        let (p, out) = (face.is.at, face.is.out[0]);
        let to = if self.eye.flat {
            self.eye.ahead
        } else {
            std::array::from_fn(|i| p[i] - self.eye.from[i])
        };
        face.flat.then(|| (0..3).map(|i| to[i] * out[i]).sum::<f64>() >= 0.0)
    }

    fn found(&self, one: &Reached) -> Option<Anchor> {
        let is_away = || {
            let which = self.known.which(&one.handle, one.at);
            self.away.contains(&(one.handle.clone(), which))
        };
        (self.away.is_empty() || !is_away()).then(|| anchor_of(&self.part, one.clone()))
    }

    fn points(&self, some: std::ops::Range<usize>) -> Vec<Anchor> {
        let mut sight = self.known.twin.sight();
        let net = &self.known.net;
        let takes = |p: &&orrastra_field::NetPoint| {
            let is_in = self.place(p.is.at).is_some_and(|at| self.region.has(at));
            if !is_in || self.through {
                return is_in;
            }
            let mut faces = p.edges.iter().flat_map(|e| net.edges[*e as usize].faces);
            !faces.all(|f| self.looks_away(f) == Some(true)) && sight.sees(&self.eye, p.is.at) && self.is_free(p.is.at)
        };
        let all = net.points[some].iter().filter(takes);
        all.filter_map(|p| self.found(&p.is)).collect()
    }

    fn edges(&self, some: std::ops::Range<usize>) -> Vec<Has> {
        let mut sight = self.known.twin.sight();
        let view = eye_of(&self.spot.camera);
        let mut one = |edge: &orrastra_field::NetEdge| {
            let world = |w: &[V3]| [self.part.place.point(w[0]), self.part.place.point(w[1])];
            if !self
                .region
                .takes_lines(&view, edge.line.windows(2).map(world), self.wholly)
            {
                return Has::Nothing;
            }
            if self.through {
                return Has::Seen;
            }
            if edge.faces.iter().all(|f| self.looks_away(*f) == Some(true)) {
                return Has::Hidden;
            }
            // places along it, those in the region from the middle outward. One for every few pixels is enough
            let long: f64 = edge.long().max(1e-300);
            let ends = |w: &[V3]| self.place(w[0]).zip(self.place(w[1]));
            let wide = |w: &[V3]| ends(w).map_or(f64::INFINITY, |([a, b], [c, d])| (a - c).hypot(b - d));
            let on_screen = edge.line.windows(2).map(wide).sum::<f64>() / self.spot.point;
            let most = ((on_screen / 4.0).ceil() as usize).clamp(1, PLACES);
            let mut places: Vec<V3> = vec![];
            for fine in [1, 16] {
                let step = long / (most * fine) as f64;
                for w in edge.line.windows(2) {
                    let to: V3 = std::array::from_fn(|i| w[1][i] - w[0][i]);
                    let far = to.iter().map(|x| x * x).sum::<f64>().sqrt();
                    let many = (far / step).ceil().max(1.0) as usize;
                    let on = (0..many).map(|k| (k as f64 + 0.5) / many as f64);
                    let on = on.map(|k| -> V3 { std::array::from_fn(|i| w[0][i] + k * to[i]) });
                    places.extend(on.filter(|p| self.place(*p).is_some_and(|at| self.region.has(at))));
                }
                if !places.is_empty() {
                    break; // a small region needs smaller steps
                }
            }
            let few = places.len().div_ceil(most).max(1);
            let middle = places.len() / 2;
            let (before, after) = places.split_at(middle);
            let mut order = after.iter().chain(before).step_by(few);
            match order.any(|p| sight.sees(&self.eye, *p) && self.is_free(*p)) {
                true => Has::Seen,
                false => Has::Hidden,
            }
        };
        self.known.net.edges[some].iter().map(&mut one).collect()
    }

    fn faces(&self, some: std::ops::Range<usize>, edges: &[Has], met: &HashSet<Face>) -> Vec<Anchor> {
        let mut sight = self.known.twin.sight();
        let takes = |face: &&orrastra_field::NetFace| {
            let is_in = |p: V3| self.place(p).is_some_and(|at| self.region.has(at));
            let own = || face.edges.iter().map(|e| edges[*e as usize]);
            if self.wholly && !(own().all(|e| e != Has::Nothing) && face.spots.iter().all(|s| is_in(s[0]))) {
                return false;
            }
            let away = face.edges.first().and_then(|e| {
                let sides = self.known.net.edges[*e as usize].faces;
                let own = sides
                    .into_iter()
                    .find(|f| std::ptr::eq(&self.known.net.faces[*f as usize], *face));
                self.looks_away(own?)
            });
            if away == Some(true) && !self.through {
                return false;
            }
            // of a flat face that looks here one sees what lies along a seen edge
            own().any(|e| e == Has::Seen && (self.through || away.is_some()))
                || face
                    .spots
                    .iter()
                    .any(|[p, _]| is_in(*p) && (self.through || sight.sees(&self.eye, *p) && self.is_free(*p)))
                || met.contains(&face.is.handle.of[0])
        };
        let all = self.known.net.faces[some].iter().filter(takes);
        all.filter_map(|f| self.found(&f.is)).collect()
    }

    /// The faces that a few rays through the region meet first.
    fn met(&self, rows: std::ops::Range<usize>) -> Vec<Face> {
        let mut sight = self.known.twin.sight();
        let [low, high] = self.region.ends();
        let part = |i: usize| (i as f64 + 0.5) / RAYS as f64;
        let at = rows.flat_map(|row| (0..RAYS).map(move |x| [x, row].map(part)));
        let at = at.map(|p| -> [f64; 2] { std::array::from_fn(|i| low[i] + p[i] * (high[i] - low[i])) });
        let at = at.filter(|p| self.region.has(*p));
        let hit = at.filter_map(|p| sight.face(&self.eye, p.map(|x| x / self.spot.point)));
        hit.filter(|(_, p)| self.is_free(*p)).map(|(face, _)| face).collect()
    }
}

impl Spot {
    /// The points, edges and faces in a part of the view, on the objects that light up now.
    pub fn parts_within(
        self,
        region: &Region,
        wholly: bool,
        through: bool,
        kinds: Kinds,
        nets: &Nets,
        job: &Arc<Job>,
    ) -> Result<Swept> {
        let view = eye_of(&self.camera);
        let all = self.parts.all.iter();
        let near = |p: &&Arc<Part>| view.bounds(p).is_some_and(|b| region.touches(b));
        let here: Vec<Arc<Part>> = all.filter(|p| self.is_shown(p) && near(p)).cloned().collect();
        let (mut found, mut on, mut partly) = (vec![], On::new(), None);
        for part in here.iter().filter(|p| self.counts(p) && self.lights(p)) {
            let Some(shape) = part.shape.shape() else { continue };
            let known = nets.of(shape, job)?;
            on.push((part.object.clone(), known.clone()));
            if known.net.partly {
                partly = Some(part.object.clone());
            }
            let others = here.iter().filter(|o| !through && !Arc::ptr_eq(o, part));
            let sweep = Arc::new(Sweep {
                eye: eye_in(&self.camera, [&part.place, &part.back], 2.0 / self.point),
                others: others.cloned().collect(),
                away: {
                    let all = self.away_on(&part.object).into_iter();
                    all.map(|a| (a.handle.clone(), known.which(&a.handle, a.at))).collect()
                },
                spot: self.clone(),
                region: region.clone(),
                part: part.clone(),
                wholly,
                through,
                known,
            });
            let net = &sweep.known.net;
            let (points, edges, faces) = (net.points.len(), net.edges.len(), net.faces.len());
            let piece = |i: usize, size: usize, all: usize| i * size..((i + 1) * size).min(all);
            if kinds.points {
                let one = sweep.clone();
                let more = job.share(points.div_ceil(LINES), move |i| Ok(one.points(piece(i, LINES, points))))?;
                found.extend(more.into_iter().flatten());
            }
            if !kinds.edges && !kinds.faces {
                continue;
            }
            let one = sweep.clone();
            let has = job.share(edges.div_ceil(LINES), move |i| Ok(one.edges(piece(i, LINES, edges))))?;
            let has: Arc<[Has]> = has.into_iter().flatten().collect();
            if kinds.edges {
                let (one, has) = (sweep.clone(), has.clone());
                let seen = move |i| {
                    let some = piece(i, LINES, edges);
                    let all = one.known.net.edges[some.clone()].iter().zip(&has[some]);
                    let all = all.filter(|(_, has)| **has == Has::Seen);
                    Ok(all.filter_map(|(e, _)| one.found(&e.is)).collect::<Vec<_>>())
                };
                found.extend(job.share(edges.div_ceil(LINES), seen)?.into_iter().flatten());
            }
            if kinds.faces {
                let one = sweep.clone();
                let met = job.share(RAYS.div_ceil(ROWS), move |i| Ok(one.met(piece(i, ROWS, RAYS))))?;
                let met: Arc<HashSet<Face>> = Arc::new(met.into_iter().flatten().collect());
                let one = sweep.clone();
                let some = move |i| Ok(one.faces(piece(i, FACES, faces), &has, &met));
                found.extend(job.share(faces.div_ceil(FACES), some)?.into_iter().flatten());
            }
        }
        Ok(Swept {
            parts: found,
            on,
            partly,
        })
    }
}

/// What is in a region.
pub(crate) struct Swept {
    pub parts: Vec<Anchor>,
    pub on: On,
    /// An object with so many solids that not all of its parts are known.
    pub partly: Option<Name>,
}

/// A rule that begins at what is under the pointer.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum FromHere {
    Loop,
    Ring,
    Linked,
    /// From the active part to this one.
    Path,
}

impl Inside {
    /// What a click with these keys asks for, with the Shape tool. None: it just picks.
    pub(crate) fn rule_of_click(&self, ui: &Ui) -> Option<(FromHere, &'static str)> {
        self.grabs()?;
        let how = if ui.input.shift { "more" } else { "new" };
        match (ui.input.alt, ui.input.ctrl, ui.input.shift) {
            (true, true, _) => Some((FromHere::Ring, how)),
            (true, false, _) => Some((FromHere::Loop, how)),
            (false, true, true) if !self.now.parts.is_empty() => Some((FromHere::Path, "more")),
            _ => None,
        }
    }

    /// Does a rule from what was found under the pointer.
    pub(crate) fn pick_from_here(&mut self, rule: FromHere, found: &[Found], how: &str) {
        let of = |kind| {
            let mut all = found.iter().filter_map(|f| f.grip.as_ref());
            all.find(|g| g.anchor.handle.kind == kind)
        };
        let (edge, face) = (of(HandleKind::Edge), of(HandleKind::Face));
        let active = self.now.parts.last().map(|p| p.handle.kind);
        let (id, part, more) = match rule {
            FromHere::Loop => ("parts_loop", edge.or(face), vec![]),
            FromHere::Ring => ("parts_ring", edge, vec![]),
            FromHere::Linked => {
                let first = found.iter().find_map(|f| f.grip.as_ref());
                ("parts_linked", first, vec![("by", Value::from("PIECE"))])
            }
            FromHere::Path => ("parts_path", active.and_then(of), vec![]),
        };
        self.picking.deep = None;
        let Some(part) = part else {
            return self.desk.note(match rule {
                FromHere::Loop | FromHere::Ring => "There is no edge under the mouse",
                _ => "There is nothing like the last picked part under the mouse",
            });
        };
        let mut given = vec![("part", part.anchor.write()), ("how", how.into())];
        if let Some(face) = face.filter(|_| rule == FromHere::Loop) {
            given.push(("side", face.anchor.write()));
        }
        let args = given.into_iter().chain(more).map(|(name, value)| (name.into(), value));
        self.desk.ask(Ask {
            id: id.into(),
            args: args.collect(),
            drag: None,
        });
    }

    /// Picks these parts. The objects that are picked stay, so that a click beside them doesn't end the work on them.
    pub(crate) fn pick_parts(&mut self, parts: Vec<Anchor>, how: &'static str) {
        // a part of another object leaves the objects from before
        let on_picked = |p: &Anchor| p.object.as_ref().is_some_and(|o| self.is_picked.contains(o));
        let stay = self.objects_stay() && parts.iter().all(on_picked);
        let mut what = PickParts::new(parts.into(), how, stay, self.now.clone());
        // one of the same name is picked: whether this is the same one or the other half of an edge that was cut apart, its shape knows
        let twice = |p: &Anchor| self.now.parts.iter().any(|o| o.name() == p.name());
        let part = what.parts.first().filter(|p| how != "new" && twice(p));
        let parts = self.parts.get();
        let shape = part.and_then(|p| parts.all.iter().find(|o| Some(&o.object) == p.object.as_ref()));
        let Some((object, shape)) = shape.and_then(|o| Some((o.object.clone(), o.shape.shape()?.clone()))) else {
            return self.desk.pick(what);
        };
        let (desk, nets) = (self.desk.clone(), self.desk.nets().clone());
        // what was asked after it waits for it
        self.picking.telling = Some(self.work_out(move |job| {
            what.on = vec![(object, nets.of(&shape, job)?)];
            desk.pick(what);
            Ok(())
        }));
    }

    pub(crate) fn objects_stay(&self) -> bool {
        self.look.stays && !self.now.picked.is_empty()
    }

    /// The keys that pick objects do it with parts while the Shape tool is in the hand, and 1, 2 and 3 turn what is picked into
    /// points, edges or faces.
    pub(crate) fn part_keys(&mut self, ui: &mut Ui) {
        let word = match self.look.only {
            Some(HandleKind::Point) => "POINT",
            Some(HandleKind::Edge) => "EDGE",
            Some(HandleKind::Face) => "FACE",
            None => "SAME",
        };
        let chosen = self.chosen.clone();
        for (of, id) in PART_KEYS {
            let Some((of, own)) = command(of).zip(command(id)) else {
                continue;
            };
            if ["cut", "make_links", "delete"].contains(&of.id) && self.now.parts.is_empty() {
                continue; // it is about the objects then
            }
            if self.now.picked.is_empty() && id != "bevel" {
                continue;
            }
            if !chosen.keys(of).iter().any(|k| !k.is_empty() && ui.key(k)) {
                continue;
            }
            ui.again(0.0);
            self.picking.deep = None; // the next click begins in front again
            if let Some(why) = (own.refuses)(&self.now) {
                self.desk.note(why);
            } else if own.id == "bevel" {
                self.bevel_picked(ui);
            } else if own.id == "select_parts" {
                self.pick_parts(vec![], "new");
            } else if own.inputs.iter().any(|i| *i.id == *"kind") {
                self.desk.run(own.id, [("kind", word.into())]);
            } else if own.id == "parts_linked" {
                self.desk.run(own.id, [("by", "PIECE".into())]);
            } else {
                self.desk.run(own.id, []);
            }
        }
    }

    /// The pick goes along when only one kind lights up: faces become their edges, and so on.
    pub(crate) fn turn_parts(&mut self) {
        let word = match self.look.only {
            Some(HandleKind::Point) => "POINT",
            Some(HandleKind::Edge) => "EDGE",
            Some(HandleKind::Face) => "FACE",
            None => return,
        };
        if !self.now.parts.is_empty() {
            self.desk.run("parts_convert", [("kind", word.into())]);
        }
    }

    pub(crate) fn has_brush(&self) -> bool {
        self.look.outline == Some(Outline::Brush)
    }

    /// The size of the brush, while it is in the hand.
    pub(crate) fn brush_keys(&mut self, ui: &mut Ui) {
        for (key, by) in [("[", -1.0), ("]", 1.0)] {
            if self.has_brush() && ui.key(key) {
                self.size_brush(ui, by);
            }
        }
    }

    pub(crate) fn size_brush(&mut self, ui: &mut Ui, steps: f32) {
        self.look.brush = (self.look.brush * 1.15f32.powf(steps)).clamp(Look::BRUSH[0], Look::BRUSH[1]);
        ui.again(0.0);
    }

    /// The circle at the mouse, and what was painted since the button went down.
    pub(crate) fn draw_brush(&self, ui: &mut Ui, mouse: [f32; 2], line: &[[f32; 2]]) {
        let r = self.look.brush;
        let around = |c: [f32; 2], from: f32, to: f32, ui: &mut Ui| {
            const SIDES: usize = 40;
            let at = |i: usize| {
                let turn = from + (to - from) * i as f32 / SIDES as f32;
                [c[0] + r * turn.cos(), c[1] + r * turn.sin()]
            };
            for i in 0..SIDES {
                ui.line(at(i), at(i + 1), 1.5, t::TEXT);
            }
        };
        for w in line.windows(2) {
            ui.line(w[0], w[1], 2.0 * r, t::TEXT.thin(0.08));
        }
        around(mouse, 0.0, std::f32::consts::TAU, ui);
    }

    /// The objects whose parts light up: as long as the person stays with them, what is picked.
    pub(crate) fn lit_objects(&self, parts: &Parts) -> Option<Arc<[Name]>> {
        // a camera or an empty has none, so with one of them picked all others light up
        let has = |o: &Name| part_of(parts, o).is_some_and(|p| p.shape.shape().is_some());
        let stays = self.look.stays && self.now.picked.iter().any(has);
        stays.then(|| self.now.picked.clone())
    }
}
