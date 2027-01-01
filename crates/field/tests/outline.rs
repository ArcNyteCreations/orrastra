// SPDX-License-Identifier: GPL-3.0-or-later
//! The line around an outline, with sides that are parts of circles, and more than one line for what has holes.

use std::f64::consts::{PI, TAU};

use orrastra_field::outline::{
    LIFTED, LinePoint, area, bounds, circle, fitted, from_side, in_pieces, is_inside, moved, side, sides,
    straight_line, ways, with_ways,
};

/// Two halves of a circle and a round hole in it, and a slot.
fn plate() -> Vec<LinePoint> {
    vec![
        [-2.0, 0.0, 1.0],
        [2.0, 0.0, 1.0],
        [-2.0, 0.0, LIFTED],
        [-0.5, 0.0, -1.0],
        [0.5, 0.0, -1.0],
        [-0.5, 0.0, LIFTED],
    ]
}

/// A line with turns of every kind: straight, nearly straight, both ways, and round by more than half.
fn any(seed: usize) -> Vec<LinePoint> {
    let x = |i: usize| ((seed * 31 + i) as f64 * 12.9898).sin() * 43758.5453 % 1.0;
    let bends = [0.0, 1e-9, 0.3, -0.3, 1.7, -1e-5, 1.0];
    (0..5 + seed % 9)
        .map(|i| {
            let (turn, far) = (TAU * i as f64 / (5 + seed % 9) as f64, 1.0 + 0.4 * x(i));
            [far * turn.cos(), far * turn.sin(), bends[(seed + i * i) % 7]]
        })
        .collect()
}

#[test]
fn a_round_side_is_part_of_a_circle() {
    for (x, y) in [
        (0.0, 0.0),
        (0.3, 0.0),
        (1.0, 0.0),
        (0.9, -0.7),
        (-2.5, 1.0),
        (0.0, 1.9),
        (2.0, 2.0),
    ] {
        let r = f64::hypot(x, y);
        let far = sides(&plate())
            .map(|i| from_side([x, y], &plate(), i)[0])
            .fold(9.0, f64::min);
        assert!((far - (r - 2.0).abs().min((r - 0.5).abs())).abs() < 1e-12, "{x} {y}");
        assert_eq!(is_inside(&plate(), [x, y]), r < 2.0 && r > 0.5, "{x} {y}");
    }
    assert!((area(&plate()) - 2.0 * PI * (4.0 - 0.25)).abs() < 1e-12);
    for (a, b) in bounds(&plate()).iter().flatten().zip([-2.0, -2.0, 2.0, 2.0]) {
        assert!((a - b).abs() < 1e-12);
    }
    for (line, r) in [(moved(&plate(), 0.1), [1.9, 0.6]), (moved(&plate(), -0.1), [2.1, 0.4])] {
        for (i, r) in [0, 1, 3, 4].into_iter().zip([r[0], r[0], r[1], r[1]]) {
            let (ends, bend) = side(&line, i);
            let (middle, is) = circle(ends, bend).unwrap();
            assert!((is - r).abs() < 1e-12 && middle[0].hypot(middle[1]) < 1e-12);
        }
    }
}

/// The same as of a line of very many short straight sides.
#[test]
fn any_line_is_as_its_pieces() {
    for seed in 0..60 {
        let line = any(seed);
        let fine = straight_line(in_pieces(&line, 0.002));
        let far = |line: &[LinePoint], p| sides(line).map(|i| from_side(p, line, i)[0]).fold(f64::MAX, f64::min);
        for k in 0..60 {
            let turn = k as f64 * 2.4;
            let r = 0.3 * (k as f64).sqrt();
            let p = [r * turn.cos(), r * turn.sin()];
            let (a, b) = (far(&line, p), far(&fine, p));
            assert!((a - b).abs() < 1e-5, "{seed} {p:?}: {a} {b}");
            assert!(a < 1e-5 || is_inside(&line, p) == is_inside(&fine, p), "{seed} {p:?}");
        }
        assert!((area(&line) - area(&fine)).abs() < 1e-4);
        let (a, b) = (bounds(&line), bounds(&fine));
        assert!(
            a.iter()
                .flatten()
                .zip(b.iter().flatten())
                .all(|(a, b)| (a - b).abs() < 1e-5),
            "{seed}"
        );
    }
}

/// An oval with a wave in it, as parts of circles: nowhere farther off than asked, without a kink, and with few of them.
#[test]
fn a_curve_becomes_parts_of_circles() {
    let at = |t: f64| [2.0 * t.cos(), t.sin() + 0.2 * (3.0 * t).sin()];
    let places: Vec<_> = (0..4000).map(|i| at(TAU * f64::from(i) / 4000.0)).collect();
    for (fine, most) in [(1e-3, 40), (1e-5, 180)] {
        let mut curve = with_ways(&places, true);
        curve.push(curve[0]);
        let line = fitted(&curve, fine);
        assert!(line.len() <= most, "{} sides", line.len());
        for p in &places {
            let far = (0..line.len())
                .map(|i| from_side(*p, &line, i)[0])
                .fold(f64::INFINITY, f64::min);
            assert!(far <= 1.01 * fine, "{far} at {p:?}");
        }
        for i in 0..line.len() {
            let [a, b] = ways(&line, i);
            let turns = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
            assert!(turns.abs() < 1e-4, "a kink of {turns}");
        }
    }
    // what is a circle already is two halves of one, and what is straight one side
    let circle: Vec<_> = (0..40)
        .map(|i| (TAU * f64::from(i) / 40.0).sin_cos())
        .map(|(y, x)| [x, y])
        .collect();
    let mut curve = with_ways(&circle, true);
    curve.push(curve[0]);
    let line = fitted(&curve, 1e-9);
    assert!(
        line.len() == 2 && line.iter().all(|p| (p[2] - 1.0).abs() < 1e-9),
        "{line:?}"
    );
    let line = fitted(&with_ways(&[[0.0, 0.0], [0.5, 1.0], [1.0, 2.0]], false), 1e-9);
    assert_eq!(line, [[0.0; 3]]);
}
