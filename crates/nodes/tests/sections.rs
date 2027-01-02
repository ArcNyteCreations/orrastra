// SPDX-License-Identifier: GPL-3.0-or-later
//! Sections are where they are written, reach as far as they say, and the ends of a part stay.

mod works;

use orrastra_field::Gauge;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time};
use orrastra_scene::Scene;

use works::{Works, node, want};

#[test]
fn a_part_follows_its_sections_as_far_as_they_reach() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    // a cylinder 2 high and 1 wide, which stands beside the middle
    let loft = r#"[{"z": 0, "size": [1, 1], "at": [3, 0]}, {"z": 2, "size": [1, 1], "at": [3, 0]}]"#;
    node(&mut scene, "part", "loft", [("sections", loft.into())]);
    let sections = r#"[{"at": 0.5, "size": [2, 2], "reach": 0.25}, {"at": 1.5, "size": [1, 1], "move": [0, 0.4]}]"#;
    node(
        &mut scene,
        "it",
        "flow",
        [("sections", sections.into()), ("middle", [3.0, 0.0, 0.0].into())],
    );
    works::wire(&mut scene, "part.field", "it.field");
    let results = works.ask_at(&scene, Time { frame: 0.0, fps: 24.0 }, vec![want("it")], Urgency::View);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    let Some([Data::Field(shape)]) = results.all[&want("it")].data.as_deref() else {
        panic!("no shape")
    };
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    for (p, on) in [
        ([3.5, 0.0, 1e-7], true),
        ([3.5, 0.0, 0.2], true),
        ([4.0, 0.0, 0.5], true),
        ([3.0, -1.0, 0.5], true),
        ([2.5, 0.0, 0.76], true),
        ([3.5, 0.4, 1.5], true),
        ([3.5, 0.0, 2.0 - 1e-7], true),
        ([3.5, 0.0, 1.5], false),
    ] {
        assert_eq!(probe.value(p).abs() < 1e-6, on, "{p:?}: {}", probe.value(p));
    }
}
