// SPDX-License-Identifier: GPL-3.0-or-later
//! A number: click it and type, drag it, step it, copy it. It never changes one by itself: it says what the person wants.

use accesskit::{Action, ActionData, Role};

use crate::draw::{Rect, rect};
use crate::reckon::{dusted, plain, roll, trimmed};
use crate::theme as t;
use crate::ui::{Button, Cursor, Event, Id, Ui};
use crate::{Color, Entry, Face, TextField, Typed, Unit, reckon, reckon_all};

/// What a number may be, and how it is shown. All in the unit it is kept in.
#[derive(Clone, Copy, Debug)]
pub struct Numeric<'a> {
    pub low: f64,
    pub high: f64,
    /// Where it usually is: shown as a bar that fills up, and the way of a drag.
    pub usual: Option<[f64; 2]>,
    /// A drag stops at the ends of `usual`. Typing goes past them.
    pub stops: bool,
    pub step: f64,
    pub decimals: usize,
    pub whole: bool,
    pub unit: Unit<'a>,
    /// What 0 says instead of itself, where it leaves the size to whoever reads it.
    pub zero: &'a str,
    /// Several things show here, and they differ. The number is that of one of them.
    pub mixed: bool,
    /// Why it can't be changed.
    pub off: Option<&'a str>,
    /// The color of its edge when something else has a say in it.
    pub edge: Option<Color>,
    /// What is typed after a = may be kept, and give the number at every moment.
    pub says: Option<Says<'a>>,
    /// Its name on screen can be dragged like the number itself. With it go the others of `along`.
    pub name: Option<Rect>,
    pub along: &'a [Id],
    /// A drag straight down takes in other numbers of the same group.
    pub group: Option<Id>,
    /// The numbers that the arrows go over instead of by `step`, in order.
    pub rungs: &'a [f64],
}

/// Why an expression can't be kept; or else what it gives now, or why it gives nothing now.
pub type Tried = Result<Result<f64, String>, String>;

/// An expression, as far as a field has to know it.
#[derive(Clone, Copy)]
pub struct Says<'a> {
    /// The one it has, without the =.
    pub now: Option<&'a dyn Fn() -> String>,
    /// Why that gives no number now.
    pub wrong: Option<&'a str>,
    pub tries: &'a dyn Fn(&str) -> Tried,
}

impl std::fmt::Debug for Says<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?}, {:?}", self.now.map(|now| now()), self.wrong)
    }
}

/// What the person wants of a number.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub what: What,
    /// Changes with the same number are one gesture, and each takes the place of the one before.
    pub drag: Option<u64>,
    /// Other numbers that get the same.
    pub also: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    To(f64),
    /// Dragged or stepped to here, by so much in all since the gesture began.
    Slide {
        to: f64,
        by: f64,
    },
    /// `+=5mm`
    Add(f64),
    /// `*2`
    Times(f64),
    /// Several numbers were typed or pasted: they are for this one and those beside it.
    Row(Vec<f64>),
    /// An expression was typed, here without its =.
    Says(String),
    Default,
    /// The gesture was given up, and everything is as before it. Then it was this, a color as three numbers.
    Back(Vec<f64>),
}

/// A number that is being dragged. Numbers here are as they are shown.
pub(crate) struct Scrub {
    id: Id,
    /// Of the drag, for whoever does what it says.
    number: u64,
    since: f64,
    /// What it was, as it is kept.
    was: f64,
    from: f64,
    /// What the drag gave last, as it is kept.
    sent: f64,
    /// How far the mouse went, with Shift and Ctrl as they were at each moment.
    by: f64,
    went: bool,
    over: bool,
    /// It began on an arrow at one end.
    arrow: f64,
    /// Numbers that go along, those the drag went down over, and where it last went down.
    along: Vec<Id>,
    column: Option<(Id, f32)>,
    under: Vec<Id>,
    ladder: Option<Ladder>,
}

impl Scrub {
    /// Every number that shows it is dragged.
    pub(crate) fn lit(&self) -> impl Iterator<Item = &Id> {
        [&self.id].into_iter().chain(&self.along).chain(&self.under)
    }
}

/// A column of steps: up and down chooses one, sideways changes the number by it.
struct Ladder {
    steps: Vec<f64>,
    /// Where the first one is on screen.
    top: f32,
    x: f32,
    pick: usize,
    /// The number and the mouse when this step was picked.
    from: f64,
    start: f32,
}

/// Steps in quick order, by keys or by the wheel, are one gesture.
pub(crate) struct Nudge {
    id: Id,
    number: u64,
    from: f64,
    to: f64,
    at: f64,
}

const STILL: f32 = 3.0; // the hand may tremble so much in a click
const HOLD: f64 = 0.35; // seconds until the ladder opens
const RUNG: f32 = 28.0;
const RUNG_STEP: f32 = 8.0; // sideways, for one step
const ARROW: f32 = 15.0;

/// So many of these numbers on from here.
fn climbed(rungs: &[f64], from: f64, steps: f64) -> f64 {
    let below = rungs.partition_point(|r| *r < from - 1e-9) as f64;
    let on = rungs.iter().any(|r| (r - from).abs() < 1e-9);
    // between two, one step goes to the next of them
    let to = below + steps - f64::from(steps > 0.0 && !on);
    rungs[to.clamp(0.0, rungs.len() as f64 - 1.0) as usize]
}

fn slide(to: f64, from: f64, drag: u64, also: Vec<Id>) -> Change {
    Change {
        what: What::Slide { to, by: to - from },
        drag: Some(drag),
        also,
    }
}

impl Numeric<'_> {
    /// How many places say as much in the unit shown as `decimals` do in the one it is kept in.
    fn places(&self) -> usize {
        if self.whole {
            return 0;
        }
        (self.decimals as f64 - self.unit.out(1.0).log10() - 1e-9)
            .ceil()
            .clamp(0.0, 12.0) as usize
    }

    /// What a pixel of the hand is worth in a field this wide. The usual range is one width of the field, or of a wider one where it is
    /// narrow. A place goes both ways from zero and its range is only a guess, so there a pixel is little: 2 cm for one of 10 m to each
    /// side, and a step at least. Without a range a pixel is a step.
    fn pixel(&self, width: f32) -> f64 {
        let Some([low, high]) = self.usual else {
            return self.step();
        };
        let of = |wide: f64| self.unit.out((high - low) / f64::from(width).max(wide));
        match self.unit.kept == "m" && low < 0.0 {
            true => of(1000.0).max(self.step()).min(of(200.0)),
            false => of(200.0),
        }
    }

    /// The step as it is shown: a round one.
    fn step(&self) -> f64 {
        let step = self.unit.out(self.step.max(10f64.powi(-(self.decimals as i32))));
        if self.unit.kept == self.unit.shown {
            step
        } else {
            10f64.powf((step.log10() + 1e-9).floor())
        }
    }

    pub fn show(&self, x: f64) -> String {
        if x == 0.0 && !self.zero.is_empty() {
            return self.zero.into();
        }
        let (all, shown) = (self.places(), self.unit.out(x));
        // more than three places only where they say something
        let rough = (shown * 1000.0).round() / 1000.0;
        let few = if (shown - rough).abs() < 1e-9 { all.min(3) } else { all };
        self.unit.write(x, few)
    }

    /// What a field begins with when it is opened to type in.
    fn typed(&self, x: f64) -> String {
        if let Some(says) = self.says.and_then(|s| s.now) {
            return format!("={}", says());
        }
        let places = if self.whole { 0 } else { self.places() + 2 };
        trimmed(&plain(self.unit.out(x), places)).to_owned()
    }

    /// All of the number, with its unit.
    pub fn exact(&self, x: f64) -> String {
        let shown = self.unit.out(x);
        let (x, unit) = if self.unit.back(shown) == x {
            (shown, self.unit.shown)
        } else {
            (x, self.unit.kept)
        };
        // very long ones as 1e30
        let text = if x == 0.0 || (1e-9..1e15).contains(&x.abs()) {
            format!("{x}")
        } else {
            format!("{x:e}")
        };
        format!("{text} {unit}").trim_end().to_owned()
    }

    fn is_driven(&self) -> bool {
        self.says.is_some_and(|s| s.now.is_some())
    }

    /// What typed or pasted text asks for, or why it can't be read. Sums of numbers with units are done at once, also after a =.
    fn read(&self, text: &str) -> Result<What, String> {
        let bare = text.trim();
        let kept = bare.strip_prefix(['=', '#']);
        let why = match reckon(kept.filter(|_| bare.starts_with('#')).unwrap_or(bare), &self.unit) {
            Ok(Entry::To(x)) => return Ok(What::To(x)),
            Ok(Entry::Add(by)) => return Ok(What::Add(by)),
            Ok(Entry::Times(by)) => return Ok(What::Times(by)),
            Err(why) => why,
        };
        if let Some(all) = reckon_all(text, &self.unit) {
            return Ok(What::Row(all));
        }
        match (self.says, kept) {
            (Some(says), Some(kept)) => {
                let kept = kept.trim();
                (says.tries)(kept).map(|_| What::Says(kept.into()))
            }
            (Some(says), None) if (says.tries)(bare).is_ok() => {
                Err("Begin with = to have this worked out at every moment".into())
            }
            _ => Err(why),
        }
    }

    fn fit(&self, x: f64) -> f64 {
        let x = if self.whole { x.round() } else { x };
        x.clamp(self.low, self.high)
    }

    /// The nearest it may be, and what to say when that is something else.
    fn limit(&self, x: f64) -> (f64, Option<String>) {
        let fits = self.fit(x);
        let said = match () {
            () if x > self.high => Some(format!("At most {}", self.exact(self.high))),
            () if x < self.low => Some(format!("At least {}", self.exact(self.low))),
            () if fits != x => Some("Only whole numbers".into()),
            () => None,
        };
        (fits, said)
    }

    /// Where a drag or a step gets to. A number that is outside its usual range already isn't pulled in.
    fn reach(&self, from: f64, to: f64) -> f64 {
        let to = match self.usual.filter(|_| self.stops) {
            Some([a, b]) => to.clamp(a.min(from), b.max(from)),
            None => to,
        };
        self.fit(to)
    }

    /// From what is shown to what is kept, without the dust of the sums before.
    fn kept(&self, shown: f64, finer: usize) -> f64 {
        let places = self.places() + finer;
        self.unit.back(format!("{shown:.places$}").parse().unwrap_or(shown))
    }

    fn ladder(&self) -> Vec<f64> {
        let least = if self.whole {
            1.0
        } else {
            10f64.powi(-(self.places() as i32))
        };
        let span = match self.usual {
            Some([a, b]) => b - a,
            None => self.high - self.low,
        };
        let span = self.unit.out(span);
        let steps = (-6..=3).rev().map(|p| 10f64.powi(p));
        let all: Vec<f64> = steps.filter(|s| *s >= least * 0.999 && *s <= span).collect();
        if all.is_empty() { vec![least] } else { all }
    }
}

impl Ui {
    /// One number. What the person did to it comes back; nothing else changes it.
    pub fn number(&mut self, id: Id, r: Rect, label: &str, x: f64, how: &Numeric) -> Option<Change> {
        if self.opens.take_if(|o| *o == id).is_some() && how.off.is_none() {
            self.along.clear();
            self.begin_typing(id, &how.typed(x), true);
        }
        if self.typing(id) {
            return self.type_number(id, r, label, x, how);
        }
        let mut touch = self.touch(id, r);
        if let Some(name) = how.name {
            let by_name = self.touch(id.and("name"), name);
            if by_name.pressed {
                self.active = self.active.map(|(_, b)| (id, b));
                touch = by_name;
            }
            if by_name.hover {
                self.asks.cursor = Cursor::Wide;
            }
        }
        let on_name = how.name.is_some_and(|n| n.has(self.start));
        // let go of over the name, it is a click too
        let released = touch.down && self.released[Button::Left as usize];
        touch.clicked |= released && on_name && how.name.is_some_and(|n| self.over(n));
        if how.off.is_none() {
            self.stop(id, r);
        }
        if touch.hover {
            self.asks.cursor = Cursor::Wide;
        }
        let mut new = None;
        let mut shown = x;
        if let Some(why) = how.off {
            let tried =
                touch.clicked || touch.hover && !self.is_typing() && (self.key("Backspace") || self.key("Ctrl+V"));
            if tried {
                self.remark(id, why);
            }
        } else {
            let driven = how.is_driven();
            if !driven {
                new = self.steps(id, r, touch.hover, touch.focus, x, how);
            } else if touch.down
                && self.moved()[0] != 0.0
                && (self.mouse().is_some_and(|m| (m[0] - self.start[0]).abs() > STILL))
            {
                self.remark(id, "An expression says what this is. Click it to change that");
            }
            if driven {
            } else if (touch.pressed && self.held(Button::Left)) || touch.pressed && self.held(Button::Middle) {
                self.begin_scrub(id, r, touch.hover && !on_name, x, how, on_name);
            }
            if let Some(change) = self.scrub(id, r, touch.pressed, how) {
                new = Some(change);
            }
            if let Some(s) = self.scrub.as_ref().filter(|s| s.id == id && s.went) {
                shown = s.sent; // `x` can be a moment behind the hand
            }
            let click = touch.clicked && self.scrub.as_ref().is_none_or(|s| s.id != id || s.may_type());
            // Down over other numbers and let go without a way aside: one number is typed for all.
            let column = released
                && self
                    .scrub
                    .as_ref()
                    .is_some_and(|s| s.id == id && !s.under.is_empty() && s.may_type());
            if released || !touch.down {
                let ended = self.scrub.take_if(|s| s.id == id);
                let arrow = ended.as_ref().map_or(0.0, |s| s.arrow);
                if click && arrow != 0.0 {
                    new = Some(self.nudge(id, x, arrow, how));
                } else if click || column {
                    self.along = ended.map(|s| [s.along, s.under].concat()).unwrap_or_default();
                    self.begin_typing(id, &how.typed(x), true);
                    self.again(0.0);
                }
            }
            if touch.focus && self.key("Return") {
                self.along.clear();
                self.begin_typing(id, &how.typed(x), true);
                self.again(0.0);
            }
            if touch.hover && !self.is_typing() {
                new = self.keys_over(id, x, how).or(new);
            }
            new = self.pasted(id, how).or(new);
            new = self.asked(id, x, how).or(new);
        }
        if let Some(Change {
            what: What::Slide { to, .. } | What::To(to),
            ..
        }) = &new
        {
            shown = *to;
        }
        self.draw_number(id, r, label, shown, how, touch.hover, touch.focus);
        new
    }

    /// While it is typed in.
    fn type_number(&mut self, id: Id, r: Rect, label: &str, x: f64, how: &Numeric) -> Option<Change> {
        let along = self.along.clone();
        let change = |what, drag| Change {
            what,
            drag,
            also: along.clone(),
        };
        // the digit at the cursor goes up and down, and the picture follows
        let mut rolled = None;
        for (key, up) in [("Up", true), ("Down", false)] {
            if self.key(key) {
                self.typed.retain(|e| !matches!(e, Event::Key(k) if k.key == key));
                if let Some((text, at)) = self.text_so_far(id).and_then(|(text, at)| roll(text, at, up)) {
                    self.retype(id, &text, at);
                    rolled = Some(text);
                }
            }
        }
        let rolls = self.rolls.filter(|r| r.0 == id);
        let gesture = rolls.map(|r| r.1);
        let field = TextField {
            label,
            face: Face::Mono,
            lines: false,
            framed: true,
        };
        let typed = self.text_field(id, r, "", field);
        let (done, stays) = match typed {
            Some(Typed::Enter(text)) => (text, true),
            Some(Typed::Done(text)) => (text, false),
            Some(Typed::Back(_)) => {
                self.rolls = None;
                self.along.clear();
                return rolls.map(|(_, g, was)| change(What::Back(vec![was]), Some(g)));
            }
            Some(Typed::Now(_)) | None => {
                if let Some(text) = rolled
                    && let Ok(What::To(to)) = how.read(&text)
                {
                    let number = gesture.unwrap_or_else(|| self.gesture());
                    self.rolls = Some((id, number, rolls.map_or(x, |r| r.2)));
                    return Some(change(What::To(how.limit(to).0), Some(number)));
                }
                self.show_remark(id, r);
                let said = self.text_so_far(id).filter(|_| self.touched).and_then(|(text, _)| {
                    let text = text.trim();
                    // what is a number at a glance needs no answer
                    let clear = text
                        .trim_start_matches(['-', '+'])
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == '.');
                    let relative = how.mixed || !self.along.is_empty();
                    match how.read(text) {
                        _ if text.is_empty() || clear && !text.is_empty() && text != "." => None,
                        Ok(What::To(to)) => Some(format!("= {}", how.exact(to))),
                        Ok(What::Add(by)) if relative => Some(format!("Each one and {}", how.exact(by))),
                        Ok(What::Times(by)) if relative => Some(format!("Each one times {by}")),
                        Ok(What::Add(by)) => Some(format!("= {}", how.exact(dusted(x + by)))),
                        Ok(What::Times(by)) => Some(format!("= {}", how.exact(dusted(x * by)))),
                        Ok(What::Row(all)) => {
                            let all: Vec<String> = all.iter().map(|x| how.show(*x)).collect();
                            Some(format!("= {}", all.join(", ")))
                        }
                        Ok(What::Says(text)) => {
                            let now = how.says.and_then(|s| (s.tries)(&text).ok());
                            now.map(|now| match now {
                                Ok(x) => format!("= {} now", how.exact(how.fit(x))),
                                Err(why) => format!("Not now: {why}"),
                            })
                        }
                        Ok(_) => None,
                        Err(why) => Some(why),
                    }
                });
                if let Some(said) = said {
                    self.tell(r, said);
                }
                return None;
            }
        };
        let along = std::mem::take(&mut self.along);
        let several = how.mixed || !along.is_empty();
        // Left as it was offered: the exact number behind the rounded one stays, and those of all others it stands for.
        if !self.touched {
            self.rolls = None;
            return None;
        }
        match how.read(&done) {
            Ok(what) => {
                self.rolls = None;
                let limited = |ui: &mut Ui, x: f64| {
                    let (x, said) = how.limit(x);
                    if let Some(said) = said {
                        ui.remark(id, &said);
                    }
                    x
                };
                let what = match what {
                    What::To(to) => What::To(limited(self, to)),
                    What::Add(by) if how.is_driven() && !several => What::To(limited(self, x + by)),
                    What::Times(by) if how.is_driven() && !several => What::To(limited(self, x * by)),
                    What::Add(by) if !several => What::Add(limited(self, x + by) - x),
                    What::Times(by) if !several && how.fit(x * by) != x * by => What::To(limited(self, x * by)),
                    other => other,
                };
                Some(change(what, gesture))
            }
            Err(why) => {
                if stays {
                    // to mend it
                    self.begin_typing(id, &done, false);
                    self.along = along;
                    self.remark(id, &why);
                } else {
                    self.rolls = None;
                    self.remark(id, &format!("{why}\nIt is as it was"));
                }
                None
            }
        }
    }

    fn gesture(&mut self) -> u64 {
        self.drag += 1;
        (1 << 61) + self.drag
    }

    fn nudge(&mut self, id: Id, x: f64, steps: f64, how: &Numeric) -> Change {
        let time = self.input.time;
        let mut n = match self.nudge.take() {
            Some(n) if n.id == id && time - n.at < 1.0 => n,
            _ => Nudge {
                id,
                number: self.gesture(),
                from: x,
                to: x,
                at: time,
            },
        };
        let to = match how.rungs.is_empty() {
            true => how.kept(how.unit.out(n.to) + steps * how.step(), 2),
            false => climbed(how.rungs, n.to, steps),
        };
        (n.to, n.at) = (how.reach(n.from, to), time);
        let change = slide(n.to, n.from, n.number, vec![]);
        self.nudge = Some(n);
        change
    }

    /// The arrow keys, for the number Tab went to or the one under the mouse, and the wheel with Ctrl. The wheel alone scrolls the panel.
    fn steps(&mut self, id: Id, r: Rect, hover: bool, focus: bool, x: f64, how: &Numeric) -> Option<Change> {
        let mut by = 0.0;
        if hover && self.input.ctrl {
            let wheel = f64::from(self.wheel_over(r)[1]);
            by += if wheel == 0.0 { 0.0 } else { wheel.signum() };
        }
        if focus || hover && !self.is_typing() {
            for (key, step) in [("Up", 1.0), ("Right", 1.0), ("Down", -1.0), ("Left", -1.0)] {
                if self.key(key) {
                    by += step;
                }
            }
        }
        for (action, step) in [(Action::Increment, 1.0), (Action::Decrement, -1.0)] {
            if self.action(id, action).is_some() {
                by += step;
            }
        }
        (by != 0.0).then(|| self.nudge(id, x, by, how))
    }

    /// What a key does to the number under the mouse.
    fn keys_over(&mut self, id: Id, x: f64, how: &Numeric) -> Option<Change> {
        if self.key("Ctrl+C") {
            self.asks.copy = Some(how.exact(x));
        }
        if self.key("Ctrl+V") || self.key("Ctrl+Alt+V") {
            self.paste_into(id);
        }
        let what = if self.key("Backspace") {
            What::Default
        } else if !how.is_driven() && (self.key("-") || self.key("Num -")) {
            if how.fit(-x) == -x || how.mixed {
                What::Times(-1.0)
            } else {
                let (_, said) = how.limit(-x);
                self.remark(id, &said.unwrap_or_default());
                return None;
            }
        } else {
            return None;
        };
        self.typed.clear();
        Some(Change {
            what,
            drag: None,
            also: vec![],
        })
    }

    /// Has the clipboard put into this number.
    pub fn paste_into(&mut self, id: Id) {
        self.asks.paste = true;
        self.pastes = Some(id);
    }

    fn pasted(&mut self, id: Id, how: &Numeric) -> Option<Change> {
        let text = self.pasted_text(id)?;
        let what = match how.read(&text) {
            Ok(What::To(x)) => {
                let (x, said) = how.limit(x);
                if let Some(said) = said {
                    self.remark(id, &said);
                }
                What::To(x)
            }
            Ok(what) => what,
            Err(why) => {
                self.remark(id, &format!("What was copied is no number. {why}"));
                return None;
            }
        };
        Some(Change {
            what,
            drag: None,
            also: vec![],
        })
    }

    /// What a screen reader wants it to be.
    fn asked(&mut self, id: Id, x: f64, how: &Numeric) -> Option<Change> {
        let to = match self.action(id, Action::SetValue)?.data? {
            ActionData::NumericValue(to) if to.is_finite() => how.unit.back(to),
            ActionData::Value(text) => match reckon(&text, &how.unit) {
                Ok(entry) => entry.of(x),
                Err(why) => {
                    self.remark(id, &why);
                    return None;
                }
            },
            _ => return None,
        };
        Some(Change {
            what: What::To(how.fit(to)),
            drag: None,
            also: vec![],
        })
    }

    fn begin_scrub(&mut self, id: Id, r: Rect, hover: bool, x: f64, how: &Numeric, by_name: bool) {
        self.focus = Some(id);
        let arrow = match self.start[0] {
            _ if !hover || r.w < 5.0 * ARROW || self.held(Button::Middle) => 0.0,
            x if x < r.x + ARROW => -1.0,
            x if x > r.right() - ARROW => 1.0,
            _ => 0.0,
        };
        self.scrub = Some(Scrub {
            id,
            number: self.drag,
            since: self.input.time,
            was: x,
            from: how.unit.out(x),
            sent: x,
            by: 0.0,
            went: false,
            over: false,
            arrow,
            along: if by_name { how.along.to_vec() } else { vec![] },
            column: None,
            under: vec![],
            ladder: None,
        });
        if self.held(Button::Middle) {
            self.unzoomed(|ui| ui.open_ladder(how));
        }
    }

    fn open_ladder(&mut self, how: &Numeric) {
        let (Some(s), Some([x, y])) = (&mut self.scrub, self.input.mouse) else {
            return;
        };
        let steps = how.ladder();
        let step = how.step();
        let near = |s: &f64| (s.log10() - step.log10()).abs();
        let pick = (0..steps.len()).min_by(|a, b| near(&steps[*a]).total_cmp(&near(&steps[*b])));
        let pick = pick.unwrap_or(0);
        let tall = steps.len() as f32 * RUNG;
        let top = (y - (pick as f32 + 0.5) * RUNG)
            .min(self.input.size[1] - tall - 4.0)
            .max(4.0);
        s.ladder = Some(Ladder {
            pick: (((y - top) / RUNG) as usize).min(steps.len() - 1),
            steps,
            top,
            x,
            from: how.unit.out(s.sent),
            start: x,
        });
    }

    /// Goes on with a drag, of this number or down over it. A hand moves as far on a small card as in a big panel.
    fn scrub(&mut self, id: Id, r: Rect, pressed: bool, how: &Numeric) -> Option<Change> {
        let r = self.in_window(r);
        self.unzoomed(|ui| ui.scrub_in_window(id, r, pressed, how))
    }

    fn scrub_in_window(&mut self, id: Id, r: Rect, pressed: bool, how: &Numeric) -> Option<Change> {
        let mouse = self.mouse()?;
        let (start, moved, time) = (self.start, self.moved()[0], self.input.time);
        let (fine, steps) = (self.input.shift, self.input.ctrl);
        let mut s = self.scrub.take()?;
        if s.id != id {
            if let Some((group, _)) = s.column
                && !s.went
                && how.group == Some(group)
            {
                let (low, high) = (start[1].min(mouse[1]), start[1].max(mouse[1]));
                let under = r.y < high && r.bottom() > low && (r.x..r.right()).contains(&mouse[0]);
                s.under.retain(|u| *u != id);
                if under && !s.along.contains(&id) {
                    s.under.push(id);
                }
            }
            self.scrub = Some(s);
            return None;
        }
        self.asks.cursor = Cursor::Wide;
        let give_up = self.key("Escape") || self.pressed(Button::Right);
        if give_up && !s.over {
            (s.over, s.ladder) = (true, None);
            let sent = s.went && s.sent != s.was;
            s.sent = s.was;
            let (number, was) = (s.number, s.was);
            self.scrub = Some(s);
            return sent.then_some(Change {
                what: What::Back(vec![was]),
                drag: Some(number),
                also: vec![],
            });
        }
        if pressed || s.over {
            self.again(HOLD);
            self.scrub = Some(s);
            return None;
        }
        let way = [mouse[0] - start[0], mouse[1] - start[1]];
        let to = if let Some(l) = &mut s.ladder {
            let pick = (((mouse[1] - l.top) / RUNG).max(0.0) as usize).min(l.steps.len() - 1);
            if pick != l.pick {
                (l.pick, l.from, l.start) = (pick, how.unit.out(s.sent), mouse[0]);
            }
            let many = f64::from(((mouse[0] - l.start) / RUNG_STEP).trunc());
            s.went |= many != 0.0;
            how.kept(l.from + many * l.steps[l.pick], 6)
        } else {
            if s.column.is_none()
                && !s.went
                && how.group.is_some()
                && way[1].abs() > 10.0
                && way[1].abs() > 2.0 * way[0].abs()
            {
                s.column = how.group.map(|g| (g, mouse[0]));
            }
            match &mut s.column {
                Some((_, x)) if !s.went => {
                    if s.under.is_empty()
                        || (mouse[1] - self.last_mouse[1]).abs() > (mouse[0] - self.last_mouse[0]).abs()
                    {
                        *x = mouse[0];
                    }
                    s.went = (mouse[0] - *x).abs() > 2.0 * STILL;
                    (s.by, s.arrow) = (0.0, 0.0);
                }
                _ => {
                    s.went |= way[0].abs() > STILL;
                    let pixel = how.pixel(r.w);
                    s.by += f64::from(moved) * pixel * if fine { 0.1 } else { 1.0 };
                }
            }
            let still = !s.went && s.column.is_none() && way[1].abs() <= STILL && self.held(Button::Left);
            if still {
                let left = HOLD - (time - s.since);
                if left <= 0.0 && s.arrow == 0.0 {
                    self.scrub = Some(s);
                    self.open_ladder(how);
                    self.again(0.0);
                    return None;
                }
                self.again(left.max(0.01));
            }
            let least = if how.whole {
                1.0
            } else {
                10f64.powi(-(how.places() as i32))
            };
            let step = how.step();
            let round = match (steps, fine) {
                (true, false) => step * 10.0,
                (true, true) => step,
                (false, true) => (step / 10.0).max(least / 10.0),
                (false, false) => step,
            };
            let round = if how.whole { round.max(1.0) } else { round };
            // One place more than is shown is there for whoever goes slowly.
            how.kept(((s.from + s.by) / round).round() * round, 1)
        };
        let mut new = None;
        if s.went {
            let to = how.reach(s.was, to);
            if to != s.sent {
                s.sent = to;
                let also = [&s.along[..], &s.under[..]].concat();
                new = Some(slide(to, s.was, s.number, also));
            }
        }
        if let Some(l) = &s.ladder {
            self.draw_ladder(l, how, s.sent);
        }
        self.scrub = Some(s);
        new
    }

    fn draw_ladder(&mut self, l: &Ladder, how: &Numeric, now: f64) {
        let size = self.input.size;
        let layer = std::mem::replace(&mut self.layer, 1);
        let before = std::mem::replace(&mut self.clip, vec![rect(0.0, 0.0, size[0], size[1])]);
        let tall = l.steps.len() as f32 * RUNG;
        let x = (l.x - 40.0).clamp(4.0, (size[0] - 170.0).max(4.0));
        self.framed(rect(x, l.top, 80.0, tall), t::PANEL, t::EDGE, t::PANEL_RADIUS);
        for (i, step) in l.steps.iter().enumerate() {
            let r = rect(x, l.top + i as f32 * RUNG, 80.0, RUNG);
            let on = i == l.pick;
            if on {
                self.framed(r.inside(2.0), t::LATCH, t::AMBER, t::RADIUS);
                let text = how.show(now);
                let w = self.width(&text, Face::Mono, t::SMALL) + 16.0;
                let beside = rect(r.right() + 4.0, r.y + 2.0, w, RUNG - 4.0);
                self.framed(beside, t::INPUT, t::EDGE, t::RADIUS);
                self.centered(beside, &text, Face::Mono, t::SMALL, t::VALUE);
            }
            let color = if on { t::VALUE } else { t::TEXT_SOFT };
            self.centered(r, &format!("{step}"), Face::Mono, t::SMALL, color);
        }
        self.clip = before;
        self.layer = layer;
    }

    #[allow(clippy::too_many_arguments)] // all of it is one picture of one thing
    fn draw_number(&mut self, id: Id, r: Rect, label: &str, x: f64, how: &Numeric, hover: bool, focus: bool) {
        let dragged = self
            .scrub
            .as_ref()
            .filter(|s| s.went || !s.under.is_empty() || s.ladder.is_some());
        let goes = dragged.is_some_and(|s| s.id == id || s.along.contains(&id) || s.under.contains(&id));
        let waits = self.is_typing() && self.along.contains(&id);
        let edge = match () {
            () if goes || waits => t::AMBER,
            () if how.says.is_some_and(|s| s.wrong.is_some()) => t::ERROR,
            () if how.is_driven() => t::DRIVEN,
            () if how.edge.is_some() => how.edge.unwrap_or(t::EDGE),
            () if (hover || focus) && how.off.is_none() => t::BUTTON_EDGE,
            () => t::EDGE,
        };
        self.framed(r, if how.off.is_some() { t::PANEL } else { t::INPUT }, edge, t::RADIUS);
        if focus {
            self.ring(id, r);
        }
        let mine = dragged_by(self, id);
        let mixed = how.mixed && !mine;
        if let Some([low, high]) = how.usual
            && low >= how.low
            && how.high.is_finite()
            && !mixed
        {
            let part = ((x - low) / (high - low)).clamp(0.0, 1.0) as f32;
            let track = rect(r.x + 6.0, r.bottom() - 5.0, r.w - 12.0, 2.0);
            self.fill(track, t::EDGE, 1.0);
            let color = if how.off.is_some() { t::TEXT_OFF } else { t::FILL };
            self.fill(rect(track.x, track.y, track.w * part, 2.0), color, 1.0);
        }
        let mut inner = r.shrink(6.0, 0.0);
        if let Some(says) = how.says.filter(|s| s.now.is_some()) {
            let mark = inner.left(10.0);
            inner.w += 3.0;
            match says.wrong {
                Some(_) => self.icon(mark, "error", 12.0, t::ERROR),
                None => self.centered(mark, "=", Face::Mono, t::SMALL, t::DRIVEN),
            }
        } else if hover && how.off.is_none() && r.w >= 5.0 * ARROW && self.scrub.is_none() {
            for (x, sign) in [(r.x, "‹"), (r.right() - ARROW, "›")] {
                self.centered(rect(x, r.y, ARROW, r.h), sign, Face::Plain, t::TITLE, t::TEXT_FAINT);
            }
            inner = r.shrink(ARROW, 0.0);
        }
        let text = if mixed { "differs".to_owned() } else { how.show(x) };
        // where there is little room the number says more than its unit
        let mut bare = *how;
        bare.unit.split = false;
        let bare = bare.show(x).trim_end_matches(how.unit.shown).trim_end().to_owned();
        let shorter = if mixed {
            ["—".to_owned(), "—".into()]
        } else {
            [text.replace(' ', ""), bare]
        };
        // all letters of this face are as wide, so nothing is shaped only to be measured
        let letter = self.width("0", Face::Mono, t::SMALL);
        let fits = |text: &str| text.chars().count() as f32 * letter <= inner.w;
        let seen = match () {
            () if fits(&text) => text.clone(),
            () if how.unit.split && fits(&shorter[0]) => shorter[0].clone(),
            () => {
                // then fewer places, as many as there is room for
                let places = shorter[1].split_once('.').map_or(0, |(_, all)| all.len());
                let rounded = shorter[1].parse::<f64>().ok().and_then(|x| {
                    let mut all = (0..places).rev().map(|places| format!("{x:.places$}"));
                    all.find(|text| fits(text))
                });
                rounded.filter(|_| !fits(&shorter[1])).unwrap_or(shorter[1].clone())
            }
        };
        let w = self.width(&seen, Face::Mono, t::SMALL).min(inner.w);
        let color = if mixed || how.off.is_some() {
            t::TEXT_OFF
        } else {
            t::VALUE
        };
        self.label(inner.cut_right(w), &seen, Face::Mono, t::SMALL, color);
        self.show_remark(id, r);
        let shown = how.unit.out(x);
        self.say(id, Role::SpinButton, label, r, |n| {
            n.set_numeric_value(shown);
            n.set_min_numeric_value(how.unit.out(how.low));
            n.set_max_numeric_value(how.unit.out(how.high));
            n.set_numeric_value_step(how.step());
            n.set_value(text);
            if how.off.is_some() {
                n.set_disabled();
                return;
            }
            for a in [
                Action::Focus,
                Action::Click,
                Action::SetValue,
                Action::Increment,
                Action::Decrement,
            ] {
                n.add_action(a);
            }
        });
    }
}

fn dragged_by(ui: &Ui, id: Id) -> bool {
    ui.scrub.as_ref().is_some_and(|s| s.id == id && s.went)
}

impl Scrub {
    /// Letting go now is a click.
    fn may_type(&self) -> bool {
        !self.went && !self.over && self.ladder.is_none()
    }
}
