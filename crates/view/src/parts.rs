// SPDX-License-Identifier: GPL-3.0-or-later
//! From shapes to what is drawn.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::{
    Bend, Contour, Edge, Join, Outline, Place, Point, Pulled, Recipe, Shape, ShapeKind, Solid, Step, turned,
};
use orrastra_geometry::Geometry;
use orrastra_jobs::Job;
use orrastra_nodes::{Data, Outcome, Results, Time, Want, at, places};
use orrastra_scene::{Frames, Matrix, Name, Object, Scene, V3, Value};
use orrastra_store::Lost;

use crate::body::{Body, Round, RoundKind};
use crate::crowd::{Crowd, looks};
use crate::mesh::Ray;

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
    frames: Frames,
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
    from: Source,
}

/// What came out of the node.
#[derive(Clone)]
enum Source {
    Shape(Arc<Shape>),
    Geometry(Arc<Geometry>),
}

impl Source {
    fn same(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Shape(a), Source::Shape(b)) => Arc::ptr_eq(a, b),
            (Source::Geometry(a), Source::Geometry(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct Placed {
    /// Where its middle stands in the shape's space, in meters.
    pub at: [f64; 3],
    pub body: Arc<Body>,
    /// All its places around `at`, if it is there more than once.
    pub(crate) crowd: Option<Arc<Crowd>>,
}

impl Placed {
    /// How often it is there.
    pub fn many_times(&self) -> usize {
        self.crowd.as_ref().map_or(1, |crowd| crowd.spots.len())
    }

    /// The box around it, from `at`, in millimeters.
    pub(crate) fn bounds(&self) -> [[f32; 3]; 2] {
        match &self.crowd {
            Some(crowd) => [crowd.low, crowd.high],
            None => [self.body.low, self.body.high].map(|end| end.map(|x| x * self.body.unit)),
        }
    }
}

/// An object without a shape. A few lines stand for it.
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
    /// Which results it was made from, when it waits for none of them.
    settled: Option<u64>,
    /// How many objects are drawn in part, and how many not at all because what was made can't be read.
    pub less: [usize; 2],
    /// Since when an object has changed together with its shape, and the shape is not worked out yet.
    pub waits: Option<Instant>,
}

/// So long an object that changed together with its shape is shown as it was, and all others with it. Joining, cutting and
/// applying would blink otherwise.
pub const HOLD: Duration = Duration::from_millis(100);

impl Parts {
    /// What has to be worked out to draw a scene.
    pub fn wants(scene: &Scene, time: Time) -> Vec<Want> {
        let nodes: Vec<&Name> = seen(scene, time).filter_map(|(_, object)| object.node()).collect();
        let mut known = HashSet::new();
        // always in the same order, so it is quick to see that the same is wanted
        nodes.into_iter().filter(|node| known.insert(*node)).map(want).collect()
    }

    /// What this version of a scene looks like at a moment, as far as its [`Parts::wants`] are worked out. What did not change is
    /// taken from `old`, and for up to [`HOLD`] all of it, see [`Parts::waits`]. A `job` has other threads help, and can be
    /// stopped.
    pub fn of(
        scene: &Scene,
        version: u64,
        time: Time,
        results: &Results,
        old: &Parts,
        job: Option<&Arc<Job>>,
    ) -> Result<Parts> {
        let stop = || job.map_or(Ok(()), |job| job.check());
        let goes_on = old.of.0 == version && old.of.1.fps == time.fps;
        if goes_on && old.of.1 == time && old.settled == Some(results.changes) {
            return Ok(old.clone());
        }
        let movers = goes_on.then(|| old.movers.clone().unwrap_or_else(|| Arc::new(scene.movers())));
        let still = |id: &Name| movers.as_ref().is_some_and(|movers| !movers.contains(id));
        let since = old.waits.unwrap_or_else(Instant::now);
        let held = |movers| Parts {
            waits: Some(since),
            movers,
            ..old.clone()
        };
        // nothing has to be worked out to know that an object and its shape will both change
        let both = |p: &Arc<Part>| !p.frames.has(time.frame) && !still(&p.object);
        if goes_on && results.time != time && since.elapsed() < HOLD && old.all.iter().any(both) {
            return Ok(held(movers));
        }
        let mut bodies = None;
        let mut all = Vec::with_capacity(old.all.len());
        let (mut shapes, mut empties) = (HashMap::<Name, Arc<Bodies>>::new(), vec![]);
        let same_scene = results.version == version || scene.differs(&results.scene).is_empty();
        let of_now = |outcome: &Outcome| {
            let same_pace = results.time.fps == time.fps;
            same_scene && (results.time == time || same_pace && outcome.frames.has(time.frame))
        };
        let (mut waits, mut settled) = (false, true);
        let mut less = [0; 2];
        let selectable = scene.all_shown("selectable");
        let mut left = old.all.iter().peekable(); // both by id, so nothing has to be looked up
        let seen = seen(scene, time).map(|(id, object)| {
            while left.next_if(|p| p.object < *id).is_some() {}
            let before = left.next_if(|p| p.object == *id);
            let stand = match before {
                _ if !still(id) => None,
                Some(before) => Some(Stand::Shape(before.place, before.origin)),
                None => old.empty(id).cloned().map(Stand::Empty),
            };
            (id, object, before, stand)
        });
        let seen: Vec<_> = seen.collect();
        let others = seen.iter().filter(|(.., stand)| stand.is_none());
        let others = others.map(|(id, ..)| (*id).clone()).collect();
        let mut stands = Stand::all(scene, time, others, job)?.into_iter();
        // then an object has the shape it had
        let same_results = goes_on && old.settled == Some(results.changes);
        for (i, (id, object, before, stand)) in seen.into_iter().enumerate() {
            if i % 256 == 0 {
                stop()?;
            }
            let stand = stand.or_else(|| stands.next()).expect("one for each of the others");
            let ((place, origin), node) = match (stand, object.node()) {
                (Stand::Shape(place, origin), Some(node)) => ((place, origin), node),
                (Stand::Empty(empty), _) => {
                    empties.push(empty);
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
                        ..Part::clone(before)
                    }));
                }
                if all.len() > many {
                    less[0] += usize::from(before.shape.partly);
                }
                continue;
            }
            let outcome = results.all.get(&want(node));
            let comes = match outcome {
                Some(outcome) => outcome.wrong.is_none() && (!of_now(outcome) || outcome.old || outcome.data.is_none()),
                None => true,
            };
            settled &= !comes;
            waits |= comes && before.is_some_and(|before| before.node != *node || before.place != place);
            let shape = match shapes.get(node) {
                Some(shape) => shape.clone(),
                None => {
                    let Some(from) = outcome.and_then(shape_of) else {
                        // until its own shape is there
                        all.extend(before.filter(|_| comes).cloned());
                        continue;
                    };
                    let before = old.shapes.get(node).filter(|s| s.from.same(&from));
                    let shape = match before {
                        Some(shape) => shape.clone(),
                        None => {
                            let bodies = bodies.get_or_insert_with(|| {
                                let known = old.shapes.values().flat_map(|s| &s.bodies);
                                known.map(|b| b.body.clone()).collect::<HashSet<Arc<Body>>>()
                            });
                            Arc::new(Bodies::of(&from, bodies, &stop)?)
                        }
                    };
                    shapes.insert(node.clone(), shape.clone());
                    shape
                }
            };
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
                color: color(id),
                selectable,
                frames,
            }));
        }
        if waits && since.elapsed() < HOLD {
            return Ok(held(movers.or(old.movers.clone())));
        }
        // what is the same is the same one, so whoever has it needn't look at it again
        let mut both = all.iter().zip(&*old.all);
        let same = all.len() == old.all.len();
        let places = match same && both.clone().all(|(a, b)| a.object == b.object) {
            true => old.places.clone(),
            false => {
                let places = all.iter().enumerate().map(|(i, p)| (p.object.clone(), i as u32));
                Arc::new(places.collect())
            }
        };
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
        let same = same && both.all(|(a, b)| Arc::ptr_eq(a, b));
        Ok(Parts {
            places,
            all: if same { old.all.clone() } else { all.into() },
            empties: empties.into(),
            shapes,
            less,
            of: (version, time),
            movers,
            settled: settled.then_some(results.changes),
            waits: waits.then_some(since),
        })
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

    /// The box around some of them, in meters.
    pub fn bounds<'a>(parts: impl Iterator<Item = &'a Arc<Part>>) -> Option<(V3, V3)> {
        let all = parts.flat_map(|part| part.shape.bodies.iter().map(move |b| (part, b)));
        let corners = all.flat_map(|(part, p)| {
            let ends = p.bounds();
            (0..8).map(move |k| {
                let end = |i: usize| p.at[i] + f64::from(ends[k >> i & 1][i]) / MM;
                part.place.point(std::array::from_fn(end))
            })
        });
        corners.fold(None, |all: Option<(V3, V3)>, c| {
            let (low, high) = all.unwrap_or((c, c));
            Some((
                std::array::from_fn(|i| low[i].min(c[i])),
                std::array::from_fn(|i| high[i].max(c[i])),
            ))
        })
    }
}

/// Where a ray comes into the box of a body, or of all its places.
pub(crate) struct Near<'a> {
    /// How far that is, in meters.
    enter: f64,
    part: &'a Arc<Part>,
    placed: &'a Placed,
    /// The ray from there, in millimeters, and how many meters one of them is.
    ray: Ray,
    meters: f64,
}

impl Near<'_> {
    /// Where the ray meets the body, in meters from where it starts.
    pub fn hit(&self) -> Option<f64> {
        let body = &self.placed.body;
        let far = match &self.placed.crowd {
            Some(crowd) => crowd.hit(self.ray, |ray| body.hit(ray)),
            None => body.hit(self.ray),
        };
        Some(self.enter + f64::from(far?) * self.meters)
    }
}

impl Part {
    /// The bodies whose boxes a ray goes through, from a point in meters. Lines and dots beside it count too: up to `slack` meters
    /// off where it starts, and so much more for each meter along it.
    pub(crate) fn near(self: &Arc<Part>, from: V3, way: V3, slack: [f64; 2]) -> impl Iterator<Item = Near<'_>> {
        // followed in the shape's own space, where an uneven scale changes nothing
        let (from, way) = (self.back.point(from), self.back.way(way));
        let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
        let way = way.map(|x| x / long);
        let (near, grow) = (slack[0] * long * MM, slack[1]);
        self.shape.bodies.iter().filter_map(move |placed| {
            let from: V3 = std::array::from_fn(|i| (from[i] - placed.at[i]) * MM);
            let [low, high] = placed.bounds().map(|end| end.map(f64::from));
            // no part of the box is farther along the ray
            let last = (0..3).map(|i| ((low[i] - from[i]) * way[i]).max((high[i] - from[i]) * way[i]));
            let slack = near + grow * last.sum::<f64>().max(0.0);
            let (mut enter, mut leave) = (0f64, f64::MAX);
            for i in 0..3 {
                let step = if way[i].abs() < 1e-9 { 1e-9 } else { way[i] };
                let (a, b) = ((low[i] - slack - from[i]) / step, (high[i] + slack - from[i]) / step);
                (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
            }
            let meters = 1.0 / MM / long;
            let met = enter <= leave;
            // near the box, where numbers are finer, but not on it: what lies in its sides would be behind the ray
            let enter = (enter - f64::from(placed.body.unit) - enter * 1e-6).max(0.0);
            met.then(|| Near {
                enter: enter * meters,
                part: self,
                placed,
                ray: Ray {
                    from: std::array::from_fn(|i| (from[i] + way[i] * enter) as f32),
                    way: way.map(|x| x as f32),
                    near: (near + grow * enter) as f32,
                    grow: grow as f32,
                },
                meters,
            })
        })
    }
}

/// What has to be known of an object at each frame.
enum Stand {
    /// From its shape's space to the world, and where its origin is.
    Shape(Matrix, V3),
    Empty(Empty),
}

impl Stand {
    /// How these are at a moment. In a scene where everything moves this is most of the work of a frame, so it is shared out.
    fn all(scene: &Scene, time: Time, ids: Vec<Name>, job: Option<&Arc<Job>>) -> Result<Vec<Stand>> {
        const AT_ONCE: usize = 256;
        let Some(job) = job.filter(|_| ids.len() > AT_ONCE) else {
            return Ok(Stand::some(scene, time, &ids));
        };
        let (scene, many) = (scene.clone(), ids.len());
        let some = move |i: usize| {
            let ids = ids.chunks(AT_ONCE).nth(i).unwrap_or_default();
            Ok(Stand::some(&scene, time, ids))
        };
        Ok(job.share(many.div_ceil(AT_ONCE), some)?.into_iter().flatten().collect())
    }

    fn some(scene: &Scene, time: Time, ids: &[Name]) -> Vec<Stand> {
        let (mut stand, selectable) = (places(scene, time), scene.all_shown("selectable"));
        let one = |id: &Name| {
            let (place, origin) = stand.world_and_origin(id).unwrap_or((Matrix::NONE, [0.0; 3]));
            let object = stand.object(id).unwrap_or_default();
            if object.node().is_some() {
                return Stand::Shape(place, origin);
            }
            let number = |s: Option<&Value>| s.and_then(Value::number).unwrap_or_default();
            let display = object.setting("display_type").and_then(Value::text);
            Stand::Empty(Empty {
                object: id.clone(),
                frame: stand.frame(id).unwrap_or(Matrix::NONE),
                display: display.unwrap_or_default().into(),
                size: number(object.setting("display_size")),
                selectable: selectable(&object),
            })
        };
        ids.iter().map(one).collect()
    }
}

/// The objects that are not hidden then. By id, which is always the same order.
fn seen(scene: &Scene, time: Time) -> impl Iterator<Item = (&Name, &Arc<Object>)> {
    let (all, shown) = (scene.objects().iter(), scene.all_shown("view"));
    let (now, blinks) = (at(time).object, scene.all_driven(&["view", "viewport"]));
    all.filter(move |(id, object)| {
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
    all.find_map(|data| match data {
        Data::Field(shape) => Some(Source::Shape(shape.clone())),
        Data::Geometry(geometry) => Some(Source::Geometry(geometry.clone())),
        _ => None,
    })
}

impl Bodies {
    fn of(from: &Source, bodies: &mut HashSet<Arc<Body>>, stop: &dyn Fn() -> Result<()>) -> Result<Bodies> {
        let shape = match from {
            Source::Shape(shape) => shape,
            Source::Geometry(geometry) => {
                let looks = match looks(geometry, stop) {
                    Ok(looks) => looks,
                    // whoever asked has it made again
                    Err(e) if e.chain().any(|e| e.is::<Lost>()) => return Err(e),
                    Err(_) => {
                        stop()?;
                        // the others are drawn all the same
                        return Ok(Bodies {
                            bodies: vec![],
                            partly: false,
                            wrong: true,
                            lost: vec![],
                            from: from.clone(),
                        });
                    }
                };
                let mut placed = vec![];
                for look in looks.all {
                    let crowd = look.crowd.map(Arc::new);
                    let at = crowd.as_ref().map_or(look.middle, |crowd| crowd.middle);
                    for body in look.meshes.into_iter().filter_map(Body::mesh) {
                        let (body, crowd) = (known(body, bodies, stop)?, crowd.clone());
                        placed.push(Placed { at, body, crowd });
                    }
                }
                return Ok(Bodies {
                    bodies: placed,
                    partly: looks.partly,
                    wrong: false,
                    lost: looks.lost,
                    from: from.clone(),
                });
            }
        };
        let mut making = Making {
            left: VISITS,
            partly: false,
            points: vec![],
        };
        let mut placed = vec![];
        for group in making.groups(shape, &Frame::NONE, 0) {
            let at = group[0].at;
            let mut made = vec![];
            if let What::Round(round) = group[0].what {
                making.partly |= group.len() > 1;
                made.push(Some(Body::round(round)));
            } else {
                making.partly |= group.iter().any(|p| matches!(p.what, What::Round(_)));
                let steps: Vec<Step> = group.iter().filter_map(|p| p.step(at)).flat_map(shorter).collect();
                let apart = plain(&group);
                making.partly |= steps.len() > Recipe::MOST && !apart;
                for steps in steps.chunks(Recipe::MOST).take(if apart { usize::MAX } else { 1 }) {
                    made.push(Body::recipe(making.recipe(steps))?);
                }
            }
            for body in made.into_iter().flatten() {
                let body = known(body, bodies, stop)?;
                let crowd = None;
                placed.push(Placed { at, body, crowd });
            }
        }
        Ok(Bodies {
            bodies: placed,
            partly: making.partly,
            wrong: false,
            lost: vec![],
            from: from.clone(),
        })
    }
}

/// The one of `bodies` that is the same. A new one is made ready to draw.
fn known(mut body: Body, bodies: &mut HashSet<Arc<Body>>, stop: &dyn Fn() -> Result<()>) -> Result<Arc<Body>> {
    if let Some(known) = bodies.get(&body) {
        return Ok(known.clone());
    }
    body.prepare(stop)?;
    let body = Arc::new(body);
    bodies.insert(body.clone());
    Ok(body)
}

/// A long tube as many short ones, so the card can sort them into its cells and look at the near ones only.
fn shorter(step: Step) -> Vec<Step> {
    const LONG: u32 = 9; // points
    match step.solid.outline {
        Outline::Tube { first, many } if many > LONG && step.seam.size == 0.0 => (0..many - 1)
            .step_by(LONG as usize - 1)
            .map(|i| {
                let (first, many) = (first + i, LONG.min(many - i));
                let outline = Outline::Tube { first, many };
                let solid = Solid { outline, ..step.solid };
                Step { solid, ..step }
            })
            .collect(),
        _ => vec![step],
    }
}

/// A color of its own for each object, always the same one.
fn color(name: &str) -> [f32; 3] {
    let hash = name
        .bytes()
        .fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let hue = (hash >> 8) as f32 / (1 << 24) as f32 * 6.0;
    let one = |shift: f32| {
        let k = (hue + shift) % 6.0;
        0.42 + 0.38 * (2.0 - (k - 3.0).abs()).clamp(0.0, 1.0)
    };
    [one(3.0), one(1.0), one(5.0)]
}

/// Joined and cut one after the other. Nothing in it is ever empty.
type Group = Vec<Piece>;

/// Whether it is only solids beside each other, or into each other without a seam.
fn plain(group: &[Piece]) -> bool {
    group.iter().all(|p| p.join == Join::Add) && group.iter().skip(1).all(|p| p.seam.size == 0.0)
}

/// Makes one of all that are plain, for the card looks up many solids in one recipe quicker than in many.
fn gather(groups: Vec<Group>) -> Vec<Group> {
    let mut all: Vec<Group> = vec![];
    let mut first = None;
    for mut group in groups {
        let solid = group.iter().all(|p| matches!(p.what, What::Solid(_)));
        match first {
            Some(i) if solid && plain(&group) => {
                let known: &mut Group = &mut all[i];
                known.append(&mut group);
            }
            _ => {
                if solid && plain(&group) {
                    first = Some(all.len());
                }
                all.push(group);
            }
        }
    }
    all
}

#[derive(Clone, Copy)]
struct Piece {
    what: What,
    at: [f64; 3],
    join: Join,
    seam: Edge,
}

#[derive(Clone, Copy)]
enum What {
    Solid(Solid), // but for where it stands
    Round(Round),
}

impl Piece {
    fn step(&self, middle: [f64; 3]) -> Option<Step> {
        let What::Solid(mut solid) = self.what else { return None };
        // Without the last digits, so the same bolt in two places is the same body.
        solid.place.at = std::array::from_fn(|i| (((self.at[i] - middle[i]) * MM * 1e4).round() / 1e4) as f32);
        let (join, seam) = (self.join, self.seam);
        Some(Step { solid, join, seam })
    }
}

/// Where a shape's own axes and middle lie in the world.
#[derive(Clone, Copy)]
struct Frame {
    axes: [[f64; 3]; 3],
    at: [f64; 3],
    size: f64,
}

impl Frame {
    const NONE: Frame = Frame {
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        at: [0.0; 3],
        size: 1.0,
    };

    fn out(&self, p: [f64; 3]) -> [f64; 3] {
        let turned = self.turn(p);
        std::array::from_fn(|i| self.at[i] + turned[i] * self.size)
    }

    fn turn(&self, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| (0..3).map(|k| self.axes[k][i] * p[k]).sum())
    }

    /// One inside this one: scaled, turned about X, then Y, then Z, then moved.
    fn then(&self, at: [f64; 3], degrees: [f64; 3], size: f64) -> Frame {
        Frame {
            axes: turned(degrees).map(|a| self.turn(a)),
            at: self.out(at),
            size: self.size * size,
        }
    }
}

/// How many shapes one object is looked through for. A shape can be used twice by a shape that is used twice, and so on: far
/// more of it than [`Recipe::MOST`] would ever be drawn.
const VISITS: usize = 16 * Recipe::MOST;
const DEEPEST: usize = 200;

struct Making {
    left: usize,
    partly: bool,
    points: Vec<Point>,
}

impl Making {
    /// What a shape is made of: all of these together.
    fn groups(&mut self, shape: &Shape, frame: &Frame, deep: usize) -> Vec<Group> {
        self.partly |= shape.partly;
        if self.left == 0 || deep == DEEPEST {
            self.partly = true;
            return vec![];
        }
        self.left -= 1;
        let mm = |x: f64| (x * frame.size * MM) as f32;
        let round = |at: [f64; 3], degrees, kind| {
            let axes = frame.then(at, degrees, 1.0).axes.map(|a| a.map(|x| x as f32));
            (What::Round(Round { axes, kind }), at)
        };
        let (what, at) = match &shape.kind {
            ShapeKind::Unknown => return vec![],
            ShapeKind::Placed { at, degrees, size, of } => {
                return self.groups(of, &frame.then(*at, *degrees, *size), deep + 1);
            }
            ShapeKind::Joined { a, b, how, seam } => return self.joined(a, b, *how, *seam, frame, deep),
            ShapeKind::Cone { at, degrees, size } => round(*at, *degrees, RoundKind::Cone(size.map(mm))),
            ShapeKind::Torus { at, degrees, size } => round(*at, *degrees, RoundKind::Torus(size.map(mm))),
            ShapeKind::Pulled(pulled) => self.pulled(pulled, frame),
        };
        vec![vec![Piece {
            what,
            at: frame.out(at),
            join: Join::Add,
            seam: Edge::SHARP,
        }]]
    }

    fn pulled(&mut self, pulled: &Pulled, frame: &Frame) -> (What, [f64; 3]) {
        let f = frame.then(pulled.at, pulled.degrees, 1.0);
        let mm = |x: f64| (x * f.size * MM) as f32;
        let edge = |bend: Bend| Edge {
            size: mm(bend.size),
            flat: bend.flat,
        };
        let (first, mut at) = (self.points.len() as u32, pulled.at);
        let outline = match &pulled.outline {
            Contour::Box => Outline::Box,
            Contour::Circle => Outline::Circle,
            Contour::Sides(many) => Outline::Sides(*many),
            Contour::Drawn(points) => {
                let points = points.iter().map(|[x, y]| [mm(*x), mm(*y), 0.0, 0.0]);
                self.points.extend(points);
                let many = self.points.len() as u32 - first;
                Outline::Drawn { first, many }
            }
            Contour::Tube(points) => {
                let middle = points[0].0;
                at = middle;
                let points = points.iter().map(|(at, r)| {
                    let [x, y, z] = std::array::from_fn(|k| mm(at[k] - middle[k]));
                    [x, y, z, mm(*r)]
                });
                self.points.extend(points);
                let many = self.points.len() as u32 - first;
                Outline::Tube { first, many }
            }
        };
        let [x, y, out] = f.axes.map(|a| a.map(|x| x as f32));
        let place = Place {
            at: [0.0; 3],
            x,
            y,
            out,
        };
        let solid = Solid {
            place: if pulled.turn == 0.0 {
                place
            } else {
                place.turned(pulled.turn as f32)
            },
            outline,
            half: pulled.half.map(mm),
            corner: edge(pulled.corner),
            low: -mm(pulled.tall),
            high: mm(pulled.tall),
            low_edge: edge(pulled.low),
            high_edge: edge(pulled.high),
            wall: 0.0,
            copies: 1,
            spacing: 0.0,
            block: pulled.block,
        };
        (What::Solid(solid), at)
    }

    fn joined(&mut self, a: &Shape, b: &[Arc<Shape>], how: Join, seam: Bend, frame: &Frame, deep: usize) -> Vec<Group> {
        let mut made = self.groups(a, frame, deep + 1);
        let seam = Edge {
            size: (seam.size * frame.size * MM) as f32,
            flat: seam.flat,
        };
        for b in b {
            let other = self.groups(b, frame, deep + 1);
            match how {
                Join::Add if seam.size > 0.0 => made = self.seamed(made, other, seam),
                Join::Add => {
                    made.extend(other);
                    made = gather(made);
                }
                Join::Cut => {
                    let cuts: Vec<_> = other.iter().flatten().filter(|p| p.join == Join::Add).collect();
                    self.partly |= !other.iter().all(|g| plain(g)) || seam.size > 0.0 && cuts.len() > 1;
                    let join = Join::Cut;
                    for group in &mut made {
                        let room = (Recipe::MOST + 1).saturating_sub(group.len()); // one too many is noticed later
                        group.extend(cuts.iter().take(room).map(|p| Piece { join, seam, ..**p }));
                    }
                }
            }
        }
        made
    }

    /// These steps with the points they use.
    fn recipe(&self, steps: &[Step]) -> Recipe {
        let (mut steps, mut points) = (steps.to_vec(), vec![]);
        for step in &mut steps {
            if let Outline::Drawn { first, many } | Outline::Tube { first, many } = &mut step.solid.outline {
                let own = &self.points[*first as usize..][..*many as usize];
                *first = points.len() as u32;
                points.extend(own);
            }
        }
        Recipe { steps, points }
    }

    /// Joins all of `a` to all of `b` with a seam. The seam of a few shapes together with another is all of their seams with it
    /// together, so each two can be looked at alone.
    fn seamed(&mut self, a: Vec<Group>, b: Vec<Group>, seam: Edge) -> Vec<Group> {
        const MANY: usize = 64;
        let mut all = vec![];
        for (g, h) in a.iter().flat_map(|g| b.iter().map(move |h| (g, h))) {
            let (to, add) = if plain(h) && (!plain(g) || h.len() <= g.len()) {
                (g, h)
            } else {
                (h, g)
            };
            if !plain(add) || all.len() + add.len() > MANY || to.len() > Recipe::MOST {
                self.partly = true;
                return gather(a.into_iter().chain(b).collect());
            }
            for piece in add {
                let piece = Piece { seam, ..*piece };
                all.push(to.iter().copied().chain([piece]).collect());
            }
        }
        if a.is_empty() || b.is_empty() {
            gather(a.into_iter().chain(b).collect())
        } else {
            all
        }
    }
}
