// SPDX-License-Identifier: GPL-3.0-or-later
//! The measuring run: the same moves a hand makes, without a window, timed. `orrastra-cutting --measure FOLDER [1920x1080]`.

use std::collections::VecDeque;
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_field::{Edge, Outline, Place};
use orrastra_gpu::{Card, Format, Image, Turns};

use crate::look::{Counter, Look, Shown};
use crate::marks::Letters;
use crate::part::{Cut, Kind, example};
use crate::tool::{Button, Tool};

/// One picture at 60 a second, in milliseconds.
const TURN: f32 = 1000.0 / 60.0;
/// The longest a cut may trail behind the hand and still feel held by it: usually, and in 99 of 100 pictures. The screen
/// adds its own delay.
const HELD: [f32; 2] = [1.5 * TURN, 2.0 * TURN];
/// What one piece of work may take of the card, so that a window beside it stays smooth (docs/DESIGN.md).
const SLICE: f32 = 4.0;
/// Pictures for each case of the report, unless the time runs out first.
const PICTURES: usize = 240;
pub const REPORT: &str = "cutting-report.txt";
const PATIENCE: Duration = Duration::from_secs(2);
/// Pictures the first drag of a case is judged by.
const FIRST: usize = 4;

pub fn shown(tool: &Tool, letters: &Letters) -> Shown {
    Shown {
        recipe: tool.recipe(),
        camera: tool.camera,
        lit: tool.lit(),
        marks: tool.marks(letters).0,
        held: tool.holds(),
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

/// How to read the report.
const HOW: &str = "\
Times are in milliseconds: middle / 99 of 100 / worst.
Wait: from the hand's move until its picture is done, so how far the cut trails behind the hand. The screen adds its own.
First: the worst wait of the first 4 pictures of a drag. The very first case starts cold.
Let go: from letting go until the picture with the finished cut is done.
Picture: from one picture to the next, so how smoothly it moves.
Card: what the graphics card worked on one picture, and how much of that is over the 4 ms one piece of work may take.
A pixel: how often one picture asks for the part's shape for each pixel, and how many solids that takes. The same on every
card, it says why a case is slow. A pixel that the cut doesn't touch stays as it was and asks nothing.
Hand: what the program itself needs to follow the pointer (middle / worst). Last, the parts of the card's work.
A case keeps up when the wait is under 25 in the middle and 33.3 in 99 of 100, and a picture under 16.7 in 99 of 100.
";

struct Run {
    hand: Vec<f32>,
    /// From one picture to the next.
    turn: Vec<f32>,
    /// From the hand's move until its picture is done.
    wait: Vec<f32>,
    /// The worst wait of the first pictures.
    first: f32,
    /// From letting go until the picture with the finished cut is done.
    let_go: f32,
    card: Vec<f32>,
    /// The parts of that, added up over all pictures.
    parts: Vec<(&'static str, f32)>,
    /// Values worked out for each pixel of one picture, and solids for them.
    asked: [f32; 2],
    moved: bool,
}

/// Draws while `step` moves the hand, as fast as the card goes, one ray in every pixel. Then lets go.
fn run(
    card: &Arc<Card>,
    look: &mut Look,
    letters: &Letters,
    tool: &mut Tool,
    mut step: impl FnMut(&mut Tool, usize),
) -> Result<Run> {
    let mut turns = Turns::new(card)?;
    let canvas = Image::new(card, tool.camera.size.map(|s| s as u32), Format::Color)?;
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1e3;
    let old = (tool.cuts.clone(), tool.camera);
    let (mut hand, mut turn, mut wait, mut took) = (vec![], vec![], vec![], vec![]);
    let mut parts = vec![];
    look.fixed = Some(1);
    let started = Instant::now();
    let mut last = Instant::now();
    let mut open = VecDeque::new(); // the moves whose pictures the card is at
    for i in 0..PICTURES {
        let asked = Instant::now();
        step(tool, i);
        let shown = shown(tool, letters);
        hand.push(ms(asked));
        let mut work = turns.begin(Duration::MAX)?.context("the card did not answer")?;
        // a turn begins when the picture before the last is done
        if open.len() == 2 {
            wait.push(ms(open.pop_front().expect("two")));
        }
        open.push_back(asked);
        let card: f32 = work.times().iter().map(|t| t.1).sum();
        let new = work.times().to_vec();
        look.draw(&mut work, &canvas, &shown)?;
        work.send()?;
        if i >= FIRST {
            turn.push(ms(last));
            took.push(card);
            for (name, ms) in new {
                match parts.iter_mut().find(|p: &&mut (&str, f32)| p.0 == name) {
                    Some(part) => part.1 += ms,
                    None => parts.push((name, ms)),
                }
            }
        }
        last = Instant::now();
        if started.elapsed() > PATIENCE && i > 2 * FIRST {
            break;
        }
    }
    let moved = (tool.cuts.clone(), tool.camera) != old;
    let mut once = |look: &mut Look, tool: &Tool| {
        let mut work = turns.begin(Duration::MAX)?.context("the card did not answer")?;
        look.draw(&mut work, &canvas, &shown(tool, letters))?;
        work.send()?;
        turns.finish()
    };
    // one more step of the hand, only to be counted
    step(tool, PICTURES);
    look.counter = Some(Counter::new(card)?);
    once(look, tool)?;
    let pixels = tool.camera.size[0] * tool.camera.size[1];
    let counted = look.counter.take().expect("just set").read().map(|c| c as f32 / pixels);
    let asked = Instant::now();
    tool.released(Button::Left);
    once(look, tool)?;
    let let_go = ms(asked);
    look.fixed = None;
    let first = wait.drain(..FIRST).fold(0.0, f32::max);
    Ok(Run {
        hand,
        turn,
        wait,
        first,
        let_go,
        parts: parts.iter().map(|&(n, ms)| (n, ms / took.len() as f32)).collect(),
        card: took,
        asked: counted,
        moved,
    })
}

/// 50 cuts, half of them cut into each other on a spot as big as a palm, as real work does it. The cells help least there.
fn stacked() -> Vec<Cut> {
    let mut cuts = example(50);
    let kinds = [Outline::Box, Outline::Circle, Outline::Sides(6)];
    for (i, cut) in cuts.iter_mut().skip(25).enumerate() {
        let k = i as f32;
        let at = [k * 0.755 % 1.0, k * 0.57 % 1.0].map(|x| 80.0 * x - 40.0);
        let size = 8.0 + 3.0 * (i % 5) as f32;
        let outline = kinds[i % 3];
        *cut = Cut {
            place: Place::on([at[0] - 95.0, at[1], 40.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: Kind::Cut,
            outline,
            half: [size, if outline == Outline::Box { 0.7 * size } else { size }],
            depth: 8.0 + 2.0 * (i % 7) as f32,
            bevel: Edge {
                size: 0.8 + 0.4 * (i % 4) as f32,
                flat: i % 2 == 0,
            },
            turn: 25.0 * k % 90.0,
            ..*cut
        };
    }
    cuts
}

/// A new cutter in front of a part, seen from one of three places.
fn ready(size: [f32; 2], cuts: Vec<Cut>, view: &str) -> Tool {
    let mut tool = Tool::new(size, 1.0);
    tool.cuts = cuts;
    match view {
        "close" => (tool.camera.target, tool.camera.far) = ([-90.0, -10.0, 34.0], 260.0),
        // rays that run along a face have the longest way to go
        "flat" => (tool.camera.target, tool.camera.far, tool.camera.pitch) = ([-60.0, -30.0, 40.0], 420.0, 0.1),
        _ => {}
    }
    tool
}

/// Moves of a hand that draws a cut: down, along, and round in small steps. `by` is how far it goes in pixels.
fn draw_a_cut(from: [f32; 2], by: [f32; 2]) -> impl FnMut(&mut Tool, usize) {
    move |tool, i| {
        if i == 0 {
            tool.moved(from);
            tool.pressed(Button::Left);
        }
        let t = i as f32 * 0.05;
        tool.moved([
            from[0] + by[0] * (1.0 + 0.8 * t.sin()),
            from[1] + by[1] * (1.0 + 0.7 * t.cos()),
        ]);
    }
}

/// Turns the view, so every pixel is new in every picture.
fn turn(tool: &mut Tool, i: usize) {
    let [x, y] = tool.camera.size.map(|s| 0.5 * s);
    if i == 0 {
        tool.moved([x, y]);
        tool.pressed(Button::Middle);
    }
    let t = i as f32 * 0.05;
    tool.moved([x + 60.0 * t.sin(), y + 20.0 * (1.0 - t.cos())]);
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

/// What the hand does for one picture, whose number, counted from 0, it gets.
pub type Step = Box<dyn FnMut(&mut Tool, usize)>;

/// A part with a tool in front of it, and what the hand does there.
pub struct Case {
    pub name: String,
    pub tool: Tool,
    pub step: Step,
}

/// Everything that is measured, in pictures of this size.
pub fn cases(size: [f32; 2]) -> Result<Vec<Case>> {
    let mut all = vec![];
    for view in ["whole", "close", "flat"] {
        let parts = [0, 10, 25, 50].map(|many| (format!("{many:>2} cuts"), example(many)));
        for (name, cuts) in parts.into_iter().chain([("50 stacked".into(), stacked())]) {
            let tool = || ready(size, cuts.clone(), view);
            let mut add = |what: &str, tool: Tool, step: Step| {
                let name = format!("{name}, {view}, {what}");
                all.push(Case { name, tool, step });
            };
            let from = tool()
                .camera
                .seen([20.0, -60.0, 40.0])
                .context("the block is in view")?;
            let from = if view == "close" { size.map(|s| 0.4 * s) } else { from };
            add("draw a new cut", tool(), Box::new(draw_a_cut(from, [60.0, 45.0])));
            add(
                "draw a big one",
                tool(),
                Box::new(draw_a_cut(from, size.map(|s| 0.15 * s))),
            );
            add("turn the view", tool(), Box::new(turn));
            let mut old = tool();
            if let Some(step) = move_a_cut(&mut old, cuts.len() / 2) {
                add("move an old one", old, Box::new(step));
            }
        }
    }
    Ok(all)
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
        "Cutting test on {}\nProgram {}, programs for the card ready in {:.0} ms\n\n{HOW}\n",
        card.name(),
        env!("CARGO_PKG_VERSION"),
        started.elapsed().as_secs_f32() * 1e3,
    );
    let mut failed = 0;
    for &[width, height] in sizes {
        writeln!(said, "{width} x {height}, one ray a pixel")?;
        let size = [width as f32, height as f32];
        let mut line = |what: &str, mut run: Run| {
            let [picture, wait, card, hand] =
                [&mut run.turn, &mut run.wait, &mut run.card, &mut run.hand].map(|t| spread(t));
            let held = wait[0] < HELD[0] && wait[1] < HELD[1];
            let good = run.moved && held && picture[1] < TURN;
            failed += usize::from(!good);
            let three = |[a, b, c]: [f32; 3]| format!("{a:6.1} /{b:6.1} /{c:6.1}");
            writeln!(
                said,
                "{what:<34} {:<9} wait {}   first {:6.1}   let go {:6.1}   picture {}   card {} ({:2.0}% over a slice)   \
                 a pixel {:4.1} values, {:4.1} solids   hand {:.2} /{:.2}   {}",
                match (run.moved, good) {
                    (false, _) => "NO CUT",
                    (_, true) => "keeps up",
                    _ => "TOO SLOW",
                },
                three(wait),
                run.first,
                run.let_go,
                three(picture),
                three(card),
                100.0 * (1.0 - SLICE / card[0]).max(0.0),
                run.asked[0],
                run.asked[1],
                hand[0],
                hand[2],
                run.parts
                    .iter()
                    .map(|(n, ms)| format!("{n} {ms:.1}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        };
        for Case {
            name,
            mut tool,
            mut step,
        } in cases(size)?
        {
            line(&name, run(&card, &mut look, &letters, &mut tool, &mut step)?)?;
        }
        writeln!(said)?;
    }
    match failed {
        0 => writeln!(said, "Every case keeps up with the hand.")?,
        n => writeln!(said, "{n} cases don't keep up with the hand.")?,
    }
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
