// SPDX-License-Identifier: GPL-3.0-or-later
//! What each pixel sees first, for plain views. The programs of light are not made for this.

#[allow(dead_code)]
#[path = "../../field/tests/dice/mod.rs"]
mod dice;
#[allow(dead_code)]
#[path = "../../field/tests/edges/mod.rs"]
mod edges;
mod exact;

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytemuck::Zeroable;
use orrastra_field::nurbs::{Surface, end_knots};
use orrastra_field::{Gauge, Shape, ShapeKind};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_render::trials::{self, look, upright};
use orrastra_render::{
    Cavity, Crowd, CrowdPlaced, Form, Given, Kind, Lamp, LampKind, Limits, Look, Looks, MATCAPS, Material, Pane, Part,
    Plainly, Point, Principled, Projection, Renderer, Seen, Shine, Subject, Thing, Tracer, View, Wanted,
};

use exact::Exact;

const NOTHING: u32 = u32::MAX;

/// As deep as [`Exact`] asks for it: along the way the camera looks.
fn given(view: &View, size: [u32; 2], seen: &[Seen]) -> Vec<Given> {
    let deep = |(i, seen): (usize, &Seen)| {
        let place = middle([i as u32 % size[0], i as u32 / size[0]]);
        let ray = view.ray(size, place).unwrap();
        let ahead = -(0..3).map(|k| ray.way[k] * view.axes[2][k]).sum::<f64>();
        let before = match view.kind {
            Projection::Flat { before, .. } => before,
            _ => 0.0,
        };
        Given {
            depth: if seen.id == NOTHING {
                0.0
            } else {
                (f64::from(seen.far) * ahead - before) as f32
            },
            thing: seen.id,
            ..Given::zeroed()
        }
    };
    seen.iter().enumerate().map(deep).collect()
}

fn middle(pixel: [u32; 2]) -> [f64; 2] {
    std::array::from_fn(|k| f64::from(pixel[k]) + 0.5)
}

const DAY: Lamp = Lamp::new(
    [3.0; 3],
    LampKind::Sun {
        to: [0.5, -0.4, 0.8],
        wide: 0.5,
    },
);

/// The same with all of its things but every third in crowds, each in a space of its own that is turned, scaled and elsewhere.
fn crowded(subject: &Subject) -> Subject {
    let (mut things, mut inside) = (vec![], [vec![], vec![]]);
    for (i, thing) in subject.things.iter().enumerate() {
        match i % 3 {
            2 => things.push(*thing),
            k => inside[k].push(*thing),
        }
    }
    let materials: Vec<u32> = (0..subject.materials.len() as u32).rev().collect();
    let last = materials.len() as u32 - 1;
    let crowd = |(i, inside): (usize, Vec<Thing>)| {
        let (size, (sin, cos)) = (0.3 + 2.0 * i as f64, (0.7 + i as f64).sin_cos());
        let at = [40.0, -7.0 * i as f64, 3.0];
        let turn = [
            [cos, 0.0, sin],
            [-sin * 0.6, 0.8, cos * 0.6],
            [-sin * 0.8, -0.6, cos * 0.8],
        ];
        let place: [[f64; 4]; 3] = std::array::from_fn(|r| {
            let [x, y, z] = turn[r].map(|x| x * size);
            [x, y, z, at[r]]
        });
        let back: [[f64; 4]; 3] = std::array::from_fn(|r| {
            let [x, y, z] = [0, 1, 2].map(|c| turn[c][r] / size);
            [x, y, z, -(x * at[0] + y * at[1] + z * at[2])]
        });
        // the lowest numbers are the crowd's, and the rest its things'
        let [id, object] = [|t: &Thing| t.id, |t: &Thing| t.object].map(|of| inside.iter().map(of).min().unwrap_or(0));
        let thing = |thing: &Thing| Thing {
            place: trials::within(&back, &thing.place),
            material: last - thing.material,
            id: thing.id - id,
            object: thing.object - object,
            ..*thing
        };
        let things = inside.iter().map(thing).collect();
        CrowdPlaced {
            crowd: Arc::new(Crowd {
                forms: subject.forms.clone(),
                things,
            }),
            place,
            materials: materials.clone(),
            id,
            object,
        }
    };
    Subject {
        things,
        crowds: inside.into_iter().enumerate().map(crowd).collect(),
        ..subject.clone()
    }
}

/// Meshes and shapes of several colors look the same in crowds as alone: from outside, looked through, and with what is picked marked. A
/// crowd that moves as a whole, or has something move beside it, doesn't go to the card again.
#[test]
fn a_crowd_looks_like_its_things() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let (mut subject, view) = trials::leaves(1200);
    let ball = trials::ball(1.0, 24, true).unwrap();
    subject.forms.push(Arc::new(ball));
    let colors = [[0.9, 0.2, 0.1], [0.1, 0.7, 0.3], [0.2, 0.3, 0.9]];
    subject.materials = colors.map(Material::plain).to_vec();
    for (i, thing) in (0..).zip(&mut subject.things) {
        (thing.form, thing.material, thing.id) = (u32::from(i % 2 == 0), i % 3, i);
        if thing.form == 1 {
            let at = thing.place.map(|row| row[3]);
            let size = 0.1 + 0.1 * trials::some(i);
            thing.place = upright(at, size);
            thing.place[1][1] *= 0.5; // flat ones, whose facing is not simply turned
        }
    }
    let (alone, mut in_crowds) = (Arc::new(subject.clone()), crowded(&subject));
    let crowds = Arc::new(in_crowds.clone());
    // the first crowd is picked, and some of what is alone
    let is_picked = |id: u32| [true, false, id < 300][id as usize % 3];
    let marked = |subject: &Subject| {
        let mut marked = subject.clone();
        marked.things.retain(|t| is_picked(t.id));
        marked.crowds.truncate(1);
        Some(Arc::new(marked))
    };
    let by_id = (0..1200).map(|i| Looks::tint([0, 1, 2].map(|k| trials::some(3 * i + k) as f32), is_picked(i), false));
    let by_material = colors.map(|color| Looks::tint(color, false, false));
    let looks = Looks {
        tints: by_id.clone().collect(),
        ..Looks::default()
    };
    for (name, looks) in [
        ("solid", looks.clone()),
        (
            "x-ray",
            Looks {
                clear: Some(0.5),
                ..looks.clone()
            },
        ),
        (
            "edges, colors of materials",
            Looks {
                tints: by_id.chain(by_material).collect(),
                tones: 3,
                wires: Some(0.8),
                ..looks
            },
        ),
    ] {
        let [one, other] = [&alone, &crowds].map(|subject| {
            let looks = Looks {
                marked: (name != "x-ray").then(|| marked(subject)).flatten(),
                ..looks.clone()
            };
            plain(&mut tracer, &card, subject, view, looks, false)
        });
        let pairs = one.as_chunks::<4>().0.iter().zip(other.as_chunks::<4>().0);
        let off = pairs.filter(|(a, b)| (0..4).any(|k| a[k].abs_diff(b[k]) > 12)).count();
        println!("{name}: {off} pixels differ");
        assert!(off < 60, "{name}: {off} pixels differ");
    }

    in_crowds.crowds[0].place[2][3] += 1.0;
    in_crowds.things[0].place[2][3] += 1.0;
    let moved = Arc::new(in_crowds);
    let (before, size) = (tracer.memory()[2], moved.things.len() as u64 * 72);
    plain(&mut tracer, &card, &moved, view, Looks::default(), false);
    let after = tracer.memory()[2];
    assert!(after < before + 2 * size, "{before} bytes, then {after}");
    assert_eq!(card.mistakes(), 0);
}

/// A block with a hole that is a little wider: four posts are left, with upright edges of nearly no thickness.
fn knife_edges() -> (Subject, View) {
    let shape = trials::cut(trials::block([0.5; 3]), vec![trials::hole(0.506, 0.5)]);
    let subject = trials::subject(&[shape], &[(0, upright([0.0; 3], 1.0))], DAY);
    (subject, look([2.2, -1.8, 1.4], [0.0; 3], 0.3))
}

/// Every pixel sees what is there, by both walks, also where one go is not enough for a ray.
#[test]
fn every_pixel_sees_what_is_there() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracers = [false, true].map(|own_walk| {
        Tracer::new(
            &card,
            Limits {
                own_walk,
                ..Limits::default()
            },
        )
        .unwrap()
    });
    let size = [150, 100];
    let mut panes = [0; 4].map(|_| Pane::new(&card, size).unwrap());
    let flat = |half: f64, (subject, mut view): (Subject, View)| {
        view.kind = Projection::Flat { half, before: 500.0 };
        view.clip[0] = -500.0;
        (subject, view)
    };
    for (name, (subject, view)) in [
        ("corridor", trials::corridor()),
        ("low sun", trials::low_sun()),
        ("slots", trials::slots(500)),
        ("leaves", trials::leaves(500)),
        ("yard", trials::yard()),
        ("knife edges", knife_edges()),
        ("yard, flat", flat(6.0, trials::yard())),
        ("slots, flat", flat(1.0, trials::slots(500))),
    ] {
        let subject = Arc::new(subject);
        let in_crowds = Arc::new(crowded(&subject));
        let mut panes = panes.iter_mut();
        let seen = tracers.each_mut().map(|tracer| {
            [&subject, &in_crowds].map(|subject| {
                let pane = panes.next().unwrap();
                tracer.see(pane, subject, &view, None).unwrap();
                tracer.seen(pane).unwrap()
            })
        });
        let seen = seen.as_flattened();
        let things = seen[0].iter().filter(|s| s.id != NOTHING).count();
        println!("{name}: {things} pixels see a thing");
        assert!(things > 300, "{name}: {things}");
        for seen in seen {
            let given = given(&view, size, seen);
            let wrong = Exact::of(&subject).wrong(&view, size, &given, middle);
            assert!(
                wrong.is_empty(),
                "{name}: {} pixels: {:?}",
                wrong.len(),
                &wrong[..wrong.len().min(5)]
            );
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// A ball has shade in a plain view. Once it was drawn as lines are, in one pale color.
#[test]
fn a_ball_is_round_in_a_plain_view() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let size = [60, 40];
    let mut pane = Pane::new(&card, size).unwrap();
    let (mut subject, view) = trials::yard();
    let ball = Form::plain(Kind::Balls, &[Point::ball([0.0; 3], 300.0)], &[[0]]);
    subject.forms[1] = Arc::new(ball.unwrap().unwrap());
    tracer.see(&mut pane, &Arc::new(subject), &view, None).unwrap();
    let seen = tracer.seen(&pane).unwrap();
    let balls: Vec<_> = seen.iter().filter(|s| s.id != NOTHING && s.id != 0).collect();
    assert!(balls.len() > 50, "{}", balls.len());
    assert!(balls.iter().all(|s| s.step & 1 << 31 == 0), "`WIRE` in studio.slang");
    assert_eq!(card.mistakes(), 0);
}

/// Beside glass and bevels a smooth surface that came later was not seen: the programs for bevels alone stayed.
#[test]
fn what_comes_later_is_seen() {
    let card = Arc::new(Card::open(None).unwrap());
    let plate = edges::cube([0.0; 3], [0.6, 0.5, 0.2], "plate");
    let edge = ([0.0, -0.5, 0.2], [0.0, -1.2, 1.0]);
    let (beveled, _) = edges::beveled(&plate, &[edge], edges::round(0.05), "bevel");
    let torus = dice::shape(ShapeKind::Surface(Surface::torus(0.5, 0.2)));
    let shapes = [beveled, trials::round(0.3), torus];
    let things = [-1.0, 0.0, 1.1].map(|x| upright([x, 0.0, 0.0], 1.0));
    let things: Vec<_> = (0..).zip(things).collect();
    let (view, size) = (look([0.5, -5.0, 3.0], [0.0; 3], 0.5), [150, 100]);
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    for many in [2, 3] {
        let mut subject = trials::subject(&shapes[..many], &things[..many], DAY);
        let glass = Principled {
            transmission_weight: 1.0,
            ..Principled::default()
        };
        subject.materials[1] = Material::new(Look::Principled(glass));
        let mut pane = Pane::new(&card, size).unwrap();
        tracer.see(&mut pane, &Arc::new(subject), &view, None).unwrap();
        let seen = tracer.seen(&pane).unwrap();
        let each: Vec<_> = (0..many as u32)
            .map(|id| seen.iter().filter(|s| s.id == id).count())
            .collect();
        assert!(each.iter().all(|pixels| *pixels > 50), "{each:?}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Smooth surfaces as well, also one of many pieces, for which there are programs of their own.
#[test]
fn smooth_surfaces_are_seen() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut sheet = Surface::sheet([2.0; 2], [7, 7]);
    for (i, p) in sheet.points.iter_mut().enumerate() {
        p[2] = [0.3, -0.2, 0.1, -0.3, 0.25][i % 5];
    }
    sheet.order = [2, 3];
    sheet.knots = [2, 3].map(|order| end_knots(7, order));
    sheet.thickness = 0.02;
    let shapes = [Surface::torus(0.8, 0.3), sheet].map(|s| dice::shape(ShapeKind::Surface(s)));
    let places = [[-1.2, 0.0, 0.0], [1.2, 0.0, 0.0]];
    let things = [0, 1].map(|i| (i as u32, upright(places[i], 1.0)));
    let subject = Arc::new(trials::subject(&shapes, &things, DAY));
    let (view, size) = (look([0.5, -5.0, 3.0], [0.0; 3], 0.5), [150, 100]);

    // small steps along each ray, never further than the nearest surface is
    let gauges = shapes.each_ref().map(Gauge::new);
    let first = |pixel: usize| {
        let ray = view
            .ray(size, middle([pixel as u32 % size[0], pixel as u32 / size[0]]))
            .unwrap();
        let mut probes = gauges.each_ref().map(Gauge::probe);
        let mut far = ray.near;
        while far < 12.0 {
            let away = [0, 1].map(|i| {
                let at = std::array::from_fn(|k| ray.from[k] + far * ray.way[k] - places[i][k]);
                probes[i].value(at)
            });
            if let Some(met) = away.iter().position(|a| *a < 1e-4) {
                return (met as u32, far);
            }
            far += away[0].min(away[1]) * 0.9;
        }
        (NOTHING, far)
    };
    let there: Vec<_> = (0..(size[0] * size[1]) as usize).map(first).collect();
    for id in [0, 1] {
        let many = there.iter().filter(|t| t.0 == id).count();
        assert!(many > 300, "{id}: {many}");
    }
    for own_walk in [false, true] {
        let limits = Limits {
            own_walk,
            ..Limits::default()
        };
        let mut pane = Pane::new(&card, size).unwrap();
        let mut tracer = Tracer::new(&card, limits).unwrap();
        tracer.see(&mut pane, &subject, &view, None).unwrap();
        let seen = tracer.seen(&pane).unwrap();
        let mut probes = gauges.each_ref().map(Gauge::probe);
        let wrong = |(pixel, seen): (usize, &Seen)| {
            let (id, far) = there[pixel];
            if seen.id == NOTHING {
                return id != NOTHING;
            }
            // right on the surface of what it names, to the tenth of a pixel that a ray may end before it, and nothing lies before it
            let place = middle([pixel as u32 % size[0], pixel as u32 / size[0]]);
            let (ray, i) = (view.ray(size, place).unwrap(), seen.id as usize);
            let met = f64::from(seen.far);
            let at = std::array::from_fn(|k| ray.from[k] + met * ray.way[k] - places[i][k]);
            let pixel = met * 2.0 * 0.5 / f64::from(size[1]);
            probes[i].value(at).abs() > 0.15 * pixel || met > far + 0.15 * pixel
        };
        let wrong = seen.iter().enumerate().map(wrong).filter(|w| *w).count();
        println!("{wrong} wrong");
        assert!(wrong < 5, "{wrong} pixels see something else, own walk: {own_walk}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Pixels go through empty space in blocks. Where those lie changes nothing, whatever the shapes are like: a part of the picture that begins
/// elsewhere has other blocks and the same pixels.
#[test]
fn blocks_of_pixels_pass_nothing() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let is_small = |shape: &Arc<Shape>| {
        let [low, high] = Gauge::new(shape).whole();
        (0..3).all(|k| low[k] > -5.0 && high[k] < 5.0)
    };
    let shapes = (100..).map(|i| dice::Dice(i).recipe(2)).filter(is_small);
    let shapes: Vec<_> = shapes.take(40).collect();
    let at = |i: u32| [f64::from(i % 8) * 6.0 - 21.0, f64::from(i / 8) * 6.0 - 12.0, 0.0];
    let places: Vec<_> = (0..40)
        .map(|i| (i, upright(at(i), 0.5 + f64::from(i % 5) * 0.4)))
        .collect();
    let subject = Arc::new(trials::subject(&shapes, &places, DAY));
    let whole = [200, 140];
    for eye in [[5.0, -30.0, 25.0], [-14.0, -14.0, 2.0]] {
        let mut view = look(eye, [0.0; 3], 0.5);
        let mut pane = Pane::new(&card, whole).unwrap();
        tracer.see(&mut pane, &subject, &view, None).unwrap();
        let all = tracer.seen(&pane).unwrap();
        for begin in [[5, 11], [9, 3]] {
            view.part = Some(Part { whole, begin });
            let size = [180, 120];
            let mut pane = Pane::new(&card, size).unwrap();
            tracer.see(&mut pane, &subject, &view, None).unwrap();
            let part = tracer.seen(&pane).unwrap();
            let other = part.iter().enumerate().filter(|(i, seen)| {
                let [x, y] = [*i as i32 % 180 + begin[0], *i as i32 / 180 + begin[1]];
                let there = all[(y * 200 + x) as usize];
                there.id != seen.id || (there.far - seen.far).abs() > 2e-3 + 1e-3 * there.far
            });
            let other = other.count();
            // a march that begins elsewhere ends a hair elsewhere, so an edge may fall on the pixel beside it
            assert!(other < 12, "{other} pixels see something else");
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// A cut in a part of 500 that is dragged without a stop: no picture lacks any of the others, and the dragged one is where the hand is.
#[test]
fn a_part_keeps_all_its_cuts_while_one_is_dragged() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let (size, half) = ([300, 300], 1.1);
    let mut view = look([0.0, 0.001, 5.0], [0.0; 3], half);
    view.axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    (view.kind, view.clip[0]) = (Projection::Flat { half, before: 0.0 }, 0.0);
    let mut pane = Pane::new(&card, size).unwrap();
    for step in 0..12 {
        let moved = f64::from(step) * -0.03;
        let part = trials::part(500, moved);
        let subject = trials::subject(&[part], &[(0, upright([0.0; 3], 1.0))], DAY);
        tracer.see(&mut pane, &Arc::new(subject), &view, None).unwrap();
        let seen = tracer.seen(&pane).unwrap();
        let apart = 2.0 / 23.0;
        let closed = (0..500).filter(|i| {
            let [x, y] = [i % 23, i / 23].map(|k| (f64::from(k) + 0.5) * apart - 1.0);
            let x = if *i == 499 { x + moved } else { x };
            let [x, y] = [x, 0.001 - y].map(|a| ((a / half + 1.0) * 150.0) as usize);
            seen[y * 300 + x].id != NOTHING
        });
        assert_eq!(closed.collect::<Vec<_>>(), [0_i32; 0], "step {step}");
        assert!(
            seen.iter().filter(|s| s.id != NOTHING).count() > 30_000,
            "the plate is there"
        );
    }
    assert_eq!(card.mistakes(), 0);
}

/// Each work that a card is handed alone costs time of its own, on one that saves power more than a plain box does. With 52 of them for a
/// picture, a dragged box had 40 pictures a second on an RTX 4090. What stands beside it is not made ready anew: that alone is many works.
#[test]
fn a_dragged_box_is_few_works() {
    let card = Arc::new(Card::open(None).unwrap());
    // a card that is quick enough for all rows of a picture in one work
    let limits = Limits {
        work: 1e6,
        ..Limits::default()
    };
    let mut tracer = Tracer::new(&card, limits).unwrap();
    let (view, size) = (look([3.0, -4.0, 2.0], [0.0; 3], 0.5), [320, 1200]);
    let mut pane = Pane::new(&card, size).unwrap();
    let into = Image::new(&card, size, Format::Color).unwrap();
    let beside = trials::subject(&[trials::part(100, 0.0)], &[(0, upright([0.0; 3], 1.0))], DAY).forms[0].clone();
    let (mut before, mut few) = (0, u64::MAX);
    for step in 0..12 {
        let solid = trials::block([0.5 + 0.01 * f64::from(step), 0.5, 0.5]);
        let places = [(0, upright([0.0; 3], 1.0)), (1, upright([2.5, 2.5, 0.0], 1.0))];
        let mut subject = trials::subject(&[solid], &places[..1], DAY);
        let marked = Arc::new(subject.clone());
        subject.forms.push(beside.clone());
        subject.things.push(Thing {
            form: 1,
            place: places[1].1,
            id: 1,
            ..subject.things[0]
        });
        let subject = Arc::new(subject);
        let looks = Looks {
            marked: Some(marked),
            ..Looks::default()
        };
        let plainly = Plainly { subject, view, looks };
        tracer.plain(&mut pane, &plainly, None, &into).unwrap();
        let sent = card.works().unwrap()[0];
        // the first ones learn how quick it is
        few = few.min(sent - before);
        before = sent;
    }
    assert!(few <= 2, "{few} works for a picture");
    assert_eq!(card.mistakes(), 0);
}

/// Where all that is there is picked it is traced once and not twice, and the picture is the same.
#[test]
fn all_picked_looks_as_it_did() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let (yard, view) = trials::yard();
    let tint = |i| Looks::tint([0.5; 3], i > 0, i > 0);
    let tints: Arc<[u32]> = (0..yard.things.len()).map(tint).collect();
    // one more behind the eye, which nobody sees
    let mut more = yard.clone();
    let behind: [f64; 3] = std::array::from_fn(|k| view.at[k] + 40.0 * view.axes[2][k]);
    more.things.push(Thing {
        place: upright(behind, 0.1),
        ..more.things[0]
    });
    let yard = Arc::new(yard);
    let [all, more] = [yard.clone(), Arc::new(more)].map(|marked| {
        let looks = Looks {
            marked: Some(marked),
            tints: tints.clone(),
            hover: Some(0),
            ..Looks::default()
        };
        plain(&mut tracer, &card, &yard, view, looks, false)
    });
    let none = Looks {
        tints,
        hover: Some(0),
        ..Looks::default()
    };
    assert!(all == more, "what is picked looks another way");
    assert!(
        all != plain(&mut tracer, &card, &yard, view, none, false),
        "no line is around what a click would pick"
    );
    assert_eq!(card.mistakes(), 0);
}

/// A plain view goes to the card at once, without waiting to hear whether rays are left. It sees what one sees that asks after each step,
/// whatever it showed before, also where some rays take long.
#[test]
fn what_goes_at_once_sees_the_same() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let size = [240, 160];
    let [mut pane, mut asks] = [(); 2].map(|()| Pane::new(&card, size).unwrap());
    let into = Image::new(&card, size, Format::Color).unwrap();
    let (yard, mut view) = trials::yard();
    let place = [(0, upright([0.0; 3], 1.0))];
    let parts = [1, 40, 60, 500].map(|cuts| trials::subject(&[trials::part(cuts, 0.0)], &place, DAY));
    let posts = knife_edges();
    let near = look([0.9, -1.2, 0.5], [0.0; 3], 0.4);
    for (i, subject) in parts.into_iter().chain([yard, posts.0]).enumerate() {
        let subject = Arc::new(subject);
        for from in [near, posts.1, view] {
            let plainly = Plainly {
                subject: subject.clone(),
                view: from,
                looks: Looks {
                    marked: Some(subject.clone()),
                    ..Looks::default()
                },
            };
            tracer.plain(&mut pane, &plainly, None, &into).unwrap();
            let is = tracer.seen(&pane).unwrap();
            tracer.see(&mut asks, &subject, &from, None).unwrap();
            let was = tracer.seen(&asks).unwrap();
            assert!(is == was, "scene {i}");
        }
        view.at[0] += 0.1;
    }
    assert_eq!(card.mistakes(), 0);
}

/// The engine's own thread draws what a view wants: the first picture with few pixels, as the card has slept, then all of them, and at rest
/// the mean of many. What comes while something moves is the newest, and a view that is gone leaves nothing.
#[test]
fn the_thread_draws_views() {
    let card = Arc::new(Card::open(None).unwrap());
    let renderer = Renderer::start(Limits::default(), |_| {}).unwrap();
    let lent = renderer.use_card(&card);
    let (subject, view) = trials::yard();
    let (subject, size) = (Arc::new(subject), [200, 120]);
    let wants = |step: u32| {
        let mut view = view;
        view.at[0] += f64::from(step) * 0.02;
        Wanted {
            plainly: Plainly {
                subject: subject.clone(),
                view,
                looks: Looks::default(),
            },
            size,
            lit: false,
            calm: false,
        }
    };
    let long = Duration::from_secs(120);
    let first = renderer.view(3, Some(wants(0)));
    renderer.wait(3, first, long);
    assert_eq!(renderer.drawn(3).unwrap().image.size(), [25, 15]);
    for step in 1..=20 {
        let number = renderer.view(3, Some(wants(step)));
        renderer.wait(3, number, long);
        let drawn = renderer.drawn(3).unwrap();
        assert_eq!(
            (drawn.number, drawn.image.size(), drawn.finished),
            (number, size, false)
        );
    }
    let began = Instant::now();
    let drawn = loop {
        let drawn = renderer.drawn(3).unwrap();
        if drawn.finished {
            break drawn;
        }
        assert!(began.elapsed() < long, "its edges never get smooth");
        std::thread::sleep(Duration::from_millis(5));
    };
    // the same as all pictures one after the other
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let mut pane = Pane::new(&card, size).unwrap();
    let into = Image::new(&card, size, Format::Color).unwrap();
    for number in 0..16 {
        tracer
            .plain(&mut pane, &wants(20).plainly, Some(number), &into)
            .unwrap();
    }
    let mut turns = Turns::new(&card).unwrap();
    let [is, was] = [&*drawn.image, &into].map(|i| i.read(&mut turns).unwrap());
    assert!(is == was, "it is another picture");
    // a program that only some views need is kept for the next start too, without any picture that follows light
    let mut through = wants(0);
    through.plainly.looks.clear = Some(0.5);
    let number = renderer.view(3, Some(through));
    renderer.wait(3, number, long);
    let began = Instant::now();
    while !renderer.drawn(3).unwrap().finished || card.has_new_programs() {
        assert!(began.elapsed() < long, "its programs are not written down");
        std::thread::sleep(Duration::from_millis(5));
    }
    renderer.view(3, None);
    assert!(renderer.drawn(3).is_none());
    drop((drawn, lent));
    assert_eq!(card.mistakes(), 0);
}

/// What one sees plainly with these looks, in red, green, blue and alpha.
fn plain(
    tracer: &mut Tracer,
    card: &Arc<Card>,
    subject: &Arc<Subject>,
    view: View,
    looks: Looks,
    rests: bool,
) -> Vec<u8> {
    let size = [300, 200];
    let (mut pane, into) = (
        Pane::new(card, size).unwrap(),
        Image::new(card, size, Format::Color).unwrap(),
    );
    let plainly = Plainly {
        subject: subject.clone(),
        view,
        looks,
    };
    for number in 0..if rests { 16 } else { 1 } {
        tracer.plain(&mut pane, &plainly, Some(number), &into).unwrap();
    }
    let dots = into.read(&mut Turns::new(card).unwrap()).unwrap();
    if let Some(folder) = std::env::var_os("ORRASTRA_PICTURES") {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let file = std::fs::File::create(std::path::Path::new(&folder).join(format!("solid-{n}.png"))).unwrap();
        let mut png = png::Encoder::new(file, size[0], size[1]);
        png.set_color(png::ColorType::Rgba);
        png.write_header().unwrap().write_image_data(&dots).unwrap();
    }
    dots
}

/// Straight from above the floor of a pocket is as gray as the face around it, and nothing says that it is there. Cavity does: the floor is
/// darker along its walls and the face lighter along its rim, both in a moving view and at rest, and far from any edge nothing changes.
#[test]
fn cavity_shows_a_pocket() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let pocket = trials::put(
        trials::block([0.5, 0.5, 0.2]),
        [0.0, 0.0, 0.2],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
    );
    let plate = trials::cut(trials::block([1.5, 1.5, 0.2]), vec![pocket]);
    let subject = Arc::new(trials::subject(&[plate], &[(0, upright([0.0; 3], 1.0))], DAY));
    let mut above = look([0.0, -0.001, 5.0], [0.0; 3], 0.0);
    above.kind = Projection::Flat { half: 1.0, before: 0.0 };
    let looks = |cavity| Looks {
        cavity,
        ..Looks::default()
    };
    let usual = Cavity {
        ridge: 1.0,
        valley: 1.0,
        fine: true,
        reach: Some(0.2),
    };
    // a hundred pixels are a meter: the middle, the floor by its wall, the face by the rim, the face far from it
    let places = [[150, 100], [196, 100], [203, 100], [270, 100]];
    let grays = |dots: &[u8]| {
        places.map(|[x, y]| {
            let around = (-10..=10).map(|k: i32| i32::from(dots[((y + k) * 300 + x) as usize * 4]));
            around.sum::<i32>() / 21
        })
    };
    let before = grays(&plain(&mut tracer, &card, &subject, above, looks(None), false));
    assert!(before.iter().all(|g| *g == before[0]), "{before:?}");
    for rests in [false, true] {
        let [middle, floor, rim, far] =
            grays(&plain(&mut tracer, &card, &subject, above, looks(Some(usual)), rests)).map(|g| g - before[0]);
        assert!(middle.abs() < 3 && far.abs() < 3, "{middle} {far}");
        assert!(floor < -25 && rim > 15, "{floor} {rim}");
    }
    // wide, it is smooth also while the view moves
    let wide = Cavity {
        fine: false,
        reach: Some(0.8),
        ..usual
    };
    let dots = plain(&mut tracer, &card, &subject, above, looks(Some(wide)), false);
    let row = |y: usize| (208..290).map(move |x| (y * 300 + x) * 4);
    let steps = (60..140).flat_map(|y| row(y).map(|i| dots[i].abs_diff(dots[i + 4])));
    let most = steps.max().unwrap();
    assert!(most < 6, "grain of {most}");
    // the kinks that one sees from the side, by Screen alone
    let (beside, fine) = (look([2.5, -2.5, 2.5], [0.0; 3], 0.3), Cavity { reach: None, ..usual });
    let [was, is] = [None, Some(fine)].map(|c| plain(&mut tracer, &card, &subject, beside, looks(c), false));
    let by = |more: bool| {
        let both = was.chunks(4).zip(is.chunks(4));
        both.filter(|(a, b)| {
            if more {
                b[0] > a[0].saturating_add(15)
            } else {
                a[0] > b[0].saturating_add(15)
            }
        })
        .count()
    };
    let (lighter, darker) = (by(true), by(false));
    assert!(
        (200..8000).contains(&lighter) && (100..8000).contains(&darker),
        "{lighter} {darker}"
    );
    assert_eq!(card.mistakes(), 0);
}

/// With a MatCap each side of a shape has the color its ball has there, also at the border of a wide view, and the other way round when it
/// is flipped. Flat shows nothing but the color, and lights that stay in the world change what is lit when the view turns.
#[test]
fn light_is_what_was_chosen() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let subject = Subject {
        forms: vec![Arc::new(trials::ball(400.0, 60, true).unwrap())],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 1.0 / 400.0),
            material: 0,
            id: 0,
            object: 0,
        }],
        materials: vec![Material::plain([1.0; 3])],
        ..Default::default()
    };
    let subject = Arc::new(subject);
    let view = |side: f64| {
        let mut view = look([5.0 * side.sin(), -5.0 * side.cos(), 0.0], [0.0; 3], 0.0);
        view.kind = Projection::Flat { half: 1.0, before: 0.0 };
        view
    };
    let mut seen = |shine, side| {
        let looks = Looks {
            shine,
            tints: [Looks::tint([0.62; 3], false, false)].into(),
            ..Looks::default()
        };
        let dots = plain(&mut tracer, &card, &subject, view(side), looks, false);
        // a hundred pixels are its radius
        move |x: f32, y: f32| {
            let at = (100.0 - y * 100.0) as usize * 300 + (150.0 + x * 100.0) as usize;
            [0, 1, 2].map(|k| f32::from(dots[at * 4 + k]) / 255.0)
        }
    };
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 0.03);
    let places = [[0.0, 0.0], [-0.6, 0.3], [0.7, 0.2], [0.1, -0.8], [-0.2, 0.85]];
    for of in &MATCAPS {
        for flipped in [false, true] {
            let is = seen(Shine::Ball { of, flipped }, 0.3);
            for [x, y] in places {
                let should = of.at([if flipped { -x } else { x }, y]);
                assert!(
                    near(is(x, y), should),
                    "{} at {x} {y}: {:?}, not {should:?}",
                    of.name,
                    is(x, y)
                );
            }
        }
    }
    let flat = seen(Shine::Flat, 0.0);
    assert!(places.iter().all(|[x, y]| near(flat(*x, *y), flat(0.0, 0.0))));
    let studio = |turned, stays| Shine::Studio { turned, stays };
    let alike = |a: &dyn Fn(f32, f32) -> [f32; 3], b: &dyn Fn(f32, f32) -> [f32; 3]| {
        places.iter().all(|[x, y]| near(a(*x, *y), b(*x, *y)))
    };
    let (before, usual) = (seen(studio(0.0, false), 0.0), seen(studio(0.0, false), 1.5));
    assert!(alike(&before, &usual), "the lights go with the eye");
    assert!(
        alike(&before, &seen(studio(0.0, true), 0.0)),
        "from the front both are the same"
    );
    assert!(!alike(&before, &seen(studio(0.0, true), 1.5)), "they stay");
    assert!(alike(&before, &seen(studio(1.5, true), 1.5)), "turned after the eye");
    assert_eq!(card.mistakes(), 0);
}

/// Wires go along the edges of a recipe and of each face of a mesh, and nowhere else: not across a square made of two triangles, and not
/// along the round side of something small.
#[test]
fn wires_follow_edges() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let mut seen = |subject: &Arc<Subject>, view: View| {
        let mut looks = Looks {
            wires: Some(1.0),
            ..Looks::default()
        };
        let with = plain(&mut tracer, &card, subject, view, looks.clone(), false);
        looks.wires = None;
        let without = plain(&mut tracer, &card, subject, view, looks, false);
        let darker = with.chunks(4).zip(without.chunks(4)).map(|(a, b)| a[0] + 40 < b[0]);
        darker.collect::<Vec<_>>()
    };
    let mut above = look([0.0, -0.001, 5.0], [0.0; 3], 0.0);
    above.kind = Projection::Flat { half: 1.0, before: 0.0 };
    let many = |dark: &[bool], x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
        y.flat_map(|y| x.clone().map(move |x| y * 300 + x))
            .filter(|i| dark[*i])
            .count()
    };
    // a plate of 4 by 4 squares, 0.4 m each: 40 pixels
    let at = |i: u32| (i as f32 - 2.0) * 160.0;
    let points: Vec<_> = (0..25).map(|i| ([at(i % 5), at(i / 5), 0.0], None)).collect();
    let squares = (0..16).flat_map(|i| {
        let a = i / 4 * 5 + i % 4;
        [[a, a + 1, a + 6], [a, a + 6, a + 5]]
    });
    let squares: Vec<_> = squares.collect();
    let plate = Subject {
        forms: vec![Arc::new(trials::plain(Kind::Triangles, &points, &squares).unwrap())],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 1.0 / 400.0),
            material: 0,
            id: 0,
            object: 0,
        }],
        materials: vec![Material::plain([1.0; 3])],
        ..Default::default()
    };
    let dark = seen(&Arc::new(plate), above);
    // inside of a square, which the line between its triangles crosses, and over the line to the next
    assert_eq!(many(&dark, 155..185, 65..95), 0);
    assert!(many(&dark, 185..195, 65..95) >= 30);
    // a round pin, 0.2 m wide and seen from the side, on a block
    let pin = trials::put(
        trials::hole(0.1, 0.5),
        [0.0, 0.0, 0.5],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
    );
    let block = trials::block([0.8, 0.8, 0.5]);
    let places = [(0, upright([0.0; 3], 1.0)), (1, upright([0.0, 0.0, -0.5], 1.0))];
    let subject = Arc::new(trials::subject(&[pin, block], &places, DAY));
    let mut beside = look([0.0, -5.0, 2.0], [0.0; 3], 0.0);
    beside.kind = Projection::Flat { half: 1.0, before: 0.0 };
    let dark = seen(&subject, beside);
    assert_eq!(many(&dark, 143..157, 40..80), 0, "along its side");
    assert!(many(&dark, 90..210, 100..200) > 100, "the edges of the block");
    assert_eq!(card.mistakes(), 0);
}

/// Milliseconds on the card for a picture of 3840 x 2160 while the view turns, for each look by itself. Run it with `--release`.
#[test]
#[ignore = "a measurement, not a check"]
fn how_long_looks_take() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let (subject, _) = trials::yard();
    let subject = Arc::new(subject);
    let cavity = |reach, fine| {
        let (ridge, valley) = (1.0, 1.0);
        Some(Cavity {
            ridge,
            valley,
            fine,
            reach,
        })
    };
    let chrome = Shine::Ball {
        of: orrastra_render::MatCap::named("chrome").unwrap(),
        flipped: false,
    };
    let all = [
        ("nothing", None, Shine::default(), None),
        ("cavity, screen", cavity(None, true), Shine::default(), None),
        ("cavity, world 0.1 m", cavity(Some(0.1), false), Shine::default(), None),
        ("cavity, world 10 m", cavity(Some(10.0), false), Shine::default(), None),
        ("cavity, both", cavity(Some(0.1), true), Shine::default(), None),
        ("matcap", None, chrome, None),
        ("wires", None, Shine::default(), Some(0.6)),
        ("all", cavity(Some(10.0), true), chrome, Some(0.6)),
        ("nothing again", None, Shine::default(), None),
    ];
    let size = [3840, 2160];
    let into = Image::new(&card, size, Format::Color).unwrap();
    let pictures: u32 = std::env::var("PICTURES").map_or(300, |n| n.parse().unwrap());
    for (name, cavity, shine, wires) in all {
        let mut pane = Pane::new(&card, size).unwrap();
        let mut draw = |tracer: &mut Tracer, i: u32| {
            let (_, mut view) = trials::yard();
            view.at[0] += f64::from(i % 100) * 0.005;
            let plainly = Plainly {
                subject: subject.clone(),
                view,
                looks: Looks {
                    cavity,
                    shine,
                    wires,
                    grid: true,
                    ..Looks::default()
                },
            };
            let began = Instant::now();
            tracer.plain(&mut pane, &plainly, None, &into).unwrap();
            began.elapsed().as_secs_f64() * 1e3
        };
        for i in 0..pictures {
            draw(&mut tracer, i); // the card wakes up
        }
        tracer.load();
        let mut took: Vec<_> = (0..pictures).map(|i| draw(&mut tracer, i)).collect();
        let on_card = tracer.load().others / pictures as f32;
        took.sort_by(f64::total_cmp);
        let [half, most] = [took.len() / 2, took.len() * 99 / 100].map(|i| took[i]);
        println!("{name:20} on the card {on_card:6.2} ms, from asked to sent: half {half:6.2}, 99 of 100 {most:6.2}");
    }
}
