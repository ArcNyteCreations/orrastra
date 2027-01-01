// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things are: the one place that says in which order location, rotation, scale, origin and parents count.
//!
//! A point `p` of an object's shape stands at
//!
//! `parent * kept * (location + slant * rotation * scale * axes⁻¹ * (p - origin))`
//!
//! `kept` is `parent_inverse`: the parent's inverse from the moment of parenting, so nothing jumps then. The delta is added to
//! the location and comes over the rotation and the scale. `parent` is where the parent's origin stands and how it is turned and
//! sized: its shape and origin don't count, only its place. Constraints come before all of it, the last one first: each moves the
//! object from where its parent and the constraints before it have put it.
//!
//! All of it is asked for a moment, for keys and expressions change every part of it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::constraints::{There, ruled, split};
use crate::curves::{Spring, Swing};
use crate::matrix::{
    Matrix, STILL, Turn, V3, after, apart, flipped, lengths, plus, quaternion, rotation_in, sized, times, turned,
    volume, way,
};
use crate::motion::{carried_off, curve_in};
use crate::{Constraint, CurvePath, Map, Name, Node, Object, Rotation, Scene, Time, Transform, Value};

impl Transform {
    /// Where the origin stands, how the axes are turned and sized: without the parent.
    pub fn frame(&self) -> Matrix {
        let rotation = after(&turned(self.delta.rotation), &self.rotation.turn());
        let straight = after(&rotation, &sized(times(self.scale, self.delta.scale)));
        Matrix {
            turn: after(&self.slant, &straight),
            at: plus(self.location, self.delta.location),
        }
    }

    /// From the shape's own space to the origin's.
    pub fn from_shape(&self) -> Matrix {
        let turn = flipped(&turned(self.origin_rotation));
        let at = way(&turn, self.origin).map(|x| 0.0 - x);
        Matrix { turn, at }
    }

    /// The same way of writing it, standing at `frame`. The delta stays as it is. None when `frame` is flat, or the delta is.
    pub fn at(&self, frame: &Matrix) -> Option<Transform> {
        let (rotation, scale, slant) = apart(&frame.turn, times(self.scale, self.delta.scale))?;
        if self.delta.scale.contains(&0.0) {
            return None;
        }
        let own = after(&flipped(&turned(self.delta.rotation)), &rotation);
        Some(Transform {
            location: std::array::from_fn(|i| crate::matrix::neat(frame.at[i] - self.delta.location[i])),
            rotation: self.rotation.with(&own),
            scale: std::array::from_fn(|i| crate::matrix::neat(scale[i] / self.delta.scale[i])),
            slant,
            ..*self
        })
    }
}

/// What an object takes from its parent's place.
pub(crate) fn taken(parent: &Matrix, object: &Object) -> Matrix {
    let takes = object.setting("parent_takes").and_then(Value::list).unwrap_or_default();
    let [location, rotation, scale] = std::array::from_fn(|i| takes.get(i) != Some(&Value::Bool(false)));
    if location && rotation && scale {
        return *parent;
    }
    let mut size = lengths(&parent.turn).map(|x| if x < 1e-12 { 1.0 } else { x });
    if volume(&parent.turn) < 0.0 {
        size[2] = -size[2];
    }
    let turn: Turn = if rotation {
        rotation_in(&parent.turn)
    } else {
        crate::matrix::STILL
    };
    Matrix {
        turn: after(&turn, &sized(if scale { size } else { [1.0; 3] })),
        at: if location { parent.at } else { [0.0; 3] },
    }
}

impl Scene {
    /// An object, its parent, that one's parent, and so on. A file can hold a circle, though no tool makes one: it ends there.
    pub fn line(&self, object: &str) -> Vec<(&Name, &Object)> {
        let mut all: Vec<(&Name, &Object)> = vec![];
        let mut next = self.objects().full(object);
        while let Some((name, one)) = next {
            // long lines are rare, and a circle is found the second time round at the latest
            if all.len() >= 32 && all.len().is_power_of_two() {
                let mut seen = std::collections::HashSet::new();
                if let Some(again) = all.iter().position(|(n, _)| !seen.insert(*n)) {
                    all.truncate(again);
                    break;
                }
            }
            if all.len() < 32 && all.iter().any(|(n, _)| *n == name) {
                break;
            }
            all.push((name, one));
            next = one.parent().and_then(|p| self.objects().full(p));
        }
        all
    }

    /// The objects that say where this one is, at any frame: its parents, and what its constraints go by.
    pub fn goes_by(&self, object: &Object) -> Vec<&Name> {
        let mut all: Vec<&Name> = vec![];
        let mut add = |name: &str| {
            if let Some((name, _)) = self.objects().full(name)
                && !all.contains(&name)
            {
                all.push(name);
            }
        };
        if let Some(parent) = object.parent().filter(|_| !on_a_part(object)) {
            add(parent);
        }
        for stage in later(object) {
            let stage = Object::read(stage.clone());
            stage.parent().filter(|_| !on_a_part(&stage)).inspect(|p| add(p));
        }
        for c in object.constraints().filter(|c| !c.muted()) {
            c.target().inspect(|t| add(t));
        }
        all
    }

    /// The way from one object to another by what each goes by, when there is one: so the first can't hold the second too.
    pub fn leads(&self, from: &str, to: &str) -> Option<Vec<&Name>> {
        let (from, _) = self.objects().full(from)?;
        let mut by: HashMap<&Name, Option<&Name>> = HashMap::from([(from, None)]);
        let mut next = vec![from];
        while let Some(one) = next.pop() {
            if **one == *to {
                let mut way = vec![one];
                while let Some(before) = by[way[way.len() - 1]] {
                    way.push(before);
                }
                way.reverse();
                return Some(way);
            }
            for other in self.objects().get(one).map(|o| self.goes_by(o)).unwrap_or_default() {
                by.entry(other).or_insert_with(|| {
                    next.push(other);
                    Some(one)
                });
            }
        }
        None
    }
}

/// What it hangs on later: each from a frame on, with all a parent needs.
fn later(object: &Object) -> impl Iterator<Item = &Map> {
    let all = object
        .all()
        .get("parent_later")
        .and_then(Value::list)
        .unwrap_or_default();
    all.iter()
        .filter_map(|v| if let Value::Map(m) = v { Some(m) } else { None })
}

/// What says how it hangs on its parent at a frame: the object itself, or a later parent.
fn stage(object: &Object, frame: f64) -> Cow<'_, Object> {
    let from = |m: &Map| m.get("frame").and_then(Value::number).unwrap_or_default();
    let now = later(object)
        .filter(|m| from(m) <= frame + 1e-6)
        .max_by(|a, b| from(a).total_cmp(&from(b)));
    now.map_or(Cow::Borrowed(object), |m| Cow::Owned(Object::read(m.clone())))
}

/// For one whose parent is no object: it stays where it was last.
fn held_by_none(object: &Object) -> Matrix {
    let was = object.all().get("parent_was").and_then(Matrix::read);
    was.map_or(Matrix::NONE, |was| held(&was, object))
}

fn kept(object: &Object) -> Matrix {
    let kept = object.all().get("parent_inverse").and_then(Matrix::read);
    kept.unwrap_or(Matrix::NONE)
}

fn held(parent: &Matrix, object: &Object) -> Matrix {
    if on_a_part(object) {
        return Matrix::NONE;
    }
    taken(parent, object).of(&kept(object))
}

/// It goes along with a point of a mesh or a joint of its parent. Those are not worked out yet.
pub(crate) fn on_a_part(object: &Object) -> bool {
    object.all().text("parent_type").is_some_and(|t| &**t != "OBJECT") && object.followed_part().is_none()
}

/// What to keep so that an object is held by `parent` just as `before`. None when what it takes from the parent is flat.
pub fn keep(object: &Object, parent: &Matrix, before: &Matrix) -> Option<Matrix> {
    Some(taken(parent, object).back()?.of(before))
}

/// A moment, and what works out keys, expressions and curves for it. `nodes::at` makes it.
#[derive(Clone, Copy)]
pub struct Moment {
    pub time: Time,
    /// An object with every setting as it is then.
    pub object: for<'a> fn(&'a Scene, &str, &'a Object, Time) -> Cow<'a, Object>,
    /// Where a part is, in the space of the shape that a node gives, for what goes along with it. None when it is gone.
    pub part: fn(&Scene, &Name, &Value, Time) -> Option<Matrix>,
    /// The same for a node.
    pub node: for<'a> fn(&'a Scene, &str, &'a Node, Time) -> Cow<'a, Node>,
}

impl Moment {
    /// How far a node, and those before it, have taken their shape from where it is at rest, in the shape's own space.
    pub fn carries(&self, scene: &Scene, node: &Name) -> Matrix {
        carried_off(scene, node, self, self.time).unwrap_or(Matrix::NONE)
    }
}

/// Where the objects of a scene are at a moment. Each is worked out once.
///
/// Objects that go by each other in a circle can be in a file, though no tool makes them: what would close the circle is left out,
/// whichever of them is asked for first.
pub struct Places<'a> {
    scene: &'a Scene,
    moment: Moment,
    stands: HashMap<(u64, &'a str), Stand>,
    objects: HashMap<(u64, &'a str), Object>,
    /// Those that no circle can be reached from.
    free: HashSet<&'a str>,
    /// By object and constraint: how something trails, frame by frame. Only the last run: with keys on its settings each frame has
    /// one of its own, and all of them took hundreds of megabytes.
    trails: HashMap<(&'a str, usize), Run>,
    /// By object, for those that trail.
    ready: HashMap<&'a str, Ready>,
    /// By object and constraint: what trails go after at each whole frame. Many trails go after the same.
    goals: HashMap<(&'a str, usize), HashMap<i64, Goal>>,
    paths: HashMap<(u64, &'a str), Option<Arc<CurvePath>>>,
}

#[derive(Clone, Copy)]
struct Stand {
    /// What stands before its own place: its parent.
    held: Matrix,
    /// The same with its constraints.
    carried: Matrix,
    frame: Matrix,
    /// What goes along with it: its frame, taken on by the nodes that move its shape.
    leads: Matrix,
}

/// What spares a trail from looking at each of its frames again.
#[derive(Clone, Copy, Default)]
struct Ready {
    /// No key and no expression changes its constraints.
    stays: bool,
    /// From this whole frame to that all that it goes by is in `stands`.
    frames: Option<(i64, i64)>,
}

/// Where a thing that trails is, and what it goes after.
#[derive(Clone, Copy)]
struct Trail {
    at: [Swing; 3],
    turn: [Swing; 4],
    goal: Goal,
}

/// A trail from the frame it was begun at, with these settings.
#[derive(Default)]
struct Run {
    first: i64,
    settings: [u64; 2],
    frames: Vec<Trail>,
}

/// A place, and a turn as a quaternion.
type Goal = ([f64; 3], [f64; 4]);

/// A trail begins at a whole number of these, so the frames after it share it.
const BLOCK: i64 = 32;

impl<'a> Places<'a> {
    pub fn new(scene: &'a Scene, moment: Moment) -> Places<'a> {
        Places {
            scene,
            moment,
            stands: HashMap::new(),
            objects: HashMap::new(),
            free: HashSet::new(),
            trails: HashMap::new(),
            ready: HashMap::new(),
            goals: HashMap::new(),
            paths: HashMap::new(),
        }
    }

    /// Goes on with another frame. What is known of the others stays, for what trails behind needs them.
    pub fn go_to(&mut self, frame: f64) {
        self.moment.time.frame = frame;
    }

    /// An object with every setting as it is now.
    pub fn object(&mut self, id: &str) -> Option<Cow<'a, Object>> {
        let (id, _) = self.scene.objects().full(id)?;
        Some(self.object_at(self.moment.time.frame, id))
    }

    /// Where an object's origin stands in the world, and how its axes are turned and sized.
    pub fn frame(&mut self, id: &str) -> Option<Matrix> {
        Some(self.stand(id)?.frame)
    }

    /// The same for what goes along with it: taken on by the nodes that move its shape.
    pub fn leads(&mut self, id: &str) -> Option<Matrix> {
        Some(self.stand(id)?.leads)
    }

    /// What to keep of the target of a Child Of, so that it changes nothing now.
    pub fn inverse(&mut self, c: &Constraint) -> Option<Matrix> {
        let there = self.leads(c.target()?)?;
        crate::constraints::child_of(c, &there).back()
    }

    /// From the space of an object's shape to the world, in meters.
    pub fn world(&mut self, id: &str) -> Option<Matrix> {
        Some(self.world_and_origin(id)?.0)
    }

    /// The same, and where its origin stands.
    pub fn world_and_origin(&mut self, id: &str) -> Option<(Matrix, V3)> {
        let frame = self.stand(id)?.frame;
        Some((frame.of(&self.object(id)?.transform().from_shape()), frame.at))
    }

    /// What stands before an object's own place: its parent, and what was kept when it got it.
    pub fn held(&mut self, id: &str) -> Matrix {
        self.stand(id).map_or(Matrix::NONE, |s| s.held)
    }

    /// Who an object hangs on at this moment.
    pub fn parent(&self, object: &Object) -> Option<Name> {
        stage(object, self.moment.time.frame).parent().cloned()
    }

    /// The same with its constraints: what moves it from its own place to where it is seen.
    pub fn carried(&mut self, id: &str) -> Matrix {
        self.stand(id).map_or(Matrix::NONE, |s| s.carried)
    }

    /// The numbers of its own place that say nothing at this moment, because a constraint puts something else in their stead: each
    /// with the place of that constraint in its list.
    pub fn overruled(&mut self, id: &str) -> Vec<(String, usize)> {
        let Some((id, bare)) = self.scene.objects().full(id) else {
            return vec![];
        };
        if bare.constraints().all(|c| c.muted()) || self.stand(id).is_none() {
            return vec![];
        }
        let now = self.moment.time.frame;
        let object = self.object_at(now, id).into_owned();
        let held = self.held_at(now, id, &object);
        let mut frame = |object: &Object, many: usize| {
            let own = object.transform().frame();
            self.constrained(now, id, object, held, &own, many).of(&own)
        };
        let many = object.constraints().count();
        let usual: Vec<Matrix> = (0..=many).map(|n| frame(&object, n)).collect();
        let turn = match object.transform().rotation {
            Rotation::Quaternion(_) => "rotation_quaternion",
            Rotation::AxisAngle(..) => "rotation_axis_angle",
            Rotation::Euler(..) => "rotation",
        };
        let mut all = vec![];
        for (setting, by) in [("location", 0.01), (turn, 0.01), ("scale", 0.01)] {
            let value = object
                .setting(setting)
                .and_then(Value::list)
                .unwrap_or_default()
                .to_vec();
            for i in 0..value.len() {
                // one that is at a limit has a say in the other direction
                let others = [by, -by].map(|by| {
                    let mut value = value.clone();
                    value[i] = (value[i].number().unwrap_or_default() + by).into();
                    let mut other = object.clone();
                    other.set(setting, Value::List(value.into()));
                    other
                });
                let mut silent = |n: usize| others.iter().all(|other| frame(other, n).same(&usual[n], 1.0));
                if silent(many) {
                    let by = (1..=many).rev().find(|n| !silent(n - 1));
                    all.extend(by.map(|n| (format!("{setting}.{}", crate::PARTS[i]), n - 1)));
                }
            }
        }
        all
    }

    fn stand(&mut self, id: &str) -> Option<Stand> {
        let (id, object) = self.scene.objects().full(id)?;
        let now = self.moment.time.frame;
        // what others go by needs more, and is worked out when they are
        if !object.goes_by_others() {
            // most of a scene: quicker without writing it down
            let held = kept(object);
            let frame = held.of(&self.object_at(now, id).transform().frame());
            return Some(Stand {
                held,
                carried: held,
                frame,
                leads: frame,
            });
        }
        let key = (now.to_bits(), &**id);
        // with a list of its own, for lines of objects can be longer than calls can be deep
        let mut todo = vec![(now, &**id)];
        while let Some((at, one)) = todo.last().copied() {
            if self.stands.contains_key(&(at.to_bits(), one)) {
                todo.pop();
                continue;
            }
            let before = todo.len();
            self.missing(at, one, &mut todo);
            if todo.len() == before {
                let stand = self.work(at, one);
                self.stands.insert((at.to_bits(), one), stand);
                todo.pop();
            }
        }
        self.stands.get(&key).copied()
    }

    fn object_at(&mut self, at: f64, id: &'a str) -> Cow<'a, Object> {
        if let Some(known) = self.objects.get(&(at.to_bits(), id)) {
            return Cow::Owned(known.clone());
        }
        static NONE: std::sync::LazyLock<Object> = std::sync::LazyLock::new(Object::default);
        let object = self.scene.objects().get(id).map_or(&*NONE, |o| &**o);
        let now = (self.moment.object)(self.scene, id, object, self.moment.time.at(at));
        if let Cow::Owned(now) = &now {
            self.objects.insert((at.to_bits(), id), now.clone());
        }
        now
    }

    /// The object another one goes by, when that is one and closes no circle.
    fn by(&mut self, one: &'a str, other: &str) -> Option<&'a str> {
        let (other, _) = self.scene.objects().full(other)?;
        (self.is_free(one) || self.scene.leads(other, one).is_none()).then_some(&**other)
    }

    fn is_free(&mut self, one: &'a str) -> bool {
        let scene = self.scene;
        let by = |name: &str| -> Vec<&'a str> {
            let object = scene.objects().get(name);
            object.map_or(vec![], |o| scene.goes_by(o).into_iter().map(|n| &**n).collect())
        };
        if self.free.contains(one) {
            return true;
        }
        let mut path = vec![(one, by(one))];
        let mut on_path = HashSet::from([one]);
        while let Some((here, left)) = path.last_mut() {
            match left.pop() {
                Some(next) if on_path.contains(next) => return false,
                Some(next) if self.free.contains(next) => {}
                Some(next) => {
                    on_path.insert(next);
                    path.push((next, by(next)));
                }
                None => {
                    on_path.remove(here);
                    self.free.insert(here);
                    path.pop();
                }
            }
        }
        true
    }

    /// What has to be known before an object can be placed at a frame.
    fn missing(&mut self, at: f64, one: &'a str, todo: &mut Vec<(f64, &'a str)>) {
        let object = self.object_at(at, one);
        let rules: Vec<Constraint> = object.constraints().filter(|c| !c.muted()).collect();
        let targets: Vec<&'a str> = rules.iter().filter_map(|c| self.by(one, c.target()?)).collect();
        let last = (at + 1e-9).floor() as i64;
        let first = self.trails_from(at, one, &object);
        let Ready { stays, frames: ready } = self.ready.get(one).copied().unwrap_or_default();
        // the trails of nearby frames have nearly all in common
        let is_ready = |f: &i64| ready.is_some_and(|(from, to)| from <= *f && *f <= to);
        let before = first.into_iter().flat_map(|first| first..=last);
        let before = before.filter(|f| !is_ready(f)).map(|f| f as f64).filter(|f| *f != at);
        let many = todo.len();
        for at in std::iter::once(at).chain(before) {
            let stage = stage(&object, at);
            let parent = stage.parent().filter(|_| !on_a_part(&stage));
            let parent = parent.and_then(|p| self.by(one, p));
            for other in parent.into_iter().chain(targets.iter().copied()) {
                if !self.stands.contains_key(&(at.to_bits(), other)) {
                    todo.push((at, other));
                }
            }
        }
        if let Some(first) = first.filter(|_| stays && todo.len() == many) {
            let joined = ready.filter(|(from, to)| first <= to + 1 && *from <= last + 1);
            let (from, to) = joined.unwrap_or((first, last));
            let frames = Some((from.min(first), to.max(last)));
            self.ready.insert(one, Ready { stays, frames });
        }
    }

    /// The first whole frame that counts for where an object is at a frame, when something of it trails. A rule that trails goes by
    /// where those before it had put the object at each frame of its trail, and those of them that trail count from farther back.
    fn trails_from(&mut self, at: f64, one: &'a str, object: &Object) -> Option<i64> {
        let first = |all: &Self, c: &Constraint, at: f64| (!c.muted() && c.trails()).then(|| all.trail_from(c, at).0);
        let rules: Vec<Constraint> = object.constraints().collect();
        let last = (at + 1e-9).floor() as i64;
        if !rules.iter().any(Constraint::can_trail) {
            return None;
        }
        let scene = self.scene;
        let ready = self.ready.entry(one).or_insert_with(|| {
            let object = scene.objects().get(one);
            Ready {
                stays: object.is_some_and(|o| !scene.drives_constraints(o)),
                frames: None,
            }
        });
        let stays = ready.stays;
        let mut then: HashMap<i64, Vec<Constraint>> = HashMap::new();
        let mut from: Option<i64> = None;
        for (i, rule) in rules.iter().enumerate().rev().filter(|(_, c)| c.can_trail()) {
            let mut earliest = first(self, rule, at);
            // the earlier the frame, the farther back, unless its settings have keys
            let frames = from.map(|from| from..=if stays { from } else { last });
            for frame in frames.into_iter().flatten() {
                let rules = then
                    .entry(frame)
                    .or_insert_with(|| self.object_at(frame as f64, one).constraints().collect());
                let earlier = rules.get(i).and_then(|c| first(self, c, frame as f64));
                earliest = earliest.into_iter().chain(earlier).min();
            }
            from = from.into_iter().chain(earliest).min();
        }
        from
    }

    fn work(&mut self, at: f64, one: &'a str) -> Stand {
        let object = self.object_at(at, one);
        let held = self.held_at(at, one, &object);
        let own = object.transform().frame();
        let carried = self.constrained(at, one, &object, held, &own, usize::MAX);
        let frame = carried.of(&own);
        let off = object
            .node()
            .and_then(|n| carried_off(self.scene, n, &self.moment, self.moment.time.at(at)));
        let leads = off.and_then(|off| {
            let shape = object.transform().from_shape();
            Some(frame.of(&shape).of(&off).of(&shape.back()?))
        });
        Stand {
            held,
            carried,
            frame,
            leads: leads.unwrap_or(frame),
        }
    }

    /// By its parent at a frame.
    fn held_at(&mut self, at: f64, one: &'a str, object: &Object) -> Matrix {
        let stage = stage(object, at);
        let Some(parent) = stage.parent() else {
            return kept(&stage);
        };
        if on_a_part(&stage) {
            return Matrix::NONE;
        }
        match self.by(one, parent) {
            Some(parent) => held(&self.led_by(at, parent, &stage), &stage),
            None if self.scene.objects().get(parent).is_some() => kept(&stage),
            None => held_by_none(&stage),
        }
    }

    /// What a parent is for one of its children: where its origin stands and what moves its shape, or a part of that shape.
    fn led_by(&mut self, at: f64, parent: &'a str, child: &Object) -> Matrix {
        let stand = self.stands[&(at.to_bits(), parent)];
        let Some(part) = child.followed_part() else {
            return stand.leads;
        };
        let object = self.object_at(at, parent);
        let last = part.get("frame").and_then(Matrix::read).unwrap_or(Matrix::NONE);
        let moves = part.get("moves") == Some(&Value::Bool(true));
        let node = object.node().filter(|_| moves);
        let now = node.and_then(|node| {
            let part = Value::Map(part.clone());
            (self.moment.part)(self.scene, node, &part, self.moment.time.at(at))
        });
        let shape = stand.frame.of(&object.transform().from_shape());
        shape.of(&now.unwrap_or(last))
    }

    /// The same for a child that is not in the scene like this yet.
    pub fn leads_child(&mut self, child: &Object) -> Option<Matrix> {
        let (parent, _) = self.scene.objects().full(child.parent()?)?;
        let at = self.moment.time.frame;
        let stand = self.stand(parent)?;
        self.stands.insert((at.to_bits(), &**parent), stand);
        Some(self.led_by(at, parent, child))
    }

    /// What `held` becomes by the first so many constraints.
    fn constrained(
        &mut self,
        at: f64,
        one: &'a str,
        object: &Object,
        held: Matrix,
        own: &Matrix,
        many: usize,
    ) -> Matrix {
        let mut now = held;
        for (i, c) in object.constraints().enumerate().take(many.min(crate::MOST_CONSTRAINTS)) {
            if c.muted() {
                continue;
            }
            let there = c.target().and_then(|t| self.by(one, t));
            let stands = now.of(own);
            let change = if c.trails() {
                self.trailed(at, one, i, &c, &stands)
            } else {
                let path = there.filter(|_| c.curve()).and_then(|t| self.path(at, t));
                let there = there.map(|t| {
                    let there = self.stands[&(at.to_bits(), t)];
                    There {
                        frame: there.leads,
                        held: there.held,
                        path: path.as_deref(),
                    }
                });
                ruled(&c, &stands, &now, &held, there, at)
            };
            if let Some(change) = change {
                now = change.of(&now);
            }
        }
        now
    }

    /// The curve an object shows, in the world.
    fn path(&mut self, at: f64, one: &'a str) -> Option<Arc<CurvePath>> {
        let key = (at.to_bits(), one);
        if !self.paths.contains_key(&key) {
            let object = self.object_at(at, one);
            let path = object
                .node()
                .and_then(|node| curve_in(self.scene, node, &self.moment, self.moment.time.at(at)));
            let world = self.stands[&key].frame.of(&object.transform().from_shape());
            self.paths
                .insert(key, path.and_then(|p| p.placed(&world)).map(Arc::new));
        }
        self.paths[&key].clone()
    }

    // Lag and Spring go from whole frame to whole frame, from the start of the scene or from so long ago that it is forgotten. So a
    // frame is the same whether one played to it or jumped there.

    /// The first and the last whole frame that count for where something is at a frame.
    fn trail_from(&self, c: &Constraint, at: f64) -> (i64, i64) {
        let start = self.scene.frames()[0].min(0.0).floor() as i64;
        let last = (at + 1e-9).floor() as i64;
        let long_ago = (last as f64 - Spring::read(&c.0).memory()).floor() as i64;
        (long_ago.div_euclid(BLOCK).saturating_mul(BLOCK).max(start), last)
    }

    fn trailed(&mut self, at: f64, one: &'a str, i: usize, c: &Constraint, now: &Matrix) -> Option<Matrix> {
        let spring = Spring::read(&c.0);
        let (first, last) = self.trail_from(c, at);
        if at <= first as f64 {
            return None; // it begins where it is
        }
        let mut run = self.trails.remove(&(one, i)).unwrap_or_default();
        if (run.first, run.settings) != (first, spring.key()) {
            (run.first, run.settings) = (first, spring.key());
            run.frames.clear();
        }
        let step = spring.step(1.0);
        let mut goals = self.goals.remove(&(one, i)).unwrap_or_default();
        for frame in first + run.frames.len() as i64..=last {
            let goal = *goals.entry(frame).or_insert_with(|| match frame as f64 {
                frame if frame == at => goal(now),
                frame => goal(&self.before(frame, one, i)),
            });
            let next = match run.frames.last() {
                Some(before) => before.on(spring, goal, 1.0, step),
                None => Trail::begin(goal),
            };
            run.frames.push(next);
        }
        self.goals.insert((one, i), goals);
        let mut trail = run.frames[(last - first) as usize];
        self.trails.insert((one, i), run);
        let left = at - last as f64;
        if left > 1e-9 {
            trail = trail.on(spring, goal(now), left, spring.step(left));
        }
        let (place, turn, _) = split(now);
        let [x, y, z, w] = trail.turn.map(|s| s[0]);
        let turned = c.on("turn") && [x, y, z, w].iter().any(|x| x.abs() > 1e-9);
        let turn = match turned {
            true => after(&Rotation::Quaternion([w, x, y, z]).turn(), &flipped(&turn)),
            false => STILL,
        };
        let to = if c.on("place") { trail.at.map(|s| s[0]) } else { place };
        let influence = c.number("influence").clamp(0.0, 1.0);
        Some(crate::constraints::Change { to, turn, size: 1.0 }.matrix(place, influence))
    }

    /// Where an object is before one of its constraints.
    fn before(&mut self, at: f64, one: &'a str, i: usize) -> Matrix {
        let object = self.object_at(at, one);
        let held = self.held_at(at, one, &object);
        let own = object.transform().frame();
        self.constrained(at, one, &object, held, &own, i).of(&own)
    }
}

fn goal(stands: &Matrix) -> Goal {
    let (at, turn, _) = split(stands);
    let [w, x, y, z] = quaternion(&turn);
    (at, [x, y, z, w])
}

impl Trail {
    fn begin((at, turn): Goal) -> Trail {
        Trail {
            at: at.map(|x| [x, 0.0]),
            turn: turn.map(|x| [x, 0.0]),
            goal: (at, turn),
        }
    }

    fn on(&self, spring: Spring, goal: Goal, h: f64, step: [f64; 4]) -> Trail {
        let mut next = Trail::begin(goal);
        let same: f64 = next.goal.1.iter().zip(self.goal.1).map(|(a, b)| a * b).sum();
        if same < 0.0 {
            next.goal.1 = next.goal.1.map(|x| -x); // the same turn, by the shorter way
        }
        let ((at, turn), (at0, turn0)) = (next.goal, self.goal);
        next.at = std::array::from_fn(|i| spring.on(self.at[i], [at0[i], at[i]], h, step));
        next.turn = std::array::from_fn(|i| spring.on(self.turn[i], [turn0[i], turn[i]], h, step));
        next
    }
}
