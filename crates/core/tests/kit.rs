// SPDX-License-Identifier: GPL-3.0-or-later
//! Kit pieces: a part is kept with its picture, put on faces of another scene as one step each, and swapped.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Args, Desk, Edit, Folders, KitPiece, Start, State, change, command};
use orrastra_field::{Gauge, Shape};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time};
use orrastra_scene::{Name, Scene, Value};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn until<T>(desk: &Desk, what: impl Fn() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(got) = what() {
            return got;
        }
        let late = began.elapsed() > Duration::from_secs(30);
        assert!(!late, "it never came; notice: {:?}", desk.notice());
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn told(desk: &Desk, words: &str) {
    until(desk, || desk.notice().filter(|n| n.text.contains(words)));
}

/// A block of 40 x 20 x 10 mm made of steel, and beside it what cuts a pocket of 20 x 10 mm, 5 mm deep. They lie on their side, away from
/// the middle, and the block is a child that is twice as large as it says. The third is a knob that was cut with another object.
const PARTS: &str = r#"{"graph": {
    "nodes": {
        "box": {"type": "field_box", "params": {"size": [0.02, 0.01, 0.005]}},
        "pocket box": {"type": "field_box", "params": {"size": [0.02, 0.01, 0.005]}},
        "knob rod": {"type": "field_cylinder", "params": {"radius": 0.01, "height": 0.02}},
        "hole rod": {"type": "field_cylinder", "params": {"radius": 0.005, "height": 0.1}},
        "reads": {"type": "object_shape", "params": {"object": "drill", "from": "knob"}},
        "drilled": {"type": "field_boolean", "params": {"mode": "subtract"}}},
    "links": [
        {"from": "knob rod", "out": "field", "to": "drilled", "in": "a"},
        {"from": "reads", "out": "field", "to": "drilled", "in": "b"}],
    "materials": {"steel": {"label": "Steel", "metallic": 1.0}},
    "objects": {
        "holder": {"label": "Holder", "location": [1.0, 2.0, 3.0], "scale": [2.0, 2.0, 2.0]},
        "block": {"label": "Block", "node": "box", "parent": "holder", "location": [0.0, 0.0, 0.0], "material": "steel"},
        "pocket": {"label": "Pocket", "node": "pocket box", "location": [1.06, 2.0, 2.9925], "render": false},
        "knob": {"label": "Knob", "node": "drilled", "location": [0.0, 5.0, 0.0]},
        "drill": {"label": "Drill", "node": "hole rod", "location": [0.0, 5.0, 0.0], "render": false}}}}"#;

fn change_by<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, Value); N]) {
    let all: Args = all.into_iter().map(|(n, v)| (n.into(), v)).collect();
    let ready = command(id).unwrap().ready(&all);
    change(edit, id, &ready).unwrap_or_else(|e| panic!("{id}: {e:#}"));
}

fn shape(works: &Works, edit: &Edit, object: &str) -> Arc<Shape> {
    let node = edit.object(object).unwrap().node().unwrap().clone();
    let results = works.ask(&edit.state.scene, vec![want(&node)], Urgency::View);
    let outcome = &results.all[&want(&node)];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

/// In millimeters, seen from above.
#[track_caller]
fn height(shape: &Arc<Shape>, [x, y]: [f64; 2], want: f64) {
    let met = Gauge::new(shape)
        .probe()
        .crossings([x * 1e-3, y * 1e-3, 0.1], [0.0, 0.0, -1.0], 0.2, 1e-9);
    let met = met.first().map_or(f64::NAN, |far| 100.0 - far * 1e3);
    assert!((met - want).abs() < 1e-2, "{met}, not {want}, at {x} {y}");
}

#[test]
fn a_part_is_kept_put_on_faces_and_swapped() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        person: folder.path().join("home"),
        local: folder.path().join("here"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || ());
    let file = folder.path().join("parts.orrastra");
    std::fs::write(&file, PARTS).unwrap();
    desk.run("load_scene", [("path", file.to_string_lossy().as_ref().into())]);
    let now = until(&desk, || Some(desk.now()).filter(|s| s.scene.objects().len() == 5));
    let all = ["box", "pocket box", "drilled"].map(want).to_vec();
    desk.engine().want(
        "view",
        1,
        &now.scene,
        Time::first(&now.scene),
        Urgency::Hand,
        move |_| all,
    );
    until(&desk, || desk.engine().results("view").done.then_some(()));

    let keep =
        |objects: &str, name: &str| desk.run("keep_kit_piece", [("objects", objects.into()), ("name", name.into())]);
    keep("Block, Pocket", "Vent");
    told(&desk, "Vent is among your kit pieces");
    keep("Knob", "Knob");
    told(&desk, "Knob is among");
    keep("Knob", "Vent");
    told(&desk, "already");
    keep("Knob", "a/b");
    told(&desk, "can't have / in it");
    let kept = || desk.home().unwrap().kit();
    let names = |all: &[KitPiece]| all.iter().map(|p| p.name.to_string()).collect::<Vec<_>>();
    assert_eq!(names(&kept()), ["Knob", "Vent"]);
    // the scene itself is as it was
    assert!(!desk.now().changed());
    let [knob, vent] = &kept()[..] else { unreachable!() };
    // its picture shows the piece, its part, and nothing around
    let mut png = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(vent.picture_path()).unwrap(),
    ))
    .read_info()
    .unwrap();
    let mut pixels = vec![0; png.output_buffer_size().unwrap()];
    png.next_frame(&mut pixels).unwrap();
    let many = |is: fn(&[u8]) -> bool| pixels.chunks(4).filter(|p| is(p)).count();
    let (clear, piece) = (
        many(|p| p[3] == 0),
        many(|p| p[3] == 255 && p[0] > p[2].saturating_add(40)),
    );
    assert!(clear > 5000 && piece > 1500, "{clear} {piece}");

    // on a plate of 200 x 200 x 20 mm that is half as large as it says, in another scene
    let works = Works::new(2, 1 << 30, &[]);
    let mut edit = Edit::new(State::default());
    change_by(&mut edit, "add_object", [("type", "field_box".into())]);
    let plate = edit.state.active.clone().unwrap();
    let step = edit.object(&plate).unwrap().node().unwrap().clone();
    let node = |param: &str, value: Value| {
        [
            ("node", Value::Text(step.clone())),
            ("param", param.into()),
            ("value", value),
        ]
    };
    change_by(&mut edit, "set_node_param", node("size", [0.4, 0.4, 0.04].into()));
    for (param, value) in [("location", [0.0; 3]), ("scale", [0.5; 3])] {
        let all = [
            ("object", Value::Text(plate.clone())),
            ("param", param.into()),
            ("value", value.into()),
        ];
        change_by(&mut edit, "set_object_param", all);
    }
    let text = |piece: &KitPiece| Value::Text(piece.read().unwrap());
    let put = |edit: &mut Edit, piece: &KitPiece, x: f64, turn: f64| {
        let all = [
            ("location", [x, 0.0, 0.01].into()),
            ("piece", text(piece)),
            ("called", Value::Text(piece.name.clone())),
            ("turn", turn.into()),
        ];
        change_by(edit, "put_kit_piece", all);
        edit.state.nodes[0].clone()
    };
    let first = put(&mut edit, vent, -0.05, 0.0);
    let bare = |shape: &Arc<Shape>, at: [f64; 2], height_in_the_world: f64| {
        height(shape, at.map(|x| 2.0 * x), 2.0 * height_in_the_world)
    };
    let now = shape(&works, &edit, &plate);
    bare(&now, [-50.0, 0.0], 20.0);
    bare(&now, [-31.0, 9.0], 20.0);
    bare(&now, [-29.0, 0.0], 10.0);
    bare(&now, [10.0, 0.0], 5.0);
    // the block is of steel, and the plate is not
    let gauge = Gauge::new(&now);
    let made_of: Vec<&str> = gauge.materials().iter().map(|m| &*m.name).collect();
    assert_eq!(made_of, ["steel"]);

    // one more is the same type of node, and is turned the other way
    let second = put(&mut edit, vent, 0.05, 90.0);
    let scene = &edit.state.scene;
    assert_eq!(scene.assets().len(), 1);
    assert_eq!([&first, &second].map(|n| scene.title(n)), ["Vent", "Vent.001"]);
    assert_eq!(scene.materials().len(), State::default().scene.materials().len() + 1);
    bare(&shape(&works, &edit, &plate), [50.0, 60.0], 5.0);

    // another takes its place, hole and all, and what the first was made of is gone
    edit.state.nodes = [first.clone()].into();
    change_by(
        &mut edit,
        "swap_kit_piece",
        [("piece", text(knob)), ("called", "Knob".into())],
    );
    let now = shape(&works, &edit, &plate);
    bare(&now, [-43.0, 0.0], 30.0);
    bare(&now, [-50.0, 0.0], 10.0);
    bare(&now, [10.0, 0.0], 10.0);
    bare(&now, [50.0, 60.0], 5.0);
    let of_kit = |scene: &Scene| {
        scene
            .nodes()
            .iter()
            .filter(|(_, n)| n.kind.starts_with("asset."))
            .count()
    };
    assert_eq!(of_kit(&edit.state.scene), 2);
    assert_eq!(edit.state.scene.title(&first), "Knob");

    // saved and opened it is the same
    let again = Scene::read(&edit.state.scene.write()).unwrap();
    edit = Edit::new(State {
        scene: again,
        ..State::default()
    });
    bare(&shape(&works, &edit, &plate), [-43.0, 0.0], 30.0);

    // it is done again in a row like any other step, hole and all
    let row = [
        ("nodes", Value::Text(first.clone())),
        ("object", Value::Text(plate.clone())),
        ("count", 2.into()),
        ("spacing", 0.05.into()),
    ];
    change_by(&mut edit, "pattern", row);
    let now = shape(&works, &edit, &plate);
    bare(&now, [7.0, 0.0], 30.0);
    bare(&now, [0.0, 0.0], 10.0);

    // taken out of the box its file is still there
    desk.run("forget_kit_piece", [("name", "Vent".into())]);
    until(&desk, || (names(&kept()) == ["Knob"]).then_some(()));
    assert!(folder.path().join("home/kit/removed/Vent.orrastra").is_file());
}

#[test]
fn a_piece_in_a_mirrored_part_is_as_it_was_kept() {
    // a wedge, which a mirror would show: higher where X is above 0
    let piece = r#"{"graph": {"nodes": {
        "a": {"type": "field_box", "params": {"size": [0.02, 0.02, 0.01], "center": [0.01, 0, 0.005]}},
        "b": {"type": "field_box", "params": {"size": [0.02, 0.02, 0.005], "center": [-0.01, 0, 0.0025]}}},
        "objects": {"a": {"node": "a"}, "b": {"node": "b"}}}}"#;
    let works = Works::new(2, 1 << 30, &[]);
    let mut edit = Edit::new(State::default());
    change_by(&mut edit, "add_object", [("type", "field_box".into())]);
    let plate: Name = edit.state.active.clone().unwrap();
    let step = edit.object(&plate).unwrap().node().unwrap().clone();
    let size = [
        ("node", Value::Text(step)),
        ("param", "size".into()),
        ("value", [0.2, 0.2, 0.02].into()),
    ];
    change_by(&mut edit, "set_node_param", size);
    for (param, value) in [("location", [0.0; 3]), ("scale", [-1.0, 1.0, 1.0])] {
        let all = [
            ("object", Value::Text(plate.clone())),
            ("param", param.into()),
            ("value", value.into()),
        ];
        change_by(&mut edit, "set_object_param", all);
    }
    change_by(
        &mut edit,
        "put_kit_piece",
        [("location", [0.05, 0.0, 0.01].into()), ("piece", piece.into())],
    );
    let now = shape(&works, &edit, &plate);
    // the world sees X the other way round than the plate
    height(&now, [-60.0, 0.0], 20.0);
    height(&now, [-40.0, 0.0], 15.0);
    assert_eq!(edit.state.scene.objects().len(), 1);
}
