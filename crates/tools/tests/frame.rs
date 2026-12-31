// SPDX-License-Identifier: GPL-3.0-or-later
//! A tool that is only a command and its numbers has everything a tool has.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Ask, Camera, Command, Desk, Pointer, Run, State, Unseen, Where, command};
use orrastra_scene::{Kind, Map, Range, STILL, Setting, V3, Value};
use orrastra_tools::{Drag, End, Follows, Held, Hold, Input, Let, Number, Of, Ring, Strip, Told, Tool, Turned};

fn setting(id: &str, kind: Kind, default: Value) -> Setting {
    let (id, none) = (id.into(), "".into());
    Setting {
        name: Clone::clone(&id),
        id,
        help: Clone::clone(&none),
        unit: none,
        kind,
        default,
    }
}

fn range(min: f64, max: f64, step: f64) -> Range {
    Range {
        min,
        max,
        usual: None,
        step,
        decimals: 3,
        whole: step == 1.0,
    }
}

/// A made-up command: a block put on a face, as wide as the hand says, then as high, and so many of them.
fn put_block() -> Arc<Tool> {
    let command = Command {
        id: "put_block",
        name: "Put Block",
        help: "",
        words: "",
        keys: &[],
        menu: None,
        icon: None,
        at: Where::View,
        inputs: vec![
            setting("node", Kind::Text, "".into()),
            setting("size", Kind::Numbers(range(0.0, 3.0, 0.01)), [0.0, 0.0].into()),
            setting("high", Kind::Number(range(-1.0, 1.0, 0.01)), 0.0.into()),
            setting("many", Kind::Number(range(1.0, 9.0, 1.0)), Value::Int(1)),
            setting(
                "ends",
                Kind::Choice(vec!["round".into(), "flat".into()]),
                "round".into(),
            ),
            setting("both", Kind::Switch, false.into()),
        ],
        long: false,
        unseen: Unseen::Left,
        refuses: |_| None,
        run: Run::Change(|_, _| Ok(())),
    };
    let number = |input, follows, from| Number { input, follows, from };
    Arc::new(Tool {
        command: Box::leak(Box::new(command)),
        numbers: vec![
            number("size", Follows::Across, 0.0),
            number("high", Follows::Out, 0.0),
            number("many", Follows::Wheel, 1.0),
        ],
        keys: vec![("C", "ends"), ("M", "both")],
        keeps: vec!["ends"],
    })
}

const MIDDLE: V3 = [0.2, 0.1, 0.5];

fn hold(middle: V3) -> Hold {
    Hold {
        given: [("node".into(), "plate".into())].into_iter().collect(),
        middle,
        axes: STILL,
    }
}

fn at(at: [f64; 2]) -> Pointer {
    Pointer {
        at,
        ..Pointer::default()
    }
}

/// Where a place is seen.
fn seen(camera: &Camera, p: V3) -> Pointer {
    let [x, y, _] = camera.place(p);
    at([x, y])
}

fn begin(kept: &Map, camera: &Camera) -> Drag {
    Drag::new(put_block(), hold(MIDDLE), kept, 7, camera, seen(camera, MIDDLE))
}

fn given(told: &Told) -> &Map {
    &told.ask.as_ref().expect("a command").args.0
}

#[track_caller]
fn near(value: Option<&Value>, want: &[f64]) {
    let value = value.expect("it is given");
    let all: Vec<f64> = match value.list() {
        Some(all) => all.iter().filter_map(Value::number).collect(),
        None => value.number().into_iter().collect(),
    };
    let same = all.len() == want.len() && all.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-3);
    assert!(same, "{all:?}, not {want:?}");
}

#[test]
fn the_hand_the_wheel_and_the_keys_give_a_command_its_numbers() {
    let camera = Camera::FIRST;
    let mut drag = begin(&Map::default(), &camera);
    // the corner stays under the hand
    let corner = [MIDDLE[0] + 0.6, MIDDLE[1] + 0.4, MIDDLE[2]];
    let told = drag.take(Input::Pointer(seen(&camera, corner)), &camera);
    near(given(&told).get("size"), &[0.6, 0.4]);
    assert_eq!(given(&told).get("node"), Some(&"plate".into()));
    assert_eq!(told.ask.as_ref().unwrap().drag, Some(7));
    assert!(
        drag.take(Input::Pointer(seen(&camera, corner)), &camera).ask.is_none(),
        "nothing is new"
    );
    // looking from elsewhere on the way changes nothing
    let mut other = camera;
    (other.turn, other.distance) = (0.3, 4.0);
    assert!(drag.take(Input::Pointer(seen(&other, corner)), &other).ask.is_none());
    // one axis alone, by round steps, then free again
    let told = drag.take(Input::Axis(0), &other);
    assert!(told.refused.is_none());
    let far = [corner[0] + 0.33, corner[1] + 0.5, corner[2]];
    let steps = Pointer {
        steps: true,
        ..seen(&other, far)
    };
    near(
        given(&drag.take(Input::Pointer(steps), &other)).get("size"),
        &[0.9, 0.4],
    );
    drag.take(Input::Axis(0), &other);

    // the click goes on to the height, which starts at nothing
    assert!(drag.take(Input::Next, &other).end.is_none());
    let numbers = drag.numbers(0);
    let high = |by: f64| [MIDDLE[0], MIDDLE[1], MIDDLE[2] + by];
    let told = drag.take(Input::Pointer(at([0.0, 0.9])), &other);
    let up = given(&told).get("high").and_then(Value::number).unwrap();
    assert!(up > 0.0 && up <= 1.0, "{up}");
    assert_eq!(drag.numbers(0), numbers, "the first stays as it was");
    // typed is exact, whatever the hand does, and what can't be is said
    assert_eq!(drag.slots()[0], (1, 0));
    near(
        given(&drag.take(Input::Typed(0, Some(0.123)), &other)).get("high"),
        &[0.123],
    );
    drag.take(Input::Pointer(seen(&other, high(0.7))), &other);
    assert_eq!(drag.numbers(1), [0.123]);
    let why = drag.take(Input::Typed(0, Some(4.0)), &other).refused.unwrap();
    assert!(why.contains("at most 1"), "{why}");
    // the wheel counts whole ones and stops at the end, a key goes through the choices
    let told = drag.take(Input::Wheel(20.0), &other);
    assert_eq!(given(&told).get("many"), Some(&Value::Int(9)));
    let flat = drag.key("C").unwrap();
    assert_eq!(given(&drag.take(flat, &other)).get("ends"), Some(&"flat".into()));
    let strip = drag.strip();
    let shown: Vec<_> = strip
        .controls
        .iter()
        .map(|c| (&*c.setting.id, c.key, c.moves, c.typed))
        .collect();
    let all = [
        ("size", None, false, false),
        ("high", None, true, true),
        ("many", None, false, false),
        ("ends", Some("C"), false, false),
        ("both", Some("M"), false, false),
    ];
    assert_eq!(shown, all);
    // a control of the strip goes the same way
    let Ok(Turned::Tool(input)) = strip.set("both", true.into(), None) else {
        panic!("it is of a tool")
    };
    assert_eq!(given(&drag.take(input, &other)).get("both"), Some(&true.into()));

    // the last click done keeps it, and only what may be remembered is
    let told = drag.take(Input::Next, &other);
    let Some(End::Kept(kept)) = told.end else {
        panic!("it is over")
    };
    assert_eq!(kept.iter().map(|(name, _)| &**name).collect::<Vec<_>>(), ["ends"]);
    assert!(drag.take(Input::Wheel(1.0), &other).ask.is_none(), "it is over");
    let mut again = begin(&kept, &camera);
    let told = again.take(Input::Pointer(at([0.3, 0.3])), &camera);
    assert_eq!(given(&told).get("ends"), Some(&"flat".into()));
    assert_eq!(given(&told).get("both"), None);
}

#[test]
fn a_click_can_be_taken_back_and_a_tool_given_up() {
    let camera = Camera::FIRST;
    let mut drag = begin(&Map::default(), &camera);
    drag.take(Input::Pointer(at([0.2, 0.2])), &camera);
    drag.take(Input::Next, &camera);
    drag.take(Input::Pointer(at([0.2, 0.5])), &camera);
    assert_ne!(drag.numbers(1), [0.0]);
    let size = drag.numbers(0);
    let told = drag.take(Input::Back, &camera);
    assert_eq!((told.end, drag.numbers(1)), (None, vec![0.0]));
    assert_eq!(drag.numbers(0), size, "nothing jumps");
    assert_eq!(drag.take(Input::Back, &camera).end, Some(End::GivenUp(7)));
    // the arrows alone are enough
    let mut drag = begin(&Map::default(), &camera);
    drag.take(Input::Nudge([1.0, 0.0]), &camera);
    let one = drag.numbers(0)[0];
    drag.take(Input::Nudge([1.0, 0.0]), &camera);
    assert!(one > 0.0 && (drag.numbers(0)[0] - 2.0 * one).abs() < 1e-9);
}

/// Waits until the desk has done what it was asked.
fn until(desk: &Desk, what: impl Fn(&State) -> bool) -> Arc<State> {
    let began = Instant::now();
    loop {
        let now = desk.now();
        if what(&now) {
            return now;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "it never came: {:?}",
            desk.notice()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn one_use_is_one_step_and_the_same_strip_goes_on_after_it() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    until(&desk, |s| s.picked.len() == 1);
    let camera = Camera::FIRST;
    let scale = Arc::new(Tool {
        command: command("set_units").unwrap(),
        numbers: vec![Number {
            input: "unit_scale",
            follows: Follows::Away,
            from: 1.0,
        }],
        keys: vec![],
        keeps: vec![],
    });
    let before = desk.now().scene.write();
    let use_it = |number: u64, end: Input| {
        let hold = Hold {
            given: Map::default(),
            ..hold([0.0; 3])
        };
        let mut drag = Drag::new(scale.clone(), hold, &Map::default(), number, &camera, at([0.1, 0.0]));
        for i in 2..20 {
            let told = drag.take(Input::Pointer(at([0.1 * f64::from(i), 0.0])), &camera);
            desk.ask(told.ask.unwrap());
        }
        let told = drag.take(end, &camera);
        assert!(told.ask.is_none(), "it was given already");
        told.end.unwrap()
    };
    let End::GivenUp(number) = use_it(1, Input::GiveUp) else {
        panic!("it was given up")
    };
    until(&desk, |s| s.scene.write() != before);
    desk.take_back(number);
    until(&desk, |s| s.scene.write() == before);
    let done = desk.history().done.len();

    use_it(2, Input::Keep);
    let now = until(&desk, |s| s.last.as_ref().is_some_and(|l| l.command.id == "set_units"));
    assert_eq!(desk.history().done.len(), done + 1, "one step");
    let strip = Strip::of_last(&now).unwrap();
    assert!(strip.is_current(&now) && matches!(strip.of, Of::Last(_)));
    let Ok(Turned::Ask(Ask { id, args, .. })) = strip.set("unit_scale", 2.5.into(), None) else {
        panic!("a command")
    };
    let mut args = args.0;
    desk.run("adjust_last", [("inputs", args.take("inputs").unwrap())]);
    assert_eq!(&*id, "adjust_last");
    let there = |s: &State| s.scene.write().contains("2.5");
    let now = until(&desk, there);
    assert_eq!(desk.history().done.len(), done + 1, "still one step");
    assert!(!strip.is_current(&now), "it is of what was there before");

    // a finished step, by its node
    let node = now.scene.nodes().iter().next().unwrap().0.clone();
    let strip = Strip::of_step(&now, &node).unwrap();
    let size = strip
        .controls
        .iter()
        .find(|c| *c.setting.id == *"size")
        .expect("a cube has a size");
    let Value::List(all) = &size.value else {
        panic!("three numbers")
    };
    let more = Value::List(all.iter().map(|x| (x.number().unwrap() * 3.0).into()).collect());
    let Ok(Turned::Ask(ask)) = strip.set("size", more.clone(), Some(9)) else {
        panic!("a command")
    };
    desk.ask(ask);
    until(&desk, |s| {
        s.scene.nodes().get(&node).unwrap().setting("size") == Some(&more)
    });
    assert!(strip.set("no such", 1.0.into(), None).is_err());
    desk.close();
}

#[test]
fn a_tapped_key_switches_and_a_held_one_lends() {
    assert_eq!(Held::down(1.0).let_go(1.2), Let::Tapped);
    assert_eq!(Held::down(1.0).let_go(1.4), Let::Lent);
    let mut quick = Held::down(1.0);
    quick.used();
    assert_eq!(quick.let_go(1.1), Let::Lent);
}

#[test]
fn the_places_of_the_ring_stay() {
    let mut ring = Ring::default();
    (ring.places[0], ring.places[2], ring.places[7]) = (Some("cut"), Some("bevel"), Some("mirror"));
    for command in ["bevel", "cut", "bevel"] {
        ring.used(command);
    }
    assert_eq!(ring.last, ["bevel", "cut"]);
    let toward = |to| ring.toward(to, 20.0);
    assert_eq!(toward([5.0, 40.0]), Some(0));
    assert_eq!(toward([40.0, -5.0]), Some(2));
    assert_eq!(toward([-30.0, 30.0]), Some(7));
    assert_eq!((toward([3.0, 3.0]), toward([0.0, -40.0])), (None, None));
}
