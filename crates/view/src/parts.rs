// SPDX-License-Identifier: GPL-3.0-or-later
//! From shapes to what is drawn.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::{Recipe, Shape, Spot, Step, dot, unit};
use orrastra_geometry::Geometry;
use orrastra_nodes::{Data, Outcome, Results, Time, Want, at, places};
use orrastra_scene::{Matrix, Name, Object, Scene, V3, Value};
use orrastra_store::Lost;

use crate::body::Body;
use crate::crowd::{Crowd, looks};
use crate::making::{Making, What, plain, shorter};
use crate::mesh::Ray;
use crate::surfaces::{Surface, Surfaces};

pub(crate) const MM: f64 = 1000.0; // recipes are in millimeters, scenes in meters

/// One object as it is drawn.
#[derive(Clone)]
pub struct Part {
    pub object: Name,
    pub node: Name,
    /// From the shape's space to the world, in meters, and the way back.
    pub place: Matrix,
    pub back: Matrix,
    pub shape: Arc<Bodies>,
    pub color: [f32; 3],
    /// A click can pick it.
    pub selectable: bool,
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
    /// The shapes in it that are drawn as a mesh, and that mesh, once there is one.
    surfaces: Vec<(Arc<Shape>, Option<Arc<Surface>>)>,
}

/// What came out of the node.
#[derive(Clone)]
pub(crate) enum Source {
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
    /// What it is a mesh of, and where that stands: a click goes to the shape itself.
    exact: Option<(Arc<Surface>, Spot)>,
}

impl Placed {
    /// How often it is there.
    pub fn many_times(&self) -> usize {
        self.crowd.as_ref().map_or(1, |crowd| crowd.spots.len())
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
        let [low, high] = self.bounds();
        let is_shown = (0..3).all(|k| {
            let at = from[k] + way[k] * far - self.at[k];
            f64::from(low[k]) / MM - room <= at && at <= f64::from(high[k]) / MM + room
        });
        is_shown.then_some(far)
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
    /// The shapes that [`Surfaces`] has to have a mesh of.
    pub(crate) surfaces: Arc<[Arc<Shape>]>,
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
        let nodes: HashSet<&Name> = seen(scene, time).filter_map(|(_, object)| object.node()).collect();
        nodes.into_iter().map(want).collect()
    }

    /// What a scene looks like at a moment, as far as its [`Parts::wants`] are worked out. What did not change is taken from `old`, and
    /// for up to [`HOLD`] all of it, see [`Parts::waits`]. `stop` is asked now and then.
    pub fn of(
        scene: &Scene,
        time: Time,
        results: &Results,
        surfaces: &Surfaces,
        old: &Parts,
        stop: impl Fn() -> Result<()>,
    ) -> Result<Parts> {
        let known = old.shapes.values().flat_map(|s| &s.bodies);
        let mut bodies: HashSet<Arc<Body>> = known.map(|b| b.body.clone()).collect();
        let mut all = Vec::with_capacity(old.all.len());
        let (mut shapes, mut empties) = (HashMap::<Name, Arc<Bodies>>::new(), vec![]);
        let mut stand = places(scene, time);
        let of_now = results.time == time && scene.differs(&results.scene).is_empty();
        let mut waits = false;
        let mut less = [0; 2];
        let selectable = scene.all_shown("selectable");
        for (i, (id, object)) in seen(scene, time).enumerate() {
            if i % 256 == 0 {
                stop()?;
            }
            let Some(node) = object.node() else {
                let object = stand.object(id).unwrap_or(Cow::Borrowed(object));
                let number = |s: Option<&Value>| s.and_then(Value::number).unwrap_or_default();
                let display = object.setting("display_type").and_then(Value::text);
                empties.push(Empty {
                    object: id.clone(),
                    frame: stand.frame(id).unwrap_or(Matrix::NONE),
                    display: display.unwrap_or_default().into(),
                    size: number(object.setting("display_size")),
                    selectable: selectable(&object),
                });
                continue;
            };
            let before = old.places.get(id).map(|p| &old.all[*p as usize]);
            let outcome = results.all.get(&want(node));
            let comes = match outcome {
                Some(outcome) => outcome.wrong.is_none() && (!of_now || outcome.old || outcome.data.is_none()),
                None => true,
            };
            let place = stand.world(id).unwrap_or(Matrix::NONE);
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
                    let before = before.filter(|s| s.is_newest(surfaces));
                    let shape = match before {
                        Some(shape) => shape.clone(),
                        None => Arc::new(Bodies::of(&from, &mut bodies, surfaces, &stop)?),
                    };
                    shapes.insert(node.clone(), shape.clone());
                    shape
                }
            };
            if shape.waits() && before.is_some() {
                waits |= before.is_some_and(|before| before.place != place);
                all.extend(before.cloned());
                continue;
            }
            less[1] += usize::from(shape.wrong);
            if shape.bodies.is_empty() {
                continue;
            }
            let Some(back) = place.back() else { continue }; // a scale of zero: nothing to see
            less[0] += usize::from(shape.partly);
            let selectable = selectable(object);
            if let Some(before) = before
                && before.place == place
                && before.node == *node
                && before.selectable == selectable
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
                shape,
                color: color(id),
                selectable,
            }));
        }
        let needs = shapes.values().flat_map(|shape| shape.needs());
        let needs: HashMap<_, _> = needs.map(|shape| (Arc::as_ptr(shape), shape.clone())).collect();
        let surfaces: Arc<[Arc<Shape>]> = needs.into_values().collect();
        let since = waits.then(|| old.waits.unwrap_or_else(Instant::now));
        if since.is_some_and(|since| since.elapsed() < HOLD) {
            return Ok(Parts {
                waits: since,
                surfaces,
                ..old.clone()
            });
        }
        let places = all.iter().enumerate().map(|(i, p)| (p.object.clone(), i as u32));
        Ok(Parts {
            places: Arc::new(places.collect()),
            all: all.into(),
            empties: empties.into(),
            shapes: Arc::new(shapes),
            surfaces,
            less,
            waits: since,
        })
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
    /// Where all of it starts and which way it goes in the space of the shape, in meters.
    own: [V3; 2],
}

impl Near<'_> {
    /// Where the ray meets the body, in meters from where it starts.
    pub fn hit(&self) -> Option<f64> {
        let body = &self.placed.body;
        if let Some(exact) = &self.placed.exact {
            let [from, way] = self.own;
            // meters of the world for each of its own
            let size = self.meters * MM;
            let far = self.placed.exactly(exact, from, way, self.enter / size)?;
            return Some(far * size);
        }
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
        let own = [from, way];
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
                own,
            })
        })
    }
}

/// The objects that are not hidden then. By id, which is always the same order.
fn seen(scene: &Scene, time: Time) -> impl Iterator<Item = (&Name, &Arc<Object>)> {
    let (all, shown) = (scene.objects().iter(), scene.all_shown("view"));
    let now = at(time).object;
    all.filter(move |(id, object)| shown(&now(scene, id, object, time)))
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
    /// The shapes in it that are drawn as a mesh.
    pub(crate) fn needs(&self) -> impl Iterator<Item = &Arc<Shape>> {
        self.surfaces.iter().map(|(shape, _)| shape)
    }

    /// Some of it has no mesh yet.
    fn waits(&self) -> bool {
        self.surfaces.iter().any(|(_, made)| made.is_none())
    }

    /// No mesh in it has a finer one by now.
    fn is_newest(&self, surfaces: &Surfaces) -> bool {
        let mut all = self.surfaces.iter();
        all.all(|(shape, made)| surfaces.get(shape).map(Arc::as_ptr) == made.as_ref().map(Arc::as_ptr))
    }

    pub(crate) fn of(
        from: &Source,
        bodies: &mut HashSet<Arc<Body>>,
        surfaces: &Surfaces,
        stop: &dyn Fn() -> Result<()>,
    ) -> Result<Bodies> {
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
                            surfaces: vec![],
                        });
                    }
                };
                let mut placed = vec![];
                for look in looks.all {
                    let crowd = look.crowd.map(Arc::new);
                    let at = crowd.as_ref().map_or(look.middle, |crowd| crowd.middle);
                    for body in look.meshes.into_iter().filter_map(Body::mesh) {
                        let (body, crowd) = (known(body, bodies, stop)?, crowd.clone());
                        let exact = None;
                        placed.push(Placed { at, body, crowd, exact });
                    }
                }
                return Ok(Bodies {
                    bodies: placed,
                    partly: looks.partly,
                    wrong: false,
                    lost: looks.lost,
                    from: from.clone(),
                    surfaces: vec![],
                });
            }
        };
        let (making, groups) = Making::of(shape);
        let meshes = making.surfaces.iter();
        let meshes: Vec<_> = meshes
            .map(|(shape, _)| (shape.clone(), surfaces.get(shape).cloned()))
            .collect();
        let (mut partly, mut placed) = (making.partly, vec![]);
        for group in groups {
            let at = group[0].at;
            let mut made = vec![];
            match group[0].what {
                What::Round(round) => made.push(Body::round(round)),
                What::Surface(i) => {
                    let (Some(surface), spot) = (&meshes[i].1, &making.surfaces[i].1) else {
                        continue;
                    };
                    partly |= surface.partly;
                    if let Some((body, at)) = surface.body(spot) {
                        placed.push(Placed {
                            at,
                            body: known(body, bodies, stop)?,
                            crowd: None,
                            exact: Some((surface.clone(), *spot)),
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
                    at,
                    body: known(body, bodies, stop)?,
                    crowd: None,
                    exact: None,
                });
            }
        }
        Ok(Bodies {
            bodies: placed,
            partly,
            wrong: false,
            lost: vec![],
            from: from.clone(),
            surfaces: meshes,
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
