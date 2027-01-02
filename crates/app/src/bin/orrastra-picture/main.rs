// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes a picture of a scene with the picture engine, without a window, and measures the engine on this PC's card. For those who build
//! the engine: rendering for everyone comes with its own command.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use orrastra_color::{Check, Colors, Grade, Output, View, view, views};
use orrastra_core::{Desk, Folders, Job, Start, Urgency, hall};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_nodes::Time;
use orrastra_render::trials::look;
use orrastra_render::{Lamp, LampKind, Limits, Material, Quality, Subject, Tracer};
use orrastra_view::{Parts, Surfaces};

mod flight;
mod materials;
mod measure;
mod reference;
mod window;

const HELP: &str = "\
Makes a picture of a scene, without a window. Without a scene it is a storage hall.

  orrastra-picture [scene.orrastra] [options] picture.png
  orrastra-picture [scene.orrastra] [options] --reference picture.exr     so long that others can be held to it (orrastra-judge)
  orrastra-picture --measure report.txt     how fast this PC's card is
  orrastra-picture --materials --measure report.txt     what costly materials cost on it
  orrastra-picture [scene.orrastra] --flight --measure report.txt     how soon pictures come on a flight from --from to --to
  orrastra-picture --window                 the picture in a window, getting cleaner. Drag to turn, wheel to go nearer,
                                            V: next view, E and D: brighter, darker, F: false color, C: clipping, H: HDR on or off, right click: what is there
  orrastra-picture --window --measure report.txt --minutes 60     and whether the window keeps its pace meanwhile

  picture.exr instead of picture.png holds the light itself, as a reference does

  --size 1920x1080   --samples 64   --bounces 12   --seed 0
  --view AgX  --exposure 1    how light becomes color, and how many stops brighter, whatever the scene says
  --false-color  --clipping   how bright each place is, or what is too bright or too dark
  --pixel 960,540             says what is there
  --from x,y,z --to x,y,z     where the eye is, and what it looks at, in meters
  --card NAME                 on this card, if the PC has several
  --own-walk                  without the card's ray hardware
  --longest 0.5               ends the program when the card is busy with one work for so many seconds
  --quick                     measures only a little of everything";

struct Asked {
    scene: Option<PathBuf>,
    out: Option<PathBuf>,
    measure: Option<PathBuf>,
    reference: Option<PathBuf>,
    size: [u32; 2],
    quality: Quality,
    view: Option<&'static View>,
    exposure: Option<f32>,
    check: Check,
    pixel: Option<[u32; 2]>,
    samples: Option<u32>,
    from: [f64; 3],
    to: [f64; 3],
    card: String,
    limits: Limits,
    quick: bool,
    window: bool,
    flight: bool,
    materials: bool,
    minutes: f32,
    longest: Option<f32>,
}

fn main() -> ExitCode {
    let did = read(std::env::args().skip(1)).and_then(|asked| match asked {
        None => Ok(()),
        Some(asked) if asked.window => window::run(asked),
        Some(asked) => match &asked.measure {
            Some(to) if asked.flight => flight::measure(&asked, to),
            Some(to) if asked.materials => materials::measure(&asked, to),
            Some(to) => measure::measure(&asked, to),
            None => match &asked.reference {
                Some(to) => reference::render(&asked, to),
                None => picture(&asked),
            },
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
        reference: None,
        size: [1920, 1080],
        quality: Quality {
            samples: 64,
            ..Default::default()
        },
        view: None,
        exposure: None,
        check: Check::None,
        pixel: None,
        samples: None,
        from: [-28.0, 1.5, 2.6],
        to: [4.0, -1.5, 1.4],
        card: String::new(),
        limits: Limits::default(),
        quick: false,
        window: false,
        flight: false,
        materials: false,
        minutes: 1.0,
        longest: None,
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
            "--samples" => a.samples = Some(next()?.parse().with_context(wrong)?),
            "--bounces" => a.quality.bounces = next()?.parse().with_context(wrong)?,
            "--seed" => a.quality.seed = next()?.parse().with_context(wrong)?,
            "--view" => a.view = Some(color_view(&next()?)?),
            "--exposure" => a.exposure = Some(next()?.parse().with_context(wrong)?),
            "--false-color" => a.check = Check::FalseColor,
            "--clipping" => a.check = Check::Clipping,
            "--pixel" => a.pixel = Some(numbers(&next()?, ',').with_context(wrong)?),
            "--from" => a.from = numbers(&next()?, ',').with_context(wrong)?,
            "--to" => a.to = numbers(&next()?, ',').with_context(wrong)?,
            "--card" => a.card = next()?,
            "--measure" => a.measure = Some(next()?.into()),
            "--reference" => a.reference = Some(next()?.into()),
            "--own-walk" => a.limits.own_walk = true,
            "--longest" => a.longest = Some(next()?.parse().with_context(wrong)?),
            "--flight" => a.flight = true,
            "--window" => a.window = true,
            "--materials" => a.materials = true,
            "--minutes" => a.minutes = next()?.parse().with_context(wrong)?,
            "--quick" => a.quick = true,
            word if word.starts_with('-') => bail!("There is no option {word}. --help lists them"),
            word if word.ends_with(".png") || word.ends_with(".exr") => a.out = Some(word.into()),
            word => a.scene = Some(word.into()),
        }
    }
    ensure!(
        a.out.is_some() || a.reference.is_some() || a.measure.is_some() || a.window,
        "Which picture? For example hall.png\n\n{HELP}"
    );
    ensure!(
        !a.flight || a.measure.is_some(),
        "--flight needs --measure report.txt, for what it finds"
    );
    a.quality.samples = a.samples.unwrap_or(a.quality.samples);
    Ok(Some(a))
}

/// A sun for scenes that have none here yet.
const SUN: Lamp = Lamp::new(
    [4.0, 3.8, 3.4],
    LampKind::Sun {
        to: [0.35, -0.5, 0.75],
        wide: 0.53,
    },
);

fn color_view(name: &str) -> Result<&'static View> {
    let all = || views().iter().map(|v| v.name).collect::<Vec<_>>().join(", ");
    view(name).with_context(|| format!("There is no view {name}. There are {}", all()))
}

impl Asked {
    /// How the scene wants its light shown, but for what was asked for.
    fn colors(&self, grade: Grade, output: Output, before: Option<&Colors>) -> Colors {
        let grade = Grade {
            view: self.view.unwrap_or(grade.view),
            exposure: self.exposure.unwrap_or(grade.exposure),
            ..grade
        };
        Colors::new(&grade, output, self.check, before)
    }
}

/// What the scene shows, and how it wants its light shown.
fn subject_of(scene: Option<&PathBuf>) -> Result<(Subject, Grade)> {
    let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
    let subject = subject_from(&desk, scene);
    desk.close();
    subject
}

fn subject_from(desk: &Desk, scene: Option<&PathBuf>) -> Result<(Subject, Grade)> {
    let of_hall = scene.is_none();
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
    let grade = scene.grade();
    if let Some(name) = scene.unknown_view() {
        println!(
            "This scene was made with the view {name}, which this Orrastra doesn't have. It is shown as {}",
            grade.view.name
        );
    }
    let time = Time::first(&scene);
    let engine = desk.engine();
    engine.want("picture", 1, &scene, time, Urgency::View, move |scene| {
        let mut all = Parts::wants(scene, time);
        all.extend(Parts::default().looks(scene, time));
        all
    });
    let results = loop {
        let results = engine.results("picture");
        if results.done && results.version == 1 {
            break results;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let (send, made) = std::sync::mpsc::channel();
    let (engine, shown, worked) = (engine.clone(), scene.clone(), results.clone());
    let work = move |job: &Arc<Job>| {
        let bench = engine.bench(job);
        let (none, old) = (Arc::<Surfaces>::default(), Parts::default());
        let parts = Parts::whole(&shown, 1, time, &worked, none, &old, &bench)?.0;
        let drawn = parts.subject(&shown, &worked, None, &bench)?;
        Ok((parts, drawn))
    };
    let after = move |made| drop(send.send(made));
    desk.jobs()
        .start("picture", "Making a picture", Urgency::View, work, after);
    let (parts, (drawn, wrong)) = made.recv()??;
    wrong.iter().for_each(|why| println!("{why}"));
    let mut subject = Subject {
        lamps: vec![SUN],
        sky: [0.5, 0.6, 0.8],
        ..drawn
    };
    if of_hall {
        // Chalk in the colors it always had, whatever new objects are made of: a paler hall has longer paths, and its speeds are held
        // against older ones
        subject.materials = parts.all.iter().map(|p| Material::plain(p.color)).collect();
        subject.things.iter_mut().for_each(|t| t.material = t.id);
    }
    Ok((subject, grade))
}

fn picture(asked: &Asked) -> Result<()> {
    let out = asked.out.as_ref().expect("looked at in `read`");
    let (subject, grade) = subject_of(asked.scene.as_ref())?;
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    watch(&card, asked);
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
    let colors = asked.colors(grade, Output::Srgb, None);
    if let Some(at) = asked.pixel {
        let pixel = tracer.read(at, [1, 1])?[0];
        println!("{}", window::said(at, &pixel, &colors, &subject));
    }
    if out.extension().is_some_and(|e| e == "exr") {
        tracer.light()?.write(out)?;
    } else {
        let image = Image::new(&card, asked.size, Format::Color)?;
        tracer.to_screen(&image, &colors)?;
        let pixels = image.read(&mut Turns::new(&card)?)?;
        save(out, asked.size, &pixels)?;
    }
    println!(
        "{} after {:.1} s. {:?}",
        out.display(),
        began.elapsed().as_secs_f32(),
        tracer.done()
    );
    Ok(())
}

/// Ends the program when the card is busy with one work for too long, before the whole PC stands still. A driver that does not answer
/// must not keep that from happening, so one thread asks it and another looks at the clock.
fn watch(card: &Arc<Card>, asked: &Asked) {
    // the software driver takes its time, and holds up nobody
    let usual = if card.name().contains("llvmpipe") { 60.0 } else { 0.5 };
    let longest = Duration::from_secs_f32(asked.longest.unwrap_or(usual));
    let well = Arc::new(Mutex::new(Instant::now()));
    let (asks, answered, report) = (Arc::downgrade(card), well.clone(), asked.measure.clone());
    std::thread::spawn(move || {
        let mut last = 0;
        while let Some(card) = asks.upgrade() {
            let works = card.works();
            drop(card);
            if let Some([sent, done]) = works.filter(|[sent, done]| sent == done || *done != last) {
                last = done.min(sent);
                *answered.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // the card is closed: nothing left to watch
        *answered.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now() + Duration::from_secs(1 << 30);
    });
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(10));
            let since = well.lock().unwrap_or_else(PoisonError::into_inner).elapsed();
            if since > longest {
                let why = format!(
                    "STOPPED: the card was busy with one work for {:.2} s\n",
                    since.as_secs_f32()
                );
                eprint!("{why}");
                if let Some(mut file) = report.and_then(|r| std::fs::OpenOptions::new().append(true).open(r).ok()) {
                    let _ = file.write_all(why.as_bytes()); // it was said on the screen too
                }
                std::process::exit(3);
            }
        }
    });
}

fn save(to: &PathBuf, size: [u32; 2], pixels: &[u8]) -> Result<()> {
    let file = std::fs::File::create(to).with_context(|| format!("{} can't be written", to.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels)?;
    Ok(())
}
