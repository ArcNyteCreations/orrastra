// SPDX-License-Identifier: GPL-3.0-or-later
//! The hand and the keys while a tool runs in the 3D view. This is the same for all tools: what each one does with its numbers is
//! in [`Drag`].

use orrastra_core::{Camera, Drag, Hold, Lock, Tool, command};
use orrastra_scene::{Name, Units, Value};
use orrastra_ui::{Button, Cursor, Entry, Face, Rect, Ui, Unit, reckon, rect, theme as t};

use crate::Inside;
use crate::overlays::{X, Y, Z, line_on_screen};
use crate::side::shown_unit;
use crate::view::pointer;

const AXES: [&str; 3] = ["X", "Y", "Z"];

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

/// Numbers typed while a tool runs, one for each axis it goes along.
#[derive(Default)]
struct Typing {
    all: [Number; 3],
    at: usize,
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
        self.all[self.at].sums
    }

    /// As many as there are axes. The one that is typed stays.
    fn fit(&mut self, many: usize) {
        if self.at >= many {
            self.all.swap(0, self.at);
            self.at = 0;
        }
        self.all[many..].fill(Number::default());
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

    /// Starts a tool on what is picked, as G, R and S do. It changes nothing until the mouse moves or a number is typed. With
    /// `pressed` the mouse went down there, and it runs until that is let go of.
    pub(crate) fn begin_tool(&mut self, ui: &mut Ui, tool: Tool, pressed: Option<[f32; 2]>) {
        self.begin(ui, tool, pressed, tool.command());
    }

    /// Copies what is picked, and moves the copies.
    pub(crate) fn begin_copy(&mut self, ui: &mut Ui, command: &'static str) {
        self.begin(ui, Tool::Move, None, command);
        if let Some(run) = &self.drag {
            self.desk.ask(run.drag.ask(&self.look.view().camera));
        }
    }

    fn begin(&mut self, ui: &mut Ui, tool: Tool, pressed: Option<[f32; 2]>, command: &'static str) {
        let handling = self.look.handling;
        let Some(hold) = Hold::of(&self.now, self.time(), &self.in_reach(), handling.pivot) else {
            self.desk.tell("Nothing is picked", true);
            return;
        };
        let here = self.view_is_here();
        let from = pressed.or(ui.mouse().filter(|m| here && self.view_area.has(*m)));
        let number = (1 << 62) + ui.drag;
        ui.drag += 1;
        let start = pointer(ui, self.view_area, from.unwrap_or(self.view_area.middle()));
        self.drag = Some(Running {
            drag: Drag::new(tool, hold, handling.local, start, number).giving(command),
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
        let mut changed = false;
        if let (Some((view, _)), Some(to)) = (mouse, here) {
            let was = run.seen.replace((camera, view));
            if let Some((was, place)) = was.filter(|was| run.inside && *was != (camera, view)) {
                changed |= run.drag.view_jumped(&was, to, place == view) && run.typing.is_empty();
            }
        }
        if let Some((view, mouse)) = mouse.filter(|(view, m)| !run.inside && view.has(*m)) {
            let to = pointer(ui, view, mouse);
            let from = pointer(ui, view, view.middle());
            run.drag.view_moves(&camera, from, to);
            run.inside = true;
        }
        if ui.key("Escape") || ui.key("Ctrl+Z") || ui.pressed(Button::Right) || ui.away && view.is_some() {
            return self.give_up(ui, run);
        }
        // the tool goes on with another, and what this one did is taken back
        if run.typing.is_empty() {
            let others = self.other_tools(run.drag.tool);
            if let Some((_, tool)) = others.into_iter().find(|(key, _)| ui.key(key)) {
                self.give_up(ui, run);
                self.next = Some(tool); // once that is done
                return;
            }
        }
        if !run.typing.sums() {
            for (i, axis) in AXES.into_iter().enumerate() {
                for (key, plane) in [(axis.to_owned(), false), (format!("Shift+{axis}"), true)] {
                    if ui.key(&key) {
                        run.drag.press(i, plane, self.look.handling);
                        changed = true;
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
                        run.drag.nudge(&camera, way, fine);
                        changed = true;
                    }
                }
            }
        }
        changed |= type_into(ui, &mut run, &camera, &self.units);
        if let Some(to) = here.filter(|_| run.inside) {
            changed |= run.drag.follow(&camera, to) && run.typing.is_empty();
        }
        if changed {
            self.desk.ask(run.drag.ask(&camera));
        }
        let kept = match run.pressed {
            true => view.is_some() && !ui.held(Button::Left),
            false => ui.pressed(Button::Left),
        };
        if kept || ui.key("Return") {
            let unit = shown_unit(&self.units, run.drag.tool.unit());
            let nonsense = run
                .typing
                .all
                .iter()
                .find(|n| !n.text.is_empty() && n.read(&unit).is_none());
            let Some(number) = nonsense.filter(|_| !run.pressed) else {
                ui.again(0.0);
                return;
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

    /// Takes back what the tool did. A copy that was made stays where it was made.
    fn give_up(&mut self, ui: &mut Ui, run: Running) {
        ui.again(0.0);
        if run.drag.command() == run.drag.tool.command() {
            self.desk.take_back(run.drag.number);
        } else {
            self.desk.ask(run.drag.at_rest());
            self.desk
                .tell("The copy is there, in the same place. Undo takes it away", false);
        }
    }

    /// The lines a tool goes along, and its numbers beside the pointer.
    pub(crate) fn tool_marks(&self, ui: &mut Ui, area: Rect, camera: &Camera) {
        let Some(run) = &self.drag else { return };
        let (drag, axes) = (&run.drag, run.drag.axes());
        let lines: Vec<usize> = match drag.lock {
            Lock::Free => vec![],
            Lock::Axis(i) => vec![i],
            Lock::Plane(not) => (0..3).filter(|i| *i != not).collect(),
        };
        let far = 100.0 * camera.distance;
        for i in lines {
            let end = |far: f64| std::array::from_fn(|r| drag.hold.middle[r] + axes[r][i] * far);
            for ends in [[end(0.0), end(far)], [end(0.0), end(-far)]] {
                if let Some([a, b]) = line_on_screen(camera, area, ends) {
                    ui.line(a, b, 1.5, [X, Y, Z][i].thin(0.8));
                }
            }
        }
        let Some([x, y]) = ui.mouse().filter(|m| area.has(*m)) else {
            return;
        };
        let said = self.tool_numbers(run, camera);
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
    fn tool_numbers(&self, run: &Running, camera: &Camera) -> String {
        let (drag, typing) = (&run.drag, &run.typing);
        // as the scene shows them: 0.0001 m and 0.1 mm say the same
        let (as_shown, numbers) = (shown_unit(&self.units, drag.tool.unit()), drag.numbers(camera));
        let unit = if as_shown.shown.is_empty() {
            as_shown.kept
        } else {
            as_shown.shown
        };
        let decimals = match drag.tool {
            Tool::Move => 4.0,
            Tool::Rotate => 2.0,
            Tool::Scale => 3.0,
        };
        let decimals = (decimals - as_shown.out(1.0).log10()).ceil().clamp(0.0, 9.0) as usize;
        let slots = drag.slots(camera);
        let same = drag.tool == Tool::Scale && drag.lock == Lock::Free && typing.all[1..].iter().all(Number::is_empty);
        let shown = if same && typing.at == 0 {
            &slots[..1]
        } else {
            &slots[..]
        };
        let one = |(i, axis): (usize, &usize)| {
            let number = &typing.all[i];
            let caret = if i == typing.at && !typing.is_empty() { "|" } else { "" };
            let value = if number.is_empty() {
                let long = format!("{:.decimals$}", as_shown.out(numbers[*axis]) + 0.0);
                let short = if decimals > 0 {
                    long.trim_end_matches('0').trim_end_matches('.')
                } else {
                    &long
                };
                format!("{}{caret} {unit}", if short == "-0" { "0" } else { short })
            } else {
                format!("[{}{caret}] {unit}", number.shown())
            };
            let name = if same { "" } else { AXES[*axis] };
            format!("{name} {}", value.trim_end()).trim_start().to_owned()
        };
        let own = if drag.local && drag.lock != Lock::Free && drag.tool != Tool::Scale {
            "   own axes"
        } else {
            ""
        };
        shown.iter().enumerate().map(one).collect::<Vec<_>>().join("   ") + own
    }

    /// The keys that go on with another tool.
    fn other_tools(&self, but: Tool) -> Vec<(Name, Tool)> {
        let tools = [Tool::Move, Tool::Rotate, Tool::Scale].into_iter();
        let key = |tool: &Tool| command(tool.command()).map_or("", |c| self.chosen.key(c)).into();
        let all = tools.filter(|tool| *tool != but).map(|tool| (key(&tool), tool));
        all.filter(|(key, _): &(Name, Tool)| !key.is_empty()).collect()
    }

    /// What the bar below says while a tool runs: what it does, its numbers, and what the keys do now.
    pub(crate) fn tool_says(&self) -> Option<[String; 2]> {
        let run = self.drag.as_ref()?;
        let numbers = self.tool_numbers(run, &self.look.view().camera);
        let name = command(run.drag.command()).map_or("", |c| c.name);
        let keep = if run.pressed { "Let go" } else { "Click, Enter" };
        let others = self.other_tools(run.drag.tool).into_iter();
        let other: String = others
            .map(|(key, tool)| format!("   {key}: {}", tool.command()))
            .collect();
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

/// Takes the numbers that are typed. True when that changed something.
fn type_into(ui: &mut Ui, run: &mut Running, camera: &Camera, units: &Units) -> bool {
    let typing = &mut run.typing;
    let many = run.drag.slots(camera).len();
    typing.fit(many);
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
        *typing = Typing::default();
    }
    let unit = shown_unit(units, run.drag.tool.unit());
    typing.all.iter_mut().for_each(|n| n.work_out(&unit));
    let typed = [0, 1, 2].map(|i| typing.all[i].value);
    std::mem::replace(&mut run.drag.typed, typed) != typed
}
