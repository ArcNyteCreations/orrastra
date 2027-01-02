// SPDX-License-Identifier: GPL-3.0-or-later
//! A loft goes through the sections that its settings write down, and says in words what is wrong with one.

mod works;

use orrastra_field::Gauge;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time};
use orrastra_scene::Scene;

use works::{Works, node, want};

fn made(works: &Works, sections: &str) -> Result<Gauge, String> {
    let mut scene = Scene::new();
    node(&mut scene, "it", "loft", [("sections", sections.into())]);
    let results = works.ask_at(&scene, Time { frame: 0.0, fps: 24.0 }, vec![want("it")], Urgency::View);
    if !results.wrong.is_empty() {
        return Err(format!("{:?}", results.wrong));
    }
    match results.all[&want("it")].data.as_deref() {
        Some([Data::Field(shape)]) => Ok(Gauge::new(shape)),
        _ => panic!("no loft"),
    }
}

#[test]
fn sections_are_where_they_are_written() {
    let works = Works::new(4, 1 << 30, &[]);
    // from a square hole's outline, drawn beside the middle, to a circle and a box that is turned; in any order
    let sections = r#"[
        {"z": 2, "shape": "box", "size": [2, 1], "at": [0, 1], "turn": 90},
        {"z": 0, "shape": "drawn", "points": [[1, 0], [3, 0], [3, 2], [1, 2]]},
        {"z": 1, "size": [1, 1]}
    ]"#;
    let gauge = made(&works, sections).unwrap();
    let mut probe = gauge.probe();
    for (p, is_in) in [
        ([1.05, 0.05, 1e-6], true),
        ([2.95, 1.95, 1e-6], true),
        ([0.95, 1.0, 1e-6], false),
        ([0.35, 0.35, 1.0], true),
        ([0.36, 0.36, 1.0], false),
        ([0.45, 1.95, 2.0 - 1e-6], true),
        ([0.55, 1.0, 2.0 - 1e-6], false),
    ] {
        assert_eq!(probe.value(p) < 0.0, is_in, "{p:?}");
    }
    assert!((gauge.tight()[1][2] - 2.0).abs() < 1e-5 && gauge.tight()[0][2].abs() < 1e-5);
    for (wrong, says) in [
        (r#"[{"z": 0, "size": [1, 1]}]"#, "at least two"),
        (r#"[{"z": 0, "size": [1, 1]}, {"z": 0, "size": [1, 1]}]"#, "same height"),
        (r#"[{"z": 0, "size": [1, 1]}, {"z": 1, "size": [1, 0]}]"#, "Section 2"),
    ] {
        let Err(said) = made(&works, wrong) else {
            panic!("{wrong} made something")
        };
        assert!(said.contains(says), "{said}");
    }
}
