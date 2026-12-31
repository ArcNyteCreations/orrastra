// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up hands lead brushes over made-up surfaces.

use orrastra_scene::{Map, STILL, V3, Value};
use orrastra_strokes::{Brush, CURVES, Dab, Eye, Laying, Sample, Stroke, Surface, Symmetry, Touch, brush_settings};

/// A millimeter a pixel.
const PIXEL: f64 = 0.001;

/// The ground, seen from above.
fn ground(at: [f64; 2]) -> Option<Touch> {
    Some(Touch {
        at: [at[0] * PIXEL, -at[1] * PIXEL, 0.0],
        out: [0.0, 0.0, 1.0],
        pixel: PIXEL,
    })
}

/// A ball of 0.3 m over a floor, seen from above.
fn ball(at: [f64; 2]) -> Option<Touch> {
    let [x, y] = [at[0] * PIXEL, -at[1] * PIXEL];
    let up = 0.09 - x * x - y * y;
    if up <= 0.0 {
        return ground(at).filter(|_| x < 0.35);
    }
    let z = up.sqrt();
    Some(Touch {
        at: [x, y, z],
        out: [x / 0.3, y / 0.3, z / 0.3],
        pixel: PIXEL,
    })
}

fn brush(settings: &[(&str, Value)]) -> Brush {
    let mut brush = Brush::default();
    for (id, value) in settings {
        brush.set(id, value.clone()).unwrap();
    }
    brush
}

/// Numbers by chance, the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / (1 << 24) as f64
    }
    fn of<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[(self.roll() * all.len() as f64) as usize]
    }
}

fn mouse(at: [f64; 2], time: f64) -> Sample {
    Sample {
        at,
        pressure: 1.0,
        tilt: [0.0; 2],
        turn: 0.0,
        time,
    }
}

/// A pen that wanders about, at times rests, and leaves the surface now and then.
fn scribble(dice: &mut Dice) -> Vec<Sample> {
    let (mut at, mut goes, mut time) = ([-200.0, 100.0], [0.0, 0.0], 5.0);
    let mut tilt = [20.0, -10.0];
    (0..150)
        .map(|_| {
            time += 0.004 + if dice.roll() < 0.05 { 0.2 } else { 0.0 };
            for i in 0..2 {
                goes[i] = 0.9 * goes[i] + 8.0 * (dice.roll() - 0.5) - 0.01 * at[i];
                at[i] += goes[i];
                tilt[i] += dice.roll() - 0.5;
            }
            Sample {
                at,
                pressure: dice.roll(),
                tilt,
                turn: 360.0 * dice.roll(),
                time,
            }
        })
        .collect()
}

/// A brush with everything set by chance.
fn any_brush(dice: &mut Dice) -> Brush {
    let mut brush = Brush::default();
    for setting in brush_settings() {
        let value = match &setting.kind {
            orrastra_scene::Kind::Switch => Value::Bool(dice.roll() < 0.5),
            orrastra_scene::Kind::Choice(all) => {
                let all: Vec<&str> = all.iter().map(|c| &**c).collect();
                dice.of(&all).into()
            }
            orrastra_scene::Kind::Number(range) => {
                let [from, to] = range.usual.unwrap_or([range.min, range.max]);
                let x = from + (to - from) * dice.roll();
                if range.whole { Value::Int(x as i64) } else { x.into() }
            }
            _ => continue,
        };
        brush.set(&setting.id, value).unwrap();
    }
    brush.set("radius", (0.005 + 0.05 * dice.roll()).into()).unwrap();
    brush.set("pixels", (5.0 + 50.0 * dice.roll()).into()).unwrap();
    brush.set("spacing", (0.05 + dice.roll()).into()).unwrap();
    brush.set("string", (30.0 * dice.roll()).into()).unwrap();
    brush
}

/// Draws with so many pictures a second, and lays each dab as soon as it is sure.
fn draw(stroke: &Stroke, hand: &[Sample], pictures: f64, mut on: impl Surface) -> (Stroke, Vec<Dab>) {
    let mut laying = Laying::new(stroke.clone());
    let (mut laid, mut dabs) = (0, vec![]);
    let (mut next, start) = (0, hand[0].time);
    for picture in 1.. {
        let now = start + f64::from(picture) / pictures;
        let before = laying.stroke().points.clone();
        let mut same = before.len();
        while let Some(sample) = hand.get(next).filter(|s| s.time <= now) {
            same = same.min(laying.hand(*sample, &mut on));
            next += 1;
        }
        same = same.min(laying.until(now.min(hand[hand.len() - 1].time), &mut on));
        assert_eq!(before[..same], laying.stroke().points[..same], "it said these stay");
        assert!(laying.ready() >= laid, "what is laid can't be taken back");
        let ready = laying.ready();
        dabs.extend(laying.stroke().dabs(laid..ready));
        laid = ready;
        if next == hand.len() {
            break;
        }
    }
    let stroke = laying.let_go(&mut on);
    dabs.extend(stroke.dabs(laid..));
    (stroke, dabs)
}

fn drawn(settings: &[(&str, Value)], hand: &[Sample], on: impl Surface) -> Stroke {
    draw(&Stroke::new(brush(settings)), hand, 60.0, on).0
}

/// A straight way of so many pixels to the right, begun at 0.
fn straight(pixels: f64) -> Vec<Sample> {
    (0..=20)
        .map(|i| mouse([pixels * f64::from(i) / 20.0, 0.0], f64::from(i) * 0.004))
        .collect()
}

#[test]
fn how_quick_pictures_are_makes_no_difference_and_a_file_gives_back_the_same() {
    let mut dice = Dice(7);
    for case in 0..60 {
        let mut start = Stroke::new(any_brush(&mut dice));
        start.seed = case;
        start.symmetry = Symmetry {
            mirror: [dice.roll() < 0.3, dice.roll() < 0.3, false],
            around: (2, (dice.roll() * 5.0) as u32),
            origin: [0.1, 0.0, 0.0],
        };
        start.eye.at = (dice.roll() < 0.5).then_some([0.0, 0.0, 3e6]);
        let lean = dice.roll();
        start.eye.toward = [lean.sin(), 0.0, lean.cos()];
        start.eye.right = [lean.cos(), 0.0, -lean.sin()];
        start.more.set("face", "kept as it is".into());
        let unknown = || Value::Map([("later".into(), 5.into())].into_iter().collect());
        start.more.set("eye", unknown());
        start.more.set("symmetry", unknown());
        let hand = scribble(&mut dice);
        let (slow, dabs) = draw(&start, &hand, 30.0, ball);
        for pictures in [240.0, 0.5] {
            let again = draw(&start, &hand, pictures, ball);
            assert!(
                again == (slow.clone(), dabs.clone()),
                "case {case}: {pictures} pictures a second"
            );
        }
        // what a person sees while drawing is what the finished stroke gives
        assert!(slow.dabs(..) == dabs, "case {case}");
        let text = Value::Map(slow.write()).write();
        let back = Stroke::read(Value::read(&text).unwrap().map().unwrap()).unwrap();
        assert!(back.dabs(..) == dabs && back.points == slow.points, "case {case}");
        assert_eq!(back.write(), slow.write());
        assert!(
            ["eye", "symmetry"]
                .iter()
                .all(|n| back.write().map(n).unwrap().get("later").is_some())
        );
        for dab in &dabs {
            let numbers = dab.at.into_iter().chain(dab.frame.into_iter().flatten());
            assert!(numbers.chain([dab.radius, dab.share]).all(f64::is_finite));
            assert!(dab.radius > 0.0 && (0.0..=1.0).contains(&dab.strength) && dab.share > 0.0);
            assert!((dab.reaches(dab.at) - 1.0).abs() < 1e-9 && (0.0..=1.0).contains(&dab.flow));
        }
    }
}

#[test]
fn a_fast_stroke_is_smooth_and_without_gaps() {
    // twice round a circle of 300 pixels, seen only 12 times each round
    let hand: Vec<Sample> = (0..=24)
        .map(|i| {
            let turn = std::f64::consts::TAU * f64::from(i) / 12.0;
            mouse([300.0 * turn.cos(), 300.0 * turn.sin()], f64::from(i) * 0.008)
        })
        .collect();
    let stroke = drawn(&[("radius", 0.02.into())], &hand, ground);
    for pair in stroke.points.windows(2) {
        let [a, b] = [pair[0].at, pair[1].at];
        let far = (b[0] - a[0]).hypot(b[1] - a[1]);
        assert!((far - 0.004).abs() < 0.0001, "{far}");
    }
    let off = stroke.points.iter().map(|p| (p.at[0].hypot(p.at[1]) - 0.3).abs());
    // straight lines between these places would be 10 mm off. At the ends one side of the curve isn't known
    let whole = stroke.points.len();
    let inner = off.skip(whole / 20).take(whole * 9 / 10).fold(0.0, f64::max);
    assert!(inner < 0.002, "{inner}");
}

#[test]
fn copies_are_mirrors_to_the_last_digit() {
    let mut dice = Dice(3);
    for _ in 0..40 {
        let mut start = Stroke::new(any_brush(&mut dice));
        start.symmetry = Symmetry {
            mirror: [true, false, true],
            around: (0, 0),
            origin: [0.123_456_7, 0.0, dice.roll()],
        };
        start.world = [[2.0, 0.1, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, -1.0]];
        let (stroke, dabs) = draw(&start, &scribble(&mut dice), 60.0, ball);
        assert_eq!(dabs.len() % 4, 0);
        // a place as far from the plane as the numbers of a shape go
        let [ox, _, oz] = stroke
            .symmetry
            .origin
            .map(|x| (x * f64::from(1 << 30)).round() / f64::from(1 << 30));
        for all in dabs.chunks(4) {
            let [x, y, z] = all[0].at;
            let near = [x + 0.0078125, y - 0.00390625, z];
            for (copy, [fx, fz]) in [[0, 0], [1, 0], [0, 1], [1, 1]].into_iter().enumerate() {
                let to = |p: V3| {
                    let over = |x: f64, o: f64, flips| if flips == 1 { o - (x - o) } else { x };
                    [over(p[0], ox, fx), p[1], over(p[2], oz, fz)]
                };
                assert_eq!(all[copy].at, to(all[0].at));
                assert_eq!(all[copy].reaches(to(near)).to_bits(), all[0].reaches(near).to_bits());
                assert_eq!((all[copy].radius, all[copy].strength), (all[0].radius, all[0].strength));
            }
        }
    }
    // six times round and mirrored are twelve, but two mirrors are half a turn, which is there already
    let many = |mirror, count| {
        let mut stroke = drawn(&[], &[mouse([100.0, 30.0], 0.0)], ground);
        stroke.symmetry = Symmetry {
            mirror,
            around: (2, count),
            origin: [0.0; 3],
        };
        stroke.dabs(..).len()
    };
    assert_eq!((many([true, false, false], 6), many([true, true, false], 2)), (12, 4));
}

#[test]
fn a_brush_changed_later_changes_no_old_stroke() {
    let mut own = brush(&[("radius", 0.03.into()), ("smears", 0.7.into())]);
    let (stroke, dabs) = draw(&Stroke::new(own.clone()), &straight(300.0), 60.0, ground);
    let saved = stroke.write();
    own.set("radius", 0.2.into()).unwrap();
    assert!(stroke.dabs(..) == dabs);
    let brush = saved.map("brush").unwrap();
    // in full, also what the person never touched, and what only others know
    assert!(brush_settings().iter().all(|s| brush.get(&s.id).is_some()));
    assert!(CURVES.iter().all(|(curve, _)| brush.get(curve).is_some()));
    assert_eq!(brush.get("smears"), Some(&0.7.into()));
}

#[test]
fn spacing_does_not_change_how_much_a_stroke_does() {
    let falloffs = ["smooth", "sphere", "root", "sharp", "linear", "constant", "curve"];
    for (falloff, spacing) in falloffs.into_iter().flat_map(|f| [0.05, 0.1, 0.25].map(|s| (f, s))) {
        for (hardness, width, angle) in [(0.0, 1.0, 0.0), (0.4, 1.0, 0.0), (0.0, 0.5, 90.0), (0.2, 0.6, 30.0)] {
            let stroke = drawn(
                &[
                    ("falloff", falloff.into()),
                    ("spacing", spacing.into()),
                    ("hardness", hardness.into()),
                    ("flatness", width.into()),
                    ("angle", angle.into()),
                ],
                &straight(400.0),
                ground,
            );
            let dabs = stroke.dabs(..);
            for x in [0.2, 0.2031, 0.2077] {
                let whole: f64 = dabs.iter().map(|d| d.share * d.reaches([x, 0.0, 0.0])).sum();
                // a sharp peak or a hard rim is met by a dab or it isn't
                assert!(
                    (whole - 1.0).abs() < 0.03 + spacing / 1.5,
                    "{falloff} {spacing} {hardness} {width}: {whole}"
                );
            }
        }
    }
}

#[test]
fn a_brush_small_on_the_screen_does_as_much() {
    for (pixels, spacing) in [10.0, 2.0, 1.0].into_iter().flat_map(|p| [0.2, 0.02].map(|s| (p, s))) {
        let settings = [("radius", (pixels * PIXEL).into()), ("spacing", spacing.into())];
        let dabs = drawn(&settings, &straight(60.0), ground).dabs(..);
        let whole: f64 = dabs.iter().map(|d| d.share * d.reaches([0.03, 0.0, 0.0])).sum();
        assert!((whole - 1.0).abs() < 0.03, "{pixels} {spacing}: {whole}");
    }
}

#[test]
fn a_brush_is_round_in_the_world_on_a_stretched_object() {
    let mut start = Stroke::new(brush(&[("radius", 0.1.into())]));
    start.world = [[4.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.5]];
    let on = |at: [f64; 2]| {
        ground(at).map(|s| Touch {
            at: [s.at[0] / 4.0, s.at[1], 0.0],
            ..s
        })
    };
    let (stroke, dabs) = draw(&start, &straight(400.0), 60.0, on);
    let dab = &dabs[3];
    let at = |x: f64, y: f64| dab.reaches([dab.at[0] + x / 4.0, dab.at[1] + y, 0.0]);
    assert!((at(0.05, 0.0) - 0.5).abs() < 1e-6 && (at(0.0, 0.05) - 0.5).abs() < 1e-6);
    assert!((at(0.03, 0.04) - 0.5).abs() < 1e-6);
    let step = 4.0 * (stroke.points[4].at[0] - stroke.points[3].at[0]);
    assert!((step - 0.02).abs() < 0.0002, "{step}");
    assert_eq!(dab.out(), [0.0, 0.0, 2.0]);
}

#[test]
fn tips_have_the_shape_that_was_set() {
    let one = |settings: &[(&str, Value)]| {
        let settings = [settings, &[("radius", 1.0.into()), ("falloff", "constant".into())]].concat();
        drawn(&settings, &[mouse([0.0, 0.0], 0.0)], ground).dabs(..).remove(0)
    };
    let in_it = |dab: &Dab, x: f64, y: f64| dab.reaches([x, y, 0.0]) > 0.0;
    let square = one(&[("roundness", 0.0.into())]);
    assert!(in_it(&square, 0.99, 0.99) && !in_it(&square, 1.01, 0.0));
    // a corner with a round of 0.5: its middle lies at 0.5, 0.5
    let rounded = one(&[("roundness", 0.5.into())]);
    let corner = 0.5 + 0.5 / 2_f64.sqrt();
    assert!(in_it(&rounded, corner - 0.001, corner - 0.001) && !in_it(&rounded, corner + 0.001, corner + 0.001));
    assert!(in_it(&rounded, 0.999, 0.45));
    let chisel = one(&[("flatness", 0.2.into()), ("angle", 90.0.into())]);
    assert!(in_it(&chisel, 0.0, 0.9) && in_it(&chisel, 0.19, 0.0) && !in_it(&chisel, 0.21, 0.0));
    // a dash too short for a whole dab
    let short = [("dash", 4.into()), ("dash_share", 0.1.into())];
    let dabs = drawn(&short, &straight(400.0), ground).dabs(..);
    assert!(dabs.len() > 5 && dabs.iter().all(|d| d.point % 4 == 0));
    let deep = |reach: &str| one(&[("reach", reach.into())]).reaches([0.5, 0.0, -3.0]);
    assert_eq!((deep("ball"), deep("through")), (0.0, 1.0));
    let front = one(&[("front_only", true.into()), ("front_angle", 60.0.into())]);
    let leans = |degrees: f64| front.faces([degrees.to_radians().sin(), 0.0, degrees.to_radians().cos()]);
    assert!((leans(55.0) - 0.5).abs() < 1e-9 && leans(40.0) == 1.0 && leans(61.0) == 0.0);
}

#[test]
fn a_tip_goes_with_the_stroke_or_the_pen() {
    // up on the screen, which is Y on the ground
    let up: Vec<Sample> = (0..10)
        .map(|i| Sample {
            tilt: [40.0, 0.0],
            turn: 30.0,
            ..mouse([0.0, -20.0 * f64::from(i)], f64::from(i) * 0.01)
        })
        .collect();
    let along = |turns: &str| drawn(&[("turns", turns.into())], &up, ground).dabs(..)[0].frame[0];
    let near = |a: V3, b: V3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(near(along("stroke"), [0.0, 1.0, 0.0]), "{:?}", along("stroke"));
    assert!(near(along("view"), [1.0, 0.0, 0.0]) && near(along("tilt"), [1.0, 0.0, 0.0]));
    assert!(near(along("pen"), [0.866, 0.5, 0.0]));
}

#[test]
fn a_steady_stroke_leaves_out_what_shakes() {
    let hand: Vec<Sample> = (0..200)
        .map(|i| {
            mouse(
                [f64::from(i) * 2.0, if i % 2 == 0 { 4.0 } else { -4.0 }],
                f64::from(i) * 0.004,
            )
        })
        .collect();
    let shakes = |settings: &[(&str, Value)]| {
        let points = drawn(settings, &hand, ground).points;
        let later = points
            .iter()
            .filter(|p| (0.1..0.32).contains(&p.at[0]))
            .map(|p| p.at[1]);
        (
            later.fold(0.0, |most: f64, y| most.max(y.abs())),
            points.last().unwrap().at[0],
        )
    };
    let (plain, end) = shakes(&[]);
    assert!(plain > 0.0035 && end > 0.39);
    let (steady, stops) = shakes(&[("string", 60.0.into())]);
    assert!(steady < 0.001 && stops < 0.35, "{steady} {stops}");
    let (_, caught_up) = shakes(&[("string", 60.0.into()), ("catch_up", true.into())]);
    assert!(caught_up > 0.385, "{caught_up}");
    let (middle, _) = shakes(&[("samples", 8.into())]);
    assert!(middle < 0.0005, "{middle}");
}

#[test]
fn no_dab_lies_in_the_air() {
    // from the floor over the ball, back to the floor and past its end
    let hand: Vec<Sample> = (0..=20)
        .map(|i| mouse([-400.0 + 40.0 * f64::from(i), 0.0], f64::from(i) * 0.004))
        .collect();
    let stroke = drawn(&[("radius", 0.02.into())], &hand, ball);
    for p in &stroke.points {
        let far = (p.at[0].powi(2) + p.at[1].powi(2) + p.at[2].powi(2)).sqrt();
        let on_ball = (far - 0.3).abs() < 1e-6;
        assert!(
            on_ball || p.at[2] == 0.0 && p.at[0].abs() >= 0.3 && p.at[0] < 0.35,
            "{:?}",
            p.at
        );
    }
    // on the flank of the ball they lie no further apart than on top
    let on_it = stroke.points.windows(2).filter(|p| p.iter().all(|p| p.at[2] > 0.05));
    let far = on_it.map(|p| (0..3).map(|i| (p[1].at[i] - p[0].at[i]).powi(2)).sum::<f64>().sqrt());
    let far: Vec<f64> = far.collect();
    assert!(
        far.len() > 200 && far.iter().all(|f| (f - 0.004).abs() < 0.0004),
        "{far:?}"
    );
}

#[test]
fn each_type_of_stroke_does_what_it_says() {
    let hand = straight(100.0);
    let of = |method: &str, hand: &[Sample]| {
        let settings = [
            ("method", method.into()),
            ("radius", 0.02.into()),
            ("rate", 50.0.into()),
        ];
        drawn(&settings, hand, ground).points
    };
    assert_eq!(of("dots", &hand).len(), 21);
    let [anchored] = of("anchored", &hand)[..] else {
        panic!("one")
    };
    assert!(anchored.at == [0.0; 3] && (anchored.radius - 0.1).abs() < 1e-6);
    let [stamp] = of("stamp", &hand)[..] else { panic!("one") };
    assert!((stamp.at[0] - 0.1).abs() < 1e-6);
    let bent = [&hand[..], &[mouse([0.0, 100.0], 0.2)]].concat();
    let line = of("line", &bent);
    assert!(line.len() == 26 && line.iter().all(|p| p.at[0].abs() < 1e-9));
    // a hand that stops short: what an airbrush lays at rest lies where it is
    let stops: Vec<Sample> = [0.0, 40.0, 80.0, 80.0]
        .iter()
        .zip([0.0, 0.004, 0.008, 1.0])
        .map(|(x, t)| mouse([*x, 0.0], t))
        .collect();
    let there = of("airbrush", &stops).iter().filter(|p| p.at[0] > 0.0799).count();
    assert!((45..=50).contains(&there), "{there}");
    // a hand that rests for a second
    let rests = [&hand[..], &[mouse([100.0, 0.0], 1.08)]].concat();
    let [still, sprays] = ["space", "airbrush"].map(|m| of(m, &rests).len());
    assert!((48..=50).contains(&(sprays - still)), "{sprays} {still}");
}

#[test]
fn what_is_wrong_in_a_file_is_said() {
    let good = drawn(&[], &straight(100.0), ground).write();
    assert!(Stroke::read(&good).is_ok());
    let with = |name: &str, value: Value| {
        let mut all = good.clone();
        all.put(name, value);
        Stroke::read(&all).unwrap_err().to_string()
    };
    assert_eq!(with("made", 2.into()), "This stroke was made by a newer Orrastra");
    assert_eq!(with("points", "AAAA".into()), "The points of the stroke are damaged");
    assert_eq!(with("points", Value::Null), "The points of the stroke are damaged");
    // a place that is no number
    let nothing = orrastra_scene::base64(&f32::NAN.to_le_bytes().repeat(8));
    assert_eq!(
        with("points", nothing.as_str().into()),
        "The points of the stroke are damaged"
    );
    let flat = Value::List([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]].map(Value::from).into());
    assert_eq!(with("world", flat), "The stroke lies on an object without a size");
    // one that some turn of the brush would find flat
    let sheet = Value::List(
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1e-12]]
            .map(Value::from)
            .into(),
    );
    assert_eq!(with("world", sheet), "The stroke lies on an object without a size");
    let mirror = |value: Value| Value::Map([("mirror".into(), value)].into_iter().collect());
    for bad in [true.into(), Value::List([true.into()].into()), "xyz".into()] {
        let says = with("symmetry", mirror(bad));
        assert_eq!(says, "The mirror of a stroke is on or off for X, Y and Z");
    }
    let mut wide = Map::default();
    wide.set("strength", 3.0.into());
    assert_eq!(with("brush", Value::Map(wide)), "Strength is at most 1");
    let swings = Value::List([[0.0, 1.0], [0.0, 0.5]].map(Value::from).into());
    let mut own = Brush::default();
    assert!(own.set("pressure_size_curve", swings).is_err());
    assert_eq!((Eye::default().right, STILL[0]), (STILL[0], [1.0, 0.0, 0.0]));
}
