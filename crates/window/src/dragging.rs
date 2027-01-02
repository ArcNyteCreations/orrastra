// SPDX-License-Identifier: GPL-3.0-or-later
//! The hand and the keys while a tool runs in the 3D view. This is the same for all tools: what each one does with its numbers is
//! in [`Drag`].

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use orrastra_core::{
    Args, Ask, Axes, Camera, Kept, Pivot, Pointer, PreferenceChange, SHAPE, Targets, command, cutter_of, nearby,
};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Map, Name, Scene, Units, Value, flipped};
use orrastra_tools::{ALONE, Around, Drag, End, Follows, Guide, Held, Hold, Input, Let, Lock, Tool, tool};
use orrastra_ui::{Button, Color, Cursor, Entry, Face, Id, Quad, Rect, Ui, Unit, reckon, rect, theme as t};
use orrastra_view::Parts;

use crate::Inside;
use crate::cutting::draws_face;
use crate::left::Left;
use crate::looping::loop_says;
use crate::overlays::{X, Y, Z, line_on_screen, on_screen};
use crate::repeating::Next;
use crate::sectioning::section_says;
use crate::side::shown_unit;
use crate::snapping::{Among, Seeks, WAITS, landing_mark, name_of};
use crate::view::pointer;

const LETTERS: [&str; 3] = ["X", "Y", "Z"];

/// What works on whole objects, and can go on with one another.
const OF_OBJECTS: [&str; 3] = ["move", "rotate", "scale"];

/// The same for their origins alone, in the same order. An origin has no size.
const OF_ORIGINS: [Option<&str>; 3] = [Some("move_origin"), Some("rotate_origin"), None];

/// The same for the part of a sculpt that its mask leaves free.
const OF_PARTS: [&str; 3] = ["sculpt_move", "sculpt_rotate", "sculpt_scale"];

/// What this tool is for whole objects, when it is one of theirs, of their origins or of a part.
fn for_objects(id: &str) -> Option<&'static str> {
    let at = OF_OBJECTS
        .iter()
        .zip(OF_ORIGINS.into_iter().zip(OF_PARTS))
        .position(|(a, (b, c))| *a == id || b == Some(id) || c == id);
    at.map(|i| OF_OBJECTS[i])
}

/// A tool that runs.
pub(crate) struct Running {
    pub drag: Drag,
    /// Those it began with.
    axes: Axes,
    /// Whether the mouse was in the view yet. From a button it comes from outside, and the drag starts where it comes in.
    pub inside: bool,
    /// Where the view looked from when the tool went on last, and where it was in the window.
    seen: Option<(Camera, Rect)>,
    /// Began with a button held down: it ends when that is let go of.
    pub pressed: bool,
    pub typing: Typing,
    /// A letter after a number was taken for a key, but a unit can begin with it: I, and then the N of inches.
    begun: Option<Box<Begun>>,
    /// What it works on, with all it holds.
    pub(crate) held: Arc<HashSet<Name>>,
    /// The scene as it was when it took hold of them.
    began: Option<(Scene, Time)>,
    /// What goes along within this reach, and what is held.
    along: Option<(f64, Arc<HashSet<Name>>)>,
    /// The next click says which place lands, or what it turns about.
    chooses: Option<Chooses>,
    /// It is done, but what lies under the pointer isn't known yet: from there and since then.
    waits: Option<Waits>,
    /// Where the mouse went down on an arrow or a ring. Let go of there, a number can be typed for it.
    taken: Option<[f32; 2]>,
    /// Shift was down when it began, to drag a copy: until it is let go of it doesn't make the hand slower.
    shift: bool,
    /// The view as it was, for a tool that draws: what it makes is not there to land on.
    pub stands: Option<Parts>,
    /// The hand doesn't move it: it hasn't gone far enough yet, or the number is typed.
    still: bool,
    /// The key that lets a part go alone is down.
    lent: Option<Held>,
    /// The face the cut is to go up to, while it is being found.
    pub up_to: Option<Receiver<Option<(Name, Value)>>>,
}

/// How it was before that letter.
struct Begun {
    drag: Drag,
    typing: Typing,
    letter: char,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Chooses {
    Base,
    Pivot,
}

#[derive(Clone, Copy)]
struct Waits {
    /// Enter ends it. A click goes on to the next number, if there is one.
    ends: bool,
    mouse: [f32; 2],
    pointer: Pointer,
    since: f64,
}

/// Numbers typed while a tool runs, one for each place in [`Drag::slots`].
#[derive(Clone, Default)]
pub(crate) struct Typing {
    all: Vec<Number>,
    at: usize,
    /// What the tool was told of them.
    told: Vec<Option<f64>>,
}

#[derive(Clone, Default)]
struct Number {
    text: String,
    minus: bool,
    /// One divided by it.
    under: bool,
    /// After `=` or `*` every sign is part of the text, so sums can be typed.
    sums: bool,
    /// What it said when it last made sense.
    value: Option<f64>,
}

impl Number {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && !self.minus && !self.under && !self.sums
    }

    fn add(&mut self, c: char) {
        match c {
            _ if self.sums => self.text.push(c),
            '=' => self.sums = true,
            '*' if self.text.is_empty() => self.sums = true,
            '-' => self.minus = !self.minus,
            '/' => self.under = !self.under,
            _ => self.text.push(c),
        }
    }

    fn work_out(&mut self, unit: &Unit) {
        if self.text.is_empty() {
            self.value = None;
        } else if let Some(x) = self.read(unit) {
            self.value = Some(x);
        }
    }

    fn read(&self, unit: &Unit) -> Option<f64> {
        let Ok(Entry::To(x)) = reckon(&self.text, unit) else {
            return None;
        };
        let x = if self.under { 1.0 / x } else { x };
        let x = if self.minus { -x } else { x };
        x.is_finite().then_some(x)
    }

    fn shown(&self) -> String {
        let text = if self.under {
            format!("1/({})", self.text)
        } else {
            self.text.clone()
        };
        let minus = if self.minus { "-" } else { "" };
        format!("{minus}{text}")
    }
}

impl Typing {
    pub fn is_empty(&self) -> bool {
        self.all.iter().all(Number::is_empty)
    }

    fn sums(&self) -> bool {
        self.all.get(self.at).is_some_and(|n| n.sums)
    }

    /// As many as there are places. The one that is typed stays.
    fn fit(&mut self, many: usize) {
        if self.at >= many && self.at < self.all.len() {
            self.all.swap(0, self.at);
            self.at = 0;
        }
        self.all.resize(many, Number::default());
        self.told.resize(many, None);
    }

    /// Takes the signs that belong to a number.
    fn take(&mut self, text: &str) {
        for c in text.chars() {
            let known = c.is_ascii_digit() || ".,-/=*".contains(c);
            let later = !self.all[self.at].text.is_empty() && (c.is_alphabetic() || "+()°\"'%".contains(c));
            if known || later || self.sums() && !c.is_control() {
                self.all[self.at].add(c);
            }
        }
    }

    fn back(&mut self) {
        let number = &mut self.all[self.at];
        if number.text.pop().is_none() {
            *number = Number::default();
        }
    }
}

impl Running {
    /// All that goes with the hand, so nothing of it is there to land on.
    fn moving(&mut self) -> Arc<HashSet<Name>> {
        let (Some(reach), Some((scene, time))) = (self.drag.reach(), &self.began) else {
            return self.held.clone();
        };
        if let Some((_, along)) = self.along.as_ref().filter(|(of, _)| *of == reach) {
            return along.clone();
        }
        let held: Vec<Name> = self.held.iter().cloned().collect();
        let near = nearby(scene, *time, &held, reach).into_iter().map(|(id, _)| id);
        let along: Arc<HashSet<Name>> = Arc::new(near.chain(held.iter().cloned()).collect());
        self.along = Some((reach, along.clone()));
        along
    }
}

impl Inside {
    /// What a tool works on: all that is picked, or what of it `on` holds.
    fn in_reach(&self) -> Vec<Name> {
        match self.on.as_ref().and_then(Value::list) {
            Some(on) => on.iter().filter_map(Value::text).map(Name::from).collect(),
            None => self.now.picked.to_vec(),
        }
    }

    /// Starts a tool on what is picked, as G, R and S do. It changes nothing until the mouse moves or a number is typed; one that
    /// copies does so at once. With `pressed` the mouse went down there, and it runs until that is let go of.
    pub(crate) fn begin_tool(&mut self, ui: &mut Ui, id: &str, pressed: Option<[f32; 2]>) {
        self.begin(ui, id, pressed, None);
    }

    /// The same with the mouse gone down on an arrow or a ring: along that axis, or about the line of sight.
    pub(crate) fn begin_with(&mut self, ui: &mut Ui, id: &str, pressed: [f32; 2], (lock, by_view): (Lock, bool)) {
        let axes = self.look.handling.axes;
        if by_view {
            self.look.handling.axes = Axes::View;
        }
        self.begin(ui, id, Some(pressed), Some(lock));
        self.look.handling.axes = axes;
    }

    fn begin(&mut self, ui: &mut Ui, id: &str, pressed: Option<[f32; 2]>, lock: Option<Lock>) {
        let mut id = id;
        if self.look.only_origins
            && let Some(i) = OF_OBJECTS.iter().position(|of| *of == id)
        {
            let Some(of_origins) = OF_ORIGINS[i] else {
                self.desk
                    .tell("An origin has no size. Leave Only Origins to scale", true);
                return;
            };
            id = of_origins;
        }
        let part = self.masked_object();
        if let (Some(i), Some(_)) = (OF_OBJECTS.iter().position(|of| *of == id), &part) {
            if let Err(why) = self.part_middles() {
                return self.desk.tell(why, true);
            }
            id = OF_PARTS[i];
        }
        let Some(tool) = tool(id) else { return };
        let (hold, objects, kept) = if tool.command.id == "bevel" {
            match self.hold_of_edges(&self.parts.get()) {
                Ok((hold, objects, looks)) => (hold, objects.into(), looks),
                Err(why) => return self.desk.tell(&why, true),
            }
        } else {
            let objects: Arc<[Name]> = match part.filter(|_| OF_PARTS.contains(&id)) {
                Some(object) => [object].into(),
                None => self.in_reach().into(),
            };
            let Some(hold) = self.hold_of(objects.clone(), &tool)() else {
                return self.desk.tell("Nothing is picked", true);
            };
            (hold, objects, self.chosen.of_tool(tool.kept_as()))
        };
        let here = self.view_is_here();
        let from = pressed.or(ui.mouse().filter(|m| here && self.view_area.has(*m)));
        let start = pointer(ui, self.view_area, from.unwrap_or(self.view_area.middle()));
        let camera = self.look.view().camera;
        let tool_leaves = tool.leaves;
        let mut run = self.starts_with(ui, tool, hold, start, &kept);
        run.shift = tool_leaves && pressed.is_some() && ui.input.shift;
        run.inside = from.is_some();
        run.pressed = pressed.is_some();
        run.held = Arc::new(objects.iter().cloned().collect());
        run.began = Some((self.now.scene.clone(), self.time()));
        if let Some(ask) = run.drag.first() {
            self.desk.ask(ask);
        }
        if let Some(lock) = lock {
            (run.taken, run.still) = (pressed, true);
            if lock != Lock::Free {
                run.drag.take(Input::Lock(lock), &camera);
            }
        }
        self.drag = Some(run);
        if !here {
            self.desk.wake(); // for the window with the view
        }
    }

    /// A tool as it is when it begins, with the pointer here.
    pub(crate) fn starts(&mut self, ui: &mut Ui, tool: Arc<Tool>, hold: Hold, start: Pointer) -> Running {
        let kept = self.chosen.of_tool(tool.kept_as());
        self.starts_with(ui, tool, hold, start, &kept)
    }

    /// The same, set as in `kept`.
    pub(crate) fn starts_with(
        &mut self,
        ui: &mut Ui,
        tool: Arc<Tool>,
        hold: Hold,
        start: Pointer,
        kept: &Map,
    ) -> Running {
        self.forget_snaps();
        let number = (1 << 62) + ui.drag;
        ui.drag += 1;
        self.picking.hover = None;
        ui.focus = None; // the keys are for the tool now, not for the button that Tab went to
        ui.again(0.0);
        Running {
            drag: Drag::new(tool, hold, kept, number, &self.look.view().camera, start),
            axes: self.look.handling.axes,
            inside: true,
            seen: None,
            pressed: true,
            typing: Typing::default(),
            begun: None,
            held: Arc::default(),
            began: None,
            along: None,
            chooses: None,
            waits: None,
            taken: None,
            stands: None,
            shift: false,
            still: false,
            lent: None,
            up_to: None,
        }
    }

    /// What a tool takes hold of: these objects, by the axes and the pivot that are chosen. Of thousands it takes long to work out.
    pub(crate) fn hold_of(
        &self,
        objects: Arc<[Name]>,
        tool: &Arc<Tool>,
    ) -> impl FnOnce() -> Option<Hold> + Send + 'static {
        /// Of more objects not every corner is asked whether it is the nearest.
        const CORNERS: usize = 200;
        let parts = self.parts.get();
        let around = Around {
            view: flipped(&self.look.view().camera.axes()),
            normal: self.normal_of(&parts),
            pivot: self.look.pivot_at,
            ..Around::default()
        };
        let (now, time, tool, handling) = (self.now.clone(), self.time(), tool.clone(), self.look.handling);
        let of_part = OF_PARTS.contains(&tool.command.id);
        let part = self.part_middles().ok().filter(|_| of_part);
        // an origin lands by itself, not by a corner of its shape
        let most = if of_part || OF_ORIGINS.contains(&Some(tool.command.id)) {
            0
        } else {
            CORNERS
        };
        move || {
            let mine = || {
                let place = |id| parts.all.get(*parts.places.get(id)? as usize);
                objects.iter().filter_map(place)
            };
            let around = Around {
                bounds: Parts::bounds(mine()).map(|(low, high)| [low, high]),
                corners: mine().take(most).flat_map(|p| p.corners()).collect(),
                ..around
            };
            let chosen = around.pivot;
            let mut hold = Hold::of_objects(&now, time, &objects, &tool, handling, around)?;
            if of_part {
                let frame = places(&now.scene, time).frame(&objects[0])?;
                hold.middle = match (chosen, handling.pivot, part) {
                    (Some(chosen), ..) => chosen,
                    (None, Pivot::Active | Pivot::Cursor, _) | (_, _, None) => hold.middle,
                    (None, Pivot::Border, Some(part)) => frame.point(part.border.unwrap_or(part.free)),
                    (None, _, Some(part)) => frame.point(part.free),
                };
                hold.given = Map::default();
                hold.given.set("object", Value::Text(objects[0].clone()));
                hold.given.set("about", hold.middle.into());
                hold.given.set("rough", true.into());
                // one part: where it goes and how it is sized go along the same axes
                (hold.apart, hold.bases, hold.origins) = (None, vec![hold.middle], vec![]);
            }
            Some(hold)
        }
    }

    /// What the tool could land on under the pointer is told to it. False while that is still being found out.
    fn land(&mut self, ui: &Ui, run: &mut Running, parts: &Parts, view: Rect, mouse: [f32; 2]) -> bool {
        let camera = self.look.view().camera;
        let seeks = match (run.chooses, run.drag.seeks()) {
            (Some(chooses), _) => Seeks {
                to: Targets::ALL,
                from: None,
                held: run.held.clone(),
                among: match chooses {
                    Chooses::Base => Among::Held,
                    Chooses::Pivot => Among::All,
                },
            },
            (None, Some((to, from))) => Seeks {
                to,
                from: Some(from),
                held: run.moving(),
                among: match OF_ORIGINS.contains(&Some(run.drag.tool().command.id)) {
                    true => Among::Shapes,
                    false => Among::Others,
                },
            },
            (None, None) => {
                self.told(run, Input::Snap(None), &camera);
                return true;
            }
        };
        let draws = run.stands.is_some(); // that has a plane of its own
        let parts = run.stands.as_ref().unwrap_or(parts);
        let (mut landing, fresh) = self.seek(self.spot(ui, view, mouse, parts), seeks);
        if run.chooses.is_none() && !draws {
            landing = landing.map(|landing| self.onto_work_plane(landing));
        }
        self.told(run, Input::Snap(landing), &camera);
        fresh
    }

    /// The click that says which place of the thing lands, or what it turns about. The tool goes on from here.
    fn choose_on(&mut self, run: &mut Running, chooses: Chooses, here: Pointer) {
        let camera = self.look.view().camera;
        let Some(at) = run.drag.near() else {
            self.desk.note(match chooses {
                Chooses::Base => "Click a corner, an edge or a middle of what the tool holds",
                Chooses::Pivot => "There is nothing here to turn about",
            });
            return;
        };
        run.chooses = None;
        self.forget_snaps();
        let input = match chooses {
            Chooses::Base => Input::Base(at),
            Chooses::Pivot => Input::About(at),
        };
        self.told(run, input, &camera);
        self.told(run, Input::Here(here), &camera);
    }

    /// Does what the hand and the keys tell the tool that runs. Without a `view` this is another window: a tool can be asked for
    /// there, and the keyboard stays with it until the mouse is pressed in the view.
    pub(crate) fn run_tool(&mut self, ui: &mut Ui, view: Option<(Rect, &Parts)>) {
        let Some(mut run) = self.drag.take() else { return };
        self.face_room_comes();
        let (view, parts) = view.unzip();
        ui.keys
            .retain(|k| !k.again || ["Left", "Right", "Up", "Down", "Backspace"].contains(&&*k.key));
        let camera = self.look.view().camera;
        // where it was let go of, for as long as it waits for what is there
        let stays = run.waits;
        let mouse = view.and_then(|view| Some((view, stays.map(|w| w.mouse).or(ui.mouse())?)));
        let here = mouse.map(|(view, m)| stays.map_or_else(|| pointer(ui, view, m), |w| w.pointer));
        run.shift &= ui.input.shift;
        let here = here.map(|to| Pointer {
            fine: to.fine && !run.shift,
            ..to
        });
        if let (Some((view, _)), Some(to)) = (mouse, here) {
            let was = run.seen.replace((camera, view));
            if let Some((was, place)) = was.filter(|was| run.inside && *was != (camera, view)) {
                if place == view {
                    self.told(&mut run, Input::Pointer(to), &was); // how far it came before the view turned
                }
                self.told(&mut run, Input::Here(to), &camera);
            }
        }
        if let Some((view, mouse)) = mouse.filter(|(view, m)| !run.inside && view.has(*m)) {
            self.told(&mut run, Input::Here(pointer(ui, view, mouse)), &camera);
            run.inside = true;
        }
        if run.drag.tool().command.id == "loop_cut" && ui.pressed(Button::Right) {
            self.told(&mut run, Input::Set("slide".into(), 0.0.into()), &camera);
            return self.end(ui, run, Input::Keep); // in the middle
        }
        if ui.key("Escape") || ui.pressed(Button::Right) || ui.away && view.is_some() {
            return self.end(ui, run, Input::GiveUp);
        }
        self.snap_keys(ui, &mut run, here.unwrap_or_default());
        if ui.key("Ctrl+Z") {
            run.typing = Typing::default();
            if self.told(&mut run, Input::Back, &camera) {
                return ui.again(0.0);
            }
        }
        if run.typing.is_empty() && run.drag.draws_points() && ui.key("Backspace") {
            self.told(&mut run, Input::Back, &camera);
        }
        // the tool goes on with another, and what this one did is taken back
        if run.typing.is_empty() {
            let others = self.other_tools(&run.drag);
            if let Some((_, tool)) = others.into_iter().find(|(key, _)| ui.key(key)) {
                self.end(ui, run, Input::GiveUp);
                self.next = Some(Next::Tool(tool)); // once that is done
                return;
            }
        }
        if run.typing.is_empty()
            && let Some(next) = self.repeats_otherwise(ui, &run.drag)
        {
            self.end(ui, run, Input::GiveUp);
            self.next = Some(next);
            return;
        }
        // the cut is kept, and made again in a row
        let cuts = run.drag.tool().command.id == "draw_cut" && !run.drag.draws() && run.waits.is_none();
        if cuts && self.is_free(&run, "V") && ui.key("V") {
            let asked = run.drag.asked().cloned().unwrap_or_default();
            self.end(ui, run, Input::Keep);
            self.next = Some(Next::Repeat {
                cut: asked.text("new").cloned(),
                at: asked.get("location").and_then(Value::numbers),
            });
            return;
        }
        if !run.typing.sums() {
            for (i, axis) in LETTERS.into_iter().enumerate() {
                if run.drag.keys().contains(&axis) {
                    continue; // the tool has it for something else
                }
                for (key, lock) in [
                    (axis.to_owned(), Lock::Axis(i)),
                    (format!("Shift+{axis}"), Lock::Plane(i)),
                ] {
                    if ui.key(&key) {
                        self.told(&mut run, Input::Lock(lock), &camera);
                        run.typing.told.fill(None); // what is typed counts for the other axis now
                    }
                }
            }
        }
        if run.typing.is_empty() {
            for (key, way) in [
                ("Right", [1.0, 0.0]),
                ("Left", [-1.0, 0.0]),
                ("Up", [0.0, 1.0]),
                ("Down", [0.0, -1.0]),
            ] {
                for (key, fine) in [(key.to_owned(), false), (format!("Shift+{key}"), true)] {
                    if ui.key(&key) {
                        self.told(&mut run, Input::Nudge(way, fine), &camera);
                    }
                }
            }
        }
        self.goes_on_in_unit(ui, &mut run);
        self.goes_up_to(ui, &mut run, mouse);
        if run.waits.is_none() && run.chooses.is_none() {
            for key in run.drag.keys() {
                if self.is_free(&run, key)
                    && ui.key(key)
                    && let Some(input) = run.drag.key(key)
                {
                    let letter = letter_of(key);
                    let could = key.len() == 1 && !run.typing.is_empty() && self.in_unit(&run, letter).is_some();
                    let typing = std::mem::take(&mut run.typing);
                    run.begun = could.then(|| {
                        let drag = run.drag.clone();
                        Box::new(Begun { drag, typing, letter })
                    });
                    if key == ALONE && matches!(&input, Input::Set(_, on) if *on == Value::Bool(true)) {
                        run.lent = Some(Held::down(ui.input.time));
                    }
                    self.told(&mut run, input, &camera);
                }
            }
        }
        // one that was being pulled is flat then, and done
        if !run.drag.draws()
            && run.drag.follows() != Some(Follows::Across)
            && self.cuts_at_once(&run)
            && draws_face(&run)
        {
            return self.end(ui, run, Input::Keep);
        }
        if let Some(mut lent) = run.lent.take() {
            // a hand that lets go of all at once wants what it sees
            let over = run.pressed && !ui.held(Button::Left);
            if ui.down(ALONE) {
                if ui.moved() != [0.0; 2] {
                    lent.used();
                }
                run.lent = Some(lent);
            } else if !over
                && lent.let_go(ui.input.time) == Let::Lent
                && let Some(input) = run.drag.key(ALONE)
            {
                self.told(&mut run, input, &camera);
            }
        }
        let space = run.drag.tool().command.id == "draw_cut"
            && self.cuts_as_in_boxcutter()
            && !run.typing.sums()
            && ui.key("Space");
        if space {
            ui.letters(); // it is no part of a number
            if run.drag.draws() || run.drag.follows() == Some(Follows::Across) {
                self.told(&mut run, Input::Through, &camera);
            }
        }
        type_into(ui, &mut run, &self.units);
        for i in 0..run.typing.all.len() {
            let value = run.typing.all[i].value;
            if std::mem::replace(&mut run.typing.told[i], value) != value {
                self.told(&mut run, Input::Typed(i, value), &camera);
            }
        }
        if let (Some(from), Some((_, m)), true) = (run.taken, mouse, run.still && run.pressed) {
            let far = (m[0] - from[0]).abs().max((m[1] - from[1]).abs());
            run.still = far <= self.look.navigation.drags;
            if ui.held(Button::Left) || view.is_none() {
            } else if run.still {
                run.pressed = false;
                self.drag = Some(run);
                return ui.again(0.0);
            }
        }
        // while a place on it is chosen it stands where it was
        let goes = run.inside && !run.still;
        if let Some(to) = here.filter(|_| goes && run.chooses.is_none()) {
            self.told(&mut run, Input::Pointer(to), &camera);
        }
        let mut fresh = true;
        if let (Some((view, mouse)), Some(parts)) = (mouse.filter(|_| goes || run.chooses.is_some()), parts) {
            fresh = self.land(ui, &mut run, parts, view, mouse);
        }
        // a click on a button that lies over the view is not for the tool
        let click = ui.pressed(Button::Left) && !ui.is_taken(Id::of("view"));
        if let (Some(chooses), Some(here)) = (run.chooses, here) {
            if click || ui.key("Return") || run.waits.is_some() {
                let waits = run.waits.get_or_insert(Waits {
                    ends: false,
                    mouse: mouse.map(|m| m.1).unwrap_or_default(),
                    pointer: here,
                    since: ui.input.time,
                });
                if fresh || ui.input.time - waits.since > WAITS {
                    run.waits = None;
                    self.choose_on(&mut run, chooses, here);
                }
            }
            ui.asks.cursor = Cursor::Hand;
            ui.again(0.0);
            self.drag = Some(run);
            return;
        }
        let next = !run.pressed && click;
        let let_go = run.pressed && view.is_some() && !ui.held(Button::Left);
        let enter = space || ui.key("Return");
        if !fresh
            && stays.is_none()
            && (next || let_go || enter)
            && let (Some((_, mouse)), Some(pointer)) = (mouse, here)
        {
            run.waits = Some(Waits {
                ends: enter,
                mouse,
                pointer,
                since: ui.input.time,
            });
        }
        let waited = run.waits.filter(|w| fresh || ui.input.time - w.since > WAITS);
        if waited.is_some() {
            run.waits = None;
        }
        let ends = enter || waited.is_some_and(|w| w.ends);
        if run.waits.is_none() && (next || let_go || enter || waited.is_some()) {
            let slots = run.drag.slots();
            let nonsense = run.typing.all.iter().zip(&slots).find(|(n, (i, _))| {
                !n.text.is_empty() && n.read(&shown_unit(&self.units, unit_of(&run.drag, *i))).is_none()
            });
            let Some((number, _)) = nonsense.filter(|_| !run.pressed) else {
                if ends && run.drag.draws_points() {
                    // closes it, and a line is done then
                    if !self.told(&mut run, Input::Keep, &camera) {
                        self.drag = Some(run);
                    }
                    return ui.again(0.0);
                }
                if ends || run.drag.is_last() {
                    return self.end(ui, run, Input::Keep);
                }
                let draws = run.drag.draws() || run.drag.follows() == Some(Follows::Across);
                if self.told(&mut run, Input::Next, &camera) {
                    return ui.again(0.0);
                }
                if draws && self.cuts_at_once(&run) {
                    return self.end(ui, run, Input::Keep);
                }
                (run.pressed, run.typing) = (false, Typing::default());
                self.drag = Some(run);
                return ui.again(0.0);
            };
            self.desk
                .tell(&format!("\"{}\" is not a number that fits here", number.shown()), true);
        }
        if view.is_some() {
            // where it draws the pointer is what counts
            let draws = run.stands.is_some();
            ui.asks.cursor = match (run.still, draws) {
                (true, _) => Cursor::Hand,
                (_, true) => Cursor::Cross,
                _ => Cursor::Grab,
            };
            ui.asks.endless = run.inside && !run.still && !draws;
            ui.again(0.0);
        }
        self.drag = Some(run);
    }

    /// Whether a key is one of the tool now. While a number is typed, a letter that goes on in its unit belongs to the number. One
    /// that only begins a unit is a key, and stops being one with the next letter of the unit.
    pub(crate) fn is_free(&self, run: &Running, key: &str) -> bool {
        let typing = &run.typing;
        let Some(number) = typing.all.get(typing.at).filter(|_| !typing.is_empty()) else {
            return true;
        };
        let begins = !number.text.ends_with(char::is_alphabetic);
        !number.sums
            && match self.in_unit(run, letter_of(key)) {
                None => true,
                Some(whole) => begins && !whole && run.drag.key(key).is_some(),
            }
    }

    /// See [`Unit::takes`], for the number that is typed.
    fn in_unit(&self, run: &Running, letter: char) -> Option<bool> {
        let typing = &run.typing;
        let (number, slots) = (typing.all.get(typing.at)?, run.drag.slots());
        let unit = shown_unit(&self.units, unit_of(&run.drag, slots.get(typing.at)?.0));
        unit.takes(&number.text, letter)
    }

    /// The letter that was taken for a key began a unit after all: all is as before it, and the number goes on.
    fn goes_on_in_unit(&self, ui: &Ui, run: &mut Running) {
        let text = ui.letters();
        if run.begun.is_none() || ui.keys.is_empty() && text.is_empty() {
            return;
        }
        let Some(mut begun) = run.begun.take() else { return };
        let Some(next) = text.chars().next() else { return };
        begun.typing.take(&begun.letter.to_string());
        let key = run.drag.key(&next.to_uppercase().to_string()).is_some();
        let now = (run.drag.clone(), std::mem::replace(&mut run.typing, begun.typing));
        run.drag.back_to(begun.drag);
        // F and E are two keys, F and T are feet
        if !self.in_unit(run, next).is_some_and(|whole| whole || !key) {
            (run.drag, run.typing) = now;
        }
    }

    /// Tells the tool what was done, and does what it answers. True when it is over.
    pub(crate) fn told(&self, run: &mut Running, input: Input, camera: &Camera) -> bool {
        let told = run.drag.take(input, camera);
        if let Some(mut ask) = told.ask {
            // what is kept is what the hand was shown
            for input in ["inset", "width"] {
                if let Some(wide) = ask.args.0.get(input).and_then(Value::number) {
                    let stops = self.up_to_its_stop(&run.drag, input, wide);
                    if stops < wide {
                        ask.args.0.set(input, stops.into());
                    }
                }
            }
            self.desk.ask(ask);
        }
        if let Some(why) = told.refused {
            self.desk.tell(&why, true);
        }
        match &told.end {
            Some(End::GivenUp(number)) => self.desk.take_back(*number),
            Some(End::Left) => {
                let left = "The copy is there, in the same place. Undo takes it away";
                self.desk.tell(left, false);
            }
            Some(End::Kept(kept)) if !kept.is_empty() => {
                let tool = run.drag.tool();
                let id = tool.command.id;
                let kept = PreferenceChange::Set(Kept::Tools, tool.kept_as().into(), Some(Value::Map(kept.clone())));
                // what took off a side is far larger than the part, and nothing to cut with again
                let cutter = run.drag.asked().filter(|_| id == "draw_cut" && tool.id != "cut_side");
                let cutter = cutter.map(|asked| self.chosen.cut_with(cutter_of(asked, 1.0)));
                self.desk.prefer(std::iter::once(kept).chain(cutter));
            }
            Some(End::Kept(_)) | None => {}
        }
        told.end.is_some()
    }

    /// The keys that say what lands, and how a turn goes. Only while no number is typed: some are letters of units.
    fn snap_keys(&mut self, ui: &mut Ui, run: &mut Running, here: Pointer) {
        if !run.typing.is_empty() || run.waits.is_some() {
            return;
        }
        let camera = self.look.view().camera;
        let id = run.drag.tool().command.id;
        let of_objects = for_objects(id).is_some() || run.drag.tool().leaves;
        let turns = run
            .drag
            .tool()
            .numbers
            .iter()
            .any(|n| matches!(n.follows, Follows::Turn | Follows::Times));
        for (key, chooses, can) in [
            (
                "B",
                Chooses::Base,
                of_objects && !OF_ORIGINS.contains(&Some(id)) && !OF_PARTS.contains(&id),
            ),
            ("V", Chooses::Pivot, of_objects && turns),
        ] {
            if can && ui.key(key) {
                if run.chooses.take() == Some(chooses) {
                    self.told(run, Input::Rest(false), &camera);
                    self.told(run, Input::Here(here), &camera);
                } else {
                    self.told(run, Input::Rest(true), &camera);
                    run.chooses = Some(chooses);
                }
                self.forget_snaps();
            }
        }
        if run.chooses.is_none() {
            if run.drag.seeks().is_some() && ui.key("A") {
                self.told(run, Input::Add, &camera);
            }
            let again = command("rotate").map_or("", |c| self.chosen.key(c));
            if for_objects(id) == Some("rotate") && !again.is_empty() && ui.key(again) {
                self.told(run, Input::Ball, &camera);
            }
        }
    }

    pub(crate) fn end(&mut self, ui: &mut Ui, mut run: Running, how: Input) {
        let keeps = matches!(how, Input::Keep);
        let camera = self.look.view().camera;
        self.told(&mut run, how, &camera);
        let id = run.drag.tool().command.id;
        // the hand was shown a quick one
        if let Some(asked) = run.drag.asked().filter(|_| keeps && OF_PARTS.contains(&id)) {
            let fine = asked.iter().filter(|(name, _)| ***name != *"rough");
            self.desk.ask(Ask {
                id: id.into(),
                args: Args(fine.map(|(name, value)| (name.clone(), value.clone())).collect()),
                drag: Some(run.drag.number()),
            });
        }
        if keeps && id == "draw_cut" {
            self.left = Left::Asked;
            if draws_face(&run) {
                self.look.tool = Some(SHAPE); // the new face is picked, and this pulls it
            }
        }
        self.forget_snaps();
        ui.again(0.0);
    }

    /// The lines a tool goes along, and its numbers beside the pointer.
    pub(crate) fn tool_marks(&self, ui: &mut Ui, area: Rect, camera: &Camera) {
        let Some(run) = &self.drag else { return };
        self.guides(ui, area, camera, run.drag.guides());
        self.numbers_beside(ui, area, run);
    }

    pub(crate) fn guides(&self, ui: &mut Ui, area: Rect, camera: &Camera, guides: Vec<Guide>) {
        let far = 100.0 * camera.distance;
        for guide in &guides {
            // dark below, so that it shows on anything
            if let Guide::Cutter { ends, far: false, .. } = guide
                && let Some([a, b]) = line_on_screen(camera, area, *ends)
            {
                ui.line(a, b, 4.0, t::APP.thin(0.5));
            }
        }
        for guide in guides {
            let (lines, color) = match guide {
                Guide::Landing(landing) => {
                    landing_mark(ui, area, camera, &landing);
                    continue;
                }
                Guide::Base(at) => {
                    if let Some([x, y]) = on_screen(camera, area, at) {
                        let ring =
                            Quad::plain(ui.px(rect(x - 5.0, y - 5.0, 10.0, 10.0)), Color::NONE).round(ui.at(5.0));
                        ui.quad(ring.border(t::VALUE, ui.at(2.0)));
                    }
                    continue;
                }
                Guide::Beside(ends) => {
                    if let Some([a, b]) = line_on_screen(camera, area, ends) {
                        dots(ui, a, b, t::CYAN);
                    }
                    continue;
                }
                Guide::Reach(at, reach) => {
                    crate::brushing::ring(ui, camera, area, at, camera.axes()[2], reach, t::CYAN);
                    continue;
                }
                Guide::Arm(from) => {
                    if let (Some(a), Some(b)) = (on_screen(camera, area, from), ui.mouse().filter(|m| area.has(*m))) {
                        dots(ui, a, b, t::TEXT_SOFT);
                    }
                    continue;
                }
                Guide::Line(ends) => (vec![ends], t::VALUE),
                Guide::Cutter { ends, way, far } => {
                    let color = color_of(&way);
                    let line = line_on_screen(camera, area, ends).filter(|_| !far || self.look.cut_body);
                    if let Some([a, b]) = line {
                        let (wide, color) = if far { (1.0, color.thin(0.55)) } else { (2.0, color) };
                        ui.line(a, b, wide, color);
                    }
                    continue;
                }
                Guide::Axis { at, way, axis } => {
                    let end = |far: f64| std::array::from_fn(|r| at[r] + way[r] * far);
                    (vec![[at, end(far)], [at, end(-far)]], [X, Y, Z][axis])
                }
            };
            for ends in lines {
                if let Some([a, b]) = line_on_screen(camera, area, ends) {
                    ui.line(a, b, 1.5, color.thin(0.8));
                }
            }
        }
    }

    fn numbers_beside(&self, ui: &mut Ui, area: Rect, run: &Running) {
        let Some([x, y]) = ui.mouse().filter(|m| area.has(*m)) else {
            return;
        };
        let said = self.tool_numbers(run);
        if said.is_empty() {
            return;
        }
        let w = ui.width(&said, Face::Mono, t::BODY) + 16.0;
        // beside the pointer, never over what it holds
        let r = rect(
            (x + 22.0).min(area.right() - w - 4.0),
            (y + 22.0).min(area.bottom() - 30.0),
            w,
            26.0,
        );
        ui.framed(r, t::APP.thin(0.85), t::EDGE, t::RADIUS);
        ui.centered(r, &said, Face::Mono, t::BODY, t::VALUE);
    }

    /// "X 1.2 m   Y 0 m"
    fn tool_numbers(&self, run: &Running) -> String {
        let (drag, typing) = (&run.drag, &run.typing);
        let (lock, local) = drag.lock();
        let slots = drag.slots();
        let Some(first) = slots.first().filter(|_| !drag.draws()) else {
            return String::new();
        };
        let none_typed = |but: usize| typing.all.iter().skip(but).all(Number::is_empty);
        let follows = |i: usize| drag.tool().numbers[i].follows;
        // one size for all sides
        let same = follows(first.0) == Follows::Times && lock == Lock::Free && none_typed(1);
        // one that has a key and was not used says nothing
        let says = |(at, (i, _)): &(usize, &(usize, usize))| {
            let number = &drag.tool().numbers[*i];
            if !drag.counts(*i) {
                return false;
            }
            let used = || typing.all.get(*at).is_some_and(|n| !n.is_empty()) || drag.numbers(*i)[0] != 0.0;
            *i == first.0 || number.key.is_none() || used()
        };
        let many = if same && typing.at == 0 { 1 } else { slots.len() };
        let shown = slots.iter().enumerate().take(many).filter(says);
        let one = |(at, (i, k)): (usize, &(usize, usize))| {
            // as the scene shows them: 0.0001 m and 0.1 mm say the same
            let as_shown = shown_unit(&self.units, unit_of(drag, *i));
            let unit = match as_shown.shown.is_empty() {
                true => as_shown.kept,
                false => as_shown.shown,
            };
            let decimals = decimals(&as_shown);
            let typed = typing.all.get(at).filter(|n| !n.is_empty());
            let caret = if at == typing.at && !typing.is_empty() { "|" } else { "" };
            let input = drag.tool().numbers[*i].input;
            let value = match typed {
                None => {
                    let went = self.up_to_its_stop(drag, input, drag.went(*i)[*k]);
                    let long = format!("{:.decimals$}", as_shown.out(went) + 0.0);
                    let short = match decimals {
                        0 => &long,
                        _ => long.trim_end_matches('0').trim_end_matches('.'),
                    };
                    format!("{}{caret} {unit}", if short == "-0" { "0" } else { short })
                }
                Some(number) => format!("[{}{caret}] {unit}", number.shown()),
            };
            let name = match follows(*i) {
                Follows::Place | Follows::Turn | Follows::Times | Follows::Across if !same => LETTERS[*k],
                Follows::Place | Follows::Turn | Follows::Times | Follows::Across => "",
                _ => setting_of(drag, input).map_or("", |s| &s.name),
            };
            format!("{name} {}", value.trim_end()).trim_start().to_owned()
        };
        let axes = match run.axes {
            _ if !local || lock == Lock::Free => "",
            Axes::Global | Axes::Local => "   own axes",
            Axes::Normal => "   axes of the face",
            Axes::Gimbal => "   gimbal axes",
            Axes::View => "   axes of the view",
            Axes::Cursor => "   axes of the cursor",
            Axes::Parent => "   axes of the parent",
            Axes::Plane => "   axes of the work plane",
        };
        shown.map(one).collect::<Vec<_>>().join("   ") + axes
    }

    /// The wheel is for the tool when it has a number for it. False when it moves the view.
    pub(crate) fn wheel_for_the_tool(&mut self, ui: &mut Ui, by: f32) -> bool {
        if let Some(loops) = self.loops.as_mut().filter(|_| self.drag.is_none() && !ui.input.ctrl) {
            loops.wheel(f64::from(by));
            return true;
        }
        let has = |run: &Running| run.drag.by_wheel().is_some() || run.drag.chosen_by_wheel().is_some();
        if ui.input.ctrl || !self.drag.as_ref().is_some_and(has) {
            return false;
        }
        let Some(mut run) = self.drag.take() else { return false };
        let camera = self.look.view().camera;
        self.told(&mut run, Input::Wheel(f64::from(by)), &camera);
        self.drag = Some(run);
        true
    }

    /// The keys that go on with another tool, and which.
    fn other_tools(&self, drag: &Drag) -> Vec<(Name, &'static str)> {
        let now = drag.tool();
        let id = if now.leaves {
            Some("move")
        } else {
            for_objects(now.command.id)
        };
        let Some(id) = id else { return vec![] };
        let origins = OF_ORIGINS.contains(&Some(now.command.id));
        let can = OF_OBJECTS
            .into_iter()
            .zip(OF_ORIGINS)
            .filter(|(_, of)| !origins || of.is_some());
        let others = can.map(|(other, _)| other).filter(|other| *other != id);
        let all = others.map(|other| (command(other).map_or("", |c| self.chosen.key(c)).into(), other));
        all.filter(|(key, _): &(Name, _)| !key.is_empty()).collect()
    }

    /// What the bar below says while a tool runs: what it does, its numbers, and what the keys do now.
    pub(crate) fn tool_says(&self) -> Option<[String; 2]> {
        let run = self.drag.as_ref()?;
        let numbers = self.tool_numbers(run);
        if run.drag.tool().command.id == "draw_cut" {
            return Some(self.cutter_says(run, numbers));
        }
        let (id, name) = (run.drag.tool().command.id, run.drag.tool().command.name);
        let keep = if run.pressed { "Let go" } else { "Click, Enter" };
        let others = self.other_tools(&run.drag).into_iter();
        let other: String = others.map(|(key, tool)| format!("   {key}: {tool}")).collect();
        let snap = match self.look.handling.snapping.on {
            true if OF_ORIGINS.contains(&Some(id)) || OF_PARTS.contains(&id) => "Ctrl: don't snap   A: land between",
            true => "Ctrl: don't snap   B: what lands   A: land between",
            false => "Ctrl: snap, steps",
        };
        let keys = if let Some(keys) = self.pull_says(&run.drag, run.pressed, !run.typing.is_empty()) {
            keys
        } else if let Some(keys) = self.extrude_says(&run.drag, run.pressed, !run.typing.is_empty()) {
            keys
        } else if let Some(keys) = self.mirror_moves_says(&run.drag, run.pressed) {
            keys
        } else if let Some(keys) = self.repeat_says(&run.drag, !run.typing.is_empty()) {
            keys
        } else if let Some(keys) =
            loop_says(&run.drag, !run.typing.is_empty()).or_else(|| section_says(&run.drag, !run.typing.is_empty()))
        {
            keys
        } else if let Some(chooses) = run.chooses {
            match chooses {
                Chooses::Base => "Click the place that is to land   B: leave it   Escape: back".into(),
                Chooses::Pivot => "Click what to turn about   V: leave it   Escape: back".into(),
            }
        } else if run.drag.tool().command.id == "bevel" && run.typing.is_empty() {
            format!(
                "{keep}: keep   Escape: back   Digits: exact   Shift: fine   Ctrl: steps   Arrows: nudge   F: round or flat   C: Clamp \
                 Overlap"
            )
        } else if run.typing.is_empty() {
            let near = match run.drag.tool().keys.iter().any(|k| k.1 == "pull_along") {
                true if run.drag.reach().is_some() => "   Wheel: reach   Shift+O: falloff   O: only what is picked",
                true => "   O: pull nearby along",
                false => "",
            };
            format!(
                "{keep}: keep   Escape: back{near}   X Y Z: one axis   Shift+X: all but X   Digits: exact   {snap}   \
                 Shift: fine   Arrows: nudge{other}"
            )
        } else {
            "Enter: keep   Escape: back   Tab: next axis   -: minus   /: one part of   =: sums   Backspace: delete"
                .into()
        };
        let on = run.drag.guides().into_iter().find_map(|guide| match guide {
            Guide::Landing(landing) => Some(format!("   {}", name_of(&landing))),
            _ => None,
        });
        Some([format!("{name}   {numbers}{}", on.unwrap_or_default()), keys])
    }
}

/// So many digits behind the point say all that a hand can mean: a tenth of a millimeter.
pub(crate) fn decimals(unit: &Unit) -> usize {
    let decimals = match unit.kept {
        "m" => 4.0,
        "°" => 2.0,
        _ => 3.0,
    };
    (decimals - unit.out(1.0).log10()).ceil().clamp(0.0, 9.0) as usize
}

fn letter_of(key: &str) -> char {
    key.chars().last().unwrap_or_default().to_ascii_lowercase()
}

/// A dotted line.
pub(crate) fn dots(ui: &mut Ui, a: [f32; 2], b: [f32; 2], color: Color) {
    const APART: f32 = 7.0;
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let long = x.hypot(y);
    let many = ((long / APART) as usize).min(600);
    for i in 0..many {
        let at = |on: f32| [a[0] + x * on / long, a[1] + y * on / long];
        let on = i as f32 * APART;
        ui.line(at(on), at((on + 3.0).min(long)), 1.5, color);
    }
}

fn setting_of(drag: &Drag, input: &str) -> Option<&'static orrastra_scene::Setting> {
    drag.tool().command.inputs.iter().find(|s| *s.id == *input)
}

/// What a number of the tool is in: "m", "°" or nothing.
fn unit_of(drag: &Drag, number: usize) -> &'static str {
    setting_of(drag, drag.tool().numbers[number].input).map_or("", |s| &s.unit)
}

/// Takes the numbers that are typed.
fn type_into(ui: &mut Ui, run: &mut Running, units: &Units) {
    let typing = &mut run.typing;
    let slots = run.drag.slots();
    let many = slots.len();
    typing.fit(many);
    if many == 0 {
        return;
    }
    // Blender's Ctrl+Tab goes back too
    for (key, on) in [("Tab", 1), ("Shift+Tab", many - 1), ("Ctrl+Tab", many - 1)] {
        if ui.key(key) {
            typing.at = (typing.at + on) % many;
        }
    }
    let text = ui.letters();
    typing.take(&text);
    if !text.is_empty() {
        ui.keys.retain(|k| k.ctrl || k.alt); // digits at the right would turn the view
    }
    for key in ["Backspace", "Shift+Backspace"] {
        if ui.key(key) {
            typing.back();
        }
    }
    if ui.key("Ctrl+Backspace") {
        (typing.at, typing.all) = (0, vec![Number::default(); many]);
    }
    for (number, (i, _)) in typing.all.iter_mut().zip(slots) {
        number.work_out(&shown_unit(units, unit_of(&run.drag, i)));
    }
}

/// What a cut does shows in the color of its lines.
fn color_of(way: &str) -> Color {
    match way {
        "add" => t::GOOD,
        "intersect" | "mark" | "face" => t::CYAN,
        "slice" | "extract" | "make" => t::WARNING,
        _ => t::ERROR,
    }
}
