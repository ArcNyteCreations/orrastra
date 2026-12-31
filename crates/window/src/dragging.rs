// SPDX-License-Identifier: GPL-3.0-or-later
//! The hand and the keys while a tool runs in the 3D view. This is the same for all tools: what each one does with its numbers is
//! in [`Drag`].

use orrastra_core::{Camera, command};
use orrastra_scene::{Map, Name, Units, Value};
use orrastra_tools::{Drag, End, Follows, Guide, Hold, Input, Lock, tool};
use orrastra_ui::{Button, Cursor, Entry, Face, Rect, Ui, Unit, reckon, rect, theme as t};

use crate::Inside;
use crate::overlays::{X, Y, Z, line_on_screen};
use crate::side::shown_unit;
use crate::strip::line_beside;
use crate::view::pointer;

const AXES: [&str; 3] = ["X", "Y", "Z"];

/// What works on whole objects, and can go on with one another.
const OF_OBJECTS: [&str; 3] = ["move", "rotate", "scale"];

/// A tool that runs.
pub(crate) struct Running {
    pub drag: Drag,
    /// Whether the mouse was in the view yet. From a button it comes from outside, and the drag starts where it comes in.
    pub inside: bool,
    /// Where the view looked from when the tool went on last, and where it was in the window.
    seen: Option<(Camera, Rect)>,
    /// Began with a button held down: it ends when that is let go of.
    pressed: bool,
    typing: Typing,
}

/// Numbers typed while a tool runs, one for each place in [`Drag::slots`].
#[derive(Default)]
struct Typing {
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
    fn is_empty(&self) -> bool {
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
        let Some(tool) = tool(id) else { return };
        let Some(hold) = Hold::of_objects(&self.now, self.time(), &self.in_reach(), self.look.handling) else {
            self.desk.tell("Nothing is picked", true);
            return;
        };
        let here = self.view_is_here();
        let from = pressed.or(ui.mouse().filter(|m| here && self.view_area.has(*m)));
        let number = (1 << 62) + ui.drag;
        ui.drag += 1;
        let start = pointer(ui, self.view_area, from.unwrap_or(self.view_area.middle()));
        let camera = self.look.view().camera;
        let mut drag = Drag::new(tool, hold, &Map::default(), number, &camera, start);
        if let Some(ask) = drag.first() {
            self.desk.ask(ask);
        }
        self.drag = Some(Running {
            drag,
            inside: from.is_some(),
            seen: None,
            pressed: pressed.is_some(),
            typing: Typing::default(),
        });
        self.picking.hover = None;
        ui.focus = None; // the keys are for the tool now, not for the button that Tab went to
        ui.again(0.0);
        if !here {
            self.desk.wake(); // for the window with the view
        }
    }

    /// Does what the hand and the keys tell the tool that runs. Without a `view` this is another window: a tool can be asked for
    /// there, and the keyboard stays with it until the mouse is pressed in the view.
    pub(crate) fn run_tool(&mut self, ui: &mut Ui, view: Option<Rect>) {
        let Some(mut run) = self.drag.take() else { return };
        ui.keys
            .retain(|k| !k.again || ["Left", "Right", "Up", "Down", "Backspace"].contains(&&*k.key));
        let camera = self.look.view().camera;
        let mouse = view.and_then(|view| Some((view, ui.mouse()?)));
        let here = mouse.map(|(view, m)| pointer(ui, view, m));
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
        if ui.key("Escape") || ui.pressed(Button::Right) || ui.away && view.is_some() {
            return self.end(ui, run, Input::GiveUp);
        }
        if ui.key("Ctrl+Z") {
            run.typing = Typing::default();
            if self.told(&mut run, Input::Back, &camera) {
                return ui.again(0.0);
            }
        }
        // the tool goes on with another, and what this one did is taken back
        if run.typing.is_empty() {
            let others = self.other_tools(&run.drag);
            if let Some((_, tool)) = others.into_iter().find(|(key, _)| ui.key(key)) {
                self.end(ui, run, Input::GiveUp);
                self.next = Some(tool); // once that is done
                return;
            }
        }
        if !run.typing.sums() {
            for (i, axis) in AXES.into_iter().enumerate() {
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
        type_into(ui, &mut run, &self.units);
        for i in 0..run.typing.all.len() {
            let value = run.typing.all[i].value;
            if std::mem::replace(&mut run.typing.told[i], value) != value {
                self.told(&mut run, Input::Typed(i, value), &camera);
            }
        }
        if let Some(to) = here.filter(|_| run.inside) {
            self.told(&mut run, Input::Pointer(to), &camera);
        }
        let next = !run.pressed && ui.pressed(Button::Left);
        let let_go = run.pressed && view.is_some() && !ui.held(Button::Left);
        if next || let_go || ui.key("Return") {
            let slots = run.drag.slots();
            let nonsense = run.typing.all.iter().zip(&slots).find(|(n, (i, _))| {
                !n.text.is_empty() && n.read(&shown_unit(&self.units, unit_of(&run.drag, *i))).is_none()
            });
            let Some((number, _)) = nonsense.filter(|_| !run.pressed) else {
                let last = !next && !let_go;
                if last || run.drag.is_last() {
                    return self.end(ui, run, Input::Keep);
                }
                self.told(&mut run, Input::Next, &camera);
                (run.pressed, run.typing) = (false, Typing::default());
                self.drag = Some(run);
                return ui.again(0.0);
            };
            self.desk
                .tell(&format!("\"{}\" is not a number that fits here", number.shown()), true);
        }
        if view.is_some() {
            ui.asks.cursor = Cursor::Grab;
            ui.asks.endless = run.inside;
            ui.again(0.0);
        }
        self.drag = Some(run);
    }

    /// Tells the tool what was done, and does what it answers. True when it is over.
    fn told(&self, run: &mut Running, input: Input, camera: &Camera) -> bool {
        let told = run.drag.take(input, camera);
        if let Some(ask) = told.ask {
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
            Some(End::Kept(_)) | None => {}
        }
        told.end.is_some()
    }

    fn end(&mut self, ui: &mut Ui, mut run: Running, how: Input) {
        self.told(&mut run, how, &self.look.view().camera);
        ui.again(0.0);
    }

    /// The lines a tool goes along, and its numbers beside the pointer.
    pub(crate) fn tool_marks(&self, ui: &mut Ui, area: Rect, camera: &Camera) {
        let Some(run) = &self.drag else { return };
        let far = 100.0 * camera.distance;
        for guide in run.drag.guides() {
            let (lines, color) = match guide {
                Guide::Line(ends) => (vec![ends], t::VALUE),
                Guide::Axis { at, way, axis } => {
                    let end = |far: f64| std::array::from_fn(|r| at[r] + way[r] * far);
                    (vec![[at, end(far)], [at, end(-far)]], [X, Y, Z][axis])
                }
            };
            for ends in lines {
                if let Some([a, b]) = line_on_screen(camera, area, ends) {
                    line_beside(ui, self.strips.area, a, b, 1.5, color.thin(0.8));
                }
            }
        }
        let Some([x, y]) = ui.mouse().filter(|m| area.has(*m)) else {
            return;
        };
        let said = self.tool_numbers(run);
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
        let none_typed = |but: usize| typing.all.iter().skip(but).all(Number::is_empty);
        let follows = |i: usize| drag.tool().numbers[i].follows;
        // one size for all sides
        let same = follows(slots[0].0) == Follows::Times && lock == Lock::Free && none_typed(1);
        let shown = if same && typing.at == 0 {
            &slots[..1]
        } else {
            &slots[..]
        };
        let one = |(at, (i, k)): (usize, &(usize, usize))| {
            // as the scene shows them: 0.0001 m and 0.1 mm say the same
            let as_shown = shown_unit(&self.units, unit_of(drag, *i));
            let unit = match as_shown.shown.is_empty() {
                true => as_shown.kept,
                false => as_shown.shown,
            };
            let decimals = match unit_of(drag, *i) {
                "m" => 4.0,
                "°" => 2.0,
                _ => 3.0,
            };
            let decimals = (decimals - as_shown.out(1.0).log10()).ceil().clamp(0.0, 9.0) as usize;
            let typed = typing.all.get(at).filter(|n| !n.is_empty());
            let caret = if at == typing.at && !typing.is_empty() { "|" } else { "" };
            let value = match typed {
                None => {
                    let long = format!("{:.decimals$}", as_shown.out(drag.numbers(*i)[*k]) + 0.0);
                    let short = match decimals {
                        0 => &long,
                        _ => long.trim_end_matches('0').trim_end_matches('.'),
                    };
                    format!("{}{caret} {unit}", if short == "-0" { "0" } else { short })
                }
                Some(number) => format!("[{}{caret}] {unit}", number.shown()),
            };
            let input = drag.tool().numbers[*i].input;
            let name = match follows(*i) {
                Follows::Place | Follows::Turn | Follows::Times | Follows::Across if !same => AXES[*k],
                Follows::Place | Follows::Turn | Follows::Times | Follows::Across => "",
                _ => setting_of(drag, input).map_or("", |s| &s.name),
            };
            format!("{name} {}", value.trim_end()).trim_start().to_owned()
        };
        let own = if local && lock != Lock::Free { "   own axes" } else { "" };
        shown.iter().enumerate().map(one).collect::<Vec<_>>().join("   ") + own
    }

    /// The keys that go on with another tool, and which.
    fn other_tools(&self, drag: &Drag) -> Vec<(Name, &'static str)> {
        let now = drag.tool();
        let id = if now.leaves { "move" } else { now.command.id };
        if !OF_OBJECTS.contains(&id) {
            return vec![];
        }
        let others = OF_OBJECTS.into_iter().filter(|other| *other != id);
        let all = others.map(|other| (command(other).map_or("", |c| self.chosen.key(c)).into(), other));
        all.filter(|(key, _): &(Name, _)| !key.is_empty()).collect()
    }

    /// What the bar below says while a tool runs: what it does, its numbers, and what the keys do now.
    pub(crate) fn tool_says(&self) -> Option<[String; 2]> {
        let run = self.drag.as_ref()?;
        let numbers = self.tool_numbers(run);
        let name = run.drag.tool().command.name;
        let keep = if run.pressed { "Let go" } else { "Click, Enter" };
        let others = self.other_tools(&run.drag).into_iter();
        let other: String = others.map(|(key, tool)| format!("   {key}: {tool}")).collect();
        let keys = if run.typing.is_empty() {
            format!(
                "{keep}: keep   Escape: back   X Y Z: one axis   Shift+X: all but X   Digits: exact   Ctrl: steps   \
                 Shift: fine   Arrows: nudge{other}"
            )
        } else {
            "Enter: keep   Escape: back   Tab: next axis   -: minus   /: one part of   =: sums   Backspace: delete"
                .into()
        };
        Some([format!("{name}   {numbers}"), keys])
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
