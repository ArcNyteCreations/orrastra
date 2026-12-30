// SPDX-License-Identifier: GPL-3.0-or-later
//! The measuring run: the same moves a hand makes, without a window, timed. `orrastra-cutting --measure FOLDER [1920x1080]`.

use std::collections::VecDeque;
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_gpu::{Card, Format, Image, Turns};

use crate::look::{Look, Shown};
use crate::marks::Letters;
use crate::part::example;
use crate::tool::{Button, Tool};

/// One picture at 60 a second, in milliseconds.
const TURN: f32 = 1000.0 / 60.0;
/// Pictures for each line of the report, unless the time runs out first.
const PICTURES: usize = 240;
pub const REPORT: &str = "cutting-report.txt";
const PATIENCE: Duration = Duration::from_secs(3);

pub fn shown(tool: &Tool, letters: &Letters) -> Shown {
    Shown {
        recipe: tool.recipe(),
        camera: tool.camera,
        lit: tool.lit(),
        marks: tool.marks(letters).0,
    }
}

/// Middle, 99 of 100, and worst.
fn spread(times: &mut [f32]) -> [f32; 3] {
    times.sort_by(f32::total_cmp);
    let at = |share: f32| {
        times
            .get((share * (times.len() as f32 - 1.0)) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    [at(0.5), at(0.99), at(1.0)]
}

struct Run {
    hand: Vec<f32>,
    /// From one picture to the next.
    turn: Vec<f32>,
    /// From the hand's move until its picture is done.
    wait: Vec<f32>,
    card: Vec<f32>,
}

/// Draws while `step` moves the hand, as fast as the card goes, one ray in every pixel.
fn run(
    card: &Arc<Card>,
    look: &mut Look,
    letters: &Letters,
    tool: &mut Tool,
    mut step: impl FnMut(&mut Tool, usize),
) -> Result<Run> {
    let mut turns = Turns::new(card)?;
    let canvas = Image::new(card, tool.camera.size.map(|s| s as u32), Format::Color)?;
    let mut run = Run {
        hand: vec![],
        turn: vec![],
        wait: vec![],
        card: vec![],
    };
    look.fixed = Some(1);
    let started = Instant::now();
    let mut last = Instant::now();
    let mut open = VecDeque::new(); // the moves whose pictures the card is at
    for i in 0..PICTURES {
        let asked = Instant::now();
        step(tool, i);
        let shown = shown(tool, letters);
        run.hand.push(asked.elapsed().as_secs_f32() * 1e3);
        let mut work = turns.begin(Duration::MAX)?.context("the card did not answer")?;
        // a turn begins when the picture before the last is done
        if open.len() == 2 {
            let asked: Instant = open.pop_front().expect("two");
            run.wait.push(asked.elapsed().as_secs_f32() * 1e3);
        }
        open.push_back(asked);
        let took: f32 = work.times().iter().map(|t| t.1).sum();
        look.draw(&mut work, &canvas, &shown)?;
        work.send()?;
        // the first pictures also make the memory they need
        if i > 3 {
            run.turn.push(last.elapsed().as_secs_f32() * 1e3);
            run.card.push(took);
        }
        last = Instant::now();
        if started.elapsed() > PATIENCE && i > 5 {
            break;
        }
    }
    turns.finish()?;
    look.fixed = None;
    Ok(run)
}

/// Moves of a hand that draws a cut: down, along, and round in small steps.
fn draw_a_cut(from: [f32; 2]) -> impl FnMut(&mut Tool, usize) {
    move |tool, i| {
        if i == 0 {
            tool.moved(from);
            tool.pressed(Button::Left);
        }
        let t = i as f32 * 0.05;
        tool.moved([from[0] + 60.0 + 50.0 * t.sin(), from[1] + 45.0 + 30.0 * t.cos()]);
    }
}

/// Moves an old cut by its middle handle.
fn move_a_cut(tool: &mut Tool, which: usize) -> Option<impl FnMut(&mut Tool, usize) + use<>> {
    tool.selected = Some(which);
    let from = tool.camera.seen(tool.cuts.get(which)?.place.at)?;
    Some(move |tool: &mut Tool, i: usize| {
        if i == 0 {
            tool.moved(from);
            tool.pressed(Button::Left);
        }
        let t = i as f32 * 0.05;
        tool.moved([from[0] + 25.0 * t.sin(), from[1] + 25.0 * (1.0 - t.cos())]);
    })
}

/// Adds to the report in this folder.
pub fn report(folder: &Path, said: &str) -> Result<()> {
    let file = std::fs::File::options()
        .append(true)
        .create(true)
        .open(folder.join(REPORT));
    file.and_then(|mut f| std::io::Write::write_all(&mut f, said.as_bytes()))
        .with_context(|| format!("{REPORT} can't be written in {}", folder.display()))
}

/// Measures every case at each size, and writes to `folder` how it went and two finished pictures.
pub fn measure(folder: &Path, sizes: &[[u32; 2]]) -> Result<()> {
    let card = Arc::new(Card::open(None)?);
    let letters = Letters::new(14.0)?;
    let started = Instant::now();
    let mut look = Look::new(&card, &letters)?;
    let mut said = format!(
        "Cutting test on {}\nProgram {}, programs for the card ready in {:.0} ms\n\n",
        card.name(),
        env!("CARGO_PKG_VERSION"),
        started.elapsed().as_secs_f32() * 1e3,
    );
    let mut failed = 0;
    for &[width, height] in sizes {
        let size = [width as f32, height as f32];
        writeln!(
            said,
            "{width} x {height}, one ray a pixel, times in ms (middle / 99 of 100 / worst)"
        )?;
        for close in [false, true] {
            for many in [0, 10, 25, 50] {
                let mut line = |what: &str, mut run: Run| {
                    let [picture, wait, card, hand] =
                        [&mut run.turn, &mut run.wait, &mut run.card, &mut run.hand].map(|t| spread(t));
                    let good = picture[1] < TURN;
                    failed += usize::from(!good);
                    let three = |[a, b, c]: [f32; 3]| format!("{a:6.1} /{b:6.1} /{c:6.1}");
                    writeln!(
                        said,
                        "{many:>2} cuts, {}, {what:<16} picture {}   wait {}   card {}   hand {:5.2} /{:5.2}   {}",
                        if close { "close" } else { "whole" },
                        three(picture),
                        three(wait),
                        three(card),
                        hand[0],
                        hand[2],
                        if good { "60 a second" } else { "TOO SLOW" },
                    )
                };
                let fresh = || {
                    let mut tool = Tool::new(size, 1.0);
                    tool.cuts = example(many);
                    if close {
                        tool.camera.target = [-90.0, -10.0, 34.0];
                        tool.camera.far = 260.0;
                    }
                    tool
                };
                let mut tool = fresh();
                let from = tool.camera.seen([20.0, -60.0, 40.0]).context("the block is in view")?;
                let from = if close { size.map(|s| 0.4 * s) } else { from };
                line(
                    "draw a new cut",
                    run(&card, &mut look, &letters, &mut tool, draw_a_cut(from))?,
                )?;
                let mut tool = fresh();
                if let Some(step) = move_a_cut(&mut tool, many / 2) {
                    line("move an old one", run(&card, &mut look, &letters, &mut tool, step)?)?;
                }
            }
        }
        writeln!(said)?;
    }
    writeln!(
        said,
        "{}\nPicture: from one picture to the next, so how smoothly it moves.\n\
         Wait: from the hand's move until its picture is done, so how far the cut trails behind the hand. It is longer than\n\
         a picture, because the next one is prepared while the card draws. The screen adds its own delay.\n\
         Card: what the graphics card worked on one picture. Hand: what the program needs to follow the pointer (middle / worst).",
        match failed {
            0 => "Every case gives 60 pictures a second.".into(),
            n => format!("{n} cases are slower than 60 pictures a second."),
        }
    )?;
    println!("{said}");
    report(folder, &said)?;
    let size = *sizes.first().context("no size to measure")?;
    for (name, target, far) in [
        ("whole", [0.0, 0.0, 10.0], 900.0),
        ("close", [-120.0, -50.0, 34.0], 110.0),
    ] {
        let mut tool = Tool::new(size.map(|s| s as f32), 1.0);
        tool.cuts = example(50);
        (tool.camera.target, tool.camera.far) = (target, far);
        picture(
            &card,
            &mut look,
            &shown(&tool, &letters),
            &folder.join(format!("{name}.bmp")),
        )?;
    }
    Ok(())
}

/// The finished picture, as a file.
pub fn picture(card: &Arc<Card>, look: &mut Look, shown: &Shown, file: &Path) -> Result<()> {
    let size = shown.camera.size.map(|s| s as u32);
    let pixels = draw(card, look, shown)?;
    let mut bytes = b"BM".to_vec();
    let long = pixels.len() as u32;
    // sizes, 32 bits a pixel, the first row on top
    let head = [
        54 + long,
        0,
        54,
        40,
        size[0],
        size[1].wrapping_neg(),
        1 | 32 << 16,
        0,
        long,
        2835,
        2835,
        0,
        0,
    ];
    bytes.extend(head.iter().flat_map(|n| n.to_le_bytes()));
    bytes.extend(pixels.as_chunks().0.iter().flat_map(|&[r, g, b, _]| [b, g, r, 255]));
    std::fs::write(file, bytes).with_context(|| format!("{} can't be written", file.display()))
}

/// Red, green, blue and alpha of every pixel, with all rays.
pub fn draw(card: &Arc<Card>, look: &mut Look, shown: &Shown) -> Result<Vec<u8>> {
    let mut turns = Turns::new(card)?;
    let canvas = Image::new(card, shown.camera.size.map(|s| s as u32), Format::Color)?;
    loop {
        let mut work = turns.begin(Duration::MAX)?.context("the card did not answer")?;
        look.draw(&mut work, &canvas, shown)?;
        work.send()?;
        if look.finished() {
            return canvas.read(&mut turns);
        }
    }
}
