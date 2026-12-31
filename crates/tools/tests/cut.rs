// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutter by a hand: what it draws is where the pointer went, all of it is one step, and given up it was never there.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Ask, Camera, Desk, Pointer, State, change, command};
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, V3, Value};
use orrastra_tools::{Drag, End, Hold, Input, Told, tool};

/// Waits until the desk has done all it was asked.
fn done(desk: &Desk) -> Arc<State> {
    let began = Instant::now();
    while desk.behind() {
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", desk.notice());
        std::thread::sleep(Duration::from_millis(1));
    }
    desk.now()
}

/// A hand on the top of the cube, two meters wide, that stands in the middle.
struct Hand {
    drag: Drag,
    asked: Option<Ask>,
    camera: Camera,
}

const ON: V3 = [0.2, 0.1, 1.0];

fn camera() -> Camera {
    Camera {
        target: ON,
        distance: 6.0,
        ..Camera::FIRST
    }
}

fn seen(p: V3) -> Pointer {
    let [x, y, _] = camera().place(p);
    Pointer {
        at: [x, y],
        ..Pointer::default()
    }
}

fn begin(id: &str, node: &Name, object: &Name, number: u64, kept: &Map) -> Hand {
    let on = format!(
        r#"{{"object": "{object}", "kind": "face", "of": [{{"shape": "{node}", "face": "+z"}}], "rest": [0.2, 0.1, 1],
        "at": [0.2, 0.1, 1], "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}}"#
    );
    let on = Anchor::read(&Value::read(&on).unwrap()).unwrap();
    let given = [
        ("on".into(), Value::List([on.write()].into())),
        ("location".into(), ON.into()),
        ("rotation".into(), [0.0; 3].into()),
    ];
    let hold = Hold {
        given: given.into_iter().collect(),
        middle: ON,
        ..Hold::default()
    };
    let camera = camera();
    Hand {
        drag: Drag::new(tool(id).unwrap(), hold, kept, number, &camera, seen(ON)),
        asked: None,
        camera,
    }
}

impl Hand {
    fn does(&mut self, input: Input) -> Told {
        let told = self.drag.take(input, &self.camera);
        assert!(told.refused.is_none(), "{:?}", told.refused);
        self.asked = told.ask.clone().or(self.asked.take());
        told
    }

    /// To a place on the face, or over or under it.
    fn to(&mut self, by: V3) -> Told {
        self.does(Input::Pointer(seen([0, 1, 2].map(|i| ON[i] + by[i]))))
    }

    fn key(&mut self, key: &str) {
        let input = self.drag.key(key).unwrap_or_else(|| panic!("{key} does nothing"));
        self.does(input);
    }

    fn numbers(&self, name: &str) -> Vec<f64> {
        let value = self
            .asked
            .as_ref()
            .unwrap()
            .args
            .0
            .get(name)
            .unwrap_or_else(|| panic!("no {name}"));
        match value.list() {
            Some(all) => all.iter().filter_map(Value::number).collect(),
            None => vec![value.number().unwrap()],
        }
    }

    #[track_caller]
    fn has(&self, name: &str, want: &[f64]) {
        let is = self.numbers(name);
        assert!(
            is.len() == want.len() && is.iter().zip(want).all(|(a, b)| (a - b).abs() < 6e-3),
            "{name}: {is:?}, not {want:?}"
        );
    }
}

#[test]
fn a_cut_is_where_the_hand_drew_it() {
    let (node, object) = ("a".into(), "b".into());
    let hand = |id: &str, kept: &Map| begin(id, &node, &object, 1, kept);
    let centered = |hand: &Hand| hand.asked.as_ref().unwrap().args.0.get("centered").cloned();
    let mut kept = Map::default();
    let mut bx = hand("cut_box", &kept);
    assert!(bx.does(Input::Next).ask.is_none(), "nothing was drawn");
    // no depth: nothing is left of it
    let mut flat = hand("cut_box", &kept);
    flat.to([0.4, -0.3, 0.0]);
    flat.does(Input::Next);
    flat.does(Input::Typed(0, Some(0.0)));
    let told = flat.drag.take(Input::Keep, &flat.camera);
    assert!(told.refused.is_some() && matches!(told.end, Some(End::GivenUp(_))));
    let mut bx = hand("cut_box", &kept);
    bx.to([0.4, -0.3, 0.0]);
    bx.has("size", &[0.4, -0.3]);
    // Shift: as wide as high. Alt: from the middle
    let end = seen([ON[0] + 0.4, ON[1] - 0.3, ON[2]]);
    bx.does(Input::Pointer(Pointer { fine: true, ..end }));
    bx.has("size", &[0.4, -0.4]);
    bx.does(Input::Pointer(Pointer { middle: true, ..end }));
    assert_eq!(centered(&bx), None, "as the command does it by itself");
    bx.does(Input::Pointer(end));
    assert_eq!(centered(&bx), Some(false.into()));
    // let go: the depth goes on from the last one, down into the face
    bx.does(Input::Next);
    bx.to([0.4, -0.3, -0.25]);
    bx.has("depth", &[0.27]);
    // its edge by B, and back to the depth
    bx.key("B");
    bx.to([0.5, -0.3, -0.25]);
    let bevel = bx.numbers("bevel")[0];
    assert!(bevel > 0.02, "{bevel}");
    bx.key("B");
    bx.to([0.5, -0.3, 0.15]);
    bx.has("depth", &[-0.13]);
    assert!((bx.numbers("bevel")[0] - bevel).abs() < 1e-9);
    bx.key("C");
    assert_eq!(
        bx.asked.as_ref().unwrap().args.0.text("mode").map(|m| &**m),
        Some("add")
    );
    // a click keeps it, and the next one begins as deep. Its edge waits for the key
    match bx.does(Input::Next).end {
        Some(End::Kept(all)) => kept = all,
        other => panic!("{other:?}"),
    }
    let mut next = hand("cut_circle", &kept);
    next.to([0.3, 0.0, 0.0]);
    next.has("depth", &[0.13]);
    assert!(next.asked.as_ref().unwrap().args.0.get("bevel").is_none());
    next.key("B");
    assert!((next.numbers("bevel")[0] - bevel).abs() < 1e-9);

    // clicked points; the last click on the first one closes it. Then one taken back, and Enter in place of the last click
    let mut line = hand("cut_line", &kept);
    let points = |hand: &Hand| {
        let text = hand.asked.as_ref().unwrap().args.0.text("points").unwrap().clone();
        let all = Value::read(&text).unwrap();
        all.list()
            .unwrap()
            .iter()
            .map(|p| p.outline_point().unwrap().0)
            .collect::<Vec<_>>()
    };
    let same = |is: &[[f64; 2]], want: &[[f64; 2]]| {
        let near = |(a, b): (&[f64; 2], &[f64; 2])| (a[0] - b[0]).hypot(a[1] - b[1]) < 6e-3;
        assert!(
            is.len() == want.len() && is.iter().zip(want).all(near),
            "{is:?}, not {want:?}"
        );
    };
    line.to([0.5, 0.0, 0.0]);
    assert!(line.does(Input::Next).ask.is_none());
    line.to([0.5, 0.4, 0.0]);
    same(&points(&line), &[[0.0, 0.0], [0.5, 0.0], [0.5, 0.4]]);
    line.does(Input::Next);
    line.to([0.9, 0.9, 0.0]);
    line.does(Input::Next);
    line.does(Input::Back);
    line.to([0.0, 0.4, 0.0]);
    line.does(Input::Next);
    line.to([0.004, 0.004, 0.0]);
    line.does(Input::Next);
    same(&points(&line), &[[0.0, 0.0], [0.5, 0.0], [0.5, 0.4], [0.0, 0.4]]);
    assert!(line.drag.is_last(), "the depth is next");
    let mut line = hand("cut_line", &kept);
    for p in [[0.5, 0.0, 0.0], [0.5, 0.4, 0.0]] {
        line.to(p);
        line.does(Input::Next);
    }
    line.does(Input::Keep);
    assert!(line.does(Input::Keep).end.is_some());

    // in one go: a square drawn with a hand that is not quite straight becomes four sides
    let mut free = hand("cut_lasso", &kept);
    for i in 1..200 {
        let along = f64::from(i % 50) / 50.0 * 0.6;
        let shakes = 0.001 * f64::from(i % 3 - 1);
        let p = match i / 50 {
            0 => [along, shakes],
            1 => [0.6 + shakes, along],
            2 => [0.6 - along, 0.6 + shakes],
            _ => [shakes, 0.6 - along],
        };
        free.to([p[0], p[1], 0.0]);
    }
    free.does(Input::Next);
    let all = points(&free);
    assert!((4..=6).contains(&all.len()), "{all:?}");
}

/// Fifty cuts by the hand are the same scene as fifty commands, each is one step to undo, and one that is given up after ten changes
/// leaves the scene as it was.
#[test]
fn fifty_cuts_by_hand_are_fifty_commands() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    let start = done(&desk);
    let object = start.picked[0].clone();
    let node = start.scene.objects().get(&object).unwrap().node().unwrap().clone();
    let mut asks = vec![];
    for i in 0..50u32 {
        let id = ["cut_box", "cut_circle", "cut_sides", "cut_line"][i as usize % 4];
        let mut hand = begin(id, &node, &object, 100 + u64::from(i), &Map::default());
        let [x, y] = [0.1 + 0.01 * f64::from(i), 0.5 - 0.02 * f64::from(i % 20)];
        let draw = |hand: &mut Hand, p: V3| {
            if let Some(ask) = hand.to(p).ask {
                desk.ask(ask);
            }
        };
        draw(&mut hand, [0.5 * x, 0.2 * y, 0.0]);
        if id == "cut_line" {
            for p in [[x, 0.0, 0.0], [x, y, 0.0]] {
                draw(&mut hand, p);
                hand.does(Input::Next);
            }
            hand.does(Input::Keep);
        } else {
            draw(&mut hand, [x, y, 0.0]);
            hand.does(Input::Next);
        }
        draw(&mut hand, [x, y, -0.1]);
        let told = hand.does(Input::Next);
        told.ask.into_iter().for_each(|ask| desk.ask(ask));
        let last = hand.asked.unwrap();
        let state = done(&desk);
        // the same with the id it got
        let made = state.nodes[0].clone();
        let mut args = last.args.clone();
        args.0.set("new", Value::Text(made));
        asks.push(args);
    }
    let by_hand = done(&desk).scene.write();
    let mut edit = orrastra_core::Edit::new(State::clone(&start));
    for args in &asks {
        change(&mut edit, "draw_cut", args).unwrap();
    }
    assert_eq!(edit.state.scene.write(), by_hand);
    assert_eq!(edit.state.scene.nodes().len(), 51);

    let mut hand = begin("cut_box", &node, &object, 900, &Map::default());
    for i in 1..=10 {
        let told = hand.to([0.05 * f64::from(i), 0.3, 0.0]);
        told.ask.into_iter().for_each(|ask| desk.ask(ask));
    }
    done(&desk);
    match hand.does(Input::GiveUp).end {
        Some(End::GivenUp(number)) => desk.take_back(number),
        other => panic!("{other:?}"),
    }
    assert_eq!(done(&desk).scene.write(), by_hand);
    assert!(command("draw_cut").is_some());
    for _ in 0..50 {
        desk.run("undo", []);
    }
    assert_eq!(done(&desk).scene.write(), start.scene.write());
}
