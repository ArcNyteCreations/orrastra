// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer and keys do to the cuts. Knows no window: it is told what happened and answers what to show, so the
//! same moves can be made by a hand, a test or the measuring run.

use orrastra_field::{Hit, Outline, Recipe, V3, add, dot, scale};

use crate::camera::Camera;
use crate::marks::{AMBER, Color, Letters, Marks, gray};
use crate::part::{Cut, Kind, block, example, recipe};
use crate::setups::SETUPS;
use crate::strip::{Field, Spot, Strip};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Escape,
    Enter,
    Remove,
    Back,
    Undo,
    Redo,
    Letter(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Move,
    Size,
    Depth,
}

/// What the hand is doing.
#[derive(Clone, Debug, PartialEq)]
enum Doing {
    Nothing,
    /// The left button went down here; past a few pixels it becomes a drawing.
    Pressed {
        from: [f32; 2],
        hit: Option<Hit>,
    },
    Drawing {
        from: Hit,
    },
    /// The new cut's depth follows the pointer, with no button held, until a click.
    Deepening {
        height: f32,
    },
    Gripping {
        grip: Grip,
        old: Cut,
        height: f32,
        from: [f32; 2],
    },
    Sliding {
        field: Field,
        area: [f32; 4],
        share: f32,
        moved: bool,
    },
    Typing {
        field: Field,
        text: String,
    },
    Ring {
        at: [f32; 2],
        held: bool,
    },
    Looking {
        pan: bool,
    },
}

pub struct Tool {
    pub camera: Camera,
    /// Pixels to a point.
    pub unit: f32,
    pub cuts: Vec<Cut>,
    pub selected: Option<usize>,
    pub held: Held,
    /// Shown at the top right.
    pub news: String,
    setup: usize,
    doing: Doing,
    pointer: [f32; 2],
    hover: Option<usize>,
    /// Said until the next press, when something could not be done.
    refused: Option<&'static str>,
    before: Vec<Cut>,
    undo: Vec<Vec<Cut>>,
    redo: Vec<Vec<Cut>>,
}

const EXAMPLES: [usize; 4] = [0, 10, 25, 50];
/// The farthest the pointer may stray during a click, in points.
const CLICK: f32 = 4.0;
const RING: (f32, f32) = (46.0, 112.0);

impl Tool {
    pub fn new(size: [f32; 2], unit: f32) -> Tool {
        Tool {
            camera: Camera::new(size),
            unit,
            cuts: vec![],
            selected: None,
            held: Held::default(),
            news: String::new(),
            setup: 0,
            doing: Doing::Nothing,
            pointer: [0.0; 2],
            hover: None,
            refused: None,
            before: vec![],
            undo: vec![],
            redo: vec![],
        }
    }

    pub fn recipe(&self) -> Recipe {
        recipe(&self.cuts)
    }

    /// Whether a mouse button holds something now: a cut, a handle, a slider or the view.
    pub fn holds(&self) -> bool {
        matches!(
            self.doing,
            Doing::Drawing { .. } | Doing::Gripping { .. } | Doing::Sliding { .. } | Doing::Looking { .. }
        )
    }

    /// The steps of the recipe to light up: the chosen cut and the one under the pointer.
    pub fn lit(&self) -> [Option<usize>; 2] {
        let first = block().len();
        [self.selected, self.hover].map(|c| c.map(|c| c + first))
    }

    pub fn load(&mut self, cuts: Vec<Cut>) {
        self.begin();
        self.cuts = cuts;
        self.selected = None;
        self.end();
    }

    pub fn moved(&mut self, to: [f32; 2]) {
        let by = [to[0] - self.pointer[0], to[1] - self.pointer[1]];
        self.pointer = to;
        let fine = if self.held.shift { 0.1 } else { 1.0 };
        match self.doing.clone() {
            Doing::Pressed { from, hit } if far(from, to) > CLICK * self.unit => match hit {
                Some(_) if block().len() + self.cuts.len() >= Recipe::MOST => {
                    self.refused = Some("This part is full: the test takes no more cuts. Remove one to go on");
                    self.doing = Doing::Nothing;
                }
                Some(from) => {
                    self.begin();
                    self.cuts.push(self.drawn(&from));
                    self.selected = Some(self.cuts.len() - 1);
                    self.doing = Doing::Drawing { from };
                }
                None => {
                    self.refused = Some("Start on the part: a cut lies on the face it begins on");
                    self.doing = Doing::Nothing;
                }
            },
            Doing::Drawing { from } => {
                let cut = self.drawn(&from);
                *self.cuts.last_mut().expect("being drawn") = cut;
            }
            Doing::Deepening { height } => {
                let height = height + fine * self.pulled(by);
                self.doing = Doing::Deepening { height };
                self.pull_to(height);
            }
            Doing::Gripping {
                grip,
                old,
                height,
                from,
            } => {
                let height = height + fine * self.pulled(by);
                self.doing = Doing::Gripping {
                    grip,
                    old,
                    height,
                    from,
                };
                match grip {
                    Grip::Depth => self.pull_to(height),
                    Grip::Move | Grip::Size => self.grip(grip, &old, from),
                }
            }
            Doing::Sliding {
                field,
                area,
                share,
                moved,
            } => {
                let share = (share + fine * by[0] / (area[2] - area[0])).clamp(0.0, 1.0);
                let moved = moved || by[0] != 0.0;
                self.doing = Doing::Sliding {
                    field,
                    area,
                    share,
                    moved,
                };
                if let Some(cut) = self.chosen().filter(|_| moved) {
                    field.set(cut, field.at_share(share));
                }
            }
            Doing::Looking { pan: true } => self.camera.pan(by),
            Doing::Looking { pan: false } => self.camera.orbit(by),
            _ => {}
        }
        self.look();
    }

    pub fn pressed(&mut self, button: Button) {
        self.refused = None;
        self.accept_typed();
        match (button, &self.doing) {
            // not in the middle of a change, which has to end first
            (Button::Middle, Doing::Nothing | Doing::Pressed { .. } | Doing::Ring { .. }) => {
                self.doing = Doing::Looking { pan: self.held.shift };
            }
            (Button::Left, Doing::Ring { .. }) => self.pick(),
            (Button::Left | Button::Right, Doing::Deepening { .. }) => {
                self.doing = Doing::Nothing;
                self.end();
            }
            (Button::Right, Doing::Nothing) => self.open_ring(true),
            (Button::Right, Doing::Ring { .. }) => self.doing = Doing::Nothing,
            (Button::Left, Doing::Nothing) => self.press(),
            _ => {}
        }
        self.look();
    }

    fn press(&mut self) {
        if self.held.alt {
            self.doing = Doing::Looking { pan: false };
            return;
        }
        if let Some((spot, area)) = self.strip().and_then(|s| s.under(self.pointer)) {
            self.press_strip(spot, area);
        } else if let Some(i) = self.over_bar() {
            match i {
                0 => self.open_ring(false),
                _ => self.load(example(EXAMPLES[i - 1])),
            }
        } else if let Some((grip, cut)) = self.over_grip() {
            self.begin();
            self.doing = Doing::Gripping {
                grip,
                height: height(&cut),
                old: cut,
                from: self.pointer,
            };
        } else {
            self.doing = Doing::Pressed {
                from: self.pointer,
                hit: self.hit(),
            };
        }
    }

    fn press_strip(&mut self, spot: Spot, area: [f32; 4]) {
        let Some(cut) = self.chosen().copied() else { return };
        self.begin();
        match spot {
            Spot::Slide(field) => {
                let share = field.share(field.get(&cut));
                self.doing = Doing::Sliding {
                    field,
                    area,
                    share,
                    moved: false,
                };
                return;
            }
            Spot::Remove => self.remove(),
            _ => Strip::press(spot, self.chosen().expect("there is one")),
        }
        self.end();
    }

    pub fn released(&mut self, button: Button) {
        match (button, self.doing.clone()) {
            (Button::Left, Doing::Pressed { hit, .. }) => {
                let first = block().len();
                self.selected = hit.and_then(|h| h.step.checked_sub(first));
                self.doing = Doing::Nothing;
            }
            (Button::Left, Doing::Drawing { .. }) => {
                let height = height(self.cuts.last().expect("just drawn"));
                self.doing = Doing::Deepening { height };
            }
            (
                Button::Left,
                Doing::Sliding {
                    field, moved: false, ..
                },
            ) => {
                self.doing = Doing::Typing {
                    field,
                    text: String::new(),
                };
            }
            (Button::Left, Doing::Gripping { .. } | Doing::Sliding { .. }) => {
                self.doing = Doing::Nothing;
                self.end();
            }
            // a quick right click leaves the ring open; held, it picks where it is let go
            (Button::Right, Doing::Ring { at, held: true }) => {
                if far(at, self.pointer) > CLICK * self.unit {
                    self.pick();
                } else {
                    self.doing = Doing::Ring { at, held: false };
                }
            }
            (Button::Left | Button::Middle, Doing::Looking { .. }) => self.doing = Doing::Nothing,
            _ => {}
        }
        self.look();
    }

    pub fn wheel(&mut self, steps: f32) {
        self.accept_typed();
        let slider = self.strip().and_then(|s| s.under(self.pointer));
        match slider {
            Some((Spot::Slide(field), _)) if self.doing == Doing::Nothing => {
                self.begin();
                let step = steps * if self.held.shift { 0.002 } else { 0.02 };
                let cut = self.chosen().expect("the strip is of one");
                let to = match field {
                    Field::Sides | Field::Copies => field.get(cut) + steps.signum(),
                    _ => field.at_share(field.share(field.get(cut)) + step),
                };
                field.set(cut, to);
                self.end();
            }
            Some(_) => {}
            None => self.camera.zoom(steps),
        }
    }

    pub fn key(&mut self, key: Key) {
        if let Doing::Typing { text, .. } = &mut self.doing {
            match key {
                Key::Letter(c) if c.is_ascii_digit() || (c == '-' && text.is_empty()) => text.push(c),
                Key::Letter('.' | ',') if !text.contains('.') => text.push('.'),
                Key::Back => _ = text.pop(),
                Key::Enter => self.accept_typed(),
                Key::Escape => self.doing = Doing::Nothing,
                _ => {}
            }
            return;
        }
        match (key, &self.doing) {
            (
                Key::Escape,
                Doing::Drawing { .. } | Doing::Deepening { .. } | Doing::Gripping { .. } | Doing::Sliding { .. },
            ) => {
                self.cuts = std::mem::take(&mut self.before);
                self.selected = self.selected.filter(|&i| i < self.cuts.len());
                self.doing = Doing::Nothing;
            }
            (Key::Escape, Doing::Ring { .. }) => self.doing = Doing::Nothing,
            (Key::Escape, Doing::Nothing) => self.selected = None,
            (Key::Enter, Doing::Deepening { .. }) => {
                self.doing = Doing::Nothing;
                self.end();
            }
            (Key::Letter('d' | 'D'), Doing::Nothing) => self.open_ring(false),
            (Key::Remove, Doing::Nothing) if self.selected.is_some() => {
                self.begin();
                self.remove();
                self.end();
            }
            (Key::Undo, Doing::Nothing) => {
                if let Some(cuts) = self.undo.pop() {
                    self.redo.push(std::mem::replace(&mut self.cuts, cuts));
                    self.selected = self.selected.filter(|&i| i < self.cuts.len());
                }
            }
            (Key::Redo, Doing::Nothing) => {
                if let Some(cuts) = self.redo.pop() {
                    self.undo.push(std::mem::replace(&mut self.cuts, cuts));
                    self.selected = self.selected.filter(|&i| i < self.cuts.len());
                }
            }
            _ => {}
        }
        self.look();
    }

    fn accept_typed(&mut self) {
        let Doing::Typing { field, text } = self.doing.clone() else {
            return;
        };
        if let (Ok(to), Some(cut)) = (text.parse(), self.chosen()) {
            field.set(cut, to);
        }
        self.end();
        self.doing = Doing::Nothing;
    }

    fn begin(&mut self) {
        self.before.clone_from(&self.cuts);
    }

    fn end(&mut self) {
        let before = std::mem::take(&mut self.before);
        if before != self.cuts {
            self.undo.push(before);
            self.redo.clear();
        }
    }

    fn remove(&mut self) {
        if let Some(i) = self.selected.take() {
            self.cuts.remove(i);
        }
        self.hover = None;
    }

    fn chosen(&mut self) -> Option<&mut Cut> {
        self.selected.and_then(|i| self.cuts.get_mut(i))
    }

    fn hit(&self) -> Option<Hit> {
        self.recipe().hit(self.camera.eye(), self.camera.way(self.pointer))
    }

    /// Which cut the pointer is over, while the hand is free.
    fn look(&mut self) {
        let free = self.doing == Doing::Nothing
            && self.strip().is_none_or(|s| s.under(self.pointer).is_none())
            && self.over_bar().is_none();
        let first = block().len();
        self.hover = free
            .then(|| self.hit())
            .flatten()
            .and_then(|h| h.step.checked_sub(first));
    }

    /// The cut a drag from `from` to the pointer draws, on the flat plane of the face at `from`.
    fn drawn(&self, from: &Hit) -> Cut {
        // lined up with the solid whose face it is
        let steps = self.recipe().steps;
        let owner = steps.get(from.step).map_or([1.0, 0.0, 0.0], |s| {
            let p = s.solid.place;
            [p.x, p.y, p.out]
                .into_iter()
                .min_by(|a, b| dot(*a, from.normal).abs().total_cmp(&dot(*b, from.normal).abs()))
                .expect("three")
        });
        let place = orrastra_field::Place::on(from.at, from.normal, owner);
        let to = self.on_plane(from.at, from.normal, self.pointer).unwrap_or(from.at);
        let to = place.inside(to);
        SETUPS[self.setup].drawn(place, [0.0; 2], [to[0], to[1]], self.held.shift, self.held.alt)
    }

    /// Where the pointer's ray meets a plane, not much farther away than the part is.
    fn on_plane(&self, at: V3, out: V3, pointer: [f32; 2]) -> Option<V3> {
        let (eye, way) = (self.camera.eye(), self.camera.way(pointer));
        let far = (dot(at, out) - dot(eye, out)) / dot(way, out);
        (far > 0.0 && far < 4.0 * self.camera.far).then(|| add(eye, scale(way, far)))
    }

    /// Which way on screen leads out of the chosen cut's face, and how many millimeters a pixel is that way. Up, when the
    /// face looks at the person.
    fn outward(&self) -> ([f32; 2], f32) {
        let up = ([0.0, -1.0], self.camera.pixel(self.camera.far));
        let Some(cut) = self.selected.and_then(|i| self.cuts.get(i)) else {
            return up;
        };
        let long = 100.0 * up.1;
        let ends = [cut.place.at, add(cut.place.at, scale(cut.place.out, long))].map(|p| self.camera.seen(p));
        let [Some(a), Some(b)] = ends else { return up };
        let (by, pixels) = ([b[0] - a[0], b[1] - a[1]], far(a, b));
        if pixels < 25.0 {
            return up;
        }
        (by.map(|x| x / pixels), long / pixels)
    }

    /// How far out of the face a move on screen goes, in millimeters.
    fn pulled(&self, by: [f32; 2]) -> f32 {
        let (way, long) = self.outward();
        (by[0] * way[0] + by[1] * way[1]) * long
    }

    /// Sets the chosen cut's floor `height` above the face. Pulled out of the face a cut becomes a raised block, and back.
    fn pull_to(&mut self, height: f32) {
        let Some(cut) = self.chosen() else { return };
        if cut.kind != Kind::Groove {
            cut.kind = if height > 0.0 { Kind::Raise } else { Kind::Cut };
            Field::Depth.set(cut, height.abs());
        } else {
            Field::Depth.set(cut, -height);
        }
    }

    fn grip(&mut self, grip: Grip, old: &Cut, from: [f32; 2]) {
        let place = old.turned();
        let ends = [from, self.pointer].map(|p| self.on_plane(place.at, place.out, p));
        let [Some(a), Some(b)] = ends else { return };
        let (a, b) = (place.inside(a), place.inside(b));
        let by = [b[0] - a[0], b[1] - a[1]];
        let middle = self.held.alt;
        let Some(cut) = self.chosen() else { return };
        *cut = Cut { kind: cut.kind, ..*old };
        if grip == Grip::Move {
            cut.place.at = place.outside([by[0], by[1], 0.0]);
        } else if old.outline != Outline::Box {
            let long = |p: V3| p[0].hypot(p[1]);
            cut.half = [(old.half[0] + long(b) - long(a)).max(0.05); 2];
        } else if middle {
            cut.half = [0, 1].map(|i| (old.half[i] + by[i]).max(0.05));
        } else {
            cut.half = [0, 1].map(|i| (old.half[i] + 0.5 * by[i]).max(0.05));
            cut.place.at = place.outside([cut.half[0] - old.half[0], cut.half[1] - old.half[1], 0.0]);
        }
    }

    /// Where the chosen cut's handles are on screen.
    fn grips(&self) -> Option<[(Grip, [f32; 2]); 3]> {
        let cut = self.cuts.get(self.selected?)?;
        if !matches!(
            self.doing,
            Doing::Nothing | Doing::Gripping { .. } | Doing::Deepening { .. }
        ) {
            return None;
        }
        let (place, half) = (cut.turned(), cut.reach());
        let middle = self.camera.seen(place.at)?;
        let corner = if cut.outline == Outline::Box {
            half
        } else {
            [half[0], 0.0]
        };
        let corner = self.camera.seen(place.outside([corner[0], corner[1], 0.0]))?;
        let (way, _) = self.outward();
        let long = 46.0 * self.unit;
        let tip = [middle[0] + way[0] * long, middle[1] + way[1] * long];
        Some([(Grip::Move, middle), (Grip::Size, corner), (Grip::Depth, tip)])
    }

    fn over_grip(&self) -> Option<(Grip, Cut)> {
        let cut = *self.cuts.get(self.selected?)?;
        self.grips()?
            .into_iter()
            .rev()
            .find(|(_, at)| far(*at, self.pointer) < 10.0 * self.unit)
            .map(|(grip, _)| (grip, cut))
    }

    /// The settings of the chosen cut, beside it and inside the window. Away while the cut is being drawn.
    fn strip(&self) -> Option<Strip> {
        if matches!(
            self.doing,
            Doing::Drawing { .. } | Doing::Deepening { .. } | Doing::Ring { .. }
        ) {
            return None;
        }
        let cut = self.cuts.get(self.selected?)?;
        // while a value changes, the strip stays where it was
        let still = matches!(self.doing, Doing::Sliding { .. } | Doing::Typing { .. });
        let stood = self.before.get(self.selected?).filter(|_| still).unwrap_or(cut);
        let (place, half) = (stood.turned(), stood.reach());
        let more = stood.spacing * stood.copies.saturating_sub(1) as f32;
        let corners = [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]];
        let seen = corners.iter().filter_map(|c| {
            let x = c[0] * half[0] + if c[0] > 0.0 { more } else { 0.0 };
            self.camera.seen(place.outside([x, c[1] * half[1], 0.0]))
        });
        let around = seen.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, p| {
            [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]
        });
        let area = Strip::new(cut, [0.0; 2], self.unit).area;
        let ([wide, high], gap) = ([area[2], area[3]], 28.0 * self.unit);
        let [w, h] = self.camera.size;
        let right = around[2] + gap;
        let left = around[0] - gap - wide;
        let x = if right + wide < w || left < 0.0 { right } else { left };
        let at = [
            x.clamp(0.0, (w - wide - 4.0).max(0.0)),
            around[1].clamp(44.0 * self.unit, (h - high - 40.0 * self.unit).max(44.0 * self.unit)),
        ];
        Some(Strip::new(cut, at.map(f32::round), self.unit))
    }

    fn open_ring(&mut self, held: bool) {
        // whole inside the window
        let room = (RING.1 + 6.0) * self.unit;
        let at = [0, 1].map(|i| self.pointer[i].min(self.camera.size[i] - room).max(room));
        self.doing = Doing::Ring { at, held };
    }

    fn over_ring(&self) -> Option<usize> {
        let Doing::Ring { at, .. } = self.doing else {
            return None;
        };
        let by = [self.pointer[0] - at[0], self.pointer[1] - at[1]];
        // no need to aim: anywhere outside the hole counts
        (by[0].hypot(by[1]) > 0.5 * RING.0 * self.unit).then(|| {
            let turn = by[0].atan2(-by[1]) / std::f32::consts::TAU * SETUPS.len() as f32;
            (turn.round() as i32).rem_euclid(SETUPS.len() as i32) as usize
        })
    }

    fn pick(&mut self) {
        if let Some(i) = self.over_ring() {
            self.setup = i;
            self.selected = None; // the next drag draws with it
        }
        self.doing = Doing::Nothing;
    }

    /// The buttons at the top left.
    fn bar(&self) -> Vec<(String, [f32; 4])> {
        let u = self.unit;
        let mut x = 10.0 * u;
        let mut names = vec![(format!("Cutter: {}", SETUPS[self.setup].name), 170.0)];
        names.extend(EXAMPLES.map(|n| (format!("{n} cuts"), 62.0)));
        names
            .into_iter()
            .map(|(name, wide)| {
                let area = [x, 10.0 * u, x + wide * u, 36.0 * u];
                x += (wide + 5.0) * u;
                (name, area)
            })
            .collect()
    }

    fn over_bar(&self) -> Option<usize> {
        let p = self.pointer;
        let inside = |a: &[f32; 4]| p[0] >= a[0] && p[0] < a[2] && p[1] >= a[1] && p[1] < a[3];
        self.bar().iter().position(|(_, a)| inside(a))
    }

    fn hint(&self) -> &'static str {
        if let Some(why) = self.refused {
            return why;
        }
        match self.doing {
            Doing::Drawing { .. } => {
                "Let go to set the depth    Shift: even sides    Alt: from the middle    Esc: give up"
            }
            Doing::Deepening { .. } => {
                "Move: depth, or out of the face for a raised block    Shift: finer    Click: done    Esc: give up"
            }
            Doing::Gripping { .. } => "Shift: finer depth    Alt: from the middle    Esc: put it back",
            Doing::Sliding { .. } => "Shift: finer    Esc: put it back",
            Doing::Typing { .. } => "Type a number, then Enter",
            Doing::Ring { .. } => "Pick a cutter",
            _ if self.selected.is_some() => {
                "Drag the dots: move, size, depth    Sliders: drag, click to type, or wheel    Delete: remove    Esc: let go"
            }
            _ if self.hover.is_some() => {
                "Click: change this cut    Drag: draw a new cut here    Right click: pick a cutter"
            }
            _ => {
                "Drag on the part: cut    Right click: pick a cutter    Middle drag or Alt+drag: look round    Wheel: zoom"
            }
        }
    }

    /// Everything flat over the 3D view.
    pub fn marks(&self, letters: &Letters) -> Marks {
        let (mut to, u) = (Marks::default(), self.unit);
        let [w, h] = self.camera.size;
        if let Some(grips) = self.grips() {
            to.line(grips[0].1, grips[2].1, 2.0 * u, AMBER);
            let over = self.over_grip().map(|g| g.0);
            for (grip, at) in grips {
                let more = if over == Some(grip) { 2.0 } else { 0.0 };
                to.dot(at, (6.5 + more) * u, gray(0.08, 0.9));
                to.dot(
                    at,
                    (4.5 + more) * u,
                    if grip == Grip::Move { gray(1.0, 1.0) } else { AMBER },
                );
            }
        }
        if let (Doing::Drawing { .. } | Doing::Deepening { .. }, Some(cut)) =
            (&self.doing, self.selected.and_then(|i| self.cuts.get(i)))
        {
            let size = match cut.outline {
                Outline::Box => format!("{:.1} x {:.1} mm", 2.0 * cut.half[0], 2.0 * cut.half[1]),
                _ => format!("{:.1} mm across", 2.0 * cut.half[0]),
            };
            let way = if cut.kind == Kind::Raise { "high" } else { "deep" };
            let said = format!("{size}, {} {way}", Field::Depth.said(cut));
            let at = [self.pointer[0] + 18.0 * u, self.pointer[1] + 22.0 * u];
            let long = letters.long(&said) + 14.0 * u;
            to.boxed(
                [at[0], at[1], at[0] + long, at[1] + 22.0 * u],
                4.0 * u,
                0.0,
                gray(0.12, 0.9),
            );
            to.text(letters, [at[0] + 7.0 * u, at[1] + 11.0 * u], 0.0, &said, gray(1.0, 1.0));
        }
        if let (Some(strip), Some(cut)) = (self.strip(), self.selected.and_then(|i| self.cuts.get(i))) {
            let over = strip.under(self.pointer).map(|s| s.0);
            let typed = match &self.doing {
                Doing::Typing { field, text } => Some((*field, text.as_str())),
                _ => None,
            };
            strip.draw(cut, over, typed, letters, u, &mut to);
        }
        let over = self.over_bar();
        for (i, (name, area)) in self.bar().iter().enumerate() {
            to.boxed(
                *area,
                5.0 * u,
                0.0,
                gray(if over == Some(i) { 0.3 } else { 0.21 }, 0.97),
            );
            let middle = [0.5 * (area[0] + area[2]), 0.5 * (area[1] + area[3])];
            to.text(letters, middle, 0.5, name, gray(0.93, 1.0));
        }
        if !self.news.is_empty() {
            let long = letters.long(&self.news) + 16.0 * u;
            to.boxed(
                [w - long - 10.0 * u, 10.0 * u, w - 10.0 * u, 36.0 * u],
                5.0 * u,
                0.0,
                gray(0.12, 0.85),
            );
            to.text(letters, [w - 18.0 * u, 23.0 * u], 1.0, &self.news, gray(0.85, 1.0));
        }
        let long = 0.5 * letters.long(self.hint()) + 12.0 * u;
        to.boxed(
            [0.5 * w - long, h - 34.0 * u, 0.5 * w + long, h - 8.0 * u],
            5.0 * u,
            0.0,
            gray(0.12, 0.85),
        );
        let said = if self.refused.is_some() { AMBER } else { gray(0.85, 1.0) };
        to.text(letters, [0.5 * w, h - 21.0 * u], 0.5, self.hint(), said);
        self.draw_ring(letters, &mut to);
        to
    }

    fn draw_ring(&self, letters: &Letters, to: &mut Marks) {
        let Doing::Ring { at, .. } = self.doing else { return };
        let u = self.unit;
        let slice = std::f32::consts::PI / SETUPS.len() as f32;
        let over = self.over_ring();
        to.ring(at, RING.0 * u - 3.0, RING.1 * u + 3.0, 0.0, 4.0, gray(0.0, 0.3));
        for i in 0..SETUPS.len() {
            let turn = 2.0 * slice * i as f32;
            let lit = over == Some(i);
            let back = if lit { AMBER } else { gray(0.21, 0.97) };
            to.ring(at, RING.0 * u, RING.1 * u, turn, slice - 0.012, back);
            let r = 0.5 * (RING.0 + RING.1) * u;
            let middle = [at[0] + r * turn.sin(), at[1] - r * turn.cos()];
            icon(i, middle, 15.0 * u, u, gray(if lit { 0.08 } else { 0.92 }, 1.0), to);
        }
        to.dot(at, (RING.0 - 4.0) * u, gray(0.14, 0.95));
        let name = SETUPS[over.unwrap_or(self.setup)].name;
        let mut words: Vec<&str> = name.split(' ').collect();
        if words.len() > 2 {
            words = vec![name];
        }
        for (i, word) in words.iter().enumerate() {
            let y = at[1] + (i as f32 - 0.5 * (words.len() - 1) as f32) * 15.0 * u;
            to.text(letters, [at[0], y], 0.5, word, gray(1.0, 1.0));
        }
    }
}

/// How far a cut's floor stands out of the face.
fn height(cut: &Cut) -> f32 {
    if cut.kind == Kind::Raise { cut.depth } else { -cut.depth }
}

fn far(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A small drawing of cutter `i` in SETUPS, `r` to each side.
fn icon(i: usize, at: [f32; 2], r: f32, u: f32, color: Color, to: &mut Marks) {
    let [x, y] = at;
    let line = 1.8 * u;
    let area = |a: f32, b: f32| [x - a, y - b, x + a, y + b];
    match i {
        0 => to.boxed(area(r, 0.75 * r), 0.0, line, color),
        1 => to.boxed(area(r, 0.75 * r), 5.0 * u, line, color),
        2 => to.boxed(area(r, 0.4 * r), 0.4 * r, line, color),
        3 => to.ring(at, 0.85 * r - line, 0.85 * r, 0.0, 4.0, color),
        4 => {
            let corner = |k: usize| {
                let (s, c) = (k as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
                [x + 0.9 * r * s, y - 0.9 * r * c]
            };
            for k in 0..6 {
                to.line(corner(k), corner(k + 1), line, color);
            }
        }
        5 => {
            to.boxed(area(r, 0.75 * r), 4.0 * u, 1.2 * u, color);
            to.boxed(area(r - 3.0 * u, 0.75 * r - 3.0 * u), 2.0 * u, 1.2 * u, color);
        }
        6 => {
            for k in -2..=2 {
                let a = x + k as f32 * 0.45 * r;
                to.line([a, y - 0.7 * r], [a, y + 0.7 * r], 2.4 * u, color);
            }
        }
        _ => to.boxed(area(r, 0.7 * r), 3.0 * u, 0.0, color),
    }
}
