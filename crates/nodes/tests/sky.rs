// SPDX-License-Identifier: GPL-3.0-or-later
//! The clear sky against the shader that its model was published with.

mod works;

use orrastra_geometry::{Dots, LightPicture, Picture};
use orrastra_nodes::Data;
use orrastra_nodes::sky::{Air, sunlight};
use orrastra_scene::Scene;

use works::{Works, node, want};

type Seen = ([usize; 2], [f64; 3]);

#[test]
fn a_clear_sky_is_as_its_model_was_published() {
    let works = Works::new(4, 1 << 28, &[]);
    // how high the sun and who looks stand, and what is in the air; then some dots, counted from below, and the sun itself
    #[rustfmt::skip]
    let cases: [([f64; 5], &[Seen], [f64; 3]); 5] = [
        ([60.0, 100.0, 1.0, 1.0, 1.0], &[
            ([0, 250], [1.5411, 2.9391, 5.8025]), ([255, 150], [14.174, 17.507, 18.652]), ([120, 200], [2.1594, 4.2079, 8.0602]),
            ([200, 133], [16.71, 16.349, 15.76]), ([60, 129], [13.99, 14.099, 14.332]), ([128, 100], [0.4414, 0.65895, 1.1387]),
        ], [201.78, 173.51, 137.07]),
        ([15.0, 100.0, 1.0, 1.0, 1.0], &[
            ([0, 250], [0.59553, 1.2253, 2.5907]), ([255, 150], [57.248, 50.579, 34.844]),
        ], [158.39, 117.08, 66.265]),
        ([2.0, 1500.0, 1.0, 3.0, 1.0], &[([255, 150], [30.933, 16.452, 4.4287])], [59.704, 22.396, 1.6436]),
        ([-4.0, 100.0, 1.0, 1.0, 2.0], &[([255, 150], [0.20971, 0.16855, 0.24472])], [0.0; 3]),
        ([30.0, 12000.0, 2.0, 0.5, 0.0], &[([200, 133], [12.015, 16.299, 18.001])], [216.97, 189.59, 152.99]),
    ];
    for ([high, altitude, air, dust, ozone], dots, sun) in cases {
        let air = Air {
            altitude,
            air,
            dust,
            ozone,
        };
        let same = |got: [f64; 3], wants: [f64; 3], what: &str| {
            let most = wants.iter().fold(0.05, |m: f64, x| m.max(*x));
            let off = (0..3).map(|k| (got[k] - wants[k]).abs() / most).fold(0.0, f64::max);
            assert!(off < 0.02, "the sun at {high}, {what}: {got:?}, not {wants:?}");
        };
        let picture = air.picture(high, &works.bench()).unwrap();
        let Dots::Reals(all) = picture.dots() else { panic!() };
        for ([x, y], wants) in dots {
            let [r, g, b, _] = all[y * picture.size()[0] + x].map(f64::from);
            same([r, g, b], *wants, &format!("{x} {y}"));
        }
        same(sunlight(&air, high, 0.545), sun, "itself");
    }
}

/// Light too bright for a file's half numbers is as bright as they get, and a blurred picture has as much light as before, with its sun in it.
#[test]
fn no_light_of_a_sky_is_lost() {
    let (wide, high) = (256, 128);
    let dot = |i: usize| match i {
        // straight ahead, at the level
        20_608 => [f32::INFINITY, 1000.0, 10.0, 1.0],
        _ => [1.0, 1.0, if i > 16_384 { 2.0 } else { 0.0 }, 1.0],
    };
    let dots = Dots::Reals((0..wide * high).map(dot).collect());
    let picture = LightPicture::new(&Picture::new(wide, dots), false, 1.0);
    let mean = picture.mean();
    assert!(mean[0] > 1.5 && mean[1] > 1.0 && mean[2] > 0.9, "{mean:?}");

    let sun = [3.0, 2.0, 1.0];
    for over in [2.0, 30.0, 90.0] {
        let blurred = picture.blurred(over, Some(([0.6, 0.0, 0.8], sun))).mean();
        for k in 0..3 {
            let wants = mean[k] + sun[k] / (4.0 * std::f64::consts::PI);
            assert!(
                (blurred[k] / wants - 1.0).abs() < 0.05,
                "blurred by {over}: {blurred:?}, {k} not {wants}"
            );
        }
    }
}

#[test]
fn a_sky_without_colors_has_a_sun_without_them() {
    let works = Works::new(4, 1 << 28, &[]);
    let mut scene = Scene::new();
    node(
        &mut scene,
        "a",
        "sky",
        [
            ("sun_elevation", 5.0.into()),
            ("saturation", 0.0.into()),
            ("blur", 20.0.into()),
        ],
    );
    let results = works.work(&scene, ["a"]);
    let Some([Data::Sky(sky)]) = results.all[&want("a")].data.as_deref() else {
        panic!()
    };
    let [r, g, b] = sky.sun.unwrap().light;
    assert!(r > 1.0 && (r - b).abs() < 1e-9 && (r - g).abs() < 1e-9, "{r} {g} {b}");
    // out of focus the sun is still there
    let behind = sky.background.as_ref().unwrap().picture.as_ref().unwrap().mean()[1];
    let before = sky.picture.as_ref().unwrap().mean()[1];
    assert!(
        (behind - before - g / (4.0 * std::f64::consts::PI)).abs() < 0.01 * behind,
        "{before} {behind} {g}"
    );
}
