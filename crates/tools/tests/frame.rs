// SPDX-License-Identifier: GPL-3.0-or-later
//! A tool that is only a command and its numbers has everything a tool has.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Ask, Camera, Command, Desk, Pointer, Run, State, Unseen, Where, command};
use orrastra_scene::{Kind, Map, Range, Setting, V3, Value, turned};
use orrastra_tools::{
    Drag, End, Follows, Held, Hold, Input, Let, Lock, Number, Of, Ring, Strip, Told, Tool, Turned, tool,
};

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
    let number = |input, follows, from| Number {
        input,
        follows,
        from,
        key: None,
    };
    Arc::new(Tool {
        id: "put_block",
        always: vec![],
        command: Box::leak(Box::new(command)),
        numbers: vec![
            number("size", Follows::Across, 0.0),
            number("high", Follows::Out, 0.0),
            number("many", Follows::Wheel, 1.0),
        ],
        keys: vec![("C", "ends", &["flat", "round"]), ("M", "both", &[])],
        keeps: vec!["ends"],
        leaves: false,
        first: vec![],
    })
}

const MIDDLE: V3 = [0.2, 0.1, 0.5];

fn hold(middle: V3) -> Hold {
    Hold {
        given: [("node".into(), "plate".into())].into_iter().collect(),
        middle,
        ..Hold::default()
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
    let told = drag.take(Input::Lock(Lock::Axis(0)), &other);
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
    drag.take(Input::Lock(Lock::Axis(0)), &other);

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
    // the wheel counts whole notches, however they come, and stops at the end; a key goes through the choices
    let before = drag.numbers(2)[0];
    for by in [0.5, 0.25, 0.25, 2.0] {
        drag.take(Input::Wheel(by), &other);
    }
    assert_eq!(drag.numbers(2)[0], before + 3.0);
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
    drag.take(Input::Nudge([1.0, 0.0], false), &camera);
    let one = drag.numbers(0)[0];
    drag.take(Input::Nudge([1.0, 0.0], false), &camera);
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
        id: "set_units",
        always: vec![],
        command: command("set_units").unwrap(),
        numbers: vec![Number {
            input: "unit_scale",
            follows: Follows::Away,
            from: 1.0,
            key: None,
        }],
        keys: vec![],
        keeps: vec![],
        leaves: false,
        first: vec![],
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
    until(&desk, |_| !desk.behind()); // the moves before the last one say other numbers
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
    // the number itself: on its way a drag comes by others that begin with 2.5
    let scale = |s: &State| {
        let settings = s.scene.top("settings").and_then(Value::map)?;
        settings.get("unit_scale").and_then(Value::number)
    };
    let there = |s: &State| scale(s) == Some(2.5);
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

/// Of an object that is turned a quarter: its own X is the world's Y.
fn of_object(id: &str, middle: V3, from: [f64; 2]) -> Drag {
    let hold = Hold {
        given: Map::default(),
        axes: turned([0.0, 0.0, 90.0]),
        ..hold(middle)
    };
    let tool = tool(id).expect("it is a tool");
    Drag::new(tool, hold, &Map::default(), 1, &Camera::FIRST, at(from))
}

fn far(a: &[f64], b: &[f64]) -> f64 {
    let all = a.iter().zip(b).map(|(a, b)| (a - b).powi(2));
    all.sum::<f64>().sqrt()
}

#[test]
fn what_is_dragged_stays_under_the_pointer() {
    let camera = Camera::FIRST;
    let middle = [1.0, 2.0, 0.5];
    let [x, y, _] = camera.place(middle);
    let end = [x + 0.3, y - 0.2];
    let free = of_object("move", middle, [x, y]);
    let mut plane = free.clone();
    plane.take(Input::Lock(Lock::Plane(2)), &camera);
    for (mut drag, flat) in [(free, false), (plane, true)] {
        drag.take(Input::Pointer(at(end)), &camera);
        let by = drag.numbers(0);
        let now = camera.place(std::array::from_fn(|i| middle[i] + by[i]));
        assert!(
            (now[0] - end[0]).abs() < 2e-4 && (now[1] - end[1]).abs() < 2e-4,
            "{by:?}"
        );
        assert_eq!(by[2] == 0.0, flat);
        // the view turns: it stays where it is, and goes on from there under the hand
        let mut other = camera;
        other.target[0] += 0.4;
        drag.take(Input::Here(at(end)), &other);
        assert!(far(&drag.numbers(0), &by) < 1e-3);
        drag.take(Input::Pointer(at([end[0] + 0.1, end[1]])), &other);
        let on = drag.numbers(0);
        let was = other.place(std::array::from_fn(|i| middle[i] + by[i]));
        let now = other.place(std::array::from_fn(|i| middle[i] + on[i]));
        assert!((now[0] - was[0] - 0.1).abs() < 1e-3 && (now[1] - was[1]).abs() < 1e-3);
    }
}

/// From above, a way that points to the person isn't seen: the hand's way up goes along it.
#[test]
fn what_is_seen_from_its_end_goes_up_with_the_hand() {
    let camera = Camera {
        tilt: 90f64.to_radians(),
        ..Camera::FIRST
    };
    let mut drag = of_object("move", camera.target, [0.0, 0.0]);
    drag.take(Input::Lock(Lock::Axis(2)), &camera);
    drag.take(Input::Pointer(at([0.3, 0.2])), &camera);
    let by = drag.numbers(0)[2];
    let across = camera.moved(camera.target, [0.0, 0.0], [0.0, 0.2]);
    assert!(
        (by - far(&across, &[0.0; 3])).abs() < 1e-2 * by && by > 0.1,
        "{by} {across:?}"
    );
}

/// The keys of a drag: axes, steps, typed numbers, and a hand that goes on finer.
#[test]
fn move_rotate_and_scale_go_where_keys_and_numbers_say() {
    let camera = Camera::FIRST;
    let middle = [0.0, 0.0, 0.5];
    let [x, y, _] = camera.place(middle);
    let to = |by: f64| Input::Pointer(at([x + by, y]));
    let lock = |axis| Input::Lock(Lock::Axis(axis));
    let mut drag = of_object("move", middle, [x, y]);
    drag.take(lock(0), &camera);
    drag.take(to(0.3), &camera);
    let along = drag.numbers(0);
    assert!(along[0] != 0.0 && along[1..] == [0.0, 0.0], "{along:?}");
    // the same key again: the object's own X, which is the world's Y here
    let told = drag.take(lock(0), &camera);
    assert_eq!(given(&told).get("orientation"), Some(&"LOCAL".into()));
    assert_eq!(drag.lock(), (Lock::Axis(0), true));
    drag.take(lock(0), &camera);
    assert_eq!(drag.lock().0, Lock::Free);
    // finer from here on, with no jump
    drag.take(to(0.4), &camera);
    let was = drag.numbers(0);
    let fine = |by: f64| {
        Input::Pointer(Pointer {
            at: [x + by, y],
            fine: true,
            ..Pointer::default()
        })
    };
    drag.take(fine(0.4), &camera);
    assert!(far(&was, &drag.numbers(0)) < 1e-3);
    drag.take(fine(0.5), &camera);
    let tenth = far(&was, &drag.numbers(0));
    assert!((tenth / (far(&was, &[0.0; 3]) / 4.0) - 0.1).abs() < 0.01, "{tenth}");
    // what is typed wins over the pointer
    drag.take(lock(1), &camera);
    drag.take(Input::Typed(0, Some(-1.25)), &camera);
    assert_eq!(drag.numbers(0), [0.0, -1.25, 0.0]);

    let mut turn = of_object("rotate", middle, [x + 0.2, y]);
    turn.take(lock(2), &camera);
    // twice around, in steps of 5 degrees
    for i in 0..=80 {
        let (sin, cos) = (f64::from(i) * 9.1).to_radians().sin_cos();
        let steps = Pointer {
            at: [x + 0.2 * cos, y + 0.2 * sin],
            steps: true,
            ..Pointer::default()
        };
        turn.take(Input::Pointer(steps), &camera);
    }
    assert_eq!(turn.numbers(0), [0.0, 0.0, 730.0]);

    let mut size = of_object("scale", middle, [x + 0.2, y]);
    size.take(to(0.4), &camera);
    assert!(size.numbers(0).iter().all(|n| (n - 2.0).abs() < 1e-3));
    size.take(Input::Typed(0, Some(3.0)), &camera);
    assert_eq!(size.numbers(0), [3.0; 3]);
    // with one side left out, one number is for the two others
    for out in 0..3 {
        let mut size = of_object("scale", middle, [x + 0.2, y]);
        size.take(Input::Lock(Lock::Plane(out)), &camera);
        size.take(Input::Typed(0, Some(2.0)), &camera);
        let want: Vec<f64> = (0..3).map(|i| if i == out { 1.0 } else { 2.0 }).collect();
        assert_eq!(size.numbers(0), want);
    }
}

/// It happened: a typed angle was for an axis of the object that lay across the view.
#[test]
fn a_typed_turn_goes_about_the_own_axis_that_points_to_the_person() {
    let camera = Camera::FIRST;
    let [_, _, back] = camera.axes();
    for pose in [[90.0, 0.0, 0.0], [0.0, 90.0, 0.0], [70.0, 30.0, 10.0], [0.0, 0.0, 0.0]] {
        let axes = turned(pose);
        let hold = Hold {
            axes,
            local: true,
            ..hold([0.0, 0.0, 0.5])
        };
        let mut drag = Drag::new(
            tool("rotate").unwrap(),
            hold,
            &Map::default(),
            1,
            &camera,
            at([0.2, 0.0]),
        );
        let by_hand = |drag: &mut Drag, x: f64| {
            drag.take(Input::Pointer(at([0.2, x])), &camera);
            drag.numbers(0).iter().position(|n| *n != 0.0).unwrap()
        };
        let world = by_hand(&mut drag, 0.1);
        drag.take(Input::Typed(0, Some(30.0)), &camera);
        let typed = drag.numbers(0);
        let much = [0, 1, 2].map(|i| (0..3).map(|r| axes[r][i] * back[r]).sum::<f64>().abs());
        let most = much.iter().copied().fold(0.0, f64::max);
        for i in 0..3 {
            assert_eq!(typed[i], if much[i] == most { 30.0 } else { 0.0 }, "{pose:?}");
        }
        // the number is taken away again: the world's axis, as before
        drag.take(Input::Typed(0, None), &camera);
        assert_eq!(by_hand(&mut drag, 0.2), world);
    }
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

/// Pulled out of a ball or a cone where it looks at the person, each pixel of the hand made meters.
#[test]
fn a_face_goes_no_more_than_twice_as_far_as_the_hand() {
    let camera = Camera::FIRST;
    let [right, up, back] = camera.axes();
    let hand = 0.2 * camera.half_at(MIDDLE);
    let mut last = None;
    for degrees in (0..=90).step_by(3) {
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let out: V3 = std::array::from_fn(|i| back[i] * cos + up[i] * sin);
        let aside: V3 = std::array::from_fn(|i| up[i] * cos - back[i] * sin);
        let hold = Hold {
            axes: orrastra_scene::flipped(&[right, aside, out]),
            local: true,
            ..hold(MIDDLE)
        };
        let from = seen(&camera, MIDDLE);
        let mut drag = Drag::new(tool("pull_face").unwrap(), hold, &Map::default(), 7, &camera, from);
        let to = [from.at[0], from.at[1] + 0.2];
        let told = drag.take(Input::Pointer(at(to)), &camera);
        let went = given(&told).get("distance").and_then(Value::number).unwrap();
        assert!(went > 0.5 * hand && went < 2.05 * hand, "{degrees}: {went} for {hand}");
        let jump = last.replace(went).map_or(0.0, |last: f64| (went - last).abs());
        assert!(jump < 0.25 * hand, "{degrees}: from {last:?} by {jump}");
        if degrees >= 45 {
            let now = seen(&camera, std::array::from_fn(|i| MIDDLE[i] + out[i] * went)).at;
            assert!((now[1] - to[1]).abs() < 2e-3, "{degrees}: it isn't under the hand");
        }
    }
}

/// From above, up pulled the top of a box out, and after the least turn of the view it pushed it in.
#[test]
fn a_face_seen_nearly_from_the_front_keeps_its_way() {
    let camera = Camera::FIRST;
    let [right, up, back] = camera.axes();
    let hand = 0.2 * camera.half_at(MIDDLE);
    for (tilt, toward) in [(0, 0), (4, 90), (8, 180), (12, 270), (15, 0), (15, 270)] {
        let (sin, cos) = f64::from(tilt).to_radians().sin_cos();
        let (high, side) = f64::from(toward).to_radians().sin_cos();
        let way: V3 = std::array::from_fn(|i| right[i] * side + up[i] * high);
        let out: V3 = std::array::from_fn(|i| back[i] * cos + way[i] * sin);
        let went = camera.pulled_along(MIDDLE, out, [0.0, 0.0], [0.0, 0.2]);
        assert!(
            (went - hand).abs() < 0.1 * hand,
            "{tilt} toward {toward}: {went} for {hand}"
        );
    }
}
