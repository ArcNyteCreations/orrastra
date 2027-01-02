// SPDX-License-Identifier: GPL-3.0-or-later
//! One use of a tool, from first to last: a plain value that takes what the hand and the keys do and answers with a command,
//! each time the whole of it anew, so all of it is one undo step.

use std::sync::Arc;

use orrastra_core::{
    Args, Ask, Axes, Base, Camera, Handling, Pivot, Pointer, Snapping, State, Target, Targets, round_to, way_of,
};
use orrastra_field::outline::{LinePoint, in_pieces};
use orrastra_nodes::{Time, places};
use orrastra_scene::{
    Delta, Kind, Map, Name, Order, OutlinePoint, Range, Rotation, STILL, Setting, Turn, V3, Value, after, flipped,
    minus, onto, plus, turned, way,
};

use crate::outline::{Drawing, beside};
use crate::snap::Landing;
use crate::strip::{Control, Of, Strip};
use crate::vectors::{across, along, column, dot, long};
use crate::{Follows, Number, Tool};

/// The setting of a command that says which axes its numbers go along.
const ORIENTATION: &str = "orientation";
/// The settings beside it that other axes, the way to face and the point to turn about for that are told by.
const AXES: &str = "axes";
const FACING: &str = "facing";
const BASE: &str = "base";
/// Whether what is drawn has its middle where the hand began.
const CENTERED: &str = "centered";
const ACROSS: &str = "across";
/// How far a cut goes, and the word for all the way.
const UNTIL: &str = "until";
const THROUGH: &str = "through";

/// An axis is seen from beside when so little of it points to the person, and then the near side of what turns about it is so far
/// out, as the camera counts.
const BESIDE: f64 = 0.25;
const NEAR_SIDE: f64 = 0.25;
/// Places on an edge or a face that are seen this near are the same to the hand: some ten points of a view.
const SAME_PLACE: f64 = 0.02;

/// How the held axes are told to a command.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Speaks {
    /// Each object has its own.
    #[default]
    Own,
    /// These, turned so from the world's.
    These(V3),
    /// Those of the three numbers of a rotation.
    Gimbal,
}

/// What a tool has taken hold of.
#[derive(Clone, Debug)]
pub struct Hold {
    /// Settings that are given already: what it works on, and where. What the command has no such setting for doesn't count.
    pub given: Map,
    /// The place it goes about, in the world.
    pub middle: V3,
    /// The origin of the active object, when places and sizes go along different axes: with *Global* a place goes along the world's, a
    /// size along the object's own.
    pub apart: Option<V3>,
    /// By columns, each of length 1. Of a face: two in its plane, and the way out of it. Of objects: the axes of the active one,
    /// or others that were chosen.
    pub axes: Turn,
    pub speaks: Speaks,
    /// Locks and typed numbers go along these axes first, not along the world's.
    pub local: bool,
    /// The axes of the work plane, whose Z points out of it. A move without a lock stays in it.
    pub plane: Option<Turn>,
    pub snapping: Snapping,
    /// How large the part is that is drawn on, and how far it goes on below the face.
    pub wide: f64,
    pub deep: f64,
    /// On a round wall: which way goes around it in the world, and its radius, below 0 in a hole.
    pub round: Option<(V3, f64)>,
    /// A cut goes through unless it is told otherwise, whatever the last one did.
    pub through: bool,
    /// The places of it that can land on something. None: where it has hold of it.
    pub bases: Vec<V3>,
    /// Where the held objects have their origins.
    pub origins: Vec<V3>,
    /// Where the active object has its origin, and which way its own Z goes.
    pub stands: Option<[V3; 2]>,
}

impl Default for Hold {
    fn default() -> Hold {
        Hold {
            given: Map::default(),
            middle: [0.0; 3],
            apart: None,
            axes: STILL,
            speaks: Speaks::Own,
            local: false,
            plane: None,
            snapping: Snapping::default(),
            wide: 1.0,
            deep: 1.0,
            round: None,
            through: false,
            bases: vec![],
            origins: vec![],
            stands: None,
        }
    }
}

/// What a tool goes by besides the scene.
#[derive(Clone, Debug, Default)]
pub struct Around {
    /// How the view is turned: its right, its up, and toward the person, by columns.
    pub view: Turn,
    /// The axes of the part that is picked, Z out of it.
    pub normal: Option<Turn>,
    /// The box around the shapes of what is picked.
    pub bounds: Option<[V3; 2]>,
    /// The corners of the shapes, as [`Hold::bases`].
    pub corners: Vec<V3>,
    /// The point a person gave to turn about, for now.
    pub pivot: Option<V3>,
}

impl Hold {
    fn axis(&self, i: usize) -> V3 {
        column(&self.axes, i)
    }

    /// Of these objects, as they stand at a moment. None when there are none.
    pub fn of_objects(
        state: &State,
        time: Time,
        objects: &[Name],
        tool: &Tool,
        handling: Handling,
        around: Around,
    ) -> Option<Hold> {
        let scene = &state.scene;
        let mut places = places(scene, time);
        let frames: Vec<_> = objects.iter().filter_map(|id| places.frame(id)).collect();
        let sum = frames.iter().fold([0.0; 3], |sum, f| along(sum, f.at, 1.0));
        let active = state.active.as_ref().filter(|a| objects.contains(a));
        let first = active.or(objects.last())?;
        let frame = places.frame(first)?;
        let middle = match (around.pivot, handling.pivot) {
            (Some(pivot), _) => pivot,
            (_, Pivot::Active) if active.is_some() => frame.at,
            (_, Pivot::Cursor) => scene.cursor().unwrap_or_default().0,
            (_, Pivot::Bounds) if let Some([low, high]) = around.bounds => {
                std::array::from_fn(|i| 0.5 * (low[i] + high[i]))
            }
            _ => sum.map(|x| x / frames.len() as f64),
        };
        let mut given = Map::default();
        if objects.len() != state.picked.len() {
            let all = objects.iter().map(|o| Value::Text(o.clone()));
            given.set("objects", Value::List(all.collect()));
        }
        if handling.pivot != Pivot::Individual || around.pivot.is_some() {
            given.set("about", middle.into());
        }
        let own = frame.apart().map_or(STILL, |a| a.0);
        let says = |what: &str| {
            let inputs = tool.command.inputs.iter().find(|s| *s.id == *ORIENTATION);
            matches!(inputs.map(|s| &s.kind), Some(Kind::Choice(all)) if all.iter().any(|c| **c == *what))
        };
        let these = |turn: Turn| (turn, Speaks::These(Rotation::of(&turn)), true);
        let (axes, speaks, local) = match handling.axes {
            Axes::Global => (own, Speaks::Own, false),
            Axes::Gimbal if says("GIMBAL") => {
                let parent = places.carried(first).apart().map_or(STILL, |a| a.0);
                match scene.objects().get(first).map(|o| places_of(o.transform())) {
                    Some(Some(axes)) => (after(&parent, &axes), Speaks::Gimbal, true),
                    _ => (own, Speaks::Own, true),
                }
            }
            Axes::Normal if let Some(normal) = around.normal => these(normal),
            Axes::Local | Axes::Gimbal | Axes::Normal => (own, Speaks::Own, true),
            Axes::View => these(around.view),
            Axes::Cursor => these(turned(scene.cursor().unwrap_or_default().1)),
            Axes::Plane => these(turned(scene.plane().unwrap_or_default().1)),
            Axes::Parent => {
                let parent = scene.objects().get(first).and_then(|o| places.parent(o));
                let turn = parent.and_then(|p| places.frame(&p)?.apart());
                these(turn.map_or(STILL, |a| a.0))
            }
        };
        let bases = match handling.snapping.base {
            Base::Closest => around.corners.into_iter().chain(frames.iter().map(|f| f.at)).collect(),
            Base::Active => vec![frame.at],
            Base::Pivot => vec![],
        };
        Some(Hold {
            middle,
            apart: (handling.axes == Axes::Global).then_some(frame.at),
            given,
            axes,
            speaks,
            local,
            plane: scene.plane().map(|(_, degrees)| turned(degrees)),
            snapping: handling.snapping,
            bases,
            origins: frames.iter().map(|f| f.at).collect(),
            stands: Some([frame.at, column(&own, 2)]),
            ..Hold::default()
        })
    }
}

/// The ways the three numbers of a rotation turn about, as the parent sees them. None when it is not written as three.
fn places_of(at: orrastra_scene::Transform) -> Option<Turn> {
    let Rotation::Euler(Order(order), degrees) = at.rotation else {
        return None;
    };
    let Delta { rotation, .. } = at.delta;
    // what turns later carries those that turned before along
    let mut carries = turned(rotation);
    let mut all = STILL;
    for i in order.into_iter().rev() {
        all[i] = column(&carries, i);
        let one = std::array::from_fn(|k| if k == i { degrees[k] } else { 0.0 });
        carries = after(&carries, &turned(one));
    }
    Some(flipped(&all))
}

/// Where a number may go: anywhere, along one axis, or anywhere but along one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Free,
    Axis(usize),
    Plane(usize),
}

/// What the hand or a key did.
#[derive(Clone, Debug)]
pub enum Input {
    Pointer(Pointer),
    /// The pointer is here now without having come: it comes in from outside, or the view is elsewhere in the window.
    Here(Pointer),
    /// A click, or the button of the first drag let go of: this number is done, on to the next. While an outline is drawn, its next
    /// point.
    Next,
    /// The key of a number that is not in the row: the hand has it now, or after it again what it had before.
    Hand(usize),
    /// The wheel, in notches.
    Wheel(f64),
    /// The key of an axis. Of objects the world's first, pressed again their own, then free again; in the plane of a face one of
    /// its two, pressed again both.
    Lock(Lock),
    /// A number typed for a place in [`Drag::slots`]. None: the hand has it again.
    Typed(usize, Option<f64>),
    /// Another setting.
    Set(Name, Value),
    /// All the way through, this once: the next use begins as this one did.
    Through,
    /// What the pointer is near now, that it can land on.
    Snap(Option<Landing>),
    /// It stands where it was when the hand began, for as long as something is chosen on it: [`Input::Base`], [`Input::About`], or
    /// false when nothing is after all.
    Rest(bool),
    /// This place of the held thing lands on what it snaps to.
    Base(V3),
    /// It goes about this point, and all else stays as it was chosen.
    About(V3),
    /// What it lands on now counts from here on, together with what comes: it lands in the middle of them all.
    Add,
    /// Turns like a ball under the hand, or no longer.
    Ball,
    /// The other side of the line that is drawn.
    Flip,
    /// The next side of an outline is a part of a circle, or straight again.
    Arc,
    /// The arrow keys: one step this way in the view, or a tenth of it.
    Nudge([f64; 2], bool),
    /// Takes the last click back, not a step of the scene.
    Back,
    Keep,
    GiveUp,
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// Give this command. It takes the place of the one before.
    pub ask: Option<Ask>,
    pub end: Option<End>,
    /// Why it was not taken, in words.
    pub refused: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// To be remembered for the next time.
    Kept(Map),
    /// What was done under this number has to be taken back.
    GivenUp(u64),
    /// The same, but what it made stays, where it was made.
    Left,
}

/// What is drawn over the view, in the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    Line([V3; 2]),
    /// Of what cuts, which does it in this way. The `far` ones are its walls and its floor.
    Cutter {
        ends: [V3; 2],
        way: Name,
        far: bool,
    },
    /// A line without an end, along X, Y or Z.
    Axis {
        at: V3,
        way: V3,
        axis: usize,
    },
    /// From what it turns or sizes about to the pointer.
    Arm(V3),
    /// What it lands on.
    Landing(Landing),
    /// From there to where the thing stands, when a lock keeps it beside.
    Beside([V3; 2]),
    /// The place of the thing that is beside what it lands on, as it stands now.
    Base(V3),
    /// So far around this place others go along.
    Reach(V3, f64),
}

/// What was done to one number.
#[derive(Clone, Debug)]
struct Moved {
    /// How far it had come when it began to count anew. Of a place, meters in the world; of a turn, degrees in the first; of a
    /// size, how many times it.
    before: V3,
    typed: [Option<f64>; 3],
    lock: Lock,
    /// Along the held axes, not the world's.
    local: bool,
    /// Without a lock it turns about this axis.
    about: Option<usize>,
    /// Without any axis: so far it has turned.
    ball: Option<Turn>,
    /// What it was when the hand went on to the next number.
    done: Option<Vec<f64>>,
}

#[derive(Clone)]
pub struct Drag {
    tool: Arc<Tool>,
    hold: Hold,
    number: u64,
    /// Settings that were remembered or changed.
    set: Map,
    /// One for each number of the tool.
    moved: Vec<Moved>,
    /// The number the hand moves. As many as there are: none.
    at: usize,
    /// The pointer when it began to count, and the last one with the view it was in.
    start: [f64; 2],
    last: Pointer,
    seen: Camera,
    /// What the pointer is near, and what was added before.
    snap: Option<Landing>,
    added: Vec<V3>,
    /// A place is chosen on it now. It neither follows the hand nor lands on what the hand is near.
    rests: bool,
    /// The place that lands, when a person chose it.
    base: Option<V3>,
    /// What was under the hand when it began, as deep as what it holds.
    grip: V3,
    /// Where the hand was when the outline was done: its depth goes on from there.
    foot: V3,
    /// The outline, for a tool that draws one.
    drawing: Drawing,
    /// What the wheel turned since its last whole notch.
    wheeled: f64,
    /// Alt was down when the hand gave a size last.
    from_middle: bool,
    /// The number the hand had before it got one by its key.
    before: Option<usize>,
    /// What the last use remembered.
    kept: Map,
    asked: Option<Map>,
    over: bool,
}

/// Of more objects than this not each has its ring.
const RINGS: usize = 32;

fn three_digits(x: f64) -> f64 {
    let unit = 10_f64.powf(x.abs().max(1e-9).log10().floor() - 2.0);
    round_to(x, unit)
}

fn range(setting: &Setting) -> Option<&Range> {
    match &setting.kind {
        Kind::Number(range) | Kind::Numbers(range) => Some(range),
        _ => None,
    }
}

impl Drag {
    /// Everything is as it was then. The scene isn't, so what comes next is asked for even if it was asked for before.
    pub fn back_to(&mut self, was: Drag) {
        let asked = self.asked.take();
        *self = Drag { asked, ..was };
    }

    /// Begins and changes nothing yet. `kept` is what the last use remembered, `number` a new one for each drag.
    pub fn new(tool: Arc<Tool>, hold: Hold, kept: &Map, number: u64, camera: &Camera, from: Pointer) -> Drag {
        let set = kept.iter().filter(|(name, _)| tool.keeps.contains(&&***name));
        let mut set: Map = set.map(|(name, value)| (name.clone(), value.clone())).collect();
        for (name, value) in tool.first.iter().filter(|(name, _)| kept.get(name).is_none()) {
            set.set(name, value.clone());
        }
        if hold.through && tool.keeps.contains(&UNTIL) {
            set.set(UNTIL, THROUGH.into());
        }
        let begins_with = |name: &str| tool.first.iter().find(|(n, _)| *n == name).map(|(_, value)| value);
        let begins = |n: &Number| {
            let kept = kept
                .get(n.input)
                .filter(|_| (n.key.is_none() || begins_with(n.input).is_some()) && tool.keeps.contains(&n.input));
            let given = hold.given.get(n.input).or(kept).or(begins_with(n.input));
            let of = |i: usize| match given {
                Some(Value::List(all)) => all.get(i).and_then(Value::number),
                given => given.and_then(Value::number),
            };
            Moved {
                before: [0, 1, 2].map(|i| of(i).unwrap_or(n.from)),
                typed: [None; 3],
                lock: Lock::Free,
                local: hold.local,
                about: None,
                ball: None,
                done: None,
            }
        };
        let mut drag = Drag {
            set,
            moved: tool.numbers.iter().map(begins).collect(),
            at: 0,
            start: from.at,
            last: from,
            seen: *camera,
            snap: None,
            added: vec![],
            rests: false,
            base: None,
            grip: grip(camera, hold.middle, from.at),
            foot: hold.middle,
            drawing: Drawing::default(),
            wheeled: 0.0,
            from_middle: false,
            before: None,
            kept: kept.clone(),
            asked: None,
            over: false,
            tool,
            hold,
            number,
        };
        drag.at = drag.next_by_hand(0);
        if drag.follows() == Some(Follows::Side) {
            drag.drawing.side = Some(2.0 * drag.hold.wide);
        }
        if drag.is_line() {
            drag.drawing.open = true;
            drag.drawing.many = (drag.tool.id == "cut_slot").then_some(2);
        }
        if drag.draws() {
            drag.drawing.goes([0.0; 2], Some(0.0)); // the press is its first point
        }
        drag
    }

    pub fn tool(&self) -> &Tool {
        &self.tool
    }

    /// What it is counted under, for all that one drag does.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The settings of its command as it asked for them last.
    pub fn asked(&self) -> Option<&Map> {
        self.asked.as_ref()
    }

    /// Whether a click ends it: the hand has no number after this one.
    pub fn is_last(&self) -> bool {
        let at = self.before.unwrap_or(self.at);
        let draws = self.tool.numbers.get(at).is_some_and(|n| n.follows.draws());
        !draws && self.next_by_hand((at + 1).min(self.moved.len())) >= self.moved.len()
    }

    /// Whether this number says anything with the settings as they are.
    pub fn counts(&self, number: usize) -> bool {
        let setting = self.setting(number);
        setting.is_some_and(|s| crate::strip::counts(self.tool.command.id, s, |id| self.setting_now(id)))
    }

    /// The number that the wheel turns, when there is one that counts.
    pub fn by_wheel(&self) -> Option<usize> {
        let wheels = |i: &usize| self.tool.numbers[*i].follows.by_wheel() && self.counts(*i);
        (0..self.moved.len()).find(wheels)
    }

    /// The setting whose choices the wheel goes through.
    pub fn chosen_by_wheel(&self) -> Option<&'static Setting> {
        let (_, input, _) = self.tool.keys.iter().find(|(key, ..)| *key == "Wheel")?;
        self.tool.command.inputs.iter().find(|s| *s.id == **input)
    }

    /// How far around what is held others go along, in meters. None when they stay.
    pub fn reach(&self) -> Option<f64> {
        let i = self.by_wheel()?;
        (self.tool.numbers[i].follows == Follows::Reach).then(|| self.numbers(i)[0])
    }

    /// Whether it is an outline without depth: that changes nothing.
    fn is_empty(&self) -> bool {
        let depth = (0..self.moved.len())
            .find(|i| self.tool.numbers[*i].input == "depth" && self.follows_of(*i) == Some(Follows::In));
        depth.is_some_and(|i| self.numbers(i)[0] == 0.0 && self.counts(i))
    }

    /// Whether the hand draws an outline, and there is no number yet.
    pub fn draws(&self) -> bool {
        self.follows().is_some_and(Follows::draws)
    }

    /// Whether what it draws is a line with two ends.
    pub fn is_line(&self) -> bool {
        self.tool.always.contains(&("shape", "line"))
    }

    /// Whether it does so click by click.
    pub fn draws_points(&self) -> bool {
        self.follows() == Some(Follows::Drawn { free: false })
    }

    /// What it does before the hand moves: only what it makes, or cuts as it did before.
    pub fn first(&mut self) -> Option<Ask> {
        let is_whole = self.at >= self.moved.len(); // the hand has nothing to give
        (self.tool.leaves || is_whole).then(|| self.ask()).flatten()
    }

    /// The first number from here on that the pointer moves.
    fn next_by_hand(&self, from: usize) -> usize {
        // a V or a round is as deep as its width says
        let profile = self.setting_now("profile");
        let by_width = profile.is_some_and(|p| ["v", "round"].iter().any(|one| p.text() == Some(one)));
        let moves = |i: &usize| {
            let number = &self.tool.numbers[*i];
            !number.follows.by_wheel() && number.key.is_none() && !(by_width && number.input == "depth")
        };
        (from..self.moved.len()).find(moves).unwrap_or(self.moved.len())
    }

    pub fn take(&mut self, input: Input, camera: &Camera) -> Told {
        if self.over {
            return Told::default();
        }
        // seen from elsewhere: it goes on from how far it had come
        if self.seen != *camera {
            self.go_on();
            self.seen = *camera;
            if let Input::Pointer(to) = &input {
                self.last.at = to.at;
            }
            self.start = self.last.at;
        }
        match input {
            Input::Pointer(to) | Input::Here(to) if self.rests => {
                (self.last, self.start) = (to, to.at);
                return Told::default();
            }
            Input::Pointer(to) => {
                let was = self.last;
                if (was.at, was.steps, was.fine, was.middle) == (to.at, to.steps, to.fine, to.middle) {
                    return Told::default();
                }
                let turns = |d: &Drag| matches!(d.follows(), Some(Follows::Around(_) | Follows::Turn));
                let turned = |d: &Drag| turns(d) && d.come(to.at)[0].abs() > 90.0;
                // finer from here on; and for turning never more than half a turn from where it is counted
                if to.fine != self.last.fine || turned(self) {
                    self.go_on();
                }
                self.last = to;
                self.draw();
            }
            Input::Here(at) => {
                self.go_on();
                if self.asked.is_none() {
                    self.grip = grip(camera, self.hold.middle, at.at);
                }
                (self.last, self.start) = (at, at.at);
                return Told::default();
            }
            Input::Next => {
                if self.is_last() {
                    return self.take(Input::Keep, camera);
                }
                if self.before.is_some() {
                    return self.take(Input::Hand(self.at), camera);
                }
                let pixel = self.pixel();
                match self.follows() {
                    // a click is not that exact
                    Some(Follows::Drawn { free: false }) if !self.drawing.click(4.0 * pixel) => return self.told(),
                    Some(Follows::Drawn { free: true }) if !self.drawing.close_free(1.5 * pixel) => {
                        // it is drawn in one go, or not at all
                        return Told {
                            refused: Some("Draw all the way round what is to be cut, with the button held down".into()),
                            ..self.take(Input::GiveUp, camera)
                        };
                    }
                    Some(Follows::Side) if !self.drawing.close() => {
                        return Told {
                            refused: Some("Drag a line across what is to be cut".into()),
                            ..self.take(Input::GiveUp, camera)
                        };
                    }
                    _ => {}
                }
                if self.draws() || matches!(self.follows(), Some(Follows::Across | Follows::Apart)) {
                    let [x, y] = self.under_hand();
                    self.foot = along(along(self.hold.middle, self.hold.axis(0), x), self.hold.axis(1), y);
                }
                let next = self.next_by_hand(self.at + 1);
                let is_drawn = self.is_line() && self.draws();
                let done = self.numbers(self.at);
                self.go_on();
                self.moved[self.at].done = Some(done);
                (self.at, self.snap, self.base) = (next, None, None);
                self.added.clear();
                self.grip = grip(camera, self.hold.middle, self.last.at);
                if is_drawn && next >= self.moved.len() {
                    // as wide and as deep as it says: the hand has nothing more to give
                    return self.take(Input::Keep, camera);
                }
            }
            Input::Hand(i) => {
                if self.tool.numbers.get(i).is_none_or(|n| n.key.is_none()) {
                    return refused("There is no such number");
                }
                self.go_on();
                // what it was stays when the hand has another
                if self.at < self.moved.len() {
                    self.moved[self.at].done = Some(self.numbers(self.at));
                }
                let before = self.before.take().unwrap_or(self.at);
                self.at = if self.at == i { before } else { i };
                self.before = (self.at == i).then_some(before);
                self.moved[self.at].done = None;
                let name = self.tool.numbers[i].input;
                let last = self.kept.get(name).and_then(Value::number);
                if let Some(last) = last.filter(|_| self.at == i && self.numbers(i)[0] == 0.0) {
                    self.moved[i].before[0] = last;
                }
                (self.start, self.snap, self.base) = (self.last.at, None, None);
            }
            Input::Wheel(by) => {
                // a finger on a pad gives a little of a notch at a time
                self.wheeled += by;
                let whole = self.wheeled.trunc();
                self.wheeled -= whole;
                if let Some(setting) = self.chosen_by_wheel()
                    && let Kind::Choice(all) = &setting.kind
                {
                    let now = self.value(setting);
                    // from M24 no wheel goes on to inches: these are chosen in the strip
                    let sort = |c: &str| (c.starts_with('M'), c == "own");
                    let all: Vec<&Name> = match now.text() {
                        Some(now) if *setting.id == *"size" => all.iter().filter(|c| sort(c) == sort(now)).collect(),
                        _ => all.iter().collect(),
                    };
                    let at = all.iter().position(|c| Some(&***c) == now.text()).unwrap_or(0);
                    let to = (at as f64 + whole).clamp(0.0, all.len() as f64 - 1.0) as usize;
                    return self.take(Input::Set(setting.id.clone(), (&**all[to]).into()), camera);
                }
                let Some(i) = self.by_wheel() else {
                    return Told::default();
                };
                let step = self.setting(i).and_then(range).map_or(1.0, |r| r.step);
                let was = self.numbers(i)[0];
                let to = match self.tool.numbers[i].follows {
                    Follows::Reach | Follows::Larger => three_digits(was * 1.1_f64.powf(whole)),
                    _ => was + whole * step,
                };
                self.moved[i].typed = [None; 3];
                self.moved[i].before[0] = self.within(i, to);
            }
            Input::Lock(lock) => {
                if !self.press(lock) {
                    return refused("There is no axis to lock here");
                }
            }
            Input::Typed(slot, value) => {
                let Some((i, k)) = self.slots().get(slot).copied() else {
                    return refused("There is no such number");
                };
                if let Some(x) = value
                    && let Some(why) = self.setting(i).and_then(|s| refuses(s, x))
                {
                    return refused(why);
                }
                self.go_on();
                let was = self.is_local(i);
                let moved = &mut self.moved[i];
                moved.typed[k] = value;
                (moved.ball, moved.done) = (None, None);
                if self.tool.numbers[i].follows == Follows::Turn && self.is_local(i) != was {
                    // it goes by other axes now, and another one of those points toward the person
                    self.moved[i].about = None;
                    let about = self.turns_about(i);
                    self.moved[i].about = Some(about);
                    self.moved[i].typed = std::array::from_fn(|k| value.filter(|_| k == about));
                }
            }
            Input::Set(name, value) => {
                let Some(setting) = self.tool.command.inputs.iter().find(|s| s.id == name) else {
                    return refused(format!("{} has no setting {name}", self.tool.command.name));
                };
                if let Some(why) = setting.refuses(&value) {
                    return refused(why);
                }
                match self.tool.numbers.iter().position(|n| *n.input == *name) {
                    Some(i) => {
                        self.moved[i].done = None;
                        let all = value.list().unwrap_or(std::slice::from_ref(&value));
                        let many = self.tool.numbers[i].follows.many();
                        if all.len() != many {
                            let numbers = ["one number", "two numbers", "three numbers"][many - 1];
                            return refused(format!("{} takes {numbers} from the hand", setting.name));
                        }
                        for (typed, value) in self.moved[i].typed.iter_mut().zip(all) {
                            *typed = value.number();
                        }
                    }
                    None => self.set.set(&name, value),
                }
            }
            Input::Nudge(..) if self.draws() => {}
            Input::Nudge(way, fine) => self.nudge(way, fine),
            Input::Snap(landing) => self.snap = landing,
            Input::Rest(false) => self.rests = false,
            Input::Rest(true) => {
                self.rests = true;
                let from = self.tool.numbers.get(self.at).map_or(0.0, |n| n.from);
                if let Some(moved) = self.moved.get_mut(self.at) {
                    (moved.before, moved.typed, moved.ball) = ([from; 3], [None; 3], None);
                }
                (self.start, self.snap) = (self.last.at, None);
            }
            Input::Base(at) => (self.base, self.snap, self.rests) = (Some(at), None, false),
            Input::About(at) => {
                self.hold.middle = at;
                self.hold.given.set("about", at.into());
                (self.base, self.snap, self.rests) = (None, None, false);
                self.added.clear();
                self.grip = grip(camera, at, self.last.at);
            }
            Input::Add => {
                let Some(landing) = self.snap.as_ref().filter(|_| self.seeks().is_some()) else {
                    return refused("There is nothing to land on under the pointer");
                };
                if !self.has_added(landing, camera) {
                    self.added.push(landing.at);
                }
            }
            Input::Ball => {
                if self.follows() != Some(Follows::Turn) {
                    return refused("Only turning can go like a ball");
                }
                self.go_on();
                let moved = &mut self.moved[self.at];
                moved.ball = moved.ball.is_none().then_some(STILL);
                (moved.lock, moved.typed, moved.before) = (Lock::Free, [None; 3], [0.0; 3]);
            }
            Input::Through => {
                self.hold.through = true;
                self.set.set(UNTIL, THROUGH.into());
            }
            Input::Flip => match &mut self.drawing.side {
                Some(side) => *side = -*side,
                None => return refused("There is no line to turn round"),
            },
            Input::Arc => self.drawing.arc = !self.drawing.arc,
            Input::Back if matches!(self.follows(), Some(Follows::Drawn { free: false })) && self.drawing.back() => {}
            Input::Back => {
                let before = (0..self.at).rev().find(|i| self.next_by_hand(*i) == *i);
                let Some(before) = before else {
                    return self.take(Input::GiveUp, camera);
                };
                if self.at < self.moved.len() {
                    let from = Drag::new(
                        self.tool.clone(),
                        self.hold.clone(),
                        &Map::default(),
                        0,
                        camera,
                        self.last,
                    );
                    self.moved[self.at] = from.moved[self.at].clone();
                }
                self.moved[before].done = None;
                self.before = None;
                if matches!(
                    self.follows_of(before),
                    Some(Follows::Drawn { free: true } | Follows::Side)
                ) {
                    return self.take(Input::GiveUp, camera); // it was drawn in one go
                }
                if matches!(self.follows_of(before), Some(Follows::Drawn { .. })) {
                    self.drawing.back();
                }
                (self.at, self.start) = (before, self.last.at);
                (self.snap, self.base) = (None, None);
                self.added.clear();
            }
            // Enter closes the outline first
            Input::Keep if self.draws_points() => {
                if !self.drawing.close() {
                    return refused(match self.is_line() {
                        true => "A line needs two points: click where it ends",
                        false => "An outline needs three points: click them, and then the first one again",
                    });
                }
                return self.take(Input::Next, camera);
            }
            Input::Keep if self.is_empty() => {
                return Told {
                    refused: Some("The depth is 0, so nothing was cut".into()),
                    ..self.take(Input::GiveUp, camera)
                };
            }
            Input::Keep => {
                self.over = true;
                return Told {
                    end: Some(End::Kept(self.keeps())),
                    ask: self.ask(),
                    refused: None,
                };
            }
            Input::GiveUp => {
                self.over = true;
                if !self.tool.leaves {
                    return Told {
                        end: Some(End::GivenUp(self.number)),
                        ..Told::default()
                    };
                }
                for (moved, number) in self.moved.iter_mut().zip(&self.tool.numbers) {
                    (moved.before, moved.typed) = ([number.from; 3], [None; 3]);
                    (moved.ball, moved.done) = (None, None);
                }
                (self.start, self.snap) = (self.last.at, None);
                self.added.clear();
                return Told {
                    ask: self.ask(),
                    end: Some(End::Left),
                    refused: None,
                };
            }
        }
        self.told()
    }

    fn told(&mut self) -> Told {
        Told {
            ask: self.ask(),
            ..Told::default()
        }
    }

    /// What the next use remembers.
    fn keeps(&self) -> Map {
        let keeps = self.tool.keeps.iter().filter_map(|name| {
            let number = self.tool.numbers.iter().position(|n| n.input == *name);
            let value = match number {
                Some(i) => {
                    let setting = self.setting(i)?;
                    let mut value = self.value(setting);
                    if self.follows_of(i) == Some(Follows::In) {
                        value = value.number().unwrap_or_default().abs().into(); // the next one goes in again
                    }
                    // one that was not used waits as it was
                    let used = match self.tool.numbers[i] {
                        Number {
                            follows: Follows::Reach,
                            ..
                        } => self.counts(i),
                        number => number.key.is_none() || value.number() != Some(0.0),
                    };
                    if used { value } else { self.kept.get(name)?.clone() }
                }
                // it went through for where it began
                None if self.hold.through && *name == UNTIL && self.set.get(name)?.text() == Some(THROUGH) => {
                    self.kept.get(name)?.clone()
                }
                // the face it went up to is another part's
                None => self.set.get(name).filter(|v| v.text() != Some("face"))?.clone(),
            };
            Some(((*name).into(), value))
        });
        keeps.collect()
    }

    /// The outline goes with the pointer.
    fn draw(&mut self) {
        if !self.draws() {
            return;
        }
        let free = self.follows() == Some(Follows::Drawn { free: true });
        let to = match self.lands_at() {
            Some(to) => {
                let by = minus(to, self.hold.middle);
                [dot(by, self.hold.axis(0)), dot(by, self.hold.axis(1))]
            }
            None => self.on_plane(free),
        };
        self.drawing.goes(to, free.then(|| 2.0 * self.pixel()));
    }

    /// Where the pointer is on the plane it draws on.
    fn under_hand(&self) -> [f64; 2] {
        self.under(self.last.at)
    }

    fn under(&self, pointer: [f64; 2]) -> [f64; 2] {
        let [x, y, _] = self.seen.place(self.hold.middle);
        let by = self
            .seen
            .moved_across(self.hold.middle, self.hold.axis(2), [x, y], pointer);
        [dot(by, self.hold.axis(0)), dot(by, self.hold.axis(1))]
    }

    fn is_box(&self) -> bool {
        self.tool.always.contains(&("shape", "box")) || self.tool.numbers.iter().any(|n| n.input == "span")
    }

    /// The same, in round steps when it goes so.
    fn on_plane(&self, free: bool) -> [f64; 2] {
        let mut to = self.under_hand();
        if free {
            return to;
        }
        if let Some(last) = self.drawing.last().filter(|_| self.last.fine) {
            // straight on, or in even corners
            let [x, y] = [to[0] - last[0], to[1] - last[1]];
            let step = self.hold.snapping.angle.to_radians().max(1e-3);
            let (sin, cos) = ((y.atan2(x) / step).round() * step).sin_cos();
            let long = x * cos + y * sin;
            to = [last[0] + long * cos, last[1] + long * sin];
        } else {
            let step = if self.steps() {
                self.step(false)
            } else {
                self.seen.least_step(self.hold.middle)
            };
            to = to.map(|x| rounded(x, step));
        }
        to
    }

    /// How large a point of the screen is where it is held, about.
    fn pixel(&self) -> f64 {
        self.seen.half_at(self.hold.middle) / 500.0
    }

    /// The keys it has of its own.
    pub fn keys(&self) -> Vec<&'static str> {
        let numbers = self.tool.numbers.iter().filter_map(|n| n.key);
        let side = self.drawing.side.map(|_| "E");
        let arc = self.draws_points().then_some("A");
        let others = self.tool.keys.iter().map(|k| k.0).filter(|k| Some(*k) != arc);
        numbers.chain(others).chain(side).chain(arc).collect()
    }

    /// What this key turns on now: the setting's next choice, or on and off. Or the number it gives to the hand.
    pub fn key(&self, key: &str) -> Option<Input> {
        if key == "E" && self.drawing.side.is_some() {
            return Some(Input::Flip);
        }
        if key == "A" && self.draws_points() {
            return Some(Input::Arc);
        }
        let counts = |s: &&Setting| crate::strip::counts(self.tool.command.id, s, |id| self.setting_now(id));
        if let Some(i) = self.tool.numbers.iter().position(|n| n.key == Some(key)) {
            return self.setting(i).as_ref().filter(|s| counts(s)).map(|_| Input::Hand(i));
        }
        let (_, input, through) = self.tool.keys.iter().find(|(k, ..)| *k == key)?;
        let setting = self
            .tool
            .command
            .inputs
            .iter()
            .find(|s| *s.id == **input)
            .filter(counts)?;
        if let Some(i) = self.number_of(setting) {
            return Some(Input::Hand(i));
        }
        let now = self.value(setting);
        let next = match &setting.kind {
            Kind::Switch => Value::Bool(now != Value::Bool(true)),
            Kind::Choice(_) => {
                let at = through.iter().position(|c| Some(*c) == now.text()).map_or(0, |i| i + 1);
                (*through.get(at % through.len().max(1))?).into()
            }
            _ => return None,
        };
        Some(Input::Set(setting.id.clone(), next))
    }

    pub fn follows(&self) -> Option<Follows> {
        self.follows_of(self.at)
    }

    fn follows_of(&self, number: usize) -> Option<Follows> {
        self.tool.numbers.get(number).map(|n| n.follows)
    }

    fn setting(&self, number: usize) -> Option<&'static Setting> {
        let input = self.tool.numbers[number].input;
        self.tool.command.inputs.iter().find(|s| *s.id == *input)
    }

    fn within(&self, number: usize, x: f64) -> f64 {
        self.setting(number)
            .and_then(range)
            .map_or(x, |r| x.max(r.min).min(r.max))
    }

    /// A lock by its key. False when there is nothing to lock.
    fn press(&mut self, lock: Lock) -> bool {
        let (follows, first) = (self.follows(), self.hold.local);
        let Some(moved) = self.moved.get_mut(self.at) else {
            return false;
        };
        match (follows, lock) {
            (Some(Follows::Across), Lock::Axis(0 | 1) | Lock::Free) => {
                moved.lock = if moved.lock == lock { Lock::Free } else { lock };
            }
            (Some(Follows::Place | Follows::Turn | Follows::Times), _) => {
                // to turn in a plane is to turn about the axis across it; sizes are always along an object's own axes
                let lock = match lock {
                    Lock::Plane(i) if follows == Some(Follows::Turn) => Lock::Axis(i),
                    lock => lock,
                };
                (moved.lock, moved.local) = match () {
                    () if moved.lock != lock => (lock, first),
                    () if moved.local == first && follows != Some(Follows::Times) => (lock, !first),
                    () => (Lock::Free, first),
                };
                // other axes than those it was typed for
                (moved.typed, moved.ball) = ([None; 3], None);
            }
            _ => return false,
        }
        true
    }

    /// Whether it goes along the held axes: free of locks all go the same way, under the hand.
    fn is_local(&self, number: usize) -> bool {
        let moved = &self.moved[number];
        let free = moved.lock == Lock::Free && moved.typed.iter().all(Option::is_none);
        match self.tool.numbers[number].follows {
            Follows::Place | Follows::Turn => moved.local && !free,
            _ => false,
        }
    }

    /// The axis a part of a number goes along.
    fn axis(&self, number: usize, i: usize) -> V3 {
        match self.tool.numbers[number].follows {
            Follows::Place | Follows::Turn if !self.is_local(number) => column(&STILL, i),
            _ => self.hold.axis(i),
        }
    }

    /// Where the hand holds it now.
    fn held_at(&self) -> V3 {
        match self.follows() {
            Some(Follows::Place) => along(self.hold.middle, self.moved[self.at].before, 1.0),
            _ => self.hold.middle,
        }
    }

    /// Without a lock, the axis that points most toward the person: angles stay plain to read.
    fn turns_about(&self, number: usize) -> usize {
        let [_, _, back] = self.seen.axes();
        let much = |i: &usize| dot(self.axis(number, *i), back).abs();
        let most = || (0..3).max_by(|a, b| much(a).total_cmp(&much(b))).unwrap_or(2);
        match self.moved[number].lock {
            Lock::Axis(i) | Lock::Plane(i) => i,
            Lock::Free => self.moved[number].about.unwrap_or_else(most),
        }
    }

    /// Whether it goes in round steps, or lands on what is near.
    fn steps(&self) -> bool {
        self.last.steps != (self.hold.snapping.on && self.lands())
    }

    /// Whether what the hand does now is to land on things.
    fn lands(&self) -> bool {
        let snapping = &self.hold.snapping;
        match self.follows() {
            Some(Follows::Turn | Follows::Around(_)) => snapping.turns,
            Some(Follows::Times) => snapping.sizes,
            Some(Follows::Wheel | Follows::Reach | Follows::Larger) | None => false,
            Some(_) => snapping.moves,
        }
    }

    /// What it would land on, and the place it began from. None while it snaps to nothing.
    pub fn seeks(&self) -> Option<(Targets, V3)> {
        let from = self.base.unwrap_or(self.hold.middle);
        (self.steps() && self.lands()).then_some((self.hold.snapping.to, from))
    }

    /// The place near the pointer, whether it lands there or not.
    pub fn near(&self) -> Option<V3> {
        self.snap.as_ref().map(|l| l.at)
    }

    /// Where it lands: on what is near, or in the middle of all that was added.
    fn lands_at(&self) -> Option<V3> {
        self.seeks().filter(|_| !self.rests)?;
        if self
            .moved
            .get(self.at)
            .is_some_and(|m| m.typed.iter().any(Option::is_some))
        {
            return None; // it is where the typed number says
        }
        // the hand may still be on the last place that was added: it counts once
        let other = self.snap.as_ref().filter(|l| !self.has_added(l, &self.seen));
        let all = || self.added.iter().copied().chain(other.map(|l| l.at));
        let many = all().count();
        let sum = all().fold([0.0; 3], plus);
        (many > 0).then(|| if many == 1 { sum } else { sum.map(|x| x / many as f64) })
    }

    /// Whether this place was added already. On an edge or a face the pointer never finds the very same one again, so there it
    /// is how near they are seen.
    fn has_added(&self, landing: &Landing, camera: &Camera) -> bool {
        let seen = |at: V3| camera.place(at);
        let along = matches!(landing.target, Target::Edge | Target::Face | Target::Volume);
        self.added.iter().any(|a| {
            let [to, was] = [landing.at, *a].map(seen);
            long(minus(*a, landing.at)) < 1e-9 || along && (to[0] - was[0]).hypot(to[1] - was[1]) < SAME_PLACE
        })
    }

    /// The place of the held thing that lands there, as it stood when the tool began.
    fn base(&self, to: V3) -> V3 {
        let follows = self.follows();
        if let Some(base) = self.base {
            return base;
        }
        match follows {
            // what is nearest to it as the hand holds it now
            Some(Follows::Place) => {
                let come = self.come_in_all();
                let far = |b: &V3| long(minus(plus(*b, come), to));
                let all = self.hold.bases.iter().copied();
                // what is to stand on a face lands with its underside, or it would hang by a corner or sink in
                let under = self.stands_on().map(|up| {
                    let low = all.clone().map(|b| dot(b, up)).fold(f64::INFINITY, f64::min);
                    (up, low)
                });
                let all = all.filter(|b| under.is_none_or(|(up, low)| dot(*b, up) - low < 1e-6));
                all.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(self.hold.middle)
            }
            Some(Follows::Turn) => self.turned_base(to, self.axis(self.at, self.turns_about(self.at))),
            Some(Follows::Around(i)) => self.turned_base(to, self.hold.axis(i)),
            Some(Follows::Times) => {
                let goes = |i: usize| match self.moved[self.at].lock {
                    Lock::Free => true,
                    Lock::Axis(lock) => i == lock,
                    Lock::Plane(lock) => i != lock,
                };
                let part = |off: V3| [0, 1, 2].map(|i| if goes(i) { dot(off, self.hold.axis(i)) } else { 0.0 });
                let times = self.come_in_all()[0];
                self.nearest_base(
                    to,
                    |off| long(part(off)),
                    |off| {
                        let part = part(off);
                        (0..3).fold(off, |off, i| along(off, self.hold.axis(i), part[i] * (times - 1.0)))
                    },
                )
            }
            _ => self.hold.middle,
        }
    }

    /// The own up of what is moved, while it turns to stand on the face under the hand.
    fn stands_on(&self) -> Option<V3> {
        let turns = self.tool.command.inputs.iter().any(|s| *s.id == *FACING);
        self.snap.as_ref().filter(|_| turns && self.hold.snapping.align)?.out?;
        self.hold.stands.map(|[_, up]| up)
    }

    fn turned_base(&self, to: V3, about: V3) -> V3 {
        let (sin, cos) = self.come_in_all()[0].to_radians().sin_cos();
        let flat = |off: V3| along(off, about, -dot(off, about));
        self.nearest_base(
            to,
            |off| long(flat(off)),
            |off| {
                let (flat, side) = (flat(off), across(about, off));
                [0, 1, 2].map(|i| off[i] + flat[i] * (cos - 1.0) + side[i] * sin)
            },
        )
    }

    /// The base that is nearest to `to` as the hand holds it now. `lever` says how far one is from what stays where it is, `goes`
    /// where the hand has brought it, both from the middle on. What hardly moves can land nowhere, so it is left out.
    fn nearest_base(&self, to: V3, lever: impl Fn(V3) -> f64, goes: impl Fn(V3) -> V3) -> V3 {
        let off = |p: V3| minus(p, self.hold.middle);
        let bases = &self.hold.bases;
        let most = bases.iter().map(|b| lever(off(*b))).fold(0.0, f64::max);
        let far = |b: &V3| long(minus(goes(off(*b)), off(to)));
        let all = bases.iter().filter(|b| most > 1e-9 && lever(off(**b)) > 1e-3 * most);
        let best = all.min_by(|a, b| far(a).total_cmp(&far(b)));
        best.copied().unwrap_or(self.grip)
    }

    /// The number that lands it, as [`Drag::come_in_all`] has it. Of a size, one for each of the three.
    fn landed(&self) -> Option<V3> {
        let to = self.lands_at()?;
        // what lands back where an outline began says nothing: a small one is within reach of that
        if self.follows() == Some(Follows::Across) && long(minus(to, self.hold.middle)) < 1e-9 {
            return None;
        }
        let (hold, moved) = (&self.hold, &self.moved[self.at]);
        if moved.ball.is_some() {
            return None;
        }
        let base = self.base(to);
        let by = minus(to, base);
        let turned = |about: V3| {
            let [a, b] = [base, to].map(|p| {
                let off = minus(p, hold.middle);
                along(off, about, -dot(off, about))
            });
            let least = 1e-9 * long(by).max(1e-9);
            let angle = dot(about, across(a, b)).atan2(dot(a, b)).to_degrees();
            (long(a) > least && long(b) > least).then_some([angle, 0.0, 0.0])
        };
        Some(match self.follows()? {
            Follows::Place => {
                let lies = |axis: V3| along(by, axis, -dot(by, axis));
                let by = match moved.lock {
                    Lock::Free if hold.snapping.flat => {
                        lies(hold.plane.map_or(self.seen.axes()[2], |plane| column(&plane, 2)))
                    }
                    Lock::Free => by,
                    Lock::Axis(i) => {
                        let axis = self.axis(self.at, i);
                        axis.map(|a| a * dot(by, axis))
                    }
                    Lock::Plane(i) => lies(self.axis(self.at, i)),
                };
                by.map(|x| x + 0.0)
            }
            Follows::Turn => turned(self.axis(self.at, self.turns_about(self.at)))?,
            Follows::Around(i) => turned(hold.axis(i))?,
            Follows::Times => {
                let [was, now] = [base, to].map(|p| {
                    let off = minus(p, hold.middle);
                    [0, 1, 2].map(|i| dot(off, hold.axis(i)))
                });
                let one = |i: usize| now[i] / was[i];
                let all = |but: Option<usize>| {
                    let far = |p: V3| {
                        (0..3)
                            .filter(|i| Some(*i) != but)
                            .map(|i| p[i] * p[i])
                            .sum::<f64>()
                            .sqrt()
                    };
                    far(now) / far(was)
                };
                let times = match moved.lock {
                    Lock::Free => all(None),
                    // its origin goes one way and the rest of it another: as near as it comes
                    Lock::Axis(i) if let Some(goes) = self.goes_apart(base, i) => 1.0 + dot(by, goes) / dot(goes, goes),
                    Lock::Axis(i) => one(i),
                    Lock::Plane(i) => all(Some(i)),
                };
                // nothing is so near the middle that it could reach there
                if !(times.is_finite() && times.abs() < 1e6) {
                    return None;
                }
                [times; 3]
            }
            Follows::Out => [dot(by, hold.axis(2)), 0.0, 0.0],
            Follows::In => [-dot(by, hold.axis(2)), 0.0, 0.0],
            Follows::Along(i) => [dot(by, hold.axis(i.min(2))), 0.0, 0.0],
            Follows::Across => {
                let goes = |i: usize| i < 2 && (moved.lock == Lock::Free || moved.lock == Lock::Axis(i));
                std::array::from_fn(|i| if goes(i) { dot(by, hold.axis(i)) } else { 0.0 })
            }
            Follows::Apart if self.is_line() => {
                let to = plus(base, by);
                let off = minus(to, hold.middle);
                let on = [0, 1].map(|i| dot(off, hold.axis(i)));
                [2.0 * self.drawing.far_from(on), 0.0, 0.0]
            }
            Follows::Away | Follows::Apart => [long(by), 0.0, 0.0],
            Follows::Wheel | Follows::Reach | Follows::Larger | Follows::Drawn { .. } | Follows::Side => return None,
        })
    }

    /// How far a place goes when it gets one time bigger along an axis, if that is not along the held one.
    fn goes_apart(&self, base: V3, i: usize) -> Option<V3> {
        let origin = self.hold.apart.filter(|_| self.hold.given.get("about").is_some())?;
        let (world, own) = (STILL[i], self.hold.axis(i));
        let part = |from: V3, to: V3, axis: V3| axis.map(|a| a * dot(minus(to, from), axis));
        let goes = plus(part(self.hold.middle, origin, world), part(origin, base, own));
        (long(goes) > 1e-9).then_some(goes)
    }

    /// How a ball has turned under the hand.
    fn rolled(&self, before: &Turn) -> Turn {
        let part = if self.last.fine { 0.1 } else { 1.0 };
        let by = [0, 1].map(|i| (self.last.at[i] - self.start[i]) * 90.0 * part);
        let [right, up, back] = self.seen.axes();
        let view = flipped(&[right, up, back]);
        let seen = turned([-by[1], by[0], 0.0]);
        after(&after(&view, &after(&seen, &flipped(&view))), before)
    }

    /// Counts anew from here, from how far it has come.
    fn go_on(&mut self) {
        if self.at < self.moved.len() {
            if let Some(ball) = self.moved[self.at].ball {
                self.moved[self.at].ball = Some(self.rolled(&ball));
                self.start = self.last.at;
                return;
            }
            self.moved[self.at].before = self.come_in_all();
            if self.follows() == Some(Follows::Turn) {
                self.moved[self.at].about = Some(self.turns_about(self.at));
            }
        }
        self.start = self.last.at;
    }

    /// How far the hand has moved its number since it began to count, before steps. For a size: how many times it.
    fn come(&self, to: [f64; 2]) -> V3 {
        let (camera, at) = (&self.seen, self.hold.middle);
        let line = |at: V3, axis: V3| {
            // from where the number has brought it: there the hand holds it
            let from = along(at, axis, self.moved[self.at].before[0]);
            [camera.pulled_along(from, axis, self.start, to), 0.0, 0.0]
        };
        let [x, y, _] = camera.place(at);
        let turned = |about: V3| {
            // seen from beside, what turns goes to and fro: the hand goes with its near side
            let [right, up, back] = camera.axes();
            if dot(about, back).abs() < BESIDE {
                let goes = across(about, back);
                let (side, high) = (dot(goes, right), dot(goes, up));
                let by = (to[0] - self.start[0]) * side + (to[1] - self.start[1]) * high;
                return [(by / side.hypot(high) / NEAR_SIDE).to_degrees(), 0.0, 0.0];
            }
            let angle = |p: [f64; 2]| (p[1] - y).atan2(p[0] - x).to_degrees();
            let turned = (angle(to) - angle(self.start) + 540.0).rem_euclid(360.0) - 180.0;
            [turned * dot(about, back).signum(), 0.0, 0.0]
        };
        match self.follows() {
            Some(Follows::Out) => {
                let (axis, before) = (self.hold.axis(2), self.moved[self.at].before[0]);
                let from = along(at, axis, before);
                [camera.pulled_along(from, axis, self.start, to), 0.0, 0.0]
            }
            Some(Follows::In) => line(self.foot, self.hold.axis(2).map(|x| -x)),
            Some(Follows::Along(i)) => line(at, self.hold.axis(i.min(2))),
            Some(Follows::Across) => {
                let Moved { before, lock, .. } = self.moved[self.at];
                let from = along(along(at, self.hold.axis(0), before[0]), self.hold.axis(1), before[1]);
                let by = camera.moved_across(from, self.hold.axis(2), self.start, to);
                let goes = |i: usize| i < 2 && (lock == Lock::Free || lock == Lock::Axis(i));
                // with its middle where the hand began it grows both ways
                let ways = if self.last.middle && self.is_box() { 2.0 } else { 1.0 };
                std::array::from_fn(|i| {
                    if goes(i) {
                        ways * dot(by, self.hold.axis(i))
                    } else {
                        0.0
                    }
                })
            }
            Some(Follows::Place) => {
                let from = self.held_at();
                match self.moved[self.at].lock {
                    Lock::Free => match &self.hold.plane {
                        Some(plane) => camera.moved_across(from, column(plane, 2), self.start, to),
                        None => camera.moved(from, self.start, to),
                    },
                    Lock::Axis(i) => {
                        let axis = self.axis(self.at, i);
                        axis.map(|a| a * camera.moved_along(from, axis, self.start, to))
                    }
                    Lock::Plane(i) => camera.moved_across(from, self.axis(self.at, i), self.start, to),
                }
            }
            Some(Follows::Around(i)) => turned(self.hold.axis(i)),
            Some(Follows::Turn) => turned(self.axis(self.at, self.turns_about(self.at))),
            Some(Follows::Times) => {
                // how much farther from the middle than at first; across the middle it mirrors
                let (was, now) = ([self.start[0] - x, self.start[1] - y], [to[0] - x, to[1] - y]);
                let mirrors = was[0] * now[0] + was[1] * now[1] < 0.0;
                let times = now[0].hypot(now[1]) / was[0].hypot(was[1]).max(1e-3);
                [if mirrors { -times } else { times }; 3]
            }
            Some(Follows::Away) => {
                let far = |p: [f64; 2]| (p[0] - x).hypot(p[1] - y);
                [(far(to) - far(self.start)) * camera.half_at(at), 0.0, 0.0]
            }
            // the hand holds the side of it
            Some(Follows::Apart) if self.is_line() => {
                let [now, was] = [to, self.start].map(|p| self.drawing.far_from(self.under(p)));
                [2.0 * (now - was), 0.0, 0.0]
            }
            Some(Follows::Apart) => {
                let [x, y] = [0, 1].map(|i| to[i] - self.start[i]);
                [x.hypot(y) * camera.half_at(at), 0.0, 0.0]
            }
            Some(Follows::Wheel | Follows::Reach | Follows::Larger | Follows::Drawn { .. } | Follows::Side) | None => {
                [0.0; 3]
            }
        }
    }

    fn come_in_all(&self) -> V3 {
        let come = self.come(self.last.at);
        // while an outline is drawn Shift means even sides
        let part = if self.last.fine && self.follows() != Some(Follows::Across) {
            0.1
        } else {
            1.0
        };
        let before = self.moved[self.at].before;
        [0, 1, 2].map(|k| match self.follows() {
            Some(Follows::Times) => before[k] * (1.0 + (come[k] - 1.0) * part),
            Some(Follows::Place) => before[k] + come[k] * part,
            // what lies past the end of what is allowed isn't kept, so turning back is felt at once
            _ => self.within(self.at, before[k] + come[k] * part),
        })
    }

    /// From one round step to the next. Lengths go by how much is seen, as the grid does.
    fn step(&self, fine: bool) -> f64 {
        match (self.follows(), fine) {
            (Some(Follows::Around(_) | Follows::Turn), false) => self.hold.snapping.angle,
            (Some(Follows::Around(_) | Follows::Turn), true) => self.hold.snapping.angle / 5.0,
            (follows, fine) => {
                let step = match follows {
                    Some(Follows::Times) => 0.1,
                    _ if self.hold.snapping.length > 0.0 => self.hold.snapping.length,
                    _ => self.seen.round_step(self.held_at()),
                };
                step * if fine { 0.1 } else { 1.0 }
            }
        }
    }

    fn nudge(&mut self, [side, up]: [f64; 2], fine: bool) {
        let Some(follows) = self.follows() else { return };
        self.go_on();
        let step = self.step(fine);
        let mut by = [(side + up) * step, 0.0, 0.0];
        if matches!(follows, Follows::Place | Follows::Across) {
            // the axis that lies most that way
            let [right, high, _] = self.seen.axes();
            let to = if side != 0.0 { right } else { high };
            let much = |i: &usize| dot(self.axis(self.at, *i), to);
            let free = match self.moved[self.at].lock {
                Lock::Axis(i) if follows == Follows::Across => vec![i],
                _ => self.parts_of(self.at),
            };
            let best = free.into_iter().max_by(|a, b| much(a).abs().total_cmp(&much(b).abs()));
            let best = best.expect("at least one is free");
            let far = by[0] * if much(&best) < 0.0 { -1.0 } else { 1.0 };
            by = match follows {
                Follows::Place => self.axis(self.at, best).map(|a| a * far),
                _ => std::array::from_fn(|k| if k == best { far } else { 0.0 }),
            };
        }
        let before = along(self.moved[self.at].before, by, 1.0);
        self.moved[self.at].before = match follows {
            Follows::Place | Follows::Times => before,
            _ => before.map(|x| self.within(self.at, x)),
        };
    }

    /// Which parts of a number a person can type.
    fn parts_of(&self, number: usize) -> Vec<usize> {
        let follows = self.tool.numbers[number].follows;
        match (follows, self.moved[number].lock) {
            (Follows::Turn, _) => vec![self.turns_about(number)],
            (Follows::Place | Follows::Times, Lock::Axis(i)) => vec![i],
            (Follows::Place | Follows::Times, Lock::Plane(not)) => (0..3).filter(|i| *i != not).collect(),
            _ => (0..follows.many()).collect(),
        }
    }

    /// The numbers a person can type, by the number of the tool and which part of it: the one that moves now first.
    pub fn slots(&self) -> Vec<(usize, usize)> {
        let all = 0..self.moved.len();
        let order = all
            .clone()
            .filter(|i| *i == self.at)
            .chain(all.filter(|i| *i != self.at));
        let asleep = |i: &usize| self.tool.numbers[*i].follows == Follows::Reach && !self.counts(*i);
        order
            .filter(|i| !asleep(i))
            .flat_map(|i| self.parts_of(i).into_iter().map(move |k| (i, k)))
            .collect()
    }

    /// The lock of the number that moves now, and whether that is along the held axes in place of the world's.
    pub fn lock(&self) -> (Lock, bool) {
        let moved = self.moved.get(self.at);
        moved.map_or((Lock::Free, false), |m| (m.lock, self.is_local(self.at)))
    }

    /// A number as it is now: typed, or by the hand in round steps.
    pub fn numbers(&self, number: usize) -> Vec<f64> {
        let (moved, tool) = (&self.moved[number], self.tool.numbers[number]);
        let follows = tool.follows;
        let by_hand = number == self.at;
        if let Some(done) = moved.done.as_ref().filter(|_| !by_hand) {
            return done.clone();
        }
        if let Some(ball) = moved.ball {
            let turn = if by_hand { self.rolled(&ball) } else { ball };
            return Rotation::of(&turn).map(|x| round_to(x, 1e-4) + 0.0).into();
        }
        // what lands is not rounded: it is there to the last digit
        let landed = self
            .landed()
            .filter(|_| by_hand && moved.typed.iter().all(Option::is_none));
        let is_landed = landed.is_some();
        let come = landed.unwrap_or_else(|| if by_hand { self.come_in_all() } else { moved.before });
        let step = match follows {
            _ if is_landed => 0.0,
            _ if by_hand && self.steps() => self.step(self.last.fine && follows != Follows::Across),
            Follows::Around(_) | Follows::Turn | Follows::Times => 1e-4,
            Follows::Place => self.seen.least_step(self.held_at()),
            _ => self.seen.least_step(self.hold.middle),
        };
        if matches!(follows, Follows::Place | Follows::Turn | Follows::Times) {
            let parts = self.parts_of(number);
            let typed = moved.typed.iter().any(Option::is_some);
            // one size is for all sides
            let only = moved.typed.iter().flatten().count() == 1 && follows == Follows::Times;
            let all = parts.first().filter(|_| only).and_then(|k| moved.typed[*k]);
            // round along the lines of the work plane, so that it stays in it
            let in_plane = self
                .hold
                .plane
                .filter(|_| follows == Follows::Place && moved.lock == Lock::Free);
            let come = match in_plane.filter(|_| !is_landed && !typed) {
                Some(plane) => {
                    let own = way(&flipped(&plane), come);
                    way(
                        &plane,
                        [0, 1, 2].map(|i| if i < 2 { rounded(own[i], step) } else { 0.0 }),
                    )
                }
                None => come,
            };
            let on_grid = self.hold.snapping.grid && by_hand && self.steps() && !is_landed;
            let place = |i: usize| {
                let axis = self.axis(number, i);
                let (by, from) = (dot(come, axis), dot(self.hold.middle, axis));
                match () {
                    () if in_plane.is_some() => by,
                    () if on_grid => rounded(from + by, step) - from,
                    () => rounded(by, step),
                }
            };
            let one = |i: usize| match () {
                () if !parts.contains(&i) => tool.from,
                () if typed => moved.typed[i].or(all).unwrap_or(tool.from),
                () if follows == Follows::Place => place(i) + 0.0,
                () => rounded(come[0], step) + 0.0,
            };
            return (0..3).map(one).collect();
        }
        let one = |k: usize| {
            let x = match follows {
                Follows::Wheel | Follows::Reach | Follows::Larger => come[k],
                // a step that would leave nothing of a small outline is too coarse for it
                Follows::Across if rounded(come[k], step) == 0.0 && come[k].abs() > 4.0 * self.pixel() => {
                    rounded(come[k], self.seen.least_step(self.hold.middle))
                }
                _ => rounded(come[k], step),
            };
            moved.typed[k].unwrap_or_else(|| self.within(number, x) + 0.0) // no minus zero
        };
        let mut all: Vec<f64> = (0..follows.many()).map(one).collect();
        if follows == Follows::Across && by_hand && self.last.fine && moved.lock == Lock::Free {
            // what is typed for one counts for both
            let typed = moved.typed.iter().flatten().next().map(|x| x.abs());
            let most = typed.unwrap_or(all[0].abs().max(all[1].abs()));
            for (x, typed) in all.iter_mut().zip(moved.typed) {
                *x = typed.unwrap_or(most.copysign(*x));
            }
        }
        all
    }

    fn value(&self, setting: &Setting) -> Value {
        if let Some((_, always)) = self.tool.always.iter().find(|(name, _)| **name == *setting.id) {
            return (*always).into();
        }
        if self.tool.numbers.iter().any(|n| n.follows == Follows::Across) {
            // Alt turns it round: a box goes on from its middle, a circle from its rim
            match &*setting.id {
                CENTERED => return (self.from_middle && self.is_box()).into(),
                ACROSS => return (self.from_middle && !self.is_box()).into(),
                _ => {}
            }
        }
        if let Some(i) = self.tool.numbers.iter().position(|n| *n.input == *setting.id) {
            let follows = self.tool.numbers[i].follows;
            if follows.draws() {
                let free = follows == Follows::Drawn { free: true };
                return self.drawing.value(free).unwrap_or("".into());
            }
            let whole = range(setting).is_some_and(|r| r.whole);
            let one = |x: f64| {
                if whole {
                    Value::Int(x.round() as i64)
                } else {
                    Value::Real(x)
                }
            };
            let by = if self.hold.origins.len() == 1 {
                self.went(i)
            } else {
                self.numbers(i)
            };
            let by: Vec<Value> = by.into_iter().map(one).collect();
            return match &setting.kind {
                Kind::Numbers(_) => {
                    // the rest of them as the setting has them
                    let usual = setting
                        .default
                        .list()
                        .unwrap_or_default()
                        .iter()
                        .skip(by.len())
                        .cloned();
                    Value::List(by.iter().cloned().chain(usual).collect())
                }
                _ => by[0].clone(),
            };
        }
        let sizes = |i: usize| self.tool.numbers[i].follows == Follows::Times;
        let held = || (0..self.moved.len()).any(|i| self.is_local(i) || sizes(i));
        match (&*setting.id, self.hold.speaks) {
            (ORIENTATION, speaks) if held() => {
                return match speaks {
                    Speaks::Own if self.hold.apart.is_some() && !self.is_local(self.at) => "GLOBAL",
                    Speaks::Own => "LOCAL",
                    Speaks::These(_) => "AXES",
                    Speaks::Gimbal => "GIMBAL",
                }
                .into();
            }
            (AXES, Speaks::These(degrees)) if held() => return degrees.into(),
            (FACING, _) => return self.facing().map_or(Value::Null, |(way, _)| way.into()),
            // one object turns about its origin, so that the numbers of the step are where that goes
            (BASE, _) => {
                return self.facing().map_or(Value::Null, |(_, base)| match self.hold.stands {
                    Some([origin, _]) if self.hold.origins.len() == 1 => origin.into(),
                    _ => base.into(),
                });
            }
            _ => {}
        }
        let given = self.set.get(&setting.id).or_else(|| self.hold.given.get(&setting.id));
        given.unwrap_or(&setting.default).clone()
    }

    /// A number as a person reads it. What turns to stand on a face goes on turning about the place that lands, so its origin goes
    /// elsewhere than the tool moves it: what counts is where the origin comes to.
    pub fn went(&self, number: usize) -> Vec<f64> {
        let by = self.numbers(number);
        let turns = self.tool.command.inputs.iter().any(|s| *s.id == *FACING);
        let place = turns && number == self.at && self.follows() == Some(Follows::Place);
        let (true, Some((facing, base)), Some([origin, up])) = (place, self.facing(), self.hold.stands) else {
            return by;
        };
        let off = minus(origin, base);
        let turned = minus(way(&onto(up, facing), off), off);
        (0..3).map(|i| by[i] + dot(turned, self.axis(number, i))).collect()
    }

    /// Which way what is moved turns to stand on what it lands on, and the place it turns about.
    fn facing(&self) -> Option<(V3, V3)> {
        let to = self.lands_at().filter(|_| self.hold.snapping.align)?;
        let out = self.snap.as_ref()?.out?;
        let free = self.moved[self.at].typed.iter().all(Option::is_none);
        free.then(|| (out, self.base(to)))
    }

    /// Whether there is anything to do yet: an outline without a surface is none.
    fn has_begun(&self) -> bool {
        (0..self.moved.len()).all(|i| match self.tool.numbers[i].follows {
            // one with a key may stay as it is
            Follows::Across if self.tool.numbers[i].key.is_some() => true,
            Follows::Across if self.is_box() => self.numbers(i).iter().all(|x| *x != 0.0),
            Follows::Across => self.numbers(i).iter().any(|x| *x != 0.0),
            Follows::Drawn { free } => self.drawing.value(free).is_some(),
            Follows::Side => self.drawing.value(false).is_some(),
            _ => true,
        })
    }

    fn ask(&mut self) -> Option<Ask> {
        if self.follows() == Some(Follows::Across) {
            self.from_middle = self.last.middle;
        }
        if !self.has_begun() {
            return None;
        }
        let mut args = Map::default();
        for setting in &self.tool.command.inputs {
            let value = self.value(setting);
            let always = self.tool.always.iter().any(|(name, _)| **name == *setting.id);
            if value != setting.default || always || self.hold.given.get(&setting.id).is_some() {
                args.set(&setting.id, value);
            }
        }
        if self.asked.as_ref() == Some(&args) {
            return None;
        }
        self.asked = Some(args.clone());
        Some(Ask {
            id: self.tool.command.id.into(),
            args: Args(args),
            drag: Some(self.number),
        })
    }

    pub fn strip(&self) -> Strip {
        let command = self.tool.command;
        let shown = command
            .inputs
            .iter()
            .filter(|s| self.hold.given.get(&s.id).is_none() || self.number_of(s).is_some())
            .filter(|s| ![AXES, FACING, BASE].contains(&&*s.id))
            .filter(|s| {
                self.drawing.side.is_none() || !["turn", "corner", "band", "lift", "taper", "wedge"].contains(&&*s.id)
            })
            .filter(|s| *s.id != *"wrap" || self.hold.round.is_some())
            .filter(|s| !self.tool.always.iter().any(|(id, _)| **id == *s.id));
        let control = |s: &Setting| {
            let number = self.number_of(s);
            Control {
                setting: s.clone(),
                value: self.value(s),
                key: self
                    .tool
                    .keys
                    .iter()
                    .find(|(_, input, _)| **input == *s.id)
                    .map(|(key, ..)| *key)
                    .or(number.and_then(|i| self.tool.numbers[i].key)),
                moves: number == Some(self.at),
                typed: number.is_some_and(|i| self.moved[i].typed.iter().any(Option::is_some)),
            }
        };
        Strip {
            of: Of::Drag,
            title: command.name.into(),
            controls: shown
                .filter(|s| !orrastra_core::names_things(s))
                .filter(|s| crate::strip::counts(command.id, s, |id| self.setting_now(id)))
                .map(control)
                .collect(),
        }
    }

    pub fn setting_now(&self, id: &str) -> Option<Value> {
        let setting = self.tool.command.inputs.iter().find(|s| *s.id == *id)?;
        Some(self.value(setting))
    }

    fn number_of(&self, setting: &Setting) -> Option<usize> {
        self.tool.numbers.iter().position(|n| *n.input == *setting.id)
    }

    /// What cuts: its outline on the face, its walls and its floor.
    fn outline(&self) -> Vec<Guide> {
        const ROUND: u32 = 64;
        const WALLS: usize = 12; // the most lines along its walls
        let named = |name: &str| self.setting_now(name);
        let number = |name: &str| named(name).and_then(|v| v.number()).unwrap_or_default();
        let is = |name: &str| named(name) == Some(true.into());
        let text = |name: &str| named(name).and_then(|v| v.text().map(Name::from)).unwrap_or_default();
        let shape = text("shape");
        let size = named("size").and_then(|v| v.numbers::<2>()).unwrap_or_default();
        let mut middle = [0.0; 2];
        let mut open = false;
        let mut holes: Vec<Vec<[f64; 2]>> = vec![];
        let points: Vec<[f64; 2]> = match &*shape {
            "circle" | "ngon" => {
                let r = match (is(ACROSS), is(CENTERED)) {
                    (true, _) => {
                        middle = size.map(|x| 0.5 * x);
                        0.5 * size[0].hypot(size[1])
                    }
                    (_, true) => 0.5 * size[0],
                    _ => size[0].hypot(size[1]),
                };
                let n = if *shape == *"ngon" {
                    number("sides") as u32
                } else {
                    ROUND
                };
                let at = |i: u32| (f64::from(i) / f64::from(n.max(3)) * std::f64::consts::TAU).sin_cos();
                (0..n.max(3)).map(at).map(|(sin, cos)| [-r * sin, r * cos]).collect()
            }
            "box" => {
                let half = size.map(|x| 0.5 * x);
                if !is(CENTERED) {
                    middle = half;
                }
                [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
                    .map(|[x, y]| [x * half[0], y * half[1]])
                    .into()
            }
            _ => {
                let drawn = self.tool.numbers.iter().find(|n| n.follows.draws());
                let pieces = |line: &[LinePoint]| in_pieces(line, std::f64::consts::TAU / f64::from(ROUND));
                let points = match drawn {
                    Some(n) => {
                        open = self.is_line() || !self.drawing.is_closed() && n.follows != Follows::Side;
                        pieces(&self.drawing.points(n.follows == Follows::Drawn { free: true }))
                    }
                    None => {
                        let all = Value::read(&text("points")).ok();
                        let lines = all.as_ref().and_then(Value::outline).unwrap_or_default();
                        let number = |p: &OutlinePoint| [p.at[0], p.at[1], p.bend];
                        let mut lines = lines
                            .iter()
                            .map(|line| pieces(&line.iter().map(number).collect::<Vec<_>>()));
                        let first = lines.next().unwrap_or_default();
                        holes = lines.collect();
                        first
                    }
                };
                let end = |k: usize, f: fn(f64, f64) -> f64| {
                    let all = points.iter().chain(holes.iter().flatten()).map(|p| p[k]);
                    all.reduce(f).unwrap_or(0.0)
                };
                middle = [0, 1].map(|k| 0.5 * (end(k, f64::min) + end(k, f64::max)));
                let less = |p: [f64; 2]| [p[0] - middle[0], p[1] - middle[1]];
                holes.iter_mut().flatten().for_each(|p| *p = less(*p));
                points.into_iter().map(less).collect()
            }
        };
        let (sin, cos) = number("turn").to_radians().sin_cos();
        let wrap = self.hold.round.filter(|_| is("wrap") || &*text("mode") == "face");
        // so far in from the face
        let place = |[x, y]: [f64; 2], deep: f64| {
            let (u, v, out) = (self.hold.axis(0), self.hold.axis(1), self.hold.axis(2));
            let on = [middle[0] + x * cos - y * sin, middle[1] + x * sin + y * cos];
            let flat = along(along(self.hold.middle, u, on[0]), v, on[1]);
            let Some((way, radius)) = wrap else {
                return along(flat, out, -deep);
            };
            let far = dot(minus(flat, self.hold.middle), way);
            let (sin, cos) = (far / radius).sin_cos();
            let goes = (radius - deep) * sin - far;
            along(along(flat, way, goes), out, (radius - deep) * cos - radius)
        };
        let way = Name::from(way_of(&text("mode"), &text("until"), number("depth")));
        let line = |ends: [V3; 2], far: bool| Guide::Cutter {
            ends,
            way: way.clone(),
            far,
        };
        // a band has two lines
        let band = if open { 0.0 } else { number("band") };
        let around = |points: &[V3], far: bool| -> Vec<Guide> {
            let next = points.iter().cycle().skip(1);
            let lines = points.iter().zip(next).map(|(a, b)| line([*a, *b], far));
            lines.take(points.len() - usize::from(open).min(points.len())).collect()
        };
        // drawn it has a floor. Above 0 it lies in the part
        let depth = number("depth")
            * if ["add", "make"].contains(&&*text("mode")) {
                -1.0
            } else {
                1.0
            };
        let floor = match &*text("until") {
            _ if self.draws() && self.follows() != Some(Follows::Side) => None,
            _ if &*text("mode") == "face" => None,
            "through" => Some(self.hold.deep),
            "wall" | "face" => None, // only the scene knows how deep that is
            _ => Some(depth),
        };
        // the floor of walls that lean is smaller or larger, and one that slopes is deeper on one side
        let (narrows, wedge) = (number("taper").to_radians().tan(), number("wedge"));
        let (axis, sign) = match &*text("wedge_side") {
            "+y" => (1, 1.0),
            "-x" => (0, -1.0),
            "-y" => (1, -1.0),
            _ => (0, 1.0),
        };
        let on = points.iter().map(|p| sign * p[axis]);
        let [low, high] = on.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)]);
        let down = |line: &[[f64; 2]], depth: f64, wedge: f64| -> Vec<V3> {
            let ends = [depth, depth + wedge].map(|deep| match narrows == 0.0 {
                true => Some(line.to_vec()),
                false => beside(line, -narrows * deep * floor.map_or(1.0, f64::signum)),
            });
            let [Some(near), Some(far)] = ends else { return vec![] };
            let all = near.iter().zip(&far).zip(line);
            all.map(|((a, b), p)| {
                let share = (sign * p[axis] - low) / (high - low).max(1e-12);
                let at = [0, 1].map(|k| a[k] + share * (b[k] - a[k]));
                place(at, depth + share * wedge)
            })
            .collect()
        };
        let mut all = vec![];
        for (i, points) in std::iter::once(points).chain(holes).enumerate() {
            // a hole goes the other way
            let band = if i == 0 { band } else { -band };
            let [one, other] = match &*text("band_side") {
                _ if band == 0.0 => [Some(points), None],
                "middle" => [0.5 * band, -0.5 * band].map(|by| beside(&points, by)),
                side => {
                    let other = beside(&points, if side == "outside" { band } else { -band });
                    [Some(points), other]
                }
            };
            let lines = [one, other].map(Option::unwrap_or_default);
            let on_face = |line: &Vec<[f64; 2]>| line.iter().map(|p| place(*p, 0.0)).collect::<Vec<V3>>();
            lines.iter().for_each(|line| all.extend(around(&on_face(line), false)));
            let Some(floor) = floor else { continue };
            let slopes = if *text("until") == *"through" {
                0.0
            } else {
                wedge * floor.signum()
            };
            if *text("until") == *"both" {
                all.extend(around(&down(&lines[0], -floor, 0.0), true));
            }
            let [below, under] = lines.each_ref().map(|line| down(line, floor, slopes));
            all.extend(around(&below, true));
            all.extend(around(&under, true));
            let points = on_face(&lines[0]);
            let every = points.len().div_ceil(WALLS).max(1);
            all.extend(
                points
                    .iter()
                    .zip(&below)
                    .step_by(every)
                    .map(|(a, b)| line([*a, *b], true)),
            );
        }
        if let Some(floor) = floor.filter(|_| self.follows() == Some(Follows::In)) {
            all.push(line([0.0, floor].map(|deep| place([0.0; 2], deep)), false));
        }
        all
    }

    /// What helps to see what the hand does.
    pub fn guides(&self) -> Vec<Guide> {
        let cuts = self.tool.command.id == "draw_cut";
        let Some(number) = self.tool.numbers.get(self.at) else {
            return if cuts { self.outline() } else { vec![] };
        };
        let (by, middle) = (self.numbers(self.at), self.hold.middle);
        let mut all = match number.follows {
            _ if cuts => self.outline(),
            Follows::Out => vec![Guide::Line([middle, along(middle, self.hold.axis(2), by[0])])],
            Follows::Along(i) => vec![Guide::Line([middle, along(middle, self.hold.axis(i.min(2)), by[0])])],
            Follows::Across => {
                let [a, b] = [0, 1].map(|k| along(middle, self.hold.axis(k), by[k]));
                let end = along(a, self.hold.axis(1), by[1]);
                [[a, end], [b, end], [middle, b], [middle, a]].map(Guide::Line).into()
            }
            Follows::Place | Follows::Turn | Follows::Times => {
                let lines: Vec<usize> = match self.moved[self.at].lock {
                    Lock::Free => vec![],
                    Lock::Axis(i) => vec![i],
                    Lock::Plane(not) => (0..3).filter(|i| *i != not).collect(),
                };
                let guide = |axis: usize| Guide::Axis {
                    at: middle,
                    way: self.axis(self.at, axis),
                    axis,
                };
                let lines = lines.into_iter().map(guide);
                let arm = (number.follows != Follows::Place).then_some(Guide::Arm(middle));
                lines.chain(arm).collect()
            }
            _ => vec![],
        };
        if let Some(reach) = self.reach() {
            let about = self.hold.origins.iter().take(RINGS);
            all.extend(about.map(|at| Guide::Reach(*at, reach)));
        }
        if let Some(landing) = self.snap.as_ref().filter(|_| self.rests) {
            all.push(Guide::Landing(landing.clone()));
        }
        if let Some(to) = self.lands_at() {
            if let Some(landing) = &self.snap {
                all.push(Guide::Landing(landing.clone()));
            }
            if number.follows == Follows::Place {
                // where the place that lands is with these numbers
                let come = (0..3).fold([0.0; 3], |come, i| along(come, self.axis(self.at, i), by[i]));
                let is = plus(self.base(to), come);
                if long(minus(is, to)) > 1e-3 * self.seen.half_at(to) {
                    all.extend([Guide::Beside([to, is]), Guide::Base(is)]);
                }
            }
        }
        all
    }
}

/// To whole steps. 0: as it is.
fn rounded(x: f64, step: f64) -> f64 {
    if step > 0.0 { round_to(x, step) } else { x }
}

/// The place in the world that the pointer holds, as deep in the view as what the tool has hold of.
fn grip(camera: &Camera, middle: V3, at: [f64; 2]) -> V3 {
    let [_, _, far] = camera.place(middle);
    camera.point(at, far)
}

fn refused(why: impl Into<String>) -> Told {
    Told {
        refused: Some(why.into()),
        ..Told::default()
    }
}

/// Of one number of a setting that may have several.
fn refuses(setting: &Setting, x: f64) -> Option<String> {
    let value = match &setting.kind {
        Kind::Numbers(_) => Value::List(vec![x.into(); setting.default.list().map_or(3, <[Value]>::len)].into()),
        _ if x.fract() == 0.0 => Value::Int(x as i64),
        _ => x.into(),
    };
    setting.refuses(&value)
}
