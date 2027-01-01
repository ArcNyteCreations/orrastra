// SPDX-License-Identifier: GPL-3.0-or-later
//! The clear sky against the shader that its model was published with.

mod works;

use orrastra_geometry::Dots;
use orrastra_nodes::sky::{Air, sunlight};

use works::Works;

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
