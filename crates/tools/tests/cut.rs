// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutter by a hand: what it draws is where the pointer went, all of it is one step, and given up it was never there.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Ask, Camera, Desk, Pointer, State, Target, change, command};
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, V3, Value};
use orrastra_tools::{Drag, End, Hold, Input, Landing, Told, as_in_boxcutter, tool};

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

fn hold(node: &Name, object: &Name) -> Hold {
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
    Hold {
        given: given.into_iter().collect(),
        middle: ON,
        ..Hold::default()
    }
}

fn begin(id: &str, node: &Name, object: &Name, number: u64, kept: &Map) -> Hand {
    let hold = hold(node, object);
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

/// A small circle is within the reach of what the press landed on: that is no size 0.
#[test]
fn a_small_circle_keeps_its_size_while_it_snaps() {
    let (node, object) = ("a".into(), "b".into());
    let mut hold = hold(&node, &object);
    (hold.snapping.on, hold.snapping.moves) = (true, true);
    let drag = Drag::new(
        tool("cut_circle").unwrap(),
        hold,
        &Map::default(),
        1,
        &camera(),
        seen(ON),
    );
    let mut circle = Hand {
        drag,
        asked: None,
        camera: camera(),
    };
    let back = Landing {
        at: ON,
        out: None,
        target: Target::Point,
        says: None,
        along: None,
        object: None,
        tip: None,
        beside: None,
    };
    circle.does(Input::Snap(Some(back)));
    // less than one round step: it keeps what was drawn
    circle.to([0.04, 0.0, 0.0]);
    assert!(circle.numbers("size")[0] > 0.02, "{:?}", circle.numbers("size"));
    let back = Landing {
        at: ON,
        out: None,
        target: Target::Point,
        says: None,
        along: None,
        object: None,
        tip: None,
        beside: None,
    };
    circle.does(Input::Snap(Some(back)));
    assert!(circle.numbers("size")[0] > 0.02, "{:?}", circle.numbers("size"));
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
    // up to a face, which the next one doesn't know
    let mut up = hand("cut_box", &kept);
    up.to([0.3, -0.3, 0.0]);
    up.does(Input::Next);
    up.does(Input::Set("until".into(), "face".into()));
    match up.does(Input::Next).end {
        Some(End::Kept(all)) => assert_eq!(all.get("until"), None),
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
        all.outline().unwrap()[0].iter().map(|p| p.at).collect::<Vec<_>>()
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

    // arcs go on smoothly from the side before, also the one that closes it: a slot of three clicks and the first point
    let mut slot = hand("cut_line", &kept);
    let bends = |hand: &Hand| {
        let text = hand.asked.as_ref().unwrap().args.0.text("points").unwrap().clone();
        let all = Value::read(&text).unwrap();
        all.outline().unwrap()[0].iter().map(|p| p.bend).collect::<Vec<_>>()
    };
    slot.to([0.5, 0.0, 0.0]);
    slot.does(Input::Next);
    slot.key("A");
    slot.to([0.5, 0.2, 0.0]);
    assert!(slot.drag.guides().len() > 10, "the arc is seen while it is drawn");
    slot.does(Input::Next);
    slot.key("A");
    slot.to([0.0, 0.2, 0.0]);
    slot.does(Input::Next);
    slot.key("A");
    slot.to([0.0, 0.0, 0.0]);
    slot.does(Input::Next);
    same(&points(&slot), &[[0.0, 0.0], [0.5, 0.0], [0.5, 0.2], [0.0, 0.2]]);
    let found = bends(&slot);
    let near = found
        .iter()
        .zip([0.0, 1.0, 0.0, 1.0])
        .all(|(a, b)| (a - b).abs() < 0.03);
    assert!(near, "{found:?}");

    // a line has two ends, and begins as thin as a panel line; its own first point makes it go round
    let mut path = hand("cut_path", &Map::default());
    path.to([0.5, 0.0, 0.0]);
    same(&points(&path), &[[0.0, 0.0], [0.5, 0.0]]);
    path.has("band", &[0.004]);
    path.does(Input::Next);
    path.key("L");
    path.to([0.5, 0.4, 0.0]);
    path.does(Input::Next);
    let mut round = path.drag.clone();
    assert!(
        path.does(Input::Next).end.is_some(),
        "it is as deep as it says, not as the hand goes on"
    );
    same(&points(&path), &[[0.0, 0.0], [0.5, 0.0], [0.5, 0.4]]);
    path.has("depth", &[0.002]);
    assert_eq!(
        path.asked.as_ref().unwrap().args.0.text("profile").map(|p| &**p),
        Some("v")
    );
    round.take(Input::Pointer(seen([ON[0], ON[1], ON[2]])), &camera());
    let told = round.take(Input::Next, &camera());
    let asked = told.ask.expect("it goes round").args.0.text("points").unwrap().clone();
    let all = Value::read(&asked).unwrap().outline().unwrap();
    assert!(all[0].len() == 4 && all[0][0].at == all[0][3].at, "{asked}");
    // a slot has two clicks, and is as wide and as deep as the last one
    let mut slot = hand("cut_slot", &Map::default());
    slot.to([0.4, 0.0, 0.0]);
    assert!(slot.does(Input::Next).end.is_some());
    same(&points(&slot), &[[0.0, 0.0], [0.4, 0.0]]);
    slot.has("band", &[0.01]);
    slot.has("depth", &[0.01]);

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

/// A line across the part cuts off all on one side of it, and a cutter used before is placed again with one press, as it was.
#[test]
fn a_side_is_cut_off_and_a_cutter_is_placed_again() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    let start = done(&desk);
    let object = start.picked[0].clone();
    let node = start.scene.objects().get(&object).unwrap().node().unwrap().clone();
    let begin = |id: &str, kept: &Map, given: &[(&str, Value)]| {
        let mut hand = begin(id, &node, &object, 1, kept);
        let mut hold = hold(&node, &object);
        (hold.wide, hold.deep) = (3.0, 3.0);
        given
            .iter()
            .for_each(|(name, value)| hold.given.set(name, value.clone()));
        hand.drag = Drag::new(tool(id).unwrap(), hold, kept, 1, &hand.camera, seen(ON));
        hand
    };
    let works = |hand: &Hand| {
        let mut edit = orrastra_core::Edit::new(State::clone(&start));
        let args = command("draw_cut").unwrap().ready(&hand.asked.as_ref().unwrap().args);
        change(&mut edit, "draw_cut", &args).unwrap();
        let made = edit.state.nodes[0].clone();
        edit.state.scene.nodes().get(&made).unwrap().clone()
    };
    // toward +y, so all on its left is what lies at -x: the box there goes far past the part
    let mut side = begin("cut_side", &Map::default(), &[]);
    side.to([0.0, 0.3, 0.0]);
    let node_of = works(&side);
    let middle = |node: &orrastra_scene::Node| node.setting("center").unwrap().numbers::<3>().unwrap()[0];
    assert!(middle(&node_of) < -2.0, "{node_of:?}");
    assert_eq!(node_of.setting("until").unwrap().text(), Some("through"));
    side.key("E");
    assert!(middle(&works(&side)) > 2.0, "E turns it round");
    assert!(side.drag.key("I").is_none(), "a band of it makes no sense");
    // let go, and it can still be turned round; the next click keeps it
    assert!(side.does(Input::Next).end.is_none());
    side.key("E");
    assert!(side.does(Input::Next).end.is_some(), "it has no depth to set");

    // what was drawn once comes back whole, and one press is all it takes
    let mut first = begin("cut_line", &Map::default(), &[]);
    for p in [[0.4, 0.0, 0.0], [0.4, 0.2, 0.0]] {
        first.to(p);
        first.does(Input::Next);
    }
    first.does(Input::Keep);
    first.does(Input::Typed(0, Some(0.07)));
    for key in ["C", "C", "C", "S", "I"] {
        first.key(key);
    }
    first.does(Input::Typed(0, Some(0.03)));
    let first = first.asked.unwrap().args.0;
    assert_eq!(first.get("mode"), None, "S puts slice back to the usual");
    let cutter = orrastra_core::cutter_of(&first, 1.0);
    let band = [("band", 0.03.into()), ("depth", 0.07.into())];
    let mut again = begin("cut_again", &cutter, &band);
    again.asked = again.drag.first();
    let node = works(&again);
    has_all(&node, &[("depth", 0.07), ("band", 0.03)]);
    assert_eq!(node.setting("shape").unwrap().text(), Some("drawn"));
    let points = Value::read(node.setting("points").unwrap().text().unwrap()).unwrap();
    assert_eq!(points.list().unwrap().len(), 3);
    assert!(!again.drag.guides().is_empty(), "it shows what it cuts");
    assert!(again.does(Input::Next).end.is_some());
}

#[track_caller]
fn has_all(node: &orrastra_scene::Node, want: &[(&str, f64)]) {
    for (name, want) in want {
        let is = node.setting(name).unwrap().number().unwrap();
        assert!((is - want).abs() < 1e-9, "{name} is {is}, not {want}");
    }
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
    assert_eq!(done(&desk).scene.nodes().len(), 52);
    // off the part it cuts nothing, and what it cut before doesn't stay either
    let mut off = Ask {
        drag: Some(900),
        ..hand.asked.clone().unwrap()
    };
    off.args.0.set("location", [40.0, 0.0, 0.0].into());
    off.args.0.take("on"); // begun beside it
    desk.ask(off);
    assert_eq!(done(&desk).scene.nodes().len(), 51);
    assert!(desk.notice().is_some_and(|n| n.note), "it says so once");
    desk.ask(hand.asked.clone().unwrap());
    assert_eq!(done(&desk).scene.nodes().len(), 52);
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

/// Two things on one key, or a key that does nothing, is found by nobody until they cut.
#[test]
fn every_key_does_one_thing() {
    for id in [
        "cut_box",
        "cut_circle",
        "cut_sides",
        "cut_line",
        "cut_lasso",
        "cut_side",
        "cut_path",
        "cut_slot",
        "cut_again",
        "cut_hole",
        "cut_screw",
        "cut_rivet",
        "cut_kit",
        "cut_vent",
        "cut_panel",
        "cut_handle",
    ] {
        let ours = tool(id).unwrap();
        for tool in [ours.clone(), as_in_boxcutter(&ours).into()] {
            let (hold, camera) = (hold(&"n".into(), &"o".into()), camera());
            let drag = Drag::new(tool, hold, &Map::default(), 1, &camera, seen(ON));
            let mut keys = drag.keys();
            let all = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all, "{id}: {keys:?}");
        }
    }
}

#[test]
fn a_screw_is_one_click_and_the_wheel_changes_its_size() {
    let mut screw = begin("cut_screw", &"n".into(), &"o".into(), 1, &Map::default());
    assert!(screw.drag.is_last());
    let asked = |hand: &Hand, name: &str| {
        let args = &hand.asked.as_ref().unwrap().args.0;
        args.get(name).and_then(Value::text).unwrap_or_default().to_owned()
    };
    screw.does(Input::Wheel(1.0));
    assert_eq!([asked(&screw, "what"), asked(&screw, "size")], ["screw", "M8"]);
    screw.does(Input::Wheel(-100.0));
    assert_eq!(asked(&screw, "size"), "M1.6");
    screw.key("H");
    assert_eq!(asked(&screw, "head"), "hex");
    let told = screw.does(Input::Next);
    let Some(End::Kept(kept)) = told.end else {
        panic!("one click is all")
    };
    // the next one is like it, and a hole is not
    assert_eq!(kept.text("size").map(|s| &**s), Some("M1.6"));
    assert_ne!(
        tool("cut_screw").unwrap().kept_as(),
        tool("cut_hole").unwrap().kept_as()
    );
}

#[test]
fn a_kit_piece_grows_by_the_wheel_and_the_next_one_is_as_large() {
    let mut piece = begin("cut_kit", &"n".into(), &"o".into(), 1, &Map::default());
    assert!(piece.drag.is_last());
    piece.does(Input::Wheel(2.0));
    piece.key("F");
    let Some(End::Kept(kept)) = piece.does(Input::Next).end else {
        panic!("one click is all")
    };
    let asked = &piece.asked.as_ref().unwrap().args.0;
    assert_eq!(asked.get("scale").and_then(Value::number), Some(1.21));
    assert_eq!(asked.get("mirror"), Some(&true.into()));
    assert_eq!(kept.get("scale").and_then(Value::number), Some(1.21));
    assert_eq!(kept.get("mirror"), None, "that would come as a surprise");
}
