// SPDX-License-Identifier: GPL-3.0-or-later
//! A dragged number: the view shows the new shape before the scene has it, and it is the same shape.

mod stage;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use orrastra_core::Ask;
use orrastra_scene::{How, Name, Scene, Value, Wire};
use orrastra_view::HOLD;
use orrastra_window::Picture;
use stage::{Camera, Stage};

/// A cube with a hole through it, and the settings of the cylinder that made the hole.
fn plate() -> Stage {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cylinder", []);
    desk.run("scale", [("by", [0.5, 0.5, 3.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    s.until(|n| n.scene.objects().len() == 1);
    let node = cylinder(&s);
    desk.run("select_none", []);
    desk.run("select_nodes", [("nodes", node.as_str().into())]);
    s.until(|n| n.nodes.len() == 1);
    s
}

fn cylinder(s: &Stage) -> String {
    let now = s.now();
    let mut all = now.scene.nodes().iter();
    all.find(|(_, n)| &*n.kind == "field_cylinder").unwrap().0.to_string()
}

/// None as long as nobody changed it.
fn radius(s: &Stage) -> Option<Value> {
    let now = s.now();
    let node = now.scene.nodes().get(cylinder(s).as_str()).unwrap().clone();
    node.all().map("params")?.get("radius").cloned()
}

/// The hole and what is around it.
fn hole(camera: &mut Camera, picture: &Picture, s: &Stage) -> Vec<u8> {
    let all = camera.whole(picture, s.size);
    let wide = s.size[0] as usize;
    let rows = (200..420).map(|y| (y * wide + 380) * 4..(y * wide + 800) * 4);
    rows.flat_map(|row| all[row].to_vec()).collect()
}

/// For a test that looks at whole pictures. Without a card the processor draws them, and two at once leave nothing for the hand of the other.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Moves the hand until the view is ahead of the scene and has the newest move in it.
fn ahead(s: &mut Stage, from: [f32; 2], to: f32) -> Picture {
    let began = Instant::now();
    let mut by = to;
    loop {
        // back and forth, as the first moves go the long way
        by = if by == to { to - 1.0 } else { to };
        s.go([from[0] + by, from[1]]);
        for _ in 0..8 {
            let picture = s.step(vec![]);
            let newest = Some(s.window.desk().asked());
            let has = Some(s.window.answers().has);
            let parts = &picture.shown().unwrap().parts;
            if parts.ahead == newest {
                assert!(has >= newest, "the clock ends here");
            } else if !parts.is_settled() {
                assert!(has < newest, "the clock goes on");
            }
            if by == to && parts.ahead == newest {
                return picture;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(began.elapsed().as_secs() < 30, "the view never was ahead");
    }
}

#[test]
fn a_dragged_number_is_seen_sooner_and_as_it_will_be() {
    let _alone = alone();
    let mut s = plate();
    let mut camera = Camera::new(&s);
    let first = s.step(vec![]);
    let before = hole(&mut camera, &first, &s);
    let was = radius(&s);
    let from = s.find("Radius").unwrap().1.middle();
    s.go(from);
    s.press();
    ahead(&mut s, from, 30.0);
    // from here on a move is in the very next picture
    let mut late = 0;
    for by in 0..20 {
        s.go([from[0] + 20.0 + by as f32, from[1]]);
        assert!(s.window.hand_is_ahead());
        let parts = s.step(vec![]).shown().unwrap().parts.clone();
        late += i32::from(parts.ahead != Some(s.window.desk().asked()));
    }
    assert!(late < 5, "{late} of 20 moves came later"); // a busy machine may be late
    let sooner = ahead(&mut s, from, 30.0);
    let sooner = hole(&mut camera, &sooner, &s);
    assert!(sooner != before, "the hole did not change");
    s.release();
    s.until(|_| true);
    let after = s.step(vec![]);
    assert!(after.shown().unwrap().parts.is_settled() && after.shown().unwrap().parts.ahead.is_none());
    assert!(radius(&s) != was);
    let after = hole(&mut camera, &after, &s);
    let off = after.iter().zip(&sooner).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    assert!(off == 0, "{off} of {} are not the same", after.len());

    // given up, all is as before the drag
    let is = radius(&s);
    s.press();
    ahead(&mut s, from, -20.0);
    s.key("Escape");
    s.release();
    s.until(|_| true);
    let back = s.step(vec![]);
    assert_eq!(radius(&s), is);
    assert!(hole(&mut camera, &back, &s) == after);

    // something else changes the scene under the hand: the drag is over, and nothing is shown that is not there
    s.go(from);
    s.press();
    ahead(&mut s, from, 40.0);
    s.window.desk().run("add_sphere", []);
    s.until(|n| n.scene.objects().len() == 2);
    let is = radius(&s);
    for by in 41..50 {
        s.go([from[0] + by as f32, from[1]]);
    }
    s.until(|_| true);
    let parts = s.step(vec![]).shown().unwrap().parts.clone();
    assert!(parts.ahead.is_none() && parts.is_settled() && parts.all.len() == 2);
    assert_eq!(radius(&s), is);
}

/// A shape that the card can't draw as it is showed nothing new for as long as the hand went on: each mesh came for a shape that
/// was old by then, and was thrown away. The picture engine draws it without one, so it goes the short way too.
#[test]
fn a_shape_drawn_as_a_mesh_follows_a_hand_that_does_not_rest() {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {"box": {"type": "field_box"}, "leans": {"type": "field_stretch", "params": {"shear": [0.1, 0, 0]}}},
        "objects": {"leaner": {"node": "leans"}}}}"#;
    let mut scene = Scene::read(text).unwrap();
    scene.add_wire(Wire::new("box", "field", "leans", "field"));
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("leans.orrastra");
    orrastra_scene::save(&scene, &path, How::default()).unwrap();
    let mut s = Stage::new();
    s.window.desk().open_now(&path).unwrap();
    s.until(|n| n.scene.objects().len() == 1);
    let top = |picture: &Picture| {
        let part = &picture.shown().unwrap().parts.all[0];
        part.shape
            .bodies
            .iter()
            .map(|b| b.bounds[1][2])
            .fold(f64::MIN, f64::max)
    };
    let first = top(&s.step(vec![]));
    s.go([5.0, 5.0]);
    s.press();
    // by command: how high the top is with it
    let mut asked = vec![(s.window.desk().asked(), first)];
    let (began, mut seen, mut sooner) = (Instant::now(), vec![first], 0);
    while seen.len() < 6 || sooner < 10 {
        assert!(
            began.elapsed().as_secs() < 60,
            "it stands still after {seen:?}, {sooner} ahead"
        );
        let up = asked.len() as f64 * 0.01;
        let args = [
            ("node".into(), "box".into()),
            ("param".into(), "center".into()),
            ("value".into(), [0.0, 0.0, up].into()),
            ("how".into(), "set".into()),
        ];
        s.window.desk().ask(Ask {
            id: "set_node_param".into(),
            args: args.into_iter().collect(),
            drag: Some(7),
        });
        asked.push((s.window.desk().asked(), first + up));
        let picture = s.step(vec![]);
        let is = top(&picture);
        sooner += i32::from(picture.shown().unwrap().parts.ahead == Some(s.window.desk().asked()));
        let has = s.window.answers().has;
        let least = asked.iter().rev().find(|a| a.0 <= has).expect("the first is in it").1;
        assert!(is > least - 0.005, "the clock says {least} is seen, but it is {is}");
        if is > seen[seen.len() - 1] + 0.005 {
            seen.push(is);
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    s.release();
    s.until(|_| true);
    let last = s.step(vec![]);
    assert!((top(&last) - asked[asked.len() - 1].1).abs() < 0.005);
    assert_eq!(s.window.answers().has, asked[asked.len() - 1].0);
}

/// What goes along with a face of the dragged shape waited for the scene, and the drag with it: 160 ms from the hand to the picture.
/// Now it is where the face is in each picture, with what goes along with that, and where the scene has it in the end.
#[test]
fn what_follows_a_face_goes_with_it_in_the_same_picture() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    let add = |s: &mut Stage, id: &str, at: [f64; 3]| {
        let many = s.now().scene.objects().len();
        desk.run(id, []);
        desk.run("move", [("by", at.into())]);
        s.until(|n| n.scene.objects().len() == many + 1);
        s.now().picked[0].clone()
    };
    let plate = add(&mut s, "add_cube", [0.0; 3]);
    let node = {
        let now = s.now();
        now.scene.objects().get(&plate).unwrap().node().unwrap().clone()
    };
    let sized = |tall: f64| {
        [
            ("node", Value::Text(node.clone())),
            ("param", "size".into()),
            ("value", [1.0, 1.0, tall].into()),
        ]
    };
    desk.run("set_node_param", sized(1.0));
    let bolt = add(&mut s, "add_cylinder", [0.2, 0.1, 1.0]);
    let on_bolt = add(&mut s, "add_empty", [0.2, 0.1, 2.0]);
    let on_plate = add(&mut s, "add_sphere", [3.0, 0.0, 0.0]);
    let list = |id: &Name| Value::List([Value::Text(id.clone())].into());
    let part = |rest: [f64; 3]| {
        let text = format!(
            r#"{{"object": "{plate}", "kind": "face", "of": [{{"shape": "{node}", "face": "+z"}}], "rest": {rest:?}, "at": {rest:?}}}"#
        );
        Value::List([Value::read(&text).unwrap()].into())
    };
    desk.run(
        "follow_part",
        [("objects", list(&bolt)), ("parts", part([0.2, 0.1, 0.5]))],
    );
    for (child, parent) in [(&on_bolt, &bolt), (&on_plate, &plate)] {
        let how = [("objects", list(child)), ("to", Value::Text(parent.clone()))];
        desk.run("parent", how);
    }
    s.until(|n| n.scene.objects().get(&on_plate).unwrap().parent().is_some());
    assert!(s.now().scene.followers().eq([&bolt]), "{:?}", desk.notice());
    let stand = |s: &mut Stage| {
        let parts = s.step(vec![]).shown().unwrap().parts.clone();
        let top = {
            let part = &parts.all[parts.places[&plate] as usize];
            let tops = part.shape.bodies.iter().map(|b| b.bounds[1][2]);
            part.place.point([0.0, 0.0, tops.fold(f64::MIN, f64::max)])[2]
        };
        let at = [&bolt, &on_bolt, &on_plate, &plate].map(|id| parts.origin(id).unwrap()[2] - top);
        (top, at, parts.ahead, parts.waits)
    };
    let (low, first, ..) = stand(&mut s);
    s.go([5.0, 5.0]);
    s.press();
    let (began, mut sooner, mut tall) = (Instant::now(), 0, 1.0);
    while sooner < 20 {
        assert!(
            began.elapsed().as_secs() < 20,
            "only {sooner} pictures were ahead of the scene"
        );
        tall += 0.01;
        desk.ask(Ask {
            id: "set_node_param".into(),
            args: sized(tall).map(|(n, v)| (n.into(), v)).into_iter().collect(),
            drag: Some(7),
        });
        let (top, at, ahead, waits) = stand(&mut s);
        // a busy machine may take longer than the view waits for a shape
        let late = ahead.is_none() && waits.is_some_and(|since| since.elapsed() >= HOLD);
        for i in 0..if late { 0 } else { 2 } {
            assert!(
                (at[i] - first[i]).abs() < 1e-9,
                "they came apart: {at:?} over {top}, {first:?} before"
            );
        }
        assert!(
            (at[2] + top - first[2] - low).abs() < 1e-9,
            "it goes by the plate, not by its top"
        );
        if ahead == Some(desk.asked()) {
            assert!((top - low - (tall - 1.0) / 2.0).abs() < 1e-9);
            sooner += 1;
        }
    }
    s.release();
    s.until(|_| true);
    let (top, at, ahead, _) = stand(&mut s);
    assert!(ahead.is_none() && (top - low - (tall - 1.0) / 2.0).abs() < 1e-9);
    assert!((at[1] - first[1]).abs() < 1e-9);
    desk.run("undo", []);
    s.until(|_| true);
    let (top, at, ..) = stand(&mut s);
    assert!((top - low).abs() < 1e-9 && (at[0] - first[0]).abs() < 1e-9 && (at[1] - first[1]).abs() < 1e-9);

    // the same for the origin of the plate itself
    let origin = [
        ("objects", list(&plate)),
        ("at", [0.0, 0.0, top].into()),
        ("parts", part([0.0, 0.0, 0.5])),
        ("follow", true.into()),
    ];
    desk.run("set_origin", origin);
    s.until(|n| n.scene.followers().count() == 2);
    s.press();
    let mut tall = 1.0;
    let sooner = loop {
        assert!(tall < 20.0, "no picture was ahead of the scene");
        tall += 0.01;
        desk.ask(Ask {
            id: "set_node_param".into(),
            args: sized(tall).map(|(n, v)| (n.into(), v)).into_iter().collect(),
            drag: Some(8),
        });
        let (top, at, ahead, waits) = stand(&mut s);
        let late = ahead.is_none() && waits.is_some_and(|since| since.elapsed() >= HOLD);
        assert!(late || at[3].abs() < 1e-9, "the origin is {} beside the top", at[3]);
        if ahead == Some(desk.asked()) {
            break (top, at);
        }
    };
    s.release();
    s.until(|_| true);
    let (top, at, ..) = stand(&mut s);
    assert!((top - sooner.0).abs() < 1e-9 && at.iter().zip(sooner.1).all(|(a, b)| (a - b).abs() < 1e-9));
}

/// An edge that goes alone makes another step of a box, with its first move. That drag went the long way from then on.
#[test]
fn a_step_that_becomes_another_goes_sooner_too() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    let (cube, node) = {
        let now = s.now();
        let node = now.scene.objects().get(&now.picked[0]).unwrap().node().unwrap().clone();
        (now.picked[0].clone(), node)
    };
    for (param, value) in [("size", [1.0; 3]), ("center", [0.0; 3])] {
        let how = [
            ("node", Value::Text(node.clone())),
            ("param", param.into()),
            ("value", value.into()),
        ];
        desk.run("set_node_param", how);
    }
    let edge = format!(
        r#"[{{"object": "{cube}", "kind": "edge", "of": [{{"shape": "{node}", "face": "+x"}}, {{"shape": "{node}", "face": "+z"}}],
            "rest": [0.5, 0, 0.5], "at": [0.5, 0, 0.5]}}]"#
    );
    let edge = Value::read(&edge).unwrap();
    s.until(|_| true);
    s.go([5.0, 5.0]);
    s.press();
    let (mut up, mut sooner) = (0.0, 0);
    let top = |picture: &Picture| {
        let part = &picture.shown().unwrap().parts.all[0];
        part.shape
            .bodies
            .iter()
            .map(|b| b.bounds[1][2])
            .fold(f64::MIN, f64::max)
    };
    while sooner < 10 {
        assert!(
            up < 20.0,
            "only {sooner} pictures were ahead of the scene; {:?}",
            desk.notice()
        );
        up += 0.01;
        let args = [("parts".into(), edge.clone()), ("by".into(), [0.0, 0.0, up].into())];
        desk.ask(Ask {
            id: "pull".into(),
            args: args.into_iter().collect(),
            drag: Some(9),
        });
        let picture = s.step(vec![]);
        if picture.shown().unwrap().parts.ahead == Some(desk.asked()) {
            sooner += 1;
            assert!((top(&picture) - 0.5 - up).abs() < 1e-3, "{} at {up}", top(&picture));
        }
    }
    s.release();
    s.until(|_| true);
    assert!((top(&s.step(vec![])) - 0.5 - up).abs() < 1e-3);
    assert!(*s.now().scene.nodes().get(&node).unwrap().kind != *"field_box");
}

/// Tilting makes a step that the `Viewer` draws as a mesh. While the hand went on that never came, so nothing new was seen for seconds.
#[test]
fn a_face_tilts_with_the_hand() {
    let _alone = alone();
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    let (cube, node) = {
        let now = s.now();
        let node = now.scene.objects().get(&now.picked[0]).unwrap().node().unwrap().clone();
        (now.picked[0].clone(), node)
    };
    for (param, value) in [("size", [1.0; 3]), ("center", [0.0; 3])] {
        let how = [
            ("node", Value::Text(node.clone())),
            ("param", param.into()),
            ("value", value.into()),
        ];
        desk.run("set_node_param", how);
    }
    let face = format!(
        r#"[{{"object": "{cube}", "kind": "face", "of": [{{"shape": "{node}", "face": "+z"}}], "rest": [0, 0, 0.5], "at": [0, 0, 0.5]}}]"#
    );
    let face = Value::read(&face).unwrap();
    s.until(|_| true);
    let first = s.step(vec![]);
    let before = hole(&mut camera, &first, &s);
    s.go([5.0, 5.0]);
    s.press();
    let new = Value::Text(orrastra_scene::new_id(1 << 90)); // as the tool does
    let (mut ahead, mut last) = (0, None);
    let (began, mut i) = (Instant::now(), 0);
    while ahead < 20 {
        assert!(
            began.elapsed().as_secs() < 20,
            "only {ahead} of {i} moves were seen at once"
        );
        i += 1;
        let args = [
            ("parts".into(), face.clone()),
            ("tilt_x".into(), (10.0 + 0.5 * f64::from(i % 20)).into()),
            ("new".into(), new.clone()),
        ];
        desk.ask(Ask {
            id: "tilt_faces".into(),
            args: args.into_iter().collect(),
            drag: Some(9),
        });
        let picture = s.step(vec![]);
        let is_ahead = picture.shown().unwrap().parts.ahead == Some(desk.asked());
        ahead += i32::from(is_ahead);
        last = is_ahead.then_some(picture);
        std::thread::sleep(Duration::from_millis(5));
    }
    let sooner = last.map(|last| hole(&mut camera, &last, &s));
    s.release();
    s.until(|_| true);
    let picture = s.step(vec![]);
    assert!(picture.shown().unwrap().parts.is_settled());
    let after = hole(&mut camera, &picture, &s);
    assert!(after != before, "nothing tilted");
    if let Some(sooner) = sooner {
        let off = after.iter().zip(&sooner).filter(|(a, b)| a.abs_diff(**b) > 2).count();
        assert!(off == 0, "{off} of {} are not the same", after.len());
    }
}

/// A box becomes a free shape by it, with a hole that stands in one of the pieces.
#[test]
fn loops_slide_with_the_hand() {
    let _alone = alone();
    let mut s = plate();
    let mut camera = Camera::new(&s);
    let desk = s.window.desk().clone();
    let (cube, node) = {
        let now = s.now();
        let mut all = now.scene.nodes().iter();
        let node = all.find(|(_, n)| &*n.kind == "field_box").unwrap().0.clone();
        (now.scene.objects().iter().next().unwrap().0.clone(), node)
    };
    let edge = format!(
        r#"[{{"object": "{cube}", "kind": "edge", "of": [{{"shape": "{node}", "face": "+z"}}, {{"shape": "{node}", "face": "-y"}}],
        "rest": [0, -0.5, 0.5], "at": [0, -0.5, 0.5]}}]"#
    );
    let edge = Value::read(&edge).unwrap();
    s.until(|_| true);
    let first = s.step(vec![]);
    hole(&mut camera, &first, &s);
    s.go([5.0, 5.0]);
    s.press();
    let (mut ahead, began, mut i) = (0, Instant::now(), 0);
    while ahead < 20 {
        assert!(
            began.elapsed().as_secs() < 20,
            "only {ahead} of {i} moves were seen at once"
        );
        i += 1;
        let args = [
            ("parts".into(), edge.clone()),
            ("slide".into(), (0.01 * f64::from(i % 20)).into()),
        ];
        desk.ask(Ask {
            id: "loop_cut".into(),
            args: args.into_iter().collect(),
            drag: Some(9),
        });
        let picture = s.step(vec![]);
        ahead += i32::from(picture.shown().unwrap().parts.ahead == Some(desk.asked()));
        std::thread::sleep(Duration::from_millis(5));
    }
    s.release();
    s.until(|n| n.scene.nodes_typed("cage").count() == 1);
}
