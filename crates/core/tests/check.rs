// SPDX-License-Identifier: GPL-3.0-or-later
//! What a check finds is what was put wrong on purpose, and as thick, deep or far as a formula says.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use orrastra_core::{Checked, Desk, FaultKind, Limits, Report, Urgency, check};
use orrastra_field::{Bend, Contour, Ends, Lean, Operation, Pulled, Seam, Shape, ShapeKind};
use orrastra_geometry::{Bench, Column, Cuts, Faces, Geometry};
use orrastra_nodes::Data;
use orrastra_scene::{Matrix, V3};

fn pulled(name: &str, outline: Contour, at: V3, half: [f64; 2], tall: f64) -> Arc<Shape> {
    let none = Bend::default();
    let solid = Pulled {
        along: 2,
        at,
        off: [0.0; 3],
        degrees: [0.0; 3],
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
    };
    Shape::new(ShapeKind::Pulled(solid), &name.into())
}

fn joined(a: Arc<Shape>, b: Vec<Arc<Shape>>, how: Operation) -> Arc<Shape> {
    let name = format!("{how:?} {}", b.len());
    let seam = Seam::SHARP;
    Shape::new(ShapeKind::Joined { a, b, how, seam }, &name.as_str().into())
}

fn checked(name: &str, data: Data, place: Matrix) -> Checked {
    Checked {
        object: name.into(),
        label: name.into(),
        data,
        place,
    }
}

fn found(desk: &Desk, shapes: Vec<Checked>, wall: f64) -> Report {
    let (engine, nets, now) = (desk.engine().clone(), desk.nets().clone(), desk.now());
    let limits = Limits {
        wall,
        sliver: 0.04 * wall,
    };
    let (to, done) = channel();
    let work = move |job: &Arc<_>| check(shapes, limits, &nets, &engine, now, job);
    desk.jobs()
        .start("", "check", Urgency::Hand, work, move |did| to.send(did).unwrap());
    done.recv().unwrap().unwrap()
}

fn kinds(report: &Report) -> BTreeMap<FaultKind, usize> {
    let mut all = BTreeMap::new();
    for fault in &report.faults {
        *all.entry(fault.kind).or_default() += 1;
    }
    all
}

fn turned() -> [V3; 3] {
    let ((sa, ca), (sb, cb)) = (0.7f64.sin_cos(), 1.1f64.sin_cos());
    [[ca, -sa * cb, sa * sb], [sa, ca * cb, -ca * sb], [0.0, sb, cb]]
}

/// A plate with holes near its rim, one of them too near, with a room inside, a crumb beside it, and a scratch.
#[test]
fn a_solid_shows_its_thin_walls_crumbs_rooms_and_slivers() {
    let desk = Desk::open(|| {});
    let hole = |i: usize, wall: f64| {
        let at = [0.1 * i as f64 - 0.35, 0.2 - 0.02 - wall, 0.0];
        pulled(&format!("hole{i}"), Contour::Circle, at, [0.02; 2], 0.1)
    };
    let cuts = vec![
        hole(0, 0.0013),
        hole(1, 0.0031),
        hole(2, 0.02),
        // a pocket with a floor of 1.7 mm, and one with enough left
        pulled("deep", Contour::Box, [0.0, -0.1, 0.03], [0.03; 2], 0.0483),
        pulled("flat", Contour::Box, [0.1, -0.1, 0.03], [0.03; 2], 0.03),
        pulled("room", Contour::Box, [0.25, 0.0, 0.0], [0.02; 2], 0.005),
        // so low that its four walls are slivers
        pulled("scratch", Contour::Box, [-0.25, -0.1, 0.02], [0.03, 0.05], 0.000_05),
    ];
    let plate = pulled("plate", Contour::Box, [0.0; 3], [0.4, 0.2], 0.02);
    let crumb = pulled("crumb", Contour::Circle, [0.0, 0.3, 0.0], [0.004; 2], 0.01);
    let part = joined(joined(plate, cuts, Operation::Subtract), vec![crumb], Operation::Union);
    for (size, turn) in [
        (1.0, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        (2.5, turned()),
    ] {
        let place = Matrix {
            turn: turn.map(|row| row.map(|x| x * size)),
            at: [3.0, 1.0, -2.0],
        };
        let shapes = vec![checked("Part", Data::Field(part.clone()), place)];
        let report = found(&desk, shapes, 0.0025 * size);
        let walls: Vec<_> = report.faults.iter().filter(|f| f.kind == FaultKind::ThinWall).collect();
        let thick: Vec<f64> = walls.iter().map(|f| f.size.unwrap() / size).collect();
        assert_eq!(thick.len(), 2, "{thick:?}");
        for (is, wanted) in thick.iter().zip([0.0013, 0.0017]) {
            assert!((is - wanted).abs() < 1e-6 * wanted + 1e-9, "{is} for {wanted}");
        }
        for wall in walls {
            assert_eq!(wall.parts.len(), 2, "both of its sides");
        }
        let mut all = kinds(&report);
        all.remove(&FaultKind::ThinWall);
        let wanted = [(FaultKind::Loose, 1), (FaultKind::Room, 1), (FaultKind::Sliver, 4)];
        assert_eq!(all, BTreeMap::from(wanted));
        let at = |kind| report.faults.iter().find(|f| f.kind == kind).unwrap().at;
        let off = |p: V3, q: V3| (0..3).map(|k| (p[k] - q[k]).abs()).fold(0.0, f64::max);
        assert!(off(at(FaultKind::Loose), place.point([0.0, 0.3, 0.0])) < 1e-3 * size);
        assert!(off(at(FaultKind::Room), place.point([0.25, 0.0, 0.0])) < 1e-3 * size);
    }
}

/// Balls, boxes and cylinders turned any way: how deep they reach into each other, and how far they are apart.
#[test]
fn two_solids_say_how_deep_or_how_far() {
    let desk = Desk::open(|| {});
    let turn = turned();
    let place = |at: V3| Matrix { turn, at };
    let level = |at: V3| Matrix {
        turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        at,
    };
    let cube = pulled("cube", Contour::Box, [0.0; 3], [0.5, 0.5], 0.5);
    let rod = pulled("rod", Contour::Circle, [0.0; 3], [0.2; 2], 0.5);
    // the corner of a turned cube that is lowest, and how low
    let low: f64 = -0.5 * turn[2].iter().map(|x| x.abs()).sum::<f64>();
    let rod_low = -0.5 * turn[2][2].abs() - 0.2 * turn[2][0].hypot(turn[2][1]);
    for off in [-0.03, -0.0002, 0.0, 0.0004, 0.07, 2.0] {
        for (name, shape, low, at) in [
            ("cube on its corner", &cube, low, place([0.1, 0.05, 0.5 - low + off])),
            ("rod", &rod, rod_low, place([0.1, 0.05, 0.5 - rod_low + off])),
            ("cube on its side", &cube, -0.5, level([0.3, 0.2, 1.0 + off])),
        ] {
            let _ = low;
            let shapes = vec![
                checked("Floor", Data::Field(cube.clone()), level([0.0; 3])),
                checked("Other", Data::Field(shape.clone()), at),
            ];
            let report = found(&desk, shapes, 0.001);
            let [fault] = &report.faults[..] else {
                panic!("{name}, {off}: {:?}", kinds(&report))
            };
            let size = fault.size.unwrap();
            if off < 0.0 {
                assert_eq!(fault.kind, FaultKind::Overlap, "{name}, {off}");
                // a corner is deepest a little less than where it ends
                assert!(size > 0.0 && size <= -off * 1.05, "{name}: {size} for {off}");
                if name == "cube on its side" {
                    assert!((size + off).abs() < 0.03 * -off, "{name}: {size} for {off}");
                }
            } else {
                assert_eq!(fault.kind, FaultKind::Gap, "{name}, {off}");
                assert!((size - off).abs() < 1e-7 * (1.0 + off), "{name}: {size} for {off}");
            }
        }
    }
}

/// A cube that hangs free in a big hole of a thin plate does not touch it, wherever it hangs.
#[test]
fn a_cube_free_in_a_hole_is_as_far_as_it_looks() {
    let desk = Desk::open(|| {});
    let plate = pulled("plate", Contour::Box, [0.0; 3], [1.0; 2], 0.02);
    let hole = pulled("hole", Contour::Box, [0.0; 3], [0.5; 2], 0.1);
    let plate = joined(plate, vec![hole], Operation::Subtract);
    let cube = pulled("cube", Contour::Box, [0.0; 3], [0.049; 2], 0.049);
    let even = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for at in [
        [-0.195, -0.027, -0.019],
        [0.3, 0.1, 0.01],
        [0.02, -0.41, 0.0],
        [0.0, 0.0, 0.03],
    ] {
        let shapes = vec![
            checked(
                "Plate",
                Data::Field(plate.clone()),
                Matrix {
                    turn: even,
                    at: [0.0; 3],
                },
            ),
            checked("Cube", Data::Field(cube.clone()), Matrix { turn: even, at }),
        ];
        let report = found(&desk, shapes, 0.0);
        let gap = report.faults.iter().find(|f| f.kind == FaultKind::Gap);
        let is = gap.and_then(|f| f.size).expect("they are apart");
        let wanted = 0.5 - 0.049 - at[0].abs().max(at[1].abs());
        assert!((is - wanted).abs() < 1e-7, "{at:?}: {is} for {wanted}");
    }
}

/// A solid that an uneven scale makes flat or long is as deep in another one as the same solid made by its size.
#[test]
fn a_stretched_solid_is_as_deep_as_it_looks() {
    let desk = Desk::open(|| {});
    let turn = turned();
    let stretched = |by: V3| turn.map(|row| std::array::from_fn(|k| row[k] * by[k]));
    let unit = pulled("one", Contour::Box, [0.0; 3], [0.5; 2], 0.5);
    let round = pulled("round", Contour::Circle, [0.0; 3], [0.5; 2], 0.5);
    let deep = |shape: &Arc<Shape>, by: V3, other: V3| {
        let turned_at = Matrix {
            turn,
            at: [3.0, 1.0, -2.0],
        };
        let shapes = vec![
            checked(
                "Stretched",
                Data::Field(shape.clone()),
                Matrix {
                    turn: stretched(by),
                    ..turned_at
                },
            ),
            checked(
                "Cube",
                Data::Field(unit.clone()),
                Matrix {
                    turn,
                    at: turned_at.point(other),
                },
            ),
        ];
        let report = found(&desk, shapes, 1e-5);
        let fault = report.faults.iter().find(|f| f.kind == FaultKind::Overlap);
        fault.map_or(0.0, |f| f.size.unwrap())
    };
    // 10 mm into a side, an end or the top; and a sheet, where it can be no deeper than that is thick
    for (shape, by, axis, wanted) in [
        (&unit, [10.0, 10.0, 0.1], 0, 0.01),
        (&unit, [4.0, 0.2, 0.05], 0, 0.01),
        (&unit, [0.05, 0.05, 3.0], 2, 0.01),
        (&unit, [2.0, 2.0, 0.5], 0, 0.01),
        (&unit, [10.0, 10.0, 0.1], 2, 0.01),
        (&unit, [10.0, 10.0, 0.001], 0, 0.001),
        (&round, [0.1, 4.0, 1.0], 0, 0.01),
    ] {
        let mut other = [0.0; 3];
        other[axis] = 0.5 * by[axis] + 0.5 - 0.01;
        let is = deep(shape, by, other);
        assert!(
            (is - wanted).abs() < 0.03 * wanted,
            "{by:?}, axis {axis}: {is} for {wanted}"
        );
    }
    let mut seed = 7u64;
    let mut dice = |low: f64, high: f64| {
        seed = seed
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        low + (high - low) * (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for round in 0..40 {
        let by: V3 = std::array::from_fn(|_| 10f64.powf(dice(-2.0, 1.0)));
        let other: V3 = std::array::from_fn(|k| dice(-1.0, 1.0) * (0.5 * by[k] + 0.55));
        // every other one with a square cut through it, whose corners can be nearer than any side
        let make = |h: V3| {
            let whole = pulled("same", Contour::Box, [0.0; 3], [h[0], h[1]], h[2]);
            let at = [0.3 * h[0], -0.2 * h[1], 0.0];
            let cut = pulled("cut", Contour::Box, at, [0.4 * h[0], 0.5 * h[1]], 3.0 * h[2]);
            if round % 2 == 0 {
                whole
            } else {
                joined(whole, vec![cut], Operation::Subtract)
            }
        };
        let (is, wanted) = (
            deep(&make([0.5; 3]), by, other),
            deep(&make(by.map(|x| 0.5 * x)), [1.0; 3], other),
        );
        // each is as good as the deepest to a few hundredths
        assert!(
            (is - wanted).abs() <= 0.05 * wanted,
            "{round}: {by:?} at {other:?}: {is} for {wanted}"
        );
    }
}

/// The nearest places of two boxes or cylinders in chance places, found a second way: going back and forth between the nearest
/// places by formulas, very often.
#[test]
fn a_gap_agrees_with_a_second_method() {
    let desk = Desk::open(|| {});
    let mut seed = 7u64;
    let mut dice = |low: f64, high: f64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + (high - low) * (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    let (mut gaps, mut overlaps) = (0, 0);
    for i in 0..60 {
        let mut block = |round: bool| {
            let ((sa, ca), (sb, cb)) = (dice(-3.0, 3.0).sin_cos(), dice(-3.0, 3.0).sin_cos());
            let size = dice(0.5, 2.0);
            let turn = [[ca, -sa * cb, sa * sb], [sa, ca * cb, -ca * sb], [0.0, sb, cb]];
            let place = Matrix {
                turn: turn.map(|row| row.map(|x| x * size)),
                at: [dice(-0.7, 0.7), dice(-0.7, 0.7), dice(-0.7, 0.7)],
            };
            let r = dice(0.05, 0.4);
            (
                [r, if round { r } else { dice(0.05, 0.4) }],
                dice(0.05, 0.5),
                place,
                round,
            )
        };
        let both = [block(i % 2 == 0), block(i % 3 == 0)];
        let nearest = |(half, tall, place, round): &([f64; 2], f64, Matrix, bool), p: V3| {
            let [mut x, mut y, z] = place.back().unwrap().point(p);
            if *round {
                let far = (x.hypot(y) / half[0]).max(1.0);
                (x, y) = (x / far, y / far);
            }
            place.point([
                x.clamp(-half[0], half[0]),
                y.clamp(-half[1], half[1]),
                z.clamp(-tall, *tall),
            ])
        };
        let (mut p, mut q) = (both[0].2.at, both[1].2.at);
        for _ in 0..20_000 {
            p = nearest(&both[0], q);
            q = nearest(&both[1], p);
        }
        let far = (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f64>().sqrt();
        let shapes = both.iter().map(|(half, tall, place, round)| {
            let outline = if *round { Contour::Circle } else { Contour::Box };
            let name = format!("{half:?}");
            checked(
                &name,
                Data::Field(pulled(&name, outline, [0.0; 3], *half, *tall)),
                *place,
            )
        });
        let report = found(&desk, shapes.collect(), 0.0);
        let fault = report
            .faults
            .iter()
            .find(|f| matches!(f.kind, FaultKind::Overlap | FaultKind::Gap))
            .unwrap();
        if far > 1e-3 {
            gaps += 1;
            assert_eq!(fault.kind, FaultKind::Gap, "{i}");
            let size = fault.size.unwrap();
            assert!((size - far).abs() < 1e-8, "{i}: {size} for {far}");
        } else if far < 1e-9 {
            overlaps += 1;
            assert_eq!(fault.kind, FaultKind::Overlap, "{i}");
        }
    }
    assert!(gaps > 10 && overlaps > 10, "{gaps}, {overlaps}");
}

fn mesh(bench: &Bench, place: &[[f32; 3]], faces: &[Vec<i64>]) -> Geometry {
    let points = Cuts::even(place.len() as u64);
    let corner: Vec<i64> = faces.iter().flatten().copied().collect();
    let corners = Cuts::even(corner.len() as u64);
    let rows = Cuts::even(faces.len() as u64);
    let mut at = 0;
    let starts: Vec<i64> = faces
        .iter()
        .map(|f| {
            at += f.len() as i64;
            at - f.len() as i64
        })
        .collect();
    let build = Faces {
        point: Column::from_vec(bench, &corners, 1, corner).unwrap(),
        start: Column::from_vec(bench, &rows, 1, starts).unwrap(),
        closed: Column::from_vec(bench, &rows, 1, vec![1u8; faces.len()]).unwrap(),
    };
    let place = Column::from_vec(bench, &points, 3, place.concat()).unwrap();
    Geometry::points(place, points).with_faces(build, corners, rows)
}

/// Cubes, each with one thing wrong or nothing.
#[test]
fn a_mesh_shows_its_holes_and_faces_that_look_the_wrong_way() {
    let desk = Desk::open(|| {});
    let (to, done) = channel();
    let engine = desk.engine().clone();
    let keep = move |job: &Arc<_>| Ok(engine.bench(job));
    desk.jobs()
        .start("", "mesh", Urgency::Hand, keep, move |did| to.send(did).unwrap());
    let bench = done.recv().unwrap().unwrap();
    let cube = |half: f32| -> Vec<[f32; 3]> {
        let corner = |i: usize| std::array::from_fn(|k| if i >> k & 1 == 0 { -half } else { half });
        (0..8).map(corner).collect()
    };
    // all look outward
    let faces: Vec<Vec<i64>> = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .map(|f| f.to_vec())
    .to_vec();
    let turned =
        |all: &[Vec<i64>]| -> Vec<Vec<i64>> { all.iter().map(|f| f.iter().rev().copied().collect()).collect() };
    let more = |all: &[Vec<i64>]| -> Vec<Vec<i64>> { all.iter().map(|f| f.iter().map(|p| p + 8).collect()).collect() };
    let with = |all: &[Vec<i64>], one: Vec<i64>| [all.to_vec(), vec![one]].concat();
    let both = |a: f32, b: f32, off: f32| {
        let b = cube(b).into_iter().map(|[x, y, z]| [x + off, y, z]);
        cube(a).into_iter().chain(b).collect::<Vec<_>>()
    };
    let mut one_turned = faces.clone();
    one_turned[3].reverse();
    use FaultKind::{Flipped, Hole, Loose, ManyFaces, NoArea, Room};
    type Case = (&'static str, Vec<[f32; 3]>, Vec<Vec<i64>>, Vec<(FaultKind, usize)>);
    let cases: Vec<Case> = vec![
        ("whole", cube(0.5), faces.clone(), vec![]),
        ("a face is missing", cube(0.5), faces[1..].to_vec(), vec![(Hole, 4)]),
        ("a face is turned", cube(0.5), one_turned.clone(), vec![(Flipped, 1)]),
        ("inside out", cube(0.5), turned(&faces), vec![(Flipped, 6)]),
        (
            "a wall inside",
            cube(0.5),
            with(&faces, vec![0, 1, 7, 6]),
            vec![(ManyFaces, 1), (ManyFaces, 1), (Hole, 1), (Hole, 1)],
        ),
        (
            "a face on one line",
            cube(0.5),
            with(&faces[1..], vec![0, 1, 0]),
            vec![(NoArea, 1)],
        ),
        (
            "a crumb",
            both(0.5, 0.01, 0.7),
            [faces.clone(), more(&faces)].concat(),
            vec![(Loose, 6)],
        ),
        (
            "a room",
            both(0.5, 0.2, 0.0),
            [faces.clone(), more(&turned(&faces))].concat(),
            vec![(Room, 6)],
        ),
    ];
    for (name, place, faces, wanted) in cases {
        let data = Data::Geometry(Arc::new(mesh(&bench, &place, &faces)));
        let report = found(
            &desk,
            vec![checked("Mesh", data, Matrix::moved([1.0, 2.0, 3.0]))],
            0.001,
        );
        let mut all: Vec<_> = report.faults.iter().map(|f| (f.kind, f.many)).collect();
        if name == "a face on one line" {
            all.retain(|(kind, _)| *kind == NoArea);
        }
        all.sort_unstable();
        let mut wanted = wanted;
        wanted.sort_unstable();
        assert_eq!(all, wanted, "{name}");
    }
}

/// A plate with 500 holes, one step each, is gone through on threads of its own, and the check ends soon when it is stopped.
#[test]
fn a_check_of_a_big_part_can_be_stopped() {
    let desk = Desk::open(|| {});
    let hole = |i: usize| {
        let at = [(i % 25) as f64 * 0.1 - 1.2, (i / 25) as f64 * 0.1 - 0.95, 0.0];
        pulled(&format!("hole {i}"), Contour::Circle, at, [0.03; 2], 1.0)
    };
    let plate = pulled("plate", Contour::Box, [0.0; 3], [1.5, 1.2], 0.05);
    let part = (0..500).fold(plate, |part, i| joined(part, vec![hole(i)], Operation::Subtract));
    let shapes = vec![checked("plate", Data::Field(part), Matrix::NONE)];
    // from one hole to the next there are 40 mm
    let report = found(&desk, shapes.clone(), 0.05);
    assert_eq!(report.faults.len(), 100, "no more are listed");
    assert!(
        report
            .faults
            .iter()
            .all(|f| (f.size.unwrap() - 0.04).abs() < 1e-5 && f.parts.len() == 2)
    );
    assert_eq!(
        report.notes.len(),
        1,
        "it says how many more there are: {:?}",
        report.notes
    );

    let fresh = Desk::open(|| {}); // one that knows nothing of the part yet
    let (engine, nets, now) = (fresh.engine().clone(), fresh.nets().clone(), fresh.now());
    let (to, ended) = channel();
    let work = move |job: &Arc<_>| {
        to.send(None).unwrap();
        let did = check(shapes, Limits::default(), &nets, &engine, now, job);
        to.send(Some(did.is_err())).unwrap();
        did
    };
    fresh.jobs().start("check", "check", Urgency::Hand, work, |_| ());
    ended.recv().unwrap();
    let asked = Instant::now();
    fresh.jobs().stop("check");
    assert_eq!(ended.recv().unwrap(), Some(true), "it went on to its end");
    assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
}
