// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools that run in the 3D view, all by one rule. A tool starts and changes nothing yet. While it runs it takes the pointer,
//! typed numbers, locks and steps, and each time gives the whole command anew, so what it did is one step. Keeping it needs
//! nothing more; given up, that step is taken back. A drag is a plain value: the window, a script and a test drive the very
//! same tool. A new tool says in [`Tool`] what its numbers are, and has all the rest.

use orrastra_nodes::{Time, places};
use orrastra_scene::{Name, STILL, Turn, V3, Value};

use crate::commands::Args;
use crate::{Ask, Camera, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Rotate,
    Scale,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Move, Tool::Rotate, Tool::Scale];

    /// The command it gives.
    pub fn command(self) -> &'static str {
        match self {
            Tool::Move => "move",
            Tool::Rotate => "rotate",
            Tool::Scale => "scale",
        }
    }

    /// What its numbers count.
    pub fn unit(self) -> &'static str {
        match self {
            Tool::Move => "m",
            Tool::Rotate => "°",
            Tool::Scale => "",
        }
    }

    /// The number that changes nothing.
    fn rest(self) -> f64 {
        if self == Tool::Scale { 1.0 } else { 0.0 }
    }
}

/// The pointer and the keys that count, whatever window they come from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    /// In the view, as [`Camera::place`] gives it: up from -1 to 1, across by the same measure.
    pub at: [f64; 2],
    /// Ctrl: in round steps.
    pub steps: bool,
    /// Shift: a tenth of the way, and of the steps.
    pub fine: bool,
}

/// Where a tool may go: anywhere, along one axis, or anywhere but along one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Free,
    Axis(usize),
    Plane(usize),
}

/// The point several objects turn and scale about, in Blender's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pivot {
    /// The middle of their origins.
    #[default]
    Median,
    Active,
    Cursor,
    /// Each its own origin.
    Individual,
}

impl Pivot {
    pub const ALL: [(Pivot, &str); 4] = [
        (Pivot::Median, "median"),
        (Pivot::Active, "active"),
        (Pivot::Cursor, "cursor"),
        (Pivot::Individual, "individual"),
    ];
}

/// What tools go by until it is set another way. Kept with the window's look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handling {
    /// Axes are the object's own, not the world's.
    pub local: bool,
    pub pivot: Pivot,
}

/// What a tool has taken hold of.
#[derive(Clone, Debug)]
pub struct Hold {
    /// What it works on, when that is not all that is picked.
    pub objects: Option<Vec<Name>>,
    /// The point it goes about.
    pub middle: V3,
    /// Each object goes about its own origin.
    pub individual: bool,
    /// The axes of the active object.
    pub own: Turn,
}

impl Hold {
    /// Of these objects, as they stand at a moment. None when there are none.
    pub fn of(state: &State, time: Time, objects: &[Name], pivot: Pivot) -> Option<Hold> {
        let scene = &state.scene;
        let mut places = places(scene, time);
        let mut sum = [0.0; 3];
        let mut many = 0.0;
        for id in objects {
            let Some(frame) = places.frame(id) else { continue };
            sum = plus(sum, frame.at);
            many += 1.0;
        }
        if many == 0.0 {
            return None;
        }
        let active = state.active.as_ref().filter(|a| objects.contains(a));
        let frame = active.or(objects.last()).and_then(|a| places.frame(a))?;
        let middle = match pivot {
            Pivot::Active if active.is_some() => frame.at,
            Pivot::Cursor => scene.cursor().unwrap_or_default().0,
            _ => sum.map(|x| x / many),
        };
        let all = objects.len() == state.picked.len();
        Some(Hold {
            objects: (!all).then(|| objects.to_vec()),
            middle,
            individual: pivot == Pivot::Individual,
            own: frame.apart().map_or(STILL, |a| a.0),
        })
    }
}

/// A drag from its first moment to its last.
#[derive(Clone, Debug)]
pub struct Drag {
    pub tool: Tool,
    pub number: u64,
    pub hold: Hold,
    pub lock: Lock,
    /// Along the object's own axes.
    pub local: bool,
    /// What was typed for each of [`Drag::slots`]. As long as there is one, the pointer doesn't count.
    pub typed: [Option<f64>; 3],
    /// The command it gives, when it is not the tool's own: copying moves the copies.
    command: &'static str,
    /// The pointer when it began, or when it went on another way: another view, or finer.
    start: [f64; 2],
    last: Pointer,
    /// How far it had come then: meters in the world, or in the first the degrees, or how many times the size.
    before: V3,
    /// Without a lock it turns about this axis.
    about: Option<usize>,
}

fn plus(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn minus(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn along(at: V3, way: V3, far: f64) -> V3 {
    std::array::from_fn(|i| at[i] + way[i] * far)
}

impl Drag {
    /// `number` is a new one for each drag.
    pub fn new(tool: Tool, hold: Hold, local: bool, from: Pointer, number: u64) -> Drag {
        Drag {
            tool,
            number,
            hold,
            lock: Lock::Free,
            local,
            typed: [None; 3],
            command: tool.command(),
            start: from.at,
            last: from,
            before: [if tool == Tool::Scale { 1.0 } else { 0.0 }; 3],
            about: None,
        }
    }

    /// Gives this command, which takes the numbers of the tool.
    pub fn giving(self, command: &'static str) -> Drag {
        Drag { command, ..self }
    }

    pub fn command(&self) -> &'static str {
        self.command
    }

    /// The key of an axis: the world's first, pressed again the object's own, then free again. With `plane`, all but this axis.
    pub fn press(&mut self, axis: usize, plane: bool, handling: Handling) {
        // to turn in a plane is to turn about the axis across it; sizes are always along an object's own axes
        let lock = if plane && self.tool != Tool::Rotate {
            Lock::Plane(axis)
        } else {
            Lock::Axis(axis)
        };
        let first = handling.local;
        (self.lock, self.local) = match () {
            () if self.lock != lock => (lock, first),
            () if self.local == first && self.tool != Tool::Scale => (lock, !first),
            () => (Lock::Free, first),
        };
    }

    /// The axes its numbers go along, by columns.
    pub fn axes(&self) -> Turn {
        if self.is_local() || self.tool == Tool::Scale {
            self.hold.own
        } else {
            STILL
        }
    }

    /// Free of locks all go the same way, under the hand: only a lock or a typed number goes along each one's own axes.
    fn is_local(&self) -> bool {
        self.local && self.tool != Tool::Scale && (self.lock != Lock::Free || self.typed.iter().any(Option::is_some))
    }

    fn axis(&self, i: usize) -> V3 {
        let axes = self.axes();
        std::array::from_fn(|r| axes[r][i])
    }

    /// The axes a person can type numbers for.
    pub fn slots(&self, camera: &Camera) -> Vec<usize> {
        match self.lock {
            Lock::Axis(i) => vec![i],
            _ if self.tool == Tool::Rotate => vec![self.turns_about(camera)],
            Lock::Plane(not) => (0..3).filter(|i| *i != not).collect(),
            Lock::Free => vec![0, 1, 2],
        }
    }

    /// The pointer is here now. True when this makes a difference.
    pub fn follow(&mut self, camera: &Camera, to: Pointer) -> bool {
        let was = self.last;
        // finer from here on, and for turning: never more than half a turn from where it is counted
        let far = self.tool == Tool::Rotate && self.come(camera, to.at, 1.0)[0].abs() > 90.0;
        if was.fine != to.fine || far {
            self.go_on(camera, was.at);
        }
        self.last = to;
        (was.at, was.steps, was.fine) != (to.at, to.steps, to.fine)
    }

    /// The view moves while the pointer goes `from` here `to` there: the tool goes on from how far it had come, so nothing jumps.
    pub fn view_moves(&mut self, camera: &Camera, from: Pointer, to: Pointer) {
        self.last.at = from.at;
        self.go_on(camera, to.at);
        self.last.at = to.at;
    }

    /// The view looks from somewhere else than it `was`, and the pointer has come here. The tool goes on from how far it had come,
    /// by `was` up to here; a turn keeps its axis. In a view that is not in the `same_place` of the window, the way the pointer came
    /// says nothing. True when it went further.
    pub fn view_jumped(&mut self, was: &Camera, to: Pointer, same_place: bool) -> bool {
        let further = same_place && self.follow(was, to);
        self.go_on(was, to.at);
        self.last.at = to.at;
        further
    }

    /// Counts anew from this place of the pointer.
    fn go_on(&mut self, camera: &Camera, start: [f64; 2]) {
        self.before = self.total(camera);
        self.about = (self.tool == Tool::Rotate).then(|| self.turns_about(camera));
        self.start = start;
    }

    /// The arrow keys: one step this way in the view.
    pub fn nudge(&mut self, camera: &Camera, [side, up]: [f64; 2], fine: bool) {
        self.go_on(camera, self.last.at);
        let step = self.step(camera, fine);
        match self.tool {
            Tool::Move => {
                let [right, high, _] = camera.axes();
                let to = if side != 0.0 { right } else { high };
                let slots = self.slots(camera);
                // the axis that lies most that way
                let much = |i: &usize| dot(self.axis(*i), to);
                let Some(best) = slots.into_iter().max_by(|a, b| much(a).abs().total_cmp(&much(b).abs())) else {
                    return;
                };
                let by = (side + up) * step * if much(&best) < 0.0 { -1.0 } else { 1.0 };
                self.before = along(self.before, self.axis(best), by);
            }
            _ => self.before[0] += (side + up) * step,
        }
    }

    /// Without a lock, the axis that points most toward the person: angles stay plain to read.
    fn turns_about(&self, camera: &Camera) -> usize {
        let [_, _, back] = camera.axes();
        let much = |i: &usize| dot(self.axis(*i), back).abs();
        let most = || (0..3).max_by(|a, b| much(a).total_cmp(&much(b))).unwrap_or(2);
        match self.lock {
            Lock::Axis(i) | Lock::Plane(i) => i,
            Lock::Free => self.about.unwrap_or_else(most),
        }
    }

    /// Where what is moved is now.
    fn at(&self) -> V3 {
        if self.tool == Tool::Move {
            plus(self.hold.middle, self.before)
        } else {
            self.hold.middle
        }
    }

    /// From one round step to the next. For moving it goes by how much is seen, as the grid does.
    fn step(&self, camera: &Camera, fine: bool) -> f64 {
        let step = match self.tool {
            Tool::Move => {
                let tall = 2.0 * camera.half_at(self.at());
                10f64.powf((tall.log10() - 1e-9).ceil().clamp(-5.0, 6.0) - 2.0)
            }
            Tool::Rotate => 5.0,
            Tool::Scale => 0.1,
        };
        match (fine, self.tool) {
            (false, _) => step,
            (true, Tool::Rotate) => 1.0,
            (true, _) => step / 10.0,
        }
    }

    /// How far it came since it began to count: meters in the world, or in the first the degrees, or how many times the size.
    fn come(&self, camera: &Camera, to: [f64; 2], part: f64) -> V3 {
        let from = self.at();
        let [x, y, _] = camera.place(from);
        match self.tool {
            Tool::Scale => {
                // how much farther from the middle than at first; across the middle it mirrors
                let (was, now) = ([self.start[0] - x, self.start[1] - y], [to[0] - x, to[1] - y]);
                let long = (was[0] * was[0] + was[1] * was[1]).max(1e-6);
                let mirrors = was[0] * now[0] + was[1] * now[1] < 0.0;
                let times = (now[0] * now[0] + now[1] * now[1]).sqrt() / long.sqrt();
                let times = if mirrors { -times } else { times };
                [1.0 + (times - 1.0) * part; 3]
            }
            Tool::Rotate => {
                let angle = |p: [f64; 2]| (p[1] - y).atan2(p[0] - x).to_degrees();
                let turned = (angle(to) - angle(self.start) + 540.0).rem_euclid(360.0) - 180.0;
                let [_, _, back] = camera.axes();
                [turned * part * dot(self.axis(self.turns_about(camera)), back).signum(); 3]
            }
            Tool::Move => {
                let [right, up, back] = camera.axes();
                let scale = camera.half_at(from);
                let hand = [0, 1].map(|i| (to[i] - self.start[i]) * scale);
                let free: V3 = std::array::from_fn(|i| right[i] * hand[0] + up[i] * hand[1]);
                // the ray the hand would hold it by, so that it stays under the hand
                let eye = camera.eye();
                let there = plus(from, free);
                let ray = if camera.flat {
                    back.map(|b| -b)
                } else {
                    let ray = minus(there, eye);
                    let long = dot(ray, ray).sqrt().max(1e-12);
                    ray.map(|x| x / long)
                };
                let ahead = |p: V3| camera.flat || dot(minus(p, eye), ray) > 0.0;
                let by = match self.lock {
                    Lock::Free => free,
                    Lock::Axis(i) => {
                        let axis = self.axis(i);
                        let (slant, off) = (dot(axis, ray), free);
                        let across = 1.0 - slant * slant;
                        let far = (dot(off, axis) - dot(off, ray) * slant) / across;
                        // seen from its end, or over the horizon: as it lies in the view
                        if across > 0.01 && ahead(along(from, axis, far)) {
                            axis.map(|a| a * far)
                        } else {
                            axis.map(|a| a * dot(free, axis))
                        }
                    }
                    Lock::Plane(i) => {
                        let axis = self.axis(i);
                        let slant = dot(axis, ray);
                        let far = -dot(free, axis) / slant;
                        let met = along(there, ray, far);
                        if slant.abs() > 0.05 && ahead(met) {
                            minus(met, from)
                        } else {
                            along(free, axis, -dot(free, axis))
                        }
                    }
                };
                by.map(|x| x * part)
            }
        }
    }

    /// How far it has come in all, before steps and typed numbers.
    fn total(&self, camera: &Camera) -> V3 {
        let come = self.come(camera, self.last.at, if self.last.fine { 0.1 } else { 1.0 });
        std::array::from_fn(|i| match self.tool {
            Tool::Scale => self.before[i] * come[i],
            _ => self.before[i] + come[i],
        })
    }

    /// Its numbers, along or about [`Drag::axes`]: meters, degrees, or how many times the size.
    pub fn numbers(&self, camera: &Camera) -> V3 {
        let (rest, slots) = (self.tool.rest(), self.slots(camera));
        if self.typed.iter().any(Option::is_some) {
            // one size is for all sides
            if self.tool == Tool::Scale
                && let [Some(all), None, None] = self.typed
            {
                return std::array::from_fn(|i| if slots.contains(&i) { all } else { rest });
            }
            let mut by = [rest; 3];
            for (slot, typed) in slots.into_iter().zip(self.typed) {
                by[slot] = typed.unwrap_or(rest);
            }
            return by;
        }
        let total = self.total(camera);
        let step = self.step(camera, self.last.fine);
        // no more digits than the view can show, at most a tenth of a millimeter or degree
        let least = if self.tool == Tool::Move {
            10f64.powf((camera.half_at(self.at()).log10() - 4.0).floor().clamp(-9.0, -4.0))
        } else {
            1e-4
        };
        let round = |x: f64| {
            let step = if self.last.steps { step } else { least };
            // by what goes into one, which is whole, so that 0.3 is 0.3
            if step < 1.0 {
                let into = (1.0 / step).round();
                (x * into).round() / into
            } else {
                (x / step).round() * step
            }
        };
        let of = |i: usize| match self.tool {
            Tool::Move => dot(total, self.axis(i)),
            _ => total[0],
        };
        std::array::from_fn(|i| if slots.contains(&i) { round(of(i)) } else { rest })
    }

    /// The command for where it is now. Each takes the place of the one before.
    pub fn ask(&self, camera: &Camera) -> Ask {
        self.with(self.numbers(camera))
    }

    /// The command as it is when nothing has moved.
    pub fn at_rest(&self) -> Ask {
        self.with([self.tool.rest(); 3])
    }

    fn with(&self, by: V3) -> Ask {
        let by = by.map(|x| x + 0.0); // no minus zero
        let mut args = Args::default();
        if self.is_local() {
            args.0.set("orientation", "LOCAL".into());
        }
        args.0.set("by", by.into());
        if self.tool != Tool::Move && !self.hold.individual {
            args.0.set("about", self.hold.middle.into());
        }
        if let Some(objects) = &self.hold.objects {
            let all = objects.iter().map(|o| Value::Text(o.clone()));
            args.0.set("objects", Value::List(all.collect()));
        }
        Ask {
            id: self.command.into(),
            args,
            drag: Some(self.number),
        }
    }
}
