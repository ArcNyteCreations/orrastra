// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files as geometry.

mod works;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use orrastra_geometry::Geometry;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Results, Time, Wrong};
use orrastra_scene::{Frames, Scene, Value};

use works::{Works, geometry, node, want};

/// A triangle, a red one on top of it, and a line, each two wide and that far from the last, in a file with its numbers beside it. The
/// whole goes up by 24 m in the second second.
fn write(folder: &Path, far: f32) -> PathBuf {
    let points = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .as_flattened()
        .to_vec();
    let movement = vec![1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 24.0, 0.0];
    let bytes: Vec<u8> = [points, movement]
        .concat()
        .iter()
        .flat_map(|x: &f32| x.to_le_bytes())
        .collect();
    std::fs::write(folder.join("numbers.bin"), &bytes).unwrap();
    let view = |from: usize, many: usize| format!(r#"{{"buffer": 0, "byteOffset": {from}, "byteLength": {many}}}"#);
    let text = format!(
        r#"{{"asset": {{"version": "2.0"}}, "scene": 0, "scenes": [{{"nodes": [0]}}],
        "nodes": [{{"name": "All", "children": [1, 2, 3]}}, {{"name": "Grey", "mesh": 0}},
            {{"name": "Red top", "mesh": 1, "translation": [0, {far}, 0]}},
            {{"name": "Wire", "mesh": 2, "translation": [0, {}, 0]}}],
        "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}},
            {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}},
            {{"primitives": [{{"attributes": {{"POSITION": 0}}, "mode": 3}}]}}],
        "materials": [{{"name": "Paint", "pbrMetallicRoughness": {{"baseColorFactor": [1, 0, 0, 1]}}}}],
        "animations": [{{"samplers": [{{"input": 1, "output": 2}}],
            "channels": [{{"sampler": 0, "target": {{"node": 0, "path": "translation"}}}}]}}],
        "accessors": [{{"bufferView": 0, "componentType": 5126, "type": "VEC3", "count": 3}},
            {{"bufferView": 1, "componentType": 5126, "type": "SCALAR", "count": 2}},
            {{"bufferView": 2, "componentType": 5126, "type": "VEC3", "count": 2}}],
        "bufferViews": [{}, {}, {}], "buffers": [{{"byteLength": {}, "uri": "numbers.bin"}}]}}"#,
        2.0 * far,
        view(0, 36),
        view(36, 8),
        view(44, 24),
        bytes.len()
    );
    let path = folder.join("model.gltf");
    std::fs::write(&path, text).unwrap();
    path
}

fn scene<const N: usize>(path: &Path, settings: [(&str, Value); N]) -> Scene {
    let mut scene = Scene::new();
    node(&mut scene, "model", "file_geometry", settings);
    let mut with = (**scene.nodes().get("model").unwrap()).clone();
    with.set("path", path.to_str().unwrap().into());
    scene.set_node("model", with);
    scene
}

fn heights(made: &Geometry) -> Vec<f32> {
    let all = made.points.get("P").unwrap().all_reals().unwrap();
    all.as_chunks::<3>().0.iter().map(|p| p[2]).collect()
}

fn why(results: &Results) -> String {
    match results.wrong.get("model") {
        Some(Wrong::Failed(why)) => why.to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_model_comes_with_its_names_materials_and_lines() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), 10.0);
    let works = Works::new(2, 1 << 30, &[]);
    let results = works.work(&scene(&path, [("scale", 2.0.into())]), ["model"]);
    let made = geometry(&results, "model");
    assert_eq!(heights(&made), [0.0, 0.0, 2.0, 20.0, 20.0, 22.0, 40.0, 40.0, 42.0]);
    let texts = |name: &str| -> Vec<String> {
        let all = made.faces.get(name).unwrap().all_texts().unwrap();
        all.iter().map(|t| t.to_string()).collect()
    };
    assert_eq!(texts("name"), ["Grey", "Red top", "Wire"]);
    assert_eq!(texts("file_material"), ["", "Paint", ""]);
    assert_eq!(
        made.faces.get("Cd").unwrap().all_reals().unwrap()[3..6],
        [1.0, 0.0, 0.0]
    );
    assert_eq!(made.build.closed.all::<u8>().unwrap(), [1, 1, 0]);
    assert_eq!(made.build.start.all::<i64>().unwrap(), [0, 3, 6]);
    // the file says nothing of how its triangles face, so each faces as it lies
    let up = made.corners.get("N").unwrap().all_reals().unwrap();
    assert_eq!(up[..3], [0.0, -1.0, 0.0]);
    // only the line has a width of its own
    let wide = made.points.get("pscale").unwrap().all_reals().unwrap();
    assert_eq!((wide[0], wide[8]), (0.0, 0.001));

    let some = |names: &str| works.work(&scene(&path, [("objects", names.into())]), ["model"]);
    assert_eq!(geometry(&some("Red top, W*"), "model").faces.many(), 2);
    assert_eq!(geometry(&some("All"), "model").faces.many(), 3);
    assert_eq!(why(&some("Blue")), "Nothing in model.gltf is called Blue");
}

/// Its place goes to the object that shows it, so what only moves is made once.
#[test]
fn one_object_of_a_file_is_seen_from_itself() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), 10.0);
    let works = Works::new(2, 1 << 30, &[]);
    let alone = |part: &str| {
        scene(
            &path,
            [("part", part.into()), ("scale", 2.0.into()), ("objects", "Wire".into())],
        )
    };
    let results = works.work(&alone("Red top"), ["model"]);
    let made = geometry(&results, "model");
    assert_eq!((heights(&made), made.faces.many()), (vec![0.0, 0.0, 2.0], 1));
    assert_eq!(results.all[&want("model")].frames, Frames::ALL);
    assert_eq!(
        why(&works.work(&alone("Blue"), ["model"])),
        "Nothing in model.gltf is called Blue"
    );
}

#[test]
fn faces_of_an_obj_stay_whole_and_keep_their_materials() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("step.obj");
    let text =
        "v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nv 1 1 -1\nusemtl A\nf 1 2 3 4\nusemtl B\nf 4 3 5\nusemtl A\nf 1 2 3 5 4\n";
    std::fs::write(&path, text).unwrap();
    let works = Works::new(2, 1 << 30, &[]);
    let made = geometry(&works.work(&scene(&path, []), ["model"]), "model");
    assert_eq!(made.points.many(), 5);
    assert_eq!(made.build.start.all::<i64>().unwrap(), [0, 4, 9]);
    let all = made.faces.get("file_material").unwrap().all_texts().unwrap();
    assert_eq!(all.iter().map(|t| &**t).collect::<Vec<_>>(), ["A", "A", "B"]);
    let up = made.corners.get("N").unwrap().all_reals().unwrap();
    assert_eq!(
        (&up[..3], &up[27..]),
        (&[0.0, -1.0, 0.0][..], &[0.0, 0.0, 1.0].repeat(3)[..])
    );
}

#[test]
fn it_moves_as_in_the_file_and_stands_still_before_and_after() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), 10.0);
    let works = Works::new(2, 1 << 30, &[]);
    // it goes up from frame 24 to 48, here from 34 to 46
    let scene = scene(&path, [("offset", 10.0.into()), ("speed", 2.0.into())]);
    let at = |frame: f64| {
        let time = Time { frame, fps: 24.0 };
        let results = works.ask_at(&scene, time, vec![want("model")], Urgency::View);
        (
            heights(&geometry(&results, "model"))[0],
            results.all[&want("model")].frames,
        )
    };
    let (before, after) = (f64::NEG_INFINITY, f64::INFINITY);
    assert_eq!(at(20.0), (0.0, Frames { from: before, to: 34.0 }));
    assert_eq!(at(40.0), (12.0, Frames::NONE));
    assert_eq!(at(90.0), (24.0, Frames { from: 46.0, to: after }));
}

#[test]
fn it_follows_its_files_and_says_what_is_missing() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), 10.0);
    let works = Works::new(2, 1 << 30, &[]);
    let here = scene(&path, []);
    assert_eq!(heights(&geometry(&works.work(&here, ["model"]), "model"))[3], 10.0);
    let until = |is: &dyn Fn(&Results) -> bool| {
        let began = Instant::now();
        while !is(&works.wait()) {
            assert!(
                began.elapsed() < Duration::from_secs(6),
                "it never saw the other file: {:?}",
                works.wait().wrong
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        works.wait()
    };
    write(folder.path(), 7.5);
    until(&|results| results.wrong.is_empty() && heights(&geometry(results, "model"))[3] == 7.5);

    std::fs::rename(folder.path().join("numbers.bin"), folder.path().join("away.bin")).unwrap();
    let said = why(&until(&|results| !results.wrong.is_empty()));
    assert!(said.contains("numbers.bin") && said.contains("missing"), "{said}");
    std::fs::rename(folder.path().join("away.bin"), folder.path().join("numbers.bin")).unwrap();
    until(&|results| results.wrong.is_empty());

    // a scene knows where it is, so a person can say where it went
    assert!(here.outside().keys().any(|file| Path::new(&**file) == path));
    let gone = folder.path().join("gone.glb");
    let said = why(&works.work(&scene(&gone, []), ["model"]));
    assert!(
        said.contains("gone.glb is missing") && said.contains("Outside Files"),
        "{said}"
    );
    assert_eq!(why(&works.work(&scene(Path::new(""), []), ["model"])), "Choose a file");
}
