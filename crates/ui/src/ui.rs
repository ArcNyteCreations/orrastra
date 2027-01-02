// SPDX-License-Identifier: GPL-3.0-or-later
//! The toolkit's core: what the mouse and the keys do to what is on screen now. A window's inside is described anew for
//! every picture, so what is shown can't differ from the data; only what a person is in the middle of is kept here.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use accesskit::{Action, ActionRequest, Node, NodeId, Rect as AccessRect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};

use crate::color::{Mixing, Rgb};
use crate::draw::{Color, Draw, Frame, Quad, Rect, Sheet, rect};
use crate::drawn::{CurvePoint, Held, RampStop};
use crate::eyedropper::{Eyedropper, Under};
use crate::number::{Nudge, Scrub};
use crate::text_field::Editing;
use crate::theme as t;
use crate::{Face, Text, Theme};

thread_local! {
    /// The part of the window whose inside is being described, see [`Ui::ids_of`].
    static WHOSE: Cell<u64> = const { Cell::new(0) };
}

/// Names one thing on screen, the same one in every picture. The same words name different things in different parts of the
/// window ([`Ui::ids_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl Id {
    pub fn of(what: impl Hash) -> Id {
        let mut h = std::hash::DefaultHasher::new();
        (WHOSE.get(), what).hash(&mut h);
        Id(h.finish() | 2) // 0 and 1 are taken
    }

    pub fn and(self, what: impl Hash) -> Id {
        Id::of((self.0, what))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

impl Button {
    pub(crate) const ALL: [Button; 3] = [Button::Left, Button::Middle, Button::Right];
}

/// A key with what is held beside it. `key` is written as in the list of commands: "Z", "F3", "Num 1", "Delete".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stroke {
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// It is still down from before.
    pub again: bool,
}

impl Stroke {
    /// A key that only changes what others mean, going down by itself: Ctrl before the A of Ctrl+A.
    pub fn is_held(&self) -> bool {
        ["Control", "Shift", "Alt", "AltGraph", "Super", "Meta"].contains(&&*self.key)
    }

    /// "Ctrl+Shift+Z"
    pub fn name(&self) -> String {
        let held = [(self.ctrl, "Ctrl+"), (self.shift, "Shift+"), (self.alt, "Alt+")];
        let held: String = held.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
        held + &self.key
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The mouse went down, for the first, second or third time in short order.
    Press(Button, u8),
    Release(Button),
    /// In lines, to the right and down.
    Wheel([f32; 2]),
    Key(Stroke),
    /// A key was let go.
    KeyUp,
    /// Letters that were typed, also by an input method at its end.
    Text(String),
    /// Letters an input method is still at, and where its own cursor is in them.
    Compose(String, Option<(usize, usize)>),
    /// From a screen reader.
    Access(ActionRequest),
    /// What Paste brought.
    Paste(String),
    /// The person went to another window.
    Away,
}

/// How a pen is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    /// From 0 to 1. A pen that can't tell always presses fully.
    pub pressure: f32,
    /// How far it leans to the right and away on the screen, in degrees.
    pub tilt: [f32; 2],
    /// How far it is turned about itself against the clock, in degrees.
    pub turn: f32,
    /// Its other end is down, the eraser.
    pub flipped: bool,
}

/// A place the mouse or the pen came by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passed {
    pub at: [f32; 2],
    pub time: f64,
    pub pen: Option<Pen>,
}

/// What happened since the last picture, and the window as it is now. In points; a point is `scale` pixels.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub size: [f32; 2],
    pub scale: f32,
    pub time: f64,
    pub mouse: Option<[f32; 2]>,
    /// The mouse is a pen, held like this.
    pub pen: Option<Pen>,
    /// All places it came by since the last picture.
    pub path: Vec<Passed>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// The keys that are down, by where they are: "W" is the key that types W on an American keyboard.
    pub down: Vec<String>,
    /// How far a 3D mouse is pushed and turned, from -1 to 1: to the right, up, toward the person, then about these.
    pub push: [f32; 6],
    pub events: Vec<Event>,
    /// What the eyedropper sees, as long as [`Asks::eyedropper`] wants to know.
    pub under: Option<Under>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
    Wide,
    Tall,
    Grab,
    Cross,
}

/// What a picture asks of the window around it.
#[derive(Default)]
pub struct Asks {
    pub cursor: Cursor,
    /// Put this on the clipboard.
    pub copy: Option<String>,
    /// Bring what is on the clipboard, as [`Event::Paste`].
    pub paste: bool,
    /// Text is being typed here: where the input method's own window goes, in points.
    pub typing: Option<Rect>,
    /// The mouse goes on where the screen ends: what is dragged has no end.
    pub endless: bool,
    /// A color is taken from the screen: say what is under the mouse, and keep its buttons from everything else.
    pub eyedropper: bool,
    /// Keep this color among the saved ones, or no longer.
    pub swatch: Option<(Rgb, bool)>,
    /// Make another picture after this many seconds, though nothing happens.
    pub again: Option<f64>,
}

/// What the mouse does to one thing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    pub hover: bool,
    pub down: bool,
    pub pressed: bool,
    pub clicked: bool,
    pub right: bool,
    pub double: bool,
    pub focus: bool,
}

/// What is open over everything else: a menu, a list, a question. While it is, the rest takes no mouse.
pub(crate) struct Popup {
    pub id: Id,
    /// What it belongs to.
    pub by: Rect,
    area: Rect,
    fresh: bool,
    /// Picked with the keys.
    pub row: Option<usize>,
    /// The line of a menu that would be chosen now, by the mouse or the keys.
    pub lit: Option<usize>,
    /// What had the keys before. It gets them back.
    back: Option<Id>,
    /// The line of a menu the mouse is on.
    pub over: Option<usize>,
    pub is_menu: bool,
    /// What was typed to find a line of a list.
    pub query: String,
    /// The mouse button that opened it is still down: letting it go on a line takes that one.
    pub by_hold: Option<Button>,
    /// The key that opened it is still down.
    pub by_key: bool,
}

/// How the window's points go over into pixels, and where the mouse is in them. Two of these are swapped while something is drawn
/// smaller or bigger ([`Ui::zoomed`]).
struct Points {
    scale: f32,
    shift: [f32; 2],
    mouse: Option<[f32; 2]>,
    last_mouse: [f32; 2],
    start: [f32; 2],
    clip: Vec<Rect>,
}

/// Something Tab reaches.
#[derive(Clone, Copy)]
struct Stop {
    id: Id,
    r: Rect,
    /// The part it scrolls with, and where that is.
    scroll: Option<(Id, Rect)>,
}

/// What a part of the window drew, to draw it again where nothing about it changed. See [`Ui::kept`].
pub struct Kept {
    around: Around,
    quads: Vec<Quad>,
    stops: Vec<Stop>,
}

/// What a part looks like depends on this too, beside what it shows.
#[derive(PartialEq)]
struct Around {
    scale: f32,
    shift: [f32; 2],
    clip: Option<Rect>,
    letters: u64,
    focus: Option<(Id, bool)>,
    /// Numbers that go along with the one that is dragged or typed in.
    lit: Vec<Id>,
    typing: bool,
}

const LAYERS: usize = 4; // the window, what is open over it, a list opened from that, the tooltip

pub struct Ui {
    pub text: Text,
    pub theme: Theme,
    pub input: Input,
    pub asks: Asks,
    /// Keys nobody has used yet. A field that is typed in takes them first.
    pub keys: Vec<Stroke>,
    pub wheel: [f32; 2],
    /// Counts drags, so every command of one has the same number.
    pub drag: u64,
    pub(crate) scrub: Option<Scrub>,
    pub(crate) nudge: Option<Nudge>,
    /// The number whose digits are stepped while it is typed in, and the gesture that makes.
    pub(crate) rolls: Option<(Id, u64, f64)>,
    /// Numbers beside the one that is typed in, which get the same.
    pub(crate) along: Vec<Id>,
    /// The number that waits for what is on the clipboard.
    pub(crate) pastes: Option<Id>,
    /// The color that is being picked, and those picked before.
    pub(crate) mixing: Option<Mixing>,
    pub(crate) recent: Vec<Rgb>,
    /// Colors the person saved. The window says which.
    pub swatches: Vec<Rgb>,
    /// Whether the program can look at the screen.
    pub sees_screen: bool,
    pub(crate) eyedropper: Option<Eyedropper>,
    /// A color that is drawn from its field to another one.
    pub(crate) carried: Option<Rgb>,
    /// The ramp and the curve that were worked in last.
    pub(crate) ramp: Option<Held<RampStop>>,
    pub(crate) curve: Option<Held<CurvePoint>>,
    /// Something to say about one field, and until when.
    remark: Option<(Id, String, f64)>,
    /// What a press on a switch turned it to. Others the mouse comes over get the same.
    sweep: Option<bool>,
    pub(crate) typed: Vec<Event>,
    pressed: [u8; 3],
    pub(crate) released: [bool; 3],
    pub(crate) key_up: bool,
    /// The person went to another window: what they held is let go of.
    pub away: bool,
    held: [bool; 3],
    /// Where the mouse went down.
    pub start: [f32; 2],
    pub(crate) last_mouse: [f32; 2],
    pub(crate) active: Option<(Id, Button)>,
    pub focus: Option<Id>,
    focus_shown: bool, // moved by keys: draw a ring
    stops: Vec<Stop>,
    /// The field Tab was pressed in.
    pub(crate) left: Option<Id>,
    /// The number Tab went to from another: it opens to be typed in.
    pub(crate) opens: Option<Id>,
    /// Whether anything was changed in the field that was typed in last.
    pub(crate) touched: bool,
    pub(crate) clip: Vec<Rect>,
    /// Where the first point is, in pixels.
    pub(crate) shift: [f32; 2],
    /// The points of the window itself, while others are used.
    outer: Option<Points>,
    pub(crate) layer: usize,
    layers: [Vec<Quad>; LAYERS],
    sheets: Vec<(usize, Draw)>,
    pub(crate) editors: HashMap<Id, Editing>,
    pub(crate) popup: Option<Popup>,
    /// What the list that is open was opened from. It stays, and is used again when the list is gone.
    under: Option<Popup>,
    pub(crate) scrolls: HashMap<Id, f32>,
    /// The parts that scroll around what is described now, the innermost last.
    pub(crate) scrollers: Vec<(Id, Rect)>,
    hover_since: Option<(Id, f64)>,
    tip: Option<(Rect, String)>,
    /// When a tooltip was last on screen: the next one comes sooner.
    tip_seen: f64,
    /// Something was pressed, so there are no tooltips until the mouse moves on.
    hushed: bool,
    /// Whether to say what things are. Why something can't be used is said in any case.
    pub tips: bool,
    /// What the mouse is on, in the words of its tooltip.
    told: Option<String>,
    /// A screen reader is listening.
    pub access_on: bool,
    nodes: Vec<(NodeId, Node)>,
    said: HashSet<Id>,
    parents: Vec<Vec<NodeId>>,
    actions: Vec<ActionRequest>,
}

impl Ui {
    /// One for each window, kept as long as the window: this opens all fonts, which takes as long as a whole picture may.
    #[allow(clippy::new_without_default, reason = "`mem::take` would make one without saying so")]
    pub fn new() -> Ui {
        Ui {
            text: Text::default(),
            theme: Theme::default(),
            input: Input::default(),
            asks: Asks::default(),
            keys: vec![],
            wheel: [0.0; 2],
            drag: 0,
            scrub: None,
            nudge: None,
            rolls: None,
            along: vec![],
            pastes: None,
            mixing: None,
            recent: vec![],
            swatches: vec![],
            sees_screen: false,
            eyedropper: None,
            carried: None,
            ramp: None,
            curve: None,
            remark: None,
            sweep: None,
            typed: vec![],
            pressed: [0; 3],
            released: [false; 3],
            key_up: false,
            away: false,
            held: [false; 3],
            start: [0.0; 2],
            last_mouse: [0.0; 2],
            active: None,
            focus: None,
            focus_shown: false,
            stops: vec![],
            left: None,
            opens: None,
            touched: false,
            clip: vec![],
            shift: [0.0; 2],
            outer: None,
            layer: 0,
            layers: Default::default(),
            sheets: vec![],
            editors: HashMap::new(),
            popup: None,
            under: None,
            scrolls: HashMap::new(),
            scrollers: vec![],
            hover_since: None,
            tip: None,
            tip_seen: -1.0,
            hushed: false,
            tips: true,
            told: None,
            access_on: false,
            nodes: vec![],
            said: HashSet::new(),
            parents: vec![],
            actions: vec![],
        }
    }
}

impl Ui {
    /// Starts a picture. Describe the window, then [`Ui::end`].
    pub fn begin(&mut self, mut input: Input) {
        self.text.begin();
        self.asks = Asks::default();
        self.last_mouse = self.input.mouse.unwrap_or(self.last_mouse);
        (self.pressed, self.released, self.wheel) = ([0; 3], [false; 3], [0.0; 2]);
        self.key_up = false;
        self.told = None;
        self.keys.clear();
        self.away = false;
        self.typed.clear();
        self.actions.clear();
        if self.input.mouse != input.mouse {
            (self.hover_since, self.hushed) = (None, false);
        }
        for event in input.events.drain(..) {
            self.hushed |= matches!(event, Event::Press(..) | Event::Wheel(_) | Event::Key(_));
            match event {
                Event::Press(b, times) => {
                    self.pressed[b as usize] = times;
                    self.held[b as usize] = true;
                    self.start = input.mouse.unwrap_or_default();
                    // the hand goes on elsewhere than at the button that Tab went to
                    if std::mem::take(&mut self.focus_shown) && !self.is_typing() {
                        self.focus = None;
                    }
                    self.drag += 1;
                    self.nudge = None;
                    self.remark = None;
                }
                Event::Release(b) => {
                    self.released[b as usize] = true;
                    self.held[b as usize] = false;
                    self.sweep = None;
                }
                Event::Wheel(by) => self.wheel = [self.wheel[0] + by[0], self.wheel[1] + by[1]],
                Event::Key(k) => {
                    if !["Up", "Down", "Left", "Right"].contains(&&*k.key) {
                        self.nudge = None;
                    }
                    self.typed.push(Event::Key(k.clone()));
                    self.keys.push(k);
                }
                Event::KeyUp => self.key_up = true,
                Event::Access(a) => self.actions.push(a),
                Event::Away => self.away = true,
                e => self.typed.push(e),
            }
        }
        self.input = input;
        self.begins_eyedropper();
        if !self.held(Button::Left) && !self.released[Button::Left as usize] {
            self.carried = None;
        }
        self.clip = vec![rect(0.0, 0.0, self.input.size[0], self.input.size[1])];
        self.stops.clear();
        self.layer = 0;
        if let Some(popup) = &mut self.popup {
            popup.fresh = false;
        }
        self.nodes.clear();
        self.said.clear();
        self.parents = vec![vec![]];
        for a in &self.actions {
            if a.action == Action::Focus {
                self.focus = Some(Id(a.target_node.0));
                self.focus_shown = true;
            }
        }
    }

    /// Ends the picture: the frame to draw, and what a screen reader sees when one listens.
    pub fn end(&mut self, title: &str) -> (Frame, Option<TreeUpdate>) {
        // Tab goes on to the next thing that takes keys.
        for (i, back) in [("Tab", false), ("Shift+Tab", true)] {
            if self.key(i) && !self.stops.is_empty() {
                let left = self.left.take();
                let from = left.or(self.focus);
                let mut all: Vec<&Stop> = self.stops.iter().collect();
                // whoever types goes round in the same panel
                if let Some(here) = left.and_then(|l| all.iter().find(|s| s.id == l)?.scroll) {
                    all.retain(|s| s.scroll.is_some_and(|s| s.0 == here.0));
                }
                let at = from.and_then(|f| all.iter().position(|s| s.id == f));
                let n = all.len();
                let next = match (at, back) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(i), false) => (i + 1) % n,
                    (Some(i), true) => (i + n - 1) % n,
                };
                let Stop { id, r, scroll } = *all[next];
                if let Some((part, area)) = scroll {
                    let by = self.scrolls.entry(part).or_default();
                    *by = (*by + (r.bottom() + 4.0 - area.bottom()).max(0.0) - (area.y + 4.0 - r.y).max(0.0)).max(0.0);
                }
                self.focus = Some(id);
                self.opens = left.map(|_| id);
                self.focus_shown = true;
                self.asks.again = Some(0.0);
            }
        }
        let pressed = self.pressed.iter().any(|p| *p > 0);
        if pressed && self.active.is_none() {
            self.focus = None;
        }
        let outside = |p: &Popup| pressed && self.input.mouse.is_none_or(|m| !p.area.has(m));
        if self.popup.as_ref().is_some_and(|p| !p.fresh && outside(p)) || self.popup.is_some() && self.key("Escape") {
            self.shut();
        }
        if let Some((_, b)) = self.active
            && self.released[b as usize]
        {
            self.active = None;
        }
        self.left = None;
        if let Some((near, tip)) = self.tip.take() {
            self.tip_seen = self.input.time;
            self.draw_tip(near, &tip);
        }
        if self.remark.as_ref().is_some_and(|r| r.2 <= self.input.time) {
            self.remark = None;
        }
        self.editors.retain(|_, e| std::mem::take(&mut e.seen)); // the field is gone
        if self.text.full() {
            self.asks.again = Some(0.0); // letters are missing until the atlas is made anew
        }
        let access = self.access_on.then(|| {
            let mut root = Node::new(Role::Window);
            root.set_label(title);
            root.set_children(self.parents.pop().unwrap_or_default());
            let mut nodes = std::mem::take(&mut self.nodes);
            nodes.push((NodeId(1), root));
            let focus = self.focus.map_or(NodeId(1), |f| NodeId(f.0));
            let known = nodes.iter().any(|(id, _)| *id == focus);
            TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(NodeId(1))),
                tree_id: TreeId::ROOT,
                focus: if known { focus } else { NodeId(1) },
            }
        });
        (self.frame(), access)
    }

    fn frame(&mut self) -> Frame {
        let mut frame = Frame {
            theme: self.theme,
            ..Frame::default()
        };
        let mut from = 0;
        // the next picture will have about as many: growing to them step by step takes longer than writing them
        let room = Vec::with_capacity(self.layers[0].len() * 9 / 8);
        frame.quads = std::mem::replace(&mut self.layers[0], room);
        for (at, sheet) in self.sheets.drain(..) {
            frame.draws.push(Draw::Quads(from..at as u32));
            frame.draws.push(sheet);
            from = at as u32;
        }
        for layer in &mut self.layers[1..] {
            frame.quads.append(layer);
        }
        frame.draws.push(Draw::Quads(from..frame.quads.len() as u32));
        frame
    }

    // Input

    pub fn mouse(&self) -> Option<[f32; 2]> {
        self.input.mouse
    }

    /// Whether the key at this place is down.
    pub fn down(&self, key: &str) -> bool {
        self.input.down.iter().any(|k| k == key)
    }

    /// How far the mouse came since the last picture.
    pub fn moved(&self) -> [f32; 2] {
        let now = self.input.mouse.unwrap_or(self.last_mouse);
        [now[0] - self.last_mouse[0], now[1] - self.last_mouse[1]]
    }

    pub fn pressed(&self, b: Button) -> bool {
        self.pressed[b as usize] > 0
    }

    /// Whether something else than this has the button that is down.
    pub fn is_taken(&self, from: Id) -> bool {
        self.active.is_some_and(|(id, _)| id != from)
    }

    /// Whether it went down now for the first, second or third time.
    pub(crate) fn times(&self, b: Button) -> u8 {
        self.pressed[b as usize]
    }

    /// What the wheel did over this part. The first to ask gets it.
    pub fn wheel_over(&mut self, r: Rect) -> [f32; 2] {
        if self.over(r) {
            std::mem::take(&mut self.wheel)
        } else {
            [0.0; 2]
        }
    }

    pub fn held(&self, b: Button) -> bool {
        self.held[b as usize]
    }

    /// Whether this key was pressed, "Ctrl+Z". The first to ask gets it, and the letter that came with it is typed nowhere: the A
    /// of Shift+A is not for the field that opens. While a field is typed in, all letters are for that one.
    pub fn key(&mut self, name: &str) -> bool {
        let Some(at) = self.keys.iter().position(|k| k.name() == name) else {
            return false;
        };
        let key = self.keys.remove(at);
        let mut typed = self.typed.iter();
        if !self.is_typing()
            && let Some(at) = typed.position(|e| matches!(e, Event::Key(k) if *k == key))
            && let Some(Event::Text(_)) = typed.next()
        {
            self.typed.remove(at + 1);
        }
        true
    }

    /// The letters that were typed, when no field takes them.
    pub fn letters(&self) -> String {
        let text = |e: &Event| match e {
            Event::Text(text) if self.focus.is_none() => Some(text.clone()),
            _ => None,
        };
        self.typed.iter().filter_map(text).collect()
    }

    /// Whether the mouse is over this part and nothing lies over it.
    pub fn over(&self, r: Rect) -> bool {
        let Some(mouse) = self.input.mouse else { return false };
        let seen = self.clip.last().is_some_and(|c| c.has(mouse));
        seen && r.has(mouse) && !self.is_covered()
    }

    /// Whether something is open over what is drawn now.
    fn is_covered(&self) -> bool {
        self.layer < usize::from(self.popup.is_some()) + usize::from(self.under.is_some())
    }

    /// Follows the mouse on one thing.
    pub fn touch(&mut self, id: Id, r: Rect) -> Touch {
        let over = self.over(r);
        let free = self.active.is_none_or(|(a, _)| a == id);
        let mut touch = Touch {
            hover: over && free,
            focus: self.focus == Some(id),
            ..Touch::default()
        };
        for b in [Button::Left, Button::Right, Button::Middle] {
            if over && self.active.is_none() && self.pressed(b) {
                self.active = Some((id, b));
                touch.pressed = true;
                touch.double = self.pressed[b as usize] == 2;
            }
            if self.active == Some((id, b)) {
                touch.down = true;
                if self.released[b as usize] && over {
                    touch.clicked |= b == Button::Left;
                    touch.right |= b == Button::Right;
                }
            }
        }
        touch.clicked |= self.action(id, Action::Click).is_some();
        touch
    }

    /// The same for something that also takes keys: Tab reaches it, Enter and Space press it.
    pub fn press(&mut self, id: Id, r: Rect) -> Touch {
        let mut touch = self.touch(id, r);
        self.stop(id, r);
        if touch.focus && !self.is_covered() && (self.key("Return") || self.key("Space")) {
            touch.clicked = true;
        }
        if touch.clicked {
            self.again(0.0); // what a click changed is drawn before the mouse moves
        }
        self.ring(id, r);
        touch
    }

    /// Shows that this one has the keys, when they were sent there with the keys.
    pub fn ring(&mut self, id: Id, r: Rect) {
        if self.focus == Some(id) && self.focus_shown {
            self.quad(
                Quad::plain(self.px(r.inside(-2.0)), Color::NONE)
                    .round(self.at(t::RADIUS + 2.0))
                    .border(t::AMBER, self.at(1.5)),
            );
        }
    }

    /// Sends the keys to this one, as Tab does.
    pub fn give_keys(&mut self, id: Id) {
        (self.focus, self.focus_shown) = (Some(id), true);
    }

    /// The number of this id is typed in from the next picture on.
    pub fn open_field(&mut self, id: Id) {
        self.opens = Some(id);
        self.asks.again = Some(0.0);
    }

    /// A press for something that is on or off. It counts at once, and holding on turns all others the mouse comes over the
    /// same way.
    pub fn turn(&mut self, id: Id, r: Rect, on: bool) -> (Touch, bool) {
        let mut touch = self.press(id, r);
        let by_key = touch.clicked && !self.released[Button::Left as usize];
        let over = touch.pressed && self.held(Button::Left);
        if over {
            self.sweep = Some(!on);
        }
        let swept = self.sweep.is_some_and(|to| to != on) && self.held(Button::Left) && self.over(r);
        touch.clicked = by_key;
        (touch, by_key || over || swept)
    }

    /// Whether the right button went down here, or the key for menus, and opens a menu there.
    pub fn asks_menu(&mut self, id: Id, r: Rect) -> bool {
        if !self.over(r) || self.scrub.is_some() {
            return false;
        }
        let asked = self.pressed(Button::Right) || self.key("ContextMenu") || self.key("Shift+F10");
        if asked {
            self.open_at_mouse(id);
        }
        asked
    }

    /// Opens something where the mouse is.
    pub fn open_at_mouse(&mut self, id: Id) {
        let [w, h] = self.input.size;
        let [x, y] = self.mouse().unwrap_or([w / 2.0, h / 3.0]);
        self.open(id, rect(x, y, 0.0, 0.0));
    }

    /// Says something about one field, beside it, for a few seconds.
    pub fn remark(&mut self, id: Id, what: &str) {
        self.remark = Some((id, what.to_owned(), self.input.time + 5.0));
        self.again(0.0);
    }

    pub(crate) fn show_remark(&mut self, id: Id, r: Rect) {
        if let Some((_, what, until)) = self.remark.as_ref().filter(|m| m.0 == id) {
            let (what, until) = (what.clone(), *until);
            self.tip = Some((self.in_window(r), what));
            self.again(until - self.input.time);
        }
    }

    /// Shows this beside a part now, whether the mouse rests or not.
    pub(crate) fn tell(&mut self, r: Rect, what: String) {
        self.tip = Some((self.in_window(r), what));
    }

    /// Whether somebody types anywhere.
    pub fn is_typing(&self) -> bool {
        !self.editors.is_empty()
    }

    /// Tab stops here.
    pub fn stop(&mut self, id: Id, r: Rect) {
        if !self.is_covered() {
            let scroll = self.scrollers.last().copied();
            self.stops.push(Stop { id, r, scroll });
        }
    }

    /// What a screen reader asks of this one.
    pub fn action(&mut self, id: Id, what: Action) -> Option<ActionRequest> {
        let at = self
            .actions
            .iter()
            .position(|a| a.target_node.0 == id.0 && a.action == what);
        let action = self.actions.remove(at?);
        self.again(0.0); // no hand moves after it, and what it changes may be drawn already
        Some(action)
    }

    // Drawing, in points

    /// Points to pixels.
    pub fn at(&self, x: f32) -> f32 {
        x * self.input.scale
    }

    /// A part of the window in whole pixels.
    pub fn px(&self, r: Rect) -> Rect {
        let [x, y] = self.pixel([r.x, r.y]).map(f32::round);
        let [right, bottom] = self.pixel([r.right(), r.bottom()]).map(f32::round);
        rect(x, y, right - x, bottom - y)
    }

    /// Where a point is, in pixels.
    pub(crate) fn pixel(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| p[i] * self.input.scale + self.shift[i])
    }

    /// Everything `inside` draws and asks has points of its own: `at` is where the first is, and they are `zoom` times as big.
    /// What opens over the window keeps its size.
    pub fn zoomed<R>(&mut self, at: [f32; 2], zoom: f32, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let to = |p: [f32; 2]| [0, 1].map(|i| (p[i] - at[i]) / zoom);
        let c = self.clipped();
        let [x, y] = to([c.x, c.y]);
        let mut points = Points {
            scale: self.input.scale * zoom,
            shift: self.pixel(at),
            mouse: self.input.mouse.map(to),
            last_mouse: to(self.last_mouse),
            start: to(self.start),
            clip: vec![rect(x, y, c.w / zoom, c.h / zoom)],
        };
        self.swap(&mut points);
        self.outer = Some(points);
        let did = inside(self);
        if let Some(mut points) = self.outer.take() {
            self.swap(&mut points);
        }
        did
    }

    /// Draws `r` as it was kept, if it would look the same now. Whether what it shows is still the same is for the caller to know.
    pub fn draw_kept(&mut self, kept: &Kept, r: Rect) -> bool {
        if !self.rests(r) || self.around() != kept.around {
            return false;
        }
        self.layers[self.layer].extend_from_slice(&kept.quads);
        self.stops.extend_from_slice(&kept.stops);
        true
    }

    /// Does `inside`, which draws `r`, and gives what it drew, to be drawn again by [`Ui::draw_kept`]. None while something goes on
    /// there: then it has to be asked anew for each picture. What lies wholly under one of `covers` is left out.
    pub fn kept(&mut self, r: Rect, covers: &[Rect], inside: impl FnOnce(&mut Ui)) -> Option<Kept> {
        let many = |ui: &Ui| {
            (
                std::array::from_fn::<_, LAYERS, _>(|i| ui.layers[i].len()),
                ui.sheets.len(),
                ui.stops.len(),
            )
        };
        let (rests, before, again) = (self.rests(r), many(self), self.asks.again);
        inside(self);
        if !covers.is_empty() {
            let covers: Vec<Rect> = covers.iter().map(|c| self.px(*c)).collect();
            let quads = &mut self.layers[self.layer];
            let mut left = before.0[self.layer];
            for i in before.0[self.layer]..quads.len() {
                let ([x, y, w, h], soft) = (quads[i].rect, quads[i].edge); // a shadow goes on around it
                let has = |c: &Rect, x: f32, y: f32| x >= c.x && y >= c.y && x <= c.right() && y <= c.bottom();
                let under = |c: &Rect| has(c, x - soft, y - soft) && has(c, x + w + soft, y + h + soft);
                let is_line = [w, h] == [0.0; 2];
                if is_line || !covers.iter().any(under) {
                    quads.swap(left, i);
                    left += 1;
                }
            }
            quads.truncate(left);
        }
        let after = many(self);
        let only_quads = (1..LAYERS).all(|i| before.0[i] == after.0[i]) && before.1 == after.1;
        let stops = &self.stops[before.2..];
        let has_keys = stops.iter().any(|s| Some(s.id) == self.focus);
        if !rests || !only_quads || has_keys || self.asks.again != again || self.text.full() || !self.rests(r) {
            return None;
        }
        Some(Kept {
            around: self.around(),
            quads: self.layers[0][before.0[0]..].to_vec(),
            stops: stops.to_vec(),
        })
    }

    /// Nobody does anything in this part, by mouse, by keys or with a screen reader.
    fn rests(&self, r: Rect) -> bool {
        let busy = self.access_on
            || !self.actions.is_empty()
            || self.layer != 0
            || self.popup.is_some()
            || self.remark.is_some()
            || self.opens.is_some()
            || self.pastes.is_some();
        let holds = self.held.iter().chain(&self.released).any(|h| *h) && r.has(self.start);
        !busy && !holds && !self.input.mouse.is_some_and(|m| r.has(m))
    }

    fn around(&self) -> Around {
        let dragged = self.scrub.iter().flat_map(|s| s.lit());
        Around {
            scale: self.input.scale,
            shift: self.shift,
            clip: self.clip.last().copied(),
            letters: self.text.round(),
            focus: self.focus.map(|f| (f, self.focus_shown)),
            lit: dragged.chain(&self.along).copied().collect(),
            typing: self.is_typing(),
        }
    }

    /// Nothing `inside` sees the mouse, because something else lies over it.
    pub fn without_mouse<R>(&mut self, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let mouse = self.input.mouse.take();
        let did = inside(self);
        self.input.mouse = mouse;
        did
    }

    /// Everything `inside` uses the points of the window again.
    pub(crate) fn unzoomed<R>(&mut self, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let mut points = self.outer.take();
        if let Some(points) = &mut points {
            self.swap(points);
        }
        let did = inside(self);
        if let Some(points) = &mut points {
            self.swap(points);
        }
        self.outer = points;
        did
    }

    fn swap(&mut self, with: &mut Points) {
        use std::mem::swap;
        swap(&mut self.input.scale, &mut with.scale);
        swap(&mut self.shift, &mut with.shift);
        swap(&mut self.input.mouse, &mut with.mouse);
        swap(&mut self.last_mouse, &mut with.last_mouse);
        swap(&mut self.start, &mut with.start);
        swap(&mut self.clip, &mut with.clip);
    }

    /// A part in the points of the window.
    pub(crate) fn in_window(&self, r: Rect) -> Rect {
        let Some(outer) = &self.outer else { return r };
        let [x, y] = self.pixel([r.x, r.y]).map(|x| x / outer.scale);
        let by = self.input.scale / outer.scale;
        rect(x, y, r.w * by, r.h * by)
    }

    /// Adds a quad that is already in pixels.
    pub fn quad(&mut self, mut q: Quad) {
        q.clip = self.clip_px();
        self.layers[self.layer].push(q);
    }

    pub(crate) fn quads(&mut self) -> &mut Vec<Quad> {
        &mut self.layers[self.layer]
    }

    pub(crate) fn clip_px(&self) -> [f32; 4] {
        let c = self.px(*self.clip.last().expect("the window itself is one"));
        [c.x, c.y, c.right(), c.bottom()]
    }

    pub fn clipped(&self) -> Rect {
        *self.clip.last().expect("the window itself is one")
    }

    pub fn fill(&mut self, r: Rect, color: Color, radius: f32) {
        self.quad(Quad::plain(self.px(r), color).round(self.at(radius)));
    }

    pub fn framed(&mut self, r: Rect, color: Color, edge: Color, radius: f32) {
        self.quad(
            Quad::plain(self.px(r), color)
                .round(self.at(radius))
                .border(edge, self.at(1.0).round().max(1.0)),
        );
    }

    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Color) {
        self.quad(Quad::line(self.pixel(a), self.pixel(b), self.at(width), color));
    }

    /// Draws text, its middle line at `y`; gives its width.
    pub fn write(&mut self, x: f32, y: f32, text: &str, face: Face, size: f32, color: Color) -> f32 {
        let s = self.input.scale;
        let line = self.text.line(text, face, size * s);
        let clip = self.clip_px();
        // The middle of the small letters, which is where the eye sees the middle of a word.
        let [x, y] = self.pixel([x, y]);
        line.draw([x, y + size * s * 0.36], color, clip, &mut self.layers[self.layer]);
        line.width / s
    }

    pub fn width(&mut self, text: &str, face: Face, size: f32) -> f32 {
        let s = self.input.scale;
        self.text.width(text, face, size * s) / s
    }

    /// Text at the left of a part, shortened with "..." when it is too long.
    pub fn label(&mut self, r: Rect, text: &str, face: Face, size: f32, color: Color) -> f32 {
        let y = r.middle()[1];
        if self.width(text, face, size) <= r.w + 0.5 {
            return self.write(r.x, y, text, face, size, color);
        }
        let room = r.w - self.width("...", face, size);
        let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        let fits = ends.partition_point(|e| {
            *e == 0 || self.text.width(&text[..*e], face, size * self.input.scale) / self.input.scale <= room
        });
        let cut = text[..ends[fits.saturating_sub(1)]].trim_end();
        self.write(r.x, y, &format!("{cut}..."), face, size, color)
    }

    /// Text in the middle of a part.
    pub fn centered(&mut self, r: Rect, text: &str, face: Face, size: f32, color: Color) {
        let w = self.width(text, face, size).min(r.w);
        self.label(rect(r.x + (r.w - w) / 2.0, r.y, w, r.h), text, face, size, color);
    }

    /// An icon in the middle of a part.
    pub fn icon(&mut self, r: Rect, name: &str, size: f32, color: Color) {
        let pixels = self.at(size).round();
        let at = self.pixel(r.middle()).map(|x| x - pixels / 2.0);
        if let Some(q) = self.text.icon(name, at, pixels as u32, color) {
            self.quad(q);
        }
    }

    /// A picture of the frame's own list, such as the 3D view.
    pub fn picture(&mut self, r: Rect, place: u32) {
        self.quad(Quad::picture(self.px(r), place));
    }

    /// Shows a sheet inside a part. Only under everything that floats.
    pub fn sheet(&mut self, sheet: &Arc<Sheet>, within: Rect, at: [f32; 2], zoom: f32) {
        let draw = Draw::Sheet {
            sheet: sheet.clone(),
            within: self.px(within.both(&self.clipped())),
            at: self.pixel(at),
            zoom: zoom * self.input.scale,
        };
        self.sheets.push((self.layers[0].len(), draw));
    }

    /// Everything `inside` draws is seen only in this part.
    pub fn within<R>(&mut self, r: Rect, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let r = self.clipped().both(&r);
        self.clip.push(r);
        let did = inside(self);
        self.clip.pop();
        did
    }

    /// Describes a part of the window whose inside can be there more than once, such as a panel. Each needs its own number.
    pub fn ids_of<R>(&mut self, number: u64, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let around = WHOSE.replace(number);
        let did = inside(self);
        WHOSE.set(around);
        did
    }

    /// Everything `inside` draws over a picture keeps its colors in every theme, because the picture does. Not what opens over
    /// the window from there. Also for a color that is shown because it is that color.
    pub fn over_picture<R>(&mut self, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let (layer, from) = (self.layer, self.layers[self.layer].len());
        let did = inside(self);
        self.layers[layer][from..].iter_mut().for_each(|q| q.fixed = 1);
        did
    }

    /// Where what is drawn next lies among what is drawn already, for [`Ui::beneath`].
    pub fn here(&self) -> usize {
        self.layers[self.layer].len()
    }

    /// What `inside` draws lies under all that was drawn since `from`. The mouse goes to what asks first, so what floats over a view
    /// has to come before what lies in it.
    pub fn beneath<R>(&mut self, from: usize, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let (layer, start) = (self.layer, self.here());
        let did = inside(self);
        let quads = &mut self.layers[layer][from..];
        let new = quads.len() - (start - from);
        quads.rotate_right(new);
        did
    }

    /// Opens something over the window, for `by`. Whoever has this id shows it with [`Ui::above`] from now on.
    pub fn open(&mut self, id: Id, by: Rect) {
        let by = self.in_window(by);
        let before = self.under.take().or(self.popup.take());
        let back = before.map_or(self.focus, |p| p.back);
        self.popup = Some(Popup {
            id,
            by,
            area: by,
            fresh: true,
            row: None,
            lit: None,
            back,
            over: None,
            is_menu: false,
            query: String::new(),
            by_hold: Button::ALL.into_iter().find(|b| self.held(*b)),
            by_key: true,
        });
        self.asks.again = Some(0.0);
    }

    /// The same for a list that belongs to a part of the window, or of what is open over it. That one stays.
    pub(crate) fn open_list(&mut self, id: Id, by: Rect) {
        let under = self.popup.take_if(|_| self.layer == 1);
        self.open(id, by);
        self.under = under;
    }

    /// What was typed to find a line in the list that is open.
    pub fn query(&self) -> &str {
        self.popup.as_ref().map_or("", |p| &p.query)
    }

    /// Where what is open was opened.
    pub fn anchor(&self) -> [f32; 2] {
        let box_of_list = self.under.as_ref().filter(|_| self.layer == 0);
        box_of_list
            .or(self.popup.as_ref())
            .map_or([0.0; 2], |p| [p.by.x, p.by.y])
    }

    /// The line of the open menu the mouse is on.
    pub fn row_over(&self, id: Id) -> Option<usize> {
        self.popup.as_ref().filter(|p| p.id == id)?.over
    }

    pub fn is_open(&self, id: Id) -> bool {
        self.popup.iter().chain(&self.under).any(|p| p.id == id)
    }

    /// The line of the open menu that the mouse or the keys are on.
    pub fn lit_line(&self) -> Option<usize> {
        self.popup.as_ref()?.lit
    }

    pub fn menu_open(&self) -> bool {
        self.popup.as_ref().is_some_and(|p| p.is_menu)
    }

    pub fn something_open(&self) -> bool {
        self.popup.is_some()
    }

    pub fn shut(&mut self) {
        // The keys go back to where they were, unless what was open has sent them somewhere.
        if let Some(popup) = self.popup.take()
            && !self.pressed.iter().any(|p| *p > 0)
            && self.focus.is_none_or(|f| self.stops.iter().any(|s| s.id == f))
        {
            self.focus = popup.back;
        }
        self.popup = self.under.take();
        self.asks.again = Some(0.0);
    }

    /// What is open takes the whole window: no click is beside it.
    pub(crate) fn over_all(&mut self) {
        let [w, h] = self.input.size;
        if let Some(popup) = &mut self.popup {
            popup.area = rect(0.0, 0.0, w, h);
        }
    }

    /// Everything `inside` draws lies over the rest, on this part of the window. Inside another one: over that too.
    pub fn above<R>(&mut self, r: Rect, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let layer = self.layer;
        self.layer = if layer == 0 { 1 } else { 2 };
        // a list that was opened from it has a part of its own
        let open = match self.layer {
            1 if self.under.is_some() => &mut self.under,
            _ => &mut self.popup,
        };
        if let Some(popup) = open {
            popup.area = r;
        }
        self.clip.push(rect(0.0, 0.0, self.input.size[0], self.input.size[1]));
        self.quad(Quad::shadow(
            self.px(r),
            t::SHADOW,
            self.at(t::PANEL_RADIUS),
            self.at(10.0),
        ));
        let did = inside(self);
        self.clip.pop();
        self.layer = layer;
        did
    }

    /// Says what a thing is once the mouse rests on it.
    pub fn tip(&mut self, id: Id, r: Rect, hover: bool, text: &str) {
        if !hover || text.is_empty() {
            return;
        }
        self.told = Some(text.to_owned());
        if self.tips {
            self.rest(id, r, text);
        }
    }

    /// Says why something can't be used, also to those who don't want tooltips.
    pub fn why(&mut self, id: Id, r: Rect, hover: bool, help: &str, why: &str) {
        self.tip(id, r, hover, &format!("{help}\n{why}"));
        if hover && !self.tips {
            self.rest(id, r, why);
        }
    }

    /// What the mouse is on, in the words of its tooltip, whether that is on screen yet or not.
    pub fn told(&self) -> Option<&str> {
        self.told.as_deref()
    }

    fn rest(&mut self, id: Id, r: Rect, text: &str) {
        if self.hushed || self.held.iter().any(|h| *h) {
            return;
        }
        let now = self.input.time;
        let since = match self.hover_since {
            Some((i, since)) if i == id => since,
            _ => {
                self.hover_since = Some((id, now));
                now
            }
        };
        let wait = if since - self.tip_seen < 0.4 { 0.2 } else { 0.5 };
        let left = wait - (now - since);
        if left <= 0.0 {
            self.tip = Some((self.in_window(r), text.to_owned()));
        } else {
            self.again(left);
        }
    }

    /// Asks for another picture after `seconds`.
    pub fn again(&mut self, seconds: f64) {
        self.asks.again = Some(self.asks.again.map_or(seconds, |a| a.min(seconds)));
    }

    fn draw_tip(&mut self, near: Rect, text: &str) {
        let lines: Vec<&str> = text.split('\n').collect();
        let w = lines
            .iter()
            .map(|l| self.width(l, Face::Plain, t::SMALL))
            .fold(0.0, f32::max)
            + 16.0;
        let h = lines.len() as f32 * 18.0 + 10.0;
        let [ww, wh] = self.input.size;
        let below = near.bottom() + 6.0;
        let y = if below + h > wh { near.y - h - 6.0 } else { below };
        let r = rect(
            (near.middle()[0] - w / 2.0).clamp(4.0, (ww - w - 4.0).max(4.0)),
            y,
            w,
            h,
        );
        self.layer = LAYERS - 1;
        self.framed(r, t::APP, t::EDGE, t::RADIUS);
        for (i, line) in lines.iter().enumerate() {
            let color = if i == 0 { t::TEXT } else { t::TEXT_FAINT };
            self.write(
                r.x + 8.0,
                r.y + 14.0 + i as f32 * 18.0,
                line,
                Face::Plain,
                t::SMALL,
                color,
            );
        }
        self.layer = 0;
    }

    // What a screen reader sees

    /// Describes one thing. `more` adds to it.
    pub fn say(&mut self, id: Id, role: Role, label: &str, r: Rect, more: impl FnOnce(&mut Node)) {
        if !self.access_on {
            return;
        }
        let mut node = Node::new(role);
        if !label.is_empty() {
            node.set_label(label);
        }
        let p = self.px(r);
        node.set_bounds(AccessRect::new(
            p.x.into(),
            p.y.into(),
            p.right().into(),
            p.bottom().into(),
        ));
        more(&mut node);
        // A scene can show one thing twice, and a screen reader's library ends the program over two of the same name.
        let mut id = id;
        while !self.said.insert(id) {
            id = id.and("again");
        }
        self.nodes.push((NodeId(id.0), node));
        if let Some(parent) = self.parents.last_mut() {
            parent.push(NodeId(id.0));
        }
    }

    pub(crate) fn parents_push(&mut self) {
        self.parents.push(vec![]);
    }

    pub(crate) fn parents_pop(&mut self) -> Vec<NodeId> {
        self.parents.pop().unwrap_or_default()
    }

    /// Everything described `inside` belongs to this one.
    pub fn group<R>(&mut self, id: Id, role: Role, label: &str, r: Rect, inside: impl FnOnce(&mut Ui) -> R) -> R {
        self.parents_push();
        let did = inside(self);
        let children = self.parents_pop();
        self.say(id, role, label, r, |n| n.set_children(children));
        did
    }

    pub(crate) fn say_button(&mut self, id: Id, label: &str, r: Rect, on: Option<bool>) {
        self.say(id, Role::Button, label, r, |n| {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
            if let Some(on) = on {
                n.set_toggled(if on { Toggled::True } else { Toggled::False });
            }
        });
    }
}
