// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking many points, edges and faces by a rule: loops, rings, all that is like this one. A rule goes by the [`Net`] of every
//! shape and knows nothing of jobs or windows, so a hand, a script and an AI get the same.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::{Handle, HandleKind, Net, NetMaker, Reached, Shape, Twin};
use orrastra_jobs::Job;
use orrastra_nodes::Anchor;
use orrastra_scene::{Matrix, Name, V3, Value, minus, volume};

use crate::commands::Args;

/// A shape with all its points, edges and faces.
pub struct Known {
    pub twin: Arc<Twin>,
    pub net: Net,
}

type Slot = Arc<OnceLock<Arc<Known>>>;

/// The nets of the shapes that were asked last. Making one takes some milliseconds, more for a bent shape.
#[derive(Default)]
pub struct Nets(Mutex<VecDeque<(Arc<Shape>, Slot)>>);

impl Nets {
    const KEPT: usize = 32;

    /// In a job, never on the window's thread. Two jobs that want the same one at once may both make it; one is kept.
    pub fn of(&self, shape: &Arc<Shape>, job: &Arc<Job>) -> Result<Arc<Known>> {
        self.or_make(shape, |maker| {
            let maker = Arc::new(maker);
            let one = maker.clone();
            let pieces = job.share(maker.many(), move |i| Ok(one.piece(i)))?;
            Ok(maker.join(pieces))
        })
    }

    /// The same on this thread alone, for a script that waits.
    pub(crate) fn now(&self, shape: &Arc<Shape>, stopped: impl Fn() -> bool) -> Result<Arc<Known>> {
        self.or_make(shape, |maker| {
            let one = |i| {
                ensure!(!stopped(), "Stopped");
                Ok(maker.piece(i))
            };
            let pieces = (0..maker.many()).map(one).collect::<Result<_>>()?;
            Ok(maker.join(pieces))
        })
    }

    fn or_make(&self, shape: &Arc<Shape>, make: impl FnOnce(NetMaker) -> Result<Net>) -> Result<Arc<Known>> {
        let slot = {
            let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let at = all.iter().position(|(s, _)| Arc::ptr_eq(s, shape));
            let one = at
                .and_then(|i| all.remove(i))
                .unwrap_or_else(|| (shape.clone(), Slot::default()));
            all.push_front(one.clone());
            all.truncate(Self::KEPT);
            one.1
        };
        if let Some(known) = slot.get() {
            return Ok(known.clone());
        }
        let twin = Arc::new(Twin::new(shape));
        let net = make(NetMaker::new(&twin))?;
        Ok(slot.get_or_init(|| Arc::new(Known { twin, net })).clone())
    }
}

/// An object whose parts can be picked.
pub struct Body {
    pub object: Name,
    pub label: Name,
    pub known: Arc<Known>,
    /// Where it stands in the world: lengths and directions are compared as a person sees them.
    pub place: Matrix,
    /// What sort of step made what: the kind of its node, by its id.
    pub sorts: HashMap<Name, Name>,
}

/// One point, edge or face of one of the bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Item {
    pub body: usize,
    pub kind: HandleKind,
    pub i: u32,
}

/// What a rule found.
pub struct Made {
    pub parts: Vec<Item>,
    /// What a person should know about it.
    pub note: Option<String>,
}

impl From<Vec<Item>> for Made {
    fn from(parts: Vec<Item>) -> Made {
        Made { parts, note: None }
    }
}

pub type Rule = fn(&Among, &Args) -> Result<Made>;

/// What a rule goes by: the bodies and what is picked on them. The last is the active one.
pub struct Among {
    pub bodies: Vec<Body>,
    pub picked: Vec<Item>,
    /// No rule goes to these.
    hidden: HashSet<Item>,
    /// The parts by their names, each as a number: a name can stand for more than one.
    named: HashMap<(usize, u64), Vec<Item>>,
}

fn number_of(handle: &Handle) -> u64 {
    let mut sum = DefaultHasher::new();
    handle.hash(&mut sum);
    sum.finish()
}

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn cross(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

fn long(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: V3) -> V3 {
    let l = long(a).max(1e-300);
    a.map(|x| x / l)
}

/// In degrees.
fn between(a: V3, b: V3) -> f64 {
    dot(unit(a), unit(b)).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Which solid a side belongs to: two edges between the same two solids are one seam.
fn solid(of: &orrastra_field::Face) -> (&str, u32, &[(Arc<str>, orrastra_field::Which)]) {
    (&of.by, of.solid, &of.copies)
}

impl Among {
    /// Finds what is picked, and what is hidden, among the parts of these bodies. What is no longer there is left out.
    pub fn new(bodies: Vec<Body>, parts: &[Anchor], hidden: &[Anchor]) -> Among {
        let mut all = Among {
            bodies,
            picked: vec![],
            hidden: HashSet::new(),
            named: HashMap::new(),
        };
        if !parts.is_empty() || !hidden.is_empty() {
            all.named = all.names();
        }
        all.hidden = hidden.iter().filter_map(|part| all.find(part)).collect();
        all.picked = parts.iter().filter_map(|part| all.find(part)).collect();
        all
    }

    fn names(&self) -> HashMap<(usize, u64), Vec<Item>> {
        let mut named: HashMap<(usize, u64), Vec<Item>> = HashMap::new();
        for kind in [HandleKind::Point, HandleKind::Edge, HandleKind::Face] {
            for item in self.all(kind) {
                let name = (item.body, number_of(&self.is(item).handle));
                named.entry(name).or_default().push(item);
            }
        }
        named
    }

    /// The part an anchor names. Of several with one name the nearest.
    pub fn find(&self, part: &Anchor) -> Option<Item> {
        let body = self
            .bodies
            .iter()
            .position(|b| Some(&b.object) == part.object.as_ref())?;
        let made;
        let named = if self.named.is_empty() {
            made = self.names();
            &made
        } else {
            &self.named
        };
        let same = named.get(&(body, number_of(&part.handle)))?.iter().copied();
        let far = |i: &Item| self.off(*i, part.at);
        same.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// How far a place in the shape's own space is from a part.
    fn off(&self, item: Item, p: V3) -> f64 {
        let net = &self.bodies[item.body].known.net;
        match item.kind {
            HandleKind::Edge => {
                let line = &net.edges[item.i as usize].line;
                let to = |w: &[V3]| {
                    let way = minus(w[1], w[0]);
                    let on = (dot(minus(p, w[0]), way) / dot(way, way).max(1e-300)).clamp(0.0, 1.0);
                    let q: V3 = std::array::from_fn(|k| w[0][k] + on * way[k]);
                    long(minus(p, q))
                };
                line.windows(2).map(to).fold(f64::MAX, f64::min)
            }
            _ => long(minus(self.is(item).at, p)),
        }
    }

    pub fn is(&self, item: Item) -> &Reached {
        let net = &self.bodies[item.body].known.net;
        match item.kind {
            HandleKind::Point => &net.points[item.i as usize].is,
            HandleKind::Edge => &net.edges[item.i as usize].is,
            HandleKind::Face => &net.faces[item.i as usize].is,
        }
    }

    pub fn anchor(&self, item: Item) -> Anchor {
        let one = self.is(item);
        Anchor {
            object: Some(self.bodies[item.body].object.clone()),
            handle: one.handle.clone(),
            on: one.on,
            rest: one.rest,
            at: one.at,
        }
    }

    pub fn shows(&self, item: &Item) -> bool {
        !self.hidden.contains(item)
    }

    fn net(&self, item: Item) -> &Net {
        &self.bodies[item.body].known.net
    }

    /// All points, edges or faces that are not hidden.
    pub fn all(&self, kind: HandleKind) -> impl Iterator<Item = Item> + '_ {
        self.bodies.iter().enumerate().flat_map(move |(body, b)| {
            let net = &b.known.net;
            let many = [net.points.len(), net.edges.len(), net.faces.len()][kind as usize];
            let all = (0..many as u32).map(move |i| Item { body, kind, i });
            all.filter(|i| self.shows(i))
        })
    }

    /// What a rule begins at: the part it was given, or the active one.
    fn start(&self, args: &Args) -> Result<Item> {
        match args.0.get("part") {
            None | Some(Value::Null) => self.picked.last().copied(),
            Some(part) => self.find(&Anchor::read(part)?),
        }
        .ok_or_else(|| anyhow!("Pick a point, an edge or a face to begin with"))
    }

    /// The kind a word stands for; the kind of what is picked when it says nothing.
    fn kind(&self, args: &Args) -> HandleKind {
        match args.text("kind") {
            "POINT" => HandleKind::Point,
            "EDGE" => HandleKind::Edge,
            "FACE" => HandleKind::Face,
            _ => self.picked.last().map_or(HandleKind::Face, |i| i.kind),
        }
    }

    fn points(&self, item: Item) -> Vec<u32> {
        let net = self.net(item);
        let of = |edge: u32| {
            net.edges[edge as usize]
                .ends
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>()
        };
        match item.kind {
            HandleKind::Point => vec![item.i],
            HandleKind::Edge => of(item.i),
            HandleKind::Face => net.faces[item.i as usize].edges.iter().flat_map(|e| of(*e)).collect(),
        }
    }

    fn edges(&self, item: Item) -> Vec<u32> {
        let net = self.net(item);
        match item.kind {
            HandleKind::Point => net.points[item.i as usize].edges.clone(),
            HandleKind::Edge => vec![item.i],
            HandleKind::Face => net.faces[item.i as usize].edges.clone(),
        }
    }

    /// Those of its own kind right beside it. Faces are beside each other when they share a point or an edge, edges when they
    /// share a point, and points when an edge goes from one to the other.
    fn beside(&self, item: Item) -> Vec<Item> {
        let net = self.net(item);
        let mut all: Vec<u32> = match item.kind {
            HandleKind::Point => {
                let ends = |e: &u32| net.edges[*e as usize].ends;
                self.edges(item).iter().flat_map(ends).flatten().collect()
            }
            HandleKind::Edge => {
                let ends = self.points(item);
                if ends.is_empty() {
                    // a rim without points has the other edges of its faces around it
                    let faces = net.edges[item.i as usize].faces;
                    faces
                        .iter()
                        .flat_map(|f| net.faces[*f as usize].edges.clone())
                        .collect()
                } else {
                    ends.iter()
                        .flat_map(|p| net.points[*p as usize].edges.clone())
                        .collect()
                }
            }
            HandleKind::Face => {
                let around = |p: &u32| net.points[*p as usize].edges.clone();
                let mut edges = self.edges(item);
                edges.extend(self.points(item).iter().flat_map(around));
                let faces = edges.iter().flat_map(|e| net.edges[*e as usize].faces);
                faces.chain(net.faces[item.i as usize].flush.iter().copied()).collect()
            }
        };
        all.sort_unstable();
        all.dedup();
        all.into_iter()
            .filter(|i| *i != item.i)
            .map(|i| Item { i, ..item })
            .collect()
    }

    /// These and all that hangs together with them.
    fn flood(&self, from: impl IntoIterator<Item = Item>, next: impl Fn(Item) -> Vec<Item>) -> Vec<Item> {
        let mut all: Vec<Item> = vec![];
        let mut seen = HashSet::new();
        all.extend(from.into_iter().filter(|i| seen.insert(*i)));
        let mut at = 0;
        while let Some(item) = all.get(at) {
            let more = next(*item);
            all.extend(more.into_iter().filter(|i| seen.insert(*i)));
            at += 1;
        }
        all
    }

    /// The faces a flood of faces goes on to, over edges that let it.
    fn over(&self, face: Item, lets: impl Fn(u32) -> bool) -> Vec<Item> {
        let net = self.net(face);
        let own = &net.faces[face.i as usize];
        let edges = own.edges.iter().filter(|e| lets(**e));
        let across = edges.map(|e| net.edges[*e as usize].across(face.i));
        across
            .chain(own.flush.iter().copied())
            .map(|i| Item { i, ..face })
            .collect()
    }

    /// Those of a kind that are on these faces.
    fn on_faces(&self, faces: &[Item], kind: HandleKind) -> Vec<Item> {
        let on = |f: &Item| -> Vec<Item> {
            let all = match kind {
                HandleKind::Point => self.points(*f),
                HandleKind::Edge => self.edges(*f),
                HandleKind::Face => vec![f.i],
            };
            all.into_iter().map(|i| Item { kind, i, ..*f }).collect()
        };
        let mut seen = HashSet::new();
        faces.iter().flat_map(on).filter(|i| seen.insert(*i)).collect()
    }

    fn faces_of(&self, item: Item) -> Vec<Item> {
        let net = self.net(item);
        let face = |i| Item {
            kind: HandleKind::Face,
            i,
            ..item
        };
        match item.kind {
            HandleKind::Face => vec![item],
            _ => self
                .edges(item)
                .iter()
                .flat_map(|e| net.edges[*e as usize].faces)
                .map(face)
                .collect(),
        }
    }

    /// How much bigger the world has a length of this body, over all directions.
    fn scale(&self, body: usize) -> f64 {
        volume(&self.bodies[body].place.turn).abs().cbrt()
    }

    fn length(&self, edge: Item) -> f64 {
        let place = &self.bodies[edge.body].place;
        let line = &self.net(edge).edges[edge.i as usize].line;
        line.windows(2).map(|w| long(place.way(minus(w[1], w[0])))).sum()
    }

    fn radius(&self, item: Item) -> Option<f64> {
        Some(self.is(item).radius? * self.scale(item.body))
    }

    fn area(&self, face: Item) -> Option<f64> {
        Some(self.net(face).faces[face.i as usize].area? * self.scale(face.body).powi(2))
    }

    /// Where a face faces, or where an edge goes, in the world. None for what is round.
    fn way(&self, item: Item) -> Option<V3> {
        let net = self.net(item);
        let place = &self.bodies[item.body].place;
        match item.kind {
            HandleKind::Point => None,
            HandleKind::Edge => {
                let edge = &net.edges[item.i as usize];
                let (a, b) = (edge.line.first()?, edge.line.last()?);
                let to = minus(*b, *a);
                (!edge.closed && edge.long() < 1.000_01 * long(to)).then(|| unit(place.way(to)))
            }
            HandleKind::Face => {
                let face = &net.faces[item.i as usize];
                // a plane keeps its plane when the space is stretched, so two ways on it say where it faces
                let out = self.is(item).out[0];
                let along = if out[0].abs() < 0.8 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                let along = cross(out, along);
                let n = unit(cross(place.way(along), place.way(cross(out, along))));
                face.flat
                    .then(|| if dot(n, place.way(out)) < 0.0 { n.map(|x| -x) } else { n })
            }
        }
    }
}

/// Every point, edge or face.
pub fn all(a: &Among, args: &Args) -> Result<Made> {
    Ok(a.all(a.kind(args)).collect::<Vec<_>>().into())
}

pub fn invert(a: &Among, args: &Args) -> Result<Made> {
    let picked: HashSet<Item> = a.picked.iter().copied().collect();
    Ok(a.all(a.kind(args))
        .filter(|i| !picked.contains(i))
        .collect::<Vec<_>>()
        .into())
}

/// All that is neither picked nor on something that is.
pub fn others(a: &Among, _: &Args) -> Result<Made> {
    let mut stay: HashSet<Item> = a.picked.iter().copied().collect();
    for item in &a.picked {
        let edges = a.edges(*item).into_iter().filter(|_| item.kind == HandleKind::Face);
        stay.extend(edges.map(|i| Item {
            kind: HandleKind::Edge,
            i,
            ..*item
        }));
        stay.extend(a.points(*item).into_iter().map(|i| Item {
            kind: HandleKind::Point,
            i,
            ..*item
        }));
    }
    let all = [HandleKind::Point, HandleKind::Edge, HandleKind::Face];
    Ok(all
        .into_iter()
        .flat_map(|kind| a.all(kind))
        .filter(|i| !stay.contains(i))
        .collect::<Vec<_>>()
        .into())
}

/// Picked faces, edges and points turned into another kind: faces into their edges, points into the edges between them.
pub fn convert(a: &Among, args: &Args) -> Result<Made> {
    let kind = a.kind(args);
    let picked: HashSet<Item> = a.picked.iter().copied().collect();
    let has = |i: u32, of: HandleKind, body| picked.contains(&Item { body, kind: of, i });
    let mut seen = HashSet::new();
    let mut parts = vec![];
    for item in &a.picked {
        let to = |i: u32| Item { kind, i, ..*item };
        let net = a.net(*item);
        let more: Vec<u32> = match (item.kind, kind) {
            (from, to) if from == to => vec![item.i],
            (_, HandleKind::Point) => a.points(*item),
            (HandleKind::Face, HandleKind::Edge) => a.edges(*item),
            // the other way only what is picked as a whole
            (HandleKind::Point, HandleKind::Edge) => {
                let whole = |e: &u32| {
                    let ends = net.edges[*e as usize].ends;
                    ends.iter()
                        .all(|p| p.is_some_and(|p| has(p, HandleKind::Point, item.body)))
                };
                a.edges(*item).into_iter().filter(whole).collect()
            }
            _ => {
                let whole = |f: &u32| {
                    let face = to(*f);
                    match item.kind {
                        HandleKind::Edge => a.edges(face).iter().all(|e| has(*e, HandleKind::Edge, item.body)),
                        _ => a.points(face).iter().all(|p| has(*p, HandleKind::Point, item.body)),
                    }
                };
                a.faces_of(*item).iter().map(|f| f.i).filter(whole).collect()
            }
        };
        parts.extend(more.into_iter().map(to).filter(|i| seen.insert(*i)));
    }
    ensure!(
        !parts.is_empty(),
        "No {} is picked as a whole, so the pick stays as it is",
        word(kind)
    );
    Ok(parts.into())
}

fn word(kind: HandleKind) -> &'static str {
    ["point", "edge", "face"][kind as usize]
}

/// Edges in a row from the one it begins at, or the edges around the faces that are picked.
pub fn edge_loop(a: &Among, args: &Args) -> Result<Made> {
    let start = a.start(args)?;
    let edge = |i| Item {
        kind: HandleKind::Edge,
        i,
        ..start
    };
    let net = a.net(start);
    match start.kind {
        HandleKind::Point => bail!("A loop begins at an edge, or goes round picked faces"),
        HandleKind::Face => {
            let given = args.0.get("part").is_some_and(|p| *p != Value::Null);
            let faces: Vec<Item> = if given { vec![start] } else { a.picked.clone() };
            let faces: HashSet<Item> = faces.into_iter().filter(|i| i.kind == HandleKind::Face).collect();
            let one = |f: &Item| -> Vec<Item> {
                let edges = a.edges(*f).into_iter();
                let border = |e: &u32| {
                    let sides = a.net(*f).edges[*e as usize].faces;
                    sides.iter().filter(|i| faces.contains(&Item { i: **i, ..*f })).count() == 1
                };
                edges
                    .filter(border)
                    .map(|i| Item {
                        kind: HandleKind::Edge,
                        i,
                        ..*f
                    })
                    .collect()
            };
            let mut all: Vec<Item> = faces.iter().flat_map(one).collect();
            all.sort_by_key(|i| (i.body, i.i));
            ensure!(!all.is_empty(), "These faces close all round, so they have no border");
            return Ok(all.into());
        }
        HandleKind::Edge => {}
    }
    let solids = |e: u32| {
        let of = &net.edges[e as usize].is.handle.of;
        let mut two = [solid(&of[0]), solid(&of[1])];
        two.sort();
        two
    };
    let own = solids(start.i);
    let way = match args.text("way") {
        "AUTOMATIC" if own[0] == own[1] => "FACE",
        "AUTOMATIC" => "SEAM",
        way => way,
    };
    let next = |item: Item| -> Vec<Item> {
        let here = &net.edges[item.i as usize];
        let mut all = vec![];
        for (end, p) in here.ends.iter().enumerate() {
            let Some(p) = p else { continue };
            let others = net.points[*p as usize].edges.iter().filter(|e| **e != item.i);
            match way {
                "SEAM" => all.extend(others.filter(|e| solids(**e) == own).map(|e| edge(*e))),
                _ => {
                    // the one that goes on straightest
                    let out = here.way(end);
                    let turn = |e: &u32| {
                        let e = &net.edges[*e as usize];
                        let at = if e.ends[0] == Some(*p) { 0 } else { 1 };
                        between(out, e.way(at).map(|x| -x))
                    };
                    let best = others.map(|e| (turn(e), *e)).min_by(|a, b| a.0.total_cmp(&b.0));
                    all.extend(best.filter(|b| b.0 <= args.number("angle")).map(|b| edge(b.1)));
                }
            }
        }
        all
    };
    let made = if way == "FACE" {
        let sides = net.edges[start.i as usize].faces;
        let given = args.0.get("side").filter(|v| **v != Value::Null);
        let given = given.map(Anchor::read).transpose()?.and_then(|f| a.find(&f));
        let face = given.map(|f| f.i).filter(|f| sides.contains(f)).unwrap_or(sides[0]);
        // of a face with holes only the row this edge is in
        let border: HashSet<u32> = net.faces[face as usize].edges.iter().copied().collect();
        a.flood([start], |item| {
            let ends = a.points(item);
            let others = ends.iter().flat_map(|p| net.points[*p as usize].edges.iter());
            others.filter(|e| border.contains(e)).map(|e| edge(*e)).collect()
        })
    } else {
        a.flood([start], next)
    };
    Ok(made.into())
}

/// Across faces with four sides, each time to the edge on the other side.
pub fn ring(a: &Among, args: &Args) -> Result<Made> {
    let start = a.start(args)?;
    ensure!(start.kind == HandleKind::Edge, "A ring begins at an edge");
    let net = a.net(start);
    let opposite = |item: Item| -> Vec<Item> {
        let one = |f: &u32| -> Option<Item> {
            let edges = &net.faces[*f as usize].edges;
            let ends = a.points(item);
            let apart = |e: &u32| *e != item.i && !a.points(Item { i: *e, ..item }).iter().any(|p| ends.contains(p));
            // two rims, as on the wall of a hole, or four edges
            let fits = edges.len() == 4 || edges.len() == 2;
            let mut others = edges.iter().filter(|e| apart(e));
            let other = others.next().filter(|_| fits)?;
            others.next().is_none().then_some(Item { i: *other, ..item })
        };
        net.edges[item.i as usize].faces.iter().filter_map(one).collect()
    };
    Ok(a.flood([start], opposite).into())
}

/// All that belongs together: of the same step, of the same piece, or on faces that go on flat.
pub fn linked(a: &Among, args: &Args) -> Result<Made> {
    let given = args.0.get("part").is_some_and(|p| *p != Value::Null);
    let from = if given { vec![a.start(args)?] } else { a.picked.clone() };
    let kind = from
        .last()
        .ok_or_else(|| anyhow!("Pick a point, an edge or a face to begin with"))?
        .kind;
    if args.text("by") == "STEP" {
        // the step that came last made this part what it is
        let step = |i: Item| {
            let one = a.is(i);
            (i.body, &*one.handle.of[one.on].by)
        };
        let steps: HashSet<(usize, &str)> = from.iter().map(|i| step(*i)).collect();
        return Ok(a
            .all(kind)
            .filter(|i| steps.contains(&step(*i)))
            .collect::<Vec<_>>()
            .into());
    }
    let most = if args.text("by") == "FLAT" {
        args.number("angle")
    } else {
        360.0
    };
    let faces = from.iter().flat_map(|i| a.faces_of(*i));
    let faces = a.flood(faces, |f| {
        a.over(f, |e| a.net(f).edges[e as usize].angle() <= most + 1e-6)
    });
    Ok(a.on_faces(&faces, kind).into())
}

/// What is picked and all right beside it.
pub fn grow(a: &Among, _: &Args) -> Result<Made> {
    let mut seen: HashSet<Item> = a.picked.iter().copied().collect();
    let more = a.picked.iter().flat_map(|i| a.beside(*i)).filter(|i| seen.insert(*i));
    let more: Vec<Item> = more.collect();
    // the active one stays the last
    Ok(more
        .into_iter()
        .chain(a.picked.iter().copied())
        .collect::<Vec<_>>()
        .into())
}

/// Leaves out what lies beside something that is not picked.
pub fn shrink(a: &Among, _: &Args) -> Result<Made> {
    let picked: HashSet<Item> = a.picked.iter().copied().collect();
    let stays = |i: &&Item| a.beside(**i).iter().all(|i| picked.contains(i));
    Ok(a.picked.iter().filter(stays).copied().collect::<Vec<_>>().into())
}

/// The shortest way from the active part to another, from point to point along edges, or from face to face.
pub fn path(a: &Among, args: &Args) -> Result<Made> {
    let given = args.0.get("part").is_some_and(|p| *p != Value::Null);
    let to = a.start(args)?;
    let from = a.picked.iter().rev().find(|i| given || **i != to);
    let from = *from.ok_or_else(|| anyhow!("Pick where the way begins and where it ends"))?;
    ensure!(
        from.body == to.body && from.kind == to.kind,
        "A way goes between two parts of one kind on one object"
    );
    let steps = args.is("steps");
    let place = &a.bodies[from.body].place;
    let at = |i: Item| place.point(a.is(i).at);
    let cost = |i: Item, k: Item| match i.kind {
        _ if steps => 1.0,
        HandleKind::Point => {
            // the shortest edge between them
            let ends = [Some(i.i), Some(k.i)];
            let joins = |e: &&u32| {
                let e = a.net(i).edges[**e as usize].ends;
                e == ends || e == [ends[1], ends[0]]
            };
            let edges = a.net(i).points[i.i as usize].edges.iter().filter(joins);
            let long = edges.map(|e| {
                a.length(Item {
                    kind: HandleKind::Edge,
                    i: *e,
                    ..i
                })
            });
            long.fold(f64::MAX, f64::min)
        }
        HandleKind::Edge => 0.5 * (a.length(i) + a.length(k)),
        HandleKind::Face => long(minus(at(i), at(k))),
    };
    let apart = "These two don't hang together, so there is no way between them";
    let mut parts = if args.is("fill") {
        // all that lies on one of the shortest ways, counted in steps
        let far = |from: Item| {
            let mut far: HashMap<Item, usize> = HashMap::from([(from, 0)]);
            let mut next = VecDeque::from([from]);
            while let Some(i) = next.pop_front() {
                for k in a.beside(i) {
                    if !far.contains_key(&k) {
                        far.insert(k, far[&i] + 1);
                        next.push_back(k);
                    }
                }
            }
            far
        };
        let (one, other) = (far(from), far(to));
        let all = *one.get(&to).ok_or_else(|| anyhow!(apart))?;
        let mut on: Vec<Item> = one
            .iter()
            .filter(|(i, n)| *n + other[i] == all)
            .map(|(i, _)| *i)
            .collect();
        on.sort_by_key(|i| (one[i], i.i));
        on
    } else {
        let mut best: HashMap<Item, (f64, Item)> = HashMap::from([(from, (0.0, from))]);
        // whole numbers in the heap: they have an order
        let mut next = BinaryHeap::from([(Reverse(0u64), from.i)]);
        while let Some((_, i)) = next.pop() {
            let i = Item { i, ..from };
            if i == to {
                break;
            }
            let here = best[&i].0;
            for k in a.beside(i) {
                let far = here + cost(i, k);
                if best.get(&k).is_none_or(|b| far < b.0 - 1e-12) {
                    best.insert(k, (far, i));
                    next.push((Reverse((far * 1e9) as u64), k.i));
                }
            }
        }
        ensure!(best.contains_key(&to), apart);
        let mut way = vec![to];
        while way.last() != Some(&from) {
            way.push(best[way.last().expect("it has one")].1);
        }
        way.reverse();
        way
    };
    let every = (args.number("every") as usize).max(1);
    let mut n = 0..;
    parts.retain(|i| n.next().is_some_and(|n: usize| n.is_multiple_of(every)) || *i == to);
    Ok(parts.into())
}

/// All that is like one of those that are picked.
pub fn similar(a: &Among, args: &Args) -> Result<Made> {
    let given = args.0.get("part").is_some_and(|p| *p != Value::Null);
    let models = if given { vec![a.start(args)?] } else { a.picked.clone() };
    let first = *models
        .last()
        .ok_or_else(|| anyhow!("Pick something that others are like"))?;
    let by = match (args.text("by"), first.kind) {
        ("AUTOMATIC", HandleKind::Point) => "STEP",
        ("AUTOMATIC", _) if a.radius(first).is_some() => "RADIUS",
        ("AUTOMATIC", HandleKind::Edge) => "LENGTH",
        ("AUTOMATIC", HandleKind::Face) => "AREA",
        (by, _) => by,
    };
    let not = || anyhow!("A {} has no {}", word(first.kind), by.to_lowercase());
    let within = args.number("within").max(0.0) / 100.0;
    let step = |i: Item| {
        let one = a.is(i);
        one.handle.of[one.on].by.clone()
    };
    let models: Vec<Item> = models.into_iter().filter(|m| m.kind == first.kind).collect();
    let near = |of: &dyn Fn(Item) -> Option<f64>| -> Result<Vec<Item>> {
        let wanted: Vec<f64> = models.iter().filter_map(|m| of(*m)).collect();
        ensure!(!wanted.is_empty(), not());
        let fits = |i: &Item| of(*i).is_some_and(|x| wanted.iter().any(|w| (x - w).abs() <= (within + 1e-6) * w.abs()));
        Ok(a.all(first.kind).filter(fits).collect())
    };
    let is = |kind| if first.kind == kind { Ok(()) } else { Err(not()) };
    let parts = match by {
        "STEP" => {
            let steps: HashSet<_> = models.iter().map(|m| (m.body, step(*m))).collect();
            a.all(first.kind)
                .filter(|i| steps.contains(&(i.body, step(*i))))
                .collect()
        }
        "SORT" => {
            let sort = |i: Item| a.bodies[i.body].sorts.get(&*step(i));
            let sorts: HashSet<_> = models.iter().filter_map(|m| sort(*m)).collect();
            let fits = |i: &Item| sort(*i).is_some_and(|s| sorts.contains(s));
            a.all(first.kind).filter(fits).collect()
        }
        "RADIUS" => near(&|i| a.radius(i))?,
        "LENGTH" => {
            is(HandleKind::Edge)?;
            near(&|i| Some(a.length(i)))?
        }
        "AREA" => {
            is(HandleKind::Face)?;
            near(&|i| a.area(i))?
        }
        "ANGLE" => {
            is(HandleKind::Edge)?;
            near(&|i| {
                let e = &a.net(i).edges[i.i as usize];
                Some(if e.inside { -e.angle() } else { e.angle() })
            })?
        }
        "SIDES" => near(&|i| Some(a.edges(i).len() as f64)).and_then(|all| {
            ensure!(first.kind != HandleKind::Edge, not());
            Ok(all)
        })?,
        _ => {
            let ways: Vec<V3> = models.iter().filter_map(|m| a.way(*m)).collect();
            ensure!(!ways.is_empty(), "This one has no one direction");
            let most = args.number("angle") + 1e-4;
            let fits = |i: &Item| {
                a.way(*i).is_some_and(|w| {
                    ways.iter().any(|v| {
                        let turn = between(*v, w);
                        // an edge goes both ways
                        let turn = if i.kind == HandleKind::Edge {
                            turn.min(180.0 - turn)
                        } else {
                            turn
                        };
                        turn <= most
                    })
                })
            };
            a.all(first.kind).filter(fits).collect()
        }
    };
    // the one that was asked about stays the active one
    let mut parts: Vec<Item> = parts.into_iter().filter(|i| *i != first).collect();
    parts.push(first);
    Ok(parts.into())
}

/// All that has a trait, whatever is picked.
pub fn by_trait(a: &Among, args: &Args) -> Result<Made> {
    let (angle, number, size) = (
        args.number("angle"),
        args.number("number") as usize,
        args.number("size"),
    );
    let edge = |i: Item| &a.net(i).edges[i.i as usize];
    let face = |i: Item| &a.net(i).faces[i.i as usize];
    let parts: Vec<Item> = match args.text("has") {
        "SHARP" => a
            .all(HandleKind::Edge)
            .filter(|i| edge(*i).angle() >= angle - 1e-6)
            .collect(),
        "INNER_EDGE" => a.all(HandleKind::Edge).filter(|i| edge(*i).inside).collect(),
        "OUTER_EDGE" => a.all(HandleKind::Edge).filter(|i| !edge(*i).inside).collect(),
        "ROUND" => a.all(HandleKind::Face).filter(|i| !face(*i).flat).collect(),
        "SIDES" => a
            .all(HandleKind::Face)
            .filter(|i| face(*i).edges.len() == number)
            .collect(),
        "POLES" => a
            .all(HandleKind::Point)
            .filter(|i| a.edges(*i).len() == number)
            .collect(),
        "SHORT" => a.all(HandleKind::Edge).filter(|i| a.length(*i) <= size).collect(),
        "THIN_WALL" => a
            .all(HandleKind::Face)
            .filter(|i| a.thick(*i).is_some_and(|t| t <= size))
            .collect(),
        "SLIVER" => {
            // as wide as a strip of its area with its border, and that is next to nothing
            let wide = |i: Item| {
                let around: f64 = a
                    .edges(i)
                    .iter()
                    .map(|e| {
                        a.length(Item {
                            kind: HandleKind::Edge,
                            i: *e,
                            ..i
                        })
                    })
                    .sum();
                a.area(i).map(|area| 2.0 * area / around.max(1e-300))
            };
            a.all(HandleKind::Face)
                .filter(|i| wide(*i).is_some_and(|w| w <= size))
                .collect()
        }
        "LOOSE" | "HOLLOW" => {
            let hollow = args.text("has") == "HOLLOW";
            let mut parts = vec![];
            for body in 0..a.bodies.len() {
                let mut pieces = a.pieces(body);
                let is_hollow = |p: &Vec<Item>| a.is_hollow(p);
                if hollow {
                    pieces.retain(is_hollow);
                } else {
                    // all but the biggest one
                    pieces.retain(|p| !is_hollow(p));
                    pieces.sort_by(|p, q| a.size(q).total_cmp(&a.size(p)));
                    pieces.drain(..1.min(pieces.len()));
                }
                parts.extend(pieces.into_iter().flatten());
            }
            parts
        }
        _ => {
            let axis = ["X", "Y", "Z"]
                .iter()
                .position(|x| *x == args.text("axis"))
                .unwrap_or(0);
            let kind = a.kind(args);
            let beyond = |i: &Item| {
                let at = a.is(*i).at[axis] * a.scale(i.body);
                match args.text("side") {
                    "MIDDLE" => at.abs() <= size,
                    "MINUS" => at < -size,
                    _ => at > size,
                }
            };
            a.all(kind).filter(beyond).collect()
        }
    };
    ensure!(!parts.is_empty(), "Nothing here is like that");
    Ok(parts.into())
}

impl Among {
    /// The pieces of a body that don't touch each other, as faces.
    fn pieces(&self, body: usize) -> Vec<Vec<Item>> {
        let mut seen = HashSet::new();
        let faces: Vec<Item> = self.all(HandleKind::Face).filter(|f| f.body == body).collect();
        let mut pieces = vec![];
        for face in faces {
            if !seen.contains(&face) {
                let piece = self.flood([face], |f| self.over(f, |_| true));
                seen.extend(piece.iter().copied());
                pieces.push(piece);
            }
        }
        pieces
    }

    fn spots(&self, piece: &[Item]) -> Vec<[V3; 2]> {
        piece
            .iter()
            .flat_map(|f| self.net(*f).faces[f.i as usize].spots.clone())
            .collect()
    }

    /// How far a piece reaches from corner to corner.
    fn size(&self, piece: &[Item]) -> f64 {
        let on = self.spots(piece);
        let edges = piece.iter().flat_map(|f| self.edges(*f).into_iter().map(|e| (*f, e)));
        let lines = edges.flat_map(|(f, e)| self.net(f).edges[e as usize].line.clone());
        let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in on.iter().map(|s| s[0]).chain(lines) {
            low = std::array::from_fn(|k| low[k].min(p[k]));
            high = std::array::from_fn(|k| high[k].max(p[k]));
        }
        long(minus(high, low))
    }

    /// Whether these faces are the wall around an empty room: where the piece ends they look back into it.
    fn is_hollow(&self, piece: &[Item]) -> bool {
        let on = self.spots(piece);
        let ends = (0..6).filter_map(|way| {
            let (k, sign) = (way / 2, if way % 2 == 0 { 1.0 } else { -1.0 });
            let last = on.iter().max_by(|a, b| (sign * a[0][k]).total_cmp(&(sign * b[0][k])))?;
            Some(if last[1][k] * sign < 0.0 { 1 } else { -1 })
        });
        ends.sum::<i32>() > 0
    }

    /// How thick the material is behind a face, where it is thinnest among the places that are known.
    fn thick(&self, face: Item) -> Option<f64> {
        let known = &self.bodies[face.body].known;
        let mut probe = known.twin.gauge().probe();
        let [low, high] = known.twin.gauge().size();
        let most = long(minus(high, low));
        let scale = self.scale(face.body);
        let spots = &known.net.faces[face.i as usize].spots;
        let through = spots.iter().map(|[p, out]| {
            let mut far = 1e-6 * most;
            for _ in 0..200 {
                let v = probe.value(std::array::from_fn(|k| p[k] - far * out[k]));
                if v >= -1e-7 * most || far > most {
                    break;
                }
                far += 0.9 * v.abs().max(1e-6 * most);
            }
            far * scale
        });
        through.min_by(f64::total_cmp)
    }
}

/// Keeps some of what is picked, then leaves some out, and so on, as they follow each other from the active one.
pub fn every(a: &Among, args: &Args) -> Result<Made> {
    let (keep, skip) = (
        args.number("keep").max(1.0) as usize,
        args.number("skip").max(1.0) as usize,
    );
    let offset = args.number("offset") as i64;
    let picked: HashSet<Item> = a.picked.iter().copied().collect();
    let mut steps: HashMap<Item, usize> = HashMap::new();
    // each group that hangs together begins at its last one
    for start in a.picked.iter().rev() {
        if steps.contains_key(start) {
            continue;
        }
        steps.insert(*start, 0);
        let mut next = VecDeque::from([*start]);
        while let Some(i) = next.pop_front() {
            for k in a.next_to(i) {
                if picked.contains(&k) && !steps.contains_key(&k) {
                    steps.insert(k, steps[&i] + 1);
                    next.push_back(k);
                }
            }
        }
    }
    let round = (keep + skip) as i64;
    let stays = |i: &&Item| (steps[*i] as i64 + offset).rem_euclid(round) < keep as i64;
    let parts: Vec<Item> = a.picked.iter().filter(stays).copied().collect();
    ensure!(!parts.is_empty(), "Nothing would stay picked");
    Ok(parts.into())
}

impl Among {
    /// As [`Among::beside`], but faces have to share an edge: so every second one makes a chess board.
    fn next_to(&self, item: Item) -> Vec<Item> {
        if item.kind != HandleKind::Face {
            return self.beside(item);
        }
        self.over(item, |_| true)
    }
}

/// What lies on the other side of the middle.
pub fn mirrored(a: &Among, args: &Args) -> Result<Made> {
    let axis = ["X", "Y", "Z"]
        .iter()
        .position(|x| *x == args.text("axis"))
        .unwrap_or(0);
    let size = args.number("size");
    let mut seen: HashSet<Item> = HashSet::new();
    let (mut parts, mut none) = (vec![], 0);
    for item in &a.picked {
        let others = a.all(item.kind).filter(|i| i.body == item.body);
        let own = a.middle(*item).map(|mut p| {
            p[axis] = -p[axis];
            p
        });
        let far = |i: Item| own.zip(a.middle(i)).map_or(f64::MAX, |(p, q)| long(minus(p, q)));
        let best = others.map(|i| (far(i), i)).min_by(|a, b| a.0.total_cmp(&b.0));
        match best.filter(|b| b.0 * a.scale(item.body) <= size) {
            Some((_, other)) => parts.extend(Some(other).filter(|i| seen.insert(*i))),
            None => none += 1,
        }
    }
    ensure!(
        !parts.is_empty(),
        "Nothing that is picked has a partner on the other side"
    );
    if args.is("both") {
        let own: Vec<Item> = a.picked.iter().filter(|i| seen.insert(**i)).copied().collect();
        parts.splice(0..0, own);
    }
    let note = (none > 0).then(|| match none {
        1 => "One of them has no partner on the other side".into(),
        _ => format!("{none} of them have no partner on the other side"),
    });
    Ok(Made { parts, note })
}

impl Among {
    /// The middle of all of it. An edge's by its length, a face's by its border.
    fn middle(&self, item: Item) -> Option<V3> {
        let net = self.net(item);
        let lines: Vec<&Vec<V3>> = match item.kind {
            HandleKind::Point => return Some(self.is(item).at),
            _ => self.edges(item).iter().map(|e| &net.edges[*e as usize].line).collect(),
        };
        let (mut sum, mut all) = ([0.0; 3], 0.0);
        for w in lines.iter().flat_map(|l| l.windows(2)) {
            let far = long(minus(w[1], w[0]));
            all += far;
            sum = std::array::from_fn(|k| sum[k] + far * 0.5 * (w[0][k] + w[1][k]));
        }
        (all > 0.0).then(|| sum.map(|x| x / all))
    }
}

/// Some of them by chance: of what is picked, or of all when nothing is. The same number always gives the same ones.
pub fn random(a: &Among, args: &Args) -> Result<Made> {
    let from: Vec<Item> = if a.picked.is_empty() {
        a.all(a.kind(args)).collect()
    } else {
        a.picked.clone()
    };
    let seed = args.number("seed") as i64 as u64;
    let chance = |i: &Item| {
        // by its name, so that it stays when something else is added
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ sum_of(&a.is(*i).handle, a.is(*i).at);
        for _ in 0..3 {
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x ^= x >> 27;
        }
        x as f64 / u64::MAX as f64
    };
    let part = args.number("percent") / 100.0;
    let parts: Vec<Item> = from.into_iter().filter(|i| chance(i) < part).collect();
    ensure!(
        !parts.is_empty(),
        "So few that none is left. Raise the share, or take another seed"
    );
    Ok(parts.into())
}

fn sum_of(handle: &Handle, at: V3) -> u64 {
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    // two halves of one edge have one name
    let place = at.map(|x| format!("{:.5}", x));
    for b in format!("{handle:?}{place:?}").bytes() {
        sum = (sum ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    sum
}
