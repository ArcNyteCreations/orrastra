// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines around a face are where it ends, with a hole for each thing that stands in it, and they keep their names.

#[allow(dead_code)] // only its rolls are used here
mod dice;

use std::sync::Arc;
use std::time::Instant;

use dice::Dice;
use orrastra_field::{
    Bend, Contour, Ends, Face, Gauge, Lean, Operation, Pulled, Rim, Rims, Seam, SeamKind, Shape, ShapeKind, Twin, add,
    scale,
};

type P3 = [f64; 3];

fn bar(outline: Contour, at: P3, half: [f64; 2], tall: f64) -> Pulled {
    let none = Bend::default();
    Pulled {
        at,
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline,
        half,
        tall,
        corner: none,
        low: none,
        high: none,
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }
}

fn of(by: &str, solid: Pulled) -> Arc<Shape> {
    Shape::new(ShapeKind::Pulled(solid), &by.into())
}

fn joined(by: &str, how: Operation, a: Arc<Shape>, b: Vec<Arc<Shape>>, seam: Seam) -> Arc<Shape> {
    Shape::new(ShapeKind::Joined { a, b, how, seam }, &by.into())
}

fn plate() -> Arc<Shape> {
    of("plate", bar(Contour::Box, [0.0; 3], [0.2, 0.1], 0.02))
}

fn hole(x: f64, r: f64) -> Arc<Shape> {
    of("drill", bar(Contour::Circle, [x, 0.0, 0.0], [r; 2], 0.05))
}

fn rims(shape: &Arc<Shape>, by: &str, side: &str, rest: P3) -> Rims {
    let face = Face {
        by: by.into(),
        solid: 0,
        side: side.into(),
        copies: vec![],
    };
    Twin::new(shape)
        .rims(&face, rest, rest, &[])
        .unwrap()
        .expect("it has a line around it")
}

fn names(rim: &Rim) -> Vec<&str> {
    let mut all: Vec<&str> = rim.sides.iter().map(|s| s.name.split(':').next().unwrap()).collect();
    all.dedup();
    if all.len() > 1 && all.first() == all.last() {
        all.pop();
    }
    all.sort_unstable();
    all
}

fn area(rim: &Rim) -> f64 {
    let n = rim.points.len();
    let at = |i: usize| rim.points[i % n];
    0.5 * (0..n)
        .map(|i| at(i)[0] * at(i + 1)[1] - at(i + 1)[0] * at(i)[1])
        .sum::<f64>()
}

const TOP: P3 = [0.15, 0.05, 0.02];

#[test]
fn a_plain_face_has_its_own_four_sides() {
    let found = rims(&plate(), "plate", "+z", TOP);
    let [rim] = &found.all[..] else { panic!("{found:?}") };
    assert_eq!(names(rim), ["+x", "+y", "-x", "-y"]);
    assert_eq!(rim.points.len(), 4);
    assert!((area(rim) - 0.08).abs() < 1e-12, "{}", area(rim));
    assert!(rim.sides.iter().all(|s| !s.rises && s.leans.abs() < 1e-9));
    for (side, wide) in [("+x", 0.2 * 0.04), ("-y", 0.4 * 0.04)] {
        let found = rims(&plate(), "plate", side, [0.2, -0.1, 0.0]);
        assert!((area(&found.all[0]) - wide).abs() < 1e-12);
    }
}

#[test]
fn holes_bosses_and_slots_bound_it() {
    let sharp = Seam::SHARP;
    let round = Seam {
        kind: SeamKind::Round,
        size: 0.004,
        steps: 0,
    };
    let made = joined("one", Operation::Subtract, plate(), vec![hole(0.0, 0.03)], round);
    let boss = of("boss", bar(Contour::Box, [-0.12, 0.0, 0.03], [0.02, 0.02], 0.02));
    let made = joined("two", Operation::Union, made, vec![boss], sharp);
    let found = rims(&made, "plate", "+z", TOP);
    assert_eq!(found.all.len(), 3);
    assert!(!found.all[0].is_hole && found.all[1].is_hole && found.all[2].is_hole);
    let round = found.all.iter().find(|r| r.circle.is_some()).unwrap();
    let (middle, radius) = round.circle.unwrap();
    let at = found.at.outside([middle[0], middle[1], 0.0]);
    assert!(
        (radius - 0.03).abs() < 1e-9 && at[0].abs() < 1e-9 && at[1].abs() < 1e-9,
        "{radius} {at:?}"
    );
    assert!(!round.sides[0].rises);
    let boss = found.all.iter().find(|r| r.is_hole && r.circle.is_none()).unwrap();
    assert!(boss.sides.iter().all(|s| s.rises));
    assert!((area(boss) - 0.0016).abs() < 1e-12);
    // what stands on the boss alone is its own
    let on_boss = rims(&made, "boss", "+z", [0.0, 0.0, 0.02]);
    assert_eq!(on_boss.all.len(), 1);
    // a slot all the way across leaves two halves of one name
    let slot = of("slot", bar(Contour::Box, [0.05, 0.0, 0.0], [0.01, 1.0], 1.0));
    let halves = joined("three", Operation::Subtract, plate(), vec![slot], sharp);
    let found = rims(&halves, "plate", "+z", TOP);
    assert_eq!(found.all.len(), 2);
    assert!((found.all.iter().map(area).sum::<f64>() - 0.076).abs() < 1e-12);
    assert_eq!(names(&found.all[0]), ["+y", "-x", "-x.1", "-y"]);
}

#[test]
fn round_corners_stay_exact_and_a_cut_through_one_still_closes() {
    let mut solid = bar(Contour::Box, [0.0; 3], [0.2, 0.1], 0.02);
    solid.corner.size = 0.03;
    solid.high.size = 0.005;
    let plate = of("plate", solid);
    let found = rims(&plate, "plate", "+z", [0.1, 0.0, 0.02]);
    assert_eq!((found.all[0].points.len(), found.all[0].corner), (4, 0.03));
    // a notch takes one corner away, and a round one bites into an edge
    let notch = of("notch", bar(Contour::Box, [0.2, 0.1, 0.0], [0.05, 0.05], 1.0));
    let bite = of("bite", bar(Contour::Circle, [-0.05, -0.1, 0.0], [0.02; 2], 1.0));
    let made = joined("cut", Operation::Subtract, plate, vec![notch, bite], Seam::SHARP);
    let found = rims(&made, "plate", "+z", [0.1, 0.0, 0.02]);
    let [rim] = &found.all[..] else { panic!("{found:?}") };
    let corners = 3.0 * (1.0 - std::f64::consts::FRAC_PI_4) * 0.03 * 0.03;
    let truth = 0.08 - 0.0025 - std::f64::consts::FRAC_PI_2 * 0.0004 - corners;
    assert!((area(rim) - truth).abs() < 2e-7, "{} {truth}", area(rim));
}

#[test]
fn what_lies_flush_is_one_face() {
    let other = of("other", bar(Contour::Box, [0.3, 0.02, 0.0], [0.1, 0.05], 0.02));
    let made = joined("both", Operation::Union, plate(), vec![other], Seam::SHARP);
    let found = rims(&made, "plate", "+z", TOP);
    let [rim] = &found.all[..] else { panic!("{found:?}") };
    assert!((area(rim) - 0.1).abs() < 1e-12, "{}", area(rim));
    // over each other they are so too
    let other = of("other", bar(Contour::Box, [0.25, 0.02, 0.0], [0.1, 0.05], 0.02));
    let made = joined("both", Operation::Union, plate(), vec![other], Seam::SHARP);
    let found = rims(&made, "plate", "+z", TOP);
    assert!((area(&found.all[0]) - 0.095).abs() < 1e-12);
}

#[test]
fn a_hundred_cuts_on_a_face_are_found_while_it_is_dragged() {
    let drills = (0..100).map(|i| {
        let at = [
            0.038 * f64::from(i % 10) - 0.171,
            0.018 * f64::from(i / 10) - 0.081,
            0.0,
        ];
        of("drills", bar(Contour::Circle, at, [0.004; 2], 0.05))
    });
    let made = joined("cut", Operation::Subtract, plate(), drills.collect(), Seam::SHARP);
    let began = Instant::now();
    let found = rims(&made, "plate", "+z", TOP);
    let took = began.elapsed();
    println!("{took:?}");
    assert_eq!(found.all.len(), 101);
}

/// The lines moved into the face, and how far they went.
fn inset(found: &Rims, by: f64) -> (Vec<Option<Rim>>, f64) {
    let (all, share) = found.moved(&|_, _| by);
    (all.to_vec(), share * by)
}

#[test]
fn a_rim_is_as_wide_everywhere_and_stops_where_lines_would_cross() {
    // a hole of 3 cm in a plate of 40 x 20
    let made = joined("one", Operation::Subtract, plate(), vec![hole(0.05, 0.03)], Seam::SHARP);
    let found = rims(&made, "plate", "+z", TOP);
    let (all, went) = inset(&found, 0.01);
    assert_eq!(went, 0.01);
    assert!((area(all[0].as_ref().unwrap()) - 0.38 * 0.18).abs() < 1e-12);
    assert!((all[1].as_ref().unwrap().circle.unwrap().1 - 0.04).abs() < 1e-9);
    // between the hole and the long sides are 7 cm: the lines meet in the middle of that
    let (_, went) = inset(&found, 1.0);
    assert!((went - 0.035).abs() < 1e-4, "{went}");
    // the other way the hole closes, and nothing stops it
    let (all, went) = inset(&found, -0.05);
    assert!(went == -0.05 && all[1].is_none());
    assert!((area(all[0].as_ref().unwrap()) - 0.5 * 0.3).abs() < 1e-12);
    // short sides go, and the rest goes on; a plain plate goes until nothing is left
    let notch = of("notch", bar(Contour::Box, [0.2, 0.1, 0.0], [0.01, 0.01], 1.0));
    let notched = joined("cut", Operation::Subtract, plate(), vec![notch], Seam::SHARP);
    let (all, went) = inset(&rims(&notched, "plate", "+z", TOP), 1.0);
    assert!((went - 0.1).abs() < 0.006, "{went}");
    assert!(all[0].as_ref().unwrap().points.len() <= 6);
}

#[test]
fn rows_of_holes_over_the_border_stop_the_rim_half_way_between_them() {
    let places = (0..45).map(|i| [0.05 * f64::from(i % 9) - 0.2, 0.05 * f64::from(i / 9) - 0.1, 0.0]);
    let holes = places.map(|at| of("holes", bar(Contour::Circle, at, [0.01; 2], 0.05)));
    let made = joined("cut", Operation::Subtract, plate(), holes.collect(), Seam::SHARP);
    let found = rims(&made, "plate", "+z", TOP);
    // those on the border are bites out of the outline
    assert_eq!(found.all.len(), 1 + 7 * 3);
    let (all, went) = inset(&found, 0.01);
    assert_eq!(went, 0.01);
    for p in &all[0].as_ref().unwrap().points {
        let least = (0..45).map(|i| [0.05 * f64::from(i % 9) - 0.2, 0.05 * f64::from(i / 9) - 0.1]);
        let least = least.map(|c| (p[0] - c[0]).hypot(p[1] - c[1])).fold(f64::MAX, f64::min);
        assert!(least > 0.02 - 1e-5, "{p:?}: {least}");
    }
    let (_, went) = inset(&found, 1.0);
    assert!((went - 0.015).abs() < 1e-4, "{went}");
}

#[test]
fn a_round_hole_beside_a_sharp_corner_stops_the_rim() {
    // the rim of a corner goes on far past it, and meets the hole with the middle of a side
    for i in 0..60 {
        let turn = f64::from(i) * std::f64::consts::TAU / 60.0;
        let at = [0.07 * turn.cos(), 0.07 * turn.sin(), 0.0];
        let wedge = of("wedge", bar(Contour::Sides(3), [0.0; 3], [0.02; 2], 0.05));
        let hole = of("drill", bar(Contour::Circle, at, [0.01; 2], 0.05));
        let made = joined("cut", Operation::Subtract, plate(), vec![wedge, hole], Seam::SHARP);
        let (all, went) = inset(&rims(&made, "plate", "+z", TOP), 1.0);
        let holes = || all.iter().flatten().filter(|rim| rim.is_hole);
        let (middle, radius) = holes().find_map(|rim| rim.circle).unwrap();
        let wedge = holes().find(|rim| rim.circle.is_none()).unwrap();
        for (k, a) in wedge.points.iter().enumerate() {
            let b = wedge.points[(k + 1) % wedge.points.len()];
            for j in 0..200 {
                let s = f64::from(j) / 200.0;
                let far = (a[0] + s * (b[0] - a[0]) - middle[0]).hypot(a[1] + s * (b[1] - a[1]) - middle[1]);
                assert!(far > radius - 1e-9, "{i}: {far} {radius} after {went}");
            }
        }
    }
}

/// A plate with up to eight things cut into it or put on it, straight or slanted, over each other as chance has it.
fn part(dice: &mut Dice) -> Arc<Shape> {
    let mut made = plate();
    for i in 0..1 + dice.of(8) {
        let at = [dice.roll(-0.22, 0.22), dice.roll(-0.12, 0.12), dice.roll(-0.03, 0.03)];
        let outline = [Contour::Box, Contour::Circle, Contour::Sides(3 + dice.of(5))][dice.of(3) as usize].clone();
        let half = [dice.roll(0.01, 0.06), dice.roll(0.01, 0.06)];
        let mut solid = bar(outline, at, half, dice.roll(0.005, 0.05));
        solid.degrees = match dice.of(3) {
            0 => [0.0; 3],
            1 => [0.0, 0.0, dice.roll(-90.0, 90.0)],
            _ => [dice.roll(-40.0, 40.0), dice.roll(-40.0, 40.0), 0.0],
        };
        let how = if dice.of(3) == 0 {
            Operation::Union
        } else {
            Operation::Subtract
        };
        made = joined(
            &format!("j{i}"),
            how,
            made,
            vec![of(&format!("s{i}"), solid)],
            Seam::SHARP,
        );
    }
    made
}

#[test]
fn of_chance_shapes_the_lines_hold_just_the_face() {
    let (mut faces, mut open) = (0, 0);
    for seed in 0..150 {
        let mut dice = Dice(7_919 * seed + 3);
        let made = part(&mut dice);
        let twin = Twin::new(&made);
        let gauge = Gauge::new(&made);
        let mut probe = gauge.probe();
        for _ in 0..6 {
            let from = [
                dice.roll(-0.2, 0.2),
                dice.roll(-0.1, 0.1),
                if dice.of(2) == 0 { 1.0 } else { -1.0 },
            ];
            let way = [0.0, 0.0, -from[2]];
            let Some(far) = probe.crossings(from, way, 2.0, 1e-9).first().copied() else {
                continue;
            };
            let p = add(from, scale(way, far));
            let Some(face) = probe.face(p) else { continue };
            // the place as the solid has it is not told here, so only what isn't turned
            let solid = face.by.strip_prefix('s').and_then(|i| i.parse::<u32>().ok());
            if solid.is_some() {
                continue;
            }
            let Ok(Some(found)) = twin.rims(&face, p, p, &[]) else {
                open += 1;
                println!("seed {seed}: no line around {face:?} at {p:?}");
                continue;
            };
            faces += 1;
            let has = |q: [f64; 2]| found.all.iter().filter(|rim| rim.has(q)).count() % 2 == 1;
            assert!(has([0.0; 2]), "seed {seed}: the place itself is outside");
            let out = found.at.axes[2];
            for _ in 0..60 {
                let q = [dice.roll(-0.3, 0.3), dice.roll(-0.2, 0.2)];
                let at = found.at.outside([q[0], q[1], 0.0]);
                let [over, under] = [1e-6, -1e-6].map(|d| probe.value(add(at, scale(out, d))));
                // right beside a line nothing is sure
                let near = found
                    .all
                    .iter()
                    .flat_map(|r| &r.points)
                    .any(|p| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-4);
                if has(q) && !near {
                    assert!(over > 0.0 && under < 0.0, "seed {seed}: {over} {under} at {at:?}");
                }
            }
        }
    }
    println!("{faces} faces, {open} without a line");
    assert!(faces > 400 && open == 0, "{faces} faces, {open} without a line");
}
