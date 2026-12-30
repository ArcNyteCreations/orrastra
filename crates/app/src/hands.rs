// SPDX-License-Identifier: GPL-3.0-or-later
//! The mouse and the keys, from winit's words to our toolkit's.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use orrastra_ui::{Button, Event, Input, Stroke};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

#[derive(Default)]
pub struct Hands {
    /// What happened, with the mouse and the keys as they were then.
    events: VecDeque<(Event, Option<[f32; 2]>, ModifiersState)>,
    /// Where the mouse and the keys were in the last input given.
    given: (Option<[f32; 2]>, ModifiersState),
    mouse: Option<[f32; 2]>,
    keys: ModifiersState,
    held: Vec<Button>,
    /// The last press: which, where, when, and how many in a row.
    last: Option<(Button, [f32; 2], Instant, u8)>,
}

const AGAIN: Duration = Duration::from_millis(400);

impl Hands {
    /// Puts the mouse here, in points.
    pub fn go(&mut self, to: [f32; 2]) {
        self.mouse = Some(to);
    }

    /// Where the mouse is and was, when a point has another size now.
    pub fn rescale(&mut self, by: f32) {
        let all = self.events.iter_mut().map(|e| &mut e.1);
        for at in all.chain([&mut self.mouse]).flatten() {
            *at = at.map(|x| x * by);
        }
    }

    pub fn add(&mut self, event: Event) {
        self.events.push_back((event, self.mouse, self.keys));
    }

    /// Whether [`Hands::input`] has not given everything yet.
    pub fn more(&self) -> bool {
        !self.events.is_empty() || self.given != (self.mouse, self.keys)
    }

    /// What happened next: at most one key or button at a time, so that each is seen where the mouse was, and after what
    /// the one before it did. That matters when a picture takes long and much has happened since.
    pub fn input(&mut self, size: [u32; 2], scale: f32, time: f64) -> Input {
        let (mut events, mut mouse, mut keys) = (vec![], self.mouse, self.keys);
        while let Some((event, _, _)) = self.events.front() {
            if !events.is_empty() && matches!(event, Event::Press(..) | Event::Release(_) | Event::Key(_)) {
                break;
            }
            let (event, at, held) = self.events.pop_front().expect("it is there");
            (mouse, keys) = (at, held);
            events.push(event);
        }
        self.given = (mouse, keys);
        Input {
            size: size.map(|s| s as f32 / scale),
            scale,
            time,
            mouse,
            ctrl: keys.control_key(),
            shift: keys.shift_key(),
            alt: keys.alt_key(),
            events,
        }
    }

    /// False when the event changes nothing.
    pub fn take(&mut self, event: WindowEvent, scale: f32) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = Some([position.x as f32 / scale, position.y as f32 / scale]);
            }
            WindowEvent::CursorLeft { .. } if self.held.is_empty() => self.mouse = None,
            WindowEvent::ModifiersChanged(keys) => self.keys = keys.state(),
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
                let (now, at) = (Instant::now(), self.mouse.unwrap_or_default());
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
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(stroke) = self.stroke(&event) {
                    self.add(Event::Key(stroke));
                }
                let typed = event.text.as_deref().unwrap_or_default();
                let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
                // AltGr is Ctrl and Alt together, and it types letters
                if !typed.is_empty() && self.keys.control_key() == self.keys.alt_key() {
                    self.add(Event::Text(typed));
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => self.add(Event::Compose(text, cursor)),
            WindowEvent::Ime(Ime::Commit(text)) => self.add(Event::Text(text)),
            // What is held now is let go of where nobody tells us.
            WindowEvent::Focused(false) => {
                self.keys = ModifiersState::empty();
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
            ctrl: self.keys.control_key(),
            shift: self.keys.shift_key(),
            alt: self.keys.alt_key(),
        })
    }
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
    Some(match &event.logical_key {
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
