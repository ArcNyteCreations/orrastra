// SPDX-License-Identifier: GPL-3.0-or-later
//! Two boxes whose tops are level: a seam between them bulges past both. What bulged was cut off, and left a hole.

mod works;

use orrastra_scene::Scene;
use works::{Works, geometry, node, wire};

#[test]
fn a_seam_between_level_sides_leaves_no_hole() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "a", "field_box", []);
    node(&mut scene, "b", "field_box", [("center", [0.12, 0.13, 0.0].into())]);
    let seams = ["round", "chamfer", "columns", "stairs", "pipe", "tongue"];
    for seam in seams {
        let settings = [("seam", seam.into()), ("radius", 0.1.into())];
        node(&mut scene, seam, "field_boolean", settings);
        wire(&mut scene, "a.field", &format!("{seam}.a"));
        wire(&mut scene, "b.field", &format!("{seam}.b"));
        let mesh = format!("{seam} mesh");
        node(&mut scene, &mesh, "field_to_mesh", [("resolution", 48.0.into())]);
        wire(&mut scene, &format!("{seam}.field"), &format!("{mesh}.field"));
    }
    for seam in seams {
        let mesh = format!("{seam} mesh");
        let results = works.work(&scene, [&*mesh]);
        let made = geometry(&results, &mesh).held_now().unwrap();
        let mut sides: Vec<_> = (0..made.faces())
            .flat_map(|i| made.sides(i).collect::<Vec<_>>())
            .collect();
        assert!(!sides.is_empty(), "{seam}: nothing was made");
        sides.sort_unstable();
        let open = sides.iter().filter(|[a, b]| sides.binary_search(&[*b, *a]).is_err());
        assert_eq!(open.count(), 0, "{seam}: open sides");
    }
}
