// SPDX-License-Identifier: GPL-3.0-or-later
//! The toolkit's core: what the mouse and the keys do to what is on screen now. A window's inside is described anew for
//! every picture, so what is shown can't differ from the data; only what a person is in the middle of is kept here.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use accesskit::{Action, ActionRequest, Node, NodeId, Rect as AccessRect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};

use crate::draw::{Color, Draw, Frame, Quad, Rect, Sheet, rect};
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
}

impl Stroke {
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
    /// Letters that were typed, also by an input method at its end.
    Text(String),
    /// Letters an input method is still at, and where its own cursor is in them.
    Compose(String, Option<(usize, usize)>),
    /// From a screen reader.
    Access(ActionRequest),
    /// What Paste brought.
    Paste(String),
}

/// What happened since the last picture, and the window as it is now. In points; a point is `scale` pixels.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub size: [f32; 2],
    pub scale: f32,
    pub time: f64,
    pub mouse: Option<[f32; 2]>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub events: Vec<Event>,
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
    /// What had the keys before. It gets them back.
    back: Option<Id>,
}

/// A number that is being dragged.
pub(crate) struct Scrub {
    pub id: Id,
    pub from: f64,
    /// What the drag gave last.
    pub sent: f64,
    /// How far the mouse went, with Shift and Ctrl as they were at each moment.
    pub by: f64,
    pub went: bool,
}

const LAYERS: usize = 3; // the window, what is open over it, the tooltip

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
    pub(crate) typed: Vec<Event>,
    pressed: [u8; 3],
    released: [bool; 3],
    held: [bool; 3],
    /// Where the mouse went down.
    pub start: [f32; 2],
    pub(crate) last_mouse: [f32; 2],
    pub(crate) active: Option<(Id, Button)>,
    pub focus: Option<Id>,
    focus_shown: bool, // moved by keys: draw a ring
    stops: Vec<Id>,
    clip: Vec<Rect>,
    pub(crate) layer: usize,
    layers: [Vec<Quad>; LAYERS],
    sheets: Vec<(usize, Draw)>,
    pub(crate) editors: HashMap<Id, Editing>,
    pub(crate) popup: Option<Popup>,
    pub(crate) scrolls: HashMap<Id, f32>,
    hover_since: Option<(Id, f64)>,
    tip: Option<(Rect, String)>,
    /// A screen reader is listening.
    pub access_on: bool,
    nodes: Vec<(NodeId, Node)>,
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
            typed: vec![],
            pressed: [0; 3],
            released: [false; 3],
            held: [false; 3],
            start: [0.0; 2],
            last_mouse: [0.0; 2],
            active: None,
            focus: None,
            focus_shown: false,
            stops: vec![],
            clip: vec![],
            layer: 0,
            layers: Default::default(),
            sheets: vec![],
            editors: HashMap::new(),
            popup: None,
            scrolls: HashMap::new(),
            hover_since: None,
            tip: None,
            access_on: false,
            nodes: vec![],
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
        self.keys.clear();
        self.typed.clear();
        self.actions.clear();
        for event in input.events.drain(..) {
            match event {
                Event::Press(b, times) => {
                    self.pressed[b as usize] = times;
                    self.held[b as usize] = true;
                    self.start = input.mouse.unwrap_or_default();
                    self.focus_shown = false;
                    self.drag += 1;
                }
                Event::Release(b) => {
                    self.released[b as usize] = true;
                    self.held[b as usize] = false;
                }
                Event::Wheel(by) => self.wheel = [self.wheel[0] + by[0], self.wheel[1] + by[1]],
                Event::Key(k) => {
                    self.typed.push(Event::Key(k.clone()));
                    self.keys.push(k);
                }
                Event::Access(a) => self.actions.push(a),
                e => self.typed.push(e),
            }
        }
        if self.input.mouse != input.mouse {
            self.hover_since = None;
        }
        self.input = input;
        self.clip = vec![rect(0.0, 0.0, self.input.size[0], self.input.size[1])];
        self.stops.clear();
        self.layer = 0;
        if let Some(popup) = &mut self.popup {
            popup.fresh = false;
        }
        self.nodes.clear();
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
                let at = self.focus.and_then(|f| self.stops.iter().position(|s| *s == f));
                let n = self.stops.len();
                let next = match (at, back) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(i), false) => (i + 1) % n,
                    (Some(i), true) => (i + n - 1) % n,
                };
                self.focus = Some(self.stops[next]);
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
        if let Some((near, tip)) = self.tip.take() {
            self.draw_tip(near, &tip);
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
        frame.quads = std::mem::take(&mut self.layers[0]);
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

    /// How far the mouse came since the last picture.
    pub fn moved(&self) -> [f32; 2] {
        let now = self.input.mouse.unwrap_or(self.last_mouse);
        [now[0] - self.last_mouse[0], now[1] - self.last_mouse[1]]
    }

    pub fn pressed(&self, b: Button) -> bool {
        self.pressed[b as usize] > 0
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

    /// Whether this key was pressed, "Ctrl+Z". The first to ask gets it.
    pub fn key(&mut self, name: &str) -> bool {
        let at = self.keys.iter().position(|k| k.name() == name);
        at.map(|i| self.keys.remove(i)).is_some()
    }

    /// Whether the mouse is over this part and nothing lies over it.
    pub fn over(&self, r: Rect) -> bool {
        let Some(mouse) = self.input.mouse else { return false };
        let seen = self.clip.last().is_some_and(|c| c.has(mouse));
        let covered = self.popup.is_some() && self.layer == 0;
        seen && r.has(mouse) && !covered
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
        self.stop(id);
        if touch.focus && (self.key("Return") || self.key("Space")) {
            touch.clicked = true;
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

    /// Tab stops here.
    pub fn stop(&mut self, id: Id) {
        if self.popup.is_none() || self.layer > 0 {
            self.stops.push(id);
        }
    }

    /// What a screen reader asks of this one.
    pub fn action(&mut self, id: Id, what: Action) -> Option<ActionRequest> {
        let at = self
            .actions
            .iter()
            .position(|a| a.target_node.0 == id.0 && a.action == what);
        at.map(|i| self.actions.remove(i))
    }

    // Drawing, in points

    /// Points to pixels.
    pub fn at(&self, x: f32) -> f32 {
        x * self.input.scale
    }

    /// A part of the window in whole pixels.
    pub fn px(&self, r: Rect) -> Rect {
        let s = self.input.scale;
        let (x, y) = ((r.x * s).round(), (r.y * s).round());
        rect(x, y, (r.right() * s).round() - x, (r.bottom() * s).round() - y)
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
        let s = self.input.scale;
        self.quad(Quad::line(a.map(|x| x * s), b.map(|x| x * s), width * s, color));
    }

    /// Draws text, its middle line at `y`; gives its width.
    pub fn write(&mut self, x: f32, y: f32, text: &str, face: Face, size: f32, color: Color) -> f32 {
        let s = self.input.scale;
        let line = self.text.line(text, face, size * s);
        let clip = self.clip_px();
        // The middle of the small letters, which is where the eye sees the middle of a word.
        let base = y * s + size * s * 0.36;
        line.draw([x * s, base], color, clip, &mut self.layers[self.layer]);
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
        let s = self.input.scale;
        let [x, y] = r.middle();
        let pixels = (size * s).round();
        let at = [x * s - pixels / 2.0, y * s - pixels / 2.0];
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
            at: at.map(|x| x * self.input.scale),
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
    /// the window from there.
    pub fn over_picture<R>(&mut self, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let from = self.layers[0].len();
        let did = inside(self);
        self.layers[0][from..].iter_mut().for_each(|q| q.fixed = 1);
        did
    }

    /// Opens something over the window, for `by`. Whoever has this id shows it with [`Ui::above`] from now on.
    pub fn open(&mut self, id: Id, by: Rect) {
        let back = self.popup.take().map_or(self.focus, |p| p.back);
        self.popup = Some(Popup {
            id,
            by,
            area: by,
            fresh: true,
            row: None,
            back,
        });
        self.asks.again = Some(0.0);
    }

    pub fn is_open(&self, id: Id) -> bool {
        self.popup.as_ref().is_some_and(|p| p.id == id)
    }

    pub fn something_open(&self) -> bool {
        self.popup.is_some()
    }

    pub fn shut(&mut self) {
        // The keys go back to where they were, unless what was open has sent them somewhere.
        if let Some(popup) = self.popup.take()
            && !self.pressed.iter().any(|p| *p > 0)
            && self.focus.is_none_or(|f| self.stops.contains(&f))
        {
            self.focus = popup.back;
        }
        self.asks.again = Some(0.0);
    }

    /// Everything `inside` draws lies over the rest, on this part of the window.
    pub fn above<R>(&mut self, r: Rect, inside: impl FnOnce(&mut Ui) -> R) -> R {
        let layer = std::mem::replace(&mut self.layer, 1);
        if let Some(popup) = &mut self.popup {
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
        if !hover || text.is_empty() || self.held.iter().any(|h| *h) {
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
        let left = 0.5 - (now - since);
        if left <= 0.0 {
            self.tip = Some((r, text.to_owned()));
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
