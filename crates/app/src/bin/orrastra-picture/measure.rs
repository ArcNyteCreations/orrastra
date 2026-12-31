// SPDX-License-Identifier: GPL-3.0-or-later
//! How fast the picture engine is on this PC's card, way by way.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_gpu::{Buffer, Card, Turns};
use orrastra_render::trials::{self, block, cut, look, upright, within};
use orrastra_render::{Done, Form, Limits, Load, Quality, Subject, Thing, Tracer, View};

use crate::{Asked, subject_of, watch};

/// The hall with a roof and no way out: no path ends in the sky.
fn closed(open: &Subject) -> Subject {
    let mut all = open.clone();
    let shell = cut(block([500.0, 210.0, 80.0]), vec![block([495.0, 205.0, 75.0])]);
    for (form, own) in Form::all_of(&shell) {
        all.forms.push(form);
        all.things.push(Thing {
            form: all.forms.len() as u32 - 1,
            place: within(&upright([0.0, 0.0, 4.0], 0.0625), &own[0]),
            material: 0,
            id: u32::MAX - 1,
        });
    }
    all
}

/// What a while of work came to.
struct Row {
    seconds: f32,
    done: Done,
    load: Load,
}

impl Row {
    fn text(&self, name: &str) -> String {
        let (d, s) = (&self.done, self.seconds.max(1e-6));
        let each = |x: u64| x as f32 / s / 1e6;
        let slowed = 1e6 * (d.slowed[0] + d.slowed[1]) as f64 / (d.samples + d.bounces + d.shadows).max(1) as f64;
        format!(
            "{name:<44}{:>9.1}{:>9.1}{:>9.1}{:>8.0}{:>9.2}{:>9.2}{:>8}{:>10.1}{:>8}{:>6}\n",
            each(d.samples),
            each(d.bounces),
            each(d.samples + d.bounces + d.shadows),
            100.0 * self.load.busy / 1e3 / s,
            self.load.busy / self.load.works.max(1) as f32,
            self.load.longest,
            self.load.works,
            slowed,
            d.goes,
            d.bad + d.capped,
        )
    }
}

const HEAD: &str = "                                               paths/s bounces/s   rays/s  busy %  mean ms  longest   works  slow/mill    goes   bad\n";

/// Follows paths for a while, after a while that doesn't count.
fn run(tracer: &mut Tracer, warm: Duration, long: Duration) -> Result<Row> {
    let until = Instant::now() + warm;
    while Instant::now() < until && !tracer.is_finished() {
        tracer.work()?;
    }
    tracer.load();
    let (began, before) = (Instant::now(), tracer.done());
    while began.elapsed() < long && !tracer.is_finished() {
        tracer.work()?;
    }
    Ok(Row {
        seconds: began.elapsed().as_secs_f32(),
        done: tracer.done().since(&before),
        load: tracer.load(),
    })
}

/// Waits until all that went to the card is done, by a tiny work behind it.
fn settled(card: &Arc<Card>, turns: &mut Turns) -> Result<()> {
    let (from, into) = (Buffer::of(card, &[0u32])?, Buffer::of(card, &[0u32])?);
    let mut work = turns
        .begin(Duration::MAX)?
        .context("the graphics card did not finish")?;
    work.copy(&from, 0, &into, 0, 4);
    work.send()?;
    turns.finish()?;
    Ok(())
}

/// How soon shapes can be seen: from their steps as the scene has them to a first picture.
fn shapes(
    card: &Arc<Card>,
    asked: &Asked,
    open: &Subject,
    size: [u32; 2],
    say: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    let ms = |began: Instant| 1e3 * began.elapsed().as_secs_f32();
    let view = look([1.2, -2.0, 1.6], [0.0, 0.0, 0.0], 0.45);
    let quality = Quality {
        samples: 1,
        ..asked.quality
    };
    let mut tracer = Tracer::new(card, asked.limits)?;
    tracer.ready()?;
    let mut turns = Turns::new(card)?;
    let forms = |subject: &Subject| subject.forms.len();
    let began = Instant::now();
    tracer.begin(open, false, &view, [64, 64], quality, None)?;
    settled(card, &mut turns)?;
    say(&format!(
        "{} forms of the hall ready after {:.1} ms\n",
        forms(open),
        ms(began)
    ))?;
    say("a part, one cut moved             steps written  a picture: middle and longest of the times, ms\n")?;
    for cuts in [50, 500, 10_000] {
        let many = if asked.quick { 3 } else { 40 };
        let (mut writes, mut all) = (vec![], vec![]);
        for i in 0..=many {
            let shape = trials::part(cuts, 1e-4 * f64::from(i));
            let began = Instant::now();
            let subject = trials::subject(&[shape], &[(0, upright([0.0; 3], 1.0))], trials::NOON);
            let written = ms(began);
            tracer.begin(&subject, false, &view, size, quality, None)?;
            settled(card, &mut turns)?;
            // the first one also makes room
            if i > 0 {
                writes.push(written);
                all.push(ms(began));
            }
        }
        writes.sort_by(f32::total_cmp);
        all.sort_by(f32::total_cmp);
        let (middle, last) = (all.len() / 2, all.len() - 1);
        say(&format!(
            "    of {cuts:>6} cuts at {} x {}   {:>10.2}  {:>10.2}{:>10.2}\n",
            size[0], size[1], writes[middle], all[middle], all[last]
        ))?;
    }
    Ok(())
}

pub fn measure(asked: &Asked, to: &PathBuf) -> Result<()> {
    let mut report = String::new();
    let mut say = |text: &str| {
        print!("{text}");
        report.push_str(text);
        std::fs::write(to, &report).with_context(|| format!("{} can't be written", to.display()))
    };
    let (warm, long) = match asked.quick {
        true => (Duration::from_millis(300), Duration::from_millis(700)),
        false => (Duration::from_millis(1000), Duration::from_secs(3)),
    };
    let scale = if asked.quick { 8 } else { 1 };
    let sizes = [[3840 / scale, 2160 / scale], [2560 / scale, 1440 / scale]];
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    watch(&card, asked);
    let own = asked.limits.own_walk || !card.asks_rays();
    say(&format!(
        "{}, {}, ray hardware: {}\n",
        card.name(),
        card.driver(),
        card.asks_rays()
    ))?;

    let open = subject_of(asked.scene.as_ref())?;
    let view = look(asked.from, asked.to, 0.45);
    let quality = Quality {
        samples: (1 << 18) - 1,
        ..asked.quality
    };
    let began = Instant::now();
    let mut tracer = Tracer::new(&card, asked.limits)?;
    let mut line = format!("programs for a first picture {:.3} s", began.elapsed().as_secs_f32());
    tracer.begin(&open, false, &view, sizes[0], quality, None)?;
    tracer.given()?;
    write!(line, ", first picture {:.3} s", began.elapsed().as_secs_f32())?;
    tracer.ready()?;
    writeln!(
        line,
        ", all programs {:.3} s (kept by the driver from an earlier start: much less)",
        began.elapsed().as_secs_f32()
    )?;
    say(&line)?;
    say(HEAD)?;
    // warm, or the first way measured runs on a card that is still asleep
    run(&mut tracer, warm, long)?;
    let [pool, pixels, there] = tracer.memory().map(|b| b as f32 / 1e6);
    drop(tracer);
    shapes(&card, asked, &open, sizes[0], &mut say)?;

    let shut = closed(&open);
    let ways: Vec<(String, Limits)> = std::iter::once(("as it is".into(), asked.limits))
        .chain((!own).then(|| {
            (
                "our own walk".into(),
                Limits {
                    own_walk: true,
                    ..asked.limits
                },
            )
        }))
        .chain([
            (
                "works of 2 ms".into(),
                Limits {
                    work: 2.0,
                    ..asked.limits
                },
            ),
            (
                "works of 8 ms".into(),
                Limits {
                    work: 8.0,
                    ..asked.limits
                },
            ),
            (
                "4 million paths".into(),
                Limits {
                    paths: 1 << 22,
                    ..asked.limits
                },
            ),
        ])
        .collect();
    for (place, subject) in [("open", &open), ("closed", &shut)] {
        for turned in [false, true] {
            let mut order: Vec<_> = ways.iter().collect();
            if turned {
                order.reverse();
            }
            for (name, limits) in order {
                let mut tracer = Tracer::new(&card, *limits)?;
                tracer.ready()?;
                tracer.begin(subject, false, &view, sizes[0], quality, None)?;
                let row = run(&mut tracer, warm, long)?;
                say(&row.text(&format!("{place} hall, {name}")))?;
            }
        }
    }
    let mut tracer = Tracer::new(&card, asked.limits)?;
    tracer.ready()?;
    tracer.begin(&open, false, &view, sizes[1], quality, None)?;
    let row = run(&mut tracer, warm, long)?;
    say(&row.text(&format!("open hall, {} x {}", sizes[1][0], sizes[1][1])))?;

    let rest = Duration::from_secs(if asked.quick { 1 } else { 10 });
    std::thread::sleep(rest);
    let row = run(&mut tracer, Duration::ZERO, Duration::from_millis(300))?;
    say(&row.text(&format!("the first 0.3 s after {} s of rest", rest.as_secs())))?;

    let cases: [(&str, (Subject, View)); 5] = [
        ("a corridor along its wall", trials::corridor()),
        ("a sun low over a floor", trials::low_sun()),
        ("through 40 slots", trials::slots(40)),
        ("through 500 slots", trials::slots(500)),
        ("20,000 thin leaves", trials::leaves(20_000)),
    ];
    for (name, (subject, view)) in &cases {
        tracer.begin(subject, false, view, sizes[1], quality, None)?;
        // from its first work on
        let row = run(&mut tracer, Duration::ZERO, long)?;
        say(&row.text(name))?;
        let few = Quality { samples: 2, ..quality };
        tracer.begin(subject, false, view, sizes[1], few, None)?;
        let began = Instant::now();
        while !tracer.is_finished() && began.elapsed() < 20 * long {
            tracer.work()?;
        }
        let ended = if tracer.is_finished() {
            "every ray came to its end".into()
        } else {
            let pixels = f64::from(sizes[1][0]) * f64::from(sizes[1][1]);
            let part = 50.0 * tracer.done().samples as f64 / pixels;
            format!("too slow a card to see every ray end, {part:.0} % did")
        };
        say(&format!(
            "    2 samples of each pixel in {:.2} s: {ended}\n",
            began.elapsed().as_secs_f32()
        ))?;
    }

    tracer.begin(&open, false, &view, sizes[0], quality, None)?;
    let row = run(&mut tracer, warm, long)?;
    tracer.save();
    let began = Instant::now();
    while tracer.saved().is_none() {
        tracer.work()?;
    }
    let took = began.elapsed().as_secs_f32();
    say(&row.text("open hall, before the sums come down"))?;
    say(&format!(
        "    sums of {} x {} in main memory after {took:.3} s\n",
        sizes[0][0], sizes[0][1]
    ))?;
    let row = run(&mut tracer, Duration::ZERO, long)?;
    say(&row.text("open hall, after it"))?;
    say(&format!(
        "card memory: paths {pool:.0} MB, pixels {pixels:.0} MB, hall {there:.1} MB\nmistakes: {}\n",
        card.mistakes()
    ))
}

/// A card goes to sleep after a few seconds without work, and is slow for a moment when it is wanted again. This looks at how slow, and
/// whether a little work now and then keeps it awake. What that costs is for whoever watches the card's power beside it: each row says
/// when its rest began.
pub fn asleep(asked: &Asked, to: &PathBuf) -> Result<()> {
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    watch(&card, asked);
    let subject = subject_of(asked.scene.as_ref())?;
    let quality = Quality {
        samples: (1 << 18) - 1,
        ..asked.quality
    };
    let (rest, size) = match asked.quick {
        true => (Duration::from_secs(1), [480, 270]),
        false => (Duration::from_secs(9), [3840, 2160]),
    };
    let mut turns = Turns::new(&card)?;
    let mut big = Tracer::new(&card, asked.limits)?;
    big.ready()?;
    let mut nearer = 0.0;
    // until a first look at the whole picture is there, as after a move
    let mut look_there = |big: &mut Tracer, same| -> Result<f32> {
        nearer += 0.01;
        let [x, y, z] = asked.from;
        let view = look([x + nearer, y, z], asked.to, 0.45);
        let began = Instant::now();
        big.begin(&subject, same, &view, size, quality, None)?;
        settled(&card, &mut turns)?;
        Ok(began.elapsed().as_secs_f32() * 1e3)
    };
    look_there(&mut big, false)?;

    // so many paths, every so many milliseconds
    let ways = [
        (0, 0),
        (64, 1000),
        (64, 250),
        (64, 50),
        (1 << 17, 1000),
        (1 << 17, 250),
        (1 << 17, 50),
    ];
    let mut report = format!(
        "{}, {}\nfirst look at {} x {}, after {} s of rest with a little work\n{:<28}{:>10}{:>12}{:>12}{:>12}{:>12}\n",
        card.name(),
        card.driver(),
        size[0],
        size[1],
        rest.as_secs(),
        "",
        "at second",
        "awake ms",
        "after ms",
        "next ms",
        "each ms",
    );
    print!("{report}");
    let start = Instant::now();
    for (paths, every) in ways.iter().chain(ways.iter().rev()) {
        run(&mut big, Duration::ZERO, Duration::from_millis(1500))?;
        let awake = look_there(&mut big, true)?;
        let fixed = Some([*paths, 64]);
        let mut small = Tracer::new(
            &card,
            Limits {
                fixed,
                paths: 1 << 18,
                ..asked.limits
            },
        )?;
        small.ready()?;
        small.begin(
            &subject,
            false,
            &look(asked.from, asked.to, 0.45),
            [256, 256],
            quality,
            None,
        )?;
        small.load();
        let began = Instant::now();
        let at = (began - start).as_secs_f32();
        while began.elapsed() < rest {
            if *every == 0 {
                std::thread::sleep(rest);
                break;
            }
            small.work()?;
            std::thread::sleep(Duration::from_millis(*every));
        }
        let load = small.load();
        let after = look_there(&mut big, true)?;
        let next = look_there(&mut big, true)?;
        let name = match every {
            0 => "nothing".into(),
            _ => format!("{paths} paths every {every} ms"),
        };
        let each = load.busy / load.works.max(1) as f32;
        let row = format!("{name:<28}{at:>10.1}{awake:>12.1}{after:>12.1}{next:>12.1}{each:>12.3}\n");
        print!("{row}");
        report.push_str(&row);
        std::fs::write(to, &report).with_context(|| format!("{} can't be written", to.display()))?;
    }
    Ok(())
}
