// SPDX-License-Identifier: GPL-3.0-or-later
//! The mouse and the keys, from winit's words to our toolkit's.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::devices::{self, PenSeen, Puck};
use orrastra_ui::{Button, Event, Input, Passed, Pen, Stroke};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// Where the mouse is, how the pen is held when it is one, and the keys that are held.
#[derive(Clone, Copy, Default, PartialEq)]
struct Held {
    mouse: Option<[f32; 2]>,
    pen: Option<Pen>,
    keys: ModifiersState,
}

#[derive(Default)]
pub struct Hands {
    /// What happened, and what was held then.
    events: VecDeque<(Event, Held)>,
    /// Where the mouse came by and when, how the pen was held, and how many events had come before.
    path: VecDeque<([f32; 2], Instant, Option<Pen>, u64)>,
    /// So many events came, and so many were given.
    came: u64,
    gave: u64,
    /// What was held in the last input given.
    given: Held,
    now: Held,
    held: Vec<Button>,
    /// The keys that are down, by where they are.
    down: Vec<String>,
    /// How a 3D mouse is pushed and turned.
    push: [f32; 6],
    endless: Endless,
    /// The last press: which, where, when, and how many in a row.
    last: Option<(Button, [f32; 2], Instant, u8)>,
}

/// A mouse that goes on where the window ends: it is put at the other side, and what it does is counted on.
#[derive(Default)]
struct Endless {
    on: bool,
    /// Where the mouse really is, and how far from there it is counted.
    real: [f32; 2],
    by: [f32; 2],
    /// It was put from here to there, but word from before that may still come.
    put: Option<[[f32; 2]; 2]>,
}

impl Endless {
    fn moved(&mut self, real: [f32; 2]) -> [f32; 2] {
        let far = |[x, y]: [f32; 2]| (x - real[0]).hypot(y - real[1]);
        if let Some([from, to]) = self.put.take_if(|[from, to]| far(*to) < far(*from)) {
            self.by = [0, 1].map(|i| self.by[i] + from[i] - to[i]);
        }
        self.real = real;
        [0, 1].map(|i| real[i] + self.by[i])
    }

    /// Where the mouse has to be put now, in a window of this size.
    fn put(&mut self, size: [f32; 2]) -> Option<[f32; 2]> {
        if !self.on || self.put.is_some() {
            return None;
        }
        let to = [0, 1].map(|i| match self.real[i] {
            x if x < 2.0 => size[i] - 4.0,
            x if x > size[i] - 3.0 => 3.0,
            x => x,
        });
        (to != self.real).then(|| {
            self.put = Some([self.real, to]);
            to
        })
    }
}

const AGAIN: Duration = Duration::from_millis(400);

impl Hands {
    /// Puts the mouse here, in points.
    pub fn go(&mut self, to: [f32; 2]) {
        self.now.mouse = Some(to);
    }

    /// Where the mouse is and was, when a point has another size now.
    pub fn rescale(&mut self, by: f32) {
        let endless = &mut self.endless;
        let put = endless.put.iter_mut().flatten();
        for at in put.chain([&mut endless.real, &mut endless.by]) {
            *at = at.map(|x| x * by);
        }
        let all = self.events.iter_mut().map(|e| &mut e.1.mouse);
        for at in all.chain([&mut self.now.mouse]).flatten() {
            *at = at.map(|x| x * by);
        }
        for (at, ..) in &mut self.path {
            *at = at.map(|x| x * by);
        }
    }

    /// Whether the mouse goes on where the window ends. False in the end puts it back to where it really is.
    pub fn endless(&mut self, on: bool) {
        if self.endless.on && !on {
            self.endless.by = [0.0; 2];
            self.endless.put = None;
            self.now.mouse = self.now.mouse.map(|_| self.endless.real);
        }
        self.endless.on = on;
    }

    /// Puts the mouse at the other side of the window when it has to go on. Where that can't be done it just stops.
    pub fn go_round(&mut self, window: &winit::window::Window, scale: f32) {
        if devices::touches() {
            return;
        }
        let size: [u32; 2] = window.inner_size().into();
        if let Some([x, y]) = self.endless.put(size.map(|s| s as f32 / scale))
            && window
                .set_cursor_position(PhysicalPosition::new(x * scale, y * scale))
                .is_err()
        {
            self.endless.put = None;
        }
    }

    /// Takes what a 3D mouse says.
    pub fn puck(&mut self, said: Puck) {
        match said {
            Puck::Push(push) => self.push = push,
            Puck::Key(key) => self.add(Event::Key(Stroke {
                key: key.into(),
                ctrl: self.now.keys.control_key(),
                shift: self.now.keys.shift_key(),
                alt: self.now.keys.alt_key(),
                again: false,
            })),
        }
    }

    pub fn add(&mut self, event: Event) {
        self.came += 1;
        self.events.push_back((event, self.now));
    }

    /// Takes what the pen told. False when it told nothing, or when it is a mouse that moves.
    fn ask_pen(&mut self, scale: f32) -> bool {
        let drawn = devices::pens();
        if !devices::touches() {
            self.now.pen = None;
            return false;
        }
        let told = !drawn.is_empty();
        self.drew(drawn, scale);
        told
    }

    /// The pen came by here, in pixels.
    fn drew(&mut self, all: Vec<PenSeen>, scale: f32) {
        for seen in all {
            self.now.pen = Some(seen.pen);
            self.came_by(seen.at.map(|x| x / scale), seen.when);
        }
    }

    /// A pen tells of itself hundreds of times a second, and a stroke needs all of it.
    fn came_by(&mut self, at: [f32; 2], when: Instant) {
        /// More than a hand does while the longest picture is made.
        const MOST: usize = 10_000;
        if self.path.len() == MOST {
            self.path.pop_front();
        }
        self.path.push_back((at, when, self.now.pen, self.came));
    }

    /// Whether [`Hands::input`] has not given everything yet.
    pub fn more(&self) -> bool {
        !self.events.is_empty() || !self.path.is_empty() || self.given != self.now
    }

    /// What happened next: at most one key or button at a time, so that each is seen where the mouse was, and after what
    /// the one before it did. That matters when a picture takes long and much has happened since.
    pub fn input(&mut self, size: [u32; 2], scale: f32, time: f64) -> Input {
        let (mut events, mut held) = (vec![], self.now);
        let mut all_before = self.came;
        while let Some((event, ..)) = self.events.front() {
            let alone = matches!(
                event,
                Event::Press(..) | Event::Release(_) | Event::Key(_) | Event::KeyUp
            );
            if !events.is_empty() && alone {
                break;
            }
            let (event, then) = self.events.pop_front().expect("it is there");
            held = then;
            self.gave += 1;
            // what came after a button went down belongs to the next picture
            all_before = self.gave - u64::from(alone);
            events.push(event);
        }
        self.given = held;
        let Held { mouse, pen, keys } = held;
        let now = Instant::now();
        let many = self
            .path
            .iter()
            .take_while(|(.., before)| *before <= all_before)
            .count();
        let path = self.path.drain(..many);
        let path = path.map(|(at, when, pen, _)| Passed {
            at,
            time: time - now.saturating_duration_since(when).as_secs_f64(),
            pen,
        });
        Input {
            size: size.map(|s| s as f32 / scale),
            scale,
            time,
            mouse,
            pen,
            ctrl: keys.control_key(),
            shift: keys.shift_key(),
            alt: keys.alt_key(),
            down: self.down.clone(),
            push: self.push,
            path: path.collect(),
            events,
            under: None,
        }
    }

    /// The mouse is nowhere now. False when it still counts, as with a button held down.
    pub fn leave(&mut self) -> bool {
        let goes = self.held.is_empty() && !self.endless.on;
        goes && self.now.mouse.take().is_some()
    }

    /// False when the event changes nothing.
    pub fn take(&mut self, event: WindowEvent, scale: f32) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let at = self
                    .endless
                    .moved([position.x as f32 / scale, position.y as f32 / scale]);
                self.now.mouse = Some(at);
                if !self.ask_pen(scale) {
                    self.came_by(at, Instant::now());
                }
            }
            WindowEvent::CursorLeft { .. } => return self.leave(),
            WindowEvent::ModifiersChanged(keys) => self.now.keys = keys.state(),
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    MouseButton::Middle => Button::Middle,
                    _ => return false,
                };
                if state == ElementState::Released {
                    self.held.retain(|b| *b != button);
                    self.add(Event::Release(button));
                    return true;
                }
                // no move comes before a tap right where the pen hovered
                self.ask_pen(scale);
                let (now, at) = (Instant::now(), self.now.mouse.unwrap_or_default());
                let times = match self.last {
                    Some((b, [x, y], when, times))
                        if b == button && now - when < AGAIN && (x - at[0]).hypot(y - at[1]) < 5.0 =>
                    {
                        times % 3 + 1
                    }
                    _ => 1,
                };
                self.last = Some((button, at, now, times));
                self.held.push(button);
                self.add(Event::Press(button, times));
            }
            WindowEvent::MouseWheel { delta, .. } => self.add(Event::Wheel(match delta {
                MouseScrollDelta::LineDelta(x, y) => [x, y],
                MouseScrollDelta::PixelDelta(p) => [p.x, p.y].map(|p| p as f32 / scale / 40.0),
            })),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Released => {
                let place = place(&event);
                self.down.retain(|k| Some(k) != place.as_ref());
                self.add(Event::KeyUp);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(place) = place(&event).filter(|p| !self.down.contains(p)) {
                    self.down.push(place);
                }
                if let Some(stroke) = self.stroke(&event) {
                    self.add(Event::Key(stroke));
                }
                let typed = event.text.as_deref().unwrap_or_default();
                let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
                // AltGr is Ctrl and Alt together, and it types letters
                if !typed.is_empty() && self.now.keys.control_key() == self.now.keys.alt_key() {
                    self.add(Event::Text(typed));
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => self.add(Event::Compose(text, cursor)),
            WindowEvent::Ime(Ime::Commit(text)) => self.add(Event::Text(text)),
            // What is held now is let go of where nobody tells us.
            WindowEvent::Focused(false) => {
                self.now.keys = ModifiersState::empty();
                self.down.clear();
                self.push = [0.0; 6];
                self.add(Event::Away);
                for button in std::mem::take(&mut self.held) {
                    self.add(Event::Release(button));
                }
            }
            _ => return false,
        }
        true
    }

    fn stroke(&self, event: &KeyEvent) -> Option<Stroke> {
        Some(Stroke {
            key: name(event)?,
            ctrl: self.now.keys.control_key(),
            shift: self.now.keys.shift_key(),
            alt: self.now.keys.alt_key(),
            again: event.repeat,
        })
    }
}

/// Where a key is, by the name of the letter that is there on an American keyboard.
fn place(event: &KeyEvent) -> Option<String> {
    let PhysicalKey::Code(code) = event.physical_key else {
        return None;
    };
    let name = format!("{code:?}");
    let short = ["Key", "Arrow"].iter().find_map(|p| name.strip_prefix(p));
    Some(short.unwrap_or(&name).to_owned())
}

/// The names the list of tools uses, which are Blender's.
fn name(event: &KeyEvent) -> Option<String> {
    let PhysicalKey::Code(code) = event.physical_key else {
        return None;
    };
    let place = format!("{code:?}"); // "KeyA", "Digit1", "Numpad1"
    // Digits beside the letters type numbers; those at the right look from the front, the side and above.
    let pad = match code {
        KeyCode::NumpadDecimal => Some("."),
        KeyCode::NumpadSubtract => Some("-"),
        KeyCode::NumpadAdd => Some("+"),
        KeyCode::NumpadDivide => Some("/"),
        KeyCode::NumpadMultiply => Some("*"),
        KeyCode::NumpadEnter => return Some("Return".into()),
        _ => place.strip_prefix("Numpad").filter(|n| n.len() == 1),
    };
    if let Some(pad) = pad {
        return Some(format!("Num {pad}"));
    }
    // with Shift, or on a French keyboard, they give other signs
    if let Some(digit) = place.strip_prefix("Digit") {
        return Some(digit.into());
    }
    // with Shift a key types another sign, but it is still that key
    Some(match &event.key_without_modifiers() {
        Key::Named(NamedKey::Enter) => "Return".into(),
        Key::Named(NamedKey::ArrowLeft) => "Left".into(),
        Key::Named(NamedKey::ArrowRight) => "Right".into(),
        Key::Named(NamedKey::ArrowUp) => "Up".into(),
        Key::Named(NamedKey::ArrowDown) => "Down".into(),
        Key::Named(NamedKey::Process) => return None, // an input method has it
        Key::Named(key) => format!("{key:?}"),
        Key::Character(c) if c.is_ascii() => c.to_uppercase(),
        // A layout with other letters: the key where the letter is on others.
        _ => place.strip_prefix("Key")?.into(),
    })
}

/// On a slow card a whole click, and the mouse gone on since, fell into one picture: nothing was picked.
#[test]
fn a_click_counts_where_it_was_made() {
    let mut hands = Hands::default();
    hands.go([5.0, 5.0]);
    hands.add(Event::Press(Button::Left, 1));
    hands.add(Event::Release(Button::Left));
    hands.go([90.0, 5.0]);
    let mut seen = vec![];
    while hands.more() {
        let input = hands.input([100, 100], 1.0, 0.0);
        seen.push((input.mouse.unwrap()[0], input.events.len()));
    }
    assert_eq!(seen, [(5.0, 1), (5.0, 1), (90.0, 0)]);
}

/// A stroke goes through all places between two pictures, and begins where the button went down.
#[test]
fn the_way_of_the_mouse_is_whole() {
    let mut hands = Hands::default();
    hands.came_by([1.0, 0.0], Instant::now());
    hands.add(Event::Press(Button::Left, 1));
    hands.came_by([2.0, 0.0], Instant::now());
    hands.came_by([3.0, 0.0], Instant::now());
    hands.add(Event::Release(Button::Left));
    hands.came_by([4.0, 0.0], Instant::now());
    let mut seen = vec![];
    while hands.more() {
        let input = hands.input([100, 100], 1.0, 9.0);
        seen.push(input.path.iter().map(|p| p.at[0]).collect::<Vec<_>>());
    }
    assert_eq!(seen, [vec![1.0], vec![2.0, 3.0], vec![4.0]]);
}

/// A pen says how hard it presses at each place, also where the button went down. A mouse after it is no pen.
#[test]
fn each_place_of_a_pen_has_its_pressure() {
    let mut hands = Hands::default();
    let at = |x: f32, pressure: f32| PenSeen {
        at: [x, 0.0],
        when: Instant::now(),
        pen: Pen {
            pressure,
            tilt: [0.0; 2],
            turn: 0.0,
            flipped: false,
        },
    };
    hands.drew(vec![at(2.0, 0.1)], 2.0);
    hands.add(Event::Press(Button::Left, 1));
    hands.drew(vec![at(4.0, 0.5), at(6.0, 0.75)], 2.0);
    let first = hands.input([100, 100], 2.0, 9.0);
    assert_eq!(first.pen.unwrap().pressure, 0.1);
    let second = hands.input([100, 100], 2.0, 9.0);
    let path: Vec<_> = second.path.iter().map(|p| (p.at[0], p.pen.unwrap().pressure)).collect();
    assert_eq!(path, [(2.0, 0.5), (3.0, 0.75)]);
    let position = PhysicalPosition::new(8.0, 0.0);
    let device_id = winit::event::DeviceId::dummy();
    hands.take(WindowEvent::CursorMoved { device_id, position }, 2.0);
    assert!(hands.input([100, 100], 2.0, 9.0).path[0].pen.is_none());
}

/// At the window's edge the mouse is put to the other side, while word of where it was may still be under way.
#[test]
fn an_endless_mouse_goes_on_without_a_jump() {
    let mut mouse = Endless {
        on: true,
        ..Endless::default()
    };
    assert_eq!(mouse.moved([1.0, 50.0]), [1.0, 50.0]);
    let to = mouse.put([100.0, 100.0]).unwrap();
    assert_eq!(mouse.moved([0.0, 50.0]), [0.0, 50.0], "from before");
    assert_eq!(mouse.put([100.0, 100.0]), None);
    assert_eq!(mouse.moved(to), [1.0, 50.0]);
    assert_eq!(mouse.moved([to[0] - 10.0, 52.0]), [-9.0, 52.0]);
}
