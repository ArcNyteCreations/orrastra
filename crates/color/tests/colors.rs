// SPDX-License-Identifier: GPL-3.0-or-later
use orrastra_color::{Check, Colors, Grade, Output, ZONES, balance, looks, view, views};

fn colors(name: &str, output: Output) -> Colors {
    let grade = Grade {
        view: view(name).unwrap(),
        ..Default::default()
    };
    Colors::new(&grade, output, Check::None, None)
}

/// Light, spread over 24 stops, the same every time.
fn lights(many: u32) -> impl Iterator<Item = [f32; 3]> {
    let part = |i: u32, k: u32| {
        let h = i.wrapping_mul(3).wrapping_add(k).wrapping_mul(2_654_435_761);
        let h = h.rotate_left(13).wrapping_mul(3_266_489_917);
        (h ^ (h >> 15)) as f32 / 4_294_967_296.0
    };
    (0..many).map(move |i| [0, 1, 2].map(|k| (part(i, k) * 24.0 - 16.0).exp2()))
}

/// A scene names its view, so none may ever look different from here on: an improved one gets a name of its own. AgX and the white
/// balance are the old app's numbers, ACES 2.0 is what OpenColorIO 2.6 gives.
#[test]
fn a_view_never_changes() {
    const LIGHTS: [[f32; 3]; 7] = [
        [0.18; 3],
        [1.0; 3],
        [4.0, 0.2, 0.05],
        [1.2, 0.7, 0.5],
        [0.0, 0.0, 8.0],
        [0.3, 0.02, 0.4],
        [0.02; 3],
    ];
    #[rustfmt::skip]
    let all = [
        ("Standard", [[117.6; 3], [255.0; 3], [255.0, 123.6, 63.2], [255.0, 217.8, 187.5], [0.0, 0.0, 255.0], [148.8, 38.7, 169.6], [38.7; 3]]),
        ("Orrastra", [[117.6; 3], [224.5; 3], [247.8, 128.0, 104.9], [230.0, 183.7, 159.7], [113.0, 157.1, 251.5], [148.8, 38.7, 169.6], [38.7; 3]]),
        ("AgX", [[127.6; 3], [201.9; 3], [252.5, 156.2, 131.8], [209.8, 188.8, 175.6], [178.1, 178.1, 255.0], [154.9, 66.8, 168.9], [36.7; 3]]),
        ("ACES 2.0", [[89.0; 3], [180.2; 3], [255.0, 134.4, 106.9], [189.0, 163.9, 151.2], [129.3, 141.7, 255.0], [112.4, 17.3, 128.6], [9.8; 3]]),
        ("Khronos PBR Neutral", [[104.6; 3], [239.3; 3], [253.1, 155.9, 150.3], [244.5, 192.7, 166.0], [188.9, 188.9, 254.1], [144.9, 8.2, 166.3], [8.2; 3]]),
        ("Raw", [[45.9; 3], [255.0; 3], [255.0, 51.0, 12.8], [255.0, 178.5, 127.5], [0.0, 0.0, 255.0], [76.5, 5.1, 102.0], [5.1; 3]]),
    ];
    assert_eq!(all.len(), views().len());
    for (name, shown) in all {
        let colors = colors(name, Output::Srgb);
        for (light, wants) in LIGHTS.into_iter().zip(shown) {
            let got = colors.of(light, [0, 0]).map(|x| x * 255.0);
            let off = (0..3).map(|k| (got[k] - wants[k]).abs()).fold(0.0, f32::max);
            assert!(off < 0.35, "{name}: {light:?} is {got:?}, not {wants:?}");
        }
    }
    let warm = [
        [0.800_146, -0.368_730, -0.075_983],
        [0.017_322, 1.132_412, -0.029_753],
        [0.036_077, 0.132_588, 2.530_455],
    ];
    let odd = [
        [0.465_893, -1.849_642, -0.095_719],
        [0.091_630, 2.164_116, 0.009_992],
        [0.022_456, 0.014_188, 1.872_883],
    ];
    for (got, wants) in [(balance(3200.0, 0.0), warm), (balance(1500.0, -100.0), odd)] {
        let off = got.as_flattened().iter().zip(wants.as_flattened());
        assert!(off.clone().all(|(a, b): (&f32, &f32)| (a - b).abs() < 1e-4), "{got:?}");
    }
}

/// The table is as good as the formula behind it: at most 1.5 of 255 steps off, in 99 of 100 colors.
#[test]
fn a_table_is_as_good_as_its_formula() {
    for (view, look) in views().iter().zip(looks()) {
        let grade = Grade {
            view,
            look,
            ..Default::default()
        };
        let colors = Colors::new(&grade, Output::Srgb, Check::None, None);
        let off = |light| {
            let (a, b) = (colors.of(light, [0, 0]), colors.exact(light));
            (0..3).map(|k| (a[k] - b[k].clamp(0.0, 1.0)).abs()).fold(0.0, f32::max) * 255.0
        };
        let mut all: Vec<f32> = lights(50_000).map(off).collect();
        all.sort_by(f32::total_cmp);
        let most = all[all.len() * 99 / 100];
        assert!(most < 1.5, "{}, {}: {most}", view.name, look.name);
    }
}

/// A dark ramp, as in fog: where 8 bits have a dozen steps, every place still has the right brightness on average, so no edge can be seen.
/// Without the grain the same ramp is off by a third of a step and more.
#[test]
fn a_dark_ramp_has_no_steps() {
    let most_off = |dither, from: f32| {
        let colors = Colors::new(
            &Grade {
                dither,
                ..Default::default()
            },
            Output::Srgb,
            Check::None,
            None,
        );
        let light = |x: u32| [from + 0.004 * x as f32 / 2048.0; 3];
        let mut most: f32 = 0.0;
        for block in 0..64 {
            let (mut got, mut wants) = (0.0, 0.0);
            for x in block * 32..(block + 1) * 32 {
                for y in 0..64 {
                    got += f32::from(colors.bytes(light(x), [x, y])[1]) / 2048.0;
                    wants += colors.of(light(x), [x, y])[1] * 255.0 / 2048.0;
                }
            }
            most = most.max((got - wants).abs());
        }
        most
    };
    for from in [0.0, 0.002, 0.996] {
        assert!(most_off(1.0, from) < 0.08, "from {from}: {}", most_off(1.0, from));
    }
    assert!(most_off(0.0, 0.002) > 0.35, "{}", most_off(0.0, 0.002));
    let colors = colors("Standard", Output::Srgb);
    for i in 0..4096 {
        let at = [i % 64, i / 64];
        assert_eq!(
            (colors.bytes([0.0; 3], at), colors.bytes([1.0; 3], at)),
            ([0; 3], [255; 3])
        );
    }
    assert_eq!(colors.bytes([f32::INFINITY; 3], [0, 0]), [255; 3]);
}

/// Lamps of one color from dim to blinding, colors that no screen has, and light that is far too strong: always a color, never a jump, and
/// in our own view no color turns into another.
#[test]
fn strong_and_strange_light_stays_a_color() {
    let lamps = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.3, 0.0],
        [1.0, 0.0, 0.6],
        [1.0, -0.2, 0.1],
        [-0.3, 0.2, 1.0],
        [0.4, 1.0, -0.4],
    ];
    for view in views() {
        let colors = colors(view.name, Output::Srgb);
        for lamp in lamps {
            let mut last = [0.0; 3];
            for i in 0..=600 {
                let bright = (i as f32 / 20.0 - 16.0).exp2(); // 1/65536 to 16384
                let now = colors.of(lamp.map(|x| x * bright), [0, 0]);
                assert!(now.iter().all(|x| (0.0..=1.0).contains(x)), "{}: {now:?}", view.name);
                let jump = (0..3).map(|k| (now[k] - last[k]).abs()).fold(0.0, f32::max);
                assert!(jump < 0.06, "{}: {lamp:?} times {bright} jumps to {now:?}", view.name);
                if view.name == "Orrastra" {
                    for (a, b) in [(0, 1), (1, 2), (2, 0), (1, 0), (2, 1), (0, 2)] {
                        let swapped = lamp[a].max(0.0) > lamp[b].max(0.0) && now[a] < now[b] - 0.002;
                        assert!(!swapped, "{lamp:?} times {bright} is {now:?}");
                    }
                }
                last = now;
            }
        }
    }
}

/// On an HDR screen ordinary things look as on any other, and only lamps get brighter.
#[test]
fn an_hdr_screen_adds_only_brightness() {
    let (usual, bright) = (
        colors("Orrastra", Output::Srgb),
        colors("Orrastra", Output::Bright(4.0)),
    );
    for light in [[0.02; 3], [0.18; 3], [0.45, 0.3, 0.2]] {
        let (a, b) = (usual.of(light, [0, 0]), bright.of(light, [0, 0]));
        assert!((0..3).all(|k| (a[k] - b[k]).abs() < 0.004), "{light:?}: {a:?}, {b:?}");
    }
    let [lamp, most] = [16.0, 1e9].map(|l| bright.of([l; 3], [0, 0])[0]);
    // as the screen takes it: 4 times white is 1.82
    assert!(lamp > 1.5 && lamp <= most && most < 1.83, "{lamp}, {most}");
}

#[test]
fn false_colors_go_by_the_light() {
    let exposed = Grade {
        view: view("AgX").unwrap(),
        exposure: 3.0,
        ..Default::default()
    };
    let colors = Colors::new(&exposed, Output::Srgb, Check::FalseColor, None);
    for (light, name) in [
        (0.18 / 8.0, "Middle gray"),
        (0.18, "White paper in the sun"),
        (0.0, "Black"),
        (900.0, "Far too bright"),
    ] {
        let zone = ZONES.iter().find(|z| z.name == name).unwrap();
        assert_eq!(colors.of([light; 3], [3, 4]), zone.color, "{light}");
    }
    let clipping = Colors::new(&Grade::default(), Output::Srgb, Check::Clipping, None);
    let row = |light: f32| {
        (0..16)
            .map(|x| clipping.of([light; 3], [x, 0]))
            .filter(|c| c[0] != c[1])
            .count()
    };
    assert_eq!([row(0.5), row(1.01), row(0.0)], [0, 8, 8]);
}
