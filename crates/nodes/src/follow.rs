// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a part of a shape is, for the objects and origins that go along with it. Asked while a command runs and wherever places are
//! worked out, so it waits for no job: the recipe is made here, from the steps that take microseconds. What reworks the surface by hand
//! or in blocks is left out, and the shape before it stands for it.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};

use orrastra_field::{Gauge, Ground, Shape, Spot, Stand, Standing, Twin, cross, dot, long, scale, sub, unit};
use orrastra_geometry::Bench;
use orrastra_jobs::Job;
use orrastra_scene::{Frames, Map, Matrix, Name, Scene, Time, V3, Value};
use orrastra_store::{Budget, Store};

use crate::engine::{Broke, by_code};
use crate::left_out::{self, Came, Left};
use crate::plan::{Codes, How, Plan, Spec, Within};
use crate::shapes::cut::carried;
use crate::{Anchor, Data, Key, Sort, Wrong, codes};

/// A part that something goes along with, as a file has it: an [`Anchor`], and beside it
/// - `center`: it goes by the middle of a hole, not by the place on its wall;
/// - `frame`: where it was last, in the shape's space. What goes along stays there when the part is gone;
/// - `moves`: the shape has keys or expressions, so the place has to be found anew at each frame;
/// - `lost`: the part is gone;
/// - `covered`: it is there, but at this place something else was cut away or put on. What goes along still does.
#[derive(Clone, Debug, PartialEq)]
pub struct Followed {
    pub part: Anchor,
    pub center: bool,
    pub frame: Matrix,
    pub moves: bool,
    pub lost: bool,
    pub covered: bool,
}

/// A shape as it is at a moment.
#[derive(Clone)]
pub struct Footing {
    shape: Option<Arc<Shape>>,
    grounds: Arc<Mutex<HashMap<Vec<u64>, Arc<Ground>>>>,
    whole: Arc<OnceLock<Twin>>,
    /// Two with the same one are the same shape.
    pub key: Key,
    /// It is another one at other frames.
    pub moves: bool,
}

/// So many shapes and steps that were made stay known.
const MOST: usize = 1 << 14;

/// The plans of the two scenes that were asked about last, the newest last, and what their steps made.
#[derive(Default)]
struct Kept {
    plans: Vec<Plan>,
    /// The nodes that may be others in one of the two than in the other, when that is known.
    apart: Option<Vec<Name>>,
    made: HashMap<Key, Result<Came, Left>>,
    /// The shapes that were asked about last, with what was found out about them.
    footings: VecDeque<Footing>,
}

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
static CODES: LazyLock<Codes> = LazyLock::new(|| Arc::new(codes().map(|c| (c.of, c)).collect()));
/// Quick steps hold no rows, so nothing is ever put there.
static BENCH: LazyLock<Bench> = LazyLock::new(|| {
    let budget = Budget::new(1 << 26);
    let nowhere = std::env::temp_dir().join("orrastra-nothing");
    Bench {
        store: Store::new(nowhere, false, &budget, 0, |_| None),
        job: Job::here("Following a shape", &budget),
    }
});

thread_local! {
    static ASKS: Cell<bool> = const { Cell::new(false) };
}

/// The shape that a node gives at a moment.
pub fn footing(scene: &Scene, node: &Name, time: Time) -> Footing {
    asked(|kept| {
        let spec = kept.plan(scene, time).spec(node);
        let moves = spec.frames != Frames::ALL;
        if let Some(known) = kept.footings.iter().find(|f| f.key == spec.key && f.moves == moves) {
            return known.clone();
        }
        if kept.made.len() > MOST {
            kept.made.clear();
        }
        let new = Footing {
            shape: shape_of(&spec, &mut kept.made),
            grounds: Arc::default(),
            whole: Arc::default(),
            key: spec.key,
            moves,
        };
        if kept.footings.len() == 8 {
            kept.footings.pop_front();
        }
        kept.footings.push_back(new.clone());
        new
    })
}

/// For each node what [`Footing::key`] and [`Footing::moves`] are. `after` is the scene that a command just made of this one: asking
/// about it is quick from then on, however much is in it. So it is in a drag, which makes one after another of the same scene.
pub fn footings_before(scene: &Scene, nodes: &[Name], time: Time, after: &Scene) -> Vec<(Key, bool)> {
    asked(|kept| {
        let plan = kept.plan(scene, time);
        let specs = nodes.iter().map(|node| plan.spec(node));
        let all = specs.map(|spec| (spec.key, spec.frames != Frames::ALL)).collect();
        if scene.stamp() != after.stamp() {
            let changed = after.touched_nodes();
            match (kept.plans.len() > 1, kept.apart.take()) {
                (true, Some(apart)) => {
                    let mut plan = kept.plans.remove(0);
                    plan.go_on(
                        after.clone(),
                        apart.into_iter().chain(changed.iter().cloned()).collect(),
                    );
                    plan.turn_to(time);
                    kept.plans.push(plan);
                }
                _ => drop(kept.plan(after, time)),
            }
            kept.apart = Some(changed);
        }
        all
    })
}

fn asked<T>(what: impl FnOnce(&mut Kept) -> T) -> T {
    ASKS.set(true);
    let did = catch_unwind(AssertUnwindSafe(|| {
        what(&mut KEPT.lock().unwrap_or_else(PoisonError::into_inner))
    }));
    ASKS.set(false);
    did.unwrap_or_else(|broke| resume_unwind(broke))
}

impl Kept {
    /// The plan of a scene at a moment.
    fn plan(&mut self, scene: &Scene, time: Time) -> &mut Plan {
        let same = |p: &Plan| p.scene().stamp() == scene.stamp() && p.scene().home() == scene.home();
        let plan = match self.plans.iter().position(same) {
            Some(at) => {
                let mut plan = self.plans.remove(at);
                plan.turn_to(time);
                plan
            }
            None if self.plans.len() > 1 => {
                let mut plan = self.plans.remove(0);
                self.apart = None;
                plan.go_to(scene.clone(), time);
                plan
            }
            None => {
                self.apart = None;
                Plan::new(&CODES, Within::new(scene.clone(), time))
            }
        };
        self.plans.push(plan);
        self.plans.last_mut().expect("just put there")
    }
}

/// Forgets the scenes it was asked about.
pub fn let_go() {
    let old = std::mem::take(&mut *KEPT.lock().unwrap_or_else(PoisonError::into_inner));
    drop(old);
}

/// What the first output of a node gives. With a list of its own, for a chain can be longer than calls can be deep.
fn shape_of(spec: &Arc<Spec>, made: &mut HashMap<Key, Result<Came, Left>>) -> Option<Arc<Shape>> {
    let mut left = vec![spec];
    while let Some(next) = left.last().copied() {
        if made.contains_key(&next.key) {
            left.pop();
            continue;
        }
        let before = left.len();
        let waits = next.inputs.iter().map(|(_, from, _)| from);
        left.extend(waits.filter(|from| !made.contains_key(&from.key)));
        if left.len() == before {
            let did = make(next, made);
            made.insert(next.key, did);
            left.pop();
        }
    }
    field(made.get(&spec.key)?.as_ref().ok()?.first()?)
}

fn field(data: &Data) -> Option<Arc<Shape>> {
    match data {
        Data::Field(shape) => Some(shape.clone()),
        _ => None,
    }
}

fn make(spec: &Spec, made: &HashMap<Key, Result<Came, Left>>) -> Result<Came, Left> {
    let inputs: Vec<_> = spec.inputs.iter().map(|(_, from, _)| made[&from.key].clone()).collect();
    let none = |why| Err(Left::of(spec, why));
    match &spec.how {
        How::Kept(_) | How::Facts => return none(Wrong::Waits(spec.node.clone())),
        // what takes longer is not worked out here: the shape before it stands for it
        How::Code { code, muted: false, .. } if !matches!(code.sort, Sort::Quick) => {
            let first = inputs.iter().zip(&spec.inputs).find_map(|(came, (_, _, out))| {
                let came = came.as_ref().ok()?;
                Some((field(came.get(*out)?)?, came))
            });
            return first.map_or_else(
                || none(Wrong::Waits(spec.node.clone())),
                |(shape, came)| {
                    Ok(Came {
                        data: [Data::Field(shape)].into(),
                        ..came.clone()
                    })
                },
            );
        }
        _ => {}
    }
    let did = left_out::work_out(spec, &inputs, |come| match &spec.how {
        How::There(data) => Ok((data.clone(), vec![])),
        // an asset: each output is what one wire brings
        How::Through => {
            let many = spec.inputs.iter().map(|(into, ..)| into + 1).max().unwrap_or(0);
            let mut all = vec![Data::Nothing; many];
            come.iter().for_each(|(into, data)| all[*into] = data.clone());
            Ok((all, vec![]))
        }
        How::Cannot(why) => Err(Broke::Here(why.clone())),
        _ => match catch_unwind(AssertUnwindSafe(|| by_code(spec, come, &BENCH, None))) {
            Ok(Ok(all)) => Ok((all, vec![])),
            Ok(Err(e)) => Err(Broke::Here(Wrong::Failed(format!("{e:#}").into()))),
            Err(_) => Err(Broke::Here(Wrong::Waits(spec.node.clone()))),
        },
    });
    did.map_err(|broke| match broke {
        Broke::Here(why) | Broke::Outside(why) | Broke::TooMuch(why) => Left::of(spec, why),
        Broke::Before(Some(left)) => *left,
        Broke::Before(None) | Broke::Again(_) => Left::of(spec, Wrong::Waits(spec.node.clone())),
    })
}

/// Where a cut or a piece of hardware stands on its face at a moment, in the space of the shape: its own axes, Z out of the face. And
/// the radius there, when the face is a round wall.
pub fn stands_now(scene: &Scene, step: &Name, time: Time) -> Option<(Matrix, Option<f64>)> {
    let node = scene.nodes().get(step)?;
    let three = |name: &str| node.setting(name).and_then(Value::numbers).unwrap_or_default();
    let was = Spot::new(three("center"), three("rotation"), 1.0);
    let on = node.setting("on").and_then(Value::list).and_then(<[_]>::first);
    let on = on.filter(|_| node.setting("stays") != Some(&Value::Bool(true)));
    let now = on.and_then(|on| {
        let anchor = Anchor::read(on).ok()?;
        let shape = footing(scene, step, time).shape?;
        let now = orrastra_field::stand(&shape, &anchor.handle.of[0], anchor.rest, anchor.at).ok()?;
        Some((carried(was, &anchor, &now), now.radius))
    });
    let (Spot { at, axes, .. }, radius) = now.unwrap_or((was, None));
    let turn = orrastra_scene::flipped(&axes);
    Some((Matrix { turn, at }, radius))
}

impl Followed {
    /// The part as it is in a shape now. None when it is not there.
    pub fn of(part: &Anchor, center: bool, on: &Footing) -> Option<Followed> {
        let rest = part.rest;
        let now = on.stand(part, rest, part.at, center)?;
        let part = Anchor {
            object: None,
            at: now.at,
            axes: Some(now.axes),
            out: Some(now.out),
            ..part.clone()
        };
        Some(Followed {
            frame: frame(&now, &part, center),
            part,
            center,
            moves: on.moves,
            lost: false,
            covered: false,
        })
    }

    /// The same as the shape has it now. Gone, it stays where it was.
    pub fn now(&self, on: &Footing) -> Followed {
        let found = on.stand(&self.part, self.part.rest, self.frame.at, self.center);
        Followed {
            frame: found
                .as_ref()
                .map_or(self.frame, |now| frame(now, &self.part, self.center)),
            moves: on.moves,
            lost: found.is_none(),
            covered: found.is_some() && !self.center && on.covers(&self.part),
            part: self.part.clone(),
            center: self.center,
        }
    }

    /// Into what the file had, so what a newer version wrote there stays.
    pub fn write(&self, mut all: Map) -> Value {
        if let Value::Map(part) = self.part.write() {
            part.iter().for_each(|(name, value)| all.set(name, value.clone()));
        }
        all.set("frame", self.frame.value());
        for (name, value) in [
            ("center", if self.center { true.into() } else { Value::Null }),
            ("moves", if self.moves { true.into() } else { Value::Null }),
            ("lost", if self.lost { true.into() } else { Value::Null }),
            ("covered", if self.covered { true.into() } else { Value::Null }),
        ] {
            match value {
                Value::Null => drop(all.take(name)),
                value => all.set(name, value),
            }
        }
        Value::Map(all)
    }

    pub fn read(value: &Value) -> Option<Followed> {
        let all = value.map()?;
        let is = |name: &str| all.get(name) == Some(&Value::Bool(true));
        Some(Followed {
            part: Anchor::read(value).ok()?,
            center: is("center"),
            frame: Matrix::read(all.get("frame")?)?,
            moves: is("moves"),
            lost: is("lost"),
            covered: is("covered"),
        })
    }
}

impl Footing {
    /// Whether it is a solid, whose faces and edges have names.
    pub fn is_solid(&self) -> bool {
        self.shape.is_some()
    }

    /// Whether no place at all is inside this shape, as far as places a sixteenth of its thinnest side apart can tell. None
    /// when that is not known: not a solid, or one that takes too long to search.
    pub fn is_empty(&self) -> Option<bool> {
        const MOST: usize = 100_000;
        let shape = Gauge::new(self.shape.as_ref()?);
        let [low, high] = shape.hold();
        let edges: [f64; 3] = std::array::from_fn(|i| high[i] - low[i]);
        if !edges.iter().all(|e| e.is_finite()) {
            return None;
        }
        if edges.iter().any(|e| *e <= 0.0) {
            return Some(true);
        }
        let fine = edges.iter().fold(f64::MAX, |a, b| a.min(*b)) / 16.0;
        let mut probe = shape.probe();
        let mut left = vec![[low, high]];
        for _ in 0..MOST {
            let Some([low, high]) = left.pop() else {
                return Some(true);
            };
            let middle: [f64; 3] = std::array::from_fn(|i| 0.5 * (low[i] + high[i]));
            if probe.value(middle) < 0.0 {
                return Some(false);
            }
            let half: f64 = (0..3).map(|i| (0.5 * (high[i] - low[i])).powi(2)).sum::<f64>().sqrt();
            let long = (0..3)
                .max_by(|a, b| (high[*a] - low[*a]).total_cmp(&(high[*b] - low[*b])))
                .unwrap_or(0);
            if high[long] - low[long] < fine || probe.look(middle, half)[0] > 0.0 {
                continue;
            }
            let (mut first, mut second) = ([low, high], [low, high]);
            (first[1][long], second[0][long]) = (middle[long], middle[long]);
            left.extend([first, second]);
        }
        None
    }

    fn covers(&self, part: &Anchor) -> bool {
        let Some(shape) = &self.shape else { return false };
        let whole = self.whole.get_or_init(|| Twin::new(shape));
        matches!(
            whole.stands(&part.handle, part.on, part.rest),
            Standing::Covered(_) | Standing::Gone(_)
        )
    }

    fn stand(&self, part: &Anchor, rest: V3, near: V3, center: bool) -> Option<Stand> {
        let steps = Ground::steps(&part.handle);
        let mut all = self.grounds.lock().unwrap_or_else(PoisonError::into_inner);
        let shape = self.shape.as_ref()?;
        let ground = all
            .entry(steps)
            .or_insert_with_key(|steps| Ground::of(shape, steps).into())
            .clone();
        drop(all);
        ground.stand(&part.handle, part.on, rest, near, center).ok()
    }
}

/// How the part stands, in the shape's space and without any size. On a face it goes by the way out, so it leans as the face does, and
/// round that by the axis of the solid that lay flattest on the face when it was picked. Elsewhere it goes by the axes of the solid.
fn frame(now: &Stand, part: &Anchor, center: bool) -> Matrix {
    let of = |x: V3, y: V3, z: V3| Matrix {
        turn: std::array::from_fn(|i| [x[i], y[i], z[i]]),
        at: now.at,
    };
    let (axes, out) = (part.axes.unwrap_or(now.axes), part.out.unwrap_or(now.out));
    if part.kind() == "face" && !center {
        let lean = |i: &usize| dot(unit(axes[*i]), unit(out)).abs();
        let along = (0..3).min_by(|a, b| lean(a).total_cmp(&lean(b))).unwrap_or(0);
        let z = unit(now.out);
        let x = sub(now.axes[along], scale(z, dot(now.axes[along], z)));
        if long(x) > 1e-9 * long(now.axes[along]) {
            return of(unit(x), cross(z, unit(x)), z);
        }
    }
    let x = unit(now.axes[0]);
    let y = unit(sub(now.axes[1], scale(x, dot(now.axes[1], x))));
    of(x, y, cross(x, y))
}

/// For [`orrastra_scene::Moment`]: where a part of what a node gives is at a moment. None when it is gone then, and while a shape is
/// worked out: one that hangs on where its own follower stands would never be done.
pub(crate) fn part_at(scene: &Scene, node: &Name, part: &Value, time: Time) -> Option<Matrix> {
    if ASKS.get() {
        return None;
    }
    let followed = Followed::read(part)?;
    let on = footing(scene, node, time);
    let now = on.stand(&followed.part, followed.part.rest, followed.frame.at, followed.center)?;
    Some(frame(&now, &followed.part, followed.center))
}
