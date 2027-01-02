// SPDX-License-Identifier: GPL-3.0-or-later
//! The window without a window: hands and keys go in, pictures come out.
#![allow(dead_code)] // each file of tests uses a part of it

#[path = "../../../gpu/tests/lent/mod.rs"]
mod lent;

#[allow(unused_imports)] // not each makes pictures
pub use lent::card;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler};
use orrastra_core::{Desk, State};
use orrastra_gpu::{Format, Image, Turns};
use orrastra_ui::accesskit::{Node, TreeUpdate};
use orrastra_ui::{Button, Event, Input, Letters, Rect, Stroke, Under, rect};
use orrastra_window::{Pen, Picture, Window};

/// How long to wait for something that has to come. Only a test that hangs gets there: GitHub's slow machines, with other
/// tests beside this one, took over 30 seconds for what takes one.
pub const PATIENCE: Duration = Duration::from_secs(120);

fn bounds(node: &Node) -> Option<Rect> {
    let b = node.bounds()?;
    Some(rect(
        b.x0 as f32,
        b.y0 as f32,
        (b.x1 - b.x0) as f32,
        (b.y1 - b.y0) as f32,
    ))
}

pub struct Stage {
    pub window: Window,
    /// The window the hands are in; 0 is the main one.
    pub at: u32,
    pub size: [f32; 2],
    pub scale: f32,
    pub mouse: [f32; 2],
    /// The mouse is a pen, held like this.
    pub pen: Option<orrastra_ui::Pen>,
    pub held: [bool; 3], // Ctrl, Shift, Alt
    pub down: Vec<String>,
    pub push: [f32; 6],
    /// What an eyedropper would see.
    pub under: Option<Under>,
    pub began: Instant,
    /// Whether a screen reader listens.
    pub listens: bool,
    pub tree: Option<TreeUpdate>,
    readers: HashMap<u32, Tree>,
    /// Those of the window the hands are in.
    letters: Letters,
}

/// A screen reader that says nothing. It breaks at a tree no real one could read.
struct Quiet;

impl TreeChangeHandler for Quiet {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}

impl Stage {
    pub fn new() -> Stage {
        Stage::of(Desk::open(|| {}))
    }

    pub fn of(desk: Desk) -> Stage {
        Stage::with(Window::new(desk))
    }

    pub fn with(window: Window) -> Stage {
        Stage {
            letters: window.ui.text.letters(),
            window,
            at: 0,
            size: [1440.0, 810.0],
            scale: 1.0,
            mouse: [-1.0; 2],
            pen: None,
            held: [false; 3],
            down: vec![],
            push: [0.0; 6],
            under: None,
            began: Instant::now(),
            listens: true,
            tree: None,
            readers: HashMap::new(),
        }
    }

    pub fn step(&mut self, events: Vec<Event>) -> orrastra_window::Picture {
        let input = Input {
            size: self.size,
            scale: self.scale,
            time: self.began.elapsed().as_secs_f64(),
            mouse: Some(self.mouse),
            ctrl: self.held[0],
            shift: self.held[1],
            alt: self.held[2],
            down: self.down.clone(),
            push: self.push,
            pen: self.pen,
            path: vec![],
            events,
            under: self.under,
        };
        self.window.ui_of(self.at).access_on = self.listens;
        let (picture, tree) = self.window.picture_in(self.at, input);
        self.letters = self.window.ui_of(self.at).text.letters();
        if let Some(update) = tree.clone() {
            match self.readers.get_mut(&self.at) {
                Some(reader) => reader.update_and_process_changes(update, &mut Quiet),
                None => drop(self.readers.insert(self.at, Tree::new(update, true))),
            }
        }
        self.tree = tree;
        picture
    }

    pub fn now(&self) -> Arc<State> {
        self.window.desk().now()
    }

    /// Makes pictures until this is so and all work is done. One job can lead to another by way of a picture, so it has to stay
    /// quiet for a few.
    #[track_caller]
    pub fn until(&mut self, what: impl Fn(&State) -> bool) {
        let began = Instant::now();
        let mut quiet = 0;
        while quiet < 4 {
            let desk = self.window.desk();
            let is_quiet = !desk.behind() && what(&desk.now()) && desk.jobs().now().is_empty();
            quiet = if is_quiet { quiet + 1 } else { 0 };
            self.step(vec![]);
            let notice = self.window.desk().notice();
            assert!(began.elapsed() < PATIENCE, "it never came; notice: {notice:?}");
            if quiet == 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    pub fn hall(&mut self) {
        self.window.desk().run("open_practice", []);
        self.until(|s| s.scene.objects().len() == 2442);
    }

    pub fn go(&mut self, to: [f32; 2]) {
        self.mouse = to;
        self.step(vec![]);
    }

    pub fn press(&mut self) {
        self.step(vec![Event::Press(Button::Left, 1)]);
    }

    pub fn release(&mut self) {
        self.step(vec![Event::Release(Button::Left)]);
        self.step(vec![]);
    }

    pub fn click(&mut self, at: [f32; 2]) {
        self.go(at);
        self.press();
        self.release();
    }

    pub fn right_click(&mut self, at: [f32; 2]) {
        self.go(at);
        self.step(vec![Event::Press(Button::Right, 1)]);
        self.step(vec![Event::Release(Button::Right)]);
        self.step(vec![]);
    }

    /// "Ctrl", "Shift" or both, held until told otherwise.
    pub fn hold(&mut self, keys: &str) {
        self.held = ["Ctrl", "Shift", "Alt"].map(|k| keys.contains(k));
        self.step(vec![]);
    }

    /// Takes hold of something and lets it go elsewhere, in a few moves.
    pub fn drag(&mut self, from: [f32; 2], to: [f32; 2]) {
        self.go(from);
        self.press();
        for i in 1..=8 {
            let part = i as f32 / 8.0;
            self.go(std::array::from_fn(|k| from[k] + (to[k] - from[k]) * part));
        }
        self.release();
    }

    /// Where something is on screen.
    pub fn place(&self, label: &str) -> [f32; 2] {
        self.find(label)
            .unwrap_or_else(|| panic!("there is no {label}"))
            .1
            .middle()
    }

    /// "Ctrl+Z", "G", "Return"
    pub fn key(&mut self, name: &str) {
        let (mut stroke, mut key) = (Stroke::default(), name);
        for (held, on) in [
            ("Ctrl+", &mut stroke.ctrl),
            ("Shift+", &mut stroke.shift),
            ("Alt+", &mut stroke.alt),
        ] {
            if let Some(rest) = key.strip_prefix(held) {
                (key, *on) = (rest, true);
            }
        }
        stroke.key = key.into();
        // a keyboard sends the letter along with its key
        let letter = match key {
            "Space" => Some(" ".to_owned()),
            _ if key.chars().count() > 1 || stroke.ctrl || stroke.alt => None,
            _ if stroke.shift => Some(key.to_owned()),
            _ => Some(key.to_lowercase()),
        };
        let letter = letter.map(Event::Text);
        self.step(std::iter::once(Event::Key(stroke)).chain(letter).collect());
        self.step(vec![]);
    }

    pub fn write(&mut self, text: &str) {
        self.step(vec![Event::Text(text.into())]);
        self.step(vec![]);
    }

    /// What a screen reader finds under this name.
    pub fn find(&self, label: &str) -> Option<(&Node, Rect)> {
        let tree = self.tree.as_ref()?;
        let (_, node) = tree.nodes.iter().find(|(_, n)| n.label() == Some(label))?;
        Some((node, bounds(node)?))
    }

    /// Whether a screen reader finds something with these words in it.
    pub fn says(&self, words: &str) -> bool {
        let mut all = self.tree.iter().flat_map(|t| &t.nodes);
        all.any(|(_, n)| n.label().is_some_and(|l| l.contains(words)))
    }

    /// The card of this node.
    pub fn card(&self, id: &str) -> (&Node, Rect) {
        let mut all = self.tree.iter().flat_map(|t| &t.nodes).map(|n| &n.1);
        let node = all.find(|n| n.author_id() == Some(id)).expect("cards are read aloud");
        (node, bounds(node).expect("it has a place"))
    }

    /// Where an input or an output of a card is, by the order the nodes were made in.
    pub fn plug(&self, card: usize, output: bool, place: u32) -> [f32; 2] {
        let canvas = self.window.canvas();
        let card = &canvas.cards[card];
        let r = self.card(&card.id);
        let ([x, y], zoom) = (card.plug(output, place), r.1.w / card.width);
        [r.1.x + (x - card.at[0]) * zoom, r.1.y + (y - card.at[1]) * zoom]
    }

    /// The head of a card, right of its name.
    pub fn head(&self, card: usize) -> [f32; 2] {
        let canvas = self.window.canvas();
        let card = &canvas.cards[card];
        let r = self.card(&card.id).1;
        [r.x + r.w * 0.9, r.y + 10.0 * r.w / card.width]
    }

    /// Clicks what has this name.
    pub fn click_on(&mut self, label: &str) {
        let Some((_, r)) = self.find(label) else {
            let all = self.tree.iter().flat_map(|t| &t.nodes).filter_map(|n| n.1.label());
            panic!("there is no {label} in {:?}", all.collect::<Vec<_>>());
        };
        // the tree counts in pixels, the mouse in points
        self.click(r.middle().map(|x| x / self.scale));
    }
}

/// Draws what a stage shows and saves it, to look at.
pub struct Camera {
    card: lent::Lent,
    turns: Turns,
    pen: Pen,
    /// When the last picture taken wants to be drawn again.
    pub again: Option<Duration>,
}

impl Camera {
    pub fn new(stage: &Stage) -> Camera {
        Camera::on(card(), stage)
    }

    fn on(card: lent::Lent, stage: &Stage) -> Camera {
        Camera {
            turns: Turns::new(&card).unwrap(),
            pen: Pen::new(&card, stage.letters.clone(), stage.window.desk()).unwrap(),
            card,
            again: None,
        }
    }

    pub fn take(&mut self, stage: &mut Stage) -> Vec<u8> {
        let picture = stage.step(vec![]);
        let canvas = Image::new(&self.card, stage.size.map(|s| (s * stage.scale) as u32), Format::Color).unwrap();
        let mut work = self.turns.begin(Duration::MAX).unwrap().unwrap();
        self.again = self.pen.draw(&mut work, &canvas, &picture).unwrap();
        work.send().unwrap();
        assert_eq!(self.card.mistakes(), 0);
        canvas.read(&mut self.turns).unwrap()
    }

    /// Whether the first view has all its pixels or is on the way to them.
    pub fn view_sharpens(&self) -> bool {
        self.pen.view_sharpens()
    }

    /// Draws a picture once, and gives how long until it wants to be drawn again.
    pub fn once(&mut self, picture: &Picture, size: [f32; 2]) -> Option<Duration> {
        let canvas = Image::new(&self.card, size.map(|s| s as u32), Format::Color).unwrap();
        let mut work = self.turns.begin(Duration::MAX).unwrap().unwrap();
        let again = self.pen.draw(&mut work, &canvas, picture).unwrap();
        work.send().unwrap();
        again
    }

    /// The picture as it is once everything in it is drawn: shapes come over several pictures, and pixels in strips.
    pub fn whole(&mut self, picture: &Picture, size: [f32; 2]) -> Vec<u8> {
        let canvas = Image::new(&self.card, size.map(|s| s as u32), Format::Color).unwrap();
        // While the card makes a program the window asks every 2 ms, which says nothing of whether the picture gets on: a software
        // driver takes long for some. So those don't count, as long as one program or another is still finished.
        let (mut drawn, mut made, mut since) = (0, 0, Instant::now());
        while drawn < 2000 {
            let [now, begun] = self.card.programs();
            if now > made || now == begun {
                (made, since) = (now, Instant::now());
            }
            if now < begun {
                assert!(since.elapsed() < PATIENCE, "its programs never came");
            } else {
                drawn += 1;
            }
            let mut work = self.turns.begin(Duration::MAX).unwrap().unwrap();
            let again = self.pen.draw(&mut work, &canvas, picture).unwrap();
            work.send().unwrap();
            let Some(wait) = again else {
                return canvas.read(&mut self.turns).unwrap();
            };
            std::thread::sleep(wait);
        }
        panic!("it is never whole");
    }

    /// Draws once more and loses the card while it is at that, then goes on with a new one as the program does.
    pub fn lose(&mut self, stage: &Stage, picture: &Picture, size: [f32; 2]) {
        let canvas = Image::new(&self.card, size.map(|s| s as u32), Format::Color).unwrap();
        let mut work = self.turns.begin(Duration::MAX).unwrap().unwrap();
        self.pen.draw(&mut work, &canvas, picture).unwrap();
        work.send().unwrap();
        self.card.lose();
        assert!(self.turns.finish().is_err());
        let checker = self.card.checker();
        *self = Camera::on(lent::new_card(), stage);
        assert_eq!(checker.mistakes(), 0);
    }

    pub fn save(&mut self, stage: &mut Stage, name: &str) {
        let pixels = self.take(stage);
        let Some(folder) = std::env::var_os("ORRASTRA_PICTURES") else {
            return;
        };
        let file = std::fs::File::create(std::path::Path::new(&folder).join(format!("{name}.png"))).unwrap();
        let mut file = png::Encoder::new(
            file,
            (stage.size[0] * stage.scale) as u32,
            (stage.size[1] * stage.scale) as u32,
        );
        file.set_color(png::ColorType::Rgba);
        file.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
}
