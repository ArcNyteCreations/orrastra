// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole pictures, on whatever card there is: Mesa's software driver will do.

mod checks;
#[allow(dead_code)]
#[path = "../../field/tests/dice/mod.rs"]
mod dice;
mod exact;
mod glass;
mod lamps;
mod lens;
mod moving;
mod smoke;
mod strands;
mod under;

use std::sync::{Arc, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use orrastra_color::{Check, Colors, Grade, Output, looks, views};
use orrastra_field::{Bevels, Gauge, NetMaker, Operation, Pulled, Seam, Shape, ShapeKind, Twin};
use orrastra_geometry::{Compare, Dots, Formula, LightPicture, Math, Picture, RowMath, ValueKind, Wrap};
use orrastra_gpu::{Buffer, Card, Format, Image, Memory, Turns};
use orrastra_render::trials::{self, block, cut, hole, look, put, upright, within};
use orrastra_render::{
    Bend, Column, Doors, Finder, Follows, Form, Front, Given, Heard, Kind, Lamp, LampKind, Limits, Look, Looks,
    Material, Mixed, Mixture, Object, Order, Pane, Part, Plainly, Point, Principled, Projection, Quality, Renderer,
    Rows, Saved, Shown, Sight, Slide, Slot, Subject, Thing, ToScreen, Tracer, View, Wanted,
};

use exact::Exact;

const SMALL: Limits = Limits {
    paths: 1 << 14,
    in_line: 3,
    work: 4.0,
    fixed: Some([6000, 6000]),
    page: 1 << 20,
    own_walk: false,
};

/// The card of the tests, and a tracer with either walk whose programs the others use too: a software driver takes long to make them, and
/// not every one keeps them for the next card.
struct Stage {
    card: Arc<Card>,
    made: [Tracer; 2],
}

/// The tests work side by side on the one card: one alone keeps under half of the processor busy where there is no graphics card. A test that
/// opens a card of its own has the others wait (`alone`): Vulkan's checker on Linux can fall over when a card opens or closes while another is
/// asked.
static CARDS: RwLock<()> = RwLock::new(());

type Turn = RwLockReadGuard<'static, ()>;

/// To be held while the shared card is asked.
fn turn() -> Turn {
    CARDS.read().unwrap_or_else(PoisonError::into_inner)
}

/// For a test that opens a card.
fn alone() -> RwLockWriteGuard<'static, ()> {
    CARDS.write().unwrap_or_else(PoisonError::into_inner)
}

/// The shared card and its programs. Only with a turn: the first to ask opens the card.
fn stage(_: &mut Turn) -> &'static Stage {
    made()
}

fn made() -> &'static Stage {
    static STAGE: OnceLock<Stage> = OnceLock::new();
    STAGE.get_or_init(|| {
        let card = card();
        let one = &|own_walk| {
            let mut tracer = Tracer::new(&card, Limits { own_walk, ..SMALL }).unwrap();
            tracer.ready().unwrap();
            tracer
        };
        // side by side: the longest program of each keeps one core busy, for over a minute on a slow machine
        let made = std::thread::scope(|s| {
            [false, true]
                .map(|own_walk| s.spawn(move || one(own_walk)))
                .map(|made| made.join().unwrap())
        });
        Stage { card, made }
    })
}

impl Stage {
    fn tracer(&self, limits: Limits) -> Tracer {
        self.made[usize::from(limits.own_walk)].beside(limits).unwrap()
    }

    fn began(&self, limits: Limits, scene: &(Subject, View), size: [u32; 2], samples: u32) -> Tracer {
        began(self.tracer(limits), scene, size, samples)
    }
}

fn sun(to: [f64; 3], light: [f32; 3], wide: f64) -> Lamp {
    Lamp::new(light, LampKind::Sun { to, wide })
}

fn card() -> Arc<Card> {
    Arc::new(Card::open(None).unwrap())
}

fn quality(samples: u32) -> Quality {
    Quality {
        samples,
        bounces: 6,
        ..Default::default()
    }
}

fn began(mut tracer: Tracer, scene: &(Subject, View), size: [u32; 2], samples: u32) -> Tracer {
    let (subject, view) = scene;
    tracer
        .begin(subject, false, view, size, quality(samples), None)
        .unwrap();
    tracer
}

/// Works until every sample is in.
fn finish(tracer: &mut Tracer) {
    for _ in 0..20_000 {
        if tracer.is_finished() {
            return;
        }
        tracer.work().unwrap();
    }
    panic!("it does not end: {:?}", tracer.done());
}

/// The sums themselves, to the last bit.
fn sums(tracer: &mut Tracer) -> Saved {
    finish(tracer);
    tracer.save();
    loop {
        tracer.work().unwrap();
        if let Some(saved) = tracer.saved() {
            return saved;
        }
    }
}

fn from_half(h: u16) -> f32 {
    let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 1023) / 1024.0);
    let x = match e {
        0 => m * 2f32.powi(-14),
        _ => (1.0 + m) * 2f32.powi(e - 15),
    };
    if h >> 15 == 0 { x } else { -x }
}

fn light(tracer: &mut Tracer) -> Vec<[f32; 3]> {
    finish(tracer);
    tracer.light().unwrap().pixels().to_vec()
}

/// Leaves of half a millimeter, 30 m from the point the card counts from. There its numbers are coarse against their size.
fn small_and_far() -> (Subject, View) {
    let (mut subject, mut view) = trials::leaves(300);
    let off = [29.3, -27.1, 30.4];
    for thing in &mut subject.things {
        thing.place = std::array::from_fn(|r| thing.place[r].map(|x| x * 0.005));
        (0..3).for_each(|r| thing.place[r][3] += off[r]);
    }
    view.at = std::array::from_fn(|k| view.at[k] * 0.005 + off[k]);
    (subject, view)
}

/// Panes, glass, chalk and half open things, all with holes and standing in each other. Every second one is upright, so many of them share a
/// plane. Shadows go through several, and some rays are too much for one go in one walk and not in the other.
fn heap() -> (Subject, View) {
    let mut seed = 4_u32;
    let mut dice = |many: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % many
    };
    let form = |half: [f64; 3]| {
        let holes = (0..9_u8).map(|k| {
            let middle = [k % 3, k / 3].map(|c| f64::from(c) - 1.0);
            let at = [middle[0] * half[0] * 0.65, middle[1] * half[1] * 0.65, 0.0];
            put(
                hole(0.25 * half[0].min(half[1]), 450.0),
                at,
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            )
        });
        let mut forms = Form::all_of(&cut(block(half), holes.collect()));
        assert_eq!(forms.len(), 1);
        forms.remove(0).0
    };
    let material = |change: &dyn Fn(&mut Principled)| {
        let mut p = Principled::default();
        change(&mut p);
        Material::new(Look::Principled(p))
    };
    let things = (0..40).map(|id| {
        // every second one stands askew
        let mut part = || {
            if id % 2 == 0 {
                0.0
            } else {
                f64::from(dice(1000)) / 500.0 - 1.0
            }
        };
        let (a, b, c) = (part(), part(), part());
        let long = 1.0 + a * a + b * b + c * c;
        let turned = [
            [1.0 + a * a - b * b - c * c, 2.0 * (a * b - c), 2.0 * (a * c + b)],
            [2.0 * (a * b + c), 1.0 - a * a + b * b - c * c, 2.0 * (b * c - a)],
            [2.0 * (a * c - b), 2.0 * (b * c + a), 1.0 - a * a - b * b + c * c],
        ];
        Thing {
            form: dice(3),
            place: std::array::from_fn(|r| {
                let at = (f64::from(dice(9)) - 4.0) * 0.25;
                std::array::from_fn(|c| match c {
                    3 if r == 2 && id % 2 == 0 => 0.0,
                    3 => at,
                    _ => 0.002 * turned[r][c] / long,
                })
            }),
            material: dice(4),
            id,
            object: 0,
        }
    });
    let subject = Subject {
        things: things.collect(),
        forms: vec![
            form([125.0, 125.0, 250.0]),
            form([250.0, 125.0, 60.0]),
            form([375.0, 250.0, 3.0]),
        ],
        materials: vec![
            material(&|p| p.alpha = 0.6),
            material(&|p| {
                p.transmission_weight = 1.0;
                p.roughness = 0.2;
            }),
            material(&|p| {
                p.transmission_weight = 1.0;
                p.thin_wall = true;
                p.roughness = 0.0;
            }),
            Material::plain([0.8; 3]),
        ],
        lamps: vec![sun([0.3, 0.5, 0.8], [2.0; 3], 5.0)],
        sky: [0.3; 3],
        ..Default::default()
    };
    (subject, look([1.4, -1.9, 0.9], [0.0; 3], 0.5))
}

/// Shapes put together by chance, bent and joined, none much larger than the others. An endless one would be all there is to see.
fn chance(from: u64, many: usize) -> Vec<Arc<Shape>> {
    let is_small = |shape: &Arc<Shape>| {
        let [low, high] = Gauge::new(shape).size();
        (0..3).all(|k| low[k] > -5.0 && high[k] < 5.0)
    };
    let shapes = (from..).map(|i| dice::Dice(i).recipe(2));
    shapes.filter(is_small).take(many).collect()
}

/// Twenty of them near each other. Not from 300 or 400 on: some of those are bent along a curve with sharp corners, which takes minutes here.
fn crowd() -> (Subject, View) {
    let at = |i: u32| [f64::from(i % 5) * 3.0 - 6.0, f64::from(i / 5) * 3.0 - 6.0, 0.0];
    let places: Vec<_> = (0..20).map(|i| (i, upright(at(i), 1.0))).collect();
    let sun = sun([0.5, -0.4, 0.8], [3.0; 3], 3.0);
    (
        trials::subject(&chance(500, 20), &places, sun),
        look([4.0, -14.0, 11.0], [0.0; 3], 0.5),
    )
}

/// Where on the picture the first sample of this pixel lies, with seed 0: shaders/random.slang once more.
fn first_place(pixel: [u32; 2]) -> [f64; 2] {
    let mix = |mut x: u32| {
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb_352d);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846c_a68b);
        x ^ x >> 16
    };
    let mix2 = |a: u32, b: u32| mix(a ^ b.wrapping_mul(0x9e37_79b9).wrapping_add(0x7f4a_7c15));
    let scramble = |x: u32, seed: u32| {
        let mut x = x.reverse_bits();
        x ^= x.wrapping_mul(0x3d20_adea);
        x = x.wrapping_add(seed);
        x = x.wrapping_mul((seed >> 16) | 1);
        x ^= x.wrapping_mul(0x0552_6c56);
        x ^= x.wrapping_mul(0x53a2_2864);
        x.reverse_bits()
    };
    let purpose = mix2(0, 0);
    let mut curve = 0;
    for bit in 0..16 {
        curve |= (pixel[0] >> bit & 1) << (2 * bit) | (pixel[1] >> bit & 1) << (2 * bit + 1);
    }
    let i = scramble(curve, purpose);
    // the second row of Sobol's numbers, one bit after the other
    let (mut y, mut column) = (0u32, 1u32 << 31);
    for bit in 0..32 {
        if i >> bit & 1 != 0 {
            y ^= column;
        }
        column ^= column >> 1;
    }
    let inside = [
        scramble(i.reverse_bits(), mix2(purpose, 1)),
        scramble(y, mix2(purpose, 2)),
    ];
    std::array::from_fn(|k| f64::from(pixel[k]) + f64::from(inside[k]) / 4_294_967_296.0)
}

/// How many pixels meet something else first. Our own walk is another program than the one with the ray hardware, and a card may round
/// differently in the two: a hit may be off by as much as a march is exact, and at an edge the next thing met.
fn meet_else([one, two]: [&[Given]; 2], view: &View, high: u32) -> usize {
    let Projection::Eye { half } = view.kind else {
        panic!("only for an eye")
    };
    let part = 0.2 * 2.0 * half as f32 / high as f32; // of a pixel, at distance 1
    let off = |(a, b): &(&Given, &Given)| a.thing != b.thing || (a.depth - b.depth).abs() > part * a.depth;
    one.iter().zip(two).filter(off).count()
}

/// However the work is cut up, not a bit of the picture changes, whichever way rays are asked. The two ways make the same one too, but for
/// what a real card rounds differently in two programs.
#[test]
fn the_same_picture_whatever_the_works_are_like() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    for (scene, size) in [
        (trials::yard(), [97, 61]),
        (trials::leaves(300), [64, 48]),
        (small_and_far(), [64, 48]),
        (trials::mixed().unwrap(), [64, 48]),
        (trials::plates(trials::looks::clear_and_shiny()), [96, 24]),
        (heap(), [48, 32]),
        (crowd(), [60, 40]),
    ] {
        let first = sums(&mut stage.began(SMALL, &scene, size, 5));
        for (name, limits) in [
            ("again", SMALL),
            (
                "small works",
                Limits {
                    fixed: Some([700, 90]),
                    ..SMALL
                },
            ),
            (
                "few paths, seven works in line",
                Limits {
                    paths: 256,
                    in_line: 7,
                    ..SMALL
                },
            ),
            ("pages of seven things", Limits { page: 7, ..SMALL }),
            ("whatever fits the time", Limits { fixed: None, ..SMALL }),
        ] {
            let other = sums(&mut stage.began(limits, &scene, size, 5));
            assert!(other == first, "{name}: another picture of {size:?}");
        }
        let own = Limits {
            own_walk: true,
            ..SMALL
        };
        let by_own = sums(&mut stage.began(own, &scene, size, 5));
        let small = Limits {
            fixed: Some([700, 90]),
            ..own
        };
        let other = sums(&mut stage.began(small, &scene, size, 5));
        assert!(
            other == by_own,
            "our own walk, small works: another picture of {size:?}"
        );
        if stage.card.name().contains("llvmpipe") {
            assert!(by_own == first, "our own walk: another picture of {size:?}");
        }
        let [one, two] = [SMALL, own].map(|limits| {
            let mut tracer = stage.began(limits, &scene, size, 1);
            finish(&mut tracer);
            tracer.given().unwrap()
        });
        let (off, all) = (meet_else([&one, &two], &scene.1, size[1]), one.len());
        println!("our own walk meets something else in {off} of {all} pixels");
        assert!(
            off * 200 < all,
            "our own walk: {off} of {all} pixels meet something else"
        );
        let mut seed = stage.tracer(SMALL);
        let other = Quality { seed: 1, ..quality(5) };
        seed.begin(&scene.0, false, &scene.1, size, other, None).unwrap();
        assert!(sums(&mut seed) != first, "another seed gives other grain");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A picture at rest is the same to the bit whichever way the eye came, also from where the card counted from another point.
#[test]
fn at_rest_it_is_the_same_whichever_way_the_eye_came() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let ((mut subject, mut view), size) = (heap(), [90, 57]);
    subject.things.iter_mut().for_each(|t| t.place[0][3] += 40.0);
    view.at[0] += 40.0;
    let mut from = view;
    from.at[0] -= 12.0;
    let whole = sums(&mut stage.began(SMALL, &(subject.clone(), view), size, 4));
    let mut tracer = stage.tracer(SMALL);
    tracer.moves(true);
    tracer.begin(&subject, false, &from, size, quality(4), None).unwrap();
    tracer.begin(&subject, true, &view, size, quality(4), None).unwrap();
    assert!(sums(&mut tracer) != whole, "the eye came too near to tell");
    tracer.moves(false);
    tracer.begin(&subject, true, &view, size, quality(4), None).unwrap();
    assert!(sums(&mut tracer) == whole);
    assert_eq!(stage.card.mistakes(), 0);
}

/// So many things that the card counts them from elsewhere by itself: shapes, and triangles all around them.
#[test]
fn many_things_are_the_same_after_a_long_flight() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let ((mut subject, mut view), size) = (heap(), [90, 57]);
    let away = [1000.3, -70.1, 0.0];
    (0..3).for_each(|k| view.at[k] += away[k]);
    for t in &mut subject.things {
        (0..3).for_each(|k| t.place[k][3] += away[k]);
    }
    let blade = [[0.0; 3], [0.02, 0.0, 0.0], [0.01, 0.03, 0.15]].map(|at| (at, None));
    subject
        .forms
        .push(Arc::new(trials::plain(Kind::Triangles, &blade, &[[0, 1, 2]]).unwrap()));
    let (form, first) = (subject.forms.len() as u32 - 1, subject.things[0]);
    subject.things.extend((0..6400).map(|i| {
        let at = [f64::from(i % 80) * 0.11 - 4.4, f64::from(i / 80) * 0.11 - 4.4, 0.0];
        Thing {
            form,
            place: upright(std::array::from_fn(|k| at[k] + away[k]), 1.0 + f64::from(i % 7) / 7.0),
            ..first
        }
    }));
    let whole = sums(&mut stage.began(SMALL, &(subject.clone(), view), size, 4));
    let mut tracer = stage.tracer(SMALL);
    tracer.moves(true);
    let hops = [[-900.0, 400.0, 30.0], [-130.0, 0.0, 0.0], [90.0, 66.0, -70.0], [0.0; 3]];
    for (i, hop) in hops.into_iter().enumerate() {
        let mut from = view;
        (0..3).for_each(|k| from.at[k] += hop[k]);
        tracer.moves(i + 1 < hops.len());
        tracer.begin(&subject, i > 0, &from, size, quality(4), None).unwrap();
    }
    assert!(sums(&mut tracer) == whole);
    assert_eq!(stage.card.mistakes(), 0);
}

/// Leaves cut out of a sheet by a formula. Where the formula is open or closed is known from a map, and rays go through without a stop: to the
/// same light as without the map, which a second formula can't have, and both ways of asking rays see it alike.
#[test]
fn holes_known_beforehand_give_the_same_light() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let scene = |known: bool| {
        let uv = || Formula::attribute("uv", ValueKind::Vector, [0.0; 3]);
        let wave = |k: usize| ((uv().pick(k) * 5.0).math(Math::Fraction) - 0.5).math(Math::Absolute);
        let mut alpha = (wave(0) - wave(1) * 0.6).is(Compare::Less, 0.16);
        if !known {
            let far = Formula::attribute("sh_dist", ValueKind::Number, [0.0; 3]);
            alpha = alpha + far.is(Compare::Less, -1.0);
        }
        let mut leaf = Material::new(Look::Principled(Principled {
            base_color: [0.3, 0.6, 0.1],
            thin_wall: true,
            subsurface_weight: 0.5,
            ..Default::default()
        }));
        leaf.set(Slot::ALPHA, alpha);
        leaf.reads_columns(&[Column {
            name: "uv".into(),
            size: 3,
            is_way: false,
        }]);
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let points = corners.map(|[x, y]| Point::new([x - 0.5, y - 0.5, 0.0], None));
        let squares = [[0, 1, 2], [0, 2, 3]];
        let uvs = squares
            .as_flattened()
            .iter()
            .map(|i| [corners[*i as usize][0], corners[*i as usize][1], 0.0]);
        let sheet = Form::with_columns(Kind::Triangles, &points, &squares, &[uvs.collect()]);
        let mut subject = trials::subject(
            &[block([3000.0, 3000.0, 20.0])],
            &[(0, upright([0.0; 3], 0.001))],
            trials::NOON,
        );
        subject.sky = [0.4; 3];
        subject.materials = vec![Material::plain([0.5; 3]), leaf];
        subject.forms.push(Arc::new(sheet.unwrap().unwrap()));
        let one = Thing {
            form: subject.forms.len() as u32 - 1,
            material: 1,
            ..subject.things[0]
        };
        subject.things.iter_mut().for_each(|t| t.material = 0);
        let high = |i: u32| upright([0.05 * f64::from(i), 0.0, 0.2 + 0.2 * f64::from(i)], 1.0);
        subject.things.extend((0..4).map(|i| Thing {
            id: i + 1,
            place: high(i),
            ..one
        }));
        (subject, look([0.9, -1.6, 1.5], [0.0, 0.0, 0.3], 0.5))
    };
    let size = [64, 48];
    let mean = |tracer: &mut Tracer| {
        let all = light(tracer);
        // the means of 8 x 8 pixels
        let tile = |t: usize| {
            let at = move |i: usize| (t / 8 * 8 + i / 8) * 64 + t % 8 * 8 + i % 8;
            (0..64).map(|i| all[at(i)][1]).sum::<f32>() / 64.0
        };
        (0..48).map(tile).collect::<Vec<f32>>()
    };
    let samples = 256;
    let mut with = stage.began(SMALL, &scene(true), size, samples);
    let (known, bounces) = (mean(&mut with), with.done().bounces);
    let mut without = stage.began(SMALL, &scene(false), size, samples);
    let (asked, more) = (mean(&mut without), without.done().bounces);
    for (tile, (a, b)) in known.iter().zip(&asked).enumerate() {
        assert!((a - b).abs() < 0.02 * b + 0.002, "{a} and not {b} in tile {tile}");
    }
    assert!(bounces * 10 < more * 9, "{bounces} places asked, {more} without a map");
    let own = Limits {
        own_walk: true,
        ..SMALL
    };
    let by_own = sums(&mut stage.began(own, &scene(true), size, 4));
    assert!(sums(&mut stage.began(SMALL, &scene(true), size, 4)) == by_own);
    assert_eq!(stage.card.mistakes(), 0);
}

/// Large meshes and pictures that are changed again and again beside what stays leave nothing of the old ones on the card.
#[test]
fn old_meshes_and_pictures_leave_the_card() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let sheet = |many: u32, high: f32| {
        let row = |y| (0..=many).map(move |x| ([x as f32, y as f32, high * ((x * y) % 3) as f32], None));
        let points: Vec<_> = (0..=many).flat_map(row).collect();
        let at = |x: u32, y: u32| y * (many + 1) + x;
        let two = |x, y| {
            let (a, b, c, d) = (at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1));
            [[a, b, c], [b, d, c]]
        };
        let corners: Vec<_> = (0..many).flat_map(|y| (0..many).flat_map(move |x| two(x, y))).collect();
        Arc::new(trials::plain(Kind::Triangles, &points, &corners).unwrap())
    };
    let (mut subject, view) = trials::yard();
    subject.forms = [(200, 1.0), (200, 2.0), (2, 1.0)]
        .map(|(many, high)| sheet(many, high))
        .into();
    let things = (0..3).map(|i| Thing {
        form: i,
        place: upright([0.0; 3], 0.001),
        material: 0,
        id: i,
        object: 0,
    });
    subject.things = things.collect();
    let colored = |bright: u8| {
        let dots = Dots::Bytes {
            all: vec![[bright; 4]; 1 << 20].into(),
            screen: false,
        };
        let place = Formula::attribute("P", ValueKind::Vector, [0.0; 3]);
        let mut made = Material::plain([0.5; 3]);
        let picture = Arc::new(Picture::new(1 << 10, dots));
        let how = RowMath::picture(picture, Wrap::Repeat, false);
        made.set(
            Slot::BASE_COLOR,
            Formula::rows(how, &[&place], ValueKind::Several(4)).sized(3),
        );
        made
    };
    let stays = colored(10);
    subject.materials = vec![stays.clone(), colored(20)];
    let mut tracer = stage.tracer(SMALL);
    let mut has = |subject: &Subject| {
        tracer.begin(subject, false, &view, [32, 32], quality(1), None).unwrap();
        tracer.memory().iter().sum::<u64>()
    };
    let first = has(&subject);
    for large in [0, 1, 0] {
        subject.forms[large] = sheet(200, 3.0 + large as f32);
        subject.materials[1] = colored(30 + large as u8);
        let now = has(&subject);
        assert!(now < first + first / 20, "{now} bytes instead of {first}");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A plain view of another scene that is drawn meanwhile takes nothing from the card that light still reads.
#[test]
fn light_keeps_its_pictures_beside_a_plain_view() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (mut subject, view) = trials::yard();
    let dots = Dots::Bytes {
        all: Arc::new(
            (0..1usize << 20)
                .map(|i| [[200, 40, 10, 255], [10, 60, 240, 255]][i / 64 % 2])
                .collect(),
        ),
        screen: false,
    };
    let place = Formula::attribute("P", ValueKind::Vector, [0.0; 3]);
    let how = RowMath::picture(Arc::new(Picture::new(1 << 10, dots)), Wrap::Repeat, false);
    for made in &mut subject.materials {
        let color = Formula::rows(how.clone(), &[&place], ValueKind::Several(4)).sized(3);
        made.set(Slot::BASE_COLOR, color);
    }
    let size = [60, 40];
    let mut made = [false, true].map(|beside| {
        let mut tracer = stage.tracer(SMALL);
        tracer.begin(&subject, false, &view, size, quality(4), None).unwrap();
        if beside {
            let (other, view) = trials::corridor();
            let plainly = Plainly {
                subject: Arc::new(other),
                view,
                looks: Looks::default(),
            };
            let mut pane = Pane::new(&stage.card, size).unwrap();
            let into = Image::new(&stage.card, size, Format::Color).unwrap();
            tracer.plain(&mut pane, &plainly, None, &into).unwrap();
        }
        finish(&mut tracer);
        light(&mut tracer)
    });
    let [alone, beside] = &mut made;
    assert!(alone == beside, "the light is another");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Scenes that are bad for rays: along a wall, low over a floor, through many boxes in line, thin things. Every ray ends, and meets what
/// is there.
#[test]
fn every_ray_ends_and_meets_what_is_there() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [96, 64];
    for (name, scene) in [
        ("corridor", trials::corridor()),
        ("low sun", trials::low_sun()),
        ("slots", trials::slots(500)),
        ("leaves", trials::leaves(500)),
        ("yard", trials::yard()),
    ] {
        let mut first = None;
        for own_walk in [false, true] {
            let mut tracer = stage.began(Limits { own_walk, ..SMALL }, &scene, size, 2);
            finish(&mut tracer);
            let done = tracer.done();
            println!("{name}, own walk {own_walk}: {done:?}");
            assert_eq!((done.bad, done.capped), (0, 0), "{name}");
            let given = tracer.given().unwrap();
            if let Some(first) = &first {
                assert!(
                    *first == given,
                    "{name}: our own walk meets something else than the ray hardware"
                );
                continue;
            }
            let wrong = Exact::of(&scene.0).wrong(&scene.1, size, &given, first_place);
            first = Some(given);
            assert!(
                wrong.is_empty(),
                "{name}: {} pixels are wrong: {:?}",
                wrong.len(),
                &wrong[..wrong.len().min(5)]
            );
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// Shapes of all kinds, copies and bent ones among them, are met by our own walk where the ray hardware meets them.
#[test]
fn both_ways_of_asking_rays_meet_the_same() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    // number 13 and some others, laid along a curve and bent once more, take a minute alone
    let shapes = chance(100, 40);
    let at = |i: u32| [f64::from(i % 8) * 6.0 - 21.0, f64::from(i / 8) * 6.0 - 12.0, 0.0];
    let places: Vec<_> = (0..40).map(|i| (i, upright(at(i), 1.0))).collect();
    let sun = sun([0.5, -0.4, 0.8], [3.0; 3], 0.5);
    let scene = (
        trials::subject(&shapes, &places, sun),
        look([5.0, -30.0, 25.0], [0.0; 3], 0.5),
    );
    let [one, two] = [false, true].map(|own_walk| {
        let mut tracer = stage.began(Limits { own_walk, ..SMALL }, &scene, [120, 80], 1);
        finish(&mut tracer);
        tracer.given().unwrap()
    });
    let mut seen: Vec<_> = one.iter().map(|g| g.thing).collect();
    seen.sort_unstable();
    seen.dedup();
    assert!(seen.len() > 15, "only {} shapes are in the picture", seen.len());
    let off = meet_else([&one, &two], &scene.1, 80);
    assert!(off < 5, "{off} pixels meet something else");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Far from the middle of a scene everything looks as it does there.
#[test]
fn far_from_the_middle_nothing_changes() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let mut near = None;
    for far in [0.0, 1e3, 1e5] {
        let (mut subject, mut view) = trials::yard();
        for k in 0..2 {
            subject.things.iter_mut().for_each(|thing| thing.place[k][3] += far);
            view.at[k] += far;
        }
        tracer
            .begin(&subject, false, &view, [120, 80], quality(2), None)
            .unwrap();
        finish(&mut tracer);
        let given = tracer.given().unwrap();
        let near = near.get_or_insert_with(|| given.clone());
        let off = near
            .iter()
            .zip(&given)
            .filter(|(a, b)| a.thing != b.thing || (a.depth - b.depth).abs() > 1e-5 * a.depth);
        // beside an edge the last bit decides
        let off = off.count();
        assert!(off < 5, "{far} m away {off} pixels meet something else");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// Through every kind of camera each pixel shows what is there, and as much light arrives as the lens lets through.
#[test]
fn every_kind_of_camera_shows_what_is_there() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [64, 48];
    let (subject, eye) = trials::yard();
    let nothing = Subject {
        sky: [1.0; 3],
        ..Default::default()
    };
    // a dot far ahead, three pixels wide, and up to three times as tall where pixels are wider than they show
    let dot = Subject {
        forms: vec![Arc::new(
            trials::plain(Kind::Dots, &[([0.0; 3], None)], &[[0]]).unwrap(),
        )],
        things: vec![Thing {
            form: 0,
            place: upright(std::array::from_fn(|k| eye.at[k] - 9.0 * eye.axes[2][k]), 0.001),
            material: 0,
            id: 0,
            object: 0,
        }],
        materials: vec![Material::plain([0.5; 3])],
        ..nothing.clone()
    };
    let mut tracer = stage.tracer(SMALL);
    let of = |kind| View { kind, ..eye };
    let bend = Bend {
        round: [0.15, -0.03, 0.01],
        decentre: [0.01, -0.02],
        uneven: [0.05, -0.03],
    };
    let numbers = [0.0, 1.1, 0.0, -0.05, 0.0];
    let pi = std::f64::consts::PI;
    for view in [
        View {
            shift: [0.2, -0.1],
            pixel: 1.5,
            falloff: 1.0,
            bend,
            ..eye
        },
        View {
            clip: [6.0, 9.0],
            ..eye
        },
        of(Projection::Flat { half: 4.0, before: 3.0 }),
        of(Projection::Globe {
            up: [-pi / 2.0, pi / 2.0],
            round: [-pi, pi],
        }),
        of(Projection::CubeFace),
        of(Projection::MirrorBall),
        of(Projection::Fisheye { sees: 3.0 }),
        of(Projection::FisheyeLens { sees: 3.4, long: 0.6 }),
        of(Projection::FisheyeMeasured { sees: 2.0, numbers }),
        of(Projection::Cylinder {
            round: [-pi, pi],
            heights: [-1.0, 0.5],
        }),
    ] {
        tracer.begin(&subject, false, &view, size, quality(1), None).unwrap();
        finish(&mut tracer);
        let given = tracer.given().unwrap();
        let shows = given.iter().filter(|g| g.thing != u32::MAX).count();
        assert!(shows > 200, "{view:?} shows only {shows}");
        let wrong = Exact::of(&subject).wrong(&view, size, &given, first_place);
        assert!(
            wrong.is_empty(),
            "{view:?}: {} pixels are wrong: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
        if view.clip[1] > 9.0 && view.shift == [0.0; 2] {
            tracer.begin(&dot, false, &view, size, quality(1), None).unwrap();
            finish(&mut tracer);
            let many = tracer.given().unwrap().iter().filter(|g| g.thing == 0).count();
            assert!((4..=24).contains(&many), "{view:?} shows a dot in {many} pixels");
        }
        tracer.begin(&nothing, false, &view, size, quality(1), None).unwrap();
        for (i, got) in light(&mut tracer).into_iter().enumerate() {
            let pixel = [i as u32 % size[0], i as u32 / size[0]];
            let wants = view.ray(size, first_place(pixel)).map_or(0.0, |r| r.share);
            assert!(
                (f64::from(got[0]) - wants).abs() < 1e-3,
                "{view:?} {pixel:?}: {got:?}, not {wants}"
            );
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A part of a picture, and what lies around it, is made of the same paths as in the whole one.
#[test]
fn a_part_is_the_same_as_in_the_whole_picture() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (subject, eye) = trials::yard();
    let made = |size, part| {
        let mut tracer = stage.tracer(SMALL);
        let view = View { part, ..eye };
        tracer.begin(&subject, false, &view, size, quality(4), None).unwrap();
        (light(&mut tracer), tracer.given().unwrap())
    };
    let whole = [64, 48];
    let (all, given) = made(whole, None);
    let begin = [20, 11];
    let (part, part_given) = made([24, 16], Some(Part { whole, begin }));
    let (around, around_given) = made([74, 56], Some(Part { whole, begin: [-5, -4] }));
    let mut lit = 0;
    for y in 0..48usize {
        for x in 0..64usize {
            let i = y * 64 + x;
            let wide = (y + 4) * 74 + x + 5;
            assert!(
                around[wide] == all[i] && around_given[wide] == given[i],
                "{x} {y} with more around"
            );
            if (20..44).contains(&x) && (11..27).contains(&y) {
                let small = (y - 11) * 24 + x - 20;
                assert!(
                    part[small] == all[i] && part_given[small] == given[i],
                    "{x} {y} of the part"
                );
                lit += usize::from(all[i] != [0.0; 3]);
            }
        }
    }
    assert!(lit > 200, "{lit}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// What the camera shows begins at its clip start. Where that lies inside of a solid, the solid is seen from inside, where it ends, and so
/// is what is nearer than that. It never becomes a cut face, and never a hole.
#[test]
fn a_clip_start_inside_of_a_solid_shows_it_from_inside() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [64, 48];
    let (yard, eye) = trials::yard();
    // a block of 1 m, whose middle is 5 m away
    let one = |form: Arc<Form>| Subject {
        forms: vec![form],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 0.001),
            material: 0,
            id: 7,
            object: 0,
        }],
        ..yard.clone()
    };
    let blocks = [
        one(Form::all_of(&block([500.0; 3])).remove(0).0),
        one(Arc::new(block_of_triangles([500.0; 3]))),
    ];
    let straight = look([5.0, 0.0, 0.0], [0.0; 3], 0.05);
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        let mut given = |subject: &Subject, view: &View| {
            tracer.begin(subject, false, view, size, quality(1), None).unwrap();
            finish(&mut tracer);
            assert_eq!(tracer.done().bad, 0);
            tracer.given().unwrap()
        };
        for (start, thing, depth) in [(4.0, 7, 4.5), (5.0, 7, 5.5), (5.4, 7, 5.5), (6.0, u32::MAX, 0.0)] {
            let clip = [start, 100.0];
            for one in &blocks {
                let all = given(one, &View { clip, ..straight });
                let off = all.iter().find(|g| g.thing != thing || (g.depth - depth).abs() > 2e-3);
                assert!(
                    off.is_none(),
                    "from {start} m on, own walk {own_walk}: {:?}",
                    off.map(|g| (g.thing, g.depth))
                );
            }
        }
        // a flat view and one through a lens, among many blocks with holes
        for step in 0..8 {
            let clip = [6.0 + 0.7 * f64::from(step), 1000.0];
            let kind = Projection::Flat { half: 4.0, before: 3.0 };
            for view in [View { clip, ..eye }, View { clip, kind, ..eye }] {
                let wrong = Exact::of(&yard).wrong(&view, size, &given(&yard, &view), first_place);
                assert!(
                    wrong.is_empty(),
                    "{view:?}, own walk {own_walk}: {} pixels are wrong: {:?}",
                    wrong.len(),
                    &wrong[..wrong.len().min(5)]
                );
            }
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A picture that went on from its sums on another card is the one that was never stopped.
#[test]
fn a_picture_goes_on_on_another_card() {
    let _alone = alone();
    let stage = made();
    let scene = trials::yard();
    let size = [90, 57];
    let whole = sums(&mut stage.began(SMALL, &scene, size, 6));
    let limits = Limits {
        fixed: Some([900, 200]),
        ..SMALL
    };
    let first = card();
    let mut tracer = Tracer::new(&first, limits).unwrap();
    tracer.ready().unwrap();
    let mut tracer = began(tracer, &scene, size, 6);
    let mut half = None;
    for i in 0..10_000 {
        tracer.work().unwrap();
        if i == 11 {
            tracer.save();
        }
        half = tracer.saved();
        if half.is_some() {
            break;
        }
    }
    let half = half.expect("the sums come down while paths go on");
    let all = u64::from(size[0] * size[1] * 6);
    assert!(
        (1..all).contains(&half.samples()),
        "{} of {all} samples",
        half.samples()
    );
    // what was left on the first card after that is lost with it
    first.lose();
    drop(tracer);
    let mut tracer = stage.tracer(SMALL);
    tracer
        .begin(&scene.0, false, &scene.1, size, quality(6), Some(&half))
        .unwrap();
    assert!(sums(&mut tracer) == whole, "another picture");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Out of time while the sums come down: it is finished only once every path that was begun is in.
#[test]
fn what_is_finished_stays_as_it_is() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let limits = Limits {
        fixed: Some([900, 200]),
        ..SMALL
    };
    let mut tracer = stage.tracer(limits);
    let (subject, view) = trials::yard();
    for later in 1..20 {
        tracer
            .begin(&subject, later > 1, &view, [90, 57], quality(6), None)
            .unwrap();
        (0..12).for_each(|_| tracer.work().unwrap());
        tracer.save();
        (0..later).for_each(|_| tracer.work().unwrap());
        tracer.stop();
        finish(&mut tracer);
        let samples = tracer.done().samples;
        (0..8).for_each(|_| tracer.work().unwrap());
        assert_eq!(tracer.done().samples, samples, "stopped {later} works after a save");
    }
}

/// White things under a white sky can't be told from it: light is neither lost nor made on the way. And what the sun does to a floor can
/// be worked out by hand.
#[test]
fn light_is_neither_lost_nor_made() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (mut subject, view) = trials::yard();
    subject.lamps = vec![];
    subject.sky = [1.0; 3];
    subject
        .materials
        .iter_mut()
        .for_each(|m| *m = Material::plain([1.0; 3]));
    let mut tracer = stage.tracer(SMALL);
    let many = Quality {
        bounces: 60,
        ..quality(32)
    };
    tracer.begin(&subject, false, &view, [48, 32], many, None).unwrap();
    let white = light(&mut tracer);
    let mean = white.iter().map(|p| p[1]).sum::<f32>() / white.len() as f32;
    assert!((mean - 1.0).abs() < 0.003, "{mean}");

    let (floor, own) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
    let mut subject = Subject {
        forms: vec![floor],
        things: vec![Thing {
            form: 0,
            place: within(&upright([0.0; 3], 0.1), &own[0]),
            material: 0,
            id: 7,
            object: 0,
        }],
        materials: vec![Material::plain([0.5, 0.25, 0.0])],
        lamps: vec![sun([0.6, 0.0, 0.8], [2.0; 3], 0.53)],
        sky: [0.3; 3],
        ..Default::default()
    };
    let view = look([0.0, 0.0, 5.0], [0.0, 0.1, 0.0], 0.2);
    tracer
        .begin(&subject, false, &view, [16, 16], quality(4), None)
        .unwrap();
    for p in light(&mut tracer) {
        for (got, color) in p.into_iter().zip([0.5, 0.25, 0.0]) {
            let wants = color * (2.0 * 0.8 / std::f32::consts::PI + 0.3);
            assert!((got - wants).abs() < 0.002, "{got}, not {wants}");
        }
    }
    assert!(
        tracer
            .given()
            .unwrap()
            .iter()
            .all(|g| g.thing == 7 && (g.depth - 4.5).abs() < 0.1)
    );

    // A sun so wide that many paths run into it by themselves: both ways to find it together give its light once, whether a floor is asked
    // or the camera looks into it.
    subject.lamps = vec![sun([0.6, 0.0, 0.8], [2.0; 3], 60.0)];
    let to = [6.0, 0.0, 13.0];
    let mean_of = |tracer: &mut Tracer, view: &View| {
        tracer
            .begin(&subject, false, view, [32, 32], quality(64), None)
            .unwrap();
        let all = light(tracer);
        all.iter().map(|p| p[0]).sum::<f32>() / all.len() as f32
    };
    let mean = mean_of(&mut tracer, &view);
    let wants = 0.5 * (2.0 * 0.8 / std::f32::consts::PI + 0.3);
    assert!((mean - wants).abs() < 0.003, "{mean}, not {wants}");
    let mean = mean_of(&mut tracer, &look([0.0, 0.0, 5.0], to, 0.2));
    let wants = 2.0 / (std::f32::consts::PI * 0.25) + 0.3;
    assert!((mean - wants).abs() < 0.003, "{mean}, not {wants}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// From inside a ball of triangles nothing outside is seen, not between two of them either, on any way that light goes on: no light of
/// the sky comes in. In all sizes, and far from the middle. From outside, in white, it can't be told from a white sky.
#[test]
fn nothing_shines_through_triangles() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        for (size, at, smooth, around) in [
            (1e-3, [0.0; 3], false, 40),
            (1.0, [1000.0, -2000.0, 30.0], true, 9),
            (1e-5, [0.3, 0.2, 0.1], true, 40),
        ] {
            let subject = Subject {
                forms: vec![Arc::new(trials::ball(400.0, around, smooth).unwrap())],
                things: vec![Thing {
                    form: 0,
                    place: upright(at, size),
                    material: 0,
                    id: 0,
                    object: 0,
                }],
                materials: vec![Material::plain([1.0; 3])],
                sky: [1.0; 3],
                ..Default::default()
            };
            let away = |x: f64| [at[0] + x * size, at[1] + 0.3 * x * size, at[2] + 0.1 * x * size];
            let (inside, outside) = (look(at, away(1.0), 3.0), look(away(1500.0), at, 0.2));
            let many = Quality {
                bounces: 40,
                ..quality(4)
            };
            tracer.begin(&subject, false, &inside, [96, 96], many, None).unwrap();
            let shines = light(&mut tracer).iter().filter(|l| l[0] > 0.0).count();
            assert_eq!(shines, 0, "{size}, own walk {own_walk}");
            tracer.begin(&subject, false, &outside, [48, 48], many, None).unwrap();
            let white = light(&mut tracer);
            let mean = white.iter().map(|l| l[0]).sum::<f32>() / white.len() as f32;
            assert!((mean - 1.0).abs() < 1e-3, "{size}, own walk {own_walk}: {mean}");
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A block, from half its sides, made of twelve triangles.
fn block_of_triangles(half: [f32; 3]) -> Form {
    let corner = |i: u32| std::array::from_fn(|k| if i >> k & 1 == 0 { -half[k] } else { half[k] });
    let points: Vec<_> = (0..8).map(|i| (corner(i), None)).collect();
    let sides = [
        [0, 2, 1, 3],
        [4, 5, 6, 7],
        [0, 1, 4, 5],
        [2, 6, 3, 7],
        [0, 4, 2, 6],
        [1, 3, 5, 7],
    ];
    let corners: Vec<_> = sides
        .iter()
        .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*c, *b, *d]])
        .collect();
    trials::plain(Kind::Triangles, &points, &corners).unwrap()
}

/// A block of twelve triangles gives the picture of the block itself: its place, its shadow, and the light it hands on.
#[test]
fn a_block_of_triangles_looks_like_the_block() {
    let mut turn = turn();
    let half = [300.0, 200.0, 250.0];
    let forms = [
        Form::all_of(&block(half)).remove(0).0,
        Arc::new(block_of_triangles(half.map(|x| x as f32))),
    ];
    look_alike(stage(&mut turn), &forms, [120, 80], 1.0, 1e-3, 1.0);
}

/// A point with a size gives the picture of a round shape of that size.
#[test]
fn a_point_with_a_size_looks_like_a_ball() {
    let mut turn = turn();
    // a recipe's own space is so large, whatever it began with
    let radius = 500.0;
    let ball = Form::plain(Kind::Balls, &[Point::ball([0.0; 3], radius)], &[[0]]);
    let forms = [
        Form::all_of(&trials::round(f64::from(radius))).remove(0).0,
        Arc::new(ball.unwrap().unwrap()),
    ];
    // where it curves away a ray that is as wide as its pixel meets a recipe a little earlier
    look_alike(stage(&mut turn), &forms, [72, 48], 0.4, 1e-2, 4.0);
}

/// Things of the second form in a yard look like those of the first. `part`: how many pixels there are, beside those of the block's.
/// `near`: how much farther one may be than the other. `loose`: how many times more than the block's may differ.
fn look_alike(stage: &Stage, forms: &[Arc<Form>; 2], size: [u32; 2], part: f32, near: f32, loose: f32) {
    let (mut subject, view) = trials::yard();
    let pixels = |many: f32| (part * many) as usize;
    let look_of = |change: &dyn Fn(&mut Principled)| {
        let mut p = Principled::default();
        change(&mut p);
        Material::new(Look::Principled(p))
    };
    // Light goes in on one side and out on another, and a shadow goes through what has holes until it comes to something solid. Right at the
    // edge of a recipe a ray is as wide as its pixel, so there it can miss the second face: that many pixels, and so much of the light, differ
    let looks = [
        ("plain", None, 0.35, 300.0, 1e-3),
        (
            "glass",
            Some(look_of(&|p| p.transmission_weight = 1.0)),
            0.35,
            1500.0,
            1e-2,
        ),
        ("holes", Some(look_of(&|p| p.alpha = 0.3)), 0.8, 700.0, 1e-2),
    ];
    let mut tracers = [false, true].map(|own_walk| stage.tracer(Limits { own_walk, ..SMALL }));
    for (name, material, dark, at_edges, much) in looks {
        if let Some(material) = material {
            subject.materials.iter_mut().skip(1).for_each(|m| *m = material.clone());
        }
        let mut by_hardware: Option<Vec<[f32; 3]>> = None;
        for tracer in &mut tracers {
            let mut pictures = vec![];
            for form in forms {
                subject.forms[1] = form.clone();
                tracer.begin(&subject, false, &view, size, quality(16), None).unwrap();
                pictures.push((light(tracer), tracer.given().unwrap()));
            }
            let [(light, given), (other_light, other_given)] = &pictures[..] else {
                unreachable!()
            };
            // each pixel had the same chances in both, so only at edges a path may go another way
            let differs = |a: f32, b: f32| (a - b).abs() > 0.02 * (a + b);
            let many_differ = |light: &[[f32; 3]]| {
                let both = light.iter().zip(other_light);
                both.filter(|(a, b)| differs(a[1], b[1])).count()
            };
            let off = many_differ(light);
            let elsewhere =
                |(a, b): &(&Given, &Given)| a.thing != b.thing || (a.depth - b.depth).abs() > near * a.depth;
            let moved = given.iter().zip(other_given).filter(elsewhere).count();
            let shade = light.iter().filter(|l| l[1] < dark).count();
            let all = |l: &[[f32; 3]]| l.iter().map(|l| l[1]).sum::<f32>();
            let more = all(other_light) / all(light) - 1.0;
            println!(
                "{name}: {off} pixels have other light, {more} more in all, {moved} show something else, {shade} are in shade"
            );
            assert!(
                off < pixels(loose * at_edges)
                    && more.abs() < loose * much
                    && moved < (10.0 * loose) as usize
                    && shade > pixels(100.0),
                "{name}"
            );
            // and it is the same however triangles are found
            let own = many_differ(by_hardware.get_or_insert_with(|| other_light.clone()));
            assert!(own < 10, "{name}: {own} pixels have other light in our own walk");
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// The bevels a step puts on the four upright edges of a block look like the rounds the block can have of itself.
#[test]
fn the_same_picture_whatever_made_a_round() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let half = [300.0, 200.0, 250.0];
    let (mut subject, view) = trials::yard();
    let own = Shape::new(
        ShapeKind::Pulled(Pulled {
            corner: orrastra_field::Bend {
                size: 80.0,
                flat: false,
            },
            ..dice::block(half)
        }),
        &"own".into(),
    );
    let sharp = Shape::new(ShapeKind::Pulled(dice::block(half)), &"sharp".into());
    let twin = Arc::new(Twin::new(&sharp));
    let net = NetMaker::new(&twin);
    let net = net.join((0..net.many()).map(|i| net.piece(i)).collect());
    let upright = net.edges.iter().filter(|e| e.is.at[2].abs() < 1.0);
    let edges: Vec<_> = upright.map(|e| (&e.is.handle, e.is.on, e.is.rest)).collect();
    let want = Bevels {
        size: 80.0,
        flat: false,
        ratio: 1.0,
        held: true,
        follow: false,
    };
    let bevels = twin.bevels(&edges, want).all.into_iter();
    let b: Vec<_> = bevels
        .map(|b| Shape::new(ShapeKind::Bevel(Box::new(b)), &"bevel".into()))
        .collect();
    assert_eq!(b.len(), 4);
    let (how, seam) = (Operation::Subtract, Seam::SHARP);
    let beveled = Shape::new(ShapeKind::Joined { a: sharp, b, how, seam }, &"step".into());
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        let [a, b] = [&own, &beveled].map(|shape| {
            subject.forms[1] = Form::all_of(shape).remove(0).0;
            tracer
                .begin(&subject, false, &view, [120, 80], quality(16), None)
                .unwrap();
            light(&mut tracer)
        });
        let differs = |(a, b): &(&[f32; 3], &[f32; 3])| (a[1] - b[1]).abs() > 0.02 * (a[1] + b[1]);
        let off = a.iter().zip(&b).filter(differs).count();
        println!("{off} pixels have other light");
        assert!(off < 450, "{off} pixels have other light");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// The same for what light goes through and what it comes off: solid glass, clear and frosted, a sheet with holes, thin panes, metal, and
/// all of it one behind the other. And the sun is as bright in a mirror as in the sky.
#[test]
fn glass_and_mirrors_neither_lose_nor_make_light() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let look_of = |change: &dyn Fn(&mut Principled)| {
        let mut p = Principled {
            base_color: [1.0; 3],
            ..Default::default()
        };
        change(&mut p);
        Material::new(Look::Principled(p))
    };
    let glass = |roughness: f32, thin_wall: bool| {
        look_of(&|p| {
            p.transmission_weight = 1.0;
            p.roughness = roughness;
            p.thin_wall = thin_wall;
        })
    };
    let metal = |roughness: f32| {
        look_of(&|p| {
            p.metallic = 1.0;
            p.roughness = roughness;
        })
    };
    let holes = look_of(&|p| p.alpha = 0.5);
    let all = vec![
        glass(0.0, false),
        glass(0.4, false),
        glass(0.0, true),
        glass(0.4, true),
        holes,
        metal(0.4),
    ];
    let (mut subject, _) = trials::plates(all);
    subject.materials[0] = Material::plain([1.0; 3]);
    subject.lamps = vec![];
    subject.sky = [1.0; 3];
    let mut tracer = stage.tracer(SMALL);
    let many = Quality {
        bounces: 63,
        ..quality(32)
    };
    let view = look([3.2, -1.2, 0.3], [0.0, 0.0, 0.0], 0.12);
    tracer.begin(&subject, false, &view, [48, 24], many, None).unwrap();
    let all = light(&mut tracer);
    let mean = all.iter().map(|p| p[1]).sum::<f32>() / all.len() as f32;
    assert!((mean - 1.0).abs() < 0.005, "{mean}");

    // light goes through both faces of a plate and loses a tenth at each, however large it is
    let mut plate = subject.clone();
    plate.things.truncate(2);
    plate.materials[1] = look_of(&|p| {
        p.base_color = [0.0; 3];
        p.specular_ior_level = 0.0;
        p.alpha = 0.1;
    });
    for size in [0.4e-3, 1.0e-3, 5.0e-3] {
        plate.things[1].place = upright([0.0, 0.0, 10.0], size);
        let view = look([0.1, -3.0, 10.2], [0.0, 0.0, 10.0], 0.02);
        tracer.begin(&plate, false, &view, [16, 16], quality(64), None).unwrap();
        let all = light(&mut tracer);
        let mean = all.iter().map(|p| p[1]).sum::<f32>() / all.len() as f32;
        assert!((mean - 0.81).abs() < 0.015, "{mean} through {size}");
    }

    subject.materials.iter_mut().for_each(|m| *m = metal(0.0));
    subject.sky = [0.0; 3];
    subject.lamps = vec![sun([0.0, 0.6, 0.8], [2.0; 3], 20.0)];
    let view = look([0.0, -0.7 - 0.6, -0.24 + 0.8], [0.0, -0.7, -0.24], 0.1);
    tracer
        .begin(&subject, false, &view, [16, 16], quality(16), None)
        .unwrap();
    let wants = 2.0 / (std::f32::consts::PI * 10f32.to_radians().sin().powi(2));
    for p in light(&mut tracer) {
        assert!((p[1] / wants - 1.0).abs() < 0.002, "{}, not {wants}", p[1]);
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// However heavy or wrong a material is, there is a picture, made of numbers, and the works stay cut up.
#[test]
fn no_material_stops_the_engine() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let wrong = |x: f32| {
        Material::new(Look::Principled(Principled {
            base_color: [x; 3],
            roughness: x,
            ior: x,
            metallic: 0.5,
            emission_strength: x,
            thin_film_thickness: x,
            ..Default::default()
        }))
    };
    let mut too_big = Material::plain([0.5; 3]);
    let relief = trials::looks::brushed_steel().reliefs[0].clone();
    too_big.reliefs = vec![relief; 10_000];
    assert!(too_big.wrong().is_some());
    let all = vec![
        trials::looks::heaviest(),
        wrong(f32::NAN),
        wrong(f32::INFINITY),
        wrong(-1.0e30),
        too_big,
    ];
    let mut tracer = stage.began(Limits { fixed: None, ..SMALL }, &trials::plates(all), [96, 24], 4);
    finish(&mut tracer);
    assert_eq!(tracer.done().bad, 0);

    // of nothing it is black, and as many parts as there can be share the light rightly with what goes through and what shines
    let share = 1.0 / 32.0;
    let part = |x: f32| Mixed {
        much: share.into(),
        of: Material::plain([x; 3]),
    };
    let full = Mixture {
        parts: (0..Mixture::PARTS_MOST)
            .map(|k| part(if k < 18 { 0.0 } else { 0.8 }))
            .collect(),
        open: Some((1.0 / 8.0).into()),
        glow: Some((1.0 / 16.0).into()),
        bend: None,
    };
    // what goes through meets the other side from inside, and what that throws back stays in there
    let own = 6.0 * share as f32 * 0.8;
    let inside = (1.0 / 8.0 + 1.0 / 16.0) / (1.0 - own);
    let expects = own + 1.0 / 16.0 + inside / 8.0;
    for (mixture, wants) in [(Mixture::default(), 0.0), (full, expects)] {
        let mut material = Material::plain([0.5; 3]);
        material.mixture = Some(mixture);
        let (floor, own) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
        let subject = Subject {
            forms: vec![floor],
            things: vec![Thing {
                form: 0,
                place: within(&upright([0.0; 3], 0.1), &own[0]),
                material: 0,
                id: 7,
                object: 0,
            }],
            materials: vec![material],
            sky: [1.0; 3],
            ..Default::default()
        };
        let view = look([0.0, 0.0, 5.0], [0.0, 0.1, 0.0], 0.2);
        tracer
            .begin(
                &subject,
                false,
                &view,
                [16, 16],
                Quality {
                    bounces: 12,
                    ..quality(64)
                },
                None,
            )
            .unwrap();
        let all = light(&mut tracer);
        let mean = all.iter().map(|p| p[1]).sum::<f32>() / all.len() as f32;
        assert!((mean - wants).abs() < 0.01, "{mean}, not {wants}");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// There is always a picture to look at, also of nothing.
#[test]
fn a_picture_of_nothing_is_the_sky() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let nothing = Subject {
        sky: [0.25, 0.5, 1.0],
        ..Default::default()
    };
    for own_walk in [false, true] {
        let scene = (nothing.clone(), look([0.0; 3], [1.0, 0.0, 0.0], 0.5));
        let mut tracer = stage.began(Limits { own_walk, ..SMALL }, &scene, [9, 5], 3);
        assert!(light(&mut tracer).iter().all(|p| *p == [0.25, 0.5, 1.0]));
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A ray that starts on a flat plate can't meet that plate again, however thin it is, from how far away and how aslant it is seen. When one
/// does, leaves come out too dark.
#[test]
fn no_ray_meets_the_thin_plate_it_starts_on() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [64, 48];
    let (thin, own) = Form::all_of(&block([400.0, 150.0, 1.0])).remove(0);
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        for (tilt, away) in [
            (0.0, 0.2),
            (0.4, 0.3),
            (1.2, 0.3),
            (1.5, 0.2),
            (0.7, 40.0),
            (1.45, 40.0),
        ] {
            // 12 cm long and 0.3 mm thick, as a leaf is; it lies in the plane that is turned about x
            let (sin, cos) = f64::sin_cos(tilt);
            let place = [[1.0, 0.0, 0.0, 7.0], [0.0, cos, -sin, 3.0], [0.0, sin, cos, 2.0]];
            let scale = |r: [f64; 4]| [r[0] * 1.5e-4, r[1] * 1.5e-4, r[2] * 1.5e-4, r[3]];
            let subject = Subject {
                forms: vec![thin.clone()],
                things: vec![Thing {
                    form: 0,
                    place: within(&place.map(scale), &own[0]),
                    material: 0,
                    id: 0,
                    object: 0,
                }],
                materials: vec![Material::plain([0.8; 3])],
                lamps: vec![sun([0.3, -sin + 0.2 * cos, cos + 0.2 * sin], [1.0; 3], 0.53)],
                sky: [0.0; 3],
                ..Default::default()
            };
            // from above it, so that the side in the sun is the one that is seen
            let eye = [
                7.0 + 0.1 * away,
                3.0 - 0.3 * away * cos - away * sin,
                2.0 - 0.3 * away * sin + away * cos,
            ];
            let view = look(eye, [7.0, 3.0, 2.0], 0.01 / away);
            tracer.begin(&subject, false, &view, size, quality(1), None).unwrap();
            let lit = light(&mut tracer).iter().filter(|l| l[0] > 0.0).count() as u64;
            let hits = tracer.given().unwrap().iter().filter(|g| g.thing == 0).count() as u64;
            assert!(hits == 64 * 48, "tilt {tilt}, from {away} m: {hits}");
            assert_eq!(
                (lit, tracer.done().bounces),
                (hits, hits),
                "tilt {tilt}, from {away} m, own walk {own_walk}"
            );
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// While something moves, orders come much quicker than pictures. Whole pictures come all the same, one after the other.
#[test]
fn the_thread_shows_what_moves() {
    let _alone = alone();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let card = card();
    let _lent = renderer.use_card(&card);
    let (subject, mut view) = trials::yard();
    let subject = Arc::new(subject);
    let mut moves = || {
        view.at[0] += 0.002;
        renderer.render(Order {
            subject: subject.clone(),
            view,
            size: [450, 350],
            quality: quality(1024),
            follows: Follows::Moving,
        })
    };
    moves(); // the programs are made for the first one
    while !matches!(heard.recv_timeout(Duration::from_secs(180)).unwrap(), Heard::Ready(_)) {}
    let one = moves();
    while renderer.newest().is_none_or(|s| s.order != one) {
        heard.recv_timeout(Duration::from_secs(180)).unwrap();
    }
    let long = Duration::from_secs_f32(renderer.newest().unwrap().took).max(Duration::from_millis(200));
    let (began, mut came) = (Instant::now(), vec![one]);
    while began.elapsed() < long * 10 {
        moves();
        std::thread::sleep(Duration::from_millis(16));
        let shown = renderer.newest().unwrap();
        assert!(shown.samples >= 1.0);
        if came.last() != Some(&shown.order) {
            came.push(shown.order);
        }
    }
    assert!(came.len() > 3, "{} pictures in the time of ten", came.len());

    // the first one of a small picture has a sample of each pixel and nothing of the picture before, though many paths fit beside each other
    let pixels = |shown: &Shown| shown.image.read(&mut Turns::new(&card).unwrap()).unwrap();
    let first = |view, samples, follows| {
        let number = renderer.render(Order {
            subject: subject.clone(),
            view,
            size: [32, 24],
            quality: quality(samples),
            follows,
        });
        loop {
            heard.recv_timeout(Duration::from_secs(180)).unwrap();
            let whole = |s: &Shown| s.order == number && (samples > 1 || s.finished);
            if let Some(shown) = renderer.newest().filter(whole) {
                return shown;
            }
        }
    };
    let away = View {
        at: [view.at[0], view.at[1], view.at[2] + 500.0],
        ..view
    };
    let wants = pixels(&first(view, 1, Follows::None));
    let mut seen = 0;
    for _ in 0..20 {
        first(away, 1024, Follows::Moving);
        let shown = first(view, 1024, Follows::Moving);
        if shown.samples == 1.0 {
            assert!(pixels(&shown) == wants);
            seen += 1;
        }
    }
    assert!(seen > 0, "no first picture has one sample of each pixel");
}

/// Glass and the patterns it throws have programs that a driver makes for long. Meanwhile the views go on.
#[test]
fn the_thread_draws_while_programs_are_made() {
    let _alone = alone();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let card = card();
    let _lent = renderer.use_card(&card);
    let (mut subject, view) = trials::yard();
    let order = |subject: &Arc<Subject>| Order {
        subject: subject.clone(),
        view,
        size: [32, 24],
        quality: quality(1),
        follows: Follows::None,
    };
    let said = std::cell::Cell::new(0);
    let next = || match heard.recv_timeout(Duration::from_secs(180)).expect("it does not come") {
        Heard::Failed(_, why) | Heard::NotDrawn(_, _, why) => panic!("{why:#}"),
        Heard::Waits => said.set(said.get() + 1),
        _ => (),
    };
    let plain = Arc::new(subject.clone());
    let draws = |side: f64| {
        let view = View {
            at: [view.at[0] + side, view.at[1], view.at[2]],
            ..view
        };
        let plainly = Plainly {
            subject: plain.clone(),
            view,
            looks: Looks::default(),
        };
        let wanted = Wanted {
            plainly,
            size: [32, 24],
            lit: false,
            calm: false,
        };
        let number = renderer.view(0, Some(wanted));
        while renderer.drawn(0).is_none_or(|d| d.number < number) {
            next();
        }
    };
    let light = |number| renderer.newest().is_some_and(|s| s.order == number && s.samples > 0.0);
    let number = renderer.render(order(&plain));
    while !light(number) {
        next();
    }
    draws(0.0);
    subject.materials[1] = glass::clear(1.5, [1.0; 3]);
    subject.objects = vec![Object {
        throws: true,
        ..Default::default()
    }];
    subject.lamps[0].throws = true;
    let mut times = 0;
    let number = renderer.render(order(&Arc::new(subject)));
    while !light(number) {
        times += 1;
        draws(0.01 * f64::from(times));
    }
    // not how long one of them took: Mesa's driver for no card makes the last part of a program as it first runs, and all waits for that
    println!("{times} views");
    assert!(times > 20, "only {times} views came");
    assert_eq!(said.get(), 1, "it says once that it waits");
}

/// The engine's own thread: a picture comes, a new order takes its place, and after a lost card the same picture goes on, to the same bits
/// as one that was never disturbed. Taking a card away leaves nothing on it.
#[test]
fn the_thread_goes_on_when_the_card_is_lost() {
    let _alone = alone();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let scene = trials::yard();
    let size = [90, 57];
    let order = |samples| Order {
        subject: Arc::new(scene.0.clone()),
        view: scene.1,
        size,
        quality: quality(samples),
        follows: Follows::None,
    };
    let wait = |number: u64| {
        let end = Instant::now() + Duration::from_secs(180);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match heard.recv_timeout(left).expect("it does not come") {
                Heard::Failed(_, why) => panic!("{why:#}"),
                Heard::Shown => {
                    if let Some(shown) = renderer.newest().filter(|s| s.order == number && s.finished) {
                        return shown;
                    }
                }
                _ => {}
            }
        }
    };
    let pixels = |shown: &Shown, card: &Arc<Card>| shown.image.read(&mut Turns::new(card).unwrap()).unwrap();

    let first = card();
    let lent = renderer.use_card(&first);
    let whole = pixels(&wait(renderer.render(order(8))), &first);
    let few = pixels(&wait(renderer.render(order(1))), &first);
    assert!(few != whole);

    // out of time long before all its samples are in, it ends with whole ones
    let mut short = order(1 << 17);
    short.quality.time = Some(Duration::from_millis(300));
    let stopped = wait(renderer.render(short)).samples;
    assert!(stopped > 0.0 && stopped < 1e5, "{stopped}");

    // lost in the middle of it
    let number = renderer.render(order(8));
    while renderer.newest().is_none_or(|s| s.order != number) {
        heard.recv_timeout(Duration::from_secs(180)).unwrap();
    }
    first.lose();
    drop(lent);
    assert_eq!(
        Arc::strong_count(&first),
        1,
        "it still holds something on the lost card"
    );
    drop(first);
    let second = card();
    let lent = renderer.use_card(&second);
    assert!(
        pixels(&wait(number), &second) == whole,
        "another picture after the card was lost"
    );
    drop(renderer);
    drop(lent);
    assert_eq!((second.mistakes(), Arc::strong_count(&second)), (0, 1));
}

/// What the card shows is what `Colors` says of the same light, in every view and for every kind of screen: so a number that is read off, a
/// saved picture and the screen agree.
#[test]
fn the_card_shows_the_colors_that_are_read_off() {
    let mut turn = turn();
    let card = &stage(&mut turn).card;
    let mut turns = Turns::new(card).unwrap();
    // from too dark to see to blinding, one in 20 of a color no screen has, as numbers of 16 bits
    let size = [96, 64];
    let mut bits: Vec<[u16; 4]> = (0..size[0] * size[1])
        .map(|i| {
            let chance = |k: u32| (i * 4 + k).wrapping_mul(2_654_435_761) >> 8;
            let one = |k| {
                let sign = if chance(k) % 20 == 0 { 0x8000 } else { 0 };
                (chance(k) % 0x6000 + 0x0400) as u16 | sign
            };
            [one(0), one(1), one(2), 0x3c00]
        })
        .collect();
    bits[0] = [0x7c00; 4]; // without end
    let from = Image::new(card, size, Format::Light).unwrap();
    let bytes = Buffer::of(card, &bits).unwrap();
    let mut work = turns.begin(std::time::Duration::MAX).unwrap().unwrap();
    work.fill(&from, [0, 0], size, &bytes, 0);
    work.send().unwrap();
    let mut screen = ToScreen::new(card).unwrap();
    let mut asked = vec![];
    for (i, view) in views().iter().enumerate() {
        let plain = Grade {
            view,
            ..Default::default()
        };
        let graded = Grade {
            look: &looks()[i + 1],
            exposure: -1.5,
            gamma: 1.2,
            white: Some([4000.0, 20.0]),
            ..plain.clone()
        };
        asked.push((plain.clone(), Output::Srgb, Check::None));
        asked.push((graded, Output::DisplayP3, Check::None));
        asked.push((plain, Output::Bright(3.0), Check::None));
    }
    asked.push((Grade::default(), Output::Srgb, Check::FalseColor));
    asked.push((Grade::default(), Output::Srgb, Check::Clipping));
    for (grade, output, check) in asked {
        let colors = Colors::new(&grade, output, check, None);
        let into = Image::new(card, size, ToScreen::format(&colors)).unwrap();
        let mut work = turns.begin(std::time::Duration::MAX).unwrap().unwrap();
        screen.draw(&mut work, &colors, &from, &into).unwrap();
        work.send().unwrap();
        let shown = into.read(&mut turns).unwrap();
        let name = format!("{}, {output:?}, {check:?}", grade.view.name);
        let mut off = 0;
        for (i, light) in bits.iter().enumerate() {
            let light = [0, 1, 2].map(|k| from_half(light[k]));
            let at = [i as u32 % size[0], i as u32 / size[0]];
            let wants = colors.of(light, at);
            if into.format() == Format::Light {
                for k in 0..3 {
                    let got = from_half(u16::from_le_bytes([shown[i * 8 + k * 2], shown[i * 8 + k * 2 + 1]]));
                    assert!(
                        (got - wants[k]).abs() < 0.003,
                        "{name}: {light:?} is {got}, not {wants:?}"
                    );
                }
                continue;
            }
            let bytes = colors.bytes(light, at);
            for k in 0..3 {
                let got = shown[i * 4 + k].abs_diff(bytes[k]);
                assert!(got <= 1, "{name}: {light:?} is {}, not {bytes:?}", shown[i * 4 + k]);
                off += usize::from(got);
            }
        }
        // a number that lies on the edge between two steps can fall either way
        assert!(off < bits.len() * 3 / 200, "{name}: {off}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Another exposure or view shows at once, also on a picture that is finished, and not one path begins anew for it. What is read off a
/// pixel is its light, whichever way it is shown.
#[test]
fn the_thread_never_restarts_a_picture_for_exposure_or_view() {
    let _alone = alone();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let made = std::cell::Cell::new(0);
    let next = || {
        let heard = heard.recv_timeout(Duration::from_secs(180));
        match heard.expect("it does not come") {
            Heard::Failed(_, why) => panic!("{why:#}"),
            Heard::Did(done, load, seconds) => {
                made.set(made.get() + done.samples);
                Heard::Did(done, load, seconds)
            }
            heard => heard,
        }
    };
    let card = card();
    let lent = renderer.use_card(&card);
    let nothing = Subject {
        sky: [0.25, 0.5, 0.125],
        ..Default::default()
    };
    let number = renderer.render(Order {
        subject: Arc::new(nothing),
        view: look([0.0; 3], [1.0, 0.0, 0.0], 0.5),
        size: [40, 24],
        quality: quality(4),
        follows: Follows::None,
    });
    let finished = |shown: &Shown| shown.order == number && shown.finished;
    while !renderer.newest().is_some_and(|s| finished(&s)) {
        next();
    }
    for (exposure, output) in [(1.0, Output::Srgb), (2.0, Output::Bright(4.0)), (-1.0, Output::Srgb)] {
        let grade = Grade {
            exposure,
            dither: 0.0,
            ..Default::default()
        };
        let colors = Arc::new(Colors::new(&grade, output, Check::None, None));
        renderer.colors(colors.clone());
        let shown = loop {
            next();
            if let Some(shown) = renderer.newest().filter(|s| Arc::ptr_eq(&s.colors, &colors)) {
                break shown;
            }
        };
        assert!(finished(&shown) && shown.samples == 4.0);
        assert_eq!(shown.image.format(), ToScreen::format(&colors));
        if output == Output::Srgb {
            let pixels = shown.image.read(&mut Turns::new(&card).unwrap()).unwrap();
            let wants = colors.bytes([0.25, 0.5, 0.125], [0, 0]);
            assert!(
                pixels.chunks(4).all(|p| p[..3] == wants),
                "{:?}, not {wants:?}",
                &pixels[..4]
            );
        }
        renderer.read([3, 5], [4, 2]);
        let read = loop {
            if let Heard::Read([3, 5], [4, 2], order, pixels) = next() {
                assert_eq!(order, number);
                break pixels;
            }
        };
        assert_eq!(read.len(), 8);
        assert!(
            read.iter()
                .all(|p| p.light == [0.25, 0.5, 0.125] && p.given.thing == u32::MAX)
        );
    }
    assert_eq!(made.get(), 40 * 24 * 4, "it began anew");
    drop(renderer);
    drop(lent);
    assert_eq!((card.mistakes(), Arc::strong_count(&card)), (0, 1));
}

/// After a rest the subject is still on the card: only the eye has moved, and the first picture comes at once.
#[test]
fn the_thread_does_not_build_everything_anew_after_a_rest() {
    let _alone = alone();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let card = card();
    let lent = renderer.use_card(&card);
    let (subject, mut view) = trials::leaves(50_000);
    let mut first_after = |subject: &Arc<Subject>| {
        view.at[0] += 0.01;
        let began = Instant::now();
        let number = renderer.render(Order {
            subject: subject.clone(),
            view,
            size: [32, 24],
            quality: quality(1),
            follows: Follows::None,
        });
        let mut first = None;
        loop {
            match heard.recv_timeout(Duration::from_secs(180)).unwrap() {
                Heard::Failed(_, why) => panic!("{why:#}"),
                Heard::Shown => {}
                _ => continue,
            }
            if let Some(shown) = renderer.newest().filter(|s| s.order == number) {
                let first = *first.get_or_insert(began.elapsed());
                if shown.finished {
                    return first;
                }
            }
        }
    };
    let held = Arc::new(subject);
    first_after(&held);
    let mut rested = vec![];
    for _ in 0..3 {
        renderer.rest();
        std::thread::sleep(Duration::from_millis(100));
        rested.push(first_after(&held));
    }
    let anew: Vec<_> = (0..3).map(|_| first_after(&Arc::new(Subject::clone(&held)))).collect();
    println!("after a rest {rested:?}, built anew {anew:?}");
    assert!(
        *rested.iter().min().unwrap() * 3 < *anew.iter().min().unwrap(),
        "{rested:?} {anew:?}"
    );
    drop(lent);
}

/// From far away one dot stands for hundreds that lie in its thickness. The cloud is as large as with all of them, and nothing is where
/// none is.
#[test]
fn a_thick_cloud_of_dots_keeps_its_outline() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (many, size) = (10_000, [96, 64]);
    let (mut subject, _) = trials::rows(vec![trials::cloud(many).unwrap()]);
    // as it is, and flat along the way it is looked at
    for flat in [1.0, 0.025] {
        let mut place = upright([0.0; 3], 0.001);
        place[0][0] *= flat;
        // one, and no floor
        subject.things = vec![Thing {
            form: 1,
            place,
            material: 0,
            id: 7,
            object: 0,
        }];
        let half = 0.2;
        let view = look([4.0, 0.0, 0.0], [0.0; 3], half);
        let mut tracer = stage.began(SMALL, &(subject.clone(), view), size, 1);
        finish(&mut tracer);
        let given = tracer.given().unwrap();
        // where each lies on the picture, in pixels; it is 1.5 thick each way
        let dots: Vec<[f64; 2]> = (0..many)
            .map(|i| {
                let mut at: [f64; 3] = std::array::from_fn(|k| 0.5 * trials::some(3 * i + k as u32) - 0.25);
                at[0] *= flat;
                let at = std::array::from_fn(|k| at[k] - view.at[k]);
                let on = |k: usize| orrastra_field::dot(at, view.axes[k]);
                let pixel = f64::from(size[1]) / 2.0 / half / -on(2);
                [
                    f64::from(size[0]) / 2.0 + on(0) * pixel,
                    f64::from(size[1]) / 2.0 - on(1) * pixel,
                ]
            })
            .collect();
        let (mut ours, mut all) = (0, 0);
        for (i, given) in given.iter().enumerate() {
            let [x, y] = [i as u32 % size[0], i as u32 / size[0]].map(|x| f64::from(x) + 0.5);
            let off = dots.iter().map(|d| (d[0] - x).hypot(d[1] - y)).fold(f64::MAX, f64::min);
            ours += u32::from(given.thing == 7);
            all += u32::from(off < 1.5);
            // a ray goes through any place of its pixel
            assert!(
                given.thing != 7 || off < 1.5 + 0.8,
                "a dot at {x}, {y}, {off} pixels from the next"
            );
        }
        println!("{ours} pixels of {all}");
        assert!(
            all > 100 && f64::from(ours) > 0.9 * f64::from(all),
            "{ours} pixels of {all}, {flat} as deep"
        );
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// Seen from a few millimeters away, the ray hardware's own numbers for how far a triangle is may be rough. Ours count. A pixel may still show the
/// neighbor of a triangle, at the side they share.
#[test]
fn a_tiny_thing_is_as_far_as_it_is() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (mut subject, _) = trials::rows(vec![trials::ball(300.0, 40, false).unwrap()]);
    // 3 mm wide, and 30 m from where the card counts from
    subject.things = vec![Thing {
        form: 1,
        place: upright([30.0, -21.0, 4.0], 5e-6),
        material: 0,
        id: 7,
        object: 0,
    }];
    let scene = (subject, look([30.006, -20.997, 4.002], [30.0, -21.0, 4.0], 0.3));
    let depths = [false, true].map(|own_walk| {
        let mut tracer = stage.began(Limits { own_walk, ..SMALL }, &scene, [96, 64], 1);
        finish(&mut tracer);
        let given = tracer.given().unwrap();
        given.iter().map(|g| g.depth).collect::<Vec<_>>()
    });
    let there = depths[0].iter().filter(|d| **d > 0.0).count();
    let pairs = depths[0].iter().zip(&depths[1]);
    let off = pairs.filter(|(a, b)| (*a - *b).abs() > 1e-5 * **a).count();
    println!("{off} of {there}");
    assert!(
        there > 1000 && off < 10,
        "{off} of {there} are elsewhere in our own walk"
    );
    assert_eq!(stage.card.mistakes(), 0);
}

/// What a pixel shows is found in another picture where that has it, far from the origin too, and not when its form is another one or
/// something came before it.
#[test]
fn what_a_pixel_shows_is_found_in_another_picture() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    // turned about its Z
    let place = |at: [f64; 3], angle: f64, size: f64| -> Rows {
        let (s, c) = angle.sin_cos();
        [
            [c * size, -s * size, 0.0, 3000.0 + at[0]],
            [s * size, c * size, 0.0, at[1]],
            [0.0, 0.0, size, at[2]],
        ]
    };
    let floor = trials::block([500.0, 500.0, 5.0]);
    let brick = |hole| trials::cut(trials::block([300.0, 200.0, 300.0]), vec![trials::hole(hole, 300.0)]);
    let eye = |at: [f64; 3]| trials::look([3000.0 + at[0], at[1], at[2]], [3000.0, 0.0, 0.0], 0.45);
    let shapes = [floor, brick(120.0), brick(120.0)];
    let still = (0, place([0.0, 0.0, -0.1], 0.0, 0.02));
    let others = |k: f64| {
        [
            still,
            (1, place([-1.0 + 0.3 * k, 0.0, 0.3], 0.4 * k, 0.001)),
            (2, place([1.0, -0.5, 0.3], 0.0, 0.001)),
        ]
    };
    let now = trials::subject(&shapes, &others(0.0), trials::NOON);
    let then = trials::subject(
        &[shapes[0].clone(), shapes[1].clone(), brick(90.0)],
        &others(1.0),
        trials::NOON,
    );
    // made anew, and still known for the same, but for the last
    let known = then.places(Some(&now));
    let same = |i: usize| Arc::ptr_eq(&known.forms[i], &now.forms[i]);
    assert!(same(0) && same(1) && !same(2));
    let size = [96, 64];
    let views = [eye([3.0, -4.0, 2.5]), eye([3.4, -3.8, 2.4])];
    let given = [(&now, &views[0]), (&then, &views[1])].map(|(subject, view)| {
        let mut tracer = stage.tracer(SMALL);
        tracer.begin(subject, false, view, size, quality(1), None).unwrap();
        finish(&mut tracer);
        tracer.given().unwrap()
    });
    let there = [0, 1].map(|i| Buffer::of(&stage.card, &given[i]).unwrap());
    let sight = |i: usize, subject| Sight {
        view: &views[i],
        size,
        subject,
        given: &there[i],
    };
    let into = Buffer::new(&stage.card, u64::from(size[0] * size[1]) * 8, Memory::Card).unwrap();
    let mut finder = Finder::new(&stage.card).unwrap();
    let went = finder.find(&sight(0, &now), &sight(1, &known), &into, &mut || Ok(true));
    assert!(went.unwrap());
    // the card may still be at it
    let here = Buffer::new(&stage.card, into.bytes(), Memory::Read).unwrap();
    let mut turns = Turns::new(&stage.card).unwrap();
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    work.copy(&into, 0, &here, 0, into.bytes());
    work.send().unwrap();
    turns.finish().unwrap();
    let axis = |view: &View| view.axes[2].map(|x| -x);
    let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f64>();
    let (mut found, mut all) = ([0; 3], [0; 3]);
    for (i, to) in here.read::<[f32; 2]>().into_iter().enumerate() {
        let pixel = [i as u32 % size[0], i as u32 / size[0]];
        let g = &given[0][i];
        if g.thing == u32::MAX {
            assert!(to[0] < 0.0);
            continue;
        }
        let thing = g.thing as usize;
        all[thing] += 1;
        if to[0] < 0.0 {
            continue;
        }
        found[thing] += 1;
        let inside = [g.rough_shift >> 16 & 255, g.rough_shift >> 24].map(|x| f64::from(x) / 255.0);
        let ray = views[0]
            .ray(size, [0, 1].map(|k| f64::from(pixel[k]) + inside[k]))
            .unwrap();
        let along = f64::from(g.depth) / dot(ray.way, axis(&views[0]));
        let p: [f64; 3] = std::array::from_fn(|k| ray.from[k] + ray.way[k] * along);
        let (from, to_place) = (others(0.0)[thing].1, others(1.0)[thing].1);
        // into the thing's own space, whose axes have one length, and out of it there
        let scale = (0..3).map(|k| from[k][2] * from[k][2]).sum::<f64>();
        let own = [0, 1, 2].map(|c| (0..3).map(|k| from[k][c] * (p[k] - from[k][3])).sum::<f64>() / scale);
        let p = to_place.map(|row| (0..3).map(|k| row[k] * own[k]).sum::<f64>() + row[3]);
        let on = [0, 1].map(|k| f64::from(to[k]) + inside[k] - 0.5);
        let ray = views[1].ray(size, on).unwrap();
        let off: [f64; 3] = std::array::from_fn(|k| p[k] - ray.from[k]);
        let long = dot(off, ray.way);
        let beside = (dot(off, off) - long * long).max(0.0).sqrt() / long;
        // half the picture's height is 32 pixels; what is told of a place in the pixel is as coarse as 1 / 255
        assert!(beside < 0.01 * 0.45 / 32.0, "{pixel:?} of {thing}: {beside}");
    }
    println!("{found:?} of {all:?}");
    assert!(found[0] * 10 > all[0] * 7 && found[0] < all[0]); // the brick stands before some of it
    assert!(found[1] * 10 > all[1] * 7 && all[2] > 50 && found[2] == 0);
    assert_eq!(stage.card.mistakes(), 0);
}
