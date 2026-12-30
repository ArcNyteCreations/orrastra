// SPDX-License-Identifier: GPL-3.0-or-later
//! From shapes to what is drawn.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{
    Bend, Contour, Edge, Join, Outline, Place, Point, Pulled, Recipe, Shape, ShapeKind, Solid, Step, V3, turned,
};
use orrastra_nodes::{Data, Outcome, Results, Want};
use orrastra_scene::{Map, Name, Scene, Value};

use crate::body::{Body, Round, RoundKind};

const MM: f64 = 1000.0; // recipes are in millimeters, scenes in meters

/// One object as it is drawn.
#[derive(Clone)]
pub struct Part {
    pub object: Name,
    pub node: Name,
    /// Where it stands, in meters.
    pub at: [f64; 3],
    /// What it is made of. A join without a seam needs no recipe that holds both sides.
    pub bodies: Vec<Placed>,
    pub color: [f32; 3],
    /// Something in it is not drawn yet, or not as it should be.
    pub partly: bool,
    from: Arc<Shape>,
}

#[derive(Clone)]
pub struct Placed {
    /// Where its middle stands, in meters.
    pub at: [f64; 3],
    pub body: Arc<Body>,
}

/// Everything there is to see in a scene.
#[derive(Clone, Default)]
pub struct Parts {
    pub all: Arc<[Arc<Part>]>,
    /// By node: where in `all` it is.
    pub places: Arc<HashMap<Name, u32>>,
}

impl Parts {
    /// What has to be worked out to draw a scene.
    pub fn wants(scene: &Scene) -> Vec<Want> {
        seen(scene).map(|(_, _, node)| want(node)).collect()
    }

    /// What a scene looks like, as far as its [`Parts::wants`] are worked out. What did not change is taken from `old`. `stop`
    /// is asked now and then.
    pub fn of(scene: &Scene, results: &Results, old: &Parts, stop: impl Fn() -> Result<()>) -> Result<Parts> {
        let mut bodies: HashSet<Arc<Body>> = old.all.iter().flat_map(|p| &p.bodies).map(|b| b.body.clone()).collect();
        let mut all = Vec::with_capacity(old.all.len());
        for (i, (name, _, node)) in seen(scene).enumerate() {
            if i % 256 == 0 {
                stop()?;
            }
            let Some(shape) = results.all.get(&want(node)).and_then(shape) else {
                continue;
            };
            let before = old.places.get(node).map(|p| &old.all[*p as usize]);
            if let Some(before) = before
                && before.object == *name
                && Arc::ptr_eq(&before.from, shape)
            {
                all.push(before.clone());
                continue;
            }
            if let Some(part) = Part::of(name, node, shape, &mut bodies)? {
                all.push(Arc::new(part));
            }
        }
        let places = all.iter().enumerate().map(|(i, p)| (p.node.clone(), i as u32));
        Ok(Parts {
            places: Arc::new(places.collect()),
            all: all.into(),
        })
    }

    /// The first part a ray meets, from a point in meters, and how many meters away.
    pub fn hit(&self, from: [f64; 3], way: [f64; 3]) -> Option<(f64, &Arc<Part>)> {
        let way32 = way.map(|x| x as f32);
        let bodies = self
            .all
            .iter()
            .flat_map(|part| part.bodies.iter().map(move |p| (part, p)));
        let mut near: Vec<(f32, &Arc<Part>, &Body, V3)> = bodies
            .filter_map(|(part, p)| {
                let from: V3 = std::array::from_fn(|i| ((from[i] - p.at[i]) * MM) as f32 / p.body.unit);
                let (mut enter, mut leave) = (0f32, f32::MAX);
                for i in 0..3 {
                    let step = if way32[i].abs() < 1e-9 { 1e-9 } else { way32[i] };
                    let (a, b) = ((p.body.low[i] - from[i]) / step, (p.body.high[i] - from[i]) / step);
                    (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
                }
                let from = std::array::from_fn(|i| from[i] + way32[i] * enter); // near it, where numbers are finer
                (enter <= leave).then_some((enter * p.body.unit, part, &*p.body, from))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(f32, &Arc<Part>)> = None;
        for (enter, part, body, from) in near {
            if best.is_some_and(|b| b.0 < enter) {
                break;
            }
            if let Some(far) = body.hit(from, way32).map(|f| enter + f * body.unit)
                && best.is_none_or(|b| far < b.0)
            {
                best = Some((far, part));
            }
        }
        best.map(|(far, part)| (f64::from(far) / MM, part))
    }

    /// The box around some of them, in meters.
    pub fn bounds<'a>(parts: impl Iterator<Item = &'a Arc<Part>>) -> Option<([f64; 3], [f64; 3])> {
        let all = parts.flat_map(|p| &p.bodies).map(|p| {
            let end = |v: V3| std::array::from_fn(|i| p.at[i] + f64::from(v[i] * p.body.unit) / MM);
            (end(p.body.low), end(p.body.high))
        });
        all.reduce(|(low, high): ([f64; 3], [f64; 3]), (a, b)| {
            (
                std::array::from_fn(|i| a[i].min(low[i])),
                std::array::from_fn(|i| b[i].max(high[i])),
            )
        })
    }
}

/// The objects that are not hidden, and the node of each. By name, which is always the same order.
fn seen(scene: &Scene) -> impl Iterator<Item = (&Name, &Map, &Name)> {
    let all = scene.objects().iter();
    all.filter(|(_, object)| object.get("view") != Some(&Value::Bool(false)))
        .filter_map(|(name, object)| Some((name, &**object, object.text("node")?)))
}

fn want(node: &Name) -> Want {
    Want {
        node: node.clone(),
        facts: false,
    }
}

/// The first shape that came out.
fn shape(outcome: &Outcome) -> Option<&Arc<Shape>> {
    outcome
        .data
        .iter()
        .flat_map(|all| all.iter())
        .find_map(|data| match data {
            Data::Field(shape) => Some(shape),
            _ => None,
        })
}

impl Part {
    fn of(object: &Name, node: &Name, from: &Arc<Shape>, bodies: &mut HashSet<Arc<Body>>) -> Result<Option<Part>> {
        let mut making = Making {
            left: VISITS,
            partly: false,
            points: vec![],
        };
        let mut placed = vec![];
        for group in making.groups(from, &Frame::NONE, 0) {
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
            for mut body in made.into_iter().flatten() {
                let body = match bodies.get(&body) {
                    Some(known) => known.clone(),
                    None => {
                        body.prepare();
                        let body = Arc::new(body);
                        bodies.insert(body.clone());
                        body
                    }
                };
                placed.push(Placed { at, body });
            }
        }
        let Some(first) = placed.first() else { return Ok(None) };
        Ok(Some(Part {
            object: object.clone(),
            node: node.clone(),
            at: first.at,
            bodies: placed,
            color: color(object),
            partly: making.partly,
            from: from.clone(),
        }))
    }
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
