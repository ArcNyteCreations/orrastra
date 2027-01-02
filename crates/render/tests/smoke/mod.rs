// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke, held to what the formulas say: what is left behind so much of it is e to the minus that, and light is scattered once in thin smoke.

use std::f64::consts::PI;

use orrastra_geometry::{Brick, CELLS, CORNERS, IN_BRICK};
use orrastra_render::{Fog, Smoke};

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
        Brick::of(&std::array::from_fn(|i| corner(split(i, CORNERS)) as f32), None)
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
        bright: 0.0,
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

/// A cube of a meter that glows alike everywhere.
fn glowing(at: [f64; 3], light: [f32; 3], thick: f32) -> Smoke {
    let brick = || Brick::of(&[1.0; IN_BRICK], Some(&[light; IN_BRICK]));
    Smoke {
        bricks: Arc::new(orrastra_geometry::Smoke::new([2; 3], (0..8).map(|_| brick()))),
        bright: 2.0,
        ..cube(at, 1.0, 2, thick, |_| 1.0)
    }
}

/// What the camera sees of a fire is as bright as the way through it is long, and on a wall it gives the light of as many small lamps as fill
/// its place. One that nobody can look through gives that of a sheet where its side is. Rough metal finds it in both ways: it asks, and runs into it.
fn a_fire_lights_as_lamps_of_its_shape_do(tracer: &mut Tracer) {
    let light = [1.0, 0.5, 0.25];
    let mut subject = Subject {
        smokes: vec![glowing([0.0; 3], light, 0.0)],
        ..Default::default()
    };
    let seen = mean(tracer, &subject, &down(), 16);
    (0..3).for_each(|k| assert!((seen[k] / f64::from(2.0 * light[k]) - 1.0).abs() < 0.005, "{seen:?}"));

    const SIDE: usize = 12;
    let ((sin, cos), watts) = (0.3f64.sin_cos(), (4.0 * PI * 2.0 / (SIDE * SIDE * SIDE) as f64) as f32);
    let small = |i: usize| {
        let of = |n: usize| ((i / n % SIDE) as f64 + 0.5) / SIDE as f64 - 0.5;
        let (x, y) = (of(1), of(SIDE));
        let at = [cos * x - sin * y, sin * x + cos * y, of(SIDE * SIDE)];
        Lamp::new(light.map(|l| l * watts), LampKind::Point { at, radius: 0.02 })
    };
    let sheet = Lamp::new(
        light.map(|l| (f64::from(l) * 2.0 * PI) as f32),
        LampKind::Area {
            at: [0.0, 0.0, -0.5],
            axes: [[cos, sin, 0.0], [-sin, cos, 0.0]],
            size: [1.0; 2],
            round: false,
            spread: 180.0,
        },
    );
    let (floor, own) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
    subject.forms = vec![floor];
    subject.things = vec![Thing {
        form: 0,
        place: within(&upright([0.0, 0.0, -1.9], 0.1), &own[0]),
        material: 0,
        id: 7,
        object: 0,
    }];
    let metal = Material::new(Look::Principled(Principled {
        metallic: 1.0,
        roughness: 0.3,
        ..Default::default()
    }));
    // the floor is at -1.4. What is under the fire sees nothing of its other sides
    let eye = look([2.5, 0.0, -1.0], [0.4, 0.1, -1.4], 0.25);
    let shine = look([1.3, 0.0, -0.85], [0.55, 0.0, -1.4], 0.1);
    let under = look([0.9, 0.0, -0.8], [0.1, 0.0, -1.4], 0.15);
    for (name, view, material, lamps, thick) in [
        (
            "plaster",
            &eye,
            Material::plain([1.0; 3]),
            (0..SIDE.pow(3)).map(small).collect(),
            0.0,
        ),
        ("metal", &shine, metal, (0..SIDE.pow(3)).map(small).collect(), 0.0),
        ("no way through", &under, Material::plain([1.0; 3]), vec![sheet], 200.0),
    ] {
        subject.materials = vec![material];
        let by_lamps = Subject {
            smokes: vec![],
            lamps,
            ..subject.clone()
        };
        // one that is thick glows as a surface as bright as the light of one is for each that it takes
        let one = glowing(
            [0.0; 3],
            if thick > 0.0 { light.map(|l| l * thick) } else { light },
            thick,
        );
        subject.smokes = vec![one];
        let (fire, is) = (mean(tracer, &subject, view, 256), mean(tracer, &by_lamps, view, 256));
        for k in 0..3 {
            assert!((fire[k] / is[k] - 1.0).abs() < 0.02, "{name}: {fire:?}, and not {is:?}");
        }
    }
}

/// Full up to a height of 0 and thinner above it.
fn fog(thick: f32, color: f32, leans: f32) -> Fog {
    Fog {
        thick,
        color: [color; 3],
        leans,
        level: 0.0,
        fades: 10.0,
    }
}

/// Large and white, as high as -1.4.
fn with_floor(mut subject: Subject, white: f32) -> Subject {
    let (floor, own) = Form::all_of(&block([5000.0, 5000.0, 5.0])).remove(0);
    subject.forms = vec![floor];
    subject.things = vec![Thing {
        form: 0,
        place: within(&upright([0.0, 0.0, -1.4], 0.1), &own[0]),
        material: 0,
        id: 7,
        object: 0,
    }];
    subject.materials = vec![Material::plain([white; 3])];
    subject
}

fn fog_is_as_the_formulas_say(tracer: &mut Tracer) {
    const FLOOR: f64 = -0.9;
    // how much lies over each square meter between two heights
    let over = |low: f64, high: f64| {
        let above = |z: f64| 10.0 * (1.0 - (-z.max(0.0) / 10.0).exp());
        high.min(0.0) - low.min(0.0) + above(high) - above(low)
    };
    // upward before a white sky, from below its height and from far above, through two at once
    for (z, up) in [(-3.0, 0.5), (4.0, 0.2), (-2.0, 0.9)] {
        let subject = Subject {
            sky: [1.0; 3],
            fogs: vec![fog(0.02, 0.0, 0.0), fog(0.03, 0.0, 0.0)],
            ..Default::default()
        };
        let is = (-0.05 * over(z, 1e9) / up).exp();
        let view = look([0.0, 0.0, z], [(1.0f64 - up * up).sqrt(), 0.0, z + up], 1e-4);
        let [seen, ..] = mean(tracer, &subject, &view, 256);
        assert!((seen - is).abs() < 0.008, "{z} {up}: {seen}, and not {is}");
    }
    // down to a floor in the sun, which lights it through the fog
    let mut subject = with_floor(Subject::default(), 1.0);
    subject.lamps = vec![sun([0.0, 0.0, 1.0], [PI as f32; 3], 0.01)];
    subject.fogs = vec![fog(0.05, 0.0, 0.0)];
    for z in [-0.5, 3.0, 200.0] {
        let is = (-0.05 * (over(FLOOR, 1e9) + over(FLOOR, z) * 2.0f64.sqrt())).exp();
        let view = look([0.0, 0.0, z], [z - FLOOR, 0.0, FLOOR], 1e-4);
        let [seen, ..] = mean(tracer, &subject, &view, 256);
        assert!((seen - is).abs() < 0.008, "down from {z}: {seen}, and not {is}");
    }
    // white fog over a white floor under a white sky is not seen
    let mut subject = with_floor(Subject::default(), 1.0);
    (subject.sky, subject.fogs) = ([1.0; 3], vec![fog(0.1, 1.0, 0.5)]);
    let [white, ..] = mean(tracer, &subject, &look([0.0; 3], [5.0, 0.0, 0.1], 0.3), 64);
    assert!((white - 1.0).abs() < 0.01, "{white}");
}

/// The glow of fog around a small lamp, against the sum along the ray, and the same behind smoke.
fn fog_glows_around_a_lamp(tracer: &mut Tracer) {
    const THICK: f64 = 0.01;
    const COLOR: f64 = 0.02; // so little that what is scattered twice is nothing
    let (at, watts): ([f64; 3], f64) = ([0.5, 0.0, -2.0], 1e4);
    let mut subject = Subject {
        lamps: vec![Lamp::new([watts as f32; 3], LampKind::Point { at, radius: 0.01 })],
        ..Default::default()
    };
    for (leans, smoke) in [(0.0, 0.0), (0.5, 0.7)] {
        subject.fogs = vec![fog(THICK as f32, COLOR as f32, leans as f32)];
        // black, so it only takes: on the way to the ray or from there to the eye, as much everywhere. It is turned a little
        subject.smokes = match smoke > 0.0 {
            true => vec![cube([-3.5, 0.0, -2.0], 1.0, 1, smoke as f32, |_| 1.0)],
            false => vec![],
        };
        let eye = [-5.0, 0.3, -2.0];
        let (mut is, fine) = (0.0, 1e-3);
        for i in 0..200_000 {
            let far = (i as f64 + 0.5) * fine;
            let to = [at[0] - eye[0] - far, at[1] - eye[1]];
            let off = to[0].hypot(to[1]);
            let d = 1.0 + leans * leans - 2.0 * leans * to[0] / off;
            let glow = watts / (4.0 * PI * off * off) * (1.0 - leans * leans) / (4.0 * PI * d * d.sqrt());
            is += COLOR * THICK * fine * glow * (-THICK * (far + off)).exp();
        }
        is *= (-smoke / 0.3f64.cos()).exp();
        let view = look(eye, [0.0, 0.3, -2.0], 1e-4);
        let [seen, ..] = mean(tracer, &subject, &view, 256);
        assert!((seen / is - 1.0).abs() < 0.01, "{leans} {smoke}: {seen}, and not {is}");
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
    a_fire_lights_as_lamps_of_its_shape_do(&mut tracer);
    fog_is_as_the_formulas_say(&mut tracer);
    fog_glows_around_a_lamp(&mut tracer);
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
