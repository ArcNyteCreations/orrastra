// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes along with a face or a hole stays on it, whatever the steps of that shape do.

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, Name, Scene, V3, Value, minus};

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

fn tries<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, Value); N]) -> Result<(), String> {
    let args = command(id).unwrap().ready(&args(all));
    change(edit, id, &args).map_err(|e| format!("{id}: {e:#}"))
}

fn go<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, Value); N]) {
    tries(edit, id, all).unwrap();
}

fn list(ids: &[&Name]) -> Value {
    Value::List(ids.iter().map(|i| Value::Text((*i).clone())).collect())
}

fn node(edit: &Edit, object: &Name) -> Name {
    edit.object(object).unwrap().node().unwrap().clone()
}

/// A face of a step, at a place that the step has in its own axes.
fn face(object: &Name, step: &Name, side: &str, rest: V3) -> Value {
    let text = format!(
        r#"{{"object": "{object}", "kind": "face", "of": [{{"shape": "{step}", "face": "{side}"}}], "rest": {rest:?}, "at": {rest:?}}}"#
    );
    Value::List([Value::read(&text).unwrap()].into())
}

fn frame_at(scene: &Scene, object: &Name, frame: f64) -> Matrix {
    let time = Time {
        frame,
        ..Time::first(scene)
    };
    places(scene, time).frame(object).unwrap()
}

#[track_caller]
fn stands(edit: &Edit, object: &Name, at: V3) {
    let now = frame_at(&edit.state.scene, object, 0.0).at;
    let off = minus(now, at).iter().map(|x| x * x).sum::<f64>().sqrt();
    assert!(off < 1e-6, "{now:?}, not {at:?}");
}

fn says(edit: &Edit, object: &Name, what: &str, name: &str) -> bool {
    let all = edit.object(object).unwrap();
    all.all().map(what).unwrap().get(name) == Some(&Value::Bool(true))
}

fn sets(edit: &mut Edit, node: &Name, param: &str, value: Value) {
    let node = Value::Text(node.clone());
    go(
        edit,
        "set_node_param",
        [("node", node), ("param", param.into()), ("value", value)],
    );
}

/// A plate of 2 by 2 by 1 m with its middle 5 m along X, a hole through it 0.5 m beside that, a peg in the hole, and a bolt on top.
struct Plate {
    edit: Edit,
    plate: Name,
    /// The step that is the plate, and the one that is the hole.
    solid: Name,
    hole: Name,
    peg: Name,
    bolt: Name,
}

fn plate() -> Plate {
    let mut edit = Edit::new(State::default());
    let e = &mut edit;
    go(e, "add_object", [("type", "field_box".into())]);
    let plate = e.state.active.clone().unwrap();
    let solid = node(e, &plate);
    sets(e, &solid, "size", [2.0, 2.0, 1.0].into());
    sets(e, &solid, "center", [0.0; 3].into());
    // a new box stands on the ground
    go(e, "move", [("by", [5.0, 0.0, -0.5].into())]);
    let under = face(&plate, &solid, "+z", [0.5, 0.0, 0.5]);
    go(
        e,
        "draw_cut",
        [
            ("on", under),
            ("location", [5.5, 0.0, 0.5].into()),
            ("shape", "circle".into()),
            ("size", [0.4, 0.4].into()),
            ("depth", 2.0.into()),
        ],
    );
    let hole = node(e, &plate);
    let mut add = |at: V3| {
        go(e, "add_empty", []);
        let new = e.state.active.clone().unwrap();
        go(e, "move", [("by", at.into())]);
        new
    };
    let peg = add([5.5, 0.0, 0.7]);
    let bolt = add([4.5, 0.5, 0.5]);
    let wall = face(&plate, &hole, "wall", [0.2, 0.0, 0.0]);
    let top = face(&plate, &solid, "+z", [-0.5, 0.5, 0.5]);
    go(&mut edit, "follow_part", [("objects", list(&[&peg])), ("parts", wall)]);
    go(&mut edit, "follow_part", [("objects", list(&[&bolt])), ("parts", top)]);
    stands(&edit, &peg, [5.5, 0.0, 0.7]);
    stands(&edit, &bolt, [4.5, 0.5, 0.5]);
    Plate {
        edit,
        plate,
        solid,
        hole,
        peg,
        bolt,
    }
}

#[test]
fn a_thing_stays_on_its_face_and_in_its_hole() {
    let p = &mut plate();
    let e = &mut p.edit;
    // a wider hole keeps its middle, and what stands in it stays there
    sets(e, &p.hole, "size", [0.6, 0.6].into());
    stands(e, &p.peg, [5.5, 0.0, 0.7]);
    // a thicker plate lifts both
    sets(e, &p.solid, "size", [2.0, 2.0, 1.4].into());
    stands(e, &p.bolt, [4.5, 0.5, 0.7]);
    stands(e, &p.peg, [5.5, 0.0, 0.9]);
    // and they go along with the plate itself, and can be moved by hand
    go(
        e,
        "rotate",
        [("objects", list(&[&p.plate])), ("by", [0.0, 0.0, 90.0].into())],
    );
    stands(e, &p.bolt, [4.5, -0.5, 0.7]);
    go(
        e,
        "move",
        [("objects", list(&[&p.bolt])), ("by", [0.0, 0.0, 0.1].into())],
    );
    sets(e, &p.solid, "size", [2.0, 2.0, 1.0].into());
    stands(e, &p.bolt, [4.5, -0.5, 0.6]);

    // what they say is in the file
    let scene = Scene::read(&e.state.scene.write()).unwrap();
    assert_eq!(scene.write(), e.state.scene.write());
    let mut again = Edit::new(State {
        scene,
        ..e.state.clone()
    });
    sets(&mut again, &p.solid, "size", [2.0, 2.0, 2.0].into());
    stands(&again, &p.bolt, [4.5, -0.5, 1.1]);

    // the hole goes: the peg stays where it was, and says so. It comes back: the peg goes along again
    let (peg, wired) = (frame_at(&e.state.scene, &p.peg, 0.0).at, e.state.clone());
    let refused = tries(
        e,
        "parent",
        [("objects", list(&[&p.plate])), ("to", Value::Text(p.peg.clone()))],
    );
    assert!(refused.unwrap_err().contains("goes by it already"));
    go(e, "delete_nodes", [("nodes", list(&[&p.hole]))]);
    stands(e, &p.peg, peg);
    assert!(says(e, &p.peg, "parent_part", "lost") && !says(e, &p.bolt, "parent_part", "lost"));
    sets(e, &p.solid, "size", [2.0, 2.0, 1.2].into());
    stands(e, &p.peg, peg);
    stands(e, &p.bolt, [4.5, -0.5, 0.7]);
    *e = Edit::new(wired);
    assert!(!says(e, &p.peg, "parent_part", "lost"));

    // a cut where the bolt sits: the bolt goes on with the face, and says so
    let mut cut = Edit::new(e.state.clone());
    go(
        &mut cut,
        "draw_cut",
        [
            ("objects", list(&[&p.plate])),
            ("location", [4.5, -0.5, 0.5].into()),
            ("shape", "circle".into()),
            ("size", [0.3, 0.3].into()),
            ("depth", 0.2.into()),
        ],
    );
    assert!(says(&cut, &p.bolt, "parent_part", "covered") && !says(&cut, &p.peg, "parent_part", "covered"));
    sets(&mut cut, &p.solid, "size", [2.0, 2.0, 1.2].into());
    stands(&cut, &p.bolt, [4.5, -0.5, 0.7]);

    // let go, nothing moves and nothing follows
    go(e, "clear_parent", [("objects", list(&[&p.bolt]))]);
    sets(e, &p.solid, "size", [2.0, 2.0, 3.0].into());
    stands(e, &p.bolt, [4.5, -0.5, 0.6]);
}

/// The tools that make another shape of the same thing: nothing that hangs on it jumps, and it goes on hanging there.
#[test]
fn copies_joined_and_applied_shapes_keep_what_hangs_on_them() {
    let p = &mut plate();
    let start = p.edit.state.clone();
    let both = [&p.plate, &p.bolt];

    // a copy of the two hangs on the copy
    let mut e = Edit::new(start.clone());
    go(&mut e, "duplicate", [("objects", list(&both))]);
    let new: Vec<Name> = e.state.picked.to_vec();
    let is_bolt = |e: &Edit, o: &Name| e.object(o).unwrap().node().is_none();
    let (bolt, plate) = (
        new.iter().find(|o| is_bolt(&e, o)).unwrap().clone(),
        new.iter().find(|o| !is_bolt(&e, o)).unwrap().clone(),
    );
    let was = frame_at(&e.state.scene, &bolt, 0.0).at;
    let solid = e.state.scene.wires_in(&node(&e, &plate)).next().unwrap().from.clone();
    assert_ne!(solid, p.solid);
    sets(&mut e, &solid, "size", [2.0, 2.0, 2.0].into());
    stands(&e, &bolt, [was[0], was[1], was[2] + 0.5]);
    stands(&e, &p.bolt, [4.5, 0.5, 0.5]);

    // also when it is pasted into another scene
    let piece = start.scene.piece(&[p.plate.clone(), p.bolt.clone()], &[], &[]);
    let mut e = Edit::new(State::default());
    go(&mut e, "paste", [("piece", piece.write().as_str().into())]);
    let all: Vec<Name> = e.state.scene.objects().iter().map(|(id, _)| id.clone()).collect();
    let bolt = all.iter().find(|o| is_bolt(&e, o)).unwrap();
    let plate = all.iter().find(|o| !is_bolt(&e, o)).unwrap();
    let was = frame_at(&e.state.scene, bolt, 0.0).at;
    let solid = e.state.scene.wires_in(&node(&e, plate)).next().unwrap().from.clone();
    sets(&mut e, &solid, "size", [2.0, 2.0, 2.0].into());
    stands(&e, bolt, [was[0], was[1], was[2] + 0.5]);

    // scale that goes into the shape
    for scale in [[2.0, 2.0, 2.0], [1.0, 3.0, 0.5]] {
        let mut e = Edit::new(start.clone());
        go(&mut e, "scale", [("objects", list(&[&p.plate])), ("by", scale.into())]);
        let [bolt, peg] = [&p.bolt, &p.peg].map(|o| frame_at(&e.state.scene, o, 0.0));
        go(&mut e, "apply_scale", [("objects", list(&[&p.plate]))]);
        for (o, was) in [(&p.bolt, bolt), (&p.peg, peg)] {
            assert!(frame_at(&e.state.scene, o, 0.0).same(&was, 1.0), "{scale:?}");
            assert!(!says(&e, o, "parent_part", "lost"));
        }
        sets(&mut e, &p.hole, "size", [0.1, 0.1].into());
        stands(&e, &p.peg, peg.at);
    }

    // joined to another shape, which stands elsewhere
    let mut e = Edit::new(start);
    go(&mut e, "add_object", [("type", "field_box".into())]);
    let other = e.state.active.clone().unwrap();
    go(&mut e, "move", [("by", [5.0, 3.0, 0.0].into())]);
    go(&mut e, "rotate", [("by", [0.0, 0.0, 30.0].into())]);
    go(&mut e, "select", [("objects", list(&[&p.plate, &other]))]);
    go(&mut e, "join", []);
    assert!(e.state.scene.objects().get(&p.plate).is_none());
    stands(&e, &p.bolt, [4.5, 0.5, 0.5]);
    assert_eq!(e.object(&p.bolt).unwrap().parent(), Some(&other));
    assert!(!says(&e, &p.bolt, "parent_part", "lost"));
    sets(&mut e, &p.solid, "size", [2.0, 2.0, 1.4].into());
    stands(&e, &p.bolt, [4.5, 0.5, 0.7]);
}

/// Keys on a size: it goes along while the scene plays, and whoever draws it knows that it moves.
#[test]
fn a_thing_goes_along_with_a_size_that_has_keys() {
    let p = &mut plate();
    let e = &mut p.edit;
    let key = |frame: f64, tall: f64| {
        let what = [("node", Value::Text(p.solid.clone())), ("param", "size".into())];
        let [a, b] = what;
        [a, b, ("frame", frame.into()), ("value", [2.0, 2.0, tall].into())]
    };
    assert!(!e.state.scene.movers().contains(&p.bolt));
    go(e, "set_key", key(0.0, 1.0));
    go(e, "set_key", key(10.0, 3.0));
    assert!(e.state.scene.movers().contains(&p.bolt));
    for (frame, tall) in [(0.0, 1.0), (10.0, 3.0), (20.0, 3.0)] {
        let at = frame_at(&e.state.scene, &p.bolt, frame).at;
        assert!((at[2] - 0.5 * tall).abs() < 1e-6, "{frame}: {at:?}");
    }
}

#[test]
fn an_origin_follows_its_face_and_the_shape_stays() {
    let p = &mut plate();
    let e = &mut p.edit;
    let top = face(&p.plate, &p.solid, "+z", [0.0, 0.0, 0.5]);
    let click = [
        ("objects", list(&[&p.plate])),
        ("at", [5.0, 0.0, 0.5].into()),
        ("parts", top),
        ("follow", true.into()),
    ];
    go(e, "set_origin", click);
    stands(e, &p.plate, [5.0, 0.0, 0.5]);
    let shape = |e: &Edit| {
        places(&e.state.scene, Time::first(&e.state.scene))
            .world(&p.plate)
            .unwrap()
    };
    let was = shape(e);
    sets(e, &p.solid, "size", [2.0, 2.0, 2.0].into());
    stands(e, &p.plate, [5.0, 0.0, 1.0]);
    stands(e, &p.bolt, [4.5, 0.5, 1.0]);
    assert!(shape(e).same(&was, 1.0));
    // put elsewhere by hand, it follows no more
    go(e, "origin_to_geometry", [("objects", list(&[&p.plate]))]);
    let at = frame_at(&e.state.scene, &p.plate, 0.0).at;
    sets(e, &p.solid, "size", [2.0, 2.0, 1.0].into());
    stands(e, &p.plate, at);
}
