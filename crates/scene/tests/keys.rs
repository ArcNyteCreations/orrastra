// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys in actions: what a file can say about them, now and later.

use std::borrow::Cow;

use orrastra_scene::{Moment, Places, Scene, Time, Value, node_at, object_at};

fn scene(objects: &str, actions: &str) -> Scene {
    let text = format!(
        r#"{{"format": {{"name": "orrastra-scene", "version": 2}},
            "graph": {{"nodes": {{}}, "objects": {{{objects}}}, "actions": {{{actions}}}}}}}"#
    );
    Scene::read(&text).unwrap()
}

fn moment(frame: f64) -> Moment {
    Moment {
        time: Time { frame, fps: 24.0 },
        object: |scene, _, object, time| object_at(scene, object, time.frame, &mut |_, _, _| None),
        part: |_, _, _, _| None,
        node: |scene, _, node, time| node_at(scene, node, time.frame, &mut |_, _, _| None),
    }
}

fn at(scene: &Scene, object: &str, frame: f64) -> [f64; 3] {
    Places::new(scene, moment(frame)).frame(object).unwrap().at
}

/// Every kind of value, at frames between frames and before zero, for one number of a setting or all of it. One action moves two
/// objects, and a layer lies on top.
#[test]
fn a_key_holds_any_value_at_any_frame() {
    let scene = scene(
        r#""a": {"label": "A", "action": "walk", "location": [0, 5, 0]}, "b": {"action": "walk"}, "c": {"action": "fix"}"#,
        r#""walk": {"label": "Walk", "channels": {
              "location.x": [[10.5, 4.0, "linear"], [-9.5, 0.0, "linear"]],
              "view": [[0, true, "constant"], [7.25, false, "constant"]],
              "display_type": [{"f": 2, "v": "CUBE", "k": "extreme"}, {"f": 4, "v": "CIRCLE"}],
              "wrong": [["soon", 1]]}},
           "fix": {"channels": {"location": [[0, [1.0, 2.0, 3.0], "linear"], [10, [3.0, 2.0, 1.0], "linear"]]},
              "layers": [{"id": "l1", "mode": "add", "weight": 0.5, "channels": {"location.z": [[0, 4.0, "linear"]]}},
                         {"id": "l2", "mode": "replace", "mute": true, "channels": {"location.x": [[0, 99.0, "linear"]]}}]}"#,
    );
    assert_eq!(
        at(&scene, "a", 0.5),
        [2.0, 5.0, 0.0],
        "keys in the wrong order are put right"
    );
    assert_eq!(at(&scene, "b", 100.0), [4.0, 0.0, 0.0]);
    assert_eq!(at(&scene, "c", 5.0), [2.0, 2.0, 4.0]);
    let then = |frame, setting: &str| {
        let mut places = Places::new(&scene, moment(frame));
        places
            .object("a")
            .map(Cow::into_owned)
            .unwrap()
            .setting(setting)
            .cloned()
    };
    assert_eq!(then(7.0, "view"), Some(true.into()));
    assert_eq!(then(7.25, "view"), Some(false.into()));
    assert_eq!(then(3.9, "display_type"), Some("CUBE".into()));
    let again = Scene::read(&scene.write()).unwrap();
    assert_eq!(at(&again, "a", 0.5), [2.0, 5.0, 0.0]);
    assert!(
        scene.write().contains("soon"),
        "a channel that can't be read stays in the file"
    );
}

/// Scenes of the first form had their keys on the objects, and those of constraints in the scene.
#[test]
fn keys_of_the_first_form_become_actions() {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 1}, "anim": {"channels":
            {"constraint:a/copy.influence": [[0, 0.0, "linear"], [10, 1.0, "linear"]], "Someone/root.x": [[0, 1.0, "linear"]]},
            "layers": [{"name": "top", "mode": "add", "channels": {"constraint:a/copy.influence": [[0, 0.25, "linear"]]}}]},
        "graph": {"nodes": {"a": {"type": "field_sphere", "anim": {"radius": [[0, 1.0, "linear"], [4, 3.0, "linear"]]},
                  "curves": {"radius": {"extrapolation": "linear"}}}},
            "objects": {"a": {"node": "a", "constraints": [{"id": "copy", "type": "copy_location", "target": "b"}]},
                "b": {"location": [8, 0, 0], "anim": {"location.y": [[0, 0.0, "linear"], [10, 4.0, "linear"]]}}}}}"#;
    let scene = Scene::read(text).unwrap();
    assert_eq!(at(&scene, "b", 5.0), [8.0, 2.0, 0.0]);
    assert_eq!(
        at(&scene, "a", 5.0),
        [6.0, 1.5, 0.0],
        "half, and a quarter from the layer"
    );
    let node = scene.nodes().get("a").unwrap();
    let then = node_at(&scene, node, 5.0, &mut |_, _, _| None);
    assert_eq!(then.setting("radius").unwrap().number(), Some(3.5));
    let written = scene.write();
    assert!(written.contains("Someone/root.x") && !written.contains("constraint:a"));
    assert_eq!(Scene::read(&written).unwrap().write(), written);
}

/// Two that follow each other are never made here, but a file can hold them. They stand the same, whoever is asked for first.
#[test]
fn a_circle_in_a_file_harms_nothing() {
    let copy = |of: &str| {
        format!(r#""constraints": [{{"id": "c", "type": "copy_location", "add_own": true, "target": "{of}"}}]"#)
    };
    let objects = format!(
        r#""a": {{"location": [1, 0, 0], {}}}, "b": {{"location": [2, 0, 0], {}}},
           "c": {{"location": [4, 0, 0], {}}}, "d": {{"parent": "d", "location": [3, 0, 0]}}"#,
        copy("b"),
        copy("a"),
        copy("a")
    );
    let scene = scene(&objects, "");
    let mut all: Vec<Vec<[f64; 3]>> = vec![];
    for order in [["a", "b", "c", "d"], ["d", "c", "b", "a"], ["b", "c", "a", "d"]] {
        let mut places = Places::new(&scene, moment(0.0));
        let mut one: Vec<_> = order.map(|id| (id, places.frame(id).unwrap().at)).into();
        one.sort_by_key(|(id, _)| *id);
        all.push(one.into_iter().map(|(_, at)| at).collect());
    }
    assert_eq!(
        all[0],
        [[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [5.0, 0.0, 0.0], [3.0, 0.0, 0.0]]
    );
    assert!(all[0] == all[1] && all[1] == all[2]);
    let names = |way: Option<Vec<&orrastra_scene::Name>>| way.map(|w| w.iter().map(|n| n.to_string()).collect());
    let way: Option<Vec<String>> = names(scene.leads("c", "b"));
    assert_eq!(way, Some(vec!["c".to_owned(), "a".into(), "b".into()]));
    assert_eq!(scene.leads("d", "a"), None);
}

/// An object hangs on one thing, then on another, then on nothing: each parent counts from its frame on.
#[test]
fn a_parent_can_change_over_time() {
    let scene = scene(
        r#""hand": {"action": "move"}, "cart": {"location": [0, 10, 0]},
           "cup": {"parent": "hand", "location": [1, 0, 0], "parent_later": [
               {"frame": 10, "parent": "cart", "parent_inverse": [1,0,0,2, 0,1,0,0, 0,0,1,0]},
               {"frame": 20, "parent_inverse": [1,0,0,7, 0,1,0,7, 0,0,1,7]}]}"#,
        r#""move": {"channels": {"location.x": [[0, 0.0, "linear"], [10, 5.0, "linear"]]}}"#,
    );
    let all = [4.0, 9.5, 10.0, 25.0].map(|frame| at(&scene, "cup", frame));
    assert_eq!(
        all,
        [[3.0, 0.0, 0.0], [5.75, 0.0, 0.0], [3.0, 10.0, 0.0], [8.0, 7.0, 7.0]]
    );
}

/// What later stages will add has a place, so no scene has to be made anew for it: a made-up example of each stays in the file, at
/// its place, next to what works already. By the lines of the checklists in docs/STAGE2.md.
#[test]
fn what_comes_later_has_a_place() {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 3},
        "markers": {"m1": {"label": "Cut", "frame": -12.5, "camera": "cam"}, "m2": {"label": "Fight", "frame": 40, "end": 90.5}},
        "sounds": {"s1": {"label": "Hello", "start": 12.25, "phonemes": [{"at": 0.12, "says": "HH"}], "takes": [{"id": "t1"}]}},
        "key_sets": {"k1": {"label": "Hands", "paths": ["location", "constraints.c1.influence", "bones.b7.rotation"]}},
        "poses": {"p1": {"label": "Fist", "order": "XYZ", "values": {"bones.b7.rotation": [0, 90, 0]}}},
        "graph": {"objects": {"cam": {"label": "Camera"},
              "hero": {"label": "Hero", "action": "walk", "active_layer": "fix", "seed": 7, "held": {"bones.b7.rotation": [0, 1, 0]},
                  "strips": [{"id": "s1", "action": "walk", "from": 10, "weight": 0.5}], "root": {"follows": "location"},
                  "contacts": [{"id": "c1", "part": "bones.b7", "on": "cam", "from": 3, "to": 9.5}],
                  "pins": [{"id": "p1", "part": "bones.b7", "from": 0, "to": 4}],
                  "constraints": [{"id": "c1", "type": "of_tomorrow", "target": "cam"}, {"id": "c2", "type": "limit_scale"}],
                  "parts": {"b7": {"label": "Hand.L", "side": "left", "partner": "b8"}}}},
            "actions": {"walk": {"label": "Walk", "active_layer": "fix",
              "groups": {"g1": {"label": "Arm", "paths": ["bones.b7"], "mute": true, "lock": true}},
              "channels": {
                  "bones.gone.rotation": {"keys": [{"f": 1.5, "v": [1, 0, 0, 0], "k": "breakdown", "tcb": [0, 1, 0]}], "made_by": "e1", "lock": true},
                  "contacts.c1.influence": [[3, 0.0, "smooth"]], "strips.s1.weight": [[0, 1.0, "smooth"]],
                  "look_at": [[0, "cam", "constant"], [10, "hero", "constant"]]},
              "layers": [{"id": "fix", "label": "Fix", "mode": "replace", "weight": 1.0, "channels": {}}],
              "expressions": [{"path": "location.z", "from": 0, "to": 24, "says": "sin(T)"}],
              "events": {"e1": {"kind": "breath", "from": 0, "to": 90}}}}}}"#;
    let scene = Scene::read(text).unwrap();
    let written = scene.write();
    let tight = |s: &str| s.replace([' ', '\n'], "");
    let body = tight(text).split_once("\"markers\"").unwrap().1.to_owned();
    assert!(tight(&written).ends_with(&body), "{written}");
    let mut places = Places::new(&scene, moment(5.0));
    assert_eq!(
        places.frame("hero").unwrap().at,
        [0.0; 3],
        "what is not known does nothing"
    );
    let action = scene.actions().get("walk").unwrap();
    assert_eq!(action.channel("look_at").and_then(Value::list).map(<[_]>::len), Some(2));
    assert_eq!(scene.objects_acting("walk").count(), 1);
}

/// A Lag, a Spring and a Smooth ask what lies below them at many frames. Three lags on one channel took 14 seconds for one
/// number, and each more a thousand times that. A file can also ask for a width or a depth that no one would wait for.
#[test]
fn many_modifiers_on_one_channel_answer_at_once() {
    let channel = |modifiers: &str| {
        let text = format!(r#"{{"keys": [[0, 0, "smooth"], [10, 1, "smooth"]], "modifiers": [{modifiers}]}}"#);
        orrastra_scene::tidy(&Value::read(&text).unwrap()).unwrap()
    };
    let at =
        |modifiers: &str, frame: f64| orrastra_scene::Channel::read(&channel(modifiers)).number(0, frame, 0.0, None);
    let lag = r#"{"type": "lag", "frames": 1000}"#;
    let began = std::time::Instant::now();
    // the number it gave before, after those 14 seconds
    let three = at(&[lag; 3].join(","), 240.0);
    assert!((three - 0.00043154275246098467).abs() < 1e-15, "{three}");
    let many = [lag; 4].into_iter().chain([
        r#"{"type": "spring", "frames": 30}"#,
        r#"{"type": "smooth"}"#,
        r#"{"type": "smooth"}"#,
    ]);
    let many = at(&many.collect::<Vec<_>>().join(","), 240.0);
    assert!(many > 0.0 && many < 1.0, "{many}");
    for odd in [
        r#"{"type": "smooth", "width": 1e12}"#,
        r#"{"type": "noise", "depth": 1e12, "roughness": 1}"#,
    ] {
        assert!(at(odd, 5.0).is_finite());
    }
    assert!(
        began.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
}

/// Apply Scale puts a Stretch Shape in the chain. With keys on it, what hangs on the object goes along as with a Transform.
#[test]
fn a_child_goes_along_with_a_shape_that_its_nodes_move() {
    for node in ["field_transform", "field_stretch"] {
        let text = format!(
            r#"{{"format": {{"name": "orrastra-scene", "version": 2}}, "graph": {{
                "nodes": {{"ball": {{"type": "field_sphere"}}, "put": {{"type": "{node}", "action": "go"}}}},
                "connections": [["ball", "field", "put", "field"]],
                "objects": {{"a": {{"node": "put"}}, "b": {{"parent": "a", "location": [1, 0, 0]}}}},
                "actions": {{"go": {{"channels": {{"translate.x": [[0, 0.0, "linear"], [10, 4.0, "linear"]]}}}}}}}}}}"#
        );
        let scene = Scene::read(&text).unwrap();
        assert_eq!(at(&scene, "b", 5.0), [3.0, 0.0, 0.0], "{node}");
    }
}

/// It slid on, away from a shape that is shown on twos.
#[test]
fn a_child_waits_with_a_shape_whose_frames_are_held() {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {"grid": {"type": "grid"}, "put": {"type": "transform_geometry", "action": "go"},
            "hold": {"type": "hold_frames", "params": {"step": 4, "start": 1}},
            "after": {"type": "transform_geometry", "action": "go"}},
        "links": [{"from": "grid", "out": "geometry", "to": "put", "in": "geometry"},
            {"from": "put", "out": "geometry", "to": "hold", "in": "geometry"},
            {"from": "hold", "out": "geometry", "to": "after", "in": "geometry"}],
        "objects": {"a": {"node": "hold"}, "b": {"parent": "a"}, "c": {"node": "after"}, "d": {"parent": "c"}},
        "actions": {"go": {"channels": {"translate.x": [[0, 0.0, "linear"], [100, 100.0, "linear"]]}}}}}"#;
    let scene = Scene::read(text).unwrap();
    assert_eq!(
        [1.0, 4.0, 5.0, 8.0].map(|f| at(&scene, "b", f)[0]),
        [1.0, 1.0, 5.0, 5.0]
    );
    // what comes after goes on
    assert_eq!(at(&scene, "d", 8.0), [13.0, 0.0, 0.0]);
}
