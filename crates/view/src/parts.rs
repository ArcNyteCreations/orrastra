// SPDX-License-Identifier: GPL-3.0-or-later
//! From shapes to what is drawn.

use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::{Gauge, Recipe, Shape, Spot, Step, dot, unit};
use orrastra_geometry::{Bench, Geometry};
use orrastra_jobs::{Job, Urgency};
use orrastra_levels::Levels;
use orrastra_nodes::fog::fog_of;
use orrastra_nodes::light::{Light, light_of};
use orrastra_nodes::sky::sky_of;
use orrastra_nodes::smoke::{size_of, smoke_of};
use orrastra_nodes::{Data, Outcome, Results, Time, Want, at, never_a_shape, places};
use orrastra_scene::{Frames, Matrix, Name, Object, Scene, V3, Value};

use crate::body::Body;
use crate::engine::{Drawn, Subjects, Tells};
use crate::making::{Making, What, plain, shorter};
use crate::moves::Pose;
use crate::ray::Ray;
use crate::surfaces::{AT_ONCE, Surface, Surfaces};

pub(crate) const MM: f64 = 1000.0; // recipes are in millimeters, scenes in meters

/// One object as it is drawn.
#[derive(Clone)]
pub struct Part {
    pub object: Name,
    pub node: Name,
    /// From the shape's space to the world, in meters, and the way back.
    pub place: Matrix,
    pub back: Matrix,
    /// Where the object's origin stands.
    pub origin: V3,
    pub shape: Arc<Bodies>,
    pub color: [f32; 3],
    /// A click can pick it.
    pub selectable: bool,
    /// The frames at which it has the same shape.
    pub(crate) frames: Frames,
    /// The object it was made of, when where it stands follows from that alone.
    pub(crate) alone: Option<Arc<Object>>,
}

/// What a node makes, as it is drawn. All objects that show the node share it.
pub struct Bodies {
    /// A join without a seam needs no recipe that holds both sides.
    pub bodies: Vec<Placed>,
    /// Something in it is not drawn yet, or not as it should be.
    pub partly: bool,
    /// It can't be read, so nothing of it is drawn.
    pub wrong: bool,
    /// Boxes stand for what is lost: what it was called, and where the first one is, in the shape's space in meters.
    pub lost: Vec<(Arc<str>, [f64; 3])>,
    pub(crate) from: Source,
    /// The same for the picture engine, once it was asked for.
    pub(crate) drawn: OnceLock<Drawn>,
    /// The shapes in it that are drawn as a mesh, and that mesh, once there is one.
    surfaces: Vec<(Arc<Shape>, Option<Arc<Surface>>)>,
    crossings: OnceLock<Vec<[V3; 2]>>,
    partings: OnceLock<Vec<([V3; 2], V3)>>,
    /// It is a geometry that takes so long to get ready that [`Surfaces`] does it.
    later: bool,
    /// See [`Surfaces::number`].
    number: u64,
}

/// What came out of the node.
#[derive(Clone)]
pub(crate) enum Source {
    Shape(Arc<Shape>),
    Geometry(Arc<Geometry>),
}

impl Bodies {
    /// Whether this is what is drawn of it, and not of what it was before or is now.
    pub fn is_of(&self, data: &Data) -> bool {
        match (&self.from, data) {
            (Source::Shape(own), Data::Field(shape)) => Arc::ptr_eq(own, shape),
            (Source::Geometry(own), Data::Geometry(geometry)) => Arc::ptr_eq(own, geometry),
            _ => false,
        }
    }
}

impl Source {
    /// Where it lies in memory.
    pub fn key(&self) -> usize {
        match self {
            Source::Shape(shape) => Arc::as_ptr(shape).addr(),
            Source::Geometry(geometry) => Arc::as_ptr(geometry).addr(),
        }
    }

    pub fn same(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Shape(a), Source::Shape(b)) => Arc::ptr_eq(a, b),
            (Source::Geometry(a), Source::Geometry(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Something of a shape, where it stands in it.
#[derive(Clone)]
pub struct Placed {
    pub(crate) look: Look,
    /// The box around it in the shape's space, in meters.
    pub bounds: [V3; 2],
    /// What it is a mesh of, and where that stands: a click goes to the shape itself.
    exact: Option<(Arc<Surface>, Spot)>,
    /// What the shape says this is made of.
    pub made_of: Option<Arc<str>>,
}

#[derive(Clone)]
pub(crate) enum Look {
    /// A recipe, and where its middle stands.
    Recipe(Arc<Body>, V3),
    /// Geometry, and where it stands, if not where the shape does.
    Levels(Arc<Levels>, Option<Matrix>),
}

impl Placed {
    /// What it is a mesh of, for a shape that the view draws as one.
    pub(crate) fn surface(&self) -> Option<&Surface> {
        self.exact.as_ref().map(|(surface, _)| &**surface)
    }

    /// What is drawn, for geometry.
    pub fn levels(&self) -> Option<&Arc<Levels>> {
        match &self.look {
            Look::Levels(levels, _) => Some(levels),
            Look::Recipe(..) => None,
        }
    }

    fn recipe(body: Arc<Body>, at: V3) -> Placed {
        let bounds = [body.low, body.high]
            .map(|end| -> V3 { std::array::from_fn(|k| at[k] + f64::from(end[k] * body.unit) / MM) });
        Placed {
            look: Look::Recipe(body, at),
            bounds,
            exact: None,
            made_of: None,
        }
    }

    /// How far away a ray meets the shape itself, not the mesh of it, from where it comes into its box on. In the space of
    /// this and in meters. What isn't shown of a shape without an end is not met.
    fn exactly(&self, (surface, spot): &(Arc<Surface>, Spot), from: V3, way: V3, enter: f64) -> Option<f64> {
        let room = surface.cell * spot.size;
        let first = (enter - room).max(0.0);
        let start = spot.inside(std::array::from_fn(|k| from[k] + way[k] * first));
        let along = unit(spot.axes.map(|axis| dot(axis, way)));
        let found = surface.gauge.probe().hit(start, along, f64::INFINITY)?;
        let far = first + found.far * spot.size;
        let [low, high] = self.bounds;
        let is_shown = (0..3).all(|k| {
            let at = from[k] + way[k] * far;
            low[k] - room <= at && at <= high[k] + room
        });
        is_shown.then_some(far)
    }
}

/// The display of an object whose shape is not loaded: the box around that.
pub const UNLOADED: &str = "UNLOADED";

/// The display of an object that is to be seen as the box around it, [`orrastra_scene::Object::setting`] `shown_as`.
pub const BOUNDS: &str = "BOUNDS";

/// How far the lines of a camera go, in meters.
const CAMERA_SIZE: f64 = 0.4;

/// An object without a shape, such as a camera or a light, or with one that is not loaded. A few lines stand for it.
#[derive(Clone)]
pub struct Empty {
    pub object: Name,
    /// Where it stands and how it is turned and sized, in meters.
    pub frame: Matrix,
    pub display: Name,
    /// Half as wide as its lines go, before its scale.
    pub size: f64,
    /// A click can pick it.
    pub selectable: bool,
    /// The light it is, as it stands in the scene.
    pub light: Option<Light>,
}

/// Everything there is to see in a scene.
#[derive(Clone, Default)]
pub struct Parts {
    pub all: Arc<[Arc<Part>]>,
    /// By object: where in `all` it is.
    pub places: Arc<HashMap<Name, u32>>,
    pub empties: Arc<[Empty]>,
    /// By node.
    shapes: Arc<HashMap<Name, Arc<Bodies>>>,
    /// The version of the scene and the moment all of this shows.
    pub of: (u64, Time),
    /// The objects that can be elsewhere at another frame, once another one was asked for.
    movers: Option<Arc<HashSet<Name>>>,
    /// All that is seen has every change up to this version of the scene, though it may still be older than `of`. A node on show in
    /// the place of others doesn't change the number, as it does there.
    pub has: u64,
    /// The same once there is a mesh of each shape that needs one.
    pub(crate) comes: u64,
    /// Where the objects stood lately whose shape is still to come.
    pub(crate) stood: Arc<HashMap<Name, Stood>>,
    /// Which results and which meshes it was made from.
    from: [u64; 2],
    /// It waits for none of them.
    settled: bool,
    /// Objects that are shown as they were, where they were, until their shape is there.
    behind: Arc<HashSet<Name>>,
    /// Something in it stays as it was until its shape has a mesh.
    unmeshed: bool,
    /// What [`Surfaces`] has to get ready.
    pub(crate) needs: Arc<[Source]>,
    /// How many objects are drawn in part, and how many not at all because what was made can't be read.
    pub less: [usize; 2],
    /// Since when an object has changed together with its shape, and the shape is not worked out yet.
    pub waits: Option<Instant>,
    /// For a render, where other objects can be hidden than in the view and none are unloaded.
    pub(crate) renders: bool,
    /// It has a shape that its scene does not have yet, see [`Parts::ahead`]: the number that was given for it.
    pub ahead: Option<u64>,
    /// Only the picture engine can draw that shape: the `Viewer` would need a mesh of it, and there is none yet.
    pub by_steps: bool,
    /// The picture engine draws all plain views of it, so a shape that it has steps for needs no mesh.
    pub(crate) by_rays: bool,
    /// What the picture engine gets of it for plain views.
    pub plain: Arc<Subjects>,
    /// The last one that the engine could draw, while meshes are still to come that this one needs to be seen.
    pub before: Option<Arc<Parts>>,
}

/// [`Parts::from`] of what was made by [`Parts::ahead`].
const AHEAD: [u64; 2] = [u64::MAX; 2];

/// Where an object stood in the last versions of the scene, and its origin. A shape that comes late is shown where its object was then.
#[derive(Clone, Default)]
pub(crate) struct Stood(Vec<(u64, Matrix, V3)>);

impl Stood {
    /// So many versions, which is more than nodes lie behind a hand.
    const MOST: usize = 32;

    fn and(&self, now: (u64, Matrix, V3)) -> Stood {
        let mut all = self.0.clone();
        if all.last() != Some(&now) {
            all.push(now);
        }
        all.drain(..all.len().saturating_sub(Stood::MOST));
        Stood(all)
    }

    /// None when that isn't known: nobody looked at this version, or it moves by keys.
    fn at(&self, version: u64) -> Option<(Matrix, V3)> {
        let one = |mut all: Box<dyn Iterator<Item = &(u64, Matrix, V3)> + '_>| {
            let (_, place, origin) = *all.next()?;
            all.all(|o| (o.1, o.2) == (place, origin)).then_some((place, origin))
        };
        one(Box::new(self.0.iter())).or_else(|| one(Box::new(self.0.iter().filter(move |o| o.0 == version))))
    }
}

/// So long an object that changed together with its shape is shown as it was, and all others with it. Joining, cutting and
/// applying would blink otherwise.
pub const HOLD: Duration = Duration::from_millis(100);

impl Parts {
    /// Nothing, to begin with for renders: what comes of it has the objects that show there.
    pub fn for_renders() -> Parts {
        Parts {
            renders: true,
            ..Parts::default()
        }
    }

    /// What has to be worked out to draw a scene.
    pub fn wants(scene: &Scene, time: Time) -> Vec<Want> {
        Parts::default().all_wanted(scene, time)
    }

    /// The same for what comes of this one next.
    pub fn all_wanted(&self, scene: &Scene, time: Time) -> Vec<Want> {
        let nodes: Vec<&Name> = seen(scene, time, self.renders)
            .filter(|(_, object)| self.renders || object.unloaded().is_none())
            .filter_map(|(_, object)| shape_node(scene, object))
            .collect();
        let mut known = HashSet::new();
        // always in the same order, so it is quick to see that the same is wanted
        nodes.into_iter().filter(|node| known.insert(*node)).map(want).collect()
    }

    /// The same as [`Parts::of`] with everything ready: a view shows what there is so far, and a render needs all of it. `surfaces` is
    /// what was ready before.
    pub fn whole(
        scene: &Scene,
        version: u64,
        time: Time,
        results: &Results,
        mut surfaces: Arc<Surfaces>,
        old: &Parts,
        bench: &Bench,
    ) -> Result<(Parts, Arc<Surfaces>)> {
        loop {
            let parts = Parts::of(scene, version, time, results, &surfaces, old, bench)?;
            if !surfaces.lack(&parts, true) {
                return Ok((parts, surfaces));
            }
            // all these first: to look through a large scene again takes longer than some of them
            while surfaces.lack(&parts, true) {
                bench.job.check()?;
                surfaces = Arc::new(surfaces.more(&parts, bench)?);
            }
        }
    }

    /// Where these objects are at a moment, and the lights they are then.
    pub(crate) fn poses(&self, scene: &Scene, time: Time, ids: Vec<Name>, job: &Arc<Job>) -> Result<Vec<Pose>> {
        let stands = Stand::all(scene, time, ids, self.renders, job)?;
        let pose = |stand| match stand {
            Stand::Shape(place, _) => Pose { place, light: None },
            Stand::Empty(empty) => Pose {
                place: empty.frame,
                light: empty.light,
            },
        };
        Ok(stands.into_iter().map(pose).collect())
    }

    /// What this version of a scene looks like at a moment, as far as its [`Parts::wants`] are worked out. What did not change is
    /// taken from `old`, and for up to [`HOLD`] all of it, see [`Parts::waits`].
    pub fn of(
        scene: &Scene,
        version: u64,
        time: Time,
        results: &Results,
        surfaces: &Surfaces,
        old: &Parts,
        bench: &Bench,
    ) -> Result<Parts> {
        let began = Instant::now();
        // whoever measures, and whoever draws without the engine, needs the meshes
        let by_rays = old.by_rays && !surfaces.is_exact();
        let from = [results.changes, surfaces.number];
        // what was shown ahead of its scene stands where the hand had it
        let goes_on = old.of.0 == version && old.of.1.fps == time.fps && old.from != AHEAD;
        let nothing_new = old.settled && old.from == from;
        if goes_on && old.of.1 == time && nothing_new {
            return Ok(old.clone());
        }
        // to know them takes a look at the whole scene, so only when somebody asks
        let movers = LazyCell::new(|| goes_on.then(|| old.movers.clone().unwrap_or_else(|| Arc::new(scene.movers()))));
        let still = |id: &Name| movers.as_ref().is_some_and(|movers| !movers.contains(id));
        let since = old.waits.unwrap_or_else(Instant::now);
        let held = || Parts {
            waits: Some(since),
            ahead: None,
            movers: LazyCell::get(&movers).cloned().flatten().or(old.movers.clone()),
            ..old.clone()
        };
        // nothing has to be worked out to know that an object and its shape will both change
        let both = |p: &Arc<Part>| !p.frames.has(time.frame) && !still(&p.object);
        if goes_on && results.time != time && since.elapsed() < HOLD && old.all.iter().any(both) {
            return Ok(held());
        }
        let mut bodies = None;
        let mut all = Vec::with_capacity(old.all.len());
        let mut shapes = HashMap::<Name, Arc<Bodies>>::with_capacity(old.shapes.len());
        let mut empties = vec![];
        let same_scene = results.version == version || scene.differs(&results.scene).is_empty();
        let of_now = |outcome: &Outcome| {
            let same_pace = results.time.fps == time.fps;
            same_scene && (results.time == time || same_pace && outcome.frames.has(time.frame))
        };
        let (mut waits, mut settled, mut unmeshed) = (false, true, false);
        let mut less = [0; 2];
        // the results can be of a newer scene than this one, and where things stand then is of this one
        let up_to = results.has.min(version);
        let (mut behind, mut has) = (HashSet::new(), up_to);
        // nodes of which a newer shape is still to come
        let mut pending = HashSet::<&Name>::new();
        let mut newer_shapes = HashMap::<&Name, Arc<Bodies>>::new();
        let mut stood = HashMap::new();
        let mut stands_at = |id: &Name, shown: Option<&Arc<Part>>, place, origin| {
            // It begins with where the object is shown: it may have moved in versions that nobody looked at.
            let begins = || Stood(shown.map(|b| (old.has, b.place, b.origin)).into_iter().collect());
            let before = old.stood.get(id).cloned().unwrap_or_else(begins);
            stood.insert(id.clone(), before.and((version, place, origin)));
        };
        let selectable = scene.all_shown("selectable");
        let mut left = old.all.iter().peekable(); // both by id, so nothing has to be looked up
        let seen = seen(scene, time, old.renders).map(|(id, object)| {
            while left.next_if(|p| p.object < *id).is_some() {}
            let before = left.next_if(|p| p.object == *id);
            let is_same = |before: &&Arc<Part>| before.alone.as_ref().is_some_and(|was| Arc::ptr_eq(was, object));
            let stand = match before {
                _ if old.behind.contains(id) => None,
                Some(before) if is_same(&before) => Some(Stand::Shape(before.place, before.origin)),
                _ if !(goes_on && old.of.1 == time || still(id)) => None,
                Some(before) => Some(Stand::Shape(before.place, before.origin)),
                None => {
                    let old = old.empty(id).filter(|_| !is_lit_by_keys(scene, object));
                    old.cloned().map(|old| Stand::Empty(Box::new(old)))
                }
            };
            (id, object, before, stand)
        });
        let seen: Vec<_> = seen.collect();
        let others = seen.iter().filter(|(.., stand)| stand.is_none());
        let others = others.map(|(id, ..)| (*id).clone()).collect();
        let mut stands = Stand::all(scene, time, others, old.renders, &bench.job)?.into_iter();
        // then an object has the shape it had
        let same_results = goes_on && nothing_new;
        for (i, (id, object, before, stand)) in seen.into_iter().enumerate() {
            if i % 256 == 0 {
                bench.job.check()?;
            }
            let stand = stand.or_else(|| stands.next()).expect("one for each of the others");
            let ((place, origin), node) = match (stand, object.node()) {
                (Stand::Shape(place, origin), Some(node)) => ((place, origin), node),
                (Stand::Empty(empty), _) => {
                    empties.push(*empty);
                    continue;
                }
                (Stand::Shape(..), None) => continue,
            };
            if let Some(before) = before.filter(|b| same_results && (b.frames.has(time.frame) || results.time == time))
            {
                less[1] += usize::from(before.shape.wrong);
                let many = all.len();
                if (before.place, before.origin) == (place, origin) {
                    all.push(before.clone());
                } else if let Some(back) = place.back() {
                    all.push(Arc::new(Part {
                        place,
                        back,
                        origin,
                        alone: object.stands_alone().then(|| object.clone()),
                        ..Part::clone(before)
                    }));
                }
                if all.len() > many {
                    less[0] += usize::from(before.shape.partly);
                }
                continue;
            }
            // one that waits is shown as it was, not as it comes out
            let was_shown = before.filter(|b| b.node == *node && !old.behind.contains(id));
            if let Some(before) = was_shown.filter(|b| {
                old.from == from
                    && !same_scene
                    && (b.place, b.origin) == (place, origin)
                    && b.selectable == selectable(object)
                    && !b.shape.waits()
            }) {
                // none of the results are of this scene yet, so there is nothing to look up
                settled = false;
                pending.insert(node);
                if old.stood.contains_key(id) {
                    stands_at(id, Some(before), place, origin);
                }
                less[0] += usize::from(before.shape.partly);
                less[1] += usize::from(before.shape.wrong);
                shapes.entry(node.clone()).or_insert_with(|| before.shape.clone());
                all.push(before.clone());
                continue;
            }
            let outcome = results.all.get(&want(node));
            let comes = match outcome {
                Some(outcome) => outcome.wrong.is_none() && (!of_now(outcome) || outcome.old || outcome.data.is_none()),
                None => true,
            };
            settled &= !comes;
            if comes {
                pending.insert(node);
            }
            // not of all in a large scene that only wait for a word that they are the same
            let moves = |before: &Arc<Part>| (before.place, before.origin) != (place, origin);
            let is_old = outcome.is_none_or(|o| o.old) || old.stood.contains_key(id);
            if comes && before.is_some_and(|before| is_old || moves(before)) {
                stands_at(id, before, place, origin);
            }
            waits |= comes && before.is_some_and(|before| before.node != *node || before.place != place);
            let shape = match shapes.get(node) {
                Some(shape) => shape.clone(),
                None => {
                    let Some(from) = outcome.and_then(shape_of) else {
                        // until its own shape is there
                        if comes {
                            behind.insert(id.clone());
                            has = has.min(old.has);
                        }
                        all.extend(before.filter(|_| comes).cloned());
                        continue;
                    };
                    let before = was_shown.map(|b| &b.shape).or_else(|| old.shapes.get(node));
                    let before = before.filter(|s| s.from.same(&from));
                    let before = before.filter(|s| s.is_newest(surfaces, by_rays));
                    let shape = match before {
                        Some(shape) => shape.clone(),
                        None => {
                            let bodies = bodies.get_or_insert_with(|| {
                                let known = old.shapes.values().flat_map(|s| &s.bodies);
                                let known = known.filter_map(|b| match &b.look {
                                    Look::Recipe(body, _) => Some(body.clone()),
                                    Look::Levels(..) => None,
                                });
                                known.collect::<HashSet<Arc<Body>>>()
                            });
                            // while it plays a frame doesn't wait for one more picture, as far as it is soon done
                            let at_once = bench.job.urgency() == Urgency::Hand && began.elapsed() < AT_ONCE;
                            Arc::new(Bodies::of(&from, bodies, surfaces, by_rays, at_once, bench)?)
                        }
                    };
                    shapes.insert(node.clone(), shape.clone());
                    shape
                }
            };
            if shape.waits() {
                (settled, unmeshed) = (false, true);
                pending.insert(node);
            }
            if shape.waits() && before.is_some() {
                waits |= before.is_some_and(|before| before.place != place);
                behind.insert(id.clone());
                stands_at(id, before, place, origin);
                // while a hand goes on dragging, each value it was at is shown as soon as it is ready
                // what the hand had last can already be seen: the engine needs no mesh of it
                let goes_on = |before: &&Arc<Part>| before.node == *node && !before.shape.from.same(&shape.from);
                let newer = before.filter(goes_on).and_then(|before| {
                    let ready = surfaces.since(before.shape.number, node)?;
                    let (place, origin) = ready.stood.get(id)?.at(ready.of)?;
                    Some((before, ready, place, place.back()?, origin))
                });
                if let Some((before, ready, place, back, origin)) = newer {
                    has = has.min(ready.of);
                    let shape = match newer_shapes.get(node) {
                        Some(shape) => Arc::clone(shape),
                        None => Arc::new(Bodies::of(
                            &ready.bodies.from,
                            &mut HashSet::new(),
                            surfaces,
                            by_rays,
                            false,
                            bench,
                        )?),
                    };
                    newer_shapes.insert(node, shape.clone());
                    all.push(Arc::new(Part {
                        shape,
                        place,
                        back,
                        origin,
                        alone: None,
                        ..Part::clone(before)
                    }));
                } else {
                    has = has.min(old.has);
                    all.extend(before.cloned());
                }
                continue;
            }
            less[1] += usize::from(shape.wrong);
            if shape.bodies.is_empty() {
                continue;
            }
            let Some(back) = place.back() else { continue }; // a scale of zero: nothing to see
            less[0] += usize::from(shape.partly);
            let selectable = selectable(object);
            let frames = outcome.map_or(Frames::ALL, |o| o.frames);
            if let Some(before) = before
                && (before.place, before.origin) == (place, origin)
                && before.node == *node
                && before.selectable == selectable
                && before.frames == frames
                && Arc::ptr_eq(&before.shape, &shape)
            {
                all.push(before.clone());
                continue;
            }
            all.push(Arc::new(Part {
                object: id.clone(),
                node: node.clone(),
                place,
                back,
                origin,
                shape,
                color: before.map_or([0.0; 3], |b| b.color),
                selectable,
                frames,
                alone: object.stands_alone().then(|| object.clone()),
            }));
        }
        // what follows a part stands where that is in the new shape, so the two go together
        if !waits && !pending.is_empty() {
            let now = |id: &Name| match all.binary_search_by(|p| p.object.cmp(id)) {
                Ok(at) => Some((all[at].place, all[at].origin)),
                Err(_) => {
                    let at = empties.binary_search_by(|e| e.object.cmp(id)).ok()?;
                    Some((empties[at].frame, empties[at].frame.at))
                }
            };
            waits = scene.followers().any(|id| {
                let was = match old.places.get(id) {
                    Some(at) => old.all.get(*at as usize).map(|p| (p.place, p.origin)),
                    None => old.empty(id).map(|e| (e.frame, e.frame.at)),
                };
                let object = scene.objects().get(id);
                let parent = object.filter(|o| o.followed_part().is_some()).and_then(|o| o.parent());
                let by = [parent.and_then(|p| scene.objects().get(p)), object];
                was.is_some()
                    && was != now(id)
                    && by
                        .iter()
                        .flatten()
                        .any(|o| o.node().is_some_and(|n| pending.contains(n)))
            });
        }
        let known = |(node, shape): (&Name, &Arc<Bodies>)| old.shapes.get(node).is_some_and(|s| Arc::ptr_eq(s, shape));
        let shapes = match same_results {
            true if shapes.iter().all(known) => old.shapes.clone(),
            true => Arc::new(
                old.shapes
                    .iter()
                    .map(|(n, s)| (n.clone(), s.clone()))
                    .chain(shapes)
                    .collect(),
            ),
            false => Arc::new(shapes),
        };
        let needs = shapes.values().flat_map(|shape| shape.needs());
        let needs: HashMap<_, _> = needs.map(|need| (need.key(), need)).collect();
        let needs: Arc<[Source]> = needs.into_values().collect();
        if waits && since.elapsed() < HOLD {
            return Ok(Parts { needs, ..held() });
        }
        // what is the same is the same one, so whoever has it needn't look at it again
        let same = all.len() == old.all.len();
        let same = same && all.iter().zip(&*old.all).all(|(a, b)| a.object == b.object);
        let places = match same {
            true => old.places.clone(),
            false => {
                color_apart(&mut all);
                let places = all.iter().enumerate().map(|(i, p)| (p.object.clone(), i as u32));
                Arc::new(places.collect())
            }
        };
        let same = same && all.iter().zip(&*old.all).all(|(a, b)| Arc::ptr_eq(a, b));
        Ok(Parts {
            places,
            all: if same { old.all.clone() } else { all.into() },
            empties: empties.into(),
            shapes,
            needs,
            less,
            of: (version, time),
            movers: match LazyCell::get(&movers) {
                Some(movers) => movers.clone(),
                None => old.movers.clone().filter(|_| goes_on),
            },
            has: has.max(old.has), // nothing goes back
            comes: up_to,
            stood: stood.into(),
            from,
            settled,
            behind: behind.into(),
            unmeshed,
            waits: waits.then_some(since),
            renders: old.renders,
            ahead: None,
            by_steps: false,
            plain: old.plain.clone(),
            before: None,
            by_rays: old.by_rays,
        })
    }

    /// The same, with what the picture engine needs for plain views that leave these out. For jobs only, see [`Parts::subject`].
    pub fn plainly(
        mut self,
        scene: &Scene,
        views: &[Arc<HashSet<Name>>],
        surfaces: &Surfaces,
        bench: &Bench,
    ) -> Result<Parts> {
        let views: Vec<_> = views.iter().map(|hidden| (hidden.clone(), Tells::Plain)).collect();
        let next = self
            .plain
            .next(&self, scene, &Results::default(), &views, surfaces, bench)?;
        if !views.is_empty() {
            let was = self.by_rays;
            self.by_rays = next.by_rays.is_all() && views.iter().all(|view| next.get(view).is_some());
            if was && !self.by_rays {
                (self.settled, self.from) = (false, [0, u64::MAX]); // so the next one looks at each shape again
            }
        }
        self.plain = Arc::new(next);
        Ok(self)
    }

    /// The same, but what shows this node shows what the node will make, before its scene and the results say so. None when that
    /// can't be drawn at once; then it comes with [`Parts::of`]. See [`Parts::by_steps`] for what the `Viewer` can't draw.
    pub fn ahead(&self, node: &Name, makes: &[Data], number: u64, surfaces: &Surfaces, bench: &Bench) -> Option<Parts> {
        let from = makes.iter().find_map(source_of)?;
        let mut all = self.all.to_vec();
        let (mut new, mut by_steps) = (None::<Arc<Bodies>>, self.ahead == Some(number) && self.by_steps);
        for part in all.iter_mut().filter(|p| p.node == *node) {
            let shape = match &new {
                Some(shape) => shape.clone(),
                None => {
                    let known = part.shape.bodies.iter().filter_map(|b| match &b.look {
                        Look::Recipe(body, _) => Some(body.clone()),
                        Look::Levels(..) => None,
                    });
                    let mut made =
                        Bodies::of(&from, &mut known.collect(), surfaces, self.by_rays, false, bench).ok()?;
                    if made.waits() {
                        made = made.by_steps(&part.shape)?;
                        by_steps = true;
                    }
                    if made.wrong || made.bodies.is_empty() {
                        return None;
                    }
                    new.insert(Arc::new(made)).clone()
                }
            };
            *part = Arc::new(Part {
                shape,
                ..Part::clone(part)
            });
        }
        new?;
        Some(Parts {
            all: all.into(),
            from: AHEAD,
            settled: false,
            waits: None,
            ahead: Some(number),
            by_steps,
            ..self.clone()
        })
    }

    /// The same with these where a scene has them that the view will only get later, and of the nodes they have there. For [`Parts::ahead`],
    /// which makes the shape of such a node: whoever follows a shape goes in the same picture. None when one is not drawn the way it was.
    pub fn standing(&self, scene: &Scene, time: Time, ids: &[Name]) -> Option<Parts> {
        let is_seen = |id: &&Name| self.places.contains_key(*id) || self.empty(id).is_some();
        let ids: Vec<Name> = ids.iter().filter(is_seen).cloned().collect();
        let (mut all, mut empties) = (self.all.to_vec(), self.empties.to_vec());
        for (id, stand) in ids.iter().zip(Stand::some(scene, time, &ids, self.renders)) {
            match stand {
                Stand::Shape(place, origin) => {
                    let part = &mut all[*self.places.get(id)? as usize];
                    let node = scene.objects().get(id)?.node()?;
                    if (part.place, part.origin, &part.node) != (place, origin, node) {
                        *part = Arc::new(Part {
                            node: node.clone(),
                            place,
                            back: place.back()?,
                            origin,
                            alone: None,
                            ..Part::clone(part)
                        });
                    }
                }
                Stand::Empty(empty) => {
                    let at = empties.binary_search_by(|e| e.object.cmp(id)).ok()?;
                    empties[at] = *empty;
                }
            }
        }
        Some(Parts {
            all: all.into(),
            empties: empties.into(),
            ..self.clone()
        })
    }

    /// Whether there is a last word on this node for this version, so [`Parts::of`] shows it as it is there.
    pub fn is_worked_out(results: &Results, version: u64, node: &Name) -> bool {
        let outcome = results.all.get(&want(node));
        results.version == version && outcome.is_some_and(|o| o.wrong.is_some() || !o.old && o.data.is_some())
    }

    /// Whether some shape in it can't be seen yet without the engine.
    fn waits(&self) -> bool {
        self.all.iter().any(|part| part.shape.waits() || part.shape.is_bare())
    }

    /// The same, with this one to be seen until all of it can be.
    pub fn after(mut self, old: &Parts) -> Parts {
        self.before = self.waits().then(|| match &old.before {
            Some(before) => before.clone(),
            None => Arc::new(old.clone()),
        });
        self
    }

    /// Whether the picture engine draws all plain views of it, and shapes have no mesh that it has steps for.
    pub fn is_by_rays(&self) -> bool {
        self.by_rays
    }

    /// Whether everything in it is as its scene says.
    pub fn is_settled(&self) -> bool {
        self.settled
    }

    /// Whether it shows this moment, with a mesh of each shape that is drawn as one.
    pub fn shows(&self, version: u64, time: Time) -> bool {
        self.of == (version, time) && !self.unmeshed
    }

    /// The nodes of which something is not ready, and what they make.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = (&Name, &Arc<Bodies>)> {
        self.shapes.iter().filter(|(_, shape)| shape.waits())
    }

    fn empty(&self, id: &Name) -> Option<&Empty> {
        let at = self.empties.binary_search_by(|e| e.object.cmp(id));
        at.ok().map(|at| &self.empties[at])
    }

    /// Where the origin of an object stands that is seen here.
    pub fn origin(&self, id: &Name) -> Option<V3> {
        match self.places.get(id) {
            Some(at) => Some(self.all[*at as usize].origin),
            None => Some(self.empty(id)?.frame.at),
        }
    }

    /// The first part that can be picked where a ray goes, from a point in meters, and how many meters away. `slack` is how far
    /// beside the ray a line or a point is still met: so far at its start, and so much more for each meter along it.
    pub fn hit(&self, from: V3, way: V3, slack: [f64; 2]) -> Option<(f64, &Arc<Part>)> {
        self.hit_of(from, way, slack, |p| p.selectable)
    }

    /// The same among all that `counts`.
    pub fn hit_of(
        &self,
        from: V3,
        way: V3,
        slack: [f64; 2],
        counts: impl Fn(&Part) -> bool,
    ) -> Option<(f64, &Arc<Part>)> {
        let mut near: Vec<_> = self
            .all
            .iter()
            .filter(|p| counts(p))
            .flat_map(|p| p.near(from, way, slack))
            .collect();
        near.sort_by(|a, b| a.enter.total_cmp(&b.enter));
        let mut best: Option<(f64, &Arc<Part>)> = None;
        for one in near {
            if best.is_some_and(|b| b.0 < one.enter) {
                break;
            }
            if let Some(far) = one.hit().filter(|far| best.is_none_or(|b| *far < b.0)) {
                best = Some((far, one.part));
            }
        }
        best
    }

    /// Whether there may be copies in what an object shows.
    pub fn has_copies(&self, object: &str) -> bool {
        let part = self.places.get(object).map(|at| &self.all[*at as usize]);
        part.is_some_and(|part| matches!(&part.shape.from, Source::Geometry(g) if g.may_have_copies()))
    }

    /// Which copy of an object's geometry a ray meets first, however deep it is in copies of copies: the ids of the copies it is in,
    /// from the outside in, and its own. None where there is no copy.
    pub fn copy_at(&self, object: &str, from: V3, way: V3, slack: [f64; 2], bench: &Bench) -> Result<Option<Vec<i64>>> {
        let Some(part) = self.places.get(object).map(|at| &self.all[*at as usize]) else {
            return Ok(None);
        };
        let Source::Geometry(geometry) = &part.shape.from else {
            return Ok(None);
        };
        let met = part.near(from, way, slack).filter_map(|near| match &near.placed.look {
            Look::Levels(levels, _) => crate::meet::hit(levels, near.from, near.way, near.slack),
            Look::Recipe(..) => None,
        });
        let Some(met) = met.min_by(|a, b| a.far.total_cmp(&b.far)) else {
            return Ok(None);
        };
        let (mut here, mut ids) = (geometry, vec![]);
        for (thing, stands) in met.copies {
            let Some(id) = here.copy_near(bench, thing, stands.at, &stands.turn)? else {
                return Ok(None);
            };
            ids.push(id);
            here = &here.things[thing];
        }
        Ok((!ids.is_empty()).then_some(ids))
    }

    /// The box around some of them, in meters.
    pub fn bounds<'a>(parts: impl Iterator<Item = &'a Arc<Part>>) -> Option<(V3, V3)> {
        parts
            .flat_map(|part| part.corners())
            .fold(None, |all: Option<(V3, V3)>, c| {
                let (low, high) = all.unwrap_or((c, c));
                Some((
                    std::array::from_fn(|i| low[i].min(c[i])),
                    std::array::from_fn(|i| high[i].max(c[i])),
                ))
            })
    }
}

/// Where a ray comes into the box of something.
pub(crate) struct Near<'a> {
    /// How far that is, in meters.
    pub enter: f64,
    part: &'a Arc<Part>,
    placed: &'a Placed,
    /// Where it starts and which way it goes in the space of the shape.
    from: V3,
    way: V3,
    /// How long a meter of the world is there.
    long: f64,
    /// How far beside it a line or a dot is still met, there.
    slack: [f64; 2],
}

impl Near<'_> {
    /// Where the ray meets it, in meters from where it starts.
    pub fn hit(&self) -> Option<f64> {
        let Near { from, way, slack, .. } = *self;
        let enter = self.enter * self.long;
        let far = match (&self.placed.look, &self.placed.exact) {
            (_, Some(exact)) => self.placed.exactly(exact, from, way, enter),
            (Look::Recipe(body, at), _) => {
                // near the box, where numbers are finer, but not on it: what lies in its sides would be behind the ray
                let enter = (enter * (1.0 - 1e-6) - f64::from(body.unit) / MM).max(0.0);
                let ray = Ray {
                    from: std::array::from_fn(|i| ((from[i] - at[i] + way[i] * enter) * MM) as f32),
                    way: way.map(|x| x as f32),
                    near: 0.0,
                    grow: 0.0,
                };
                body.hit(ray).map(|far| enter + f64::from(far) / MM)
            }
            (Look::Levels(levels, _), _) => crate::meet::hit(levels, from, way, slack).map(|met| met.far),
        };
        Some(far? / self.long)
    }
}

/// Where a ray, whose way is 1 long, comes into a box. `slack` is how far beside it the box may be: so far where it starts, and
/// so much more for each length along it.
pub(crate) fn enter(from: V3, way: V3, [near, grow]: [f64; 2], [low, high]: [V3; 2]) -> Option<f64> {
    // no part of the box is farther along the ray
    let last = (0..3).map(|i| ((low[i] - from[i]) * way[i]).max((high[i] - from[i]) * way[i]));
    let slack = near + grow * last.sum::<f64>().max(0.0);
    let (mut enter, mut leave) = (0f64, f64::MAX);
    for i in 0..3 {
        let step = if way[i].abs() < 1e-9 { 1e-9 } else { way[i] };
        let (a, b) = ((low[i] - slack - from[i]) / step, (high[i] + slack - from[i]) / step);
        (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
    }
    (enter <= leave * (1.0 + 1e-9)).then_some(enter)
}

impl Part {
    /// The corners of the boxes around its bodies, turned as it is, in the world.
    pub fn corners(&self) -> impl Iterator<Item = V3> {
        let boxes = self.shape.bodies.iter().map(|b| b.bounds);
        boxes.flat_map(move |ends| (0..8).map(move |k| self.place.point(std::array::from_fn(|i| ends[k >> i & 1][i]))))
    }

    /// What of it a ray may meet, from a point in meters: it goes through its box. Lines and dots beside the ray count too: up to
    /// `slack` meters off where it starts, and so much more for each meter along it.
    pub(crate) fn near(self: &Arc<Part>, from: V3, way: V3, slack: [f64; 2]) -> impl Iterator<Item = Near<'_>> {
        // followed in the shape's own space, where an uneven scale changes nothing
        let (from, way) = (self.back.point(from), self.back.way(way));
        let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
        let way = way.map(|x| x / long);
        let slack = [slack[0] * long, slack[1]];
        self.shape.bodies.iter().filter_map(move |placed| {
            let enter = enter(from, way, slack, placed.bounds)?;
            Some(Near {
                enter: enter / long,
                part: self,
                placed,
                from,
                way,
                long,
                slack,
            })
        })
    }
}

/// What has to be known of an object at each frame.
enum Stand {
    /// From its shape's space to the world, and where its origin is.
    Shape(Matrix, V3),
    Empty(Box<Empty>),
}

impl Stand {
    /// How these are at a moment. In a scene where everything moves this is most of the work of a frame, so it is shared out.
    fn all(scene: &Scene, time: Time, ids: Vec<Name>, renders: bool, job: &Arc<Job>) -> Result<Vec<Stand>> {
        const AT_ONCE: usize = 256;
        if ids.len() <= AT_ONCE {
            return Ok(Stand::some(scene, time, &ids, renders));
        }
        let (scene, many) = (scene.clone(), ids.len());
        let some = move |i: usize| {
            let ids = ids.chunks(AT_ONCE).nth(i).unwrap_or_default();
            Ok(Stand::some(&scene, time, ids, renders))
        };
        Ok(job.share(many.div_ceil(AT_ONCE), some)?.into_iter().flatten().collect())
    }

    fn some(scene: &Scene, time: Time, ids: &[Name], renders: bool) -> Vec<Stand> {
        let (mut stand, selectable) = (places(scene, time), scene.all_shown("selectable"));
        let one = |id: &Name| {
            let (place, origin) = stand.world_and_origin(id).unwrap_or((Matrix::NONE, [0.0; 3]));
            let object = stand.object(id).unwrap_or_default();
            let shape = shape_node(scene, &object).filter(|_| !renders);
            let unloaded = object
                .unloaded()
                .map(|around| (around.unwrap_or([[-0.5; 3], [0.5; 3]]), UNLOADED));
            // where nobody knows how large it is without working it out, it stays solid
            let bounds = |node| {
                let is = object.setting("shown_as").and_then(Value::text) == Some(BOUNDS);
                let (low, high) = is.then(|| scene.bounds(node)).flatten()?;
                Some(([low, high], BOUNDS))
            };
            if let Some(([low, high], display)) = shape.and_then(|node| unloaded.or_else(|| bounds(node))) {
                let half = |k: usize| (high[k] - low[k]) / 2.0;
                let inner = Matrix {
                    turn: std::array::from_fn(|r| std::array::from_fn(|c| if r == c { half(r) } else { 0.0 })),
                    at: std::array::from_fn(|k| (low[k] + high[k]) / 2.0),
                };
                return Stand::Empty(Box::new(Empty {
                    object: id.clone(),
                    frame: place.of(&inner),
                    display: display.into(),
                    size: 1.0,
                    selectable: selectable(&object),
                    light: None,
                }));
            }
            if shape_node(scene, &object).is_some() {
                return Stand::Shape(place, origin);
            }
            let (mut light, mut frame) = (None, stand.frame(id).unwrap_or(Matrix::NONE));
            if let Some(own) = Light::at(scene, &object, time) {
                let stands = own.stands(&frame);
                (light, frame) = (Some(stands.0), stands.1);
            }
            let smoke = size_of(scene, &object, time);
            if let Some(size) = smoke {
                let half = |r: usize, c: usize| if r == c { size[r] / 2.0 } else { 0.0 };
                frame = frame.of(&Matrix {
                    turn: std::array::from_fn(|r| std::array::from_fn(|c| half(r, c))),
                    at: [0.0; 3],
                });
            }
            let number = |s: Option<&Value>| s.and_then(Value::number).unwrap_or_default();
            let (display, size) = match object.node() {
                _ if light.is_some() => ("LIGHT", 1.0),
                _ if smoke.is_some() => ("SMOKE", 1.0),
                Some(_) if sky_of(scene, &object).is_some() => ("SKY", 1.0),
                Some(_) if fog_of(scene, &object).is_some() => ("FOG", 1.0),
                Some(_) => ("CAMERA", CAMERA_SIZE),
                None => {
                    let display = object.setting("display_type").and_then(Value::text);
                    (display.unwrap_or_default(), number(object.setting("display_size")))
                }
            };
            Stand::Empty(Box::new(Empty {
                object: id.clone(),
                frame,
                display: display.into(),
                size,
                selectable: selectable(&object),
                light,
            }))
        };
        ids.iter().map(one).collect()
    }
}

/// The node that makes an object's shape. A camera, a light, smoke and fog have none: lines stand for them, as for an empty.
fn shape_node<'a>(scene: &Scene, object: &'a Object) -> Option<&'a Name> {
    object.node().filter(|node| !never_a_shape(scene, node))
}

/// Whether its light, or the size of its smoke, can be another one at another frame, though its object stands still.
pub(crate) fn is_lit_by_keys(scene: &Scene, object: &Object) -> bool {
    let node = light_of(scene, object).or_else(|| smoke_of(scene, object));
    let node = node.and_then(|node| scene.nodes().get(node));
    node.is_some_and(|node| !scene.driven(node.all()).is_empty())
}

/// The objects that are not hidden then. By id, which is always the same order.
pub(crate) fn seen(scene: &Scene, time: Time, renders: bool) -> impl Iterator<Item = (&Name, &Arc<Object>)> {
    let (sight, switches) = if renders {
        ("render", &["render"][..])
    } else {
        ("view", &["view", "viewport"][..])
    };
    let (all, shown) = (scene.objects().iter(), scene.all_shown(sight));
    let (now, blinks) = (at(time).object, scene.all_driven(switches));
    let only = if renders { scene.renders_only() } else { None };
    all.filter(move |(id, object)| {
        if only.is_some_and(|only| !only.iter().any(|o| o.text() == Some(id))) {
            return false;
        }
        if blinks(object.all()) {
            shown(&now(scene, id, object, time))
        } else {
            shown(object)
        }
    })
}

fn want(node: &Name) -> Want {
    Want {
        node: node.clone(),
        facts: false,
    }
}

/// The first shape or geometry that came out.
fn shape_of(outcome: &Outcome) -> Option<Source> {
    let mut all = outcome.data.iter().flat_map(|all| all.iter());
    all.find_map(source_of)
}

pub(crate) fn source_of(data: &Data) -> Option<Source> {
    match data {
        Data::Field(shape) => Some(Source::Shape(shape.clone())),
        Data::Geometry(geometry) => Some(Source::Geometry(geometry.clone())),
        _ => None,
    }
}

impl Bodies {
    /// The solids and cuts it is made of, in meters. None of a mesh, points or curves.
    pub fn shape(&self) -> Option<&Arc<Shape>> {
        match &self.from {
            Source::Shape(shape) => Some(shape),
            Source::Geometry(_) => None,
        }
    }

    /// Where its free shapes go through themselves, by lines, in its own space in meters.
    pub fn crossings(&self) -> impl Iterator<Item = [V3; 2]> {
        let all = || self.shape().map(|shape| shape.crossings()).unwrap_or_default();
        self.crossings.get_or_init(all).iter().copied()
    }

    /// The edges of its free shapes between faces that lie in one plane, and the way out of it. Nothing on the surface shows them.
    pub fn partings(&self) -> impl Iterator<Item = ([V3; 2], V3)> {
        let all = || self.shape().map(|shape| shape.partings()).unwrap_or_default();
        self.partings.get_or_init(all).iter().copied()
    }

    /// What [`Surfaces`] has to get ready for it.
    pub(crate) fn needs(&self) -> impl Iterator<Item = Source> {
        let meshed = self
            .surfaces
            .iter()
            .filter(|(_, made)| !made.as_ref().is_some_and(|made| made.bare));
        let surfaces = meshed.map(|(shape, _)| Source::Shape(shape.clone()));
        surfaces.chain(self.later.then(|| self.from.clone()))
    }

    /// The same as the picture engine draws it, which needs no mesh. Until there is one the `Viewer` has that of `old`. None when the engine
    /// has no steps for a part of it.
    fn by_steps(self, old: &Bodies) -> Option<Bodies> {
        let gauge = Gauge::new(self.shape()?);
        let bounds = gauge.said();
        let drawn = Drawn::by_steps(&gauge).filter(|_| bounds.iter().flatten().all(|x| x.is_finite()))?;
        let bodies = old.bodies.iter().take(1).cloned();
        Some(Bodies {
            bodies: bodies.map(|body| Placed { bounds, ..body }).collect(),
            drawn: OnceLock::from(drawn),
            ..self
        })
    }

    /// The `Viewer` has a mesh of some of its solids and cuts, not their recipe.
    pub(crate) fn is_meshed(&self) -> bool {
        !self.surfaces.is_empty()
    }

    /// Some of it is not ready yet.
    fn waits(&self) -> bool {
        self.surfaces.iter().any(|(_, made)| made.is_none()) || self.later && self.bodies.is_empty() && !self.wrong
    }

    /// Something in it has no mesh, as the engine has steps for it.
    fn is_bare(&self) -> bool {
        self.surfaces
            .iter()
            .any(|(_, made)| made.as_ref().is_some_and(|made| made.bare))
    }

    /// No mesh in it has a finer one by now, no levels were made anew that were only moved, and nothing of it was lost on the disk.
    fn is_newest(&self, surfaces: &Surfaces, by_rays: bool) -> bool {
        let same = |(shape, made): &(_, Option<Arc<Surface>>)| {
            if made.as_ref().is_some_and(|made| made.bare) {
                return by_rays;
            }
            surfaces.get(shape).map(Arc::as_ptr) == made.as_ref().map(Arc::as_ptr)
        };
        let anew = surfaces.levels(&self.from).flatten().filter(|made| !made.moved);
        let is_old = |b: &Placed| match &b.look {
            Look::Levels(levels, _) => levels.is_lost() || levels.moved && (anew.is_some() || surfaces.is_exact()),
            Look::Recipe(..) => false,
        };
        let comes = self.waits() && self.later && surfaces.levels(&self.from).is_some();
        self.surfaces.iter().all(same) && !comes && !self.bodies.iter().any(is_old)
    }

    fn new(from: &Source, surfaces: &Surfaces) -> Bodies {
        Bodies {
            bodies: vec![],
            partly: false,
            wrong: false,
            lost: vec![],
            from: from.clone(),
            drawn: OnceLock::new(),
            surfaces: vec![],
            crossings: OnceLock::new(),
            partings: OnceLock::new(),
            later: false,
            number: surfaces.number,
        }
    }

    /// Geometry is ready to be drawn once it is in levels of detail.
    fn of_geometry(
        from: &Source,
        geometry: &Arc<Geometry>,
        surfaces: &Surfaces,
        at_once: bool,
        bench: &Bench,
    ) -> Result<Bodies> {
        let made = match surfaces.levels(from) {
            Some(made) => made,
            None if !surfaces.is_quick(geometry) => {
                let moved = at_once
                    .then(|| surfaces.at_once(geometry, bench))
                    .transpose()?
                    .flatten();
                if moved.is_none() {
                    return Ok(Bodies {
                        later: true,
                        ..Bodies::new(from, surfaces)
                    });
                }
                moved
            }
            None => surfaces.make(geometry, bench)?,
        };
        let later = !surfaces.is_quick(geometry);
        let Some(levels) = made else {
            // the others are drawn all the same
            return Ok(Bodies {
                wrong: true,
                later,
                ..Bodies::new(from, surfaces)
            });
        };
        let placed = levels.bounds().map(|bounds| Placed {
            look: Look::Levels(levels.clone(), None),
            bounds,
            exact: None,
            made_of: None,
        });
        Ok(Bodies {
            bodies: placed.into_iter().collect(),
            partly: levels.partly,
            lost: levels.lost.clone(),
            later,
            ..Bodies::new(from, surfaces)
        })
    }

    pub(crate) fn of(
        from: &Source,
        bodies: &mut HashSet<Arc<Body>>,
        surfaces: &Surfaces,
        by_rays: bool,
        at_once: bool,
        bench: &Bench,
    ) -> Result<Bodies> {
        let shape = match from {
            Source::Shape(shape) => shape,
            Source::Geometry(geometry) => return Bodies::of_geometry(from, geometry, surfaces, at_once, bench),
        };
        let stop = || bench.job.check();
        let (making, groups) = Making::of(shape);
        let meshes = making.surfaces.iter();
        let meshes: Vec<_> = meshes
            .map(|(shape, _)| {
                let bare = || by_rays.then(|| Surface::bare(shape)).flatten();
                (shape.clone(), surfaces.get(shape).cloned().or_else(bare))
            })
            .collect();
        let (mut partly, mut placed) = (making.partly, vec![]);
        for group in groups {
            let at = group[0].at;
            let made_of = group[0].tag.map(|tag| making.tags[tag as usize].clone());
            let mut made = vec![];
            match group[0].what {
                What::Round(round) => made.push(Body::round(round)),
                What::Surface(i) => {
                    let (Some(surface), spot) = (&meshes[i].1, &making.surfaces[i].1) else {
                        continue;
                    };
                    partly |= surface.partly;
                    if let Some(bounds) = surface.bounds(spot) {
                        let turn = std::array::from_fn(|r| std::array::from_fn(|k| spot.axes[k][r] * spot.size));
                        let at = spot.outside([0.0; 3]);
                        placed.push(Placed {
                            look: Look::Levels(surface.levels.clone(), Some(Matrix { turn, at })),
                            bounds,
                            exact: Some((surface.clone(), *spot)),
                            made_of: made_of.clone(),
                        });
                    }
                }
                What::Solid(_) => {
                    let steps: Vec<Step> = group.iter().filter_map(|p| p.step(at)).collect();
                    let short: Vec<Step> = steps.iter().copied().flat_map(shorter).collect();
                    let fits = plain(&group) || short.len() <= Recipe::MOST;
                    for steps in if fits { short } else { steps }.chunks(Recipe::MOST) {
                        made.extend(Body::recipe(making.recipe(steps))?);
                    }
                }
            }
            for body in made {
                placed.push(Placed {
                    made_of: made_of.clone(),
                    ..Placed::recipe(known(body, bodies, &stop)?, at)
                });
            }
        }
        Ok(Bodies {
            bodies: placed,
            partly,
            surfaces: meshes,
            // now, and not by the window when it first draws them
            partings: shape.partings().into(),
            ..Bodies::new(from, surfaces)
        })
    }
}

/// The one of `bodies` that is the same. A new one is made ready to draw.
fn known(mut body: Body, bodies: &mut HashSet<Arc<Body>>, stop: &dyn Fn() -> Result<()>) -> Result<Arc<Body>> {
    if let Some(known) = bodies.get(&body) {
        return Ok(known.clone());
    }
    stop()?;
    body.prepare();
    let body = Arc::new(body);
    bodies.insert(body.clone());
    Ok(body)
}

/// Gives each object a color that none before it has, as long as there are any. Which one it gets first goes by its name, so it mostly
/// keeps it when others come and go.
fn color_apart(all: &mut [Arc<Part>]) {
    const HUES: [f32; 9] = [0.0, 26.0, 50.0, 98.0, 160.0, 192.0, 222.0, 272.0, 322.0];
    const TONES: [[f32; 2]; 3] = [[0.5, 0.86], [0.68, 0.64], [0.24, 0.9]]; // how much of its hue, and how bright
    const MANY: u32 = (HUES.len() * TONES.len()) as u32;
    let mut taken = 0u32;
    for part in all {
        let bytes = part.object.bytes();
        let hash = bytes.fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
        if taken.count_ones() == MANY {
            taken = 0;
        }
        // the next one to try is of another hue and of another tone
        let tried = (0..MANY).map(|k| ((hash >> 8) + k * 10) % MANY);
        let at = tried.into_iter().find(|i| taken & 1 << i == 0).unwrap_or(0);
        taken |= 1 << at;
        let (hue, [much, bright]) = (HUES[at as usize % HUES.len()], TONES[at as usize / HUES.len()]);
        let color = [5.0, 3.0, 1.0].map(|shift| {
            let k = (shift + hue / 60.0) % 6.0;
            let on_screen = bright * (1.0 - much * k.min(4.0 - k).clamp(0.0, 1.0));
            on_screen * on_screen
        });
        if part.color != color {
            Arc::make_mut(part).color = color;
        }
    }
}
