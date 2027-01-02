// SPDX-License-Identifier: GPL-3.0-or-later
//! Groups and assets only say how nodes are put together: whatever is grouped, made an asset, opened, moved out and saved, every
//! object shows what it showed.

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use std::collections::{BTreeMap, BTreeSet};

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_field::ShapeKind;
use orrastra_nodes::{Data, Time, at, places};
use orrastra_scene::{Action, Name, Opened, Scene, Value, node_at};

struct Chance(u64);

impl Chance {
    fn below(&mut self, many: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % many as u64) as usize
    }

    fn of<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }
}

/// Unions with many inputs, whose order counts here, and moves; two objects show two of the last nodes, and each has a child.
fn scene(chance: &mut Chance) -> Edit {
    let many = 6 + chance.below(5);
    let (mut nodes, mut links) = (vec![], vec![]);
    let kinds = [
        "field_sphere",
        "field_transform",
        "field_move",
        "field_boolean",
        "field_boolean",
    ];
    let kinds: Vec<&str> = (0..many).map(|_| kinds[chance.below(5)]).collect();
    for (i, kind) in kinds.iter().copied().enumerate() {
        let size = i + 1;
        let keys = match chance.below(3) {
            0 => format!(r#", "anim": {{"radius": [[1, {size}, "linear"], [24, 9, "linear"]]}}"#),
            _ => String::new(),
        };
        // some read another one, also one that comes later, or one that is gone
        let from = chance.below(many + 1);
        let has = |i: usize| {
            kinds
                .get(i)
                .is_none_or(|kind| !["field_transform", "field_move"].contains(kind))
        };
        let expr = match chance.below(2) {
            0 if has(i) && has(from) => format!(r#", "expr": {{"radius": "ch('n{from}.radius') + value"}}"#),
            _ => String::new(),
        };
        nodes.push(format!(
            r#""n{i}": {{"type": "{kind}", "pos": [{i}, 0], "params": {{"radius": {size}, "end": [{size}, 0, 0]}}{keys}{expr}}}"#
        ));
        let inputs: &[&str] = match kind {
            "field_boolean" => &["a", "b", "b", "b"],
            "field_transform" | "field_move" => &["field"],
            _ => &[],
        };
        for into in inputs.iter().filter(|_| i > 0) {
            let muted = chance.below(6) == 0;
            // now and then one that is gone
            let from = if chance.below(12) == 0 { 99 } else { chance.below(i) };
            links.push(format!(
                r#"{{"from": "n{from}", "out": "field", "to": "n{i}", "in": "{into}", "muted": {muted}}}"#
            ));
        }
    }
    let shown = [many - 1, many - 2 - chance.below(2)]
        .map(|n| format!(r#""O{n}": {{"node": "n{n}"}}, "C{n}": {{"parent": "O{n}"}}"#));
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{"nodes": {{{}}}, "links": [{}], "objects": {{{}}}}}}}"#,
        nodes.join(","),
        links.join(","),
        shown.join(",")
    );
    Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    })
}

/// A node, its settings at two frames and all before it, with every asset opened up.
fn told(scene: &Scene, id: &str, out: &str) -> String {
    let Some(node) = scene.nodes().get(id) else {
        return "nothing".into();
    };
    if let Some(asset) = scene.asset(node) {
        let at = asset.kind.outputs.iter().position(|o| *o.id == *out);
        return at.map_or("nothing".into(), |at| {
            let (inner, out) = &asset.outputs[at];
            told(scene, &format!("{id}/{inner}"), out)
        });
    }
    let mut before = vec![];
    for input in &scene.kind(node).unwrap().inputs {
        let wires = scene.wires_in(id).filter(|w| w.into == input.id && !w.muted());
        for wire in wires.take(if input.many { usize::MAX } else { 1 }) {
            before.push(format!("{}: {}", input.id, told(scene, &wire.from, &wire.out)));
        }
    }
    let radius = [1.0, 11.0].map(|frame| {
        let time = Time { frame, fps: 24.0 };
        let now = (at(time).node)(scene, &Name::from(id), node, time);
        now.setting("radius").and_then(Value::number)
    });
    format!("{} {radius:?} ({})", node.kind, before.join(", "))
}

fn shapes(scene: &Scene) -> BTreeMap<Name, String> {
    let mut opened = Opened::default();
    opened.go_to(scene.clone());
    let one = |(id, object): (&Name, &std::sync::Arc<orrastra_scene::Object>)| {
        let node = object.node()?;
        let out = scene.kind(scene.nodes().get(node)?)?.outputs.first()?.id.clone();
        let told = told(opened.all(), node, &out);
        Some((id.clone(), format!("{told}, {:?} big", scene.dimensions(object))))
    };
    let mut all: BTreeMap<_, _> = scene.objects().iter().filter_map(one).collect();
    // and where what goes along with them is
    for (id, _) in scene.objects().iter().filter(|(_, o)| o.parent().is_some()) {
        let at = [1.0, 11.0].map(|frame| {
            let time = Time { frame, fps: 24.0 };
            places(scene, time).world(id).unwrap().at.map(|x| (x * 1e6).round())
        });
        let moves = scene.movers().contains(id);
        assert!(moves || at[0] == at[1], "{id} moves and is not known to");
        all.insert(id.clone(), format!("{at:?} {moves}"));
    }
    all
}

/// Adds a node of the same type with some of its wires, and an object that shows it.
fn another(edit: &mut Edit, id: &str, asset: &Name, chance: &mut Chance) {
    let mut scene = edit.state.scene.clone();
    let node = scene.nodes().get(asset).unwrap().clone();
    let wires: Vec<_> = scene.wires_in(asset).cloned().collect();
    let mut node = (*node).clone();
    // one that moves has its own keys from here
    let shown = scene
        .asset(&node)
        .and_then(|a| Some(a.kind.settings.first()?.id.clone()));
    if let Some(shown) = shown.filter(|_| chance.below(2) == 0) {
        let mut action = Action::new(id);
        let key = |frame: f64, to: f64| Value::List([frame.into(), to.into(), "linear".into()].into());
        action.set_channel(&shown, Some(Value::List([key(1.0, 0.5), key(24.0, 7.0)].into())));
        scene.set_action(id, Some(action));
        node.set("action", id.into());
    }
    scene.set_node(id, node);
    for wire in wires.iter().filter(|_| chance.below(3) > 0) {
        scene.add_wire(wire.between(&wire.from, id));
    }
    let mut object = (**scene.objects().iter().next().unwrap().1).clone();
    object.set("node", id.into());
    scene.set_object(id, object);
    *edit = Edit::new(State {
        scene,
        ..edit.state.clone()
    });
}

/// On a copy, as the desk does it: what fails changes nothing. What the journal keeps of it brings it back, and takes it back.
fn go(edit: &mut Edit, id: &str, given: &[(&str, Value)]) -> Result<(), String> {
    let given: Args = given.iter().map(|(n, v)| ((*n).into(), v.clone())).collect();
    let mut next = Edit::new(edit.state.clone());
    next.state.scene.take_touched();
    let was = next.state.scene.clone();
    change(&mut next, id, &command(id).unwrap().ready(&given)).map_err(|e| format!("{e:#}"))?;
    let touched = next.state.scene.take_touched();
    let kept = was.change_to(&next.state.scene, touched);
    assert_eq!(
        was.changed_by(&kept, true).unwrap().write(),
        next.state.scene.write(),
        "{id}"
    );
    assert_eq!(
        next.state.scene.changed_by(&kept, false).unwrap().write(),
        was.write(),
        "{id}"
    );
    *edit = Edit::new(next.state.clone());
    Ok(())
}

#[test]
fn no_object_changes_its_shape() {
    let (mut did, mut refused) = (BTreeMap::new(), BTreeSet::new());
    for seed in 0..std::env::var("SCENES").map_or(400, |n| n.parse().unwrap()) {
        let mut chance = Chance(seed);
        let mut edit = scene(&mut chance);
        let mut was = shapes(&edit.state.scene);
        let mut log = vec![];
        for step in 0..14 {
            let scene = &edit.state.scene;
            let groups: Vec<Name> = scene.groups().map(|(id, _)| id.clone()).collect();
            let nodes: Vec<Name> = scene.nodes().iter().map(|(id, _)| id.clone()).collect();
            let is_asset = |id: &&Name| id_kind(scene, id).starts_with("asset.");
            let assets: Vec<Name> = nodes.iter().filter(is_asset).cloned().collect();
            let all: Vec<Name> = nodes.iter().chain(&groups).cloned().collect();
            let some: BTreeSet<Name> = (0..1 + chance.below(4)).filter_map(|_| chance.of(&all)).collect();
            let some = Value::List(some.into_iter().map(Value::Text).collect());
            let group = chance.of(&groups).map_or("none".into(), Value::Text);
            let asset = chance.of(&assets).map_or("none".into(), Value::Text);
            if chance.below(4) == 0
                && let Some(asset) = chance.of(&assets)
            {
                another(&mut edit, &format!("copy{step}"), &asset, &mut chance);
                was = shapes(&edit.state.scene);
                let scene = &edit.state.scene;
                let kind = id_kind(scene, &asset);
                let alike = scene.nodes().iter().filter(|(_, n)| n.kind == kind);
                let versions: BTreeSet<i64> = alike.map(|(_, n)| n.version()).collect();
                if versions.len() == 1 {
                    // saved as it was opened: all others of its type go to the new version, which is no different
                    go(&mut edit, "edit_asset", &[("node", Value::Text(asset))]).unwrap();
                    if go(&mut edit, "finish_asset_edit", &[]).is_ok() {
                        log.push("opened and saved".into());
                        assert_eq!(shapes(&edit.state.scene), was, "scene {seed}: {log:#?}");
                    }
                }
                continue;
            }
            let (id, given) = match chance.below(12) {
                0 | 1 => ("group_nodes", vec![("nodes", some)]),
                2 => ("ungroup_nodes", vec![("nodes", group)]),
                3 | 4 => {
                    let name = Value::from(format!("A {step}").as_str());
                    ("create_asset", vec![("group", group), ("name", name)])
                }
                5 => ("edit_asset", vec![("node", asset)]),
                6 | 10 | 11 => ("finish_asset_edit", vec![("group", group), ("only", true.into())]),
                7 => ("put_in_group", vec![("nodes", some), ("group", group)]),
                8 => {
                    let node = chance.of(&nodes).map_or("none".into(), Value::Text);
                    let param = ["radius", "end"][chance.below(2)];
                    ("promote_param", vec![("node", node), ("param", param.into())])
                }
                _ => ("separate_nodes", vec![("nodes", some)]),
            };
            log.push(format!("{id} {given:?}"));
            match go(&mut edit, id, &given) {
                Ok(()) => *did.entry(id).or_insert(0) += 1,
                Err(why) => drop(refused.insert(why.split(' ').skip(3).collect::<Vec<_>>().join(" "))),
            }
            assert_eq!(shapes(&edit.state.scene), was, "scene {seed}: {log:#?}");
        }
    }
    assert!(did.len() == 8 && did.values().all(|n| *n > 10), "{did:?}");
    assert!(
        refused.iter().any(|why| why.contains("show different nodes")),
        "{refused:?}"
    );
}

/// A move is added behind the sphere of an opened asset and shown. Then the sphere leaves the group too.
#[test]
fn what_an_object_shows_of_an_opened_asset_is_what_it_gives() {
    let ball = r#""ball": {"type": "field_sphere", "params": {}, "pos": [0, 0]}"#;
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{"nodes": {{{ball}}}, "links": [], "objects": {{"O": {{"node": "ball"}}}}}}}}"#
    );
    let mut edit = Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    });
    go(&mut edit, "group_nodes", &[("nodes", "ball".into())]).unwrap();
    go(&mut edit, "create_asset", &[("name", "Part".into())]).unwrap();
    let asset = edit.state.nodes[0].clone();
    go(&mut edit, "edit_asset", &[("node", Value::Text(asset.clone()))]).unwrap();
    let group = edit.state.nodes[0].clone();
    let ball = edit.state.scene.nodes_within(&group)[0].clone();

    // the sphere leaves the group, and a new move that is wired to it is shown
    go(&mut edit, "add_node", &[("type", "field_transform".into())]).unwrap();
    let new = edit.state.nodes[0].clone();
    let ids = |all: &[&Name]| Value::List(all.iter().map(|id| Value::Text((*id).clone())).collect());
    go(
        &mut edit,
        "put_in_group",
        &[("nodes", ids(&[&new])), ("group", Value::Text(group.clone()))],
    )
    .unwrap();
    go(&mut edit, "link_nodes", &[("nodes", ids(&[&ball, &new]))]).unwrap();
    let mut scene = edit.state.scene.clone();
    let mut object = (**scene.objects().get("O").unwrap()).clone();
    object.set("node", Value::Text(new));
    scene.set_object("O", object);
    let mut saved = Edit::new(State {
        scene,
        ..edit.state.clone()
    });
    let mut without = Edit::new(saved.state.clone());
    let was = shapes(&saved.state.scene)["O"].clone();
    assert!(
        was.starts_with("field_transform")
            && was.contains("field_sphere")
            && was.ends_with("Some([1.0, 1.0, 1.0]) big"),
        "{was}"
    );
    go(&mut saved, "finish_asset_edit", &[]).unwrap();
    assert_eq!(shapes(&saved.state.scene)["O"], was);
    go(&mut without, "separate_nodes", &[("nodes", ids(&[&ball]))]).unwrap();
    go(&mut without, "finish_asset_edit", &[("group", Value::Text(group))]).unwrap();
    assert_eq!(shapes(&without.state.scene)["O"], was);
}

/// What was worked out for a scene with assets goes by the stamp of the opened scene. Playing asks for the same scene at every
/// frame, and each time everything began anew.
#[test]
fn an_opened_scene_stays_the_same_while_only_the_frame_moves() {
    let ball = r#""ball": {"type": "field_sphere", "params": {"radius": 1}, "pos": [0, 0]}"#;
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{"nodes": {{{ball}}}, "links": [], "objects": {{"O": {{"node": "ball"}}}}}}}}"#
    );
    let mut edit = Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    });
    go(&mut edit, "group_nodes", &[("nodes", "ball".into())]).unwrap();
    go(&mut edit, "create_asset", &[("name", "Part".into())]).unwrap();
    let mut opened = Opened::default();
    opened.go_to(edit.state.scene.clone());
    let first = opened.all().stamp();
    assert!(opened.go_to(edit.state.scene.clone()).is_empty());
    assert_eq!(opened.all().stamp(), first, "the same scene once more");
    go(
        &mut edit,
        "move",
        &[("objects", "O".into()), ("by", [1.0, 0.0, 0.0].into())],
    )
    .unwrap();
    opened.go_to(edit.state.scene.clone());
    assert_ne!(
        opened.all().stamp(),
        first,
        "an object moved, and expressions may read that"
    );
}

/// The keys are on a setting of an asset; what moves by them is the sphere inside, also when the asset is opened up.
#[test]
fn keys_on_an_asset_move_what_is_inside() {
    let ball = r#""ball": {"type": "field_sphere", "params": {"radius": 1}, "pos": [0, 0]}"#;
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{"nodes": {{{ball}}}, "links": [], "objects": {{"O": {{"node": "ball"}}}}}}}}"#
    );
    let mut edit = Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    });
    go(&mut edit, "group_nodes", &[("nodes", "ball".into())]).unwrap();
    go(&mut edit, "create_asset", &[("name", "Part".into())]).unwrap();
    let asset = edit.state.nodes[0].clone();
    let setting = {
        let scene = &edit.state.scene;
        let kind = scene.kind(scene.nodes().get(&asset).unwrap()).unwrap();
        kind.settings[0].id.clone()
    };
    for (frame, radius) in [(1.0, 1.0), (21.0, 3.0)] {
        let key = [
            ("node", Value::Text(asset.clone())),
            ("param", Value::Text(setting.clone())),
            ("frame", frame.into()),
            ("value", radius.into()),
        ];
        go(&mut edit, "set_key", &key).unwrap();
    }
    let inside = |edit: &Edit| {
        let mut opened = Opened::default();
        opened.go_to(edit.state.scene.clone());
        let all = opened.all();
        let ball = all.nodes().iter().find(|(_, n)| &*n.kind == "field_sphere").unwrap().1;
        let at = |frame| {
            let now = node_at(all, ball, frame, &mut |_, _, _| None);
            now.setting("radius").and_then(Value::number)
        };
        [1.0, 11.0, 21.0].map(at)
    };
    let moves = [1.0, 2.0, 3.0].map(Some);
    assert_eq!(inside(&edit), moves);
    let before = edit.state.clone();
    go(&mut edit, "edit_asset", &[("node", Value::Text(asset.clone()))]).unwrap();
    assert_eq!(inside(&edit), moves, "opened up");
    go(&mut edit, "finish_asset_edit", &[]).unwrap();
    assert_eq!(inside(&edit), moves, "saved again");
    let mut edit = Edit::new(before);
    go(&mut edit, "duplicate_nodes", &[("nodes", Value::Text(asset))]).unwrap();
    let copy = edit.state.nodes[0].clone();
    assert!(edit.state.scene.nodes().get(&copy).unwrap().action().is_some());
}

fn id_kind(scene: &Scene, id: &str) -> Name {
    scene.nodes().get(id).unwrap().kind.clone()
}

/// How many bevels each object shows.
fn bevels(edit: &Edit) -> Vec<usize> {
    let works = works::Works::new(2, 1 << 28, &[]);
    let scene = &edit.state.scene;
    let many = |node: &Name| {
        let made = works.work(scene, [&**node]);
        let data = made.all[&works::want(node)].data.clone();
        let data = data.unwrap_or_else(|| panic!("{:?}", made.wrong));
        let Data::Field(shape) = &data[0] else {
            panic!("no shape")
        };
        let (mut left, mut many) = (vec![shape.clone()], 0);
        while let Some(shape) = left.pop() {
            many += usize::from(matches!(shape.kind, ShapeKind::Bevel(_)));
            left.extend(shape.from().into_iter().cloned());
        }
        many
    };
    scene.objects().iter().filter_map(|(_, o)| o.node().map(many)).collect()
}

/// A bevel names its edge by what made the faces. Bevels were gone without a word when that went into an asset.
#[test]
fn bevels_stay_when_what_they_are_on_goes_into_an_asset() {
    let all = |edit: &Edit, kind: &str| -> Vec<Name> {
        let nodes = edit.state.scene.nodes().iter();
        nodes
            .filter(|(_, n)| n.kind.starts_with(kind))
            .map(|(id, _)| id.clone())
            .collect()
    };
    let list = |all: &[&Name]| Value::List(all.iter().map(|n| Value::from(&***n)).collect());
    for which in ["both", "cube", "bevel"] {
        let mut edit = Edit::new(State::default());
        go(&mut edit, "add_cube", &[]).unwrap();
        let object = edit.state.scene.objects().iter().next().unwrap().0.clone();
        let cube = all(&edit, "field_box").remove(0);
        for (face, size) in [("+x", 0.1), ("-x", 0.05)] {
            let edge = format!(
                r#"{{"object": "{object}", "kind": "edge", "of": [{{"shape": "{cube}", "face": "{face}"}}, {{"shape": "{cube}", "face": "+z"}}]}}"#
            );
            let edge = Value::List([Value::read(&edge).unwrap()].into());
            go(&mut edit, "bevel", &[("parts", edge), ("size", size.into())]).unwrap();
        }
        let steps = all(&edit, "field_edge_bevel");
        let has = bevels(&edit)[0];
        assert!(has >= 2);
        let picked: Vec<&Name> = match which {
            "both" => steps.iter().chain([&cube]).collect(),
            "cube" => vec![&cube],
            _ => steps.iter().collect(),
        };
        go(&mut edit, "group_nodes", &[("nodes", list(&picked))]).unwrap();
        assert_eq!(bevels(&edit), [has], "{which}, grouped");
        go(&mut edit, "create_asset", &[("name", "Part".into())]).unwrap();
        assert_eq!(bevels(&edit), [has], "{which}, an asset");
        // an asset in an asset, and out again
        let part = all(&edit, "asset").remove(0);
        go(&mut edit, "group_nodes", &[("nodes", list(&[&part]))]).unwrap();
        go(&mut edit, "create_asset", &[("name", "Whole".into())]).unwrap();
        assert_eq!(bevels(&edit), [has], "{which}, in another asset");
        let whole = all(&edit, "asset").remove(0);
        go(&mut edit, "edit_asset", &[("node", (&*whole).into())]).unwrap();
        assert_eq!(bevels(&edit), [has], "{which}, the outer one opened");
        let group = edit.state.nodes[0].clone();
        go(&mut edit, "ungroup_nodes", &[("nodes", list(&[&group]))]).unwrap();
        assert_eq!(bevels(&edit), [has], "{which}, without the outer one");
        // a second use
        go(&mut edit, "select", &[("objects", list(&[&object]))]).unwrap();
        go(&mut edit, "duplicate", &[]).unwrap();
        assert_eq!(bevels(&edit), [has; 2], "{which}, twice");
        let first = all(&edit, "asset.part").remove(0);
        for back in [true, false] {
            go(&mut edit, "edit_asset", &[("node", (&*first).into())]).unwrap();
            assert_eq!(bevels(&edit), [has; 2], "{which}, opened");
            let group = edit.state.nodes[0].clone();
            go(
                &mut edit,
                "finish_asset_edit",
                &[("group", (&*group).into()), ("back", back.into())],
            )
            .unwrap();
            assert_eq!(bevels(&edit), [has; 2], "{which}, saved, as it was: {back}");
        }
        // and what is taken out of it while it is open
        go(&mut edit, "edit_asset", &[("node", (&*first).into())]).unwrap();
        let group = edit.state.nodes[0].clone();
        let inside = edit.state.scene.nodes_within(&group);
        if which == "both" {
            let out = inside
                .iter()
                .find(|id| *edit.state.scene.nodes().get(id).unwrap().kind == *"field_box");
            go(&mut edit, "separate_nodes", &[("nodes", list(&[out.unwrap()]))]).unwrap();
            go(
                &mut edit,
                "finish_asset_edit",
                &[("group", (&*group).into()), ("only", true.into())],
            )
            .unwrap();
            assert_eq!(bevels(&edit), [has; 2], "{which}, the cube taken out");
        }
    }
}

/// Each version of an asset has names of its own for what is in it. Bevels on what was made by a version in between were gone, and those
/// on an asset that went back to what it was with another one open in it.
#[test]
fn bevels_stay_over_several_versions_of_an_asset() {
    let all = |edit: &Edit, kind: &str| -> Vec<Name> {
        let nodes = edit.state.scene.nodes().iter();
        let of = nodes.filter(|(_, n)| n.kind.starts_with(kind));
        of.map(|(id, _)| id.clone()).collect()
    };
    let list = |one: &Name| Value::List([Value::from(&**one)].into());
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", &[]).unwrap();
    let object = edit.state.scene.objects().iter().next().unwrap().0.clone();
    let cube = all(&edit, "field_box").remove(0);
    let edge = format!(
        r#"[{{"object": "{object}", "kind": "edge", "of": [{{"shape": "{cube}", "face": "+x"}}, {{"shape": "{cube}", "face": "+z"}}]}}]"#
    );
    let edge = Value::read(&edge).unwrap();
    go(&mut edit, "bevel", &[("parts", edge), ("size", 0.1.into())]).unwrap();
    for (inner, name) in [("field_box", "Part"), ("asset.part", "Whole")] {
        let inner = all(&edit, inner).remove(0);
        go(&mut edit, "group_nodes", &[("nodes", list(&inner))]).unwrap();
        go(&mut edit, "create_asset", &[("name", name.into())]).unwrap();
    }
    go(&mut edit, "select", &[("objects", list(&object))]).unwrap();
    go(&mut edit, "duplicate", &[]).unwrap();
    assert_eq!(bevels(&edit), [1; 2]);
    let uses = all(&edit, "asset.whole");
    let open = |edit: &mut Edit, node: &Name| {
        go(edit, "edit_asset", &[("node", (&**node).into())]).unwrap();
        edit.state.nodes[0].clone()
    };
    // one for itself, twice, and then from the oldest version for all
    for (one, only) in [(0, true), (0, true), (1, false)] {
        let group = open(&mut edit, &uses[one]);
        let given = [("group", (&*group).into()), ("only", only.into())];
        go(&mut edit, "finish_asset_edit", &given).unwrap();
        assert_eq!(bevels(&edit), [1; 2], "{one}, only it: {only}");
    }
    let group = open(&mut edit, &uses[0]);
    let part = all(&edit, "asset.part").remove(0);
    open(&mut edit, &part);
    assert_eq!(bevels(&edit), [1; 2], "both open");
    let given = [("group", (&*group).into()), ("back", true.into())];
    go(&mut edit, "finish_asset_edit", &given).unwrap();
    assert_eq!(bevels(&edit), [1; 2], "back, with one open in it");
    assert_eq!(edit.state.scene.groups().count(), 0);
}
