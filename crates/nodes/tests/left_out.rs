// SPDX-License-Identifier: GPL-3.0-or-later
//! A step that can't be done is left out, and everybody who looks hears of it.

mod works;

use std::time::Duration;

use orrastra_field::Gauge;
use orrastra_nodes::{Data, NodeCode, Results, Sort, Time, Wrong, footing};
use orrastra_scene::{Map, Node, Scene, Value};

use works::{Works, geometry, node, want, wire};

fn set(scene: &mut Scene, id: &str, kind: &str, settings: &str) {
    let settings: Map = Value::read(settings).unwrap().map().unwrap().clone();
    scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
}

/// A plate, 40 x 26 x 8 cm, on it a round boss, a hole down into that boss, and a pocket in the plate beside it.
fn plate(boss: &str) -> Scene {
    let on = |shape: &str, x: f64, z: f64| {
        format!(
            r#""on": [{{"kind": "face", "of": [{{"shape": "{shape}", "face": "+z"}}], "rest": [{x}, 0, {z}], "at": [{x}, 0, {z}],
            "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}}], "center": [{x}, 0, {z}], "shape": "circle""#
        )
    };
    let mut scene = Scene::new();
    node(&mut scene, "plate", "field_box", [("size", [0.4, 0.26, 0.08].into())]);
    let top = on("plate", 0.1, 0.04);
    set(
        &mut scene,
        "boss",
        "cut",
        &format!(r#"{{{top}, "size": [0.08, 0.08], "depth": 0.05, "mode": "{boss}"}}"#),
    );
    let raised = on("boss", 0.1, 0.09).replace(r#""rest": [0.1, 0, 0.09]"#, r#""rest": [0, 0, 0.025]"#);
    set(
        &mut scene,
        "hole",
        "cut",
        &format!(r#"{{{raised}, "size": [0.03, 0.03], "depth": 0.1}}"#),
    );
    let beside = on("plate", -0.1, 0.04);
    set(
        &mut scene,
        "pocket",
        "cut",
        &format!(r#"{{{beside}, "size": [0.05, 0.05], "depth": 0.02}}"#),
    );
    wire(&mut scene, "plate.field", "boss.field");
    wire(&mut scene, "boss.field", "hole.field");
    wire(&mut scene, "hole.field", "pocket.field");
    scene
}

/// Whether there is material at these places.
fn holds<const N: usize>(results: &Results, of: &str, places: [[f64; 3]; N]) -> [bool; N] {
    let outcome = &results.all[&want(of)];
    let Some([Data::Field(shape), ..]) = outcome.data.as_deref() else {
        panic!("no shape: {:?}", results.wrong)
    };
    assert!(!outcome.old && outcome.wrong.is_none(), "{:?}", outcome.wrong);
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    places.map(|p| probe.value(p) < 0.0)
}

fn without(results: &Results, of: &str) -> Vec<String> {
    let all = results.all[&want(of)].without.iter();
    all.map(|node| format!("{node}: {}", results.wrong[node])).collect()
}

const IN_BOSS: [f64; 3] = [0.13, 0.0, 0.06];
const IN_HOLE: [f64; 3] = [0.1, 0.0, 0.03];
const IN_POCKET: [f64; 3] = [-0.1, 0.0, 0.03];
const IN_PLATE: [f64; 3] = [0.0, 0.0, 0.03];

/// The hole goes down into the plate. Without its boss it would be a hole in the plate that nobody made, so it goes too.
#[test]
fn what_hangs_on_a_step_goes_and_comes_with_it() {
    let works = Works::new(2, 1 << 30, &[]);
    let places = [IN_BOSS, IN_HOLE, IN_POCKET, IN_PLATE];
    let whole = works.work(&plate("add"), ["pocket"]);
    assert_eq!(holds(&whole, "pocket", places), [true, false, false, true]);
    assert!(without(&whole, "pocket").is_empty());

    let scene = plate("melt");
    let results = works.work(&scene, ["pocket"]);
    assert_eq!(holds(&results, "pocket", places), [false, true, false, true]);
    let said = without(&results, "pocket");
    assert!(said.len() == 2 && said[0].starts_with("boss: "), "{said:?}");
    assert!(said[1].starts_with("hole: It hangs on Cut"), "{said:?}");
    // so do the objects that stand on it
    assert!(footing(&scene, &"pocket".into(), Time::first(&scene)).is_empty() == Some(false));

    let again = works.work(&plate("add"), ["pocket"]);
    assert_eq!(holds(&again, "pocket", places), [true, false, false, true]);
    assert!(again.wrong.is_empty() && without(&again, "pocket").is_empty());
}

/// Of two cutters one can't be made: the other still cuts. When none is left, the cut itself goes.
#[test]
fn a_cutter_that_cannot_be_made_costs_only_its_own_cut() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "plate", "field_box", [("size", [0.4, 0.26, 0.08].into())]);
    node(&mut scene, "small", "field_box", [("size", [0.05; 3].into())]);
    node(&mut scene, "broken", "field_curve", []);
    node(&mut scene, "cut", "field_boolean", [("mode", "subtract".into())]);
    wire(&mut scene, "plate.field", "cut.a");
    wire(&mut scene, "broken.field", "cut.b");
    wire(&mut scene, "small.field", "cut.b");
    let results = works.work(&scene, ["cut"]);
    assert_eq!(holds(&results, "cut", [[0.0; 3], [0.1, 0.0, 0.0]]), [false, true]);
    assert_eq!(without(&results, "cut").len(), 1, "{:?}", results.wrong);

    node(&mut scene, "small", "field_curve", []);
    let results = works.work(&scene, ["cut"]);
    assert_eq!(holds(&results, "cut", [[0.0; 3], [0.1, 0.0, 0.0]]), [true, true]);
    assert!(
        results.all[&want("cut")].without.contains(&"cut".into()),
        "{:?}",
        results.wrong
    );
}

/// A mesh that can't be made of a shape: the shape stays, and a step for meshes after it waits.
#[test]
fn what_makes_a_mesh_of_a_shape_gives_the_shape() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "box", "field_box", [("size", [0.4, 0.26, 0.08].into())]);
    set(
        &mut scene,
        "mesh",
        "field_to_mesh",
        r#"{"bounds": "box", "bounds_min": [1, 1, 1], "bounds_max": [0, 0, 0]}"#,
    );
    node(&mut scene, "moved", "value_position_set", []);
    wire(&mut scene, "box.field", "mesh.field");
    wire(&mut scene, "mesh.geometry", "moved.geometry");
    let results = works.work(&scene, ["moved"]);
    assert_eq!(holds(&results, "moved", [[0.0; 3]]), [true], "{:?}", results.wrong);
    assert_eq!(results.wrong["moved"], Wrong::Waits("mesh".into()));
}

/// A zone runs on without the step in it. One that can't run at all gives what goes into its start, not its first piece.
#[test]
fn a_zone_goes_on_and_says_so() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "grid", "grid", []);
    node(&mut scene, "a", "foreach_begin", []);
    node(
        &mut scene,
        "lift",
        "value_position_set",
        [("offset", [0.0, 0.0, 1.0].into())],
    );
    node(&mut scene, "sort", "shape_sort", [("on", "vertex".into())]);
    node(&mut scene, "b", "foreach_end", []);
    for (from, to) in [
        ("grid.geometry", "a.geometry"),
        ("a.piece", "lift.geometry"),
        ("lift.geometry", "sort.geometry"),
        ("sort.geometry", "b.piece"),
        ("a.zone", "b.zone"),
    ] {
        wire(&mut scene, from, to);
    }
    let results = works.work(&scene, ["b", "grid"]);
    let many = |results: &Results, of: &str| geometry(results, of).points.many();
    assert_eq!(many(&results, "b"), many(&results, "grid"));
    let place = geometry(&results, "b").points.get("P").unwrap().all::<f32>().unwrap();
    assert_eq!(place[2], 1.0);
    assert_eq!(without(&results, "b").len(), 1, "{:?}", results.wrong);
    assert!(matches!(&results.wrong["sort"], Wrong::Failed(_)));
}

const SLOW: &[NodeCode] = &[
    NodeCode {
        of: "attribute_create",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            std::thread::sleep(Duration::from_millis(1100));
            Ok(vec![call.geometry("geometry")?.into_owned().into()])
        },
    },
    NodeCode {
        of: "attribute_delete",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |_| anyhow::bail!("it has no such attribute"),
    },
];

/// What is slow is kept on the disk, and read there the next time without a look at what comes before it. So nothing is kept that lacks
/// a step, or the next time nobody would hear of it.
#[test]
fn what_lacks_a_step_says_so_the_next_time_too() {
    let folder = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    node(&mut scene, "grid", "grid", []);
    node(&mut scene, "fails", "attribute_delete", []);
    node(&mut scene, "slow", "attribute_create", []);
    node(&mut scene, "whole", "attribute_create", []);
    wire(&mut scene, "grid.geometry", "fails.geometry");
    wire(&mut scene, "fails.geometry", "slow.geometry");
    wire(&mut scene, "grid.geometry", "whole.geometry");
    for _ in 0..2 {
        let works = Works::in_folder(folder.path(), true, 2, 1 << 30, SLOW);
        let results = works.work(&scene, ["slow", "whole"]);
        assert_eq!(without(&results, "slow"), ["fails: it has no such attribute"]);
        assert!(without(&results, "whole").is_empty());
        std::thread::sleep(Duration::from_millis(500));
        works.jobs.end();
        works.store.close();
    }
}
