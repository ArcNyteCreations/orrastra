// SPDX-License-Identifier: GPL-3.0-or-later
//! What the settings of smoke make of it.

mod works;

use std::sync::Arc;

use orrastra_nodes::Data;
use orrastra_nodes::smoke::Smoke;
use orrastra_scene::{Scene, Value};

use works::{Works, node, want};

fn smoke<const N: usize>(works: &Works, settings: [(&str, Value); N]) -> Arc<Smoke> {
    let mut scene = Scene::new();
    node(&mut scene, "a", "smoke", settings);
    match works.work(&scene, ["a"]).all[&want("a")].data.as_deref() {
        Some([Data::Smoke(smoke)]) => smoke.clone(),
        _ => panic!("no smoke"),
    }
}

/// An even block is as thick at its edge as inside. Billows leave the sides empty and take more the more there are of them, and the color
/// of smoke doesn't work it out again.
#[test]
fn smoke_is_as_its_settings_say() {
    let works = Works::new(4, 1 << 28, &[]);
    let even = smoke(
        &works,
        [
            ("shape", "box".into()),
            ("softness", 0.0.into()),
            ("billows", 0.0.into()),
            ("cells", 24.0.into()),
            ("size", [1.0, 1.0, 3.0].into()),
        ],
    );
    assert_eq!(even.bricks.bricks(), [1, 1, 3]);
    assert!(even.bricks.most().iter().all(|m| *m == 1.0) && even.bricks.most().len() == 3);
    let full = |corner: &u32| [corner & 0xffff, corner >> 16] == [65535; 2];
    assert!(
        even.bricks
            .corners()
            .iter()
            .enumerate()
            .all(|(i, c)| full(c) || i % 365 == 364)
    );

    let much = |smoke: &Smoke| {
        let bricks = smoke.bricks.corners().chunks(365).zip(smoke.bricks.most());
        let sum = |corners: &[u32]| corners.iter().map(|c| f64::from((c & 0xffff) + (c >> 16))).sum::<f64>();
        bricks
            .map(|(corners, most)| sum(corners) * f64::from(*most))
            .sum::<f64>()
    };
    for shape in ["ball", "box", "plume"] {
        let with = |billows: f64| {
            let settings = [
                ("shape", shape.into()),
                ("billows", billows.into()),
                ("cells", 32.0.into()),
            ];
            smoke(&works, settings)
        };
        let [none, some, many] = [0.0, 0.5, 1.0].map(|b| much(&with(b)));
        assert!(
            none > some && some > 1.2 * many && many > 0.02 * none,
            "{shape}: {none} {some} {many}"
        );
        // the corner of its box
        assert_eq!(with(1.0).bricks.corners()[0] & 0xffff, 0, "{shape}");
    }
    // a hotter fire is brighter and bluer, and only one that is switched on glows
    let hot = |kelvin: f64, fire: bool| {
        let settings = [
            ("shape", "flame".into()),
            ("cells", 32.0.into()),
            ("fire", fire.into()),
            ("temperature", kelvin.into()),
        ];
        let fire = smoke(&works, settings);
        let sum = |k: usize| {
            fire.bricks
                .fires()
                .iter()
                .map(|f| f64::from(f.mean[k]) * (f.cells * f.cells * f.cells) as f64)
                .sum::<f64>()
                * fire.bright
        };
        [sum(0), sum(1), sum(2)]
    };
    let [red, yellow] = [1200.0, 1800.0].map(|k| hot(k, true));
    assert!(yellow[0] > 50.0 * red[0] && red[0] > 0.0, "{red:?} {yellow:?}");
    assert!(red[1] / red[0] < yellow[1] / yellow[0], "{red:?} {yellow:?}");
    assert_eq!(hot(1800.0, false), [0.0; 3]);
    let [white, black] = [1.0, 0.0].map(|c| smoke(&works, [("cells", 32.0.into()), ("color", [c; 3].into())]));
    assert!(Arc::ptr_eq(&white.bricks, &black.bricks) && white.color != black.color);
}
