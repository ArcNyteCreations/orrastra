// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays the speed trial: moves the mouse and presses keys as a person would, from the same place winit's events come in.

use std::f32::consts::TAU;
use std::time::{SystemTime, UNIX_EPOCH};

use orrastra_core::{Clocks, Editor, Part, Seen, Trial};
use orrastra_ui::{Button, Event, Rect, Stroke};
use orrastra_window::Window;

use crate::hands::Hands;

pub struct Player {
    /// A scene file to play with instead of the storage hall. It is only read.
    scene: Option<String>,
    trial: Trial,
    part: Option<Part>,
    /// How many letters are typed in this part.
    typed: u32,
    held: Option<Button>,
    asked: bool,
    /// Prints which version of the scene is there at each picture, for tests/killed.rs.
    tells: bool,
}

impl Player {
    pub fn new(scene: Option<String>) -> Player {
        Player {
            scene,
            trial: Trial::new(),
            part: None,
            typed: 0,
            held: None,
            asked: false,
            tells: std::env::var_os("ORRASTRA_TELL_VERSIONS").is_some(),
        }
    }

    /// Does the next bit. Gives the report when all is done.
    pub fn play(&mut self, window: &mut Window, hands: &mut Hands, clocks: &mut Clocks) -> Option<String> {
        if self.tells {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            println!("at {} version {}", now.as_millis(), window.desk().now().version);
        }
        let Some((part, t)) = self.trial.now(clocks, window.desk().performance()) else {
            self.let_go(hands); // no Escape here: it would close the report
            return Some(self.trial.report());
        };
        if self.part != Some(part) {
            self.begin(part, window, hands);
            (self.part, self.typed, self.asked) = (Some(part), 0, false);
            return None; // the window shows what is new before a hand reaches for it
        }
        let [view, nodes, number] = window.places();
        let round = |r: Rect| {
            let (sin, cos) = (t * 3.0 * TAU).sin_cos();
            let [x, y] = r.middle();
            [x + cos * r.w * 0.3, y + sin * r.h * 0.3]
        };
        match part {
            Part::Open | Part::Turn | Part::Close | Part::Script => self.hold(hands, Button::Middle, round(view)),
            Part::PanNodes => self.hold(hands, Button::Middle, round(nodes)),
            Part::Drag | Part::Type if number.w == 0.0 && self.held.is_none() && !self.asked => {} // not there yet
            Part::Drag => {
                let [x, y] = number.middle();
                // pressed in the middle: it may be three numbers in a row, with a gap beside the middle one
                let by = self.held.map_or(0.0, |_| (t * 4.0 * TAU).sin() * 60.0);
                self.hold(hands, Button::Left, [x + by, y]);
            }
            Part::Type => {
                if !std::mem::replace(&mut self.asked, true) {
                    hands.go(number.middle());
                    hands.add(Event::Press(Button::Left, 1));
                    hands.add(Event::Release(Button::Left));
                }
                if self.typed < (t * 40.0) as u32 {
                    self.typed += 1;
                    let digit = (self.typed % 9 + 1).to_string();
                    key(hands, &digit);
                    hands.add(Event::Text(digit));
                }
            }
            Part::Stop => {
                if !std::mem::replace(&mut self.asked, true) {
                    window.desk().run("stop_script", []);
                }
            }
        }
        None
    }

    fn begin(&mut self, part: Part, window: &mut Window, hands: &mut Hands) {
        self.release(hands);
        let desk = window.desk().clone();
        window.show(Editor::Nodes, part == Part::PanNodes);
        let look = window.look();
        match part {
            Part::Open | Part::Type => match &self.scene {
                Some(file) => desk.run("load_scene", [("path", file.as_str().into())]),
                None => desk.run("open_practice", []),
            },
            Part::PanNodes => look.nodes_seen = Some(Seen::All),
            Part::Turn => look.frame = Some(Seen::All),
            Part::Close => look.view_mut().camera.distance *= 0.3,
            Part::Drag => {
                // only a node, so the last number is one of its shape
                let now = desk.now();
                let node = now.scene.objects().iter().find_map(|(_, o)| o.node());
                if let Some(node) = node {
                    desk.run("select_none", []);
                    desk.run("select_nodes", [("nodes", node.as_ref().into())]);
                }
            }
            Part::Script => {
                look.frame = Some(Seen::All);
                desk.run("run_script", [("code", "while True: pass".into())]);
            }
            Part::Stop => {}
        }
    }

    fn hold(&mut self, hands: &mut Hands, button: Button, at: [f32; 2]) {
        hands.go(at);
        if self.held.is_none() {
            hands.add(Event::Press(button, 1));
            self.held = Some(button);
        }
    }

    fn let_go(&mut self, hands: &mut Hands) {
        if let Some(button) = self.held.take() {
            hands.add(Event::Release(button));
        }
    }

    fn release(&mut self, hands: &mut Hands) {
        self.let_go(hands);
        if self.part == Some(Part::Type) {
            key(hands, "Escape"); // only then: it would also stop a scene that is being opened
        }
    }
}

fn key(hands: &mut Hands, name: &str) {
    hands.add(Event::Key(Stroke {
        key: name.into(),
        ..Stroke::default()
    }));
}
