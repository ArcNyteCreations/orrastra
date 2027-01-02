// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays the speed trial: moves the mouse and presses keys as a person would, from the same place winit's events come in.

use std::f32::consts::TAU;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use orrastra_core::{Camera, Clocks, Cutting, Editor, From, Part, Run, Seen, Trial, command};
use orrastra_scene::V3;
use orrastra_ui::{Button, Event, Rect, Stroke};
use orrastra_window::Window;

use crate::hands::Hands;

/// What the trial is played with.
#[derive(Clone, Debug)]
pub enum With {
    Hall,
    /// A scene file, instead of the storage hall. It is only read.
    Scene(String),
    /// The practice panel, for how well cuts follow the hand.
    Cuts,
}

pub struct Player {
    with: With,
    trial: Trial,
    /// The scene's version and the camera when this part began.
    was: Option<(u64, Camera)>,
    /// Whether they were ever others in it. At its end the hand is back where it began, and so may be what it held.
    moved: bool,
    part: Option<Part>,
    /// How many letters are typed in this part.
    typed: u32,
    held: Option<Button>,
    asked: bool,
    /// Which opened scene was there before the one that is being opened. The rest is worth nothing without that one.
    before: Option<u64>,
    /// Prints which version of the scene is there at each picture, for tests/killed.rs.
    tells: bool,
}

/// On the panel's top, where a cut begins.
const ON: V3 = [0.02, -0.06, 0.04];

impl Player {
    pub fn new(with: With) -> Player {
        Player {
            trial: match with {
                With::Cuts => Trial::of_cutting(),
                _ => Trial::new(),
            },
            with,
            was: None,
            moved: false,
            part: None,
            typed: 0,
            held: None,
            asked: false,
            before: None,
            tells: std::env::var_os("ORRASTRA_TELL_VERSIONS").is_some(),
        }
    }

    /// Does the next bit. Gives the report when all is done, or why it stopped before that.
    pub fn play(&mut self, window: &mut Window, hands: &mut Hands, clocks: &mut Clocks) -> Option<Result<String>> {
        let desk = window.desk();
        if self.tells {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            println!("at {} version {}", now.as_millis(), desk.now().version);
        }
        let opens = self.before == Some(desk.now().opened);
        let goes_on = opens && (desk.behind() || !desk.jobs().now().is_empty());
        let version = desk.now().version;
        let camera = window.look().view().camera;
        self.moved |= match (self.part, self.was) {
            (Some(Part::Cut(Cutting::Turn, _)), Some(was)) => was.1 != camera,
            (_, Some(was)) => was.0 != version,
            _ => false,
        };
        let desk = window.desk();
        let Some((part, t)) = self.trial.now(clocks, goes_on, self.moved, desk.performance()) else {
            self.let_go(hands); // no Escape here: it would close the report
            return Some(Ok(self.trial.report()));
        };
        if self.part != Some(part) {
            if opens {
                self.let_go(hands);
                let why = desk.notice().map(|n| format!(": {}", n.text)).unwrap_or_default();
                return Some(Err(anyhow!("The trial stopped, because its scene did not open{why}")));
            }
            self.before = None;
            self.begin(part, window, hands);
            self.was = Some((window.desk().now().version, window.look().view().camera));
            self.moved = false;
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
            Part::Panel(..) => {}
            Part::Cut(Cutting::Small | Cutting::Big, _) if view.w == 0.0 => {} // not there yet
            Part::Cut(does @ (Cutting::Small | Cutting::Big), _) => {
                let [x, y, _] = window.look().view().camera.place(ON);
                let from = [
                    view.middle()[0] + x as f32 * view.h / 2.0,
                    view.middle()[1] - y as f32 * view.h / 2.0,
                ];
                if !std::mem::replace(&mut self.asked, true) {
                    hands.go(from); // what lies there is looked for before the press
                    return None;
                }
                let by = match does {
                    Cutting::Small => [0.055 * view.h, 0.04 * view.h],
                    _ => [0.15 * view.w, 0.15 * view.h],
                };
                let (sin, cos) = (t * TAU).sin_cos();
                let to = [from[0] + by[0] * (1.0 + 0.8 * sin), from[1] + by[1] * (1.0 + 0.7 * cos)];
                let at = if self.held.is_some() { to } else { from };
                self.hold(hands, Button::Left, at);
            }
            Part::Cut(Cutting::Turn, _) => self.hold(hands, Button::Middle, round(view)),
            Part::Open | Part::Turn | Part::Close | Part::Script => self.hold(hands, Button::Middle, round(view)),
            Part::PanNodes => self.hold(hands, Button::Middle, round(nodes)),
            Part::Drag | Part::Type | Part::Cut(Cutting::Old, _)
                if number.w == 0.0 && self.held.is_none() && !self.asked => {} // not there yet
            Part::Drag | Part::Cut(Cutting::Old, _) => {
                let [x, y] = number.middle();
                // pressed in the middle: it may be three numbers in a row, with a gap beside the middle one
                let by = self.held.map_or(0.0, |_| (t * 4.0 * TAU).sin() * 60.0);
                self.hold(hands, Button::Left, [x + by, y]);
            }
            Part::Move if window.desk().now().picked.is_empty() && !self.asked => {} // not there yet
            Part::Move => {
                let at = round(view);
                hands.go(at);
                if !std::mem::replace(&mut self.asked, true) {
                    key(hands, "G");
                }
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
        if matches!(self.part, Some(Part::Cut(Cutting::Small | Cutting::Big, _))) {
            key(hands, "Escape"); // the cut, and then the cutter
            self.let_go(hands);
            key(hands, "Escape");
        }
        self.let_go(hands);
        if self.part == Some(Part::Move) {
            key(hands, "Return"); // to take it back would change the scene while the next one opens
        }
        if self.part == Some(Part::Type) {
            key(hands, "Escape"); // the field. While a scene opens, it would stop that
        }
        let desk = window.desk().clone();
        window.show(Editor::Nodes, part == Part::PanNodes);
        let look = window.look();
        match part {
            Part::Open | Part::Type => {
                self.before = Some(desk.now().opened);
                match &self.with {
                    With::Scene(file) => desk.run("load_scene", [("path", file.as_str().into())]),
                    _ => desk.run("open_practice", []),
                }
            }
            Part::Panel(cuts, crowded) => {
                self.before = Some(desk.now().opened);
                desk.run(
                    "open_panel",
                    [("cuts", (cuts as i64).into()), ("crowded", crowded.into())],
                );
            }
            Part::Cut(does, from) => {
                let (target, distance, tilt) = match from {
                    From::Whole => ([0.0, 0.0, 0.01], 0.9, 0.75),
                    From::Close => ([-0.09, -0.01, 0.034], 0.26, 0.75),
                    From::Flat => ([-0.06, -0.03, 0.04], 0.42, 0.1),
                };
                look.view_mut().camera = Camera {
                    target,
                    distance,
                    turn: -1.1,
                    tilt,
                    ..Camera::FIRST
                };
                match does {
                    Cutting::Small | Cutting::Big => {
                        if let Some(Run::Window(run)) = command("tool_cut_box").map(|c| c.run) {
                            run(look, &Default::default());
                        }
                    }
                    Cutting::Turn => {}
                    Cutting::Old => {
                        let now = desk.now();
                        let cuts = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"cut");
                        let cuts: Vec<_> = cuts.map(|(id, _)| id.clone()).collect();
                        // picked again its numbers would go and come, and the hand would lose them
                        if let Some(cut) = cuts.get(cuts.len() / 2).filter(|c| now.nodes[..] != [(*c).clone()]) {
                            desk.run("select_none", []);
                            desk.run("select_nodes", [("nodes", cut.as_ref().into())]);
                        }
                    }
                }
            }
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
            Part::Move => {
                let now = desk.now();
                let object = now.scene.objects().iter().find(|(_, o)| o.node().is_some());
                if let Some((object, _)) = object {
                    desk.run("select", [("objects", object.as_ref().into())]);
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
}

fn key(hands: &mut Hands, name: &str) {
    hands.add(Event::Key(Stroke {
        key: name.into(),
        ..Stroke::default()
    }));
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use orrastra_core::Desk;

    use super::*;

    /// Plays until this is so, or the trial ends.
    fn play(with: With, until: impl Fn(&Desk) -> bool) -> Option<Result<String>> {
        let mut window = Window::new(Desk::open(|| {}));
        let (mut hands, mut clocks) = (Hands::default(), Clocks::start(|| {}));
        let (mut player, began) = (Player::new(with), Instant::now());
        while !until(window.desk()) {
            assert!(began.elapsed() < Duration::from_secs(60), "it never came");
            let ended = player.play(&mut window, &mut hands, &mut clocks);
            if ended.is_some() {
                return ended;
            }
            loop {
                let input = hands.input([1440, 810], 1.0, began.elapsed().as_secs_f64());
                window.picture_in(0, input);
                if !hands.more() {
                    break;
                }
            }
        }
        None
    }

    #[test]
    fn the_trial_plays_with_its_scene_or_says_why_not() {
        let opened = |desk: &Desk| desk.now().scene.objects().len() > 2000;
        assert!(play(With::Hall, opened).is_none(), "the hall opens");
        let why = play(With::Scene("nowhere.orrastra".into()), |_| false)
            .unwrap()
            .unwrap_err();
        let why = why.to_string();
        assert!(why.contains("did not open") && why.contains("nowhere"), "{why}");
    }

    #[test]
    fn the_hand_of_the_cutting_trial_finds_the_panel() {
        let cut = |desk: &Desk| desk.now().scene.nodes().iter().any(|(_, n)| *n.kind == *"cut");
        assert!(play(With::Cuts, cut).is_none(), "nothing was cut");
    }

    /// A slow start took so long that the time for opening the scene was over, and the trial went on without one.
    #[test]
    fn the_trial_begins_with_the_first_picture() {
        let mut window = Window::new(Desk::open(|| {}));
        let mut player = Player::new(With::Hall);
        std::thread::sleep(Duration::from_millis(4100));
        player.play(&mut window, &mut Hands::default(), &mut Clocks::start(|| {}));
        assert_eq!(player.part, Some(Part::Open));
    }
}
