// SPDX-License-Identifier: GPL-3.0-or-later
//! Cages: solids of points and flat faces, which may go through each other.

#[allow(dead_code)]
mod dice;

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

use dice::{Dice, block, shape};
use orrastra_field::{Cage, CageFace, CagePoint, Gauge, ShapeKind, add, cross, dot, long, scale, sub};

type P3 = [f64; 3];

/// Every face as triangles, by its flat pieces. Those of a box that was pulled at are convex.
fn triangles(cage: &Cage) -> Vec<[P3; 3]> {
    let flats = cage.faces.iter().flat_map(|f| f.flats());
    let of = |flat: &Vec<u32>| -> Vec<[P3; 3]> {
        let at = |i: usize| cage.points[flat[i] as usize].at;
        (2..flat.len()).map(|i| [at(0), at(i - 1), at(i)]).collect()
    };
    flats.flat_map(of).collect()
}

/// How often the surface goes round a place, by what each triangle fills of what is seen from there.
fn goes_round(all: &[[P3; 3]], p: P3) -> f64 {
    let filled = all.iter().map(|t| {
        let [a, b, c] = t.map(|q| {
            let to = sub(q, p);
            scale(to, 1.0 / long(to))
        });
        2.0 * dot(a, cross(b, c)).atan2(1.0 + dot(a, b) + dot(b, c) + dot(c, a))
    });
    filled.sum::<f64>() / (4.0 * PI)
}

#[test]
fn inside_is_where_the_surface_goes_round() {
    let mut dice = Dice(4);
    let (mut crossed, mut wrong) = (0, vec![]);
    for i in 0..400 {
        let half = [0; 3].map(|_| dice.roll(0.2, 1.0));
        let cage = Arc::new(dice.cage(half, [0.0; 3]));
        let all = triangles(&cage);
        crossed += usize::from(!cage.crossings.is_empty());
        let gauge = Gauge::new(&shape(ShapeKind::Cage(cage)));
        let mut probe = gauge.probe();
        for _ in 0..200 {
            // anywhere, and close to the surface
            let t = all[dice.of(all.len() as u32) as usize];
            let (u, v) = (dice.roll(0.0, 1.0), dice.roll(0.0, 1.0));
            let on = add(
                t[0],
                scale(add(scale(sub(t[1], t[0]), 1.0 - v), scale(sub(t[2], t[0]), v)), u),
            );
            let p = match dice.of(2) {
                0 => dice.place(2.0),
                _ => add(on, dice.place(0.01)),
            };
            let (v, round) = (probe.value(p), goes_round(&all, p));
            if (v < 0.0) != (round.round() != 0.0) && v.abs() > 1e-9 {
                wrong.push(format!("cage {i}: {v} at {p:?}, and round it {round:.3}"));
            }
            // the way to the surface is as long as it says: nothing is nearer, and something is there
            let near = long(probe.normal(p, 1e-7));
            let q = sub(p, scale(probe.normal(p, 1e-7), v));
            if near > 0.5 && probe.value(q).abs() > 1e-5 + 1e-3 * v.abs() {
                let far = probe.value(q);
                wrong.push(format!("cage {i}: {v} at {p:?} leads to {q:?}, where it is {far}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(5)]
    );
    assert!((80..320).contains(&crossed), "{crossed} of them go through themselves");
}

#[test]
fn a_cage_of_a_box_is_the_box() {
    let (points, faces) = Cage::block([0.5, 0.3, 0.2], [0.0; 3]);
    let cage = Gauge::new(&shape(ShapeKind::Cage(Arc::new(Cage::new(points, faces)))));
    let solid = Gauge::new(&shape(ShapeKind::Pulled(block([0.5, 0.3, 0.2]))));
    let (mut a, mut b, mut dice) = (cage.probe(), solid.probe(), Dice(7));
    for _ in 0..2000 {
        let p = dice.place(0.9);
        assert!((a.value(p) - b.value(p)).abs() < 1e-12, "{p:?}");
    }
}

#[test]
fn a_fold_goes_the_way_it_should() {
    for (up, out) in [(0.3, true), (0.3, false), (-0.1, true), (-0.1, false)] {
        let (mut points, mut faces) = Cage::block([0.5; 3], [0.0; 3]);
        points[7].at[2] += up;
        faces.iter_mut().for_each(|face| face.fold(&points, out));
        let folded: Vec<_> = faces.iter().filter(|f| !f.flats.is_empty()).map(|f| &*f.id).collect();
        assert_eq!(folded, ["+z"], "the faces beside it stay flat");
        let top = Gauge::new(&shape(ShapeKind::Cage(Arc::new(Cage::new(points, faces)))));
        // over the middle of the top, which lies on one diagonal or the other
        let hit = top
            .probe()
            .hit([0.0, 0.0, 3.0], [0.0, 0.0, -1.0], 9.0)
            .expect("it is there");
        let lies_on_corner = (hit.at[2] - (0.5 + 0.5 * up)).abs() < 1e-6;
        assert_eq!(lies_on_corner, out == (up > 0.0), "{up} {out}: {:?}", hit.at);
    }
}

/// Every move of the hand makes the surface anew. It took 11 seconds when each triangle was asked about on its own.
#[test]
fn a_large_cage_is_quick() {
    const N: usize = 32;
    let mut dice = Dice(4);
    let (mut ids, mut points, mut faces) = (HashMap::new(), vec![], vec![]);
    for (axis, side, i, k) in (0..6 * N * N).map(|n| (n % 3, n / 3 % 2 * N, n / 6 % N, n / 6 / N)) {
        let mut round = [(i, k), (i + 1, k), (i + 1, k + 1), (i, k + 1)].map(|(u, v)| {
            let mut at = [side; 3];
            (at[(axis + 1) % 3], at[(axis + 2) % 3]) = (u, v);
            *ids.entry(at).or_insert_with(|| {
                let off = dice.place(0.2);
                points.push(CagePoint {
                    id: points.len().to_string().into(),
                    at: [0, 1, 2].map(|j| (at[j] as f64 + off[j]) / N as f64),
                });
                points.len() as u32 - 1
            })
        });
        if side == 0 {
            round.reverse();
        }
        let [a, b, c, d] = round;
        faces.push(CageFace {
            id: faces.len().to_string().into(),
            around: round.into(),
            flats: vec![vec![a, b, c], vec![a, c, d]],
        });
    }
    let began = std::time::Instant::now();
    let cage = Cage::new(points, faces);
    assert!(began.elapsed().as_secs() < 2, "{:?}", began.elapsed()); // 0.1 on a cloud machine
    assert!(cage.crossings.is_empty());
}
