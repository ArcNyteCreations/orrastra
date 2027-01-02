// SPDX-License-Identifier: GPL-3.0-or-later
//! The commands that extrude and inset: lengths are those of the world, nothing is left of nothing, and the new faces are picked.

use std::sync::Arc;

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_field::{Face, Gauge, Shape, Twin};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Anchor, Data};
use orrastra_scene::{Name, Node, Value, Wire};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn go(edit: &mut Edit, id: &str, all: &[(&str, Value)]) -> anyhow::Result<()> {
    let args: Args = all.iter().map(|(n, v)| (Name::from(*n), v.clone())).collect();
    change(edit, id, &command(id).unwrap().ready(&args))
}

/// A box of 1 m, sized so, with these of its faces picked.
fn cube(scale: [f64; 3], sides: &[&str]) -> Edit {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_object", &[("type", "field_box".into())]).unwrap();
    let object = edit.state.active.clone().unwrap();
    let step = edit.object(&object).unwrap().node().unwrap().clone();
    for (id, of, param, value) in [
        ("set_node_param", ("node", step.clone()), "size", [1.0; 3]),
        ("set_object_param", ("object", object.clone()), "scale", scale),
        ("set_object_param", ("object", object.clone()), "location", [0.0; 3]),
    ] {
        let all = [
            (of.0, Value::Text(of.1)),
            ("param", param.into()),
            ("value", value.into()),
        ];
        go(&mut edit, id, &all).unwrap();
    }
    let face = |side: &&str| {
        let axis = ["x", "y", "z"].iter().position(|a| side.ends_with(a)).unwrap();
        let sign = if side.starts_with('+') { 1.0 } else { -1.0 };
        let along = |x: f64| std::array::from_fn(|i| if i == axis { x } else { 0.0 });
        Anchor {
            object: Some(object.clone()),
            handle: orrastra_field::Handle {
                kind: orrastra_field::HandleKind::Face,
                of: vec![Face {
                    by: (&*step).into(),
                    solid: 0,
                    side: (*side).into(),
                    copies: vec![],
                }],
            },
            on: 0,
            rest: along(0.5 * sign),
            at: along(0.5 * sign),
            axes: Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            out: Some(along(sign)),
        }
    };
    edit.state.parts = sides.iter().map(face).collect();
    edit
}

fn shape(edit: &Edit) -> Arc<Shape> {
    let object = edit.state.scene.objects().iter().next().unwrap().1;
    let step = object.node().unwrap().clone();
    let works = Works::new(2, 1 << 30, &[]);
    let results = works.ask(&edit.state.scene, vec![want(&step)], Urgency::View);
    match &results.all[&want(&step)].data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

fn size(edit: &Edit) -> [[f64; 3]; 2] {
    Gauge::new(&shape(edit))
        .size()
        .map(|p| p.map(|x| (x * 1e5).round() / 1e5))
}

#[test]
fn lengths_are_of_the_world_and_the_next_one_goes_on_from_there() {
    let mut edit = cube([2.0; 3], &["+z"]);
    go(&mut edit, "extrude", &[("distance", 0.5.into())]).unwrap();
    assert_eq!(size(&edit), [[-0.5; 3], [0.5, 0.5, 0.75]]);
    // the new face is picked and is where it says: the next one, and a pull of it
    for _ in 0..2 {
        let [part] = &edit.state.parts[..] else {
            panic!("one is picked")
        };
        let twin = Twin::new(&shape(&edit));
        assert!(
            twin.rims(&part.handle.of[0], part.rest, part.at, &[])
                .unwrap()
                .is_some()
        );
        go(
            &mut edit,
            "inset_faces",
            &[("width", 0.2.into()), ("depth", 0.2.into())],
        )
        .unwrap();
    }
    assert_eq!(size(&edit)[1], [0.5, 0.5, 0.95]);
    go(&mut edit, "pull", &[("distance", 0.3.into())]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 1.1]);
    let steps = edit
        .state
        .scene
        .nodes()
        .iter()
        .filter(|(_, n)| *n.kind == *"extrude_faces");
    assert_eq!(steps.count(), 3, "a pull changes the number of the step that made it");
    // pushed through the plane it came out of, it is a pocket
    go(&mut edit, "pull", &[("distance", (-0.7).into())]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 0.85]);
}

#[test]
fn nothing_is_left_of_nothing_and_what_cannot_be_is_said() {
    let mut edit = cube([1.0; 3], &["+z"]);
    let before = edit.state.scene.write();
    go(&mut edit, "extrude", &[]).unwrap();
    go(
        &mut edit,
        "inset_faces",
        &[("width", 0.1.into()), ("depth", 0.0.into())],
    )
    .unwrap();
    assert!(edit.state.scene.write() == before);
    assert_eq!(edit.state.parts.len(), 1, "and it is still picked");

    // stretched: a whole face still goes as far as is said, a rim would not be even
    let mut edit = cube([1.0, 1.0, 4.0], &["+z"]);
    go(&mut edit, "extrude", &[("distance", 2.0.into())]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 1.0]);
    let mut edit = cube([1.0, 1.0, 4.0], &["+z"]);
    let why = go(&mut edit, "inset_faces", &[("width", 0.1.into())]).unwrap_err();
    assert!(why.to_string().contains("Apply > Scale"), "{why}");
}

#[test]
fn several_faces_go_in_one_step() {
    let mut edit = cube([1.0; 3], &["+z", "+x", "-y"]);
    go(&mut edit, "extrude", &[("distance", 0.25.into())]).unwrap();
    assert_eq!(size(&edit), [[-0.5, -0.75, -0.5], [0.75, 0.5, 0.75]]);
    assert_eq!(edit.state.parts.len(), 3);
    go(&mut edit, "extrude", &[("distance", 0.25.into())]).unwrap();
    assert_eq!(size(&edit), [[-0.5, -1.0, -0.5], [1.0, 0.5, 1.0]]);
}

/// What an extrusion stands on is called otherwise inside of an asset. It was gone without a word when that wasn't told to it.
#[test]
fn it_stays_when_the_part_goes_into_an_asset() {
    let all = |edit: &Edit, kind: &str| -> Vec<Name> {
        let nodes = edit.state.scene.nodes().iter();
        let those = nodes.filter(|(_, n)| n.kind.starts_with(kind));
        those.map(|(id, _)| id.clone()).collect()
    };
    for only in ["", "extrude_faces", "field_box"] {
        let mut edit = cube([1.0; 3], &["+z", "+x"]);
        for _ in 0..2 {
            go(
                &mut edit,
                "extrude",
                &[("distance", 0.25.into()), ("inset", 0.1.into())],
            )
            .unwrap();
        }
        let has = [[-0.5; 3], [1.0, 0.5, 1.0]];
        assert_eq!(size(&edit), has);
        let picked = all(&edit, only);
        for (name, of) in [("Part", picked), ("Whole", vec![])] {
            let of = if of.is_empty() { all(&edit, "asset.part") } else { of };
            let of = Value::List(of.into_iter().map(Value::Text).collect());
            go(&mut edit, "group_nodes", &[("nodes", of)]).unwrap();
            go(&mut edit, "create_asset", &[("name", name.into())]).unwrap();
            assert_eq!(size(&edit), has, "{only:?} in {name}");
        }
        for back in [true, false] {
            let whole = all(&edit, "asset.whole").remove(0);
            go(&mut edit, "edit_asset", &[("node", Value::Text(whole))]).unwrap();
            assert_eq!(size(&edit), has, "{only:?}, opened");
            let group = edit.state.nodes[0].clone();
            let how = [("group", Value::Text(group)), ("back", back.into())];
            go(&mut edit, "finish_asset_edit", &how).unwrap();
            assert_eq!(size(&edit), has, "{only:?}, finished, as it was: {back}");
        }
    }
}

/// Offset and tilt: lengths and angles are of the world, also in a mirror, and the face that came of it can go on.
#[test]
fn faces_move_and_tilt_as_they_are() {
    let here = |edit: &Edit| {
        let [part] = &edit.state.parts[..] else {
            panic!("one is picked")
        };
        let twin = Twin::new(&shape(edit));
        let rims = twin.rims(&part.handle.of[0], part.rest, part.at, &[]).unwrap();
        let out = rims.expect("it is where it says").at.axes[2];
        let off: f64 = (0..3).map(|i| (out[i] - part.out.unwrap()[i]).abs()).sum();
        assert!(off < 1e-9, "{out:?}, not {:?}", part.out);
    };
    let mut edit = cube([2.0; 3], &["+z"]);
    go(&mut edit, "offset_faces", &[("distance", 0.5.into())]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 0.75]);
    here(&edit);
    go(&mut edit, "pull", &[("distance", 0.1.into())]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 0.8], "a pull changes the number of the step");
    go(&mut edit, "pull", &[("distance", (-0.1).into())]).unwrap();
    here(&edit);
    go(&mut edit, "extrude", &[("distance", 0.1.into())]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 0.8]);

    for (scale, high) in [([2.0; 3], -1.0), ([2.0, -2.0, 2.0], 1.0)] {
        for hinge in ["middle", "low"] {
            let mut edit = cube(scale, &["+z"]);
            let all = [("tilt_x", 20.0.into()), ("hinge", hinge.into())];
            go(&mut edit, "tilt_faces", &all).unwrap();
            here(&edit);
            // about X the side of +Y goes up in the world, and that is -Y of a part that is mirrored along it
            let solid = Gauge::new(&shape(&edit));
            let (tan, mut probe) = (20f64.to_radians().tan(), solid.probe());
            let low = if hinge == "low" { 0.5 } else { 0.0 };
            for y in [-0.45, 0.1, 0.45] {
                let top = probe.crossings([0.1, y, 3.0], [0.0, 0.0, -1.0], 9.0, 1e-9)[0];
                let up = -high * tan * (y + low);
                assert!(
                    (3.0 - top - 0.5 - up).abs() < 1e-6,
                    "{scale:?} {hinge} {y}: {}",
                    2.5 - top
                );
            }
        }
    }
    // held beside its middle, tilted, and on from there
    let mut edit = cube([1.0; 3], &["+z"]);
    let mut parts = edit.state.parts.to_vec();
    (parts[0].rest, parts[0].at) = ([0.35, -0.35, 0.5], [0.35, -0.35, 0.5]);
    edit.state.parts = parts.into();
    go(&mut edit, "tilt_faces", &[("tilt_y", 12.0.into())]).unwrap();
    here(&edit);
    go(&mut edit, "offset_faces", &[("distance", 0.2.into())]).unwrap();
    here(&edit);

    let mut edit = cube([1.0, 1.0, 4.0], &["+z"]);
    let why = go(&mut edit, "tilt_faces", &[("tilt_x", 9.0.into())]).unwrap_err();
    assert!(why.to_string().contains("Apply > Scale"), "{why}");
}

/// What made a face goes, and what is around it closes. A face that no step made says so, and nothing changes.
#[test]
fn a_face_that_goes_takes_its_step_along() {
    let part = |edit: &Edit, kind: &str, side: &str| {
        let nodes = edit.state.scene.nodes().iter();
        let by = nodes.filter(|(_, n)| *n.kind == *kind).map(|(id, _)| id.clone()).next();
        let face = format!(
            r#"[{{"kind": "face", "of": [{{"shape": "{}", "face": "{side}"}}], "rest": [0, 0, 0], "at": [0, 0, 0]}}]"#,
            by.unwrap()
        );
        ("parts", Value::read(&face).unwrap())
    };
    let mut edit = cube([1.0; 3], &["+z"]);
    let plain = size(&edit);
    let own = part(&edit, "field_box", "+z");
    let before = edit.state.scene.write();
    let why = go(&mut edit, "remove_parts", &[own]).unwrap_err();
    assert!(why.to_string().contains("no step made it"), "{why}");
    assert!(edit.state.scene.write() == before);

    go(&mut edit, "extrude", &[("distance", 0.5.into())]).unwrap();
    go(&mut edit, "offset_faces", &[("distance", 0.25.into())]).unwrap();
    // the face that is picked now is of the last step: that one goes first, then the block under it
    go(&mut edit, "remove_parts", &[]).unwrap();
    assert_eq!(size(&edit)[1], [0.5, 0.5, 1.0]);
    assert!(edit.state.parts.is_empty());
    let block = part(&edit, "extrude_faces", "+z");
    go(&mut edit, "remove_parts", &[block]).unwrap();
    assert_eq!(size(&edit), plain);
    assert_eq!(edit.state.scene.nodes().iter().count(), 1);

    // of two bars that are cut out by one step each goes alone, and with the last one the step
    let object = edit.state.active.clone().unwrap();
    let block = edit.object(&object).unwrap().node().unwrap().clone();
    let node = |kind: &str, settings: &str| {
        let settings = Value::read(settings).unwrap().map().unwrap().clone();
        Node::new(kind, settings, [0.0; 2])
    };
    let scene = edit.scene();
    scene.set_node("out", node("field_boolean", r#"{"mode": "subtract"}"#));
    scene.add_wire(Wire::new(&block, "field", "out", "a"));
    for (id, at) in [("bar", 0.5), ("rod", -0.5)] {
        let bar = format!(r#"{{"size": [0.2, 3, 0.2], "center": [{at}, 0, 0.5]}}"#);
        scene.set_node(id, node("field_box", &bar));
        scene.add_wire(Wire::new(id, "field", "out", "b"));
    }
    let mut shown = edit.object(&object).unwrap();
    shown.set("node", "out".into());
    edit.put_object(&object, shown);
    let wall = |by: &str| {
        let face = format!(r#"[{{"kind": "face", "of": [{{"shape": "{by}", "face": "+x"}}], "at": [0, 0, 0]}}]"#);
        ("parts", Value::read(&face).unwrap())
    };
    go(&mut edit, "remove_parts", &[wall("rod")]).unwrap();
    let ids = |edit: &Edit| ["bar", "rod", "out"].map(|id| edit.state.scene.nodes().get(id).is_some());
    assert_eq!(ids(&edit), [true, false, true]);
    go(&mut edit, "remove_parts", &[wall("bar")]).unwrap();
    assert_eq!(ids(&edit), [false; 3]);
    assert_eq!(size(&edit), plain);
}

/// A loop across the top, `many` side by side.
fn loops(edit: &mut Edit, step: &Anchor, many: i64) {
    let face = |side: &str| Face {
        side: side.into(),
        ..step.handle.of[0].clone()
    };
    let edge = Anchor {
        handle: orrastra_field::Handle {
            kind: orrastra_field::HandleKind::Edge,
            of: vec![face("+y"), face("+z")],
        },
        on: 0,
        rest: [0.0, 0.5, 0.5],
        at: [0.0, 0.5, 0.5],
        out: None,
        ..step.clone()
    };
    let cut = [("parts", Value::List([edge.write()].into())), ("cuts", many.into())];
    go(edit, "loop_cut", &cut).unwrap();
}

/// Where a step stands on a face already, it takes all pieces that a loop makes of the face as one: nothing of the form changes.
#[test]
fn a_loop_cut_keeps_what_steps_made_of_the_face() {
    let wide = |depth: f64| vec![("width", 0.1.into()), ("depth", depth.into())];
    type Step<'a> = (&'a [&'a str], &'a str, Vec<(&'a str, Value)>);
    let list: [Step; 7] = [
        (&["+x", "+z"], "extrude", vec![("distance", 0.3.into())]),
        (
            &["+x", "+z"],
            "extrude",
            vec![("distance", 0.3.into()), ("together", true.into())],
        ),
        (&["+z"], "inset_faces", wide(-0.2)),
        (&["+z"], "inset_faces", wide(0.2)),
        (&["+z"], "offset_faces", vec![("distance", 0.2.into())]),
        (&["+z"], "offset_faces", vec![("distance", (-0.2).into())]),
        (
            &["+z"],
            "tilt_faces",
            vec![("tilt_x", 10.0.into()), ("tilt_y", 5.0.into())],
        ),
    ];
    let pocket = |edit: &mut Edit, bevel: f64| {
        let on = edit.state.parts.last().unwrap().clone();
        let cut = [
            ("objects", Value::List([Value::Text(on.object.clone().unwrap())].into())),
            ("location", on.at.into()),
            ("on", Value::List([on.write()].into())),
            ("size", [0.3, 0.3].into()),
            ("depth", 0.1.into()),
            ("bevel", bevel.into()),
        ];
        go(edit, "draw_cut", &cut).unwrap();
    };
    for ((sides, id, args), is_first) in list.iter().flat_map(|step| [(step, false), (step, true)]) {
        let mut edit = cube([1.0; 3], sides);
        let parts = edit.state.parts.clone();
        let base = parts[0].clone();
        // one with a bevel, which the face goes beneath, or one in the end that was made last: it stays there
        if is_first {
            pocket(&mut edit, 0.02);
            edit.state.parts = parts;
        }
        go(&mut edit, id, args).unwrap();
        if !is_first {
            pocket(&mut edit, 0.0);
        }
        let was = Gauge::new(&shape(&edit));
        loops(&mut edit, &base, 2);
        let now = Gauge::new(&shape(&edit));
        let (mut a, mut b) = (was.probe(), now.probe());
        for i in 0..20_000 {
            let p = [7, 11, 13].map(|k| f64::from(i * k % 1009) / 504.0 - 1.0);
            let (x, y) = (a.value(p), b.value(p));
            let same = (x > 0.0) == (y > 0.0) || x.abs().max(y.abs()) < 1e-6;
            assert!(
                same,
                "{sides:?} {id} {args:?}, pocket first {is_first}, at {p:?}: {x} is {y}"
            );
        }
    }
}

/// A strip between two loops goes by itself, though what is beside it lies in the same plane. Several strips go as one face.
#[test]
fn a_strip_beside_a_loop_moves_alone() {
    for (taken, id, by, high) in [
        (&[0.0][..], "offset_faces", ("distance", 0.2), [0.5, 0.7, 0.5]),
        (&[0.0], "offset_faces", ("distance", -0.2), [0.5, 0.3, 0.5]),
        (
            &[0.0],
            "tilt_faces",
            ("tilt_y", -10.0),
            [0.5, 0.5 + 0.1 * 10f64.to_radians().tan(), 0.5],
        ),
        (&[0.0, 0.4], "offset_faces", ("distance", -0.2), [0.5, 0.3, 0.3]),
        (&[0.0, 0.4], "extrude", ("distance", 0.2), [0.5, 0.7, 0.7]),
    ] {
        let mut edit = cube([1.0; 3], &["+z"]);
        let base = edit.state.parts[0].clone();
        loops(&mut edit, &base, 2);
        let twin = Twin::new(&shape(&edit));
        let strip = |x: &f64| {
            let face = twin.face_at([*x, 0.1, 0.5], 1e-6).unwrap();
            Anchor {
                handle: face.handle.clone(),
                rest: face.rest,
                at: face.at,
                ..base.clone()
            }
        };
        edit.state.parts = taken.iter().map(strip).collect();
        let before = edit.state.clone();
        go(&mut edit, id, &[(by.0, by.1.into())]).unwrap();
        let gauge = Gauge::new(&shape(&edit));
        let mut probe = gauge.probe();
        for (x, z) in [-0.3, 0.1, 0.3].into_iter().zip(high) {
            let there = 3.0 - probe.crossings([x, 0.01, 3.0], [0.0, 0.0, -1.0], 4.0, 1e-6)[0];
            assert!(
                (there - z).abs() < 1e-5,
                "{id} {by:?} of {taken:?}: at {x} it is {there} high, not {z}"
            );
        }
        // farther in than the cube is high, it goes through and comes out nowhere
        if id == "offset_faces" {
            edit.state = before;
            go(&mut edit, "extrude", &[("distance", (-1.5).into())]).unwrap();
            let gauge = Gauge::new(&shape(&edit));
            for z in [0.4, -0.4, -0.7] {
                let v = gauge.probe().value([taken[0], 0.0, z]);
                assert!(v > 0.05, "through {taken:?}, at {z}: {v}");
            }
        }
    }
}

#[test]
fn the_face_inside_an_inset_stays_picked_when_the_click_was_where_the_rim_came_to_be() {
    let mut edit = cube([1.0; 3], &["+z"]);
    let mut face = edit.state.parts[0].clone();
    (face.rest, face.at) = ([0.45, 0.0, 0.5], [0.45, 0.0, 0.5]);
    edit.state.parts = vec![face].into();
    go(&mut edit, "inset_faces", &[("width", 0.1.into())]).unwrap();
    let part = edit.state.parts[0].clone();
    let shape = shape(&edit);
    let there = orrastra_field::Twin::new(&shape).shows(&part.handle, part.on, part.rest);
    let orrastra_field::Standing::Here(there) = there else {
        panic!("the new face is lost");
    };
    assert!(
        there.at[0].abs() < 0.4 && (there.at[2] - 0.49).abs() < 1e-6,
        "{:?}",
        there.at
    );
}

/// The height is one of the world, the step follows the sizes of the part, and two faces it can't take are told in words.
#[test]
fn a_bridge_is_one_step_that_goes_along() {
    // out of the top of a box of 2 m and into its side, round its edge
    let mut edit = cube([2.0; 3], &["+z", "+x"]);
    go(&mut edit, "bridge_faces", &[]).unwrap();
    assert_eq!(size(&edit), [[-0.5; 3], [1.5, 0.5, 1.5]]);
    let steps = |edit: &Edit| {
        let all = edit.state.scene.nodes().iter();
        all.filter(|(_, n)| *n.kind == *"bridge_faces")
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>()
    };
    let [step] = &steps(&edit)[..] else {
        panic!("it is one step")
    };
    let box_ = edit
        .state
        .scene
        .nodes()
        .iter()
        .find(|(_, n)| *n.kind == *"field_box")
        .unwrap()
        .0
        .clone();
    let all = [
        ("node", Value::Text(box_)),
        ("param", "size".into()),
        ("value", [1.0, 0.6, 1.0].into()),
    ];
    go(&mut edit, "set_node_param", &all).unwrap();
    assert_eq!(size(&edit), [[-0.5, -0.3, -0.5], [1.5, 0.3, 1.5]]);
    assert_eq!(steps(&edit), std::slice::from_ref(step));

    for (sides, why) in [(&["+z"][..], "Pick two"), (&["+x", "+y", "+z"], "Pick two")] {
        let mut edit = cube([1.0; 3], sides);
        let said = go(&mut edit, "bridge_faces", &[]).unwrap_err().to_string();
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn dimensions_follow_a_side_that_is_pushed_or_pulled_as_a_whole() {
    let dimensions = |edit: &Edit| {
        let scene = &edit.state.scene;
        let object = scene.objects().iter().next().unwrap().1;
        scene.dimensions(object).unwrap().map(|x| (x * 1e5).round() / 1e5)
    };
    let mut edit = cube([2.0; 3], &["+z"]);
    for (distance, tall) in [(-0.4, 1.6), (0.6, 2.2), (-0.2, 2.0)] {
        go(&mut edit, "extrude", &[("distance", distance.into())]).unwrap();
        assert_eq!(dimensions(&edit), [2.0, 2.0, tall]);
    }
    // a pocket leaves the box as big as it was
    let mut edit = cube([1.0; 3], &["+z"]);
    go(
        &mut edit,
        "inset_faces",
        &[("width", 0.2.into()), ("depth", (-0.2).into())],
    )
    .unwrap();
    assert_eq!(dimensions(&edit), [1.0; 3]);
}

/// A wall that stands on the top side of a box was called as the end of what was pulled. So the next pull of that end took the wall for
/// one that is pulled too, and left a lip there.
#[test]
fn a_side_that_is_extruded_twice_stays_as_wide() {
    for side in ["+x", "-y", "+z"] {
        let mut edit = cube([1.0; 3], &[side]);
        for _ in 0..2 {
            go(&mut edit, "extrude", &[("distance", 0.5.into())]).unwrap();
        }
        let [low, high] = size(&edit);
        let mut wide: [f64; 3] = std::array::from_fn(|i| high[i] - low[i]);
        wide.sort_by(f64::total_cmp);
        assert_eq!(wide, [1.0, 1.0, 2.0], "{side}");
    }
}

/// The points and faces of the only free shape.
fn cage(edit: &Edit) -> (Vec<orrastra_field::CagePoint>, Vec<orrastra_field::CageFace>) {
    let all = edit.state.scene.nodes();
    let node = all
        .iter()
        .find(|(_, n)| *n.kind == *"cage")
        .expect("it is a free shape")
        .1;
    orrastra_nodes::read_cage(node.setting("cage").unwrap()).unwrap()
}

/// A corner of the upper face goes so far, and the face is picked again.
fn freed(edit: &mut Edit, by: [f64; 3]) {
    let parts = edit.state.parts.clone();
    let of = ["+x", "+y", "+z"].map(|side| Face {
        side: side.into(),
        ..parts[0].handle.of[0].clone()
    });
    let corner = Anchor {
        handle: orrastra_field::Handle {
            kind: orrastra_field::HandleKind::Point,
            of: of.into(),
        },
        rest: [0.5; 3],
        at: [0.5; 3],
        out: None,
        ..parts[0].clone()
    };
    let all = [
        ("parts", Value::List([corner.write()].into())),
        ("by", by.into()),
        ("alone", true.into()),
    ];
    go(edit, "pull", &all).unwrap();
    edit.state.parts = parts;
}

fn steps(edit: &Edit) -> usize {
    edit.state.scene.nodes().iter().count()
}

/// Of a free shape its own points and faces change, so the next corner of what came out can be pulled. Lengths are those of the world, also
/// seen in a mirror and where the part is stretched.
#[test]
fn a_folded_face_goes_as_a_whole() {
    for scale in [[1.0; 3], [2.0; 3], [-1.0, 1.0, 1.0], [1.0, 1.0, 3.0]] {
        let start = || {
            let mut edit = cube(scale, &["+z"]);
            freed(&mut edit, [0.0, 0.0, 0.2]);
            edit
        };
        let long = |v: [f64; 3]| {
            let v: [f64; 3] = std::array::from_fn(|k| v[k] * scale[k]);
            v.iter().map(|x| x * x).sum::<f64>().sqrt()
        };
        let mut edit = start();
        let many = steps(&edit);
        let (was, faces) = cage(&edit);
        let top = |faces: &[orrastra_field::CageFace]| faces.iter().find(|f| *f.id == *"+z").unwrap().clone();
        assert_eq!(top(&faces).flats.len(), 2);
        go(&mut edit, "extrude", &[("distance", 0.3.into())]).unwrap();
        let (now, after) = cage(&edit);
        assert_eq!((now.len(), after.len(), steps(&edit)), (12, 10, many));
        assert_eq!(top(&after).flats.len(), 2);
        for (a, b) in top(&faces).around.iter().zip(&top(&after).around) {
            let (a, b) = (was[*a as usize].at, now[*b as usize].at);
            assert!(
                (long(std::array::from_fn(|k| b[k] - a[k])) - 0.3).abs() < 1e-9,
                "{scale:?}"
            );
        }
        // the picked face is where it says, and goes on from there
        let part = edit.state.parts[0].clone();
        assert!(part.object.is_some());
        let twin = Twin::new(&shape(&edit));
        let orrastra_field::Standing::Here(there) = twin.shows(&part.handle, part.on, part.rest) else {
            panic!("the face is lost")
        };
        assert!((0..3).all(|k| (there.at[k] - part.at[k]).abs() < 1e-9));
        go(
            &mut edit,
            "inset_faces",
            &[("width", 0.1.into()), ("depth", 0.0.into())],
        )
        .unwrap();
        let (now, after) = cage(&edit);
        assert_eq!((now.len(), after.len()), (16, 14));
        // a rim alone changes nothing of the form, but for a little where it goes over the fold
        let before = Gauge::new(&shape(&edit)).size();
        go(&mut edit, "extrude", &[("distance", (-0.1).into())]).unwrap();
        let after = Gauge::new(&shape(&edit)).size();
        assert!(
            (0..3).all(|k| (before[1][k] - after[1][k]).abs() < 1e-6),
            "the rim stays"
        );
        // the point inside it is one to pull now
        let mut edit = start();
        go(
            &mut edit,
            "inset_faces",
            &[("width", 5.0.into()), ("depth", 0.1.into())],
        )
        .unwrap();
        let (now, _) = cage(&edit);
        assert!(now.iter().flat_map(|p| p.at).all(|x| x.abs() < 2.0), "the rim stops");
    }
}

/// On a folded face a pocket goes along, and a bevel around it stays at the edge of what came out.
#[test]
fn what_hangs_on_a_folded_face_goes_along() {
    let mut edit = cube([1.0; 3], &["+z"]);
    let face = edit.state.parts[0].clone();
    let cut = [
        (
            "objects",
            Value::List([Value::Text(face.object.clone().unwrap())].into()),
        ),
        ("location", [0.0, 0.0, 0.5].into()),
        ("on", Value::List([face.write()].into())),
        ("size", [0.2, 0.2].into()),
        ("depth", 0.1.into()),
        ("bevel", 0.0.into()),
    ];
    go(&mut edit, "draw_cut", &cut).unwrap();
    let mut edge = face.clone();
    edge.handle.kind = orrastra_field::HandleKind::Edge;
    let other = Face {
        side: "-x".into(),
        ..face.handle.of[0].clone()
    };
    edge.handle.of.push(other);
    edge.handle.of.sort();
    (edge.rest, edge.at, edge.out) = ([-0.5, 0.0, 0.5], [-0.5, 0.0, 0.5], None);
    let edges = Value::List([edge.write()].into());
    go(&mut edit, "bevel", &[("parts", edges), ("size", 0.05.into())]).unwrap();
    edit.state.parts = vec![face].into();
    freed(&mut edit, [0.0, 0.0, 0.04]);
    go(&mut edit, "extrude", &[("distance", 0.3.into())]).unwrap();
    let gauge = Gauge::new(&shape(&edit));
    let mut probe = gauge.probe();
    let mut high = |x: f64, y: f64| 3.0 - probe.crossings([x, y, 3.0], [0.0, 0.0, -1.0], 4.0, 1e-6)[0];
    assert!((high(0.01, 0.0) - 0.7).abs() < 0.03, "the pocket: {}", high(0.01, 0.0));
    assert!((high(0.2, -0.2) - 0.8).abs() < 0.03, "the face: {}", high(0.2, -0.2));
    // the corner that came out is taken off
    let end = -0.5 - 0.3 * 0.02;
    assert!(high(end + 0.01, 0.0) < 0.795, "the bevel: {}", high(end + 0.01, 0.0));
}

/// A flat face of a free shape gives points too. Where something is cut into it, or it comes out on the other side, a step does it as on
/// any shape.
#[test]
fn a_flat_face_of_a_free_shape_gives_points_where_it_is_bare() {
    let start = || {
        let mut edit = cube([1.0; 3], &["+z"]);
        let side = edit.state.parts[0].clone();
        freed(&mut edit, [0.0, 0.1, 0.0]);
        edit.state.parts = vec![side].into();
        edit
    };
    let wide = |depth: f64| [("width", 0.2.into()), ("depth", depth.into())];
    let mut edit = start();
    let many = steps(&edit);
    go(&mut edit, "inset_faces", &wide(-0.1)).unwrap();
    assert_eq!((steps(&edit), cage(&edit).0.len()), (many, 16));
    let mut edit = start();
    go(&mut edit, "inset_faces", &wide(-3.0)).unwrap();
    assert_eq!(steps(&edit), many + 1);
    let gauge = Gauge::new(&shape(&edit));
    assert!(gauge.probe().value([0.0; 3]) > 0.1, "it is a hole");
    // in with all of it: no wall of no thickness stays, and where the walls are flat no new points come
    for (corner, more) in [([0.0, 0.1, 0.0], 1), ([0.0, 0.0, 0.1], 0)] {
        let mut edit = cube([1.0; 3], &["+z"]);
        let mut side = edit.state.parts[0].clone();
        freed(&mut edit, corner);
        if more == 0 {
            // the one below is flat, and the walls beside it are as well
            side.handle.of[0].side = "-z".into();
            (side.rest, side.at, side.out) = ([0.0, 0.0, -0.5], [0.0, 0.0, -0.5], Some([0.0, 0.0, -1.0]));
        }
        edit.state.parts = vec![side].into();
        go(&mut edit, "extrude", &[("distance", (-0.25).into())]).unwrap();
        assert_eq!((steps(&edit), cage(&edit).0.len()), (many + more, 8));
        let gauge = Gauge::new(&shape(&edit));
        let mut probe = gauge.probe();
        let up = if more == 0 { -1.0 } else { 1.0 };
        for (x, y) in [(-0.49, -0.49), (0.0, 0.0), (0.49, 0.49), (0.0, 0.499)] {
            let met = probe.crossings([x, y, 3.0 * up], [0.0, 0.0, -up], 5.0, 1e-6)[0];
            assert!((met - 2.75).abs() < 1e-5, "at {x} {y}: {met}");
        }
    }
}
