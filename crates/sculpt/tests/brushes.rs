// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes laid on shapes, and what is there afterwards, felt with rays.

use std::sync::Arc;
use std::time::Instant;

use orrastra_field::{
    Bend, Bevel, BevelEnd, BevelStop, Change, Contour, Corner, Ends, Gauge, Lean, Operation, Pulled, Seam, SeamKind,
    Shape, ShapeKind, Wall, long,
};
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_scene::{Map, Matrix, STILL, Turn, Value, sized};
use orrastra_sculpt::{Below, Carry, Clay, Onto, Sculpting, brushes, carries, clears, inverts, play, project_all};
use orrastra_store::Budget;
use orrastra_strokes::{Point, Stroke};

type P3 = [f64; 3];

fn work<T: Send + 'static>(work: impl FnOnce(&Arc<Job>) -> T + Send + 'static) -> T {
    let jobs = Jobs::new(4, &Budget::new(1 << 32));
    let (done, made) = std::sync::mpsc::channel();
    let _job = jobs.start(
        "",
        "strokes",
        Urgency::Hand,
        move |job| Ok(work(job)),
        move |is| {
            done.send(is.unwrap()).ok();
        },
    );
    made.recv().unwrap()
}

fn shape(kind: ShapeKind) -> Arc<Shape> {
    Shape::new(kind, &"step".into())
}

fn block(half: [f64; 2], tall: f64, round: f64) -> Arc<Shape> {
    let bend = Bend {
        size: round,
        flat: false,
    };
    shape(ShapeKind::Pulled(Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline: Contour::Box,
        half,
        tall,
        corner: bend,
        low: bend,
        high: bend,
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }))
}

/// The shape with what strokes left on it.
fn with(below: &Arc<Shape>, clay: &Clay) -> Gauge {
    with_world(below, clay, &STILL)
}

fn with_world(below: &Arc<Shape>, clay: &Clay, world: &Turn) -> Gauge {
    let seen = Below::new(below, world);
    let change = clay.change(&seen);
    Gauge::new(&shape(ShapeKind::Changed {
        of: below.clone(),
        change,
    }))
}

/// A stroke of one of our brushes over these places, each on the surface below with the way it faces.
fn stroke(name: &str, radius: f64, settings: &[(&str, Value)], places: impl Iterator<Item = [P3; 2]>) -> Stroke {
    let mut brush = brushes()
        .iter()
        .find(|b| b.get("name").text() == Some(name))
        .unwrap()
        .clone();
    for (id, value) in settings {
        brush.set(id, value.clone()).unwrap();
    }
    let mut stroke = Stroke::new(brush);
    let apart = 0.2 * radius;
    stroke.points = places
        .enumerate()
        .map(|(i, [at, out])| Point {
            at,
            out,
            radius,
            apart,
            pressure: 1.0,
            tilt: [0.0; 2],
            turn: 0.0,
            time: 0.01 * i as f64,
        })
        .collect();
    stroke
}

/// Along X on the top of a block, at this height.
fn along(radius: f64, from: f64, to: f64, y: f64, z: f64) -> impl Iterator<Item = [P3; 2]> {
    let many = ((to - from) / (0.2 * radius)).round() as usize;
    (0..=many).map(move |i| [[from + 0.2 * radius * i as f64, y, z], [0.0, 0.0, 1.0]])
}

/// How high the surface is.
fn high(gauge: &Gauge, x: f64, y: f64) -> f64 {
    gauge
        .probe()
        .hit([x, y, 2.0], [0.0, 0.0, -1.0], 4.0)
        .map_or(f64::NAN, |found| found.at[2])
}

/// Lays strokes one after the other.
fn laid(below: &Arc<Shape>, strokes: Vec<Stroke>) -> Clay {
    let seen = Arc::new(Below::new(below, &strokes[0].world));
    work(move |job| {
        let lay = |clay, stroke: &Stroke| play(job, &seen, &clay, stroke).unwrap();
        strokes.iter().fold(Clay::on(&seen), lay)
    })
}

fn no_pen() -> (&'static str, Value) {
    ("pressure_strength", Value::Bool(false))
}

#[track_caller]
fn lower(a: f64, b: f64) {
    assert!(a < b, "{a} is not below {b}");
}

#[track_caller]
fn same(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a}, not {b}");
}

/// The largest step in the value from one side of a tile's border to the other, near the surface, as a part of its cell.
fn largest_gap(gauge: &Gauge, cell: f64, [low, high]: [P3; 2]) -> f64 {
    let mut probe = gauge.probe();
    let size = 7.0 * cell;
    let mut most = 0f64;
    for k in 0..3 {
        let (a, b) = ((k + 1) % 3, (k + 2) % 3);
        let mut plane = (low[k] / size).ceil() * size;
        while plane < high[k] {
            for i in 0..80 {
                for j in 0..80 {
                    let mut p = [plane; 3];
                    p[a] = low[a] + (high[a] - low[a]) * (f64::from(i) + 0.37) / 80.0;
                    p[b] = low[b] + (high[b] - low[b]) * (f64::from(j) + 0.41) / 80.0;
                    let [x, y] = [-1e-9, 1e-9].map(|by| {
                        let mut p = p;
                        p[k] += by;
                        probe.value(p)
                    });
                    if x.abs().min(y.abs()) < 2.0 * cell || x * y < 0.0 {
                        most = most.max((x - y).abs());
                    }
                }
            }
            plane += size;
        }
    }
    most / cell
}

#[test]
fn a_stroke_beside_a_sharp_edge_leaves_it_sharp() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    for name in ["Draw", "Clay", "Smooth", "Flatten", "Crease", "Pinch", "Trim", "Grab"] {
        let bump = stroke("Draw", 0.06, &[], along(0.06, -0.2, 0.2, 0.42, 1.0));
        let then = stroke(name, 0.06, &[], along(0.06, -0.2, 0.2, 0.43, 1.0));
        let now = with(&below, &laid(&below, vec![bump, then]));
        assert!(high(&now, 0.0, 0.42) > 1.002);
        let mut probe = now.probe();
        for i in 0..200 {
            let x = -0.3 + 0.003 * f64::from(i);
            for (p, is) in [
                ([x, 0.4999, 1.0], 0.0),
                ([x, 0.5, 0.9999], 0.0),
                ([x, 0.501, 1.0], 0.001),
                ([x, 0.498, 0.998], -0.002),
            ] {
                let v = probe.value(p);
                assert!((v - is).abs() < 1e-6, "{name}: {v} at {p:?}, not {is}");
            }
        }
    }
}

#[test]
fn copies_at_a_mirror_leave_no_ridge() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    for name in ["Draw", "Clay", "Crease", "Draw Sharp"] {
        let one = stroke(name, 0.06, &[], along(0.06, -0.2, 0.2, 0.0, 1.0));
        let mut two = one.clone();
        two.symmetry.mirror = [false, true, false];
        let [one, two] = [one, two].map(|s| with(&below, &laid(&below, vec![s])));
        for i in -10..=10 {
            let y = 0.006 * f64::from(i);
            let (a, b) = (high(&one, 0.0, y), high(&two, 0.0, y));
            assert!((a - b).abs() < 1e-6, "{name}");
        }
    }
}

#[test]
fn tiles_of_two_sizes_meet_without_a_crack() {
    let below = block([0.5, 0.5], 1.0, 0.02);
    let large = stroke("Draw", 0.2, &[], along(0.2, -0.2, 0.2, 0.1, 1.0));
    let small = stroke("Clay", 0.04, &[], along(0.04, -0.2, 0.2, 0.05, 1.05));
    let smaller = stroke("Smooth", 0.02, &[], along(0.02, -0.1, 0.1, 0.03, 1.05));
    let again = stroke("Draw", 0.2, &[], along(0.2, -0.1, 0.1, -0.05, 1.05));
    let clay = laid(&below, vec![large, small, smaller, again]);
    let cell = clay.sizes().map(|s| s.0).fold(1.0, f64::min);
    let now = with(&below, &clay);
    let gap = largest_gap(&now, cell, [[-0.4, -0.4, 0.95], [0.4, 0.4, 1.12]]);
    assert!(gap < 0.02, "{gap}");
}

#[test]
fn grab_takes_what_is_under_it_along() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    // also three times as far as the brush is wide
    for up in [0.03, 0.1, 0.3] {
        let places = (0..=10).map(|i| [[0.0, 0.0, 1.0 + up * 0.1 * f64::from(i)], [0.0, 0.0, 1.0]]);
        let now = with(&below, &laid(&below, vec![stroke("Grab", 0.1, &[no_pen()], places)]));
        let [top, side, rim, out] = [0.0, 0.05, 0.095, 0.11].map(|y| high(&now, 0.0, y) - 1.0);
        assert!((top - up).abs() < 0.002, "{top} instead of {up}");
        assert!(
            top > side && side > rim && rim > 0.0 && out.abs() < 1e-6,
            "{side} {rim} {out}"
        );
    }
}

/// Two lips 10 mm apart. What is pulled goes, and the other one stays to the bit, also where the pulled one comes over it.
#[test]
fn grab_leaves_the_other_lip_alone() {
    let below = shape(ShapeKind::Joined {
        a: block([0.5, 0.5], 1.0, 0.0),
        b: vec![block([0.005, 0.6], 3.0, 0.0)],
        how: Operation::Subtract,
        seam: Seam::SHARP,
    });
    let pull = |to: P3, connected: bool| {
        let places = (0..=10).map(|i| {
            let by = 0.1 * f64::from(i);
            [[0.03 + by * to[0], by * to[1], 1.0 + by * to[2]], [0.0, 0.0, 1.0]]
        });
        let settings = [no_pen(), ("connected", connected.into())];
        with(&below, &laid(&below, vec![stroke("Grab", 0.1, &settings, places)]))
    };
    let other = |gauge: &Gauge| [-0.01, -0.03, -0.06].map(|x| high(gauge, x, 0.0) - 1.0);
    let up = pull([0.0, 0.0, 0.05], true);
    assert!(high(&up, 0.03, 0.0) > 1.045);
    assert!(other(&up).iter().all(|off| off.abs() < 1e-6), "{:?}", other(&up));
    assert!(other(&pull([0.0, 0.0, 0.05], false))[0] > 0.02);
    // down the lip goes, and the wall of the other one is still there
    let down = pull([0.0, 0.0, -0.05], true);
    assert!(high(&down, 0.03, 0.0) < 0.955);
    assert!(other(&down).iter().all(|off| off.abs() < 1e-6), "{:?}", other(&down));
    let wall = down.probe().hit([0.0, 0.0, 0.98], [-1.0, 0.0, 0.0], 1.0).unwrap().at[0];
    same(wall, -0.005, 1e-4);
    lower(
        largest_gap(&up, 1.0 / 128.0, [[-0.1, -0.1, 0.9], [0.15, 0.1, 1.1]]),
        0.05,
    );
}

/// A sheet thinner than the cells of the brush goes as one, and a stroke that says nothing of what is connected is from before there was
/// such a thing: it takes all along.
#[test]
fn grab_takes_thin_parts_whole_and_old_strokes_as_they_were() {
    let bend = Bend { size: 0.0, flat: false };
    let sheet = shape(ShapeKind::Pulled(Pulled {
        at: [0.0; 3],
        degrees: [0.0, 45.0, 0.0],
        off: [0.0; 3],
        outline: Contour::Box,
        half: [0.5, 0.5],
        tall: 0.005,
        corner: bend,
        low: bend,
        high: bend,
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }));
    let places = || (0..=10).map(|i| [[0.0, 0.0, 0.0035 + 0.005 * f64::from(i)], [0.0, 0.0, 1.0]]);
    let [all, one] = [false, true].map(|connected| {
        let settings = [no_pen(), ("connected", connected.into())];
        with(&sheet, &laid(&sheet, vec![stroke("Grab", 0.1, &settings, places())]))
    });
    for i in -10..=10 {
        let (x, y) = (0.01 * f64::from(i), 0.004 * f64::from(i));
        same(high(&all, x, y), high(&one, x, y), 1e-6);
    }

    let lips = shape(ShapeKind::Joined {
        a: block([0.5, 0.5], 1.0, 0.0),
        b: vec![block([0.005, 0.6], 3.0, 0.0)],
        how: Operation::Subtract,
        seam: Seam::SHARP,
    });
    let places = (0..=10).map(|i| [[0.03, 0.0, 1.0 + 0.005 * f64::from(i)], [0.0, 0.0, 1.0]]);
    let mut old = stroke("Grab", 0.1, &[no_pen()], places).write();
    let Some(Value::Map(brush)) = old.get("brush").cloned() else {
        panic!("a stroke has its brush")
    };
    let brush = brush.iter().filter(|(name, _)| ***name != *"connected");
    let brush = brush.map(|(name, value)| (name.clone(), value.clone())).collect();
    old.set("brush", Value::Map(brush));
    let old = with(&lips, &laid(&lips, vec![Stroke::read(&old).unwrap()]));
    assert!(high(&old, -0.01, 0.0) > 1.02);
}

/// Going on after each few points, as a hand does, gives the bits that playing it whole gives.
#[test]
fn a_stroke_laid_bit_by_bit_is_the_stroke_played() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let mut onto = Onto::default();
    onto.add(Matrix::NONE, &block([0.6, 0.6], 1.03, 0.0));
    let seen = Arc::new(Below::new(&below, &STILL)).with(&onto);
    // its coarser tiles are cut up on the way
    let first = stroke("Draw", 0.3, &[], along(0.3, -0.1, 0.1, 0.45, 1.0));
    let clay = laid(&below, vec![first]);
    for brush in brushes().iter().filter(|brush| !carries(brush)) {
        let name = brush.get("name").text().unwrap().to_owned();
        let then = stroke(&name, 0.06, &[], along(0.06, -0.05, 0.05, 0.47, 1.02));
        let (seen, clay) = (seen.clone(), clay.clone());
        let same = work(move |job| {
            let whole = play(job, &seen, &clay, &then).unwrap();
            let mut hand = Sculpting::new(job, &seen, &clay, &then).unwrap();
            let (all, some) = (then.points.len(), then.points.len().div_ceil(5));
            for from in (0..all).step_by(some) {
                hand.lay(&then, from..all.min(from + some)).unwrap();
                hand.clay().unwrap();
            }
            assert!(whole != clay, "it did nothing");
            hand.clay().unwrap() == whole
        });
        assert!(same, "{name}");
    }
}

/// A bank along X at Y 0, 14 mm high, and a groove at Y 0.1 as deep. Each brush goes over both once.
#[test]
fn each_brush_does_what_it_is_called() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let strong = [no_pen(), ("strength", Value::from(1.0))];
    let bank = |y: f64| stroke("Draw", 0.05, &strong, along(0.05, -0.2, 0.2, y, 1.0));
    let mut groove = bank(0.1);
    groove.invert = true;
    let before = laid(&below, vec![bank(0.0), groove]);
    let seen = Arc::new(Below::new(&below, &STILL));
    // how high the bank, the middle and the groove are, in millimeters, and how far the bank's side at half its height is from it
    let look = |clay: &Clay| {
        let now = with(&below, clay);
        let mm = |y: f64| 1000.0 * (high(&now, 0.0, y) - 1.0);
        let half = (0..100).map(|i| 0.001 * f64::from(i)).find(|y| mm(*y) < mm(0.0) / 2.0);
        [mm(0.0), mm(0.05), mm(0.1), 1000.0 * half.unwrap_or(1.0)]
    };
    let was = look(&before);
    let after = |name: &str, settings: &[(&str, Value)], invert: bool| {
        let mut over = stroke(name, 0.1, settings, along(0.1, -0.2, 0.2, 0.05, 1.0));
        over.invert = invert;
        let (seen, before) = (seen.clone(), before.clone());
        look(&work(move |job| play(job, &seen, &before, &over).unwrap()))
    };
    let all = |name: &str| [after(name, &[], false), after(name, &[], true)];

    for name in ["Draw", "Inflate", "Clay", "Clay Strips", "Draw Sharp"] {
        let [up, down] = all(name);
        lower(was[1] + 10.0, up[1]);
        lower(down[1], was[1] - 10.0);
    }
    same(all("Draw")[0][1], 14.7, 0.2); // 0.3 of the radius, times half the strength
    let [cut, ridge] = all("Crease");
    lower(cut[1], -9.0);
    lower(9.0, ridge[1]);
    for name in ["Smooth", "Flatten", "Erase"] {
        let [less, _] = all(name);
        lower(less[0], was[0] - 1.0);
        lower(was[2] + 1.0, less[2]);
        same(less[1], 0.0, 0.5);
    }
    let [fill, scrape] = all("Fill");
    same(fill[0], was[0], 0.1);
    lower(was[2] + 2.0, fill[2]);
    lower(scrape[0], was[0] - 2.0);
    same(scrape[2], was[2], 0.1);
    let [together, apart] = all("Pinch");
    lower(was[3] + 1.0, together[3]); // the side of the bank comes nearer to the stroke
    lower(apart[3], was[3] - 1.0);
    // what goes along with the stroke changes nothing along the bank
    for name in ["Nudge", "Snake Hook"] {
        (0..3).for_each(|k| same(all(name)[0][k], was[k], 0.3));
    }

    // over again in one stroke: the same height, unless it accumulates
    let there_and_back = |settings: &[(&str, Value)]| {
        let mut one = stroke("Draw", 0.1, settings, along(0.1, -0.2, 0.2, 0.05, 1.0));
        let back: Vec<_> = one.points.iter().rev().copied().collect();
        one.points.extend(back);
        high(&with(&below, &laid(&below, vec![one])), 0.0, 0.05) - 1.0
    };
    same(1000.0 * there_and_back(&[]), 14.4, 0.2);
    lower(0.025, there_and_back(&[("build_up", true.into())]));
}

/// Nothing may lie nearer than the shape says, or rays go through it.
#[test]
fn a_sculpted_shape_never_says_too_much() {
    let below = block([0.3, 0.3], 0.6, 0.0);
    let mut wrong = vec![];
    for name in ["Clay", "Smooth", "Crease", "Trim", "Snake Hook", "Grab"] {
        let first = stroke("Draw", 0.1, &[], along(0.1, -0.2, 0.2, 0.28, 0.6));
        let then = stroke(name, 0.07, &[], along(0.07, -0.1, 0.34, 0.25, 0.6));
        let now = with(&below, &laid(&below, vec![first, then]));
        let mut probe = now.probe();
        let mut seed = 7u64;
        let mut roll = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 40) as f64 / (1 << 24) as f64
        };
        for _ in 0..1000 {
            let p = [roll() * 0.8 - 0.4, roll() * 0.3 + 0.1, roll() * 0.4 + 0.4];
            let far = probe.distance(p);
            for _ in 0..12 {
                let way = orrastra_field::unit([roll() - 0.5, roll() - 0.5, roll() - 0.5]);
                let by = far.abs() * (0.5 + 0.499 * roll());
                let q = std::array::from_fn(|k| p[k] + by * way[k]);
                if probe.value(q) * far.signum() < -1e-9 {
                    wrong.push(format!("{name}: {p:?} {far} {q:?} {}", probe.value(q)));
                }
            }
        }
        probe.check().unwrap();
    }
    assert!(wrong.is_empty(), "{} {:?}", wrong.len(), &wrong[..3.min(wrong.len())]);
}

/// How the surface faces along a line of rays, in degrees from Z toward Y, and the largest turn from one to the next.
fn facing(gauge: &Gauge, eps: f64, rays: impl Iterator<Item = [P3; 2]>) -> (Vec<f64>, f64) {
    let mut probe = gauge.probe();
    let all: Vec<f64> = rays
        .filter_map(|[from, way]| probe.hit(from, way, 4.0))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|found| {
            let n = gauge.probe().normal(found.at, eps);
            n[1].atan2(n[2]).to_degrees()
        })
        .collect();
    let most = all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    (all, most)
}

/// The corner runs on through the solid below as a crease of its distances, and must not show where the brush took the edge off.
#[test]
fn a_smoothed_edge_is_round_and_turns_sharp_again_behind_the_stroke() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let d = 0.5f64.sqrt();
    let places = || along(0.05, -0.2, 0.2, 0.5, 1.0).map(move |[p, _]| [p, [0.0, d, d]]);
    let settings = [no_pen(), ("strength", Value::from(1.0))];
    let now = with(
        &below,
        &laid(
            &below,
            (0..4).map(|_| stroke("Smooth", 0.05, &settings, places())).collect(),
        ),
    );
    let turns = |x: f64| {
        let rays = (-60..=60).map(|i| {
            let t = 0.0005 * f64::from(i);
            [[x, 1.0 + t * d, 1.5 - t * d], [0.0, -d, -d]]
        });
        facing(&now, 0.0005, rays).1
    };
    let (round, sharp) = (turns(0.0), turns(0.26));
    assert!(round < 9.0, "{round} degrees within half a millimeter");
    assert!(sharp > 30.0, "{sharp}");
}

/// Along the middle and near the rim of a strip askew over something round. Clay goes by the surface it just made, so any unevenness
/// of it can grow from dab to dab.
#[test]
fn clay_on_something_round_has_no_ripples() {
    let below = block([0.5, 0.5], 1.0, 0.499);
    let place = |turn: f64, aside: f64| {
        let along = [0.8 * turn.sin(), 0.6 * turn.sin(), turn.cos()];
        let out = [-0.6, 0.8, 0.0];
        std::array::from_fn(|k| along[k] * aside.cos() + out[k] * aside.sin())
    };
    let from_middle = |way: P3, far: f64| [way[0] * far, way[1] * far, 0.5 + way[2] * far];
    let round = (0..=50).map(|i| place(0.04 * f64::from(i) - 1.0, 0.0));
    for name in ["Clay", "Clay Strips"] {
        let over = round.clone().map(|way| [from_middle(way, 0.5), way]);
        let now = with(&below, &laid(&below, vec![stroke(name, 0.1, &[no_pen()], over)]));
        let mut probe = now.probe();
        for aside in [0.0, 0.1] {
            let mut mm = |i: i32| {
                let way = place(0.005 * f64::from(i), aside);
                let found = probe.hit(from_middle(way, 1.0), way.map(|x| -x), 1.0).unwrap();
                let from = [found.at[0], found.at[1], found.at[2] - 0.5];
                1000.0 * (from.iter().map(|x| x * x).sum::<f64>().sqrt() - 0.5)
            };
            let all: Vec<f64> = (-100..=100).map(&mut mm).collect();
            let high = all.iter().sum::<f64>() / all.len() as f64;
            // against the middle of what is two dabs to both sides
            let wave = all.windows(33).map(|w| (w[16] - w.iter().sum::<f64>() / 33.0).abs());
            let wave = wave.fold(0.0, f64::max);
            assert!(
                high > 5.0 && wave < 0.015 * high,
                "{name} at {aside}: {high:.2} mm high, waves of {wave:.3} mm"
            );
        }
    }
}

/// Each dab ended as steep as a wall, and a hand saw them as teeth along the rim.
#[test]
fn clay_ends_without_teeth() {
    let below = block([1.0; 2], 0.5, 0.0);
    let dabs = along(0.1, -0.4, 0.4, 0.0, 0.5);
    let clay = laid(&below, vec![stroke("Clay", 0.1, &[no_pen()], dabs)]);
    let gauge = with(&below, &clay);
    let middle = high(&gauge, 0.0, 0.0) - 0.5;
    for k in 0..25 {
        let y = 0.06 + 0.002 * f64::from(k);
        let line: Vec<f64> = (0..100).map(|i| high(&gauge, -0.1 + 0.002 * f64::from(i), y)).collect();
        let bends = line.windows(9).map(|w| (w[0] - 2.0 * w[4] + w[8]).abs());
        lower(bends.fold(0.0, f64::max), 0.01 * middle);
    }
}

/// The brushes that are found by searching. Each is laid as it comes, and what it is for is looked at.
#[test]
fn each_rarer_brush_does_what_it_is_called() {
    let mm = |gauge: &Gauge, x: f64, y: f64| 1000.0 * (high(gauge, x, y) - 1.0);
    let strong = [no_pen(), ("strength", Value::from(1.0))];
    let flat = block([0.5, 0.5], 1.0, 0.0);
    let on_flat = |strokes: Vec<Stroke>| with(&flat, &laid(&flat, strokes));
    let over = |name: &str, y: f64, invert: bool| {
        let mut one = stroke(name, 0.1, &strong, along(0.1, -0.2, 0.2, y, 1.0));
        one.invert = invert;
        one
    };
    let bank = || stroke("Draw", 0.05, &strong, along(0.05, -0.2, 0.2, 0.0, 1.0));
    let groove = || Stroke {
        invert: true,
        ..stroke("Draw", 0.05, &strong, along(0.05, -0.2, 0.2, 0.1, 1.0))
    };

    for name in ["Blob", "Clay Thumb"] {
        lower(10.0, mm(&on_flat(vec![over(name, 0.0, false)]), 0.0, 0.0));
        lower(mm(&on_flat(vec![over(name, 0.0, true)]), 0.0, 0.0), -10.0);
    }
    let ridge = on_flat(vec![over("Multiplane Scrape", 0.0, false)]);
    for y in [-0.04, 0.04] {
        lower(mm(&ridge, 0.1, y), mm(&ridge, 0.1, 0.0) - 10.0);
    }
    let rough = on_flat(vec![over("Randomize", 0.0, false)]);
    let all: Vec<f64> = (-15..=15).map(|i| mm(&rough, 0.01 * f64::from(i), 0.0)).collect();
    let [low, top] = [
        all.iter().copied().fold(0.0, f64::min),
        all.iter().copied().fold(0.0, f64::max),
    ];
    assert!(low < -3.0 && top > 3.0 && top < 30.0, "{low} to {top}");

    // a ball and a cube as large as the ring, drawn along for 0.2 m
    for (solid, side) in [("sphere", 0.0), ("cube", 50.0)] {
        for invert in [false, true] {
            let settings = [no_pen(), ("solid", solid.into()), ("seam", 0.0.into())];
            let mut one = stroke("Boolean", 0.05, &settings, along(0.05, -0.1, 0.1, 0.0, 1.0));
            one.invert = invert;
            let now = on_flat(vec![one]);
            let sign = if invert { -1.0 } else { 1.0 };
            same(mm(&now, 0.0, 0.0), 50.0 * sign, 0.3);
            same(mm(&now, 0.0, 0.045), sign * f64::max(side, 21.8), 0.5);
            same(mm(&now, 0.0, 0.06), 0.0, 0.01);
        }
    }

    // what hits leaves its print: four claws, a narrow cut, knuckles side by side. Turned round they stand out.
    let print = |name: &str, invert: bool| {
        let mut one = stroke(name, 0.1, &[no_pen()], along(0.1, -0.1, 0.1, 0.0, 1.0));
        one.invert = invert;
        let now = on_flat(vec![one]);
        (-100..=100)
            .map(|i| mm(&now, 0.0, 0.001 * f64::from(i)))
            .collect::<Vec<f64>>()
    };
    let hollows = |of: &[f64]| of.windows(2).filter(|w| w[0] > -14.0 && w[1] <= -14.0).count();
    let claws = print("Claw", false);
    assert_eq!(hollows(&claws), 4, "{claws:?}");
    assert!(print("Claw", true).iter().all(|high| *high > -0.1));
    let sword = print("Sword", false);
    let wide = sword.iter().filter(|high| **high < -1.0).count();
    assert!(hollows(&sword) == 1 && wide < 25 && sword[100] < -40.0, "{sword:?}");
    let fist = print("Fist", false);
    assert_eq!(hollows(&fist), 4, "{fist:.0?}");
    assert!(print("Branch", false)[60..140].iter().any(|high| *high < -5.0));
    assert!(print("Mace", false)[100] < -20.0);

    // a bank is turned across, and a quarter of a turn back gives it again
    let drag = |name: &str, radius: f64, far: f64| {
        let places = [[0.0, 0.0, 1.0], [far, 0.0, 1.0]].map(|at| [at, [0.0, 0.0, 1.0]]);
        stroke(name, radius, &[("falloff", "constant".into())], places.into_iter())
    };
    let quarter = 0.1 * std::f64::consts::FRAC_PI_2;
    let turned = on_flat(vec![bank(), drag("Rotate", 0.1, quarter)]);
    lower(12.0, mm(&turned, 0.0, 0.07));
    same(mm(&turned, 0.07, 0.0), 0.0, 0.5);
    let mut back = drag("Rotate", 0.1, quarter);
    back.invert = true;
    let back = on_flat(vec![bank(), drag("Rotate", 0.1, quarter), back]);
    same(mm(&back, 0.07, 0.0), mm(&on_flat(vec![bank()]), 0.07, 0.0), 0.7);
    // the end of a post leans over the way it is dragged
    let post = block([0.03, 0.03], 1.0, 0.01);
    let leans = with(&post, &laid(&post, vec![drag("Pose", 0.1, 0.05)]));
    let side = |z: f64| leans.probe().hit([1.0, 0.0, z], [-1.0, 0.0, 0.0], 2.0).unwrap().at[0];
    lower(0.035, side(0.98));
    same(side(0.5), 0.03, 1e-6);

    // a plate of 20 mm gets a wall of 30
    let plate = block([0.3, 0.3], 0.01, 0.0);
    let wall = [no_pen(), ("wall", Value::from(0.03))];
    let thick = with(
        &plate,
        &laid(
            &plate,
            vec![stroke("Thickness", 0.1, &wall, along(0.1, -0.1, 0.1, 0.0, 0.01))],
        ),
    );
    let top = high(&thick, 0.0, 0.0);
    let low = thick.probe().hit([0.0, 0.0, -1.0], [0.0, 0.0, 1.0], 2.0).unwrap().at[2];
    same(1000.0 * (top - low), 30.0, 1.0);

    // inner corners fill and outer ones stay, and the other way round
    let was = on_flat(vec![bank(), groove()]);
    let filled = on_flat(vec![bank(), groove(), over("Fillet", 0.05, false)]);
    lower(mm(&was, 0.0, 0.1) + 1.0, mm(&filled, 0.0, 0.1));
    same(mm(&filled, 0.0, 0.0), mm(&was, 0.0, 0.0), 0.3);
    let rounded = on_flat(vec![bank(), groove(), over("Fillet", 0.05, true)]);
    lower(mm(&rounded, 0.0, 0.0), mm(&was, 0.0, 0.0) - 1.0);
    same(mm(&rounded, 0.0, 0.1), mm(&was, 0.0, 0.1), 0.3);
    // a soft bank is no edge, the rim of a block is one
    let soft = on_flat(vec![bank(), groove(), over("Edge", 0.05, false)]);
    same(mm(&soft, 0.0, 0.0), mm(&was, 0.0, 0.0), 0.5);
    let rim = |strokes: Vec<Stroke>| {
        let now = on_flat(strokes);
        now.probe()
            .hit(
                [0.0, 1.0, 1.5],
                [0.0, -1.0, -1.0].map(|x| x * std::f64::consts::FRAC_1_SQRT_2),
                2.0,
            )
            .unwrap()
            .at[2]
    };
    lower(rim(vec![over("Edge", 0.5, false)]), 0.998);

    // small bumps go, and something round stays as large as it was
    let ball = block([0.1, 0.1], 0.2, 0.0999);
    let top = |name: &str| {
        let over = stroke(name, 0.1, &strong, along(0.1, -0.06, 0.06, 0.0, 0.2));
        high(&with(&ball, &laid(&ball, vec![over])), 0.0, 0.0)
    };
    same(1000.0 * top("Relax"), 200.0, 1.2);
    lower(1000.0 * top("Smooth"), 195.0);
    let bumps = |more: Option<Stroke>| {
        let now = on_flat([over("Randomize", 0.0, false)].into_iter().chain(more).collect());
        let all = (-10..=10).map(|i| mm(&now, 0.01 * f64::from(i), 0.0).powi(2));
        all.sum::<f64>().sqrt()
    };
    let relaxed = bumps(Some(over("Relax", 0.0, false)));
    lower(relaxed, 0.85 * bumps(None));
}

/// Near an edge of the shape below, a tile holds whole distances, and elsewhere what was added. Where that changes, nothing shows:
/// something round looks as it does without the edge that was cut into it.
#[test]
fn a_pull_near_an_edge_shows_no_line() {
    let ball = block([0.5, 0.5], 1.0, 0.499);
    let ground = shape(ShapeKind::HalfSpace {
        normal: [0.0, 0.0, 1.0],
        offset: 0.2,
    });
    let cut = shape(ShapeKind::Joined {
        a: ball.clone(),
        b: vec![ground],
        how: Operation::Subtract,
        seam: Seam {
            kind: SeamKind::Sharp,
            size: 0.0,
            steps: 0,
        },
    });
    let on = |high: f64, aside: f64| [aside.cos() * high.cos(), aside.sin() * high.cos(), high.sin()];
    let from_middle = |way: P3, far: f64| [way[0] * far, way[1] * far, 0.5 + way[2] * far];
    let looks = |below: &Arc<Shape>| {
        let places = [-0.3, -0.14].map(|high| [from_middle(on(high, 0.0), 0.5), on(high, 0.0)]);
        let now = with(below, &laid(below, vec![stroke("Grab", 0.16, &[], places.into_iter())]));
        let mut all = vec![];
        for aside in [-0.2, -0.1, 0.0, 0.07, 0.15] {
            for i in 0..140 {
                let way = on(-0.52 + 0.005 * f64::from(i), aside);
                let found = now.probe().hit(from_middle(way, 1.0), way.map(|x| -x), 1.0).unwrap();
                all.push(now.probe().normal(found.at, 0.002));
            }
        }
        all
    };
    let turned = |(a, b): (&P3, &P3)| (0..3).map(|k| a[k] * b[k]).sum::<f64>().min(1.0).acos().to_degrees();
    let most = looks(&ball).iter().zip(&looks(&cut)).map(turned).fold(0.0, f64::max);
    assert!(most < 1.5, "it is turned by {most:.2} degrees");
}

/// A cube that was made flat takes a stroke as a plate does that was made that flat.
#[test]
fn an_object_scaled_flat_is_sculpted_like_one_made_flat() {
    let (cube, plate) = (block([0.5, 0.5], 1.0, 0.0), block([0.5, 0.5], 0.05, 0.0));
    let flat = sized([1.0, 1.0, 0.05]);
    for name in ["Draw", "Clay", "Clay Strips", "Smooth", "Crease"] {
        let bump = |high: f64| stroke("Draw", 0.06, &[no_pen()], along(0.06, -0.1, 0.1, 0.02, high));
        let over = |high: f64| stroke(name, 0.1, &[no_pen()], along(0.1, -0.2, 0.2, 0.0, high));
        let by_size = with(&plate, &laid(&plate, vec![bump(0.05), over(0.05)]));
        let strokes = [bump(1.0), over(1.0)].map(|stroke| Stroke { world: flat, ..stroke });
        let by_scale = with_world(&cube, &laid(&cube, strokes.to_vec()), &flat);
        for y in (0..50).map(|i| 0.002 * f64::from(i)) {
            let [a, b] = [high(&by_size, 0.0, y), 0.05 * high(&by_scale, 0.0, y)];
            assert!((a - b).abs() < 8e-4, "{name} at {y}: {a} by its size, {b} by its scale");
        }
    }
}

/// None of these looks at every place there is, which would take minutes.
#[test]
fn a_brush_that_reaches_far_is_done_soon() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let through = [no_pen(), ("reach", "through".into())];
    let both = with(
        &below,
        &laid(
            &below,
            vec![stroke("Draw", 0.05, &through, along(0.05, -0.2, 0.2, 0.0, 1.0))],
        ),
    );
    let down = both.probe().hit([0.0, 0.0, -2.0], [0.0, 0.0, 1.0], 2.0).unwrap().at[2];
    assert!(
        high(&both, 0.0, 0.0) > 1.005 && down > -0.995,
        "it went up on both sides: {down}"
    );
    let far = [[0.0, 0.0, 1.0], [2.0, 2.0, 3.0]].map(|at| [at, [0.0, 0.0, 1.0]]);
    let pulled = with(
        &below,
        &laid(&below, vec![stroke("Grab", 0.1, &[no_pen()], far.into_iter())]),
    );
    assert!(high(&pulled, 0.1, 0.1) > 1.05);
    // one of a thousand times as long as wide
    let mut thin = stroke("Draw", 0.005, &[no_pen()], along(0.1, -0.1, 0.1, 0.0, 1.0));
    thin.world = sized([1000.0, 0.01, 0.01]);
    let many: usize = laid(&below, vec![thin]).sizes().map(|(_, many)| many).sum();
    assert!(many < 5_000, "{many} tiles");
}

/// What a small brush left goes up whole under a large one. In many small steps it was torn to splinters, and where it came
/// into coarser tiles it got stairs.
#[test]
fn a_large_stroke_lifts_what_is_small_without_tearing_it() {
    const RING: f64 = 0.13;
    let below = block([0.5, 0.5], 1.0, 0.0);
    let place = |by: f64, turn: f64| {
        let (sin, cos) = turn.sin_cos();
        [by * RING * cos, 0.6 * by * RING * sin]
    };
    let ring = |name: &str, radius: f64, on: Option<&Gauge>| {
        let many = (4.0 * RING / (0.2 * radius)).round() as usize;
        let one = |i: usize| {
            let [x, y] = place(1.0, i as f64 * 0.2 * radius / RING);
            [[x, y, on.map_or(1.0, |on| high(on, x, y))], [0.0, 0.0, 1.0]]
        };
        stroke(name, radius, &[], (0..=many).map(one))
    };
    let small = ring("Clay", 0.0125, None);
    let before = with(&below, &laid(&below, vec![small.clone()]));
    let large = ring("Draw", 0.09, Some(&before));
    let after = with(&below, &laid(&below, vec![small, large]));
    let mut most = 0f64;
    for by in [0.94, 1.0, 1.06] {
        let rises: Vec<f64> = (0..600)
            .map(|i| {
                let [x, y] = place(by, 1.0 + f64::from(i) / 300.0);
                high(&after, x, y) - high(&before, x, y)
            })
            .collect();
        lower(0.01, rises[300]);
        most = rises
            .windows(2)
            .fold(most, |most, two| most.max((two[1] - two[0]).abs()));
    }
    // from one place to the next, 0.4 mm on
    lower(most, 0.0001);
}

/// It was refused once, as it wanted the cells of the small ones wherever it could bring them. And it left steps of some centimeters.
#[test]
fn a_large_brush_that_swells_goes_over_what_is_small() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let round = |i: u32| {
        let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 150.0).sin_cos();
        [[0.05 * cos, 0.05 * sin, 1.0], [0.0, 0.0, 1.0]]
    };
    let small = stroke("Clay", 0.01, &[], (0..=150).map(round));
    let clay = laid(&below, vec![small]);
    let before = with(&below, &clay);
    for name in ["Inflate", "Blob"] {
        let on = |i: u32| {
            let x = 0.02 * f64::from(i) - 0.15;
            [[x, 0.05, high(&before, x, 0.05)], [0.0, 0.0, 1.0]]
        };
        let large = stroke(name, 0.27, &[], (0..16).map(on));
        let (seen, clay) = (Arc::new(Below::new(&below, &STILL)), clay.clone());
        let after = with(&below, &work(move |job| play(job, &seen, &clay, &large).unwrap()));
        let all: Vec<f64> = (0..400)
            .map(|i| high(&after, 0.00125 * f64::from(i) - 0.25, 0.048))
            .collect();
        lower(1.03, all[200]);
        let bends = all.windows(3).map(|h| (h[2] - 2.0 * h[1] + h[0]).abs());
        lower(bends.fold(0.0, f64::max), 0.0002);
    }
}

/// A cube of 1 m with one round edge, along X.
fn beveled() -> Arc<Shape> {
    let wall = Wall::plane;
    let stop = |x: f64| BevelStop {
        at: [x, 0.5, 1.0],
        size: 0.08,
    };
    let end = |x: f64| BevelEnd {
        wall: wall([x, 0.5, 1.0], [x.signum(), 0.0, 0.0]),
        corner: Corner::All,
        beside: [[0.0; 2]; 2],
        triangle: None,
    };
    let round = shape(ShapeKind::Bevel(Box::new(Bevel {
        edge: 0,
        asked: 0.08,
        held: false,
        outside: true,
        walls: [wall(stop(0.0).at, [0.0, 1.0, 0.0]), wall(stop(0.0).at, [0.0, 0.0, 1.0])],
        flat: false,
        ratio: 1.0,
        over: 0.0,
        stops: [-0.5, 0.5].map(stop).into(),
        ends: Some([-0.5, 0.5].map(end)),
    })));
    shape(ShapeKind::Joined {
        a: block([0.5, 0.5], 1.0, 0.0),
        b: vec![round],
        how: Operation::Subtract,
        seam: Seam {
            kind: SeamKind::Sharp,
            size: 0.0,
            steps: 1,
        },
    })
}

/// Away from its surface a bevel says only about how far off one is. What a stroke moved there was splinters.
#[test]
fn a_stroke_over_a_bevel_stays_smooth() {
    let below = beveled();
    // along the bevel, then across it
    let out = [0.0, 0.5f64.sqrt(), 0.5f64.sqrt()];
    let along = (0..=12).map(|i| [[-0.24 + 0.04 * f64::from(i), 0.48, 0.98], out]);
    let across = (0..=12).map(|i| [[0.0, 0.3 + 0.015 * f64::from(i), 1.03], [0.0, 0.0, 1.0]]);
    let strokes = [stroke("Draw", 0.19, &[], along), stroke("Draw", 0.15, &[], across)];
    for many in [1, 2] {
        let clay = laid(&below, strokes[..many].to_vec());
        let gauge = with(&below, &clay);
        for x in [-0.4, -0.33, -0.1, 0.0, 0.13, 0.36] {
            let rays = (0..400).map(|i| {
                let (sin, cos) = (f64::from(i) / 400.0 * std::f64::consts::FRAC_PI_2).sin_cos();
                [[x, 0.3 + sin, 0.8 + cos], [0.0, -sin, -cos]]
            });
            let (_, turns) = facing(&gauge, 1e-4, rays);
            // one cell of the tiles turns by 11 degrees on this round
            lower(turns, 14.0);
        }
    }
}

/// The numbers of a stretched shape are no distances, far from its bevels too.
#[test]
fn a_stretched_shape_with_a_bevel_is_sculpted_like_one_made_that_large() {
    let large = [1.0, 1.6, 0.7];
    let (made, world) = (block([0.5, 0.8], 0.7, 0.0), sized(large));
    let far = |gauge: &Gauge, size: P3, x: f64, turn: f64| {
        let (sin, cos) = turn.sin_cos();
        let (from, way) = ([x, -0.8 - cos, 0.7 + sin], [0.0, cos, -sin]);
        let [from, way] = [from, way].map(|p| std::array::from_fn(|k| p[k] / size[k]));
        let at = gauge.probe().hit(from, way, 4.0).unwrap().at;
        long(std::array::from_fn(|k| (at[k] - from[k]) * size[k]))
    };
    for name in ["Inflate", "Clay Strips", "Scrape"] {
        // over the edge that has no bevel
        let over = |y: f64, z: f64| stroke(name, 0.3, &[no_pen()], along(0.3, -0.2, 0.2, y, z));
        let by_size = with(&made, &laid(&made, vec![over(-0.72, 0.7)]));
        let stretched = Stroke {
            world,
            ..over(-0.45, 1.0)
        };
        let by_scale = with_world(&beveled(), &laid(&beveled(), vec![stretched]), &world);
        for x in [-0.17, 0.003, 0.11] {
            for turn in (1..40).map(|i| f64::from(i) * std::f64::consts::FRAC_PI_2 / 40.0) {
                let [a, b] = [far(&by_size, [1.0; 3], x, turn), far(&by_scale, large, x, turn)];
                assert!(
                    (a - b).abs() < 6e-3,
                    "{name}, {turn} at {x}: {a} by its size, {b} by its scale"
                );
            }
        }
    }
}

/// What is masked, between X of 0.05 and 0.35 on the top of a block.
fn mask() -> Stroke {
    let paint: Map = [("mask".into(), 1.0.into())].into_iter().collect();
    let settings = [
        no_pen(),
        ("paint", Value::Map(paint)),
        ("strength", 1.0.into()),
        ("hardness", 0.8.into()),
    ];
    let over = (0..7).flat_map(|y| along(0.1, 0.15, 0.25, 0.06 * f64::from(y) - 0.18, 1.0));
    stroke("Draw", 0.1, &settings, over)
}

/// What is masked stays as it is, whatever brush goes over it, and with the mask turned round all the rest does.
#[test]
fn what_is_masked_holds_still() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let bump = stroke("Clay", 0.15, &[no_pen()], along(0.15, -0.3, 0.3, 0.02, 1.0));
    let plain = laid(&below, vec![bump.clone(), mask()]);
    let turned = laid(&below, vec![bump.clone(), mask(), inverts()]);
    let freed = laid(&below, vec![bump, mask(), inverts(), clears()]);
    let before = with(&below, &plain);
    let changes = |clay: &Clay, over: &Stroke, x: f64| {
        let over = over.clone();
        let (clay, seen) = (clay.clone(), Arc::new(Below::new(&below, &STILL)));
        let after = with(&below, &work(move |job| play(job, &seen, &clay, &over).unwrap()));
        let far = |i: i32| {
            let [x, y] = [x + 0.0037 * f64::from(i % 7), 0.0041 * f64::from(i / 7)];
            let at = [x, y, high(&before, x, y)];
            (after.probe().value(at) - before.probe().value(at)).abs()
        };
        (-20..40).map(far).fold(0.0, f64::max)
    };
    // one for each way that brushes go
    for name in ["Draw", "Clay", "Inflate", "Grab", "Smooth", "Relax", "Boolean", "Sword"] {
        let over = stroke(name, 0.15, &[no_pen()], along(0.15, -0.15, 0.2, 0.01, 1.03));
        // finer tiles round what was there to the last digit that they keep
        lower(changes(&plain, &over, 0.17), 1e-6);
        if name == "Draw" {
            lower(0.01, changes(&plain, &over, -0.1));
            lower(changes(&turned, &over, -0.1), 1e-6);
            lower(0.01, changes(&turned, &over, 0.17));
            lower(0.01, changes(&freed, &over, 0.17));
        }
    }
}

/// A mask of a few centimeters lies between the corners that a large brush works with. There it was pulled along.
#[test]
fn a_small_mask_holds_under_a_large_brush() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let mut small = mask();
    small.points.truncate(1);
    small.points[0].at = [0.013, 0.007, 1.0];
    small.points[0].radius = 0.02;
    let before = Gauge::new(&below);
    for name in ["Grab", "Clay"] {
        let pulls = [[0.0, 0.0, 1.0], [0.0, 0.0, 1.05], [0.0, 0.0, 1.1]];
        let over = stroke(
            name,
            0.3,
            &[no_pen()],
            pulls.map(|at| [at, [0.0, 0.0, 1.0]]).into_iter(),
        );
        for turned in [false, true] {
            // the other way round, a place as small as this is all that is free
            let first = if turned {
                vec![small.clone(), inverts()]
            } else {
                vec![small.clone()]
            };
            let after = with(&below, &laid(&below, [first, vec![over.clone()]].concat()));
            let far = |x: f64, y: f64| (high(&after, x, y) - high(&before, x, y)).abs();
            let held = (0..36).map(|i| far(0.003 + 0.004 * f64::from(i % 6), -0.003 + 0.004 * f64::from(i / 6)));
            if !turned {
                lower(held.fold(0.0, f64::max), 1e-6);
            }
            let [free, whole] = [far(-0.1, 0.05), far(0.1, 0.1)];
            if turned {
                lower(free.max(whole), 1e-6)
            } else {
                lower(0.005, free.min(whole))
            }
        }
    }
}

/// A beam from X of -1 to 1 whose left half is masked, or whose right half is when the mask is turned round.
fn half_masked() -> (Arc<Shape>, Stroke) {
    let paint: Map = [("mask".into(), 1.0.into())].into_iter().collect();
    let settings = [
        no_pen(),
        ("paint", Value::Map(paint)),
        ("strength", 1.0.into()),
        ("hardness", 0.7.into()),
        ("all_sides", true.into()),
    ];
    let over = [-0.95, -0.9].map(|x| [[x, 0.0, 0.25], [0.0, 0.0, 1.0]]);
    (
        block([1.0, 0.25], 0.5, 0.04),
        stroke("Draw", 0.9, &settings, over.into_iter()),
    )
}

/// How far the surface goes from a place this way.
fn reaches(gauge: &Gauge, from: P3, way: P3) -> f64 {
    let hit = gauge
        .probe()
        .hit(std::array::from_fn(|k| from[k] + 3.0 * way[k]), way.map(|x| -x), 3.0);
    hit.map_or(f64::NAN, |hit| {
        3.0 - (0..3)
            .map(|k| (from[k] + 3.0 * way[k] - hit.at[k]).powi(2))
            .sum::<f64>()
            .sqrt()
    })
}

/// What is not masked goes, turns and grows as a whole, what is masked stays to the last bit, and what lies between bends along without a
/// hole. Going on from there takes the same part again.
#[test]
fn what_is_not_masked_goes_as_one() {
    let (below, mask) = half_masked();
    let still = Carry {
        pivot: [0.0, 0.0, 0.25],
        shift: [0.0; 3],
        turn: [0.0; 3],
        size: STILL,
        rough: true,
    };
    let after = |all: &[Carry]| {
        let all = all.iter().map(|carry| carry.stroke(&STILL));
        with(
            &below,
            &laid(&below, std::iter::once(mask.clone()).chain(all).collect()),
        )
    };
    let [out, side, up] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let holds = |gauge: &Gauge| {
        let was = Gauge::new(&below);
        for i in 0..40 {
            let p = [-1.0 + 0.0137 * f64::from(i), 0.25, 0.1 + 0.0071 * f64::from(i)];
            // but for the last digit that tiles have
            same(gauge.probe().value(p), was.probe().value(p), 3e-5);
        }
    };

    let goes = Carry {
        shift: [0.6, 0.0, 0.0],
        ..still
    };
    let gauge = after(&[Carry { rough: false, ..goes }]);
    holds(&gauge);
    same(reaches(&gauge, [0.0, 0.1, 0.25], out), 1.6, 2e-3);
    for i in 0..30 {
        let from = [-0.9 + 0.08 * f64::from(i), 0.0, 0.25];
        same(reaches(&gauge, from, side), 0.25, 2e-3);
        same(reaches(&gauge, from, up), 0.25, 2e-3);
    }
    // in two steps, and up in the second
    let more = Carry {
        shift: [0.3, 0.0, 0.5],
        ..still
    };
    let gauge = after(&[goes, more]);
    holds(&gauge);
    same(reaches(&gauge, [1.7, 0.0, 0.75], out), 0.2, 2e-3);
    same(reaches(&gauge, [1.7, 0.0, 0.75], up), 0.25, 2e-3);

    // the end points along Y now
    let turns = Carry {
        turn: [0.0, 0.0, 90.0],
        ..still
    };
    let gauge = after(&[turns]);
    holds(&gauge);
    same(reaches(&gauge, [0.0, 0.5, 0.25], side), 0.5, 2e-3);
    same(reaches(&gauge, [0.0, 0.8, 0.25], out), 0.25, 2e-3);
    assert!(gauge.probe().value([0.8, 0.0, 0.25]) > 0.1, "it is no longer there");

    let grows = Carry {
        size: Carry::sized(&STILL, [1.0, 2.0, 2.0]),
        ..still
    };
    let gauge = after(&[grows]);
    holds(&gauge);
    same(reaches(&gauge, [0.8, 0.0, 0.25], side), 0.5, 3e-3);
    same(reaches(&gauge, [0.8, 0.0, 0.25], up), 0.5, 3e-3);
}

/// A spot that is smaller than the cells of what goes stays too. While the hand moves it, about.
#[test]
fn a_small_masked_spot_stays_where_all_else_goes() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let mut small = mask();
    small.points.truncate(1);
    small.points[0].at = [0.013, 0.007, 1.0];
    small.points[0].radius = 0.03;
    for rough in [true, false] {
        let goes = Carry {
            pivot: [0.0; 3],
            shift: [0.0, 0.0, 0.1],
            turn: [0.0; 3],
            size: STILL,
            rough,
        };
        let after = with(&below, &laid(&below, vec![small.clone(), goes.stroke(&STILL)]));
        for i in 0..25 {
            let [x, y] = [0.003 + 0.005 * f64::from(i % 5), -0.003 + 0.005 * f64::from(i / 5)];
            same(high(&after, x, y), 1.0, if rough { 0.05 } else { 1e-5 });
        }
        same(high(&after, 0.2, 0.2), 1.1, 1e-3);
    }
}

/// Each move began with what the last one left, so posing bit by bit was coarser and slower each time.
#[test]
fn a_part_that_goes_round_in_many_steps_is_as_it_was() {
    let (below, mask) = half_masked();
    let turns = Carry {
        pivot: [0.0, 0.0, 0.25],
        shift: [0.0; 3],
        turn: [0.0, 0.0, 45.0],
        size: STILL,
        rough: true,
    };
    let all = std::iter::once(mask).chain((0..8).map(|i| {
        let turn = if i < 4 { 45.0 } else { -45.0 };
        let turn = [0.0, 0.0, turn];
        Carry { turn, ..turns }.stroke(&STILL)
    }));
    let gauge = with(&below, &laid(&below, all.collect()));
    for i in 0..40 {
        let p = [-1.0 + 0.05 * f64::from(i), 0.24, 0.49 - 0.01 * f64::from(i)];
        same(gauge.probe().value(p), Gauge::new(&below).probe().value(p), 1e-4);
    }
}

/// The mask goes with what it lies on: turned round, the part that was painted is the one that goes, as often as one likes.
#[test]
fn a_mask_goes_with_its_part() {
    let (below, mask) = half_masked();
    let goes = Carry {
        pivot: [0.0; 3],
        shift: [-0.7, 0.0, 0.0],
        turn: [0.0; 3],
        size: STILL,
        rough: true,
    };
    let goes = || goes.stroke(&STILL);
    let gauge = with(&below, &laid(&below, vec![mask, inverts(), goes(), goes(), goes()]));
    same(reaches(&gauge, [-2.0, 0.0, 0.25], [-1.0, 0.0, 0.0]), 1.1, 5e-3);
    same(reaches(&gauge, [0.0, 0.0, 0.25], [1.0, 0.0, 0.0]), 1.0, 1e-9);
}

/// A bend folds over itself on its inner side. There stood crumbs along the border of the mask, and pinholes in the faces that bend: places
/// were missed from which something came, and the middle of the part tore.
#[test]
fn a_bend_has_no_crumbs_and_no_holes() {
    let below = block([1.0, 0.25], 0.5, 0.04);
    let was = Gauge::new(&below);
    let paint: Map = [("mask".into(), 1.0.into())].into_iter().collect();
    let settings = [
        no_pen(),
        ("paint", Value::Map(paint)),
        ("strength", 1.0.into()),
        ("hardness", 0.35.into()),
        ("all_sides", true.into()),
    ];
    for (axis, degrees, wide, rough) in [(2, 71.0, 0.52, false), (0, 84.0, 0.43, true), (1, 61.0, 0.4, true)] {
        let on = [[-0.9, 0.0, 0.5], [0.0, 0.0, 1.0]];
        let mask = stroke("Draw", wide, &settings, [on].into_iter());
        let pivot = [wide - 0.9, 0.0, 0.0];
        let mut turn = [0.0; 3];
        turn[axis] = degrees;
        let goes = Carry {
            pivot,
            shift: [0.0; 3],
            turn,
            size: STILL,
            rough,
        };
        let is = with(&below, &laid(&below, vec![mask.clone(), goes.stroke(&STILL)]));
        let mask = mask.dabs(..).remove(0);
        let (mut was, mut probe) = (was.probe(), is.probe());
        // how far from the surface that was which comes here: what is as free as the part of the turn that leads here
        let free = |p: P3| 1.0 - ((mask.reaches(p) - 0.002) / 0.996).clamp(0.0, 1.0);
        let mut comes = |p: P3| {
            let (mut last, mut least) = (1.0, f64::INFINITY);
            for i in 0..=600 {
                let part = f64::from(i) / 600.0;
                let (sin, cos) = (degrees * part).to_radians().sin_cos();
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let far: P3 = std::array::from_fn(|k| p[k] - pivot[k]);
                let mut from = p;
                from[a] = pivot[a] + cos * far[a] + sin * far[b];
                from[b] = pivot[b] - sin * far[a] + cos * far[b];
                let over = free(from) - part;
                if over == 0.0 || (over < 0.0) != (last < 0.0) {
                    least = was.value(from).abs().min(least);
                }
                last = over;
            }
            least
        };
        let near = if rough { 0.03 } else { 0.008 };
        let mut wrong = vec![];
        // none runs along the border of tiles
        for i in 0..1600 {
            let (a, b) = (-1.3013 + 0.025 * f64::from(i % 40), -0.5017 + 0.025 * f64::from(i / 40));
            for (from, way) in [([a, b, 2.0], [0.0, 0.0, -1.0]), ([a, -2.0, b], [0.0, 1.0, 0.0])] {
                let at = |far: f64| -> P3 { std::array::from_fn(|k| from[k] + far * way[k]) };
                let steps = (0..800)
                    .map(|n| 0.005 * f64::from(n))
                    .find(|far| probe.value(at(*far)) < 0.0);
                let hit = is.probe().hit(from, way, 4.0);
                let far = hit
                    .as_ref()
                    .map(|hit| (0..3).map(|k| (hit.at[k] - from[k]) * way[k]).sum::<f64>());
                // steps can go past something thin, never the ray
                let is_same = steps.is_none_or(|steps| far.is_some_and(|far| far < steps + 1e-3));
                let is_real = hit.is_none_or(|hit| comes(hit.at) < near && probe.value(hit.at).abs() < 1e-3);
                if !is_same || !is_real {
                    wrong.push((from, far, steps));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "about axis {axis}, {} rays: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
    }
}

/// What is left of a shape after a stroke of Project onto another one.
fn projected(below: &Arc<Shape>, onto: &Arc<Shape>, at: Matrix, strokes: Vec<Stroke>) -> Gauge {
    let mut other = Onto::default();
    other.add(at, onto);
    let seen = Arc::new(Below::new(below, &STILL)).with(&other);
    let clay = work(move |job| {
        let lay = |clay, stroke: &Stroke| play(job, &seen, &clay, stroke).unwrap();
        strokes.iter().fold(Clay::on(&seen), lay)
    });
    with(below, &clay)
}

#[test]
fn project_takes_the_surface_onto_another_shape_that_is_near() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let over = |settings: &[(&str, Value)]| stroke("Project", 0.1, settings, along(0.1, -0.4, 0.4, 0.0, 1.0));
    let after = |half: f64, tall: f64, settings: &[(&str, Value)]| {
        projected(
            &below,
            &block([half, 0.6], tall, 0.0),
            Matrix::NONE,
            vec![over(settings)],
        )
    };
    let raised = after(0.2, 1.03, &[]);
    for (x, z) in [(0.0, 1.03), (0.15, 1.03), (0.35, 1.0)] {
        same(high(&raised, x, 0.0), z, 2e-4);
    }
    same(high(&raised, 0.0, 0.15), 1.0, 1e-9); // the brush did not come there
    same(high(&after(0.6, 0.97, &[]), 0.0, 0.0), 0.97, 2e-4);
    // farther away than half the radius
    same(high(&after(0.2, 1.08, &[]), 0.0, 0.0), 1.0, 1e-9);
    let further = [("distance", Value::from(1.0))];
    assert!(high(&after(0.2, 1.08, &further), 0.0, 0.0) > 1.07);
    // only one way
    same(high(&after(0.2, 1.03, &[("sides", "in".into())]), 0.0, 0.0), 1.0, 1e-9);
    same(high(&after(0.6, 0.97, &[("sides", "out".into())]), 0.0, 0.0), 1.0, 1e-9);
}

/// All of a block onto one that is rounder, larger and turned.
#[test]
fn all_of_a_shape_goes_onto_another() {
    let below = block([0.5, 0.5], 1.0, 0.0);
    let rounder = block([0.5, 0.5], 1.0, 0.1);
    let (sin, cos) = 0.1f64.sin_cos();
    let at = Matrix {
        turn: [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]].map(|row| row.map(|x| 1.05 * x)),
        at: [0.01, 0.0, -0.02],
    };
    let all = project_all(&STILL, 0.2, "both");
    let gauge = projected(&below, &rounder, at, vec![all]);
    let wanted = Gauge::new(&shape(ShapeKind::Changed {
        of: rounder,
        change: Change::Matrix([
            [1.05 * cos, 1.05 * sin, 0.0],
            [-1.05 * sin, 1.05 * cos, 0.0],
            [0.0, 0.0, 1.05],
            at.at,
        ]),
    }));
    let ways = (0..200).map(|i| {
        let (z, around) = (1.0 - (f64::from(i) + 0.5) / 100.0, 2.399963 * f64::from(i));
        let flat = (1.0 - z * z).sqrt();
        [flat * around.cos(), flat * around.sin(), z]
    });
    for way in ways {
        let from = std::array::from_fn(|k| [0.0, 0.0, 0.5][k] + 3.0 * way[k]);
        let far = |gauge: &Gauge| gauge.probe().hit(from, way.map(|x| -x), 4.0).unwrap().far;
        same(far(&gauge), far(&wanted), 3e-4);
    }
}

/// Some sizes had twice as many cells each way as others, which were too many.
#[test]
fn a_block_of_any_size_goes_onto_another() {
    for (size, more) in [(0.5, 0.04), (0.5, 0.3), (1.1, 0.07), (1.1, 0.3)] {
        let (small, large) = (
            block([size / 2.0; 2], size, 0.0),
            block([size / 2.0; 2], size + more, 0.0),
        );
        let all = project_all(&STILL, 0.1, "both");
        let gauge = projected(&small, &large, Matrix::NONE, vec![all]);
        let wanted = if more < 0.1 { size + more } else { size };
        same(high(&gauge, 0.1 * size, 0.05 * size), wanted, 3e-4);
    }
}

/// A large brush over an edge beside small strokes went through coarse and fine tiles. Where they met there were steps, and teeth
/// along the edge.
#[test]
fn an_edge_has_no_steps_where_coarse_tiles_meet_fine_ones() {
    let below = block([0.497, 0.493], 0.991, 0.0);
    let small = stroke("Clay", 0.05, &[], along(0.05, -0.1, 0.1, 0.465, 0.991));
    let circles = || {
        let turn = |i: i32| (f64::from(i) * 0.2).sin_cos();
        (0..62).map(move |i| {
            let (sin, cos) = turn(i);
            [[0.18 * cos, 0.493, 0.8 + 0.18 * sin], [0.0, 1.0, 0.0]]
        })
    };
    let strokes = [
        small,
        stroke("Draw", 0.27, &[], circles()),
        stroke("Draw", 0.27, &[], circles()),
    ];
    let gauge = with(&below, &laid(&below, strokes.to_vec()));
    let slant = 0.5f64.sqrt();
    // along the edge, seen from outside and above
    let far = |i: i32| {
        let hit = gauge
            .probe()
            .hit([0.004 * f64::from(i), 1.5, 2.0], [0.0, -slant, -slant], 4.0)
            .unwrap();
        hit.at[2]
    };
    let all: Vec<f64> = (-90..=90).map(far).collect();
    let bends = all.windows(3).map(|w| (w[0] + w[2] - 2.0 * w[1]).abs());
    lower(bends.fold(0.0, f64::max), 0.0007);
}

/// A large stroke over bevels showed half a second after the press. What takes longest is asked while the pointer hovers.
#[test]
fn a_stroke_where_the_pointer_was_begins_at_once() {
    let out = [0.0, 0.5f64.sqrt(), 0.5f64.sqrt()];
    let first = stroke("Draw", 0.15, &[], std::iter::once([[0.0, 0.48, 0.98], out]));
    let begins = |ahead: bool| {
        let (below, first) = (Arc::new(Below::new(&beveled(), &STILL)), first.clone());
        work(move |job| {
            let new = || Sculpting::new(job, &below, &Clay::on(&below), &first).unwrap();
            if ahead {
                new().look_ahead(&first).unwrap();
            }
            let began = Instant::now();
            let mut sculpting = new();
            sculpting.lay(&first, 0..1).unwrap();
            (sculpting.clay().unwrap(), began.elapsed())
        })
    };
    // other tests run beside this one, so they take turns, and the quickest of each counts
    let all: Vec<_> = (0..5).map(|_| [false, true].map(begins)).collect();
    let best = |i: usize| all.iter().map(|both| &both[i]).min_by_key(|(_, took)| *took).unwrap();
    let [(cold, long), (warm, short)] = [0, 1].map(best);
    println!("{long:?}, and {short:?} where the pointer was");
    assert!(cold == warm, "another shape");
    assert!(5 * *short < 4 * *long, "{short:?} of {long:?}");
}

/// Measured distances were taken for the place of the surface itself. They are off by a part of a cell, so on a stretched shape
/// whole tiles of the plain wall below a bevel lay deeper, with sharp sides.
#[test]
fn a_stroke_over_a_stretched_bevel_leaves_no_dent_beside_it() {
    let large = [[1.0, 0.0, 0.0], [0.0, 1.6, 0.0], [0.0, 0.0, 0.7], [0.0; 3]];
    let below = shape(ShapeKind::Changed {
        of: beveled(),
        change: Change::Matrix(large),
    });
    for name in ["Draw", "Gather"] {
        let over = stroke(name, 0.4, &[no_pen()], along(0.4, -0.1, 0.07, 0.76, 0.69));
        let gauge = with(&below, &laid(&below, vec![over]));
        for x in [-0.35, -0.2, 0.0, 0.317] {
            let far = |i: i32| gauge.probe().hit([x, 2.0, 0.005 * f64::from(i)], [0.0, -1.0, 0.0], 4.0);
            let far: Vec<f64> = (80..125).map(|i| far(i).unwrap().far).collect();
            for (i, w) in far.windows(4).enumerate() {
                let step = w[2] - w[1] - 0.5 * (w[1] - w[0] + w[3] - w[2]);
                assert!(step.abs() < 6e-4, "{name}: {step} at {x}, row {i}");
            }
        }
    }
}
