// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes a picture of a scene with the picture engine, without a window, and measures the engine on this PC's card. For those who build
//! the engine: rendering for everyone comes with its own command.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use orrastra_core::{Desk, Folders, Start, Urgency, hall};
use orrastra_field::Join;
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_nodes::Time;
use orrastra_render::trials::{self, block, look, recipe, upright};
use orrastra_render::{Done, Form, Limits, Load, Quality, Subject, Sun, Thing, Tracer, View};
use orrastra_view::{Parts, Surfaces};

const HELP: &str = "\
Makes a picture of a scene, without a window. Without a scene it is a storage hall.

  orrastra-picture [scene.orrastra] [options] picture.png
  orrastra-picture --measure report.txt     how fast this PC's card is

  --size 1920x1080   --samples 64   --bounces 12   --seed 0   --bright 1
  --from x,y,z --to x,y,z     where the eye is, and what it looks at, in meters
  --card NAME                 on this card, if the PC has several
  --own-walk                  without the card's ray hardware
  --quick                     measures only a little of everything";

struct Asked {
    scene: Option<PathBuf>,
    out: Option<PathBuf>,
    measure: Option<PathBuf>,
    size: [u32; 2],
    quality: Quality,
    bright: f32,
    from: [f64; 3],
    to: [f64; 3],
    card: String,
    limits: Limits,
    quick: bool,
}

fn main() -> ExitCode {
    let did = read(std::env::args().skip(1)).and_then(|asked| match asked {
        None => Ok(()),
        Some(asked) => match &asked.measure {
            Some(to) => measure(&asked, to),
            None => picture(&asked),
        },
    });
    if let Err(e) = did {
        eprintln!("{e:#}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn numbers<const N: usize, T: std::str::FromStr>(word: &str, between: char) -> Option<[T; N]> {
    let all: Vec<T> = word.split(between).map(|x| x.parse().ok()).collect::<Option<_>>()?;
    all.try_into().ok()
}

fn read(mut words: impl Iterator<Item = String>) -> Result<Option<Asked>> {
    let mut a = Asked {
        scene: None,
        out: None,
        measure: None,
        size: [1920, 1080],
        quality: Quality {
            samples: 64,
            ..Default::default()
        },
        bright: 1.0,
        from: [-28.0, 1.5, 2.6],
        to: [4.0, -1.5, 1.4],
        card: String::new(),
        limits: Limits::default(),
        quick: false,
    };
    while let Some(word) = words.next() {
        let mut next = || {
            words
                .next()
                .with_context(|| format!("{word} needs a value. --help shows them"))
        };
        let wrong = || format!("{word} can't take this value. --help shows an example");
        match &*word {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            "--size" => a.size = numbers(&next()?, 'x').with_context(wrong)?,
            "--samples" => a.quality.samples = next()?.parse().with_context(wrong)?,
            "--bounces" => a.quality.bounces = next()?.parse().with_context(wrong)?,
            "--seed" => a.quality.seed = next()?.parse().with_context(wrong)?,
            "--bright" => a.bright = next()?.parse().with_context(wrong)?,
            "--from" => a.from = numbers(&next()?, ',').with_context(wrong)?,
            "--to" => a.to = numbers(&next()?, ',').with_context(wrong)?,
            "--card" => a.card = next()?,
            "--measure" => a.measure = Some(next()?.into()),
            "--own-walk" => a.limits.own_walk = true,
            "--quick" => a.quick = true,
            word if word.starts_with('-') => bail!("There is no option {word}. --help lists them"),
            word if word.ends_with(".png") => a.out = Some(word.into()),
            word => a.scene = Some(word.into()),
        }
    }
    ensure!(
        a.out.is_some() || a.measure.is_some(),
        "Which picture? For example hall.png\n\n{HELP}"
    );
    Ok(Some(a))
}

/// A sun for scenes that have none here yet.
const SUN: Sun = Sun {
    to: [0.35, -0.5, 0.75],
    light: [4.0, 3.8, 3.4],
    wide: 0.53,
};

fn subject_of(scene: Option<&PathBuf>) -> Result<Subject> {
    let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
    let scene = match scene {
        Some(path) => {
            let path = std::path::absolute(path)?;
            let mut opened = Ok(());
            desk.begin_here(|desk| opened = desk.open_now(&path));
            opened?;
            desk.now().scene.clone()
        }
        None => hall(),
    };
    let time = Time::first(&scene);
    let engine = desk.engine();
    engine.want("picture", 1, &scene, time, Urgency::View, move |scene| {
        Parts::wants(scene, time)
    });
    let results = loop {
        let results = engine.results("picture");
        if results.done && results.version == 1 {
            break results;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let parts = Parts::of(&scene, 1, time, &results, &Surfaces::default(), &Parts::default(), None)?;
    let subject = Subject {
        sun: Some(SUN),
        sky: [0.5, 0.6, 0.8],
        ..parts.subject()
    };
    desk.close();
    Ok(subject)
}

fn picture(asked: &Asked) -> Result<()> {
    let out = asked.out.as_ref().expect("looked at in `read`");
    let subject = subject_of(asked.scene.as_ref())?;
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    println!("{} things on {}", subject.things.len(), card.name());
    let began = Instant::now();
    let mut tracer = Tracer::new(&card, asked.limits)?;
    tracer.ready()?;
    let view = look(asked.from, asked.to, 0.45);
    tracer.begin(&subject, false, &view, asked.size, asked.quality, None)?;
    let mut said = Instant::now();
    while !tracer.is_finished() {
        tracer.work()?;
        if said.elapsed() > Duration::from_secs(2) {
            said = Instant::now();
            let pixels = u64::from(asked.size[0]) * u64::from(asked.size[1]);
            println!(
                "{} of {} samples",
                tracer.done().samples / pixels,
                asked.quality.samples
            );
        }
    }
    tracer.show()?;
    let image = Image::new(&card, asked.size, Format::Color)?;
    tracer.to_screen(&image, asked.bright)?;
    let pixels = image.read(&mut Turns::new(&card)?)?;
    save(out, asked.size, &pixels)?;
    println!(
        "{} after {:.1} s. {:?}",
        out.display(),
        began.elapsed().as_secs_f32(),
        tracer.done()
    );
    Ok(())
}

fn save(to: &PathBuf, size: [u32; 2], pixels: &[u8]) -> Result<()> {
    let file = std::fs::File::create(to).with_context(|| format!("{} can't be written", to.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels)?;
    Ok(())
}

/// The hall with a roof and no way out: no path ends in the sky.
fn closed(open: &Subject) -> Result<Subject> {
    let mut all = open.clone();
    let shell = recipe(&[
        (block([500.0, 210.0, 80.0]), Join::Add),
        (block([495.0, 205.0, 75.0]), Join::Cut),
    ]);
    all.forms
        .push(Arc::new(Form::recipe(&shell, 12)?.context("not empty")?));
    all.things.push(Thing {
        form: all.forms.len() as u32 - 1,
        place: upright([0.0, 0.0, 4.0], 0.0625),
        material: 0,
        id: u32::MAX - 1,
    });
    Ok(all)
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
    let after = tracer.done();
    Ok(Row {
        seconds: began.elapsed().as_secs_f32(),
        done: Done {
            samples: after.samples - before.samples,
            bounces: after.bounces - before.bounces,
            shadows: after.shadows - before.shadows,
            slowed: std::array::from_fn(|i| after.slowed[i] - before.slowed[i]),
            goes: after.goes - before.goes,
            bad: after.bad - before.bad,
            capped: after.capped - before.capped,
        },
        load: tracer.load(),
    })
}

fn measure(asked: &Asked, to: &PathBuf) -> Result<()> {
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

    let shut = closed(&open)?;
    let ways: Vec<(String, Limits)> = [1, 2, 4, 63]
        .map(|at_once| {
            (
                format!("{at_once} bounces a work"),
                Limits {
                    at_once,
                    ..asked.limits
                },
            )
        })
        .into_iter()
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
    say(&row.text("open hall, 2560 x 1440"))?;

    let rest = Duration::from_secs(if asked.quick { 1 } else { 10 });
    std::thread::sleep(rest);
    let row = run(&mut tracer, Duration::ZERO, Duration::from_millis(300))?;
    say(&row.text(&format!("the first 0.3 s after {} s of rest", rest.as_secs())))?;

    let cases: [(&str, (Subject, View)); 5] = [
        ("a corridor along its wall", trials::corridor()?),
        ("a sun low over a floor", trials::low_sun()?),
        ("through 40 slots", trials::slots(40)?),
        ("through 500 slots", trials::slots(500)?),
        ("20,000 thin leaves", trials::leaves(20_000)?),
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
            "every ray came to its end"
        } else {
            "NOT ALL RAYS ENDED"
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
