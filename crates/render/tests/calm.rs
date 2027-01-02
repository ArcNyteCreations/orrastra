// SPDX-License-Identifier: GPL-3.0-or-later
//! Moving pictures without their grain, held to the same ones of many samples.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use orrastra_color::{Check, Colors, Grade, Output};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_render::{
    Calm, Follows, Heard, Limits, Looks, Material, Order, Plainly, Quality, Renderer, Shown, Subject, Tracer, View,
    Wanted, trials,
};

const SMALL: Limits = Limits {
    paths: 1 << 14,
    in_line: 3,
    work: 4.0,
    patience: 4.0,
    fixed: Some([6000, 6000]),
    page: 1 << 20,
    own_walk: false,
};
const SIZE: [u32; 2] = [160, 100];

type Picture = Vec<[u8; 4]>;

struct Stage {
    card: Arc<Card>,
    colors: Colors,
    tracer: Tracer,
    size: [u32; 2],
}

impl Stage {
    fn new() -> Stage {
        let card = Arc::new(Card::open(None).unwrap());
        let mut tracer = Tracer::new(&card, SMALL).unwrap();
        tracer.ready().unwrap();
        Stage {
            colors: Colors::new(&Grade::default(), Output::Srgb, Check::None, None),
            tracer,
            size: SIZE,
            card,
        }
    }

    fn follows(&mut self, subject: &Arc<Subject>, view: &View, samples: u32, seed: u32) {
        let quality = Quality {
            samples,
            bounces: 5,
            seed,
            time: None,
            ..Default::default()
        };
        self.tracer
            .begin(subject, false, view, self.size, quality, None)
            .unwrap();
        while !self.tracer.is_finished() {
            self.tracer.work().unwrap();
        }
        self.tracer.show().unwrap();
    }

    fn shot(&mut self, calm: Option<(&mut Calm, f32)>) -> Picture {
        let into = Image::new(&self.card, self.size, Format::Color).unwrap();
        match calm {
            Some((calm, samples)) => self.tracer.calm_to_screen(calm, samples, &into, &self.colors),
            None => self.tracer.to_screen(&into, &self.colors),
        }
        .unwrap();
        bytemuck::pod_collect_to_vec(&into.read(&mut Turns::new(&self.card).unwrap()).unwrap())
    }

    /// How far these moving pictures end up from the last one of many samples: with their grain, and without.
    fn errors(&mut self, pictures: &[(Arc<Subject>, View)]) -> [f64; 2] {
        let mut calm = Calm::new(&self.card, SIZE).unwrap();
        for (i, (subject, view)) in pictures.iter().enumerate() {
            self.follows(subject, view, 1, 100 + i as u32);
            self.tracer.calm(&mut calm, (subject, view), 1.0, false).unwrap();
        }
        let (raw, clean) = (self.shot(None), self.shot(Some((&mut calm, 1.0))));
        let (subject, view) = pictures.last().unwrap();
        self.follows(subject, view, 128, 7);
        let truth = self.shot(None);
        assert!(
            self.shot(Some((&mut calm, 1024.0))) == truth,
            "at rest it isn't the plain mean"
        );
        [raw, clean].map(|p| far(&p, &truth))
    }
}

fn far(a: &Picture, b: &Picture) -> f64 {
    let pixel = |(a, b): (&[u8; 4], &[u8; 4])| (0..3).map(|k| (f64::from(a[k]) - f64::from(b[k])).powi(2)).sum::<f64>();
    (a.iter().zip(b).map(pixel).sum::<f64>() / (3 * a.len()) as f64).sqrt()
}

/// The view after so many steps to the side, each of which turns it a little too.
fn step(view: &View, i: u32) -> View {
    let (by, mut to) = (f64::from(i) * 0.01, *view);
    let (sin, cos) = by.sin_cos();
    for k in 0..3 {
        to.at[k] += view.axes[0][k] * by * 2.0;
        to.axes[0][k] = view.axes[0][k] * cos + view.axes[2][k] * sin;
        to.axes[2][k] = view.axes[2][k] * cos - view.axes[0][k] * sin;
    }
    to
}

#[test]
fn moving_pictures_lose_their_grain() {
    let mut stage = Stage::new();
    let colors = [[0.8, 0.78, 0.7], [0.7, 0.1, 0.05], [0.1, 0.2, 0.6]].map(Material::plain);
    let scenes = [
        ("yard", trials::yard()),
        ("room", trials::closed_room(colors.to_vec(), 120)),
    ];
    for (name, (subject, view)) in scenes {
        let subject = Arc::new(subject);
        let moves: Vec<_> = (0..8).map(|i| (subject.clone(), step(&view, i))).collect();
        let first = stage.errors(&moves[..1]);
        let later = stage.errors(&moves);
        println!("{name}: {first:.2?} {later:.2?}");
        assert!(
            first[1] < first[0] * 0.8,
            "{name}: the first picture keeps its grain: {first:.2?}"
        );
        assert!(
            later[1] < later[0] * 0.5,
            "{name}: the eighth keeps its grain: {later:.2?}"
        );
    }
    assert_eq!(stage.card.mistakes(), 0);
}

#[test]
fn what_is_gone_leaves_nothing_behind() {
    let mut stage = Stage::new();
    let (subject, view) = trials::yard();
    let mut dark = subject.clone();
    dark.lamps.clear();
    let mut moved = subject.clone();
    // one block slides to the side, and its shadow with it
    for thing in moved.things.iter_mut().filter(|t| t.id == 18) {
        thing.place[1][3] -= 0.9;
        thing.place[2][3] += 0.8;
    }
    let was = Arc::new(subject);
    for (name, is) in [("a block", moved), ("the sun", dark)] {
        let is = Arc::new(is);
        let of = |i: u32| (if i < 6 { &was } else { &is }).clone();
        let changes: Vec<_> = (0..12).map(|i| (of(i), view)).collect();
        let after = stage.errors(&changes);
        // as it would be had the other thing never been there
        let fresh = stage.errors(&vec![(is.clone(), view); 6]);
        println!("{name}: {after:.2?} {fresh:.2?}");
        assert!(
            after[1] < fresh[1] * 1.25,
            "{name} can still be seen: {after:.2?}, {fresh:.2?}"
        );
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// From pixel to pixel, how far this is from the truth: grain and spots, and no light that is a little off everywhere.
fn grain(a: &Picture, b: &Picture, wide: usize) -> f64 {
    let off: Vec<f64> = a
        .iter()
        .zip(b)
        .map(|(a, b)| f64::from(a[1]) - f64::from(b[1]))
        .collect();
    let beside = |i: usize| (off[i] - (off[i - 1] + off[i + 1] + off[i - wide] + off[i + wide]) / 4.0).abs();
    let inside = |i: &usize| (1..wide - 1).contains(&(i % wide));
    let all: Vec<f64> = (wide..off.len() - wide).filter(inside).map(beside).collect();
    all.iter().sum::<f64>() / all.len() as f64
}

/// A hand moves something, with few pixels as the card is busy. Then it stops.
#[test]
fn grain_does_not_come_back_when_the_hand_stops() {
    let mut stage = Stage::new();
    let (size, few) = ([240, 150], [60, 38]);
    let colors = [[0.8, 0.78, 0.7], [0.7, 0.1, 0.05], [0.1, 0.2, 0.6]].map(Material::plain);
    for (name, (subject, view)) in [
        ("yard", trials::yard()),
        ("room", trials::closed_room(colors.to_vec(), 120)),
    ] {
        let mut calm = Calm::new(&stage.card, few).unwrap();
        stage.size = few;
        let mut last = Arc::new(subject.clone());
        for i in 0..8 {
            let mut now = subject.clone();
            for thing in now.things.iter_mut().filter(|t| t.id == 18) {
                thing.place[0][3] += f64::from(i) * 0.02;
            }
            last = Arc::new(now);
            stage.follows(&last, &view, 1, 100 + i);
            stage.tracer.calm(&mut calm, (&last, &view), 1.0, false).unwrap();
        }
        stage.size = size;
        stage.follows(&last, &view, 128, 7);
        let truth = stage.shot(None);
        let mut before = [0.0; 2];
        for n in [1, 4, 16] {
            stage.follows(&last, &view, n, 5);
            stage.tracer.calm(&mut calm, (&last, &view), n as f32, n > 1).unwrap();
            let (raw, clean) = (stage.shot(None), stage.shot(Some((&mut calm, n as f32))));
            println!(
                "{name} {n}: grain {:.2} {:.2}, off {:.2} {:.2}",
                grain(&raw, &truth, size[0] as usize),
                grain(&clean, &truth, size[0] as usize),
                far(&raw, &truth),
                far(&clean, &truth)
            );
            let now = [grain(&clean, &truth, size[0] as usize), far(&clean, &truth)];
            if n > 1 {
                assert!(now[0] < before[0] * 1.1, "{name}: grain comes back at {n} samples");
                assert!(now[1] < before[1], "{name}: {n} samples are worse than fewer");
            }
            before = now;
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// As the window asks for it: some pictures that move, then one at rest.
#[test]
fn a_view_at_rest_is_as_without() {
    let (says, hears) = channel();
    let tell = move |heard| {
        if let Heard::NoRoomToCalm(why) | Heard::Failed(_, why) | Heard::NotDrawn(_, _, why) = heard {
            let _ = says.send(format!("{why:#}"));
        }
    };
    let size = [64, 40];
    let card = Arc::new(Card::open(None).unwrap());
    let renderer = Renderer::start(SMALL, tell).unwrap();
    let lent = renderer.use_card(&card);
    let (subject, view) = trials::yard();
    let subject = Arc::new(subject);
    let shows = |place: usize, view: View, calm: bool| {
        renderer.view(
            place,
            Some(Wanted {
                plainly: Plainly {
                    subject: subject.clone(),
                    view,
                    looks: Looks::default(),
                },
                size,
                lit: true,
                calm,
            }),
        );
    };
    let orders = |place: usize, view: View, follows: Follows| {
        let quality = Quality {
            samples: 1024,
            bounces: 3,
            seed: 5,
            time: None,
            ..Default::default()
        };
        renderer.render_in(
            place,
            Order {
                subject: subject.clone(),
                view,
                size,
                quality,
                follows,
            },
        )
    };
    let waits = |place: usize, is: &dyn Fn(&Shown) -> bool| {
        let began = Instant::now();
        loop {
            if let Some(shown) = renderer.newest_in(place).filter(is) {
                return shown;
            }
            // a busy machine without a card once took 150 s for the programs alone
            assert!(began.elapsed() < Duration::from_secs(400), "{:?}", hears.try_recv());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let seen = |place: usize, calm: bool| -> Vec<u8> {
        for i in 0..4 {
            shows(place, step(&view, i), calm);
            let number = orders(place, step(&view, i), Follows::Moving);
            let shown = waits(place, &|s| s.order == number);
            assert_eq!(shown.calm, Some(calm), "picture {i} of a move");
        }
        if calm {
            // the hand has stopped, and the last picture is there until the one at rest is: with more samples its grain came back
            let last = renderer.newest_in(place).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            let now = renderer.newest_in(place).unwrap();
            assert_eq!((now.order, now.samples), (last.order, last.samples));
        }
        let number = orders(place, step(&view, 3), Follows::Resting);
        waits(place, &|s| s.order == number && s.calm == Some(calm));
        if calm {
            // the switch shows the same picture with its grain, and back, without beginning anew
            shows(place, step(&view, 3), false);
            waits(place, &|s| s.order == number && s.calm != Some(true));
            shows(place, step(&view, 3), true);
            waits(place, &|s| s.order == number && s.calm == Some(true));
        }
        let last = waits(place, &|s| s.order == number && s.finished);
        last.image.read(&mut Turns::new(&card).unwrap()).unwrap()
    };
    assert!(seen(1, true) == seen(2, false), "it is another picture");
    assert!(hears.try_recv().is_err());
    drop(lent);
    assert_eq!(card.mistakes(), 0);
}

/// On the graphics card of the PC: `cargo test --release --workspace --test calm how_long -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn how_long() {
    const TIMES: usize = 300;
    let mut stage = Stage::new();
    let (subject, view) = trials::yard();
    // the same twice, but nobody knows that before having looked
    let twice = [Arc::new(subject.clone()), Arc::new(subject)];
    for size in [[960, 540], [1920, 1080], [3840, 2160]] {
        stage.size = size;
        stage.follows(&twice[0], &view, 1, 5);
        let mut calm = Calm::new(&stage.card, size).unwrap();
        for (name, others) in [("first", 0), ("only the eye moves", 0), ("something else does too", 1)] {
            let times = if name == "first" { 1 } else { TIMES };
            stage.tracer.load();
            let began = Instant::now();
            for i in 0..times {
                stage
                    .tracer
                    .calm(&mut calm, (&twice[i & others], &view), 1.0, false)
                    .unwrap();
            }
            // it waits for the card, and is no more than one in a hundred of it
            stage.shot(Some((&mut calm, 1.0)));
            let took = began.elapsed().as_secs_f32() * 1e3 / times as f32;
            let (longest, bytes) = (stage.tracer.load().longest_other, calm.bytes() >> 20);
            println!("{size:?}, {name}: {took:.2} ms a picture, {longest:.2} the longest work, {bytes} MB");
        }
    }
}
