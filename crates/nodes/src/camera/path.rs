// SPDX-License-Identifier: GPL-3.0-or-later
//! From the nodes of a camera to its path: where it is and what it sees at every frame. A path is made of nothing but the settings of
//! those nodes at each frame, the shape of the picture and where the objects are, so it comes out the same whichever frame is asked for.

use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::vector::{Vector, cross, dot, less, long, plus, times};
use orrastra_scene::{Map, Matrix, Name, NodeKind, STILL, Value, stretch_of};

use super::optics::{Lens, parts};
use super::rigs::{self, Axes, Jolt, Operator, Thump, about_z, eased, from_own, sprung, unit};

/// The first frame of a path: the blur of frame 0 looks one frame back.
pub const FIRST: i64 = -1;
/// So many frames are worked out at a time, or twice, four times, … as many.
const BLOCK: usize = 48;
/// More than an hour. A camera stands still after that.
const LONGEST: usize = 100_000;
/// From the bottom to the top of the picture of 50 mm on full frame, in degrees: what the recorded shakes look right at.
const NATURAL: f64 = 26.99;
const GRAVITY: f64 = 9.81;

/// How many frames of a path to work out when somebody wants to see this one.
pub fn long_enough(frame: f64) -> usize {
    let needs = (frame - FIRST as f64).clamp(0.0, LONGEST as f64) as usize + 3;
    let mut many = BLOCK;
    while many < needs {
        many *= 2;
    }
    many.min(LONGEST)
}

/// One node in the wires of a camera, with the settings it has at a frame.
#[derive(Clone)]
pub struct Stage {
    pub kind: &'static NodeKind,
    /// In the order of the type's. What is wired in is among them already.
    pub settings: Vec<Value>,
    /// The curve that a dolly runs on.
    pub track: Option<Arc<[Vector]>>,
}

impl Stage {
    fn get(&self, id: &str) -> &Value {
        setting_of(self.kind, &self.settings, id)
    }

    pub(super) fn number(&self, id: &str) -> f64 {
        self.get(id).number().unwrap_or_default()
    }

    fn vector(&self, id: &str) -> Vector {
        self.get(id).numbers().unwrap_or_default()
    }

    pub(super) fn word(&self, id: &str) -> &str {
        self.get(id).text().unwrap_or_default().trim()
    }

    pub(super) fn on(&self, id: &str) -> bool {
        *self.get(id) == Value::Bool(true)
    }

    /// Each of its settings by name.
    pub(super) fn all(&self) -> impl Iterator<Item = (&Name, &Value)> {
        self.kind.settings.iter().map(|s| &s.id).zip(&self.settings)
    }
}

fn setting_of<'a>(kind: &NodeKind, settings: &'a [Value], id: &str) -> &'a Value {
    let i = kind.settings.iter().position(|s| *s.id == *id);
    &settings[i.expect("a setting of this type")]
}

/// The objects that a node with these settings goes by.
pub(super) fn follows<'a>(kind: &'static NodeKind, settings: &'a [Value]) -> impl Iterator<Item = &'a str> {
    let word = move |id: &str| setting_of(kind, settings, id).text().unwrap_or_default().trim();
    let all: &[&str] = match &*kind.id {
        "camera_focus" => &["object", "to_object"],
        "camera_operator" | "camera_rig" => &["follow"],
        _ => &[],
    };
    let read = move |id: &&str| match *id {
        "object" => word("on") == "object",
        "to_object" => *setting_of(kind, settings, "pull") == Value::Bool(true) && word("to_on") == "object",
        _ => true,
    };
    let names = all.iter().copied().filter(read).map(word);
    names.filter(|name| !name.is_empty())
}

/// The nodes of a camera from its body on, at one frame.
pub type Chain = Arc<[Stage]>;

/// Where a camera is at a moment, and what it sees.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub eye: Vector,
    pub target: Vector,
    pub up: Vector,
    /// From the bottom of the picture to its top, in degrees.
    pub angle: f64,
    pub lens: Lens,
    /// The size of its picture, when that is its own.
    pub size: Option<[u32; 2]>,
}

/// A camera over a whole shot.
#[derive(Debug, PartialEq)]
pub struct Path {
    all: Vec<Frame>,
    /// One for each frame, or a single one that never changes.
    lenses: Vec<Lens>,
    pub size: Option<[u32; 2]>,
    /// What could not be done, for the person.
    pub notes: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct Frame {
    eye: Vector,
    axes: Axes,
    /// To what it looks at.
    far: f64,
    angle: f64,
}

impl Path {
    /// The last frame it is known at.
    pub fn end(&self) -> f64 {
        // what the last frame does hangs on the one after it
        (FIRST + self.all.len() as i64 - 2) as f64
    }

    /// Between two frames it goes evenly from one to the other.
    pub fn at(&self, frame: f64) -> Shot {
        let last = self.all.len() - 1;
        let at = (frame - FIRST as f64).clamp(0.0, last as f64);
        let (i, t) = (at as usize, at.fract());
        let j = (i + 1).min(last);
        let (now, next) = (&self.all[i], &self.all[j]);
        let lens = |i: usize| &self.lenses[i.min(self.lenses.len() - 1)];
        let mixed = |a: f64, b: f64| (1.0 - t) * a + t * b;
        let (mut eye, [_, mut up, mut back]) = (now.eye, now.axes);
        let (mut far, mut angle, mut seen) = (now.far, now.angle, lens(i).clone());
        if t > 1e-9 {
            let between = |a: Vector, b: Vector| std::array::from_fn(|k| mixed(a[k], b[k]));
            eye = between(eye, next.eye);
            back = unit(between(back, next.axes[2]));
            let right = unit(cross(between(up, next.axes[1]), back));
            up = cross(back, right);
            (far, angle) = (mixed(far, next.far), mixed(angle, next.angle));
            if self.lenses.len() > 1 {
                seen = seen.between(lens(j), t);
            }
        }
        Shot {
            eye,
            target: plus(eye, back, -far),
            up,
            angle: angle.clamp(1.0, 170.0),
            lens: seen,
            size: self.size,
        }
    }
}

impl Shot {
    /// Taken along by what the camera hangs on: moved and turned, never stretched.
    pub fn carried(&self, by: &Matrix) -> Shot {
        let turn = Matrix {
            turn: stretch_of(&by.turn).map_or(STILL, |(turn, ..)| turn),
            at: [0.0; 3],
        };
        let ahead = less(self.target, self.eye);
        let eye = by.point(self.eye);
        Shot {
            eye,
            target: plus(eye, turn.way(ahead), 1.0),
            up: turn.way(self.up),
            ..self.clone()
        }
    }

    /// From its own axes to where it is seen from: X to its right, Y up, and it looks along -Z.
    pub fn frame(&self) -> Matrix {
        let back = unit(less(self.eye, self.target));
        let right = unit(cross(self.up, back));
        Matrix {
            turn: std::array::from_fn(|k| [right[k], self.up[k], back[k]]),
            at: self.eye,
        }
    }

    /// As the render settings write a camera down.
    pub fn written(&self) -> Map {
        let mut all: Map = [
            ("eye".into(), self.eye.into()),
            ("target".into(), self.target.into()),
            ("up".into(), self.up.into()),
            ("fov".into(), self.angle.into()),
        ]
        .into_iter()
        .collect();
        if !self.lens.all().is_empty() {
            all.set("lens", Value::Map(self.lens.all().clone()));
        }
        if let Some(size) = self.size {
            all.set("size", Value::List(size.map(|x| i64::from(x).into()).into()));
        }
        all
    }
}

/// What a path is made from besides the camera's own nodes.
pub struct Set<'a> {
    /// From frame [`FIRST`] on.
    pub many: usize,
    /// The picture's width over its height as seen.
    pub aspect: f64,
    pub fps: f64,
    /// Where an object is at each of the frames. None when there is none of this name.
    pub places: &'a dyn Fn(&str) -> Option<Arc<[Vector]>>,
}

/// Works out a path. `chains` holds the camera's nodes at each frame, or once when nothing in them moves.
pub fn path(chains: &[Chain], set: &Set) -> Result<Path> {
    let many = set.many;
    let mut taking = Taking {
        set,
        chains,
        eye: vec![[0.0; 3]; many],
        target: vec![[0.0; 3]; many],
        roll: vec![0.0; many],
        by_angles: false,
        zoom: vec![1.0; many],
        jolt: vec![[0.0; 6]; many],
        notes: vec![],
        focus: None,
        racks: vec![],
        lenses: chains.iter().map(|c| Lens::of(c.iter().flat_map(Stage::all))).collect(),
    };
    // a move that zooms counts for the operator wherever it stands
    for (i, stage) in chains[0].iter().enumerate() {
        if &*stage.kind.id == "camera_move" && matches!(stage.word("move"), "zoom" | "dolly zoom") {
            let (by, share) = (taking.numbers(i, "amount"), taking.share(i, None));
            let zoom = taking.zoom.iter_mut().zip(by.iter().zip(&share));
            zoom.for_each(|(zoom, (by, share))| *zoom *= by.powf(*share));
        }
    }
    for (i, stage) in chains[0].iter().enumerate() {
        match &*stage.kind.id {
            "camera_body" => taking.body(i, stage),
            "camera_focus" => taking.focus = Some(i),
            "camera_impact" => taking.impact(i, stage)?,
            "camera_move" => taking.moved(i, stage),
            "camera_operator" => taking.operator(i, stage),
            "camera_rig" => taking.rig(i, stage),
            "camera_shake" => taking.shake(i, stage),
            _ => {} // only says what the lens is
        }
    }
    Ok(taking.done())
}

/// A shot on its way through the nodes: where the camera is, what it looks at, and what is put on top.
struct Taking<'a> {
    set: &'a Set<'a>,
    chains: &'a [Chain],
    eye: Vec<Vector>,
    target: Vec<Vector>,
    roll: Vec<f64>,
    /// It is turned by angles, so what it looks at goes along with it.
    by_angles: bool,
    /// The lens is so many times as long.
    zoom: Vec<f64>,
    jolt: Vec<Jolt>,
    notes: Vec<String>,
    /// The node that says what is sharp.
    focus: Option<usize>,
    /// Distances the focus goes over to, and how far it is there.
    racks: Vec<(Vec<f64>, Vec<f64>)>,
    lenses: Vec<Lens>,
}

/// How heavy a rig is, in the seconds it takes to catch up.
fn weight_of(rig: &str) -> f64 {
    match rig {
        "crane" => 0.9,
        "dolly" => 0.4,
        "drone" => 1.2,
        "steadicam" => 0.7,
        _ => 0.0, // a tripod, or bolted to a car
    }
}

impl Taking<'_> {
    fn each<T>(&self, one: impl FnMut(usize) -> T) -> Vec<T> {
        (0..self.set.many).map(one).collect()
    }

    /// A setting of a node over the shot.
    fn over<T>(&self, stage: usize, read: impl Fn(&Stage) -> T) -> Vec<T> {
        self.each(|i| read(&self.chains[i.min(self.chains.len() - 1)][stage]))
    }

    fn numbers(&self, stage: usize, id: &str) -> Vec<f64> {
        self.over(stage, |s| s.number(id))
    }

    fn vectors(&self, stage: usize, id: &str) -> Vec<Vector> {
        self.over(stage, |s| s.vector(id))
    }

    /// How far a move is on its way, from 0 to 1.
    fn share(&self, stage: usize, how: Option<&str>) -> Vec<f64> {
        let (start, takes) = (self.numbers(stage, "start"), self.numbers(stage, "length"));
        let how = how.unwrap_or(self.chains[0][stage].word("ease"));
        self.each(|i| {
            let past = (i as i64 + FIRST) as f64 - start[i];
            let share = if takes[i] > 0.0 {
                past / takes[i].max(1e-9)
            } else {
                f64::from(past >= 0.0)
            };
            eased(share, how)
        })
    }

    /// What it sees from the bottom to the top, in radians.
    fn angles(&self, focus: Option<&[f64]>) -> Vec<f64> {
        let lens = |i: usize| &self.lenses[i.min(self.lenses.len() - 1)];
        let still = self.lenses.len() == 1 && (focus.is_none() || lens(0).number("breathing") == 0.0);
        let first = lens(0).angle(self.set.aspect, focus.map(|f| f[0]));
        self.each(|i| {
            let angle = if still {
                first
            } else {
                lens(i).angle(self.set.aspect, focus.map(|f| f[i]))
            };
            2.0 * ((0.5 * angle.to_radians()).tan() / self.zoom[i]).atan()
        })
    }

    fn places(&mut self, name: &str) -> Option<Arc<[Vector]>> {
        if name.is_empty() {
            return None;
        }
        let found = (self.set.places)(name);
        if found.is_none() {
            let note = format!("There is no object {name} for the camera to follow");
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
        found
    }

    fn body(&mut self, i: usize, stage: &Stage) {
        (self.eye, self.target) = (self.vectors(i, "position"), self.vectors(i, "target"));
        self.roll = self.numbers(i, "roll").iter().map(|r| r.to_radians()).collect();
        if stage.word("aim") == "by angles" {
            for (k, angles) in self.vectors(i, "angles").into_iter().enumerate() {
                let [pan, tilt, roll] = angles.map(f64::to_radians);
                let most = std::f64::consts::FRAC_PI_2 - 1e-4;
                let tilt = tilt.clamp(-most, most);
                let way = [-pan.sin() * tilt.cos(), pan.cos() * tilt.cos(), tilt.sin()];
                self.target[k] = plus(self.eye[k], way, 5.0);
                self.roll[k] += roll;
            }
            self.by_angles = true;
        }
        for (target, eye) in self.target.iter_mut().zip(&self.eye) {
            if long(less(*target, *eye)) < 1e-6 {
                *target = plus(*eye, [0.0, 1.0, 0.0], 1.0);
            }
        }
    }

    fn moved(&mut self, i: usize, stage: &Stage) {
        let kind = stage.word("move");
        let by = self.numbers(i, "amount");
        let mut share = self.share(i, (kind == "whip pan").then_some("smooth"));
        if kind == "whip pan" {
            share.iter_mut().for_each(|x| *x = eased(*x, "smooth"));
        }
        if kind == "rack focus" {
            self.racks.push((by, share));
            return;
        }
        let axes = rigs::looking(&self.eye, &self.target, &vec![0.0; by.len()]);
        for k in 0..by.len() {
            let x = by[k] * share[k];
            let (eye, target) = (self.eye[k], self.target[k]);
            let to = less(target, eye);
            let far = long(to);
            let slide = |way: Vector| (plus(eye, way, x), plus(target, way, x));
            (self.eye[k], self.target[k]) = match kind {
                "push in" => {
                    let ahead = times(to, 1.0 / far);
                    let eye = plus(eye, ahead, x);
                    // it never passes what it looks at
                    let far = if self.by_angles { far } else { (far - x).max(0.5) };
                    (eye, plus(eye, ahead, far))
                }
                "truck" => slide(axes[k][0]),
                "pedestal" => slide([0.0, 0.0, 1.0]),
                "pan" | "whip pan" => (eye, plus(eye, about_z(to, -x.to_radians()), 1.0)),
                "tilt" => {
                    let flat = to[0].hypot(to[1]);
                    let up = (to[2].atan2(flat) + x.to_radians()).clamp(-1.57, 1.57);
                    let way = [to[0], to[1]].map(|c| c / flat.max(1e-9) * up.cos());
                    (eye, plus(eye, [way[0], way[1], up.sin()], far))
                }
                "roll" => {
                    self.roll[k] += x.to_radians();
                    (eye, target)
                }
                "orbit" => (plus(target, about_z(times(to, -1.0), x.to_radians()), 1.0), target),
                "rise and look down" => (plus(eye, [0.0, 0.0, 1.0], x), target),
                // the lens grows and the camera backs off by as much: what it looks at keeps its size
                "dolly zoom" => (plus(target, to, -by[k].powf(share[k])), target),
                _ => (eye, target),
            };
        }
    }

    fn rig(&mut self, i: usize, stage: &Stage) {
        let (kind, many) = (stage.word("rig"), self.set.many);
        let (mut eye, mut target) = (self.eye.clone(), self.target.clone());
        let turns = stage.on("turn");
        let seen = self.places(stage.word("follow"));
        if let Some(seen) = &seen {
            let turned = if turns { self.heading(seen) } else { vec![0.0; many] };
            for k in 0..many {
                let along = |v: Vector| plus(seen[k], about_z(less(v, seen[0]), turned[k]), 1.0);
                (eye[k], target[k]) = (along(eye[k]), along(target[k]));
            }
        }
        let mut ways = None;
        if let (Some(track), "dolly") = (&stage.track, kind) {
            let all = self.numbers(i, "along").into_iter().map(|at| along(track, at));
            let (at, way): (Vec<_>, Vec<_>) = all.unzip();
            (eye, ways) = (at, Some(way));
        } else if kind == "crane" {
            let (arm, swing, lift) = (
                self.numbers(i, "arm"),
                self.numbers(i, "swing"),
                self.numbers(i, "lift"),
            );
            for k in 0..many {
                let (swing, lift) = (swing[k].to_radians(), lift[k].to_radians());
                let way = [swing.sin() * lift.cos(), swing.cos() * lift.cos(), lift.sin()];
                eye[k] = plus(eye[k], way, arm[k]);
            }
        }
        for (eye, by) in eye.iter_mut().zip(self.vectors(i, "offset")) {
            *eye = plus(*eye, by, 1.0);
        }
        if let Some(ways) = ways.filter(|_| stage.on("look_ahead")) {
            target = self.each(|k| plus(eye[k], ways[k], 5.0));
        } else if self.by_angles && !(seen.is_some() && turns) {
            // it goes where the camera goes, without turning
            target = self.each(|k| plus(eye[k], less(self.target[k], self.eye[k]), 1.0));
        }
        let weight = if stage.on("own_weight") {
            vec![weight_of(kind); many]
        } else {
            self.numbers(i, "weight")
        };
        if weight.iter().any(|w| *w > 0.0) {
            let want = eye;
            eye = sprung(&want, &weight, &self.numbers(i, "damping"), self.set.fps);
            if self.by_angles {
                target = self.each(|k| plus(target[k], less(eye[k], want[k]), 1.0));
            }
        }
        if kind == "drone" {
            let bank = self.numbers(i, "bank");
            for (roll, lean) in self
                .roll
                .iter_mut()
                .zip(lean(&eye, &target, self.set.fps).iter().zip(bank))
            {
                *roll -= lean.1 * lean.0;
            }
        }
        if stage.on("limit") {
            let (low, high) = (self.vectors(i, "low"), self.vectors(i, "high"));
            for (k, eye) in eye.iter_mut().enumerate() {
                *eye = std::array::from_fn(|a| eye[a].max(low[k][a].min(high[k][a])).min(low[k][a].max(high[k][a])));
            }
        }
        (self.eye, self.target) = (eye, target);
    }

    /// How far the way something goes has turned since the start, in radians about Z. What stands still keeps its heading.
    fn heading(&self, seen: &[Vector]) -> Vec<f64> {
        let step = |i: usize| match i {
            0 => [0.0; 3],
            _ => less(seen[i], seen[i - 1]),
        };
        let goes = |i: &usize| step(*i)[0].hypot(step(*i)[1]) * self.set.fps > 0.05;
        let Some(first) = (0..seen.len()).find(goes) else {
            return vec![0.0; seen.len()];
        };
        let heading = |i: usize| step(i)[1].atan2(step(i)[0]);
        let mut last = heading(first);
        let all = self.each(|i| {
            if goes(&i) {
                last = heading(i);
            }
            last
        });
        let all = rigs::unwrapped(all.into_iter());
        let goal: Vec<[f64; 1]> = all.iter().map(|a| [a - all[0]]).collect();
        let many = goal.len();
        let turned = sprung(&goal, &vec![0.3; many], &vec![1.0; many], self.set.fps);
        turned.into_iter().map(|[a]| a).collect()
    }

    fn operator(&mut self, i: usize, stage: &Stage) {
        let seen = self.places(stage.word("follow"));
        let seen = seen.map_or_else(|| self.vectors(i, "point"), |seen| seen.to_vec());
        let height = self.numbers(i, "height");
        let seen = self.each(|k| plus(seen[k], [0.0, 0.0, 1.0], height[k]));
        let operator = Operator {
            delay: self.numbers(i, "delay"),
            speed: self.numbers(i, "speed"),
            overshoot: self.numbers(i, "overshoot"),
            at: self.over(i, |s| [s.number("at_x"), s.number("at_y")]),
            dead: self.numbers(i, "dead"),
            lead: self.numbers(i, "lead"),
            amount: self.numbers(i, "amount"),
        };
        let angles = self.angles(None);
        self.target = operator.follow(&self.eye, &self.target, &seen, &angles, self.set.aspect, self.set.fps);
    }

    fn shake(&mut self, i: usize, stage: &Stage) {
        let (speed, strength) = (self.numbers(i, "speed"), self.numbers(i, "strength"));
        let (moves, turns) = (self.numbers(i, "move"), self.numbers(i, "turn"));
        let scale = self.numbers(i, "scale");
        // the same shake on the picture with any lens
        let lens = stage.on("lens_aware").then(|| self.angles(None));
        let (kind, seed) = (stage.word("shake"), stage.number("seed") as u64);
        let mut frames = 0.0;
        for k in 0..self.set.many {
            frames += if k == 0 { 0.0 } else { speed[k] };
            let by = rigs::shake(kind, frames / self.set.fps, seed);
            let lens = lens
                .as_ref()
                .map_or(1.0, |all| (0.5 * all[k]).tan() / (0.5 * NATURAL).to_radians().tan());
            let [place, turn] = [strength[k] * moves[k] * scale[k], strength[k] * lens * turns[k]];
            for (a, jolt) in self.jolt[k].iter_mut().enumerate() {
                *jolt += by[a] * if a < 3 { place } else { turn };
            }
        }
    }

    fn impact(&mut self, i: usize, stage: &Stage) -> Result<()> {
        let many = self.set.many;
        let over = |id| self.numbers(i, id);
        let (sound, reach, hold) = (over("sound_speed"), over("reach"), over("hold"));
        let (most, strength) = (over("most"), over("strength"));
        let mut total = std::collections::BTreeMap::<usize, f64>::new();
        for (frame, size) in blows(stage.word("frames"))? {
            let k = (frame - FIRST as f64).round_ties_even().clamp(0.0, many as f64 - 1.0) as usize;
            let far = long(less(self.eye[k], stage.vector("place")));
            let late = if sound[k] > 0.0 { far / sound[k] } else { 0.0 }; // it is seen, then felt
            let at = (frame - FIRST as f64 + late * self.set.fps).round_ties_even();
            if (0.0..many as f64).contains(&at) {
                *total.entry(at as usize).or_default() += size * 0.25_f64.powf(far / reach[k]); // energies add up
            }
        }
        for (at, energy) in total {
            let thump = Thump::new(&[stage.number("seed") as u64, at as u64]);
            let size = energy.sqrt().min(most[at]);
            let lasts = (2.0 * hold[at] * self.set.fps).ceil() as usize;
            for k in at..(at + lasts).min(many) {
                let by = thump.at((k - at) as f64 / self.set.fps / hold[at]);
                for (jolt, by) in self.jolt[k].iter_mut().zip(by) {
                    *jolt += size * by * strength[k];
                }
            }
        }
        Ok(())
    }

    fn done(mut self) -> Path {
        let mut axes = rigs::looking(&self.eye, &self.target, &self.roll);
        let far = self.each(|k| long(less(self.target[k], self.eye[k])));
        for (k, [x, y, z, turn @ ..]) in self.jolt.iter().enumerate() {
            self.eye[k] = plus(self.eye[k], from_own(&axes[k], [*x, *y, *z]), 1.0);
            axes[k] = rigs::turned_by(&axes[k], *turn);
        }
        let focus = self.focused(&axes, &far);
        let angles = self.angles(Some(&focus));
        let same = |all: &[f64]| all.iter().all(|x| (x - all[0]).abs() < 1e-9);
        let still = self.lenses.len() == 1 && same(&focus) && same(&self.zoom);
        let lenses = (0..if still { 1 } else { self.set.many }).map(|k| {
            let mut lens = self.lenses[k.min(self.lenses.len() - 1)].clone();
            if self.zoom[k] != 1.0 {
                let focal = lens.focal(self.set.aspect) * self.zoom[k];
                lens.set("focal", focal.into());
                lens.set("lens_unit", "millimetres".into());
            }
            if lens.number("fstop") > 0.0 {
                lens.set("focus", focus[k].into());
            }
            lens
        });
        let lenses = lenses.collect();
        let frame = |k: usize| Frame {
            eye: self.eye[k],
            axes: axes[k],
            far: far[k],
            angle: angles[k].to_degrees(),
        };
        Path {
            all: self.each(frame),
            lenses,
            size: None,
            notes: self.notes,
        }
    }

    /// How far away it is sharp, in meters.
    fn focused(&mut self, axes: &[Axes], far: &[f64]) -> Vec<f64> {
        let mut now = far.to_vec();
        if let Some(i) = self.focus {
            let stage = self.chains[0][i].clone();
            now = self.focused_on(i, ["on", "object", "point", "focus"], axes, far);
            if stage.on("pull") {
                let then = self.focused_on(i, ["to_on", "to_object", "to_point", "to_distance"], axes, far);
                now = over_to(&now, &then, &self.share(i, None));
            }
            let all: Vec<[f64; 1]> = now.iter().map(|d| [*d]).collect();
            let late = rigs::later(&all, &self.numbers(i, "delay"), self.set.fps);
            now = late.into_iter().map(|[d]| d).collect();
        }
        for (to, share) in &self.racks {
            let to: Vec<f64> = to.iter().map(|d| d.max(1e-3)).collect();
            now = over_to(&now, &to, share);
        }
        now.iter().map(|d| d.max(1e-3)).collect()
    }

    fn focused_on(
        &mut self,
        i: usize,
        [on, object, point, distance]: [&str; 4],
        axes: &[Axes],
        far: &[f64],
    ) -> Vec<f64> {
        let chains = self.chains;
        let stage = &chains[0][i];
        let seen = match stage.word(on) {
            "object" => self.places(stage.word(object)),
            "point" => Some(self.vectors(i, point).into()),
            _ => None,
        };
        let Some(seen) = seen else {
            let set = self.numbers(i, distance);
            return self.each(|k| if set[k] > 0.0 { set[k] } else { far[k] });
        };
        let nearer = self.numbers(i, "nearer");
        self.each(|k| (-dot(less(seen[k], self.eye[k]), axes[k][2]) - nearer[k]).max(0.01))
    }
}

/// From one distance to another as the ring of a lens turns.
fn over_to(from: &[f64], to: &[f64], share: &[f64]) -> Vec<f64> {
    let all = from.iter().zip(to).zip(share);
    all.map(|((a, b), s)| 1.0 / ((1.0 - s) / a + s / b)).collect()
}

/// How far a drone leans into its turns, in radians.
fn lean(eye: &[Vector], target: &[Vector], fps: f64) -> Vec<f64> {
    let last = eye.len() - 1;
    // the middle of what is before and behind, and at both ends the one step there is
    let speed = |k: usize| {
        let (a, b) = (k.saturating_sub(1), (k + 1).min(last));
        times(less(eye[b], eye[a]), fps / (b - a) as f64)
    };
    let axes = rigs::looking(eye, target, &vec![0.0; eye.len()]);
    let lean = (0..eye.len()).map(|k| {
        let push = if k == 0 {
            [0.0; 3]
        } else {
            times(less(speed(k), speed(k - 1)), fps)
        };
        [(dot(push, axes[k][0]) / GRAVITY).atan()]
    });
    let lean: Vec<_> = lean.collect();
    let many = lean.len();
    let all = sprung(&lean, &vec![0.5; many], &vec![1.0; many], fps);
    all.into_iter().map(|[a]| a).collect()
}

/// A place on a line and the way it goes there, by the share of its length from 0 to 1.
fn along(line: &[Vector], at: f64) -> (Vector, Vector) {
    let mut ends = vec![0.0];
    for two in line.windows(2) {
        ends.push(ends[ends.len() - 1] + long(less(two[1], two[0])));
    }
    let all = ends[ends.len() - 1];
    if all <= 0.0 {
        return (line[0], [0.0, 1.0, 0.0]);
    }
    let place = |share: f64| {
        let at = share.clamp(0.0, 1.0) * all;
        let next = ends.partition_point(|end| *end <= at).clamp(1, line.len() - 1);
        let (a, b) = (ends[next - 1], ends[next]);
        let share = if b > a { (at - a) / (b - a) } else { 0.0 };
        plus(line[next - 1], less(line[next], line[next - 1]), share)
    };
    const STEP: f64 = 0.01;
    (
        place(at),
        unit(less(place((at + STEP).min(1.0)), place((at - STEP).max(0.0)))),
    )
}

/// Blows as a person writes them: "40 72:2.5" is one at frame 40 and one of 2.5 times its size at 72.
pub(super) fn blows(text: &str) -> Result<Vec<(f64, f64)>> {
    let one = |part: &str| {
        let (frame, size) = part.split_once(':').unwrap_or((part, "1"));
        let size = if size.is_empty() { "1" } else { size };
        match (frame.parse::<f64>(), size.parse::<f64>()) {
            (Ok(frame), Ok(size)) if frame.is_finite() && size.is_finite() => Ok((frame, size)),
            _ => anyhow::bail!("Extra Frames are written as frame or frame:size, not {part}"),
        }
    };
    parts(text).map(one).collect()
}
