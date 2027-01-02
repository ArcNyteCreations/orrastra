// SPDX-License-Identifier: GPL-3.0-or-later
//! Bevels on edges that were picked, held against a ball or a flat cut that is worked out another way.

#[allow(dead_code)]
mod dice;
mod edges;

use std::sync::Arc;

use dice::{Dice, block};
use edges::*;
use orrastra_field::*;

/// What a round has to be: wherever there is new surface, a ball of that size touches it from inside and just fits into the sharp shape,
/// or for a filled one from outside. Gives the worst it is off and how many places were looked at.
fn balls(sharp: &Arc<Shape>, made: &Arc<Shape>, all: &Made, near: &[P3], r: f64, wide: f64) -> (f64, usize) {
    let (sharp, made) = (Gauge::new(sharp), Gauge::new(made));
    let (mut sharp, mut made, mut dice) = (sharp.probe(), made.probe(), Dice(3));
    let (mut worst, mut many) = (0f64, 0);
    for i in 0..4000 {
        let mut p = add(near[i % near.len()], dice.place(1.5 * wide));
        for _ in 0..60 {
            let v = made.value(p);
            p = sub(p, scale(made.normal(p, 1e-8), v));
        }
        let (v, n) = (made.value(p), made.normal(p, 1e-8));
        let old = sharp.value(p);
        if v.abs() > 1e-10 || old.abs() < 0.002 * r || long(sub(p, near[i % near.len()])) > 3.0 * wide {
            continue;
        }
        // just on a crease nothing says which way it faces
        let steps = (0..6).map(|i| {
            std::array::from_fn(|k| {
                if k == i / 2 {
                    1e-7 - 2e-7 * f64::from(i as u8 % 2)
                } else {
                    0.0
                }
            })
        });
        if steps
            .map(|to: P3| made.normal(add(p, to), 1e-8))
            .any(|m| long(sub(m, n)) > 2e-4)
        {
            continue;
        }
        // a wall it runs into comes to light under it
        let ends = |b: &Bevel| b.ends.iter().flatten().any(|e| e.wall.look(p).0.abs() < 1e-6);
        if all.all.iter().any(ends) {
            continue;
        }
        // between a round and an edge without one it goes over from the one to the other
        let changes = |b: &Bevel| {
            let ends = b.ends.iter().flatten().zip([&b.stops[0], &b.stops[b.stops.len() - 1]]);
            ends.into_iter()
                .any(|(e, stop)| e.beside[0] != e.beside[1] && long(sub(p, stop.at)) < 4.0 * r)
        };
        if all.all.iter().any(changes) {
            continue;
        }
        many += 1;
        let side = old.signum();
        let middle = add(p, scale(n, side * r));
        // it touches both walls of an edge, or a wall and the round of another edge
        let walls = |b: &Bevel| {
            let off = b.walls.map(|w| (w.look(middle).0 + r).abs());
            off[0].max(off[1])
        };
        let edge = all
            .all
            .iter()
            .filter(|b| b.outside == (side < 0.0))
            .map(walls)
            .fold(f64::INFINITY, f64::min);
        // a round that is filled in goes on where the outside edge beside it was cut off
        let rolls = |b: &Bevel| {
            let to = if b.outside { r } else { -r };
            let middle = add(p, scale(n, to));
            let [x, y] = b.walls.map(|w| w.look(middle).0 + r);
            let walls = b.ends.iter().flatten().map(|e| (e.wall.look(middle).0.abs() - r).abs());
            (x.hypot(y) - 2.0 * r).abs().max(walls.fold(f64::INFINITY, f64::min))
        };
        let off = all.all.iter().map(rolls).fold(edge, f64::min);
        worst = worst.max(off);
    }
    (worst, many)
}

/// Nowhere may the value jump, for a ray would go through there.
#[track_caller]
fn is_even(shape: &Arc<Shape>, near: &[P3], r: f64) {
    let gauge = Gauge::new(shape);
    let (mut probe, mut dice) = (gauge.probe(), Dice(7));
    for i in 0..30_000 {
        let p = add(near[i % near.len()], dice.place(2.5 * r));
        let q = add(p, dice.place(1e-3 * r));
        let (a, b) = (probe.value(p), probe.value(q));
        assert!(
            (a - b).abs() <= 1.67 * long(sub(p, q)) + 1e-9, // as steep as a bevel says it can be
            "jumps from {a} to {b} at {p:?}, {q:?}"
        );
    }
}

#[track_caller]
fn check(shape: &Arc<Shape>, at: &[(P3, P3)], r: f64) -> Made {
    check_at(shape, at, r, r)
}

/// The same when a round of `asked` comes out at `r`.
#[track_caller]
fn check_at(shape: &Arc<Shape>, at: &[(P3, P3)], asked: f64, r: f64) -> Made {
    let (new, made) = beveled(shape, at, round(asked), "b");
    let mut near: Vec<P3> = made.all.iter().flat_map(|b| b.stops.iter().map(|s| s.at)).collect();
    near.extend(at.iter().map(|(p, _)| *p));
    is_even(&new, &near, r);
    let (worst, many) = balls(shape, &new, &made, &near, r, asked);
    assert!(many > 10 && worst < 1e-3 * r, "off by {worst} of {r}, {many} places");
    made
}

/// The middles of the edges of a box, each with a place to look at it from.
fn edges(at: P3, half: P3) -> Vec<(P3, P3)> {
    let mut all = vec![];
    for k in 0..3 {
        for i in 0..4 {
            let mut out = [0.0; 3];
            out[(k + 1) % 3] = if i & 1 == 0 { 1.0 } else { -1.0 };
            out[(k + 2) % 3] = if i & 2 == 0 { 1.0 } else { -1.0 };
            let p = add(at, [0, 1, 2].map(|i| out[i] * half[i]));
            all.push((p, add(p, scale(out, 0.1))));
        }
    }
    all
}

#[test]
fn rounds_of_a_cube_are_those_of_a_ball() {
    let half = [0.03, 0.02, 0.01];
    let shape = cube([0.0; 3], half, "a");
    let all = edges([0.0; 3], half);
    for some in [&all[..], &all[..1], &all[..5], &all[3..9]] {
        check(&shape, some, 0.004);
    }
    // so thin that the rounds of its two sides nearly touch
    let half = [0.03, 0.02, 0.0021];
    let shape = cube([0.0; 3], half, "a");
    let all = edges([0.0; 3], half);
    check(&shape, &all, 0.002);
    check(&shape, &all[..9], 0.002);
}

/// A plate with a block on it and a pocket in it: outside edges that run into a wall, inside edges, and corners of both.
/// The mark of a picked edge lies on what is seen of it: on the round, and on the sharp edge where there is no bevel.
#[test]
fn a_picked_edge_is_marked_on_its_round() {
    let sharp = cube([0.0; 3], [0.5; 3], "cube");
    let (made, _) = beveled(&sharp, &[([0.5, 0.0, 0.5], [3.0, 0.0, 3.0])], round(0.1), "round");
    let twin = Twin::new(&made);
    let mut sight = twin.sight();
    let there = 0.4 + 0.1 * 0.5f64.sqrt();
    let on = sight.drawn([0.5, 0.2, 0.5], [0.0, 1.0, 0.0]).unwrap();
    assert!(long(sub(on, [there, 0.2, there])) < 1e-4, "{on:?}");
    assert_eq!(sight.drawn([-0.5, 0.2, 0.5], [0.0, 1.0, 0.0]), Some([-0.5, 0.2, 0.5]));
    // an inside edge that is filled, where a block stands on a plate
    let plate = cube([0.0, 0.0, -0.6], [2.0, 2.0, 0.1], "plate");
    let stands = joined(&plate, vec![sharp], Operation::Union, "join");
    let (made, _) = beveled(&stands, &[([0.5, 0.0, -0.5], [3.0, 0.0, 2.0])], flat(0.1), "fill");
    let on = Twin::new(&made)
        .sight()
        .drawn([0.5, 0.2, -0.5], [0.0, 1.0, 0.0])
        .unwrap();
    assert!(long(sub(on, [0.55, 0.2, -0.45])) < 1e-4, "{on:?}");
}

fn plate() -> Arc<Shape> {
    let plate = cube([0.0; 3], [0.05, 0.05, 0.01], "plate");
    let with = joined(
        &plate,
        vec![cube([-0.02, 0.0, 0.015], [0.01, 0.015, 0.01], "block")],
        Operation::Union,
        "add",
    );
    joined(
        &with,
        vec![cube([0.02, 0.0, 0.01], [0.01, 0.015, 0.006], "pocket")],
        Operation::Subtract,
        "cut",
    )
}

#[test]
fn rounds_beside_a_wall_and_in_a_pocket_are_those_of_a_ball() {
    let shape = plate();
    // the foot of the block, and its upright edges
    let foot: Vec<_> = [
        [-0.03, 0.0, 0.01],
        [-0.01, 0.0, 0.01],
        [-0.02, 0.015, 0.01],
        [-0.02, -0.015, 0.01],
    ]
    .map(|p: P3| (p, add(p, [8.0 * (p[0] + 0.02), 8.0 * p[1], 0.1])))
    .into();
    let upright: Vec<_> = [
        [-0.03, 0.015, 0.018],
        [-0.01, 0.015, 0.018],
        [-0.03, -0.015, 0.018],
        [-0.01, -0.015, 0.018],
    ]
    .map(|p: P3| (p, add(p, [8.0 * (p[0] + 0.02), 8.0 * p[1], 0.0])))
    .into();
    // the floor of the pocket, its upright edges, and its rim
    let floor: Vec<_> = [
        [0.03, 0.0, 0.004],
        [0.01, 0.0, 0.004],
        [0.02, 0.015, 0.004],
        [0.02, -0.015, 0.004],
    ]
    .map(|p: P3| (p, [0.02, 0.0, 0.05]))
    .into();
    let inside: Vec<_> = [
        [0.03, 0.015, 0.007],
        [0.01, 0.015, 0.007],
        [0.03, -0.015, 0.007],
        [0.01, -0.015, 0.007],
    ]
    .map(|p: P3| (p, [0.02, 0.0, 0.03]))
    .into();
    let rim: Vec<_> = [
        [0.03, 0.0, 0.01],
        [0.01, 0.0, 0.01],
        [0.02, 0.015, 0.01],
        [0.02, -0.015, 0.01],
    ]
    .map(|p: P3| (p, add(p, [0.0, 0.0, 0.1])))
    .into();
    for some in [
        foot.clone(),
        upright.clone(),
        [foot.clone(), upright.clone()].concat(),
        [foot[..2].to_vec(), upright[..3].to_vec()].concat(),
        floor.clone(),
        inside.clone(),
        [floor.clone(), inside.clone()].concat(),
        rim.clone(),
        [rim, inside, floor].concat(),
    ] {
        check(&shape, &some, 0.002);
    }
}

/// Two walls at any angle, an outside edge and an inside one, both leaning against the ends of the edge.
#[test]
fn a_round_has_the_size_asked_for_at_any_angle() {
    for degrees in [30.0f64, 60.0, 90.0, 120.0, 160.0, 200.0, 250.0, 310.0] {
        let (ball, back) = (0.002f64, 0.004 / (0.5 * (180.0 - degrees).to_radians()).tan().abs());
        let r = ball.min(back);
        // the corner is at 0, one wall along X and the other at this angle from it, all of it within 0.05
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut line = vec![[0.0, 0.0], [0.05, 0.0]];
        for (x, y, at) in [
            (0.05, 0.05, 45.0),
            (-0.05, 0.05, 135.0),
            (-0.05, -0.05, 225.0),
            (0.05, -0.05, 315.0),
        ] {
            if at < degrees {
                line.push([x, y]);
            }
        }
        let far = 0.05 / f64::max(sin.abs(), cos.abs());
        line.push([far * cos, far * sin]);
        let solid = Pulled {
            outline: Contour::Drawn(orrastra_field::outline::straight_line(line)),
            ..block([0.05, 0.05, 0.02])
        };
        let shape = named(ShapeKind::Pulled(solid), "a");
        let out = 0.5 * degrees.to_radians() + std::f64::consts::PI;
        let at = [0.0, 0.0, 0.001];
        let made = check_at(&shape, &[(at, [0.1 * out.cos(), 0.1 * out.sin(), 0.01])], ball, r);
        // where they meet in a blade it goes back two sizes and no farther
        assert!((made.all[0].stops[0].size - r).abs() < 1e-9);
    }
}

/// A pin on a plate and a hole through it, a slanted hole, and two that cross.
#[test]
fn rounds_of_pins_and_holes_are_those_of_a_ball() {
    let pin = |at: P3, degrees: P3, r: f64, tall: f64, by: &str| {
        let outline = Contour::Circle;
        named(
            ShapeKind::Pulled(Pulled {
                at,
                degrees,
                outline,
                ..block([r, r, tall])
            }),
            by,
        )
    };
    let plate = cube([0.0; 3], [0.05, 0.05, 0.01], "plate");
    let with = joined(
        &plate,
        vec![pin([-0.02, 0.0, 0.02], [0.0; 3], 0.01, 0.01, "pin")],
        Operation::Union,
        "add",
    );
    let hole = pin([0.02, 0.0, 0.0], [0.0; 3], 0.01, 0.02, "hole");
    let shape = joined(&with, vec![hole], Operation::Subtract, "cut");
    let up = |p: P3| (p, add(p, [0.0, 0.03, 0.1]));
    check(&shape, &[up([-0.02, 0.01, 0.03])], 0.002);
    check(&shape, &[up([-0.02, 0.01, 0.01])], 0.002);
    check(&shape, &[up([0.02, 0.01, 0.01])], 0.002);
    // three times as large all of it, by a step after
    let change = Change::Matrix([[3.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 3.0], [0.0; 3]]);
    let large = named(ShapeKind::Changed { of: shape, change }, "larger");
    check(&large, &[up([-0.06, 0.03, 0.09])], 0.006);
    check(&large, &[up([0.06, 0.03, 0.03])], 0.006);
    let hole = pin([0.02, 0.0, 0.0], [10.0, 15.0, 0.0], 0.01, 0.05, "hole");
    let shape = joined(&plate, vec![hole.clone()], Operation::Subtract, "cut");
    let [x, _, axis] = turned([10.0, 15.0, 0.0]);
    let beside = add([0.02, 0.0, 0.0], scale(x, 0.01));
    let top = add(beside, scale(axis, (0.01 - beside[2]) / axis[2]));
    let twin = Twin::new(&shape);
    let near = edge(&twin, top, add(top, [0.03, 0.0, 0.05])).at;
    check(&shape, &[(near, add(near, [0.03, 0.0, 0.05]))], 0.002);
    let bar = pin([0.0; 3], [0.0, 90.0, 0.0], 0.01, 0.04, "bar");
    let shape = joined(
        &bar,
        vec![pin([0.0; 3], [0.0; 3], 0.006, 0.03, "hole")],
        Operation::Subtract,
        "cut",
    );
    let at = [0.006, 0.0, 0.01];
    check(&shape, &[(at, [0.03, 0.0, 0.05])], 0.0015);
}

/// A slot through the middle of an edge, a wall between two slots, and a bevel put on in one step or in several.
#[test]
fn a_wall_stays_and_a_split_edge_has_a_bevel_on_both_halves() {
    let plate = cube([0.0; 3], [0.05, 0.05, 0.01], "plate");
    let slot = cube([0.0, 0.05, 0.01], [0.005, 0.01, 0.004], "slot");
    let shape = joined(&plate, vec![slot], Operation::Subtract, "cut");
    let up = |p: P3| (p, add(p, [0.0, 0.05, 0.1]));
    let made = check(&shape, &[up([0.02, 0.05, 0.01])], 0.002);
    assert_eq!(made.all.len(), 2, "one on each side of the slot");
    let one = check(&shape, &[up([0.02, 0.05, 0.01]), up([-0.02, 0.05, 0.01])], 0.002);
    assert_eq!(one.all.len(), 2, "both halves picked are still two");
    for wall in [0.006, 0.003, 0.0005, 0.00002] {
        let slots = [-1.0, 1.0].map(|side| {
            let at = [side * (0.01 + 0.5 * wall), 0.0, 0.01];
            cube(at, [0.01, 0.03, 0.006], if side < 0.0 { "left" } else { "right" })
        });
        let shape = joined(&plate, slots.into(), Operation::Subtract, "cut");
        let top = |x: f64| ([x, 0.0, 0.01], [3.0 * x, 0.0, 0.1]);
        let (new, made) = beveled(&shape, &[top(0.5 * wall), top(-0.5 * wall)], round(0.002), "b");
        let height = {
            let gauge = Gauge::new(&new);
            let hit = gauge.probe().hit([0.0, 0.0, 0.05], [0.0, 0.0, -1.0], 1.0).unwrap();
            hit.at[2]
        };
        assert!((height - 0.01).abs() < 1e-6, "{wall} is {height} high");
        let least = made.least.map_or(0.002, |(_, size)| size);
        assert!((least - (0.5 * wall).min(0.002)).abs() < 1e-6, "{least}");
        let near: Vec<P3> = made.all.iter().flat_map(|b| b.stops.iter().map(|s| s.at)).collect();
        is_even(&new, &near, 0.002);
    }
}

/// A hole behind a round takes nothing from it, and where a row of holes leaves no room for all of it, it is as large along the whole row.
#[test]
fn a_bevel_beside_a_row_of_holes_is_even() {
    let plate = cube([0.0; 3], [1.0, 1.0, 0.15], "plate");
    let disc = Pulled {
        outline: Contour::Circle,
        ..block([1.0, 1.0, 0.15])
    };
    let hole = |[x, y]: [f64; 2], r: f64, i: usize| {
        let hole = Pulled {
            at: [x, y, 0.0],
            outline: Contour::Circle,
            ..block([r, r, 0.2])
        };
        named(ShapeKind::Pulled(hole), &format!("hole{i}"))
    };
    let rows = (0..100).map(|i| [i % 10, i / 10].map(|k| -0.855 + 0.19 * f64::from(k)));
    let ring = (0..30).map(|i| (f64::from(i) * 12f64.to_radians()).sin_cos());
    let ring = ring.map(|(y, x)| [0.855 * x, 0.855 * y]);
    let side = |x: f64, y: f64| ([x, y, 0.15], [2.0 * x, 2.0 * y, 1.0]);
    let four = vec![side(1.0, 0.03), side(-1.0, 0.03), side(0.03, 1.0), side(0.03, -1.0)];
    let cases = [
        (plate, rows.collect::<Vec<_>>(), four),
        (
            named(ShapeKind::Pulled(disc), "disc"),
            ring.collect(),
            vec![side(1.0, 0.0)],
        ),
    ];
    for (solid, at, edges) in cases {
        // 105 mm are left beside the first ones, and 90 beside the others
        for (r, want) in [(0.04, 0.1), (0.055, 0.09)] {
            let holes = at.iter().enumerate().map(|(i, p)| hole(*p, r, i)).collect();
            let shape = joined(&solid, holes, Operation::Subtract, "holes");
            let (new, made) = beveled(&shape, &edges, round(0.1), "b");
            assert_eq!(made.all.len(), edges.len(), "{:?}", made.without);
            for stop in made.all.iter().flat_map(|b| &b.stops) {
                assert!((stop.size - want).abs() < 1e-4, "{r}: {stop:?}");
            }
            let near: Vec<P3> = made.all.iter().flat_map(|b| b.stops.iter().map(|s| s.at)).collect();
            is_even(&new, &near, want);
        }
    }
}

/// A pocket whose corner points to the edge holds the bevel back there, as a straight side of it does.
#[test]
fn a_bevel_ends_at_the_corner_of_a_pocket() {
    let plate = cube([0.0; 3], [1.0, 1.0, 0.15], "plate");
    for degrees in [45.0, 20.0, 8.0] {
        for left in [0.02, 0.05, 0.07] {
            let (sin, cos) = f64::to_radians(degrees).sin_cos();
            let pocket = Pulled {
                at: [0.0, -1.0 + left + 0.1 * (sin + cos), 0.15],
                degrees: [0.0, 0.0, degrees],
                ..block([0.1, 0.1, 0.1])
            };
            let pocket = named(ShapeKind::Pulled(pocket), "pocket");
            let shape = joined(&plate, vec![pocket], Operation::Subtract, "cut");
            let (_, made) = beveled(&shape, &[([-0.6, -1.0, 0.15], [-0.6, -2.0, 1.0])], round(0.06), "b");
            let mut stops: Vec<[f64; 2]> = made.all[0].stops.iter().map(|s| [s.at[0], s.size]).collect();
            stops.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let size = |x: f64| {
                let i = stops.partition_point(|s| s[0] < x).clamp(1, stops.len() - 1);
                let [a, b] = [stops[i - 1], stops[i]];
                a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0])
            };
            let sharp = Gauge::new(&shape);
            let mut sharp = sharp.probe();
            for i in -250..=250 {
                let x = 0.001 * f64::from(i);
                let inside = sharp.value([x, -1.0 + size(x) - 1e-4, 0.15 - 1e-6]) < 0.0;
                assert!(inside, "{degrees} degrees, {left}: {} at {x}", size(x));
            }
            let there = size(0.1 * (sin - cos));
            assert!(
                (there - left.min(0.06)).abs() < 2e-4,
                "{degrees} degrees, {left}: {there}"
            );
        }
    }
    // the pocket's own bevel needs some of the wall too, and the more the sharper its corner is
    let half = 0.1 * std::f64::consts::SQRT_2;
    let pocket = Pulled {
        at: [0.0, -0.95 + half, 0.15],
        degrees: [0.0, 0.0, 45.0],
        ..block([0.1, 0.1, 0.1])
    };
    let pocket = named(ShapeKind::Pulled(pocket), "pocket");
    let shape = joined(&plate, vec![pocket], Operation::Subtract, "cut");
    let sides = [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]].map(|[x, y]| {
        let at = [0.5 * half * x, -0.95 + half + 0.5 * half * y, 0.15];
        (at, [at[0] - 0.1 * x, at[1] - 0.1 * y, 0.5])
    });
    let (shape, made) = beveled(&shape, &sides, round(0.01), "a");
    assert_eq!(made.all.len(), 4, "{:?}", made.without);
    let (_, made) = beveled(&shape, &[([-0.6, -1.0, 0.15], [-0.6, -2.0, 1.0])], round(0.06), "b");
    let there = made.all[0].stops.iter().map(|s| s.size).fold(1.0, f64::min);
    let want = 0.05 - 0.01 * std::f64::consts::SQRT_2;
    assert!((there - want).abs() < 2e-4, "{there} instead of {want}");
}

/// Each of the edges in a step of its own, in either order, comes out as all of them in one.
#[test]
fn which_bevel_was_first_does_not_show() {
    let half = [0.03, 0.02, 0.01];
    let shape = cube([0.0; 3], half, "a");
    let corner: Vec<_> = edges([0.0; 3], half)
        .into_iter()
        .filter(|(p, _)| p.iter().zip(half).filter(|(x, h)| (*x - h).abs() < 1e-9).count() == 2)
        .collect();
    assert_eq!(corner.len(), 3);
    let steps = |order: [usize; 3], size: [f64; 3], want: [fn(f64) -> Bevels; 3]| {
        order.iter().fold(shape.clone(), |shape, i| {
            beveled(&shape, &corner[*i..=*i], want[*i](size[*i]), ["x", "y", "z"][*i]).0
        })
    };
    let off = |a: &Arc<Shape>, b: &Arc<Shape>| {
        let (a, b, mut dice) = (Gauge::new(a), Gauge::new(b), Dice(5));
        let (mut a, mut b, mut worst) = (a.probe(), b.probe(), 0f64);
        for _ in 0..20_000 {
            let p = add(half, dice.place(0.008));
            // away from the surface a value only says how far it is at least
            let (a, b) = (a.value(p), b.value(p));
            if a.abs().min(b.abs()) < 1e-5 {
                worst = worst.max((a - b).abs());
            }
        }
        worst
    };
    for (size, want, most) in [
        ([0.004; 3], [round as fn(f64) -> Bevels; 3], 1e-9),
        ([0.004; 3], [flat; 3], 1e-9),
        ([0.001, 0.004, 0.002], [round; 3], 5e-5),
        ([0.001, 0.004, 0.002], [flat; 3], 5e-5),
        ([0.004; 3], [round, flat, round], 1e-9),
        ([0.003; 3], [flat, round, flat], 1e-9),
    ] {
        let (first, last) = (steps([0, 1, 2], size, want), steps([2, 1, 0], size, want));
        let far = off(&first, &last);
        assert!(far < most, "off by {far}");
        is_even(&first, &[half], 0.004);
        if size[0] == size[1] && want[0](1.0) == want[1](1.0) {
            let one = beveled(&shape, &corner, want[0](size[0]), "b").0;
            assert!(off(&one, &first) < most);
        }
    }
}

/// What is taken off once ended just at the old walls, and there a skin without thickness stayed that rays met.
#[test]
fn nothing_stays_of_the_old_walls() {
    let shape = plate();
    let rims = [
        ([-0.02, 0.015, 0.025], [-0.02, 0.05, 0.1]),
        ([-0.01, 0.0, 0.01], [0.03, 0.0, 0.1]),
    ];
    for want in [round(0.002), flat(0.002)] {
        let (shape, made) = beveled(&shape, &rims, want, "bevel");
        assert!(made.all.iter().any(|b| b.outside) && made.all.iter().any(|b| !b.outside));
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        for bevel in &made.all {
            let at = scale(add(bevel.stops[0].at, bevel.stops[1].at), 0.5);
            for wall in &bevel.walls {
                let v = probe.value(sub(at, scale(wall.way, 0.2 * 0.002)));
                assert!(if bevel.outside { v > 1e-5 } else { v < -1e-5 }, "{v} at {bevel:?}");
            }
        }
    }
}

/// It once cut a slot into the foot of a block that stood beside the edge, and laid a lid over a hole beside an inside one.
#[test]
fn what_stands_beside_a_bevel_stays() {
    let plate = cube([0.0; 3], [0.05, 0.05, 0.01], "plate");
    let r = 0.005;
    for want in [round(r), flat(r)] {
        let block = cube([0.034, 0.0, 0.02], [0.01, 0.02, 0.01], "block");
        let wall = cube([-0.04, 0.0, 0.03], [0.01, 0.05, 0.02], "wall");
        let hole = cube([-0.014, 0.0, 0.0], [0.01, 0.02, 0.05], "hole");
        let on = joined(&plate, vec![block, wall], Operation::Union, "on");
        let sharp = joined(&on, vec![hole], Operation::Subtract, "cut");
        let edges = [
            ([0.05, 0.0, 0.01], [0.2, 0.0, 0.2]),
            ([-0.03, 0.0, 0.01], [0.1, 0.0, 0.2]),
        ];
        let (made, _) = beveled(&sharp, &edges, want, "bevel");
        let [was, is] = [&sharp, &made].map(Gauge::new);
        let (mut was, mut is) = (was.probe(), is.probe());
        for i in 0..100 {
            for up in [0.001, 0.01, 0.05, 0.09].map(|h| h * r) {
                let deep = 1e-5 + 5e-5 * f64::from(i);
                for p in [[0.044 - deep, 0.0, 0.01 + up], [-0.024 + deep, 0.0, 0.01 - up]] {
                    assert_eq!(was.value(p) < 0.0, is.value(p) < 0.0, "{p:?} of {want:?}");
                }
            }
        }
    }
}

/// Shapes of a few boxes that stand askew, and any of their edges beveled: the surface is nowhere nearer than a third of the value, or rays
/// go through it.
#[test]
fn rays_go_through_no_corner() {
    let (mut many, mut through) = (0, vec![]);
    for seed in 0..120 {
        let mut dice = Dice(9_000_000 + seed);
        let half = [dice.roll(0.3, 1.0), dice.roll(0.3, 1.0), dice.roll(0.2, 0.6)];
        let mut sharp = cube([0.0; 3], half, "a");
        for i in 0..1 + dice.of(3) {
            let half = [dice.roll(0.08, 0.4), dice.roll(0.08, 0.4), dice.roll(0.1, 0.7)];
            let one = Pulled {
                at: [dice.roll(-0.9, 0.9), dice.roll(-0.9, 0.9), dice.roll(-0.6, 0.6)],
                degrees: dice.place(60.0),
                ..dice::block(half)
            };
            let how = [Operation::Union, Operation::Subtract][dice.of(2) as usize];
            let one = named(ShapeKind::Pulled(one), &format!("b{i}"));
            sharp = joined(&sharp, vec![one], how, &format!("j{i}"));
        }
        let twin = Arc::new(Twin::new(&sharp));
        let make = NetMaker::new(&twin);
        let net = make.join((0..make.many()).map(|i| make.piece(i)).collect());
        let some: Vec<_> = net.edges.iter().filter(|_| dice.of(3) > 0).collect();
        let size = dice.roll(0.01, 0.1);
        let want = [round(size), flat(size)][seed as usize % 2];
        let names: Vec<_> = some.iter().map(|e| (&e.is.handle, e.is.on, e.is.rest)).collect();
        let made = twin.bevels(&names, want);
        if made.all.is_empty() {
            continue;
        }
        many += 1;
        let gauge = Gauge::new(&put_on(&sharp, &made, "bevel"));
        let mut probe = gauge.probe();
        for _ in 0..4000 {
            let bevel = &made.all[dice.of(made.all.len() as u32) as usize];
            let p = add(bevel.stops[dice.of(2) as usize].at, dice.place(2.0 * size));
            let v = probe.value(p);
            let to = scale(unit(dice.place(1.0)), 0.33 * v.abs());
            let w = probe.value(add(p, to));
            if v * w < 0.0 && w.abs() > 1e-6 {
                through.push((seed, p, v, w));
                break;
            }
        }
    }
    assert!(many > 100, "{many}");
    assert!(through.is_empty(), "{} of {many}: {through:?}", through.len());
}

/// A bevel once was larger than the low wall it stood on: it stood out of the shape as a slab, or cut into what was below.
#[test]
fn a_bevel_ends_where_its_wall_does() {
    // a step of 2 mm, its foot and its rim
    let plate = cube([0.0; 3], [0.05, 0.05, 0.01], "plate");
    let low = cube([0.0, 0.0, 0.011], [0.02, 0.02, 0.001], "low");
    let shape = joined(&plate, vec![low], Operation::Union, "on");
    let foot: (P3, P3) = ([0.02, 0.0, 0.01], [0.1, 0.0, 0.1]);
    let rim: (P3, P3) = ([0.02, 0.0, 0.012], [0.04, 0.0, 0.1]);
    for (some, size) in [(vec![foot], 0.002), (vec![rim], 0.002), (vec![foot, rim], 0.001)] {
        let made = check_at(&shape, &some, 0.004, size);
        let sizes = made.all.iter().flat_map(|b| &b.stops).map(|s| s.size);
        assert!(sizes.into_iter().all(|s| (s - size).abs() < 1e-6), "{made:?}");
    }
    // an edge between two pockets with one floor, one of them round at its foot: that round goes back with the edge
    let pocket = cube([0.0, 0.0, 0.01], [0.02, 0.01, 0.01], "pocket");
    let hole = Pulled {
        at: [0.0, 0.02, 0.01],
        outline: Contour::Circle,
        low: Bend {
            size: 1.5e-3,
            flat: false,
        },
        ..block([0.015, 0.015, 0.01])
    };
    let cuts = vec![pocket, named(ShapeKind::Pulled(hole), "hole")];
    let shape = joined(
        &cube([0.0; 3], [0.05, 0.05, 0.01], "plate"),
        cuts,
        Operation::Subtract,
        "cut",
    );
    let x = (0.015f64.powi(2) - 0.01f64.powi(2)).sqrt();
    let (new, made) = beveled(&shape, &[([x, 0.01, 0.005], [0.0, 0.01, 0.006])], round(0.004), "b");
    assert!(made.all.len() == 1, "{made:?}");
    let [old, new] = [&shape, &new].map(Gauge::new);
    let (mut old, mut new) = (old.probe(), new.probe());
    let front = |up: f64| [x - 1e-4, 0.01 + 1e-4, up];
    assert!(old.value(front(2e-4)) < 0.0, "the round is there");
    for i in 1..90 {
        let v = new.value(front(1e-4 * f64::from(i)));
        assert!(v > 0.0, "{v} at {i}");
    }
    // Steps and pockets on top of each other, their edges round already. What a bevel changes lies in a corner of its two walls, or it is
    // a slab that stands in the open or a slot.
    let mut many = 0;
    let mut wrong = vec![];
    for seed in 0..60 {
        let mut dice = Dice(77_000 + seed);
        let mut shape = cube([0.0; 3], [0.1, 0.1, 0.02], "a");
        let seam = [0.0, 1.2e-3][dice.of(2) as usize];
        for i in 0..3 + dice.of(4) {
            let half = [dice.roll(0.01, 0.05), dice.roll(0.01, 0.05), dice.roll(0.002, 0.012)];
            let one = Pulled {
                at: [dice.roll(-0.06, 0.06), dice.roll(-0.06, 0.06), 0.02],
                degrees: [0.0, 0.0, 15.0 * f64::from(dice.of(6))],
                corner: Bend {
                    size: 3e-3 * f64::from(dice.of(2)),
                    flat: false,
                },
                ..block(half)
            };
            let how = [Operation::Union, Operation::Subtract][dice.of(2) as usize];
            shape = named(
                ShapeKind::Joined {
                    a: shape,
                    b: vec![named(ShapeKind::Pulled(one), &format!("b{i}"))],
                    how,
                    seam: Seam {
                        kind: SeamKind::Round,
                        size: seam,
                        steps: 0,
                    },
                },
                &format!("j{i}"),
            );
        }
        let twin = Arc::new(Twin::new(&shape));
        let make = NetMaker::new(&twin);
        let net = make.join((0..make.many()).map(|i| make.piece(i)).collect());
        let some: Vec<_> = net.edges.iter().filter(|_| dice.of(4) == 0).collect();
        let names: Vec<_> = some.iter().map(|e| (&e.is.handle, e.is.on, e.is.rest)).collect();
        let made = twin.bevels(&names, round(0.004));
        let old = Gauge::new(&shape);
        let mut old = old.probe();
        for bevel in &made.all {
            let size = bevel.stops.iter().map(|s| s.size).fold(0.0, f64::max);
            if size < 1e-4 {
                continue; // a wall is thinner than a hair there
            }
            many += 1;
            let alone = Gauge::new(&named(ShapeKind::Bevel(Box::new(bevel.clone())), "one"));
            let mut alone = alone.probe();
            let mut worst = (0.0, [0.0; 3]);
            for _ in 0..2000 {
                let stop = bevel.stops[dice.of(bevel.stops.len() as u32) as usize];
                let p = add(stop.at, dice.place(2.5 * size));
                if alone.value(p) >= 0.0 {
                    continue;
                }
                // how far it is from what was there
                let v = old.value(p) * if bevel.outside { -1.0 } else { 1.0 };
                if v > worst.0 {
                    worst = (v, p);
                }
            }
            // a larger one that ends in the same corner is rolled over
            let beside = bevel.ends.iter().flatten().flat_map(|e| e.beside.into_iter().flatten());
            let most = beside.map(f64::abs).fold(size, f64::max);
            // the sharper the edge is, the deeper the ball lies in it
            let ends = bevel.ends.as_ref().expect("none goes round");
            let at = [0, bevel.stops.len() - 1].map(|i| bevel.stops[i].at);
            let deep = (0..6).map(|i| {
                let (at, end) = (at[i / 3], &ends[i / 3]);
                let ways = [bevel.walls[0], bevel.walls[1], end.wall].map(|w| w.look(at).1);
                let c = dot(ways[i % 3], ways[(i + 1) % 3]);
                let c = if i % 3 > 0 && end.corner as u8 > Corner::OverSecond as u8 {
                    -c
                } else {
                    c
                };
                1.15 - (0.5 + 0.5 * c).sqrt()
            });
            let deep = deep.fold(0.0, f64::max);
            if worst.0 > deep * most + seam {
                wrong.push((seed, bevel.edge, worst, size));
            }
        }
    }
    assert!(many > 1000 && wrong.is_empty(), "{} of {many}: {wrong:?}", wrong.len());
}

/// Edges that go around a corner that is round already took the size of a bevel that wasn't there, and tore all four corners.
#[test]
fn a_rim_goes_around_corners_that_are_round_already() {
    let r = 0.006;
    let pocket = Pulled {
        at: [0.0, 0.0, 0.05],
        corner: Bend {
            size: 0.02,
            flat: false,
        },
        ..block([0.07, 0.08, 0.04])
    };
    let plate = cube([0.0; 3], [0.2, 0.13, 0.04], "plate");
    let pocket = named(ShapeKind::Pulled(pocket), "pocket");
    let shape = joined(&plate, vec![pocket], Operation::Subtract, "cut");
    let twin = Arc::new(Twin::new(&shape));
    let make = NetMaker::new(&twin);
    let net = make.join((0..make.many()).map(|i| make.piece(i)).collect());
    let of_pocket = |up: bool| {
        let edges = net.edges.iter().map(|e| &e.is);
        let edges = edges.filter(move |e| {
            e.at[0].abs() < 0.1
                && (if up {
                    e.at[2] < 0.039 && e.at[2] > 0.011
                } else {
                    e.at[2] > 0.039
                })
        });
        edges.map(|e| (&e.handle, e.on, e.rest)).collect::<Vec<_>>()
    };
    let (rim, upright) = (of_pocket(false), of_pocket(true));
    assert!(
        rim.len() >= 4 && upright.len() == 4,
        "{} and {}",
        rim.len(),
        upright.len()
    );
    let alone = put_on(&shape, &twin.bevels(&rim, round(r)), "bevel");
    let both = twin.bevels(&[rim, upright].concat(), round(r));
    assert!(both.without.iter().all(|(_, why)| *why == Unbeveled::Already) && both.without.len() == 4);
    let [alone, both] = [alone, put_on(&shape, &both, "bevel")].map(|s| Gauge::new(&s));
    let (mut alone, mut both, mut dice) = (alone.probe(), both.probe(), Dice(5));
    for _ in 0..20_000 {
        let p = add([0.064, 0.074, 0.037], dice.place(0.012));
        let (a, b) = (alone.value(p), both.value(p));
        assert!((a - b).abs() < 1e-9, "{a} alone and {b} together at {p:?}");
        // a ball of this size rolls around the rim: how far it is from the corner's middle says where the surface is
        let (x, y, z) = (p[0] - 0.05, p[1] - 0.06, p[2] - 0.04 + r);
        let far = x.hypot(y) - 0.02 - r;
        if x > 0.0 && y > 0.0 && z > 0.0 && far < 0.0 && b.abs() < 1e-3 {
            let ball = far.hypot(z) - r;
            assert!(
                (ball > 0.0) == (b > 0.0) || ball.abs() < 1e-6,
                "{ball} and {b} at {p:?}"
            );
        }
    }
}

/// The top edge of a plate whose upright edges are round: its bevel goes around them and along all four sides, whether these rounds are
/// bevels or the solid's own. It is the same as with all four picked. At a sharp corner it ends.
#[test]
fn a_bevel_follows_round_corners() {
    let half = [0.2, 0.13, 0.04];
    let upright = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
    let sharp = cube([0.0; 3], half, "plate");
    let places = |all: &[([f64; 2], f64)]| -> Vec<(P3, P3)> {
        let out = |x: &[f64; 2], z: f64| [x[0] * half[0], x[1] * half[1], z * half[2]];
        all.iter()
            .map(|(x, z)| (out(x, *z), out(&x.map(|x| 3.0 * x), 3.0 * z + 1.0)))
            .collect()
    };
    let beveled = |many: usize| {
        let all: Vec<_> = upright[..many].iter().map(|x| (*x, 0.0)).collect();
        let twin = Twin::new(&sharp);
        let found: Vec<Reached> = places(&all).iter().map(|(at, from)| edge(&twin, *at, *from)).collect();
        let all: Vec<_> = found.iter().map(|e| (&e.handle, e.on, e.rest)).collect();
        put_on(&sharp, &twin.bevels(&all, round(0.03)), "upright")
    };
    let own = Pulled {
        corner: Bend {
            size: 0.03,
            flat: false,
        },
        ..block(half)
    };
    let own = named(ShapeKind::Pulled(own), "plate");
    for (shape, many) in [(beveled(4), 4), (own, 4), (beveled(1), 2), (sharp.clone(), 1)] {
        let twin = Twin::new(&shape);
        let top = [
            ([0.0, 1.0], 1.0),
            ([1.0, 0.0], 1.0),
            ([0.0, -1.0], 1.0),
            ([-1.0, 0.0], 1.0),
        ];
        let found: Vec<Reached> = places(&top).iter().map(|(at, from)| edge(&twin, *at, *from)).collect();
        let all: Vec<_> = found.iter().map(|e| (&e.handle, e.on, e.rest)).collect();
        let want = Bevels {
            follow: true,
            ..round(0.01)
        };
        let one = twin.bevels(&all[..1], want);
        assert_eq!((one.all.len(), one.limited), (many, 0));
        let several = twin.bevels(&all[..many], round(0.01));
        let [one, several] = [one, several].map(|made| Gauge::new(&put_on(&shape, &made, "top")));
        let (mut one, mut several, mut dice) = (one.probe(), several.probe(), Dice(3));
        for _ in 0..10_000 {
            let p = add([0.0, 0.0, 0.035], scale(dice.place(1.0), 0.22));
            let (a, b) = (one.value(p), several.value(p));
            assert!((a - b).abs() < 1e-9, "{a}, not {b}, at {p:?} with {many}");
        }
    }
}

/// Where two floors are as high, an edge on them can be called after either. Both names are the same edge, or a saved bevel would lose
/// it.
#[test]
fn an_edge_on_two_floors_is_found_by_either() {
    let pocket = |x: f64, y: f64, by| vec![cube([x, 0.0, 0.05], [0.07, y, 0.04], by)];
    let shape = joined(
        &cube([0.0; 3], [0.2, 0.13, 0.04], "plate"),
        pocket(-0.03, 0.08, "one"),
        Operation::Subtract,
        "cut 1",
    );
    let shape = joined(&shape, pocket(0.03, 0.06, "other"), Operation::Subtract, "cut 2");
    let boss = cube([0.0, 0.0, 0.02], [0.06, 0.03, 0.03], "boss");
    let shape = joined(&shape, vec![boss], Operation::Union, "on");
    let twin = Twin::new(&shape);
    let found = edge(&twin, [0.0, 0.03, 0.01], [0.0, 0.1, 0.1]);
    let mut other = found.handle.clone();
    for face in &mut other.of {
        face.by = match &*face.by {
            "one" => "other".into(),
            "other" => "one".into(),
            _ => face.by.clone(),
        };
    }
    other.of.sort();
    assert!(other != found.handle);
    let [a, b] = [&found.handle, &other].map(|name| {
        let made = twin.bevels(&[(name, found.on, found.rest)], round(0.004));
        assert!(made.without.is_empty() && made.all.len() == 1, "{made:?}");
        made.all[0].stops.clone()
    });
    assert!(a == b, "{a:?} and {b:?}");
}

/// The ends of bevels are looked at for slabs in the open. Done where a corner is an everyday one, it took 46 ms for each picture of a
/// drag.
#[test]
fn everyday_parts_are_quick() {
    let plate = cube([0.0; 3], [0.2, 0.2, 0.04], "plate");
    let pocket = Pulled {
        at: [0.0, 0.0, 0.05],
        corner: Bend {
            size: 0.02,
            flat: false,
        },
        ..block([0.07, 0.08, 0.04])
    };
    let pocket = named(ShapeKind::Pulled(pocket), "pocket");
    let pocket = joined(&plate, vec![pocket], Operation::Subtract, "cut");
    for (shape, many) in [(plate, 12), (pocket, 20)] {
        let twin = Arc::new(Twin::new(&shape));
        let make = NetMaker::new(&twin);
        let net = make.join((0..make.many()).map(|i| make.piece(i)).collect());
        let names: Vec<_> = net.edges.iter().map(|e| (&e.is.handle, e.is.on, e.is.rest)).collect();
        let mut times = (0..300).map(|_| {
            let began = std::time::Instant::now();
            assert_eq!(twin.bevels(&names, round(0.004)).all.len(), many);
            began.elapsed().as_millis()
        });
        // 1 and 3 ms on a cloud machine. It needs all cores, and the tests beside this one take them for a while.
        assert!(times.any(|took| took < 15), "{many} bevels always take longer");
    }
}

/// The view, the scene and the panel ask the same bevels for each picture of a drag, and each worked them out again. What is kept has to
/// go by all that was asked.
#[test]
fn what_was_asked_before_is_kept() {
    let half = [0.05, 0.04, 0.03];
    let shape = cube([0.0; 3], half, "block");
    let twin = Twin::new(&shape);
    let all: Vec<_> = edges([0.0; 3], half)
        .iter()
        .map(|(at, from)| edge(&twin, *at, *from))
        .collect();
    let names: Vec<_> = all.iter().map(|e| (&e.handle, e.on, e.rest)).collect();
    let wide = Bevels {
        ratio: 2.0,
        ..flat(0.004)
    };
    for edges in [&names[..1], &names[..3], &names[1..3]] {
        for want in [round(0.004), flat(0.004), wide, round(0.005)] {
            let kept = shape.bevels(edges, want);
            assert_eq!(kept.all, twin.bevels(edges, want).all);
            assert!(Arc::ptr_eq(&kept, &shape.bevels(edges, want)));
        }
    }
}

/// An offset and a shell put the old corner back over each bevel. Where the surface was, the new one is as far out of it as was asked, also
/// at the ends of a bevel, and nothing hangs in the air over it.
#[test]
fn an_offset_moves_a_bevel_out() {
    let half = [0.05, 0.04, 0.03];
    let solid = cube([0.0; 3], half, "block");
    let pocket = Pulled {
        at: [0.0, 0.0, 0.03],
        ends: Ends::Open([0.0, 1.0]),
        ..block([0.025, 0.02, 0.02])
    };
    let pocket = named(ShapeKind::Pulled(pocket), "pocket");
    let shape = joined(&solid, vec![pocket], Operation::Subtract, "cut");
    let mut all = edges([0.0; 3], half);
    let rim = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
    all.extend(rim.map(|[x, y]| ([0.025 * x, 0.02 * y, 0.03], [0.0, 0.0, 0.1])));
    let some = [
        all.clone(),
        all[..1].into(),
        vec![all[0], all[5], all[9]],
        all[12..14].into(),
    ];
    let (mut many, mut dice) = (0, Dice(11));
    for (i, edges) in some.iter().enumerate() {
        for want in [round(0.005), flat(0.005)] {
            let (shape, _) = beveled(&shape, edges, want, "bevel");
            for by in [0.0004, 0.004, 0.008] {
                let more = ShapeKind::Changed {
                    of: shape.with_mouths(by),
                    change: Change::Offset(by),
                };
                let [was, is] = [&shape, &named(more, "more")].map(Gauge::new);
                let (mut was, mut is) = (was.probe(), is.probe());
                for _ in 0..400 {
                    let from = scale(unit(dice.place(1.0)), 0.3);
                    let Some(hit) = was.hit(from, unit(sub(dice.place(0.05), from)), 1.0) else {
                        continue;
                    };
                    let p = add(from, scale(unit(sub(hit.at, from)), long(sub(hit.at, from))));
                    let out = was.normal(p, 1e-8);
                    let [under, over] = [0.98, 1.02].map(|x| add(p, scale(out, x * by)));
                    let inside = is.value(under);
                    assert!(
                        inside < 1e-9,
                        "{i}, {want:?} by {by}: {inside} at {under:?}, {p:?} {out:?} {} {:?}",
                        was.value(p),
                        hit.who
                    );
                    // what is across a pocket can be nearer
                    if was.value(over) > 1.01 * by {
                        many += 1;
                        let outside = is.value(over);
                        assert!(outside > 0.0, "{i}, {want:?} by {by}: {outside} at {over:?}");
                    }
                }
            }
        }
    }
    assert!(many > 2000, "{many}");
}
