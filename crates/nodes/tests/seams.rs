// SPDX-License-Identifier: GPL-3.0-or-later
//! A seam bulges past what it joins, and what is bent or stretched moves far when it is made thicker. It was cut off, and left a hole.

mod works;

use orrastra_scene::Scene;
use works::{Works, geometry, node, wire};

/// Fails when the mesh of this node has a side with a face on one side only.
fn no_hole(works: &Works, scene: &Scene, mesh: &str) {
    let made = geometry(&works.work(scene, [mesh]), mesh).held_now().unwrap();
    let mut sides: Vec<_> = (0..made.faces())
        .flat_map(|i| made.sides(i).collect::<Vec<_>>())
        .collect();
    assert!(!sides.is_empty(), "{mesh}: nothing was made");
    sides.sort_unstable();
    let open = sides.iter().filter(|[a, b]| sides.binary_search(&[*b, *a]).is_err());
    assert_eq!(open.count(), 0, "{mesh}: open sides");
}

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
        no_hole(&works, &scene, &format!("{seam} mesh"));
    }
}

#[test]
fn what_is_stretched_or_bent_and_then_thicker_has_no_hole() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "box", "field_box", [("rotation", [35.0, 0.0, 0.0].into())]);
    let all = ["stretched", "bent", "twisted", "tapered", "along"];
    let scale = ("scale", [0.4, 1.0, 1.9].into());
    node(&mut scene, "stretched", "field_stretch", [scale]);
    for (bent, mode) in [("bent", "bend"), ("twisted", "twist"), ("tapered", "taper")] {
        let settings = [("mode", mode.into()), ("angle", 110.0.into()), ("factor", 0.5.into())];
        node(&mut scene, bent, "field_simple_deform", settings);
    }
    let points = "[[0, 0, 0], [0.2, 0, 0], [0.7, 0.7, 0.1], [1.4, 0.5, 0.3]]";
    let settings = [("points", points.into()), ("type", "poly".into())];
    node(&mut scene, "curve", "field_spline", settings);
    node(&mut scene, "along", "field_curve_deform", []);
    wire(&mut scene, "curve.field", "along.curve");
    for made in all {
        let (thick, mesh) = (format!("{made} thick"), format!("{made} mesh"));
        node(&mut scene, &thick, "field_offset", [("amount", 0.1.into())]);
        node(&mut scene, &mesh, "field_to_mesh", [("resolution", 48.0.into())]);
        wire(&mut scene, "box.field", &format!("{made}.field"));
        wire(&mut scene, &format!("{made}.field"), &format!("{thick}.field"));
        wire(&mut scene, &format!("{thick}.field"), &format!("{mesh}.field"));
    }
    for made in all {
        no_hole(&works, &scene, &format!("{made} mesh"));
    }
}

/// A box round a shape that grew with every step took the cells away from what is in it: 300 rivets were hardly there any more.
#[test]
fn many_small_seams_leave_the_mesh_as_fine() {
    let works = Works::new(4, 1 << 30, &[]);
    let faces = |seam: &str| {
        let mut scene = Scene::new();
        node(&mut scene, "0", "field_box", []);
        for i in 1..=100 {
            let at = [f64::from(i % 10) * 0.08 - 0.36, f64::from(i / 10) * 0.08 - 0.36, 0.5];
            let rivet = format!("rivet {i}");
            let settings = [("size", [0.02; 3].into()), ("center", at.into())];
            node(&mut scene, &rivet, "field_box", settings);
            let settings = [("seam", seam.into()), ("radius", 0.02.into())];
            node(&mut scene, &i.to_string(), "field_boolean", settings);
            wire(&mut scene, &format!("{}.field", i - 1), &format!("{i}.a"));
            wire(&mut scene, &format!("{rivet}.field"), &format!("{i}.b"));
        }
        node(&mut scene, "mesh", "field_to_mesh", [("resolution", 64.0.into())]);
        wire(&mut scene, "100.field", "mesh.field");
        geometry(&works.work(&scene, ["mesh"]), "mesh")
            .held_now()
            .unwrap()
            .faces()
    };
    let sharp = faces("sharp");
    for seam in ["round", "stairs"] {
        let made = faces(seam);
        assert!(made * 10 > sharp * 8, "{seam}: {made} faces, {sharp} with sharp ones");
    }
}
