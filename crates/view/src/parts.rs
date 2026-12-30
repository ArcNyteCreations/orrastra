// SPDX-License-Identifier: GPL-3.0-or-later
//! From nodes to what is drawn.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Edge, Join, Outline, Place, Point, Recipe, Solid, Step, V3};
use orrastra_scene::{Name, Node, Scene, Value, Wire, kind};

use crate::body::{Body, Round, RoundKind};

const MM: f64 = 1000.0; // recipes are in millimeters, scenes in meters

/// One object as it is drawn.
#[derive(Clone)]
pub struct Part {
    pub object: Name,
    pub node: Name,
    /// Where the middle of its body stands, in meters.
    pub at: [f64; 3],
    pub body: Arc<Body>,
    pub color: [f32; 3],
    /// Something in it is not drawn yet, or not as it should be.
    pub partly: bool,
    from: Vec<From>,
}

/// What a part was made of, to see whether it is still the same.
#[derive(Clone)]
enum From {
    Node(Arc<Node>),
    Wire(Arc<Wire>),
}

impl From {
    fn is(&self, other: &From) -> bool {
        match (self, other) {
            (From::Node(a), From::Node(b)) => Arc::ptr_eq(a, b),
            (From::Wire(a), From::Wire(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Everything there is to see in a scene.
#[derive(Clone, Default)]
pub struct Parts {
    pub all: Arc<[Arc<Part>]>,
    /// By node: where in `all` it is.
    pub places: Arc<HashMap<Name, u32>>,
}

impl Parts {
    /// What a scene looks like. What did not change is taken from `old`. `stop` is asked now and then.
    pub fn of(scene: &Scene, old: &Parts, stop: impl Fn() -> Result<()>) -> Result<Parts> {
        let mut bodies: HashSet<Arc<Body>> = old.all.iter().map(|p| p.body.clone()).collect();
        let mut all = Vec::with_capacity(old.all.len());
        for (i, (name, object)) in scene.objects().iter().enumerate() {
            if i % 256 == 0 {
                stop()?;
            }
            let Some(node) = object.text("node") else { continue };
            if object.get("view") == Some(&Value::Bool(false)) {
                continue;
            }
            let before = old.places.get(node).map(|p| &old.all[*p as usize]);
            if let Some(before) = before
                && before.object == *name
                && before.still(scene)
            {
                all.push(before.clone());
                continue;
            }
            if let Some(part) = Part::of(scene, name, node, &mut bodies)? {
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
        let mut near: Vec<(f32, &Arc<Part>, V3)> = self
            .all
            .iter()
            .filter_map(|p| {
                let from: V3 = std::array::from_fn(|i| ((from[i] - p.at[i]) * MM) as f32 / p.body.unit);
                let (mut enter, mut leave) = (0f32, f32::MAX);
                for i in 0..3 {
                    let step = if way32[i].abs() < 1e-9 { 1e-9 } else { way32[i] };
                    let (a, b) = ((p.body.low[i] - from[i]) / step, (p.body.high[i] - from[i]) / step);
                    (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
                }
                let from = std::array::from_fn(|i| from[i] + way32[i] * enter); // near it, where numbers are finer
                (enter <= leave).then_some((enter * p.body.unit, p, from))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(f32, &Arc<Part>)> = None;
        for (enter, part, from) in near {
            if best.is_some_and(|b| b.0 < enter) {
                break;
            }
            if let Some(far) = part.body.hit(from, way32).map(|f| enter + f * part.body.unit)
                && best.is_none_or(|b| far < b.0)
            {
                best = Some((far, part));
            }
        }
        best.map(|(far, part)| (f64::from(far) / MM, part))
    }

    /// The box around some of them, in meters.
    pub fn bounds<'a>(parts: impl Iterator<Item = &'a Arc<Part>>) -> Option<([f64; 3], [f64; 3])> {
        parts.fold(None, |all, p| {
            let (a, b) = p.bounds();
            let (low, high) = all.unwrap_or((a, b));
            Some((
                std::array::from_fn(|i| a[i].min(low[i])),
                std::array::from_fn(|i| b[i].max(high[i])),
            ))
        })
    }
}

impl Part {
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let end = |v: V3| std::array::from_fn(|i| self.at[i] + f64::from(v[i] * self.body.unit) / MM);
        (end(self.body.low), end(self.body.high))
    }

    fn of(scene: &Scene, object: &Name, node: &Name, bodies: &mut HashSet<Arc<Body>>) -> Result<Option<Part>> {
        let mut making = Making {
            scene,
            path: vec![],
            left: VISITS,
            partly: false,
            points: vec![],
        };
        let mut from = vec![];
        made_of(scene, node, |one| {
            from.push(one);
            true
        });
        let mut pieces = vec![];
        making.pieces(node, &Frame::NONE, &mut pieces);
        let Some(first) = pieces.first() else { return Ok(None) };
        let at = first.at;
        let body = match first.what {
            What::Round(round) => {
                making.partly |= pieces.len() > 1;
                Some(Body::round(round))
            }
            What::Solid(_) => {
                let step = |p: &Piece| {
                    let What::Solid(mut solid) = p.what else { return None };
                    // Without the last digits, so the same bolt in two places is the same body.
                    solid.place.at = std::array::from_fn(|i| (((p.at[i] - at[i]) * MM * 1e4).round() / 1e4) as f32);
                    let (join, seam) = (p.join, p.seam);
                    Some(Step { solid, join, seam })
                };
                let mut steps: Vec<Step> = pieces.iter().filter_map(step).flat_map(shorter).collect();
                making.partly |= steps.len() > Recipe::MOST || pieces.iter().any(|p| matches!(p.what, What::Round(_)));
                steps.truncate(Recipe::MOST);
                let points = std::mem::take(&mut making.points);
                Body::recipe(Recipe { steps, points })?
            }
        };
        let Some(body) = body else { return Ok(None) };
        let body = match bodies.get(&body) {
            Some(known) => known.clone(),
            None => {
                let body = Arc::new(body);
                bodies.insert(body.clone());
                body
            }
        };
        Ok(Some(Part {
            object: object.clone(),
            node: node.clone(),
            at,
            body,
            color: color(object),
            partly: making.partly,
            from,
        }))
    }

    /// Whether everything it was made of is still there, and nothing else.
    fn still(&self, scene: &Scene) -> bool {
        let mut from = self.from.iter();
        made_of(scene, &self.node, |one| from.next().is_some_and(|f| f.is(&one))) && from.next().is_none()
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

/// Goes through what a node is made of, each node once, always in the same order, for as long as `each` says so.
fn made_of(scene: &Scene, node: &Name, mut each: impl FnMut(From) -> bool) -> bool {
    let mut seen = HashSet::from([node.clone()]);
    let mut next = vec![node.clone()];
    while let Some(name) = next.pop() {
        let Some(node) = scene.nodes().get(&name) else { continue };
        if !each(From::Node(node.clone())) {
            return false;
        }
        for wire in scene.wires_in(&name) {
            if !each(From::Wire(wire.clone())) {
                return false;
            }
            if seen.insert(wire.from.clone()) {
                next.push(wire.from.clone());
            }
        }
    }
    true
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

/// What a text setting holds that is a list written out.
fn list(text: &str) -> Vec<Value> {
    let all = Value::read(text).ok();
    all.as_ref().and_then(Value::list).unwrap_or_default().to_vec()
}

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

/// Where X, Y and Z point after turning about X, then Y, then Z.
fn turned(degrees: [f64; 3]) -> [[f64; 3]; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(|d| match d {
        d if d % 90.0 == 0.0 => [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(d / 90.0).rem_euclid(4.0) as usize],
        d => d.to_radians().sin_cos(),
    });
    [
        [cz * cy, sz * cy, -sy],
        [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
        [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx],
    ]
}

/// How many nodes one object is looked through for. A shape can be used twice by a shape that is used twice, and so on: far
/// more of it than [`Recipe::MOST`] would ever be drawn.
const VISITS: usize = 16 * Recipe::MOST;
const DEEPEST: usize = 200;

struct Making<'a> {
    scene: &'a Scene,
    /// The nodes from the object's to this one.
    path: Vec<Name>,
    left: usize,
    partly: bool,
    points: Vec<Point>,
}

impl Making<'_> {
    /// What the shape at the end of this node is made of.
    fn pieces(&mut self, name: &Name, frame: &Frame, out: &mut Vec<Piece>) {
        let Some(node) = self.scene.nodes().get(name) else {
            return;
        };
        // a file can hold wires that go in a circle, though the editor makes none
        if self.left == 0 || self.path.len() == DEEPEST || self.path.contains(name) {
            self.partly = true;
            return;
        }
        self.left -= 1;
        self.path.push(name.clone());
        self.pieces_of(name, node, frame, out);
        self.path.pop();
    }

    fn pieces_of(&mut self, name: &str, node: &Node, frame: &Frame, out: &mut Vec<Piece>) {
        let setting = |s: &str| node.setting(s).or_else(|| Some(&kind(&node.kind)?.setting(s)?.default));
        let number = |s: &str| setting(s).and_then(Value::number).unwrap_or_default();
        let three = |s: &str| setting(s).and_then(Value::numbers::<3>).unwrap_or_default();
        let word = |s: &str| setting(s).and_then(Value::text).unwrap_or_default();
        let scene = self.scene;
        let inputs = |into: &'static str| scene.wires_in(name).filter(move |w| *w.into == *into);

        let solid = |outline, half: [f64; 2], tall: f64, round: f64, flat: bool| {
            let f = frame.then(three("center"), three("rotation"), 1.0);
            let mm = |x: f64| (x * f.size * MM) as f32;
            let edge = Edge { size: mm(round), flat };
            let [x, y, out] = f.axes.map(|a| a.map(|x| x as f32));
            let at = [0.0; 3];
            What::Solid(Solid {
                place: Place { at, x, y, out },
                outline,
                half: half.map(mm),
                corner: edge,
                low: -mm(tall),
                high: mm(tall),
                low_edge: edge,
                high_edge: edge,
                wall: 0.0,
                copies: 1,
                spacing: 0.0,
            })
        };
        let round = |kind: RoundKind| {
            let f = frame.then(three("center"), three("rotation"), 1.0);
            let axes = f.axes.map(|a| a.map(|x| x as f32));
            What::Round(Round { axes, kind })
        };
        let mm = |x: f64| (x * frame.size * MM) as f32;
        let one = match &*node.kind {
            "field_box" => {
                let [x, y, z] = three("size").map(|s| s / 2.0);
                let r = number("corner_radius").min(x).min(y).min(z);
                solid(Outline::Box, [x, y], z, r, word("corner_style") == "flat")
            }
            "field_cylinder" => {
                let (r, h) = (number("radius"), number("height") / 2.0);
                let edge = number("edge_radius").min(r).min(h);
                solid(Outline::Circle, [r, r], h, edge, word("edge_style") == "flat")
            }
            "field_sphere" => solid(
                Outline::Circle,
                [number("radius"); 2],
                number("radius"),
                number("radius"),
                false,
            ),
            "field_capsule" => {
                let r = number("radius");
                solid(Outline::Circle, [r, r], number("length") / 2.0 + r, r, false)
            }
            "field_cone" => round(RoundKind::Cone([
                mm(number("bottom_radius")),
                mm(number("top_radius")),
                mm(number("height") / 2.0),
            ])),
            "field_torus" => round(RoundKind::Torus([
                mm(number("major_radius")),
                mm(number("minor_radius")),
            ])),
            "field_transform" => {
                let (rotate, size, pivot) = (three("rotate"), number("scale"), three("pivot"));
                // about the pivot, then moved
                let turn = Frame::NONE.then([0.0; 3], rotate, size);
                let (p, t) = (turn.out(pivot), three("translate"));
                let inner = frame.then(std::array::from_fn(|i| t[i] + pivot[i] - p[i]), rotate, size);
                if let Some(w) = inputs("field").next() {
                    self.pieces(&w.from, &inner, out);
                }
                return;
            }
            "field_move" => {
                let Some(w) = inputs("field").next() else { return };
                let general = |name: &str| match scene.top("settings") {
                    Some(Value::Map(all)) => all.get(name)?.number(),
                    _ => None,
                };
                let (first, fps) = (general("frame_start"), general("fps"));
                let gone = (first.unwrap_or(0.0) - number("start_frame")) / (fps.unwrap_or(24.0) * number("seconds"));
                let on = gone.clamp(0.0, 1.0);
                // on its way it is shown as if it went straight and steadily
                let still = on == 0.0 || on == 1.0 && word("repeat") == "once";
                self.partly |= !still || word("face") != "no" || number("bob") != 0.0;
                let (start, end, pivot) = (three("start"), three("end"), three("pivot"));
                let rotate = three("turn").map(|d| d * on);
                let p = Frame::NONE.then([0.0; 3], rotate, 1.0).out(pivot);
                let at = std::array::from_fn(|i| start[i] + (end[i] - start[i]) * on - p[i]);
                self.pieces(&w.from, &frame.then(at, rotate, 1.0), out);
                return;
            }
            "field_outline" => {
                let ([w, h, tall], corner) = (three("size"), number("corner"));
                let all = number("corner_radius"); // for every edge without a size of its own
                let size = if corner > 0.0 { corner } else { all };
                let outline = match word("shape") {
                    "circle" => Outline::Circle,
                    "ngon" => Outline::Sides(number("sides") as u32),
                    "lasso" => {
                        let points: Vec<[f64; 2]> = list(word("points")).iter().filter_map(Value::numbers).collect();
                        if points.len() < 3 {
                            self.partly = true;
                            return;
                        }
                        let first = self.points.len() as u32;
                        self.points
                            .extend(points.iter().map(|[x, y]| [mm(*x), mm(*y), 0.0, 0.0]));
                        let many = points.len() as u32;
                        Outline::Drawn { first, many }
                    }
                    _ => Outline::Box,
                };
                let flat = corner > 0.0 && word("corner_style") == "flat";
                self.partly |= matches!(outline, Outline::Drawn { .. }) && size > 0.0
                    || matches!(outline, Outline::Sides(_)) && (flat || number("sides") > 64.0)
                    || number("wall") > 0.0
                    || word("copies") != "none"
                    || word("mirror") != "none";
                let What::Solid(mut made) =
                    solid(outline, [w / 2.0, h / 2.0], tall / 2.0, size.min(w.min(h) / 2.0), flat)
                else {
                    return;
                };
                let edge = |x: f64, flat| Edge {
                    size: mm(x.min(0.999 * tall)),
                    flat,
                };
                let cap = number("cap");
                let bevel = if cap > 0.0 {
                    edge(cap, word("cap_style") == "flat")
                } else {
                    edge(all, false)
                };
                let plain = if corner > 0.0 || cap > 0.0 {
                    Edge::SHARP
                } else {
                    edge(all, false)
                };
                [made.low_edge, made.high_edge] = if word("cap_end") == "top" {
                    [plain, bevel]
                } else {
                    [bevel, plain]
                };
                made.place = made.place.turned(number("turn").to_radians() as f32);
                What::Solid(made)
            }
            "field_spline" => {
                let points: Vec<([f64; 3], f64)> = list(word("points"))
                    .iter()
                    .filter_map(|p| match p {
                        Value::Map(p) => {
                            let wide = p.get("radius").and_then(Value::number).unwrap_or(1.0);
                            Some((p.get("co")?.numbers()?, wide))
                        }
                        p => Some((p.numbers()?, 1.0)),
                    })
                    .collect();
                let round = setting("cyclic") == Some(&Value::Bool(true)) && points.len() > 2;
                if points.len() < 2 {
                    self.partly = true;
                    return;
                }
                // a curved one is shown straight from point to point
                self.partly |=
                    word("type") != "poly" || word("profile") != "circle" || !round && word("caps") != "round";
                let points: Vec<_> = points.iter().chain(points.first().filter(|_| round)).collect();
                let far =
                    |two: &[&([f64; 3], f64)]| (0..3).map(|i| (two[1].0[i] - two[0].0[i]).powi(2)).sum::<f64>().sqrt();
                let (long, mut gone) = (points.windows(2).map(far).sum::<f64>().max(1e-12), 0.0);
                let (first, middle) = (self.points.len() as u32, points[0].0);
                for (i, (at, wide)) in points.iter().enumerate() {
                    gone += if i > 0 { far(&points[i - 1..=i]) } else { 0.0 };
                    let r = number("radius") * wide * (1.0 + (number("taper") - 1.0) * gone / long);
                    let [x, y, z] = std::array::from_fn(|k| mm(at[k] - middle[k]));
                    self.points.push([x, y, z, mm(r)]);
                }
                let many = points.len() as u32;
                let What::Solid(made) = solid(Outline::Tube { first, many }, [0.0; 2], 0.0, 0.0, false) else {
                    return;
                };
                out.push(Piece {
                    what: What::Solid(made),
                    at: frame.out(middle),
                    join: Join::Add,
                    seam: Edge::SHARP,
                });
                return;
            }
            "field_boolean" => {
                let Some(a) = inputs("a").next() else { return };
                let mut made = vec![];
                self.pieces(&a.from, frame, &mut made);
                let size = mm(number("radius"));
                let seam = match word("seam") {
                    "round" => Edge { size, flat: false },
                    "chamfer" => Edge { size, flat: true },
                    "sharp" => Edge::SHARP,
                    _ => {
                        self.partly = true;
                        Edge { size, flat: false }
                    }
                };
                for b in inputs("b") {
                    let mut other = vec![];
                    self.pieces(&b.from, frame, &mut other);
                    let plain = |all: &[Piece]| {
                        all.iter().all(|p| p.join == Join::Add) && all.iter().skip(1).all(|p| p.seam.size == 0.0)
                    };
                    let join = match word("mode") {
                        "union" if !plain(&other) && plain(&made) => {
                            // the same from the other side
                            std::mem::swap(&mut made, &mut other);
                            Join::Add
                        }
                        "union" => Join::Add,
                        "subtract" => Join::Cut,
                        _ => {
                            self.partly = true;
                            continue;
                        }
                    };
                    self.partly |= !plain(&other) || seam.size > 0.0 && other.len() > 1;
                    for piece in other {
                        if piece.join == Join::Add {
                            made.push(Piece { join, seam, ..piece });
                        }
                    }
                }
                out.append(&mut made);
                return;
            }
            _ => {
                self.partly = true;
                return;
            }
        };
        out.push(Piece {
            what: one,
            at: frame.out(three("center")),
            join: Join::Add,
            seam: Edge::SHARP,
        });
    }
}
