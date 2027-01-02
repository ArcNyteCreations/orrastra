// SPDX-License-Identifier: GPL-3.0-or-later
//! What a bevel needs of the window: which edges the hand takes hold of, and words for where it was held back.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use orrastra_core::{BEVEL, bevel_of, beveled_by, command};
use orrastra_field::{Bevels, HandleKind, Shape, ShapeKind, Unbeveled};
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, Scene, Value};
use orrastra_tools::Hold;
use orrastra_ui::Ui;
use orrastra_view::Parts;

use crate::Inside;
use crate::side::shown_unit;

/// What a step was asked for, and the shape that shows what came of it.
#[derive(Clone)]
struct Asked {
    step: Name,
    shape: Arc<Shape>,
    edges: Vec<Anchor>,
    /// So many more can't be read.
    unread: usize,
    want: Bevels,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.step == o.step && Arc::ptr_eq(&self.shape, &o.shape) && self.want == o.want && self.edges == o.edges
    }
}

/// Where the bevels of a step are not as large as was asked for, or are not there.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Short {
    /// On so many edges it is held back, and the smallest it is there.
    limited: Option<(usize, f64)>,
    /// So many edges have none, and why the first of them has not.
    without: Option<(usize, Unbeveled)>,
}

#[derive(Default)]
pub(crate) struct Shorts {
    known: Option<(Asked, Short)>,
    coming: Option<(Asked, Receiver<Short>)>,
    /// The faces whose edges are being picked, to bevel them then, and since when.
    then: Option<(Arc<[Anchor]>, Instant)>,
}

impl Asked {
    /// What the shape says. Only for edges without a bevel it has to be asked why.
    fn work_out(&self) -> Short {
        let (mut has, mut held) = (vec![false; self.edges.len()], vec![false; self.edges.len()]);
        let (mut least, mut before) = (f64::INFINITY, None);
        let mut left = vec![&self.shape];
        let mut seen = std::collections::HashSet::new();
        while let Some(at) = left.pop() {
            if !seen.insert(Arc::as_ptr(at)) {
                continue;
            }
            match &at.kind {
                ShapeKind::Bevel(bevel) if *at.by == *self.step && bevel.edge < has.len() => {
                    has[bevel.edge] = true;
                    if let Some(size) = bevel.held_to() {
                        held[bevel.edge] = true;
                        least = least.min(size);
                    }
                }
                ShapeKind::Joined { a, .. } if *at.by == *self.step && *a.by != *self.step => before = Some(a),
                _ => {}
            }
            left.extend(at.from());
        }
        let limited = held.iter().filter(|h| **h).count();
        let some = has.contains(&false) && self.want.size > 0.0;
        let without = some.then(|| {
            // as the step asked, so the answer is there already
            let edges: Vec<_> = self.edges.iter().map(Anchor::place).collect();
            let made = before.unwrap_or(&self.shape).bevels(&edges, self.want);
            // of two names for one edge the second has none of its own, and nothing is wrong with it
            let mut without = made.without.iter().filter(|(i, _)| !has[*i]);
            let (_, why) = without.next()?;
            Some((1 + without.count(), why.clone()))
        });
        let without = without.flatten();
        Short {
            limited: (limited > 0).then_some((limited, least)),
            without,
        }
    }
}

fn number(all: &Map, id: &str) -> f64 {
    all.get(id).and_then(Value::number).unwrap_or_default()
}

impl Inside {
    /// Begins the tool. With only faces picked, their edges are picked first, and it begins once they are.
    pub(crate) fn bevel_picked(&mut self, ui: &mut Ui) {
        let parts = &self.now.parts;
        let has = |kind| parts.iter().any(|p| p.handle.kind == kind);
        let made = parts.iter().any(|p| bevel_of(&self.now.scene, p).is_some());
        if has(HandleKind::Face) && !has(HandleKind::Edge) && !made {
            self.shorts.then = Some((parts.clone(), Instant::now()));
            self.desk.run("parts_convert", [("kind", "EDGE".into())]);
        } else {
            self.go(ui, "bevel");
        }
    }

    /// Goes on where [`Self::bevel_picked`] waits for the edges.
    pub(crate) fn bevel_waits(&mut self, ui: &mut Ui) {
        let Some((before, since)) = &self.shorts.then else {
            return;
        };
        if Arc::ptr_eq(before, &self.now.parts) && since.elapsed().as_secs() < 5 {
            return;
        }
        self.shorts.then = None;
        if self.now.parts.iter().any(|p| p.handle.kind == HandleKind::Edge) {
            self.go(ui, "bevel");
        }
    }

    /// The edges that are picked, for the tool that bevels them: what it holds, the objects, and how it looks to begin with. In words
    /// why there are none.
    pub(crate) fn hold_of_edges(&self, parts: &Parts) -> Result<(Hold, Vec<Name>, Map), String> {
        let scene = &self.now.scene;
        let edges: Vec<&Anchor> = self
            .now
            .parts
            .iter()
            .filter(|p| p.handle.kind == HandleKind::Edge || bevel_of(scene, p).is_some())
            .collect();
        let Some(last) = edges.last() else {
            return Err("Bevels go on edges. Pick one: with the Shape tool, 2 lights up only edges".into());
        };
        let mut objects: Vec<Name> = edges.iter().filter_map(|e| e.object.clone()).collect();
        objects.sort();
        objects.dedup();
        let mut given = Map::default();
        // the same id for all that one drag does, so the view can go ahead of the scene
        let new = command("bevel").map(|c| c.ready(&Default::default()));
        given.set("new", new.and_then(|a| a.0.get("new").cloned()).unwrap_or(Value::Null));
        let mut looks = self.chosen.of_tool("bevel");
        // one that is there already goes on from how it is
        if let Some(node) = beveled_by(scene, last).and_then(|step| scene.nodes().get(&step).cloned()) {
            for id in ["size", "style", "ratio", "held", "follow"] {
                if let Some(value) = node.setting(id) {
                    let to = if id == "size" { &mut given } else { &mut looks };
                    to.set(id, value.clone());
                }
            }
        }
        if !edges.iter().any(|e| e.handle.of.iter().any(|f| !f.copies.is_empty())) {
            given.set("copies", true.into()); // there is nothing to choose
        }
        let part = last.object.as_ref().and_then(|o| parts.places.get(o));
        let place = part.and_then(|at| parts.all.get(*at as usize));
        let middle = self.part_at(last).unwrap_or(last.at);
        let hold = Hold {
            middle: place.map_or(middle, |part| part.place.point(middle)),
            given,
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        Ok((hold, objects, looks))
    }

    /// Where the bevels of this step are held back or missing, in words. Worked out in a job, so it can come a picture later.
    pub(crate) fn bevel_says(&mut self, scene: &Scene, object: &Name, step: &Name) -> Vec<String> {
        let Some(asked) = self.bevel_asked(scene, object, step) else {
            return vec![];
        };
        let unread = asked.unread;
        if let Some((asked, coming)) = self.shorts.coming.take() {
            match coming.try_recv() {
                Ok(short) => self.shorts.known = Some((asked, short)),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.shorts.coming = Some((asked, coming)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        let known = self.shorts.known.as_ref();
        if self.shorts.coming.is_none() && !known.is_some_and(|(of, _)| of.same(&asked)) {
            let one = asked.clone();
            self.shorts.coming = Some((asked, self.work_out(move |_| Ok(one.work_out()))));
        }
        // while it is dragged the last words stay
        let known = self.shorts.known.as_ref().filter(|(of, _)| of.step == *step);
        let short = known.map(|(_, short)| short.clone()).unwrap_or_default();
        let unit = shown_unit(&self.units, "m");
        let size = |x: f64| {
            let long = format!("{:.3}", unit.out(x));
            let shown = long.trim_end_matches('0').trim_end_matches('.').to_owned();
            format!("{shown} {}", if unit.shown.is_empty() { unit.kept } else { unit.shown })
        };
        let on = |many: usize| {
            if many == 1 {
                "1 edge".to_owned()
            } else {
                format!("{many} edges")
            }
        };
        let limited = short.limited.map(|(many, least)| {
            let least = if least > 0.0 { size(least) } else { "nothing".to_owned() };
            format!("Limited on {}, down to {least} in one place", on(many))
        });
        let without = short.without.as_ref().map(|(many, why)| {
            let why = match why {
                Unbeveled::Gone(_) => "what made it is gone",
                Unbeveled::Covered => "it was cut away, or lies inside something",
                Unbeveled::Several => "it can't be told from another one any more",
                Unbeveled::Smooth => "its two faces make no corner there",
                Unbeveled::NoRoom => "another face is too near",
                Unbeveled::Already => "it is as round already",
                Unbeveled::Bent => "only flat, cylinder and cone faces can have one so far",
            };
            format!("{} without a bevel: {why}", on(*many))
        });
        let unread = (unread > 0).then(|| format!("{} without a bevel: it can't be read", on(unread)));
        limited.into_iter().chain(without).chain(unread).collect()
    }

    fn bevel_asked(&self, scene: &Scene, object: &Name, step: &Name) -> Option<Asked> {
        let node = scene.nodes().get(step).filter(|n| *n.kind == *BEVEL)?;
        let edges = node.setting("edges")?.list()?;
        let all = edges.len();
        let edges: Vec<Anchor> = edges.iter().filter_map(|e| Anchor::read(e).ok()).collect();
        let unread = all - edges.len();
        if all == 0 {
            return None;
        }
        let parts = self.parts.get();
        let part = parts.all.get(*parts.places.get(object)? as usize)?;
        Some(Asked {
            step: step.clone(),
            shape: part.shape.shape()?.clone(),
            edges,
            unread,
            want: Bevels {
                size: number(node.all(), "size"),
                flat: node
                    .setting("style")
                    .and_then(Value::text)
                    .is_some_and(|s| *s == *"flat"),
                ratio: number(node.all(), "ratio"),
                held: node.setting("held") != Some(&Value::Bool(false)),
                follow: node.setting("follow") == Some(&Value::Bool(true)),
            },
        })
    }
}
