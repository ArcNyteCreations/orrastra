// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes on made-up shapes, held to what each place gets when it is worked out by itself.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use orrastra_geometry::Coat;
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_paint::{CHANNELS, Gathered, Ground, Laid, Look};
use orrastra_scene::{V3, Value};
use orrastra_store::Budget;
use orrastra_strokes::{Brush, Point, Stroke};

/// A box around the middle.
#[derive(Clone, Copy)]
struct Box3(V3);

impl Ground for Box3 {
    fn bounds(&self) -> [V3; 2] {
        [self.0.map(|x| -x), self.0]
    }

    fn look(&self) -> Box<dyn Look + '_> {
        Box::new(*self)
    }
}

impl Look for Box3 {
    fn is_near(&mut self, at: V3, far: f64) -> bool {
        let over = [0, 1, 2].map(|k| at[k].abs() - self.0[k]);
        let out = over.map(|x| x.max(0.0)).iter().map(|x| x * x).sum::<f64>().sqrt();
        let d = out + over.into_iter().fold(f64::NEG_INFINITY, f64::max).min(0.0);
        d.abs() <= far
    }
    fn out(&mut self, at: V3) -> V3 {
        let over = [0, 1, 2].map(|k| at[k].abs() - self.0[k]);
        let k = (0..3).max_by(|a, b| over[*a].total_cmp(&over[*b])).unwrap();
        let mut out = [0.0; 3];
        out[k] = at[k].signum();
        out
    }
}

fn stroke(settings: &[(&str, &str)], radius: f64, points: &[V3], out: V3) -> Stroke {
    let mut brush = Brush::default();
    brush.set("strength", 1.0.into()).unwrap();
    brush.set("pressure_strength", false.into()).unwrap();
    for (id, value) in settings {
        brush.set(id, Value::read(value).unwrap()).unwrap();
    }
    let mut stroke = Stroke::new(brush);
    stroke.points = points
        .iter()
        .map(|at| Point {
            at: *at,
            out,
            radius,
            apart: 0.25 * radius,
            pressure: 1.0,
            tilt: [0.0; 2],
            turn: 0.0,
            time: 0.0,
        })
        .collect();
    stroke
}

fn line(from: V3, to: V3, many: usize) -> Vec<V3> {
    let at = |i: usize| i as f64 / (many - 1).max(1) as f64;
    (0..many)
        .map(|i| [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * at(i)))
        .collect()
}

fn laid(all: &[Stroke]) -> Vec<Arc<Laid>> {
    all.iter().map(|s| Arc::new(Laid::new(s, 1.0).unwrap())).collect()
}

fn with_job<T: Send + 'static>(work: impl FnOnce(&Arc<Job>) -> anyhow::Result<T> + Send + 'static) -> T {
    let jobs = Jobs::new(4, &Budget::new(1 << 32));
    let (send, came) = std::sync::mpsc::channel();
    let _job = jobs.start("", "paint", Urgency::Hand, work, move |made| send.send(made).unwrap());
    came.recv().unwrap().unwrap()
}

/// Two tests that take all threads, one of which measures, go one after the other.
static ALONE: Mutex<()> = Mutex::new(());

const UP: V3 = [0.0, 0.0, 1.0];

/// Numbers by chance, the same each time, from -1 to 1.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / (1 << 23) as f64 - 1.0
    }
}

const RED: &str = r#"{"albedo": [0.8, 0.1, 0.1], "roughness": 0.3}"#;
const BLUE: &str = r#"{"albedo": [0.1, 0.2, 0.9], "height": 0.002}"#;

/// What a place gets when each stroke is worked out there by itself: each stroke a coat of its own, one over the other.
fn by_hand(strokes: &[Stroke], at: V3, out: V3) -> Vec<[f32; 4]> {
    let mut all = vec![([0f64; 3], 0f64); CHANNELS.len()];
    for stroke in strokes {
        let (mut most, mut strong, mut left) = (0f64, 0f64, 1f64);
        for dab in stroke.dabs(..) {
            if dab.out()[0] * out[0] + dab.out()[1] * out[1] + dab.out()[2] * out[2] < 0.0 {
                continue;
            }
            let much = dab.reaches(at);
            most = most.max(much);
            strong = strong.max(much * dab.strength);
            left *= (1.0 - dab.flow).powf(much * dab.share);
        }
        if most <= 0.0 {
            continue;
        }
        let covers = strong * (1.0 - left.powf(1.0 / most));
        let paint = stroke.brush.get("paint");
        for (c, (name, _)) in CHANNELS.iter().enumerate() {
            let Some(value) = paint.map().and_then(|p| p.get(name)) else {
                continue;
            };
            let new = value.numbers().unwrap_or_else(|| [value.number().unwrap(), 0.0, 0.0]);
            for k in 0..3 {
                all[c].0[k] += (new[k] - all[c].0[k]) * covers;
            }
            all[c].1 += (1.0 - all[c].1) * covers;
        }
    }
    let whole = all.into_iter().map(|([x, y, z], a)| [x, y, z, a].map(|x| x as f32));
    whole.collect()
}

/// Each channel's numbers, and how much of it there is.
fn at(coat: &Coat, at: V3, out: V3) -> Vec<([f32; 3], f32)> {
    let [at, out] = [at, out].map(|v| v.map(|x| x as f32));
    let one = |c| {
        let [x, y, z, much] = coat.at(c as u32, at, out);
        ([x, y, z], much)
    };
    (0..CHANNELS.len()).map(one).collect()
}

/// Times what lies there, so that faint paint counts faintly.
fn laid_there(coat: &Coat, place: V3, out: V3) -> Vec<[f32; 4]> {
    at(coat, place, out)
        .into_iter()
        .map(|([x, y, z], a)| [x * a, y * a, z * a, a])
        .collect()
}

fn far(a: &[[f32; 4]], b: &[[f32; 4]]) -> f32 {
    let all = a.as_flattened().iter().zip(b.as_flattened());
    all.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// Large and small brushes, colors, heights and faint ones over each other: wherever it is asked it is what the strokes say, and laying them
/// one after the other gives the same as all at once. So does taking some away, and putting one in between.
#[test]
fn a_coat_is_what_its_strokes_say() {
    let mut dice = Dice(7);
    let strokes: Vec<Stroke> = (0..60)
        .map(|i| {
            let from = [dice.roll() * 0.3, dice.roll() * 0.3, 0.2];
            let to = [from[0] + 0.1 * dice.roll(), from[1] + 0.1 * dice.roll(), 0.2];
            let radius = if i % 7 == 0 {
                0.01
            } else {
                0.03 + 0.07 * dice.roll().abs()
            };
            let many = 2 + (distance(from, to) / (0.25 * radius)) as usize;
            let flow = ["1", "0.3", "0.7"][i % 3];
            let paint = if i % 2 == 0 { RED } else { BLUE };
            stroke(
                &[("paint", paint), ("flow", flow), ("strength", "0.8")],
                radius,
                &line(from, to, many),
                UP,
            )
        })
        .collect();
    let all = laid(&strokes);
    let (coat, later) = with_job(move |job| {
        let ground = Arc::new(Box3([0.5, 0.4, 0.2]));
        let coat = Gathered::new(job, &ground, &all)?;
        let later = Gathered::new(job, &ground, &all[..20])?;
        let later = later.with(job, &ground, &all[..21], None)?;
        let without: Vec<_> = (0..60)
            .filter(|i| ![3, 14, 59].contains(i))
            .map(|i| all[i].clone())
            .collect();
        let without = later
            .with(job, &ground, &all, None)?
            .with(job, &ground, &without, None)?;
        Ok((coat.coat(), without.with(job, &ground, &all, None)?.coat()))
    });
    let (mut sum, mut worst, mut painted) = (0.0, 0f32, 0);
    for _ in 0..3000 {
        let at = [dice.roll() * 0.5, dice.roll() * 0.4, 0.2];
        let (is, wants) = (laid_there(&coat, at, UP), by_hand(&strokes, at, UP));
        let off = far(&is, &wants);
        (sum, worst) = (sum + off, worst.max(off));
        painted += usize::from(wants.iter().any(|w| w[3] > 0.5));
        assert_eq!(is, laid_there(&later, at, UP), "{at:?}");
    }
    println!("{painted} painted, {} on average, {worst} at most", sum / 3000.0);
    assert!(
        painted > 400 && sum / 3000.0 < 0.001 && worst < 0.03,
        "{} {worst}",
        sum / 3000.0
    );
}

fn distance(a: V3, b: V3) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// Paint stays on the side it was laid on, even where a wall is thinner than a tile's cell. Around an edge it goes on.
#[test]
fn paint_stays_on_its_side() {
    let top = stroke(
        &[("paint", RED), ("hardness", "0.5")],
        0.1,
        &[[0.0, 0.0, 0.0001], [0.45, 0.0, 0.0001]],
        UP,
    );
    let all = laid(&[top]);
    let coat = with_job(move |job| Ok(Gathered::new(job, &Arc::new(Box3([0.5, 0.5, 0.0001])), &all)?.coat()));
    let there = |place, out| at(&coat, place, out)[0].1;
    assert!(there([0.02, 0.0, 0.0001], UP) > 0.9);
    assert_eq!(there([0.02, 0.0, -0.0001], [0.0, 0.0, -1.0]), 0.0);
    assert!(there([0.5, 0.0, 0.0], [1.0, 0.0, 0.0]) > 0.1);
}

/// An eraser takes what is there and leaves no paint of its own; one for a single channel leaves the others.
#[test]
fn an_eraser_takes_paint_away() {
    let spot = [[0.0, 0.0, 0.2]];
    let paint = stroke(&[("paint", RED), ("hardness", "0.5")], 0.1, &spot, UP);
    let erase = stroke(
        &[
            ("does", "\"erase\""),
            ("hardness", "0.5"),
            ("paint", r#"{"roughness": 0}"#),
        ],
        0.1,
        &spot,
        UP,
    );
    let all = stroke(&[("does", "\"erase\""), ("hardness", "0.5")], 0.1, &spot, UP);
    let coat = |strokes: &[Stroke]| {
        let all = laid(strokes);
        with_job(move |job| Gathered::new(job, &Arc::new(Box3([0.5, 0.4, 0.2])), &all))
    };
    let on_top = |strokes: &[Stroke]| at(&coat(strokes).coat(), [0.0, 0.0, 0.2], UP);
    let all_there = on_top(&[paint.clone(), erase]);
    let (albedo, roughness) = (all_there[0], all_there[1]);
    assert!(albedo.1 > 0.98 && roughness.1 < 0.02, "{albedo:?} {roughness:?}");
    assert!(on_top(&[paint, all.clone()])[0].1 < 0.02);
    assert_eq!(coat(&[all]).tiles(), 0);
}

/// 300 strokes over the same spot: one more costs as much as the first did (docs/STAGE4.md, test 6), and taking it away far less than all.
#[test]
fn a_stroke_over_hundreds_comes_and_goes_quickly() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut dice = Dice(3);
    let mut strokes = |many: usize, radius: f64, far: f64| {
        let one = |_| {
            let from = [dice.roll() * far, dice.roll() * far, 0.5];
            stroke(
                &[("paint", RED)],
                radius,
                &line(from, [from[0] + 2.0 * radius, from[1], 0.5], 9),
                UP,
            )
        };
        laid(&(0..many).map(one).collect::<Vec<_>>())
    };
    let mut all = strokes(500, 0.02, 0.9);
    all.extend(strokes(301, 0.05, 0.01));
    with_job(move |job| {
        let ground = Arc::new(Box3([1.0, 1.0, 0.5]));
        let coat = Gathered::new(job, &ground, &all[..800])?;
        let time = |from: &Gathered, to: &[Arc<Laid>], most: u128| {
            let began = Instant::now();
            let made = from.with(job, &ground, to, None)?;
            let took = began.elapsed().as_millis();
            println!("{took} ms, {} tiles", made.tiles());
            assert!(
                took < if cfg!(debug_assertions) { 10 * most } else { most },
                "{took} ms"
            );
            anyhow::Ok(made)
        };
        let more = time(&coat, &all, 25)?;
        // what lay over it has to be laid again, all 300 strokes
        time(&more, &all[..800], 2000)?;
        Ok(())
    });
}

/// A stroke that is being drawn over others leaves the same as all of it at once, with each picture laying only what came to it.
#[test]
fn a_stroke_grows_to_what_it_is_at_once() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let under: Vec<Stroke> = (0..20)
        .map(|i| {
            let y = -0.3 + 0.03 * f64::from(i);
            stroke(&[("paint", RED)], 0.05, &line([-0.3, y, 0.5], [0.3, y, 0.5], 20), UP)
        })
        .collect();
    let whole = |many: usize| {
        // mirrored, soft, and the last point changes as the hand goes on
        let brush = [("paint", RED), ("hardness", "0.2"), ("pressure_strength", "true")];
        let mut stroke = stroke(&brush, 0.04, &line([-0.4, 0.1, 0.5], [0.4, -0.2, 0.5], 60), UP);
        stroke.symmetry.mirror = [true, false, false];
        stroke.points.truncate(many);
        stroke.points.last_mut().unwrap().pressure = 0.5;
        stroke
    };
    let under = laid(&under);
    let (grown, once) = with_job(move |job| {
        let ground = Arc::new(Box3([1.0, 1.0, 0.5]));
        let before = Gathered::new(job, &ground, &under)?;
        let with = |many: usize| [under.clone(), laid(&[whole(many)])].concat();
        let mut last = before.with(job, &ground, &with(1), None)?;
        let (mut grown, mut once) = (vec![], vec![]);
        // also a step back
        for many in [5, 6, 30, 31, 29, 60] {
            let strokes = with(many);
            last = before.grown(job, &ground, &strokes, &last)?;
            let all = Gathered::new(job, &ground, &strokes)?;
            assert_eq!(last.tiles(), all.tiles(), "after {many} points");
            grown.push(last.coat());
            once.push(all.coat());
        }
        Ok((grown, once))
    });
    let mut dice = Dice(5);
    for _ in 0..3000 {
        let at = [dice.roll() * 0.5, dice.roll() * 0.4, 0.5];
        for (i, (grown, once)) in grown.iter().zip(&once).enumerate() {
            assert_eq!(
                laid_there(grown, at, UP),
                laid_there(once, at, UP),
                "{at:?} in state {i}"
            );
        }
    }
}

/// Strokes that are soft and lie beside what changed stay as they are: once they came on top of themselves at each step of a drag.
#[test]
fn a_change_beside_the_shape_adds_no_paint() {
    let soft = stroke(
        &[("paint", RED), ("flow", "0.3")],
        0.1,
        &line([-0.3, 0.0, 0.2], [0.3, 0.0, 0.2], 9),
        UP,
    );
    let all = laid(&[soft]);
    let [was, is] = with_job(move |job| {
        let ground = Arc::new(Box3([0.5, 0.4, 0.2]));
        let coat = Gathered::new(job, &ground, &all)?;
        let beside = Some([[0.8, -0.1, 0.0], [0.9, 0.1, 0.3]]);
        let later = coat
            .with(job, &ground, &all, beside)?
            .with(job, &ground, &all, beside)?;
        Ok([coat.coat(), later.coat()])
    });
    for y in [0.0, 0.05, 0.08] {
        let place = [0.1, y, 0.2];
        assert_eq!(laid_there(&was, place, UP), laid_there(&is, place, UP), "{y}");
    }
}

/// A thin hard line of 1 m would take 9 GB as fine as it wants to be. One that wants too much gets a softer rim. With less paint all is fine again.
#[test]
fn a_thin_line_gets_cells_that_fit_in_the_memory() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let hard = |radius: f64, to: f64| {
        let many = (2.0 * (to + 0.9) / radius) as usize;
        let places = line([-0.9, 0.0, 0.5], [to, 0.0, 0.5], many);
        laid(&[stroke(&[("paint", RED), ("hardness", "1")], radius, &places, UP)]).remove(0)
    };
    let (long, short) = (hard(0.001, -0.58), hard(0.001, -0.898));
    let [line, alone, first] = with_job(move |job| {
        let ground = Arc::new(Box3([1.0, 1.0, 0.5]));
        let first = Gathered::new(job, &ground, std::slice::from_ref(&short))?;
        let both = first.with(job, &ground, &[short.clone(), long], None)?;
        let alone = both.with(job, &ground, &[short], None)?;
        Ok([both, alone, first])
    });
    println!("{} tiles, {} of the short one", line.tiles(), first.tiles());
    assert!(line.tiles() <= 1 << 17 && first.tiles() > 500);
    assert_eq!(alone.tiles(), first.tiles());
    let coat = line.coat();
    for (y, much) in [(0.0, 1.0), (0.0005, 1.0), (0.0011, 0.0)] {
        let there = at(&coat, [-0.7, y, 0.5], UP)[0].1;
        assert!((there - much).abs() < 0.05, "{there} at {y}");
    }
}
