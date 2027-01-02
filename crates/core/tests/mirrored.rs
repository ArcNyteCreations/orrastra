// SPDX-License-Identifier: GPL-3.0-or-later
//! Work on a mirrored part: what is done on one side is on both, and looks on the side of the hand as it would without a mirror.

use std::sync::Arc;

use orrastra_core::{Args, Desk, Edit, State, change, command};
use orrastra_field::{Gauge, NetMaker, Reached, Shape, Twin};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Anchor, Data};
use orrastra_scene::{Name, Rotation, V3, Value};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn go(edit: &mut Edit, id: &str, all: &[(&str, Value)]) -> anyhow::Result<()> {
    let args: Args = all.iter().map(|(n, v)| (Name::from(*n), v.clone())).collect();
    change(edit, id, &command(id).unwrap().ready(&args))
}

fn object(edit: &Edit) -> Name {
    edit.state.scene.objects().iter().next().unwrap().0.clone()
}

fn shape(edit: &Edit) -> Arc<Shape> {
    let step = edit.object(&object(edit)).unwrap().node().unwrap().clone();
    let works = Works::new(2, 1 << 30, &[]);
    let results = works.ask(&edit.state.scene, vec![want(&step)], Urgency::View);
    match &results.all[&want(&step)].data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

fn kinds(edit: &Edit) -> Vec<String> {
    let mut at = edit.object(&object(edit)).unwrap().node().cloned();
    let mut all = vec![];
    while let Some(id) = at {
        all.push(edit.state.scene.nodes().get(&id).unwrap().kind.to_string());
        let wire = edit
            .state
            .scene
            .wires_in(&id)
            .find(|w| ["field", "a"].contains(&&*w.into));
        at = wire.map(|w| w.from.clone());
    }
    all.reverse();
    all
}

/// A plate of 2 x 1 x 0.4 m about its own middle, turned and moved, and mirrored across its X.
fn plate() -> Edit {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_object", &[("type", "field_box".into())]).unwrap();
    let of = object(&edit);
    let step = edit.object(&of).unwrap().node().unwrap().clone();
    for (id, key, name, param, value) in [
        ("set_node_param", "node", &step, "size", [2.0, 1.0, 0.4]),
        ("set_object_param", "object", &of, "location", [0.3, -0.2, 0.5]),
        ("set_object_param", "object", &of, "rotation", [20.0, -35.0, 50.0]),
    ] {
        let all = [
            (key, Value::Text(name.clone())),
            ("param", param.into()),
            ("value", value.into()),
        ];
        go(&mut edit, id, &all).unwrap();
    }
    go(&mut edit, "mirror_part", &[("axis", "X".into())]).unwrap();
    edit
}

fn anchor(edit: &Edit, one: &Reached) -> Anchor {
    Anchor {
        object: Some(object(edit)),
        handle: one.handle.clone(),
        on: one.on,
        rest: one.rest,
        at: one.at,
        axes: Some(one.axes),
        out: (one.out.len() == 1).then(|| one.out[0]),
    }
}

/// The face at a place in the part's own space.
fn face(edit: &Edit, at: V3) -> Anchor {
    anchor(
        edit,
        &Twin::new(&shape(edit)).face_at(at, 1e-3).expect("a face is there"),
    )
}

fn edge(edit: &Edit, near: V3) -> Anchor {
    let twin = Arc::new(Twin::new(&shape(edit)));
    let maker = NetMaker::new(&twin);
    let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
    let far = |p: V3| (0..3).map(|i| (p[i] - near[i]).powi(2)).sum::<f64>();
    let all = net.edges.iter().map(|e| &e.is);
    let one = all.min_by(|a, b| far(a.at).total_cmp(&far(b.at))).unwrap();
    anchor(edit, one)
}

const TOP: V3 = [-0.6, 0.1, 0.2];

/// The world's numbers for a place in the part's own space: where, and how it is turned with Z out of its top.
fn there(edit: &Edit, at: V3) -> [(&'static str, Value); 2] {
    let world = edit.world(&object(edit));
    [
        ("location", world.point(at).into()),
        ("rotation", Rotation::of(&world.turn).into()),
    ]
}

/// Every way to change a face or an edge, on the side that is an image.
fn tries(edit: &Edit, side: f64) -> Vec<(&'static str, Vec<(&'static str, Value)>)> {
    let at = |p: V3| [side * p[0], p[1], p[2]];
    let parts = |all: &[Anchor]| Value::List(all.iter().map(Anchor::write).collect());
    let top = face(edit, at(TOP));
    let end = face(edit, at([-1.0, 0.1, 0.05]));
    let on = ("on", parts(std::slice::from_ref(&top)));
    // nothing about these is the same on the left and on the right
    let drawn = r#"[[-0.1, -0.1], [0.25, -0.05], [0.05, 0.2, 0.3]]"#;
    // a low box, and a high one in one corner of it
    let piece = r#"{"graph": {"nodes": {
        "a": {"type": "field_box", "params": {"size": [0.3, 0.2, 0.05], "center": [0, 0, 0.025]}},
        "b": {"type": "field_box", "params": {"size": [0.1, 0.05, 0.1], "center": [0.1, 0.07, 0.05]}}},
        "objects": {"a": {"node": "a"}, "b": {"node": "b"}}}}"#;
    let here = |more: Vec<(&'static str, Value)>| [there(edit, at(TOP)).to_vec(), vec![on.clone()], more].concat();
    vec![
        (
            "draw_cut",
            here(vec![
                ("shape", "drawn".into()),
                ("points", drawn.into()),
                ("depth", 0.15.into()),
                ("turn", 25.0.into()),
                ("wedge", 0.05.into()),
                ("wedge_side", "+x".into()),
            ]),
        ),
        (
            "put_hardware",
            here(vec![
                ("what", "hole".into()),
                ("size", "own".into()),
                ("diameter", 0.05.into()),
                ("depth", 0.1.into()),
                ("places", "[[0, 0], [0.2, 0.05], [0.1, -0.2]]".into()),
            ]),
        ),
        (
            "put_kit_piece",
            here(vec![("piece", piece.into()), ("turn", 25.0.into())]),
        ),
        (
            "extrude",
            vec![("parts", parts(std::slice::from_ref(&end))), ("distance", 0.2.into())],
        ),
        (
            "tilt_faces",
            vec![
                ("parts", parts(std::slice::from_ref(&end))),
                ("tilt_x", 14.0.into()),
                ("tilt_y", 9.0.into()),
            ],
        ),
        ("offset_faces", vec![("parts", parts(&[end])), ("distance", 0.1.into())]),
        (
            "bevel",
            vec![
                ("parts", parts(&[edge(edit, at([-1.0, 0.1, 0.2]))])),
                ("size", 0.1.into()),
            ],
        ),
    ]
}

/// Where the part is and where not, on a grid of its own space.
fn filled(edit: &Edit) -> Vec<(V3, bool)> {
    let gauge = Gauge::new(&shape(edit));
    let mut probe = gauge.probe();
    let along = |far: f64, many: i32| (-many..many).map(move |i| far * (f64::from(i) + 0.5) / f64::from(many));
    let all = along(1.3, 40).flat_map(|x| along(0.6, 20).flat_map(move |y| along(0.3, 12).map(move |z| [x, y, z])));
    // right at the surface it may go either way
    let all = all.map(|p| (p, probe.value(p)));
    all.map(|(p, d)| (if d.abs() < 1e-4 { [f64::NAN; 3] } else { p }, d < 0.0))
        .collect()
}

/// How many places differ on the side that is an image and on the other one.
fn apart(a: &Edit, b: &Edit) -> [usize; 2] {
    let mut all = [0; 2];
    for ((p, one), (q, other)) in filled(a).into_iter().zip(filled(b)) {
        all[usize::from(p[0] > 0.0)] += usize::from(one != other && !p[0].is_nan() && !q[0].is_nan());
    }
    all
}

#[test]
fn the_hand_gets_on_its_side_what_it_would_get_without_a_mirror_and_the_other_side_gets_it_too() {
    let bare = plate();
    for side in [1.0, -1.0] {
        for (id, args) in tries(&bare, side) {
            let (mut both, mut one) = (Edit::new(bare.state.clone()), Edit::new(bare.state.clone()));
            go(&mut both, id, &args).unwrap();
            go(&mut one, id, &[args.clone(), vec![("one_side", true.into())]].concat()).unwrap();
            let of = format!("{id} on the side {side}");
            assert_eq!(kinds(&both).last().unwrap(), "field_mirror", "{of}");
            assert_ne!(kinds(&one).last().unwrap(), "field_mirror", "{of}");
            let hand = usize::from(side < 0.0); // `TOP` is on the left
            let (did, same) = (apart(&one, &bare), apart(&one, &both));
            assert!(did[hand] > 50 && did[1 - hand] == 0, "{of}: {did:?}");
            assert_eq!(same[hand], 0, "{of}");
            assert!(same[1 - hand].abs_diff(did[hand]) <= 3, "{of}: {same:?} {did:?}");
            // and what was made only there can go to both, and back again
            let step = one.state.nodes[0].clone();
            let nodes = [("nodes", Value::List([Value::Text(step)].into()))];
            go(&mut one, "on_both_sides", &nodes).unwrap();
            assert_eq!(apart(&one, &both), [0; 2], "{of}");
        }
    }
}

/// A face that moves takes along what only one side has on it. Under the mirror it would leave that behind, with a lid over it.
#[test]
fn a_face_with_a_pocket_on_one_side_is_pulled_out_with_the_pocket() {
    let mut edit = plate();
    let on = Value::List([face(&edit, TOP).write()].into());
    let mut pocket = there(&edit, TOP).to_vec();
    pocket.extend([
        ("on", on),
        ("shape", "box".into()),
        ("size", [0.2, 0.2].into()),
        ("depth", 0.1.into()),
        ("one_side", true.into()),
    ]);
    go(&mut edit, "draw_cut", &pocket).unwrap();
    let top = face(&edit, [-0.3, 0.4, 0.2]);
    for id in ["extrude", "offset_faces"] {
        let mut pulled = Edit::new(edit.state.clone());
        let parts = Value::List([top.write()].into());
        go(&mut pulled, id, &[("parts", parts), ("distance", 0.05.into())]).unwrap();
        let shape = shape(&pulled);
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        assert!(probe.value([-0.3, 0.4, 0.23]) < 0.0, "{id}: the top is not pulled out");
        for z in [0.12, 0.19, 0.21, 0.24] {
            assert!(
                probe.value([TOP[0], TOP[1], z]) > 0.0,
                "{id}: the pocket is closed at {z}"
            );
        }
    }
}

/// An edge that is there only where both halves meet can't go before the mirror, and the part has no line there when it only came up to
/// the plane.
#[test]
fn nothing_is_left_of_the_plane_where_the_halves_meet() {
    for flip in [false, true] {
        let mut edit = plate();
        let mirror = Value::List([Value::Text(edit.state.nodes[0].clone())].into());
        go(&mut edit, "delete_steps", &[("nodes", mirror)]).unwrap();
        // across its own end, so it gets twice as long
        let end = face(&edit, [1.0, 0.1, 0.05]);
        edit.state.parts = [end].into();
        go(
            &mut edit,
            "mirror_part",
            &[("across", "face".into()), ("whole", flip.into())],
        )
        .unwrap();
        let shape = shape(&edit);
        let [low, high] = Gauge::new(&shape).size();
        let near = |a: V3, b: V3| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5);
        assert!(
            near(low, [-1.0, -0.5, -0.2]) && near(high, [3.0, 0.5, 0.2]),
            "{low:?} {high:?}"
        );
        let gauge = Gauge::new(&shape);
        assert!(gauge.probe().value([1.0, 0.0, 0.0]) < 0.0);
        let twin = Arc::new(Twin::new(&shape));
        let maker = NetMaker::new(&twin);
        let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
        let on_it = net
            .edges
            .iter()
            .filter(|e| e.line.iter().all(|p| (p[0] - 1.0).abs() < 1e-3));
        assert_eq!(on_it.count(), 0);
        // the plane goes along with the face
        let plate = edit
            .state
            .scene
            .nodes()
            .iter()
            .find(|(_, n)| *n.kind == *"field_box")
            .unwrap()
            .0
            .clone();
        let wider = [
            ("node", Value::Text(plate)),
            ("param", "size".into()),
            ("value", [3.0, 1.0, 0.4].into()),
        ];
        go(&mut edit, "set_node_param", &wider).unwrap();
        let [low, high] = Gauge::new(&self::shape(&edit)).size();
        assert!(
            near(low, [-1.5, -0.5, -0.2]) && near(high, [4.5, 0.5, 0.2]),
            "{low:?} {high:?}"
        );
    }
}

/// A cut that is mirrored as it is made: both are one step, and where they meet they are one cut with one edge around it.
#[test]
fn a_cut_is_mirrored_as_it_is_made() {
    let mut edit = plate();
    let mirror = Value::List([Value::Text(edit.state.nodes[0].clone())].into());
    go(&mut edit, "delete_steps", &[("nodes", mirror)]).unwrap();
    // one at the middle line, which its other half joins, and across Y too
    let [at, turn] = there(&edit, [0.15, 0.3, 0.2]);
    let cut = [
        at,
        turn,
        ("size", [0.4, 0.1].into()),
        ("depth", 0.1.into()),
        ("bevel", 0.02.into()),
        ("mirror", "xy".into()),
    ];
    go(&mut edit, "draw_cut", &cut).unwrap();
    let shape = shape(&edit);
    let gauge = Gauge::new(&shape);
    let mut probe = gauge.probe();
    for (at, is_cut) in [
        ([0.3, 0.3, 0.15], true),
        ([-0.3, 0.3, 0.15], true),
        ([-0.3, -0.3, 0.15], true),
        ([0.3, -0.3, 0.15], true),
        ([0.0, 0.3, 0.15], true),
        ([0.0, 0.0, 0.15], false),
        ([0.45, 0.3, 0.15], false),
    ] {
        assert_eq!(probe.value(at) > 0.0, is_cut, "{at:?}");
    }
    // the edges of each pocket go around it, with none across its middle
    let twin = Arc::new(Twin::new(&shape));
    let maker = NetMaker::new(&twin);
    let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
    let lines = net.edges.iter().map(|e| &e.line);
    let across = lines.filter(|line| line.iter().all(|p| p[0].abs() < 0.02 && p[2] > 0.0));
    assert_eq!(across.count(), 0);
}

/// A bridge joins a face with its own image, as it goes by the part that is seen.
#[test]
fn a_bridge_joins_both_halves() {
    let mut edit = plate();
    // a pad that stands on both halves
    let [at, turn] = there(&edit, [0.6, 0.1, 0.2]);
    let on = Value::List([face(&edit, [0.6, 0.1, 0.2]).write()].into());
    let all = [
        at,
        turn,
        ("on", on),
        ("size", [0.2, 0.2].into()),
        ("mode", "add".into()),
        ("depth", 0.1.into()),
    ];
    go(&mut edit, "draw_cut", &all).unwrap();
    let ends = [-0.6, 0.6].map(|x| face(&edit, [x, 0.1, 0.3]));
    let parts = Value::List(ends.iter().map(Anchor::write).collect());
    go(&mut edit, "bridge_faces", &[("parts", parts)]).unwrap();
    // one arch over the middle
    let [_, high] = shape(&edit).hold();
    assert!(high[2] > 0.6, "{high:?}");
}

/// A drawn face has no image across the planes of a cut, flat or pulled: flat it is no solid.
#[test]
fn a_drawn_face_is_not_mirrored_with_the_cutter() {
    let mut edit = plate();
    let [at, turn] = there(&edit, [0.5, 0.2, 0.2]);
    let on = Value::List([face(&edit, [0.5, 0.2, 0.2]).write()].into());
    let all = [
        at,
        turn,
        ("on", on),
        ("size", [0.2, 0.2].into()),
        ("mode", "face".into()),
        ("mirror", "y".into()),
    ];
    go(&mut edit, "draw_cut", &all).unwrap();
    let step = edit.state.nodes[0].clone();
    let all = [
        ("node", Value::Text(step)),
        ("param", "height".into()),
        ("value", (-0.1).into()),
    ];
    go(&mut edit, "set_node_param", &all).unwrap();
    let shape = shape(&edit);
    let gauge = Gauge::new(&shape);
    let mut probe = gauge.probe();
    // the part's own mirror still has it on both sides
    for (at, is_cut) in [
        ([0.5, 0.2, 0.15], true),
        ([-0.5, 0.2, 0.15], true),
        ([0.5, -0.2, 0.15], false),
    ] {
        assert_eq!(probe.value(at) > 0.0, is_cut, "{at:?}");
    }
}

/// Has the shapes worked out as the 3D view does, and waits for all that was asked for.
fn shown(desk: &Desk, version: u64) {
    let began = std::time::Instant::now();
    let wait = |ready: &dyn Fn() -> bool| {
        while !ready() {
            assert!(began.elapsed().as_secs() < 30, "it does not end");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    wait(&|| !desk.behind());
    let scene = desk.now().scene.clone();
    let of: Vec<_> = scene.objects().iter().map(|(_, o)| want(o.node().unwrap())).collect();
    desk.engine()
        .want("view", version, &scene, desk.time(&scene), Urgency::Hand, move |_| of);
    wait(&|| !desk.behind() && desk.jobs().now().is_empty());
}

/// A mirrored plate with a cut on the side that is an image, as the view has it. Gives the cut too.
fn slab() -> (Desk, Name) {
    let desk = Desk::open(|| {});
    desk.run("add_object", [("type", "field_box".into())]);
    shown(&desk, 1);
    let now = desk.now();
    let object = now.active.clone().unwrap();
    let step = now.scene.objects().get(&object).unwrap().node().unwrap().clone();
    let size = [
        ("node", Value::Text(step)),
        ("param", "size".into()),
        ("value", [2.0, 1.2, 0.5].into()),
    ];
    desk.run("set_node_param", size);
    desk.run(
        "set_object_param",
        [
            ("object", Value::Text(object)),
            ("param", "location".into()),
            ("value", [0.0; 3].into()),
        ],
    );
    desk.run("mirror_part", []);
    shown(&desk, 2);
    let edit = Edit::new(State::clone(&desk.now()));
    let on = face(&edit, [-0.6, -0.4, 0.25]);
    let cut = [
        ("location", [-0.6, -0.4, 0.25].into()),
        ("on", Value::List([on.write()].into())),
        ("size", [0.12, 0.08].into()),
        ("depth", 0.1.into()),
    ];
    desk.run("draw_cut", cut);
    shown(&desk, 3);
    let cut = desk.now().nodes[0].clone();
    (desk, cut)
}

/// The mirror is the last step before and after, so the view's shape still had the copies that were just taken back: they were walked
/// round, or left free, as if they were holes of the face.
#[test]
fn a_line_goes_along_the_part_as_it_is_and_not_as_the_view_still_has_it() {
    let all = [
        // round the whole of it, without the corner where the next one has no room
        ("pattern_along", false, ([8, 6], 4)),
        ("pattern_over", false, ([8, 8], 5)),
        // along the far edge, where the first one is, and on the face that it is on, though another one has this edge too
        ("pattern_along", true, ([8, 0], 1)),
    ];
    for (way, picks, wants) in all {
        let (desk, cut) = slab();
        desk.run("pattern", [("count", 2.into()), ("spacing", 0.25.into())]);
        shown(&desk, 4);
        desk.run("undo", []);
        if picks {
            let edit = Edit::new(State::clone(&desk.now()));
            let far = edge(&edit, [-0.5, 0.6, 0.25]);
            desk.run("select_parts", [("parts", Value::List([far.write()].into()))]);
            desk.run("select_nodes", [("nodes", Value::Text(cut.clone()))]);
        }
        let (nodes, apart) = (("nodes", Value::Text(cut)), ("spacing", 0.25.into()));
        match way {
            "pattern_over" => desk.run(way, [nodes, apart, ("row_spacing", 0.2.into())]),
            _ => desk.run(way, [nodes, apart]),
        };
        shown(&desk, 5);
        let edit = Edit::new(State::clone(&desk.now()));
        let scene = &edit.state.scene;
        let (_, made) = scene.nodes().iter().find(|(_, n)| &*n.kind == "pattern").unwrap();
        let center = made.setting("center").and_then(Value::numbers::<3>).unwrap();
        assert_eq!(center[2], 0.25, "{way} {picks}: it is on the top");
        let shape = shape(&edit);
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        // how many holes lie along X here, and how many along Y
        let mut holes = |place: &dyn Fn(f64) -> V3| {
            let free: Vec<bool> = (-500..=500)
                .map(|i| probe.value(place(f64::from(i) * 0.002)) > 0.0)
                .collect();
            free.windows(2).filter(|two| !two[0] && two[1]).count()
        };
        let rows = [-0.4, 0.4].map(|y| holes(&|x| [x, y, 0.22]));
        let column = holes(&|y| [-0.83, 0.59 * y, 0.22]);
        assert_eq!((rows, column), wants, "{way}, an edge is picked: {picks}");
    }
}

/// What is asked about a part that is changed before the view has it never comes, instead of much later and into another scene.
#[test]
fn copies_along_a_line_do_not_come_late_to_a_part_that_was_changed() {
    let (desk, cut) = slab();
    let deep = |by: f64| {
        let node = ("node", Value::Text(cut.clone()));
        desk.run(
            "set_node_param",
            [node, ("param", "depth".into()), ("value", by.into())],
        );
    };
    deep(0.2);
    desk.run(
        "pattern_along",
        [("nodes", Value::Text(cut.clone())), ("spacing", 0.25.into())],
    );
    deep(0.3);
    let began = std::time::Instant::now();
    while desk.behind() || !desk.jobs().now().is_empty() {
        assert!(
            began.elapsed().as_secs() < 10,
            "it still waits for a shape that never comes"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(desk.now().scene.nodes().iter().all(|(_, n)| &*n.kind != "pattern"));
    let said = desk.notice().unwrap();
    assert!(said.bad && said.text.contains("was changed"), "{}", said.text);
}

/// A screw held by the image that a mirror makes of it goes there as the hand does, and the one it is an image of the other way.
#[test]
fn a_screw_held_in_its_image_goes_with_the_hand() {
    let mut edit = plate();
    let mut put = there(&edit, TOP).to_vec();
    put.extend([
        ("on", Value::List([face(&edit, TOP).write()].into())),
        ("what", "screw".into()),
        ("size", "own".into()),
        ("diameter", 0.1.into()),
    ]);
    go(&mut edit, "put_hardware", &put).unwrap();
    // on the head, beside the socket in its middle
    let image = [-TOP[0], TOP[1] + 0.065, 0.3];
    let over = |edit: &Edit, [x, y, z]: V3| Gauge::new(&shape(edit)).probe().value([x, y, z]) < 0.0;
    assert!(over(&edit, [image[0], image[1], 0.25]), "no screw is there");
    let held = face(&edit, [image[0], image[1], 0.3]);
    let world = edit.world(&object(&edit));
    let by = orrastra_scene::way(&world.turn, [0.2, 0.15, 0.0]);
    let parts = Value::List([held.write()].into());
    go(&mut edit, "move_on_face", &[("by", by.into()), ("parts", parts)]).unwrap();
    for side in [1.0, -1.0] {
        assert!(over(&edit, [side * (image[0] + 0.2), image[1] + 0.15, 0.25]), "{side}");
        assert!(!over(&edit, [side * image[0], image[1], 0.25]), "{side}");
    }
}
