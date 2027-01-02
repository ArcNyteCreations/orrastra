// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke, held to what the formulas say: what is left behind so much of it is e to the minus that, and light is scattered once in thin smoke.

use std::f64::consts::PI;

use orrastra_geometry::{Brick, CELLS, CORNERS};
use orrastra_render::Smoke;

use super::*;

/// A cube of this size around a place, turned a little, of so many bricks along each side.
fn cube(at: [f64; 3], size: f64, bricks: usize, thick: f32, how: impl Fn([f64; 3]) -> f64) -> Smoke {
    let cell = size / (8 * bricks) as f64;
    let (sin, cos) = 0.3f64.sin_cos();
    let turn = [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]];
    let split = |i: usize, n: usize| [i % n, i / n % n, i / (n * n)];
    let all = (0..bricks.pow(3)).map(|i| {
        let first = split(i, bricks);
        let corner = |c: [usize; 3]| how(std::array::from_fn(|k| (first[k] * CELLS + c[k]) as f64 * cell / size));
        Brick::of(&std::array::from_fn(|i| corner(split(i, CORNERS)) as f32))
    });
    Smoke {
        place: std::array::from_fn(|r| {
            let start = at[r] - turn[r].iter().sum::<f64>() * size / 2.0;
            let [x, y, z] = turn[r].map(|x| x * cell);
            [x, y, z, start]
        }),
        bricks: Arc::new(orrastra_geometry::Smoke::new([bricks; 3], all)),
        thick,
        color: [0.0; 3],
        leans: 0.0,
    }
}

fn mean(tracer: &mut Tracer, subject: &Subject, view: &View, samples: u32) -> [f64; 3] {
    tracer
        .begin(subject, false, view, [32, 32], quality(samples), None)
        .unwrap();
    let all = light(tracer);
    let done = tracer.done();
    assert_eq!(done.bad, 0, "{done:?}");
    std::array::from_fn(|k| all.iter().map(|p| f64::from(p[k])).sum::<f64>() / all.len() as f64)
}

/// Down through its middle, along an edge of the cubes.
fn down() -> View {
    look([0.03, 0.01, 5.0], [0.03, 0.0101, 0.0], 1e-3)
}

/// Black smoke before a white sky, in few large bricks and in many small ones, alone and in each other, and where it gets thicker from place to place.
fn behind_smoke_as_much_is_left_as_the_formula_says(tracer: &mut Tracer) {
    let even = |bricks, thick| cube([0.0; 3], 1.0, bricks, thick, |_| 1.0);
    // it starts at a fifth of the way down the others
    let beside = cube([0.0, 0.0, 0.8], 1.0, 1, 0.5, |_| 1.0);
    // thicker from place to place. Between corners it goes straight
    let uneven = |bricks: usize, thick: f32| {
        let of = |z: f64| (2.0 * z - 1.0).powi(8);
        let corner = |i: usize| of(i as f64 / (8 * bricks) as f64);
        let all = (0..8 * bricks).map(|i| 0.5 * (corner(i) + corner(i + 1)) / (8 * bricks) as f64);
        let much = all.sum::<f64>() * f64::from(thick);
        (vec![cube([0.0; 3], 1.0, bricks, thick, move |[_, _, z]| of(z))], much)
    };
    let scenes = [
        (vec![even(1, 1.0)], 1.0),
        (vec![even(4, 1.0)], 1.0),
        (vec![even(2, 0.5), even(3, 0.25), beside], 1.25),
        uneven(3, 6.0),
        // enough for a brick to be gone through cell by cell
        uneven(1, 13.0),
    ];
    for (i, (smokes, much)) in scenes.into_iter().enumerate() {
        let mut subject = Subject {
            sky: [1.0; 3],
            smokes,
            ..Default::default()
        };
        let is: f64 = (-much).exp();
        let [seen, ..] = mean(tracer, &subject, &down(), 64);
        assert!((seen - is).abs() < 0.004, "{i}: {seen}, and not {is}");

        // and as much is left of a sun's light on a floor under it
        let (floor, own) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
        subject.forms = vec![floor];
        subject.things = vec![Thing {
            form: 0,
            place: within(&upright([0.0, 0.0, -1.4], 0.1), &own[0]),
            material: 0,
            id: 7,
            object: 0,
        }];
        subject.materials = vec![Material::plain([1.0; 3])];
        subject.sky = [0.0; 3];
        subject.lamps = vec![sun([0.0, 0.0, 1.0], [PI as f32; 3], 0.01)];
        let under = look([3.0, 0.0, -0.6], [0.03, 0.01, -0.9], 1e-4);
        let [seen, ..] = mean(tracer, &subject, &under, 16);
        assert!((seen - is).abs() < 0.006, "{i}, its shadow: {seen}, and not {is}");
        // the thing behind it is told all over
        assert!(tracer.given().unwrap().iter().all(|g| g.thing == 7));
    }
}

/// However thick white smoke is, and wherever it sends light, before a white sky nobody sees it.
fn white_smoke_neither_loses_nor_makes_light(tracer: &mut Tracer) {
    for (thick, leans) in [(0.5, 0.0), (8.0, 0.0), (8.0, 0.8), (60.0, 0.5)] {
        let mut one = cube([0.0; 3], 1.0, 2, thick, |[x, y, z]| x * y + z);
        (one.color, one.leans) = ([1.0, 1.0, 0.5], leans);
        let subject = Subject {
            sky: [1.0; 3],
            smokes: vec![one],
            ..Default::default()
        };
        let [white, _, tinted] = mean(tracer, &subject, &down(), 16);
        assert!((white - 1.0).abs() < 0.02, "{thick} {leans}: {white}");
        assert!(tinted < 1.0 - 0.3 * (1.0 - (-thick / 2.0).exp()) as f64, "{tinted}");
    }
}

/// A large ball of light beside thin smoke, which comes to it in two ways: who asks for it, and who runs into it. Worked out by going over the
/// ball and the ray in small steps.
fn smoke_is_lit_as_the_formula_says(tracer: &mut Tracer) {
    const THICK: f64 = 0.02;
    let (at, radius, watts) = ([1.5, 0.0, -1.0], 0.6, 100.0);
    for leans in [0.0, 0.85, -0.3] {
        let mut one = cube([0.0; 3], 1.0, 2, THICK as f32, |_| 1.0);
        (one.color, one.leans) = ([1.0; 3], leans as f32);
        let lamp = |watts: f64| Lamp::new([watts as f32; 3], LampKind::Point { at, radius });
        let mut subject = Subject {
            smokes: vec![one],
            lamps: vec![lamp(watts)],
            ..Default::default()
        };
        let bright = watts / (4.0 * PI * PI * radius * radius);
        const FINE: usize = 60;
        let mut is = 0.0;
        for i in 0..FINE {
            // `down` goes the way 0, 0, -1
            let z = 0.5 - (i as f64 + 0.5) / FINE as f64;
            let to: [f64; 3] = [at[0] - 0.03, at[1] - 0.01, at[2] - z];
            let far = to.iter().map(|x| x * x).sum::<f64>().sqrt();
            let all = 1.0 - (1.0 - (radius / far).powi(2)).sqrt();
            // of the ball's middle, off the way the ray goes
            let (cos, sin) = (-to[2] / far, (1.0 - (to[2] / far).powi(2)).sqrt());
            for (a, b) in (0..FINE * FINE).map(|i| (i % FINE, i / FINE)) {
                let c = 1.0 - all * (a as f64 + 0.5) / FINE as f64;
                let around = 2.0 * PI * (b as f64 + 0.5) / FINE as f64;
                let along = cos * c + sin * (1.0 - c * c).sqrt() * around.cos();
                let d = 1.0 + leans * leans - 2.0 * leans * along;
                is += THICK / FINE as f64 * bright * (1.0 - leans * leans) / (4.0 * PI * d * d.sqrt()) * 2.0 * PI * all
                    / (FINE * FINE) as f64;
            }
        }
        // what is scattered twice or doesn't arrive is under a hundredth of it
        let [alone, ..] = mean(tracer, &subject, &down(), 1024);
        assert!((alone / is - 1.0).abs() < 0.03, "{leans}: {alone}, and not {is}");
        // the same light from two lamps, of which one is asked each time
        subject.lamps = vec![lamp(watts / 2.0), lamp(watts / 2.0)];
        let [two, ..] = mean(tracer, &subject, &down(), 1024);
        assert!((two / is - 1.0).abs() < 0.03, "{leans}: {two}, and not {is}");
    }
}

fn smoke_far_from_the_middle_looks_the_same(tracer: &mut Tracer) {
    let mut seen = |far: f64, smoke_far: f64| {
        let at = [far, far, 0.0];
        let mut one = cube([0.0; 3], 1.0, 3, 6.0, |[x, y, z]| {
            (0.5 + 0.5 * (9.0 * x).sin() * (7.0 * y).cos() * (11.0 * z).sin()).powi(2)
        });
        one.color = [0.8; 3];
        (0..3).for_each(|k| one.place[k][3] += at[k]);
        let subject = Subject {
            smokes: vec![one],
            lamps: vec![sun([0.5, -0.5, 0.7], [3.0; 3], 0.53)],
            sky: [0.2, 0.4, 0.8],
            ..Default::default()
        };
        let eye = [far, far - smoke_far, 0.2 * smoke_far];
        let view = look(eye, at, 0.8 / smoke_far);
        tracer
            .begin(&subject, false, &view, [32, 32], quality(32), None)
            .unwrap();
        light(tracer)
    };
    for eye in [3.0, 2000.0] {
        let near = seen(0.0, eye);
        let far = seen(1e5, eye);
        let off: f32 = near.iter().zip(&far).map(|(a, b)| (a[0] - b[0]).abs()).sum::<f32>() / near.len() as f32;
        assert!(near.iter().any(|p| p[0] > 0.3) && off < 0.01, "from {eye} m: {off}");
    }
}

/// One test, since making the programs takes far longer than the pictures.
#[test]
fn smoke_is_as_the_formulas_say() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    behind_smoke_as_much_is_left_as_the_formula_says(&mut tracer);
    white_smoke_neither_loses_nor_makes_light(&mut tracer);
    smoke_is_lit_as_the_formula_says(&mut tracer);
    smoke_far_from_the_middle_looks_the_same(&mut tracer);
    assert_eq!(stage.card.mistakes(), 0);
}

/// White wax in white smoke, on a white floor: in a white room nobody sees any of it. Light that gets from the wax into the floor comes back,
/// though the numbers of the smoke go on inside of both.
#[test]
fn wax_that_stands_in_smoke_loses_no_light() {
    const WHITE: [f32; 3] = [1.0; 3];
    let mut turn = turn();
    let stage = stage(&mut turn);
    let wax = under::of(under::wax(WHITE, [1.0, 10.0, 30.0], 0.01));
    let mut stands = under::alone(&cut(block([50.0, 50.0, 30.0]), vec![hole(20.0, 40.0)]), wax);
    let (floor, own) = Form::all_of(&block([500.0, 500.0, 10.0])).remove(0);
    stands.forms.push(floor);
    stands.things.push(Thing {
        form: 1,
        place: within(&upright([0.0, 0.0, -0.4], 0.01), &own[0]),
        material: 1,
        ..stands.things[0]
    });
    stands.materials.push(Material::plain(WHITE));
    stands.smokes = vec![Smoke {
        color: WHITE,
        ..cube([0.0; 3], 3.0, 2, 1.0, |_| 1.0)
    }];
    stands.sky = WHITE;
    stands.lamps.clear();
    let many = Quality {
        bounces: 60,
        ..quality(32)
    };
    let view = look([0.9, -2.2, 1.1], [0.0; 3], 0.25);
    let mut tracer = stage.tracer(SMALL);
    tracer.begin(&stands, false, &view, [48, 48], many, None).unwrap();
    let is = under::mean(&light(&mut tracer));
    println!("{is:?}");
    // inside of the floor it lost 1 in 100
    assert!(is.iter().all(|x| (x - 1.0).abs() < 0.008), "{is:?}");
}
