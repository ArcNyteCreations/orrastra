// SPDX-License-Identifier: GPL-3.0-or-later
//! The commands of the node editor: a graph changes as a person expects, and gives what it gave.

use orrastra_core::{Adding, Args, Canvas, CardKind, Edit, Jobs, State, Urgency, adding, change, command};
use orrastra_scene::{Name, Scene, Value};
use orrastra_store::Budget;

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

/// Two boxes, joined, turned into triangles and moved; two objects show it.
fn scene() -> Edit {
    let node = |id: &str, kind: &str, x: i32, params: &str| {
        format!(r#""{id}": {{"type": "{kind}", "version": 1, "params": {{{params}}}, "pos": [{x}, 0]}}"#)
    };
    let link = |from, out, to, into| format!(r#"{{"from": "{from}", "out": "{out}", "to": "{to}", "in": "{into}"}}"#);
    let nodes = [
        node("one", "field_box", 0, ""),
        node("two", "field_sphere", 0, r#""radius": 0.7"#),
        node("join", "field_boolean", 200, r#""mode": "subtract""#),
        node("mesh", "field_to_mesh", 400, ""),
        node("last", "transform_geometry", 600, ""),
    ];
    let links = [
        link("one", "field", "join", "a"),
        link("two", "field", "join", "b"),
        link("join", "field", "mesh", "field"),
        link("mesh", "geometry", "last", "geometry"),
    ];
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{"nodes": {{{}}}, "links": [{}],
        "objects": {{"Thing": {{"node": "last"}}}}}}}}"#,
        nodes.join(","),
        links.join(",")
    );
    Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    })
}

fn go(edit: &mut Edit, id: &str, given: Args) {
    let given = command(id).unwrap().ready(&given);
    if let Err(e) = change(edit, id, &given) {
        panic!("{id}: {e:#}");
    }
}

/// On a copy, as the desk does it: what fails changes nothing.
fn refused(edit: &Edit, id: &str, given: Args) -> String {
    let given = command(id).unwrap().ready(&given);
    format!(
        "{:#}",
        change(&mut Edit::new(edit.state.clone()), id, &given).expect_err("this can't be done")
    )
}

fn wires(edit: &Edit) -> Vec<String> {
    let one = |w: &std::sync::Arc<orrastra_scene::Wire>| {
        let title = |id: &str| edit.state.scene.title(id);
        format!("{}.{} {}.{}", title(&w.from), w.out, title(&w.to), w.into)
    };
    let mut all: Vec<String> = edit.state.scene.wires().map(one).collect();
    all.sort();
    all
}

fn canvas(edit: &Edit, group: Option<&Name>) -> Canvas {
    canvas_after(edit, group, &Canvas::default())
}

fn canvas_after(edit: &Edit, group: Option<&Name>, last: &Canvas) -> Canvas {
    let (jobs, (done, made)) = (Jobs::new(1, &Budget::new(1 << 30)), std::sync::mpsc::channel());
    let (scene, group, last) = (edit.state.scene.clone(), group.cloned(), last.clone());
    jobs.start(
        "canvas",
        "canvas",
        Urgency::Window,
        move |job| Canvas::of(&scene, 1, group.as_ref(), &last, job),
        move |canvas| done.send(canvas).unwrap(),
    );
    made.recv().unwrap().unwrap()
}

#[test]
fn a_group_changes_nothing_but_the_look() {
    let mut edit = scene();
    let before = edit.state.scene.clone();
    let wired = wires(&edit);
    go(
        &mut edit,
        "group_nodes",
        args([("nodes", "two,join".into()), ("label", "Both".into())]),
    );
    assert_eq!(wires(&edit), wired);
    let group = edit.state.nodes[0].clone();

    let top = canvas(&edit, None);
    let card = top.card(&group).unwrap();
    assert_eq!((card.kind, &*card.title), (CardKind::Group, "Both"));
    assert_eq!((card.inputs.len(), card.outputs.len(), top.cards.len()), (1, 1, 4));
    // the settings that were changed show on it
    let shown: Vec<_> = card.rows.iter().map(|r| (&*r.node, &*r.setting.id)).collect();
    assert_eq!(shown, [("two", "radius"), ("join", "mode")]);
    let inside = canvas(&edit, Some(&group));
    let kinds: Vec<_> = inside.cards.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [CardKind::Node, CardKind::Node, CardKind::Inputs, CardKind::Outputs]
    );
    assert_eq!((inside.wires.len(), &*inside.path[0].1), (3, "Both"));

    // in and out of it, and a group in itself is refused
    go(
        &mut edit,
        "put_in_group",
        args([("nodes", "one".into()), ("group", Value::Text(group.clone()))]),
    );
    assert!(canvas(&edit, None).card(&group).unwrap().inputs.is_empty());
    go(&mut edit, "group_nodes", args([("nodes", "one,two".into())]));
    let inner = Value::Text(edit.state.nodes[0].clone());
    let why = refused(
        &edit,
        "put_in_group",
        args([("nodes", Value::Text(group.clone())), ("group", inner.clone())]),
    );
    assert!(why.contains("into itself"), "{why}");
    go(&mut edit, "separate_nodes", args([("nodes", "one".into())]));
    go(&mut edit, "separate_nodes", args([("nodes", "one".into())]));
    go(&mut edit, "ungroup_nodes", args([("nodes", inner)]));
    go(&mut edit, "ungroup_nodes", args([("nodes", Value::Text(group))]));
    assert_eq!(before.write(), edit.state.scene.write(), "all is as it was");
}

#[test]
fn an_asset_opens_and_closes_and_all_its_nodes_follow() {
    let mut edit = scene();
    go(&mut edit, "group_nodes", args([("nodes", "two,join,mesh".into())]));
    go(&mut edit, "create_asset", args([("name", "Soft Join".into())]));
    let asset = edit.state.nodes[0].clone();
    assert_eq!(
        wires(&edit),
        [
            "Cube.field Soft Join.a",
            "Soft Join.geometry Transform Geometry.geometry"
        ]
    );
    let set = |edit: &mut Edit, id: &Name, x: f64| {
        go(
            edit,
            "set_node_param",
            args([
                ("node", Value::Text(id.clone())),
                ("param", "radius".into()),
                ("value", x.into()),
            ]),
        );
    };
    set(&mut edit, &asset, 0.4);
    go(&mut edit, "add_node", args([("type", "asset.soft_join".into())]));
    let other = edit.state.nodes[0].clone();
    set(&mut edit, &other, 0.3);
    let wired = wires(&edit);

    // opened: the nodes with what was set here, and it goes back as it was
    go(&mut edit, "edit_asset", args([("node", Value::Text(asset.clone()))]));
    let group = edit.state.nodes[0].clone();
    let sphere = |edit: &Edit| {
        let all = edit.state.scene.nodes_within(&group);
        all.into_iter()
            .find(|n| &*edit.state.scene.nodes().get(n).unwrap().kind == "field_sphere")
            .unwrap()
    };
    let radius = |edit: &Edit, id: &Name| edit.state.scene.nodes().get(id).unwrap().setting("radius").cloned();
    assert_eq!(radius(&edit, &sphere(&edit)), Some(0.4.into()));
    let opened = Edit::new(edit.state.clone());
    go(&mut edit, "finish_asset_edit", args([("back", true.into())]));
    assert_eq!(wires(&edit), wired);

    // changed and saved: a new version, for the other one too, and each keeps its settings
    let mut edit = opened;
    let inner = Value::Text(sphere(&edit));
    go(&mut edit, "delete_nodes", args([("nodes", inner)]));
    go(
        &mut edit,
        "finish_asset_edit",
        args([("group", Value::Text(group.clone()))]),
    );
    for id in [&asset, &other] {
        assert_eq!(edit.state.scene.nodes().get(id).unwrap().version(), 2);
    }
    assert_eq!(wires(&edit), wired);
    assert_eq!(radius(&edit, &other), Some(0.3.into()));
    let kind = edit.state.scene.kind_of("asset.soft_join").unwrap();
    assert!(kind.setting("radius").is_none() && kind.setting("mode").is_some());

    // not inside itself
    go(&mut edit, "edit_asset", args([("node", Value::Text(asset))]));
    let group = edit.state.nodes[0].clone();
    go(
        &mut edit,
        "put_in_group",
        args([("nodes", Value::Text(other)), ("group", Value::Text(group.clone()))]),
    );
    let why = refused(&edit, "finish_asset_edit", args([("group", Value::Text(group))]));
    assert!(why.contains("itself inside"), "{why}");
    // an asset from here is read by a new session just so
    let text = edit.state.scene.write();
    assert_eq!(Scene::read(&text).unwrap().write(), text);
}

#[test]
fn nodes_go_on_a_wire_and_off_again() {
    let mut edit = scene();
    let wired = wires(&edit);
    let on = |kind: &str| {
        args([
            ("type", kind.into()),
            ("source", "mesh".into()),
            ("output", "geometry".into()),
            ("target", "last".into()),
            ("input", "geometry".into()),
        ])
    };
    go(&mut edit, "add_node", on("transform_geometry"));
    let new = edit.state.nodes[0].clone();
    assert_eq!(wires(&edit).len(), wired.len() + 1);
    let x = |edit: &Edit, id: &str| edit.state.scene.nodes().get(id).unwrap().at()[0];
    assert!(
        x(&edit, "last") > x(&edit, &new) && x(&edit, &new) > x(&edit, "mesh"),
        "it makes room"
    );
    go(&mut edit, "dissolve_nodes", args([]));
    assert_eq!(wires(&edit), wired);
    let why = refused(&edit, "add_node", on("field_box"));
    assert!(why.contains("can't go on this wire"), "{why}");

    // another type keeps what fits
    let swap = |to: &str, node: &str| args([("nodes", node.into()), ("type", to.into())]);
    go(&mut edit, "swap_node", swap("field_box", "two"));
    assert_eq!(wires(&edit).len(), wired.len());

    // an object goes on with the step before; with none left it goes
    go(&mut edit, "delete_nodes", args([("nodes", "last".into())]));
    assert_eq!(
        edit.state.scene.objects().get("Thing").unwrap().node().map(|n| &**n),
        Some("mesh")
    );
    go(&mut edit, "delete_nodes", args([("nodes", "one,two,join,mesh".into())]));
    assert!(edit.state.scene.objects().is_empty() && edit.state.scene.nodes().is_empty());
}

#[test]
fn arranged_cards_lie_beside_each_other() {
    let mut edit = scene();
    go(&mut edit, "frame_nodes", args([("nodes", "one,two".into())]));
    let frame = edit.state.nodes[0].clone();
    for id in ["one", "two", "join", "mesh", "last"] {
        let mut node = edit.node(id).unwrap();
        node.put_at([0.0, 0.0]);
        edit.put_node(id, node);
    }
    edit.state.nodes = [].into();
    go(&mut edit, "arrange_nodes", args([]));
    let all = canvas(&edit, None);
    for (i, a) in all.cards.iter().enumerate() {
        for b in &all.cards[i + 1..] {
            let apart =
                |axis: usize, size: [f32; 2]| a.at[axis] + size[0] <= b.at[axis] || b.at[axis] + size[1] <= a.at[axis];
            assert!(
                apart(0, [a.width, b.width]) || apart(1, [a.height, b.height]),
                "{} on {}",
                a.id,
                b.id
            );
        }
    }
    for wire in all.wires.iter() {
        let way = all.way(wire);
        assert!(way[0][0] < way[1][0], "wires go to the right");
    }
    // the frame lies around its two, and takes them along
    let [x, y, w, h] = all.frames[0].area;
    let one = all.card("one").unwrap();
    assert!(x < one.at[0] && y < one.at[1] && x + w > one.at[0] + one.width && y + h > one.at[1] + one.height);
    let before = one.at;
    go(
        &mut edit,
        "move_nodes",
        args([("nodes", Value::Text(frame)), ("by", [10.0, 0.0, 0.0].into())]),
    );
    assert!(canvas(&edit, None).card("one").unwrap().at[0] > before[0]);
}

/// While a number is dragged only what changed is looked at. Whatever is done, that gives the canvas that looking at all gives.
#[test]
fn a_canvas_that_goes_on_from_the_last_is_the_same() {
    let mut edit = scene();
    let two = || Value::from("two");
    let set = |node: &str, param: &str, value: Value| {
        let all = [("node", node.into()), ("param", param.into()), ("value", value)];
        ("set_node_param", args(all))
    };
    let steps = [
        set("two", "radius", 0.8.into()),
        set("join", "mode", "union".into()),
        (
            "group_nodes",
            args([("nodes", "two,join".into()), ("label", "Both".into())]),
        ),
        set("two", "radius", 0.9.into()),
        set("one", "size", [1.0, 2.0, 3.0].into()),
        ("rename_nodes", args([("nodes", two()), ("label", "Ball".into())])),
        ("mute_nodes", args([("nodes", "join".into())])),
        (
            "move_nodes",
            args([("nodes", "last".into()), ("by", [30.0, 10.0, 0.0].into())]),
        ),
        ("detach_nodes", args([("nodes", "two".into())])),
        set("last", "translate", [1.0, 0.0, 0.0].into()),
        ("delete_nodes", args([("nodes", "one".into())])),
        set("last", "rotate", [0.0, 0.0, 9.0].into()),
    ];
    let shown = |c: &Canvas| {
        let wires: Vec<_> = c.wires.iter().map(|w| (w.from, w.to, &w.dots, &w.wire)).collect();
        let mut places: Vec<_> = c.places.iter().collect();
        places.sort();
        format!("{:#?}", (&c.path, &c.cards, places, wires, &c.frames, &c.notes))
    };
    let mut open: [Option<Name>; 2] = [None, None];
    let mut last = [canvas(&edit, None), canvas(&edit, None)];
    let mut quick = 0;
    for (i, (id, given)) in steps.into_iter().enumerate() {
        go(&mut edit, id, given);
        if id == "group_nodes" {
            open[1] = Some(edit.state.nodes[0].clone());
        }
        for (last, group) in last.iter_mut().zip(&open) {
            let new = canvas_after(&edit, group.as_ref(), last);
            assert_eq!(shown(&new), shown(&canvas(&edit, group.as_ref())), "step {i}, {id}");
            quick += usize::from(std::sync::Arc::ptr_eq(&new.wires, &last.wires));
            *last = new;
        }
    }
    assert!(quick >= 10, "{quick} times only what changed was looked at");
}

#[test]
fn a_bake_is_kept_for_what_is_left_and_freed_by_either_end() {
    let text = r#"{"format": "orrun", "version": 69, "graph": {"nodes": {
        "start": {"type": "sim_begin"}, "step": {"type": "particle_step"}, "end": {"type": "sim_end"}},
        "links": [{"from": "step", "out": "geometry", "to": "end", "in": "geometry"},
        {"from": "start", "out": "zone", "to": "end", "in": "zone"}]}}"#;
    let mut edit = Edit::new(State {
        scene: Scene::read(text).unwrap(),
        ..State::default()
    });
    let bakes = |ends: &[&str]| Value::Map(ends.iter().map(|end| ((*end).into(), "ab".into())).collect());
    let baked = |edit: &Edit| {
        edit.state
            .scene
            .nodes()
            .get("end")
            .unwrap()
            .all()
            .get("baked")
            .is_some()
    };
    refused(&edit, "keep_bakes", args([("bakes", bakes(&["gone"]))]));
    for by in ["start", "end"] {
        go(&mut edit, "keep_bakes", args([("bakes", bakes(&["gone", "end"]))]));
        assert!(baked(&edit));
        refused(&edit, "free_bake", args([("nodes", "step".into())]));
        go(&mut edit, "free_bake", args([("nodes", by.into())]));
        assert!(!baked(&edit), "{by}");
    }
}

/// Its wires would go in a circle, and what it shows would be gone.
#[test]
fn an_asset_is_not_made_around_a_node_that_stays_outside() {
    let mut edit = scene();
    go(&mut edit, "group_nodes", args([("nodes", "join,last".into())]));
    let name = || args([("name", "Around".into())]);
    let why = refused(&edit, "create_asset", name());
    assert!(why.contains(edit.state.scene.title("mesh").as_str()), "{why}");
    let group = Value::Text(edit.state.nodes[0].clone());
    go(&mut edit, "ungroup_nodes", args([("nodes", group)]));
    go(&mut edit, "group_nodes", args([("nodes", "join,mesh,last".into())]));
    go(&mut edit, "create_asset", name());
}

/// "Add Bevel Edges" made a node that nothing was wired into, and the picked cube stayed as it was.
#[test]
fn a_step_goes_between_an_object_and_its_shape() {
    let mut edit = Edit::new(State::default());
    let kind = |edit: &Edit| {
        let object = edit
            .state
            .scene
            .objects()
            .get(edit.state.active.as_ref().unwrap())
            .unwrap();
        let node = object.node().unwrap();
        edit.state.scene.nodes().get(node).unwrap().kind.to_string()
    };
    let of = |kind: &str| args([("type", kind.into())]);
    assert_eq!(adding(&edit.state, "field_edge_bevel"), Adding::Loose);
    go(&mut edit, "add_cube", args([]));
    let label = edit.state.scene.title(&edit.state.nodes[0]);
    assert_eq!(adding(&edit.state, "field_edge_bevel"), Adding::Step);
    go(&mut edit, "add_step", of("field_edge_bevel"));
    assert_eq!(kind(&edit), "field_edge_bevel");
    assert_eq!(wires(&edit), [format!("{label}.field Bevel Edges.field")]);
    // the copies of a row stand apart, however large the shape is
    let cube = edit
        .state
        .scene
        .nodes()
        .iter()
        .find(|(_, n)| *n.kind == *"field_box")
        .unwrap()
        .0
        .clone();
    for (size, step) in [([0.02; 3], 0.025), ([4.0, 1.0, 1.0], 5.0)] {
        let mut edit = Edit::new(edit.state.clone());
        let to = [
            ("node", Value::Text(cube.clone())),
            ("param", "size".into()),
            ("value", size.into()),
        ];
        go(&mut edit, "set_node_param", args(to));
        go(&mut edit, "add_step", of("field_array"));
        let row = edit.state.scene.nodes().get(&edit.state.nodes[0]).unwrap();
        let step: orrastra_scene::V3 = [step, 0.0, 0.0];
        assert_eq!(row.setting("step").unwrap().numbers::<3>(), Some(step));
    }
    // points can't be made of a solid just so: it says what is missing
    let why = refused(&edit, "add_step", of("scatter"));
    assert!(
        why.ends_with("is a solid, and Distribute Points on Faces takes points and faces. Add Shape to Mesh first"),
        "{why}"
    );
    let why = refused(&edit, "add_step", of("particle_step"));
    assert!(why.contains("inside a simulation"), "{why}");
    // one that shares the shape shows the step too
    go(&mut edit, "duplicate_linked", args([]));
    go(&mut edit, "add_step", of("field_transform"));
    let shown: Vec<_> = edit
        .state
        .scene
        .objects()
        .iter()
        .map(|(_, o)| o.node().cloned())
        .collect();
    assert!(shown.len() == 2 && shown[0] == shown[1]);

    // a simulation, from nothing and without the node editor
    assert_eq!(adding(&edit.state, "grid"), Adding::Object);
    go(&mut edit, "add_object", of("grid"));
    let object = edit.state.active.clone().unwrap();
    let zone = [("kind", "simulation".into()), ("object", Value::Text(object))];
    go(&mut edit, "create_zone", args(zone));
    assert_eq!(kind(&edit), "sim_end");
    go(&mut edit, "add_step", of("particle_step"));
    assert_eq!(kind(&edit), "sim_end");
    let all = wires(&edit);
    for wire in [
        "Grid.geometry Simulation.geometry",
        "Simulation.geometry Step Particles.geometry",
        "Step Particles.geometry Simulation End.geometry",
        "Simulation.zone Simulation End.zone",
    ] {
        assert!(all.iter().any(|w| w == wire), "{wire} is not in {all:?}");
    }

    // of a zone an object shows points and faces, so objects would be gone without a word
    go(&mut edit, "add_object", of("grid"));
    let object = Value::Text(edit.state.active.clone().unwrap());
    let why = refused(&edit, "add_step", of("field_edge_bevel"));
    assert!(
        why.ends_with("is points and faces, and Bevel Edges takes a solid"),
        "{why}"
    );
    go(&mut edit, "add_step", of("copy_to_points"));
    for zone in ["each", "repeat", "simulation"] {
        let args = args([("kind", zone.into()), ("object", object.clone())]);
        let why = refused(&edit, "create_zone", args);
        assert!(why.contains("is objects, and what an object shows of"), "{why}");
    }
}
