// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders a scene into files without a window: for servers, render farms and other people's tools. It is done when it ends.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_core::{
    Desk, Final, Finals, Folders, Progress, SIMULATE, Stage, Start, VideoOf, Wish, long, simulate_here,
};
use orrastra_output::{Awake, work};

const HELP: &str = "\
Renders a scene into files, without a window.

  orrastra-render scene.orrastra [options]

  --frames 1-48        these frames: 10-20, 1-48x2 or 1,5,9. Left out: what the scene says
  --frame 12           one frame as a still
  --camera NAME        through this camera only. Left out: the one in use, with the scene's cuts
  --output NAME        where the pictures go, such as renders/shot_####.exr. The ending says the format
  --video              also makes a video of the pictures once all are there; --set video_codec=prores and others say how
  --pictures NAME      renders nothing, and makes a video of pictures that are there, such as renders/shot_####.exr
  --set NAME=VALUE     another render setting for this time, such as --set spp=64. May be given many times
  --card NAME          the graphics card, by a part of its name
  --anyway             also when files are missing that the scene uses
  --quiet              says nothing but what went wrong

How far it is goes to the error output, and the name of each file that was made to the output, a line each.
Files that are there stay as they are, unless Overwrite is on in the scene or --set overwrite=true is given.
The exit code is 0 when all pictures are made, 1 when some could not be, and 2 when nothing could begin.";

/// How far it is, is said so often: it ends up in logs.
const SAYS: Duration = Duration::from_secs(5);

struct Job {
    scene: PathBuf,
    wish: Wish,
    card: Option<String>,
    quiet: bool,
}

fn main() -> ExitCode {
    if std::env::args().nth(1).is_some_and(|a| a == SIMULATE) {
        return simulate_here();
    }
    match read(std::env::args().skip(1)).and_then(|j| j.map_or(Ok(true), run)) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::from(2)
        }
    }
}

/// None when only the help was asked for.
fn read(mut words: impl Iterator<Item = String>) -> Result<Option<Job>> {
    let (mut scene, mut wish, mut card, mut quiet) = (None, Wish::default(), None, false);
    while let Some(word) = words.next() {
        let mut next = |what: &str| words.next().ok_or_else(|| anyhow!("{what} is missing after {word}"));
        match &*word {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            "--frames" => wish.frames = Some(next("The list of frames")?),
            "--frame" => {
                let frame = next("The frame")?;
                wish.still = true;
                wish.frame = Some(frame.parse().map_err(|_| anyhow!("{frame} is no frame"))?);
            }
            "--camera" => wish.camera = Some(next("The camera")?.as_str().into()),
            "--output" => wish.set("output", &next("The name")?)?,
            "--set" => {
                let set = next("The setting")?;
                let (name, value) = set.split_once('=').context("Write --set name=value")?;
                wish.set(name, value)?;
            }
            "--video" => wish.set("video", "true")?,
            "--pictures" => wish.video_of = Some(VideoOf::Named(next("The name")?.as_str().into())),
            "--card" => card = Some(next("The card")?),
            "--anyway" => wish.anyway = true,
            "--quiet" => quiet = true,
            word if word.starts_with('-') => bail!("There is no option {word}. --help lists them"),
            word => {
                ensure!(scene.is_none(), "One scene at a time: {word} is a second one");
                scene = Some(word.into());
            }
        }
    }
    let scene = scene.with_context(|| format!("Which scene?\n\n{HELP}"))?;
    Ok(Some(Job {
        scene,
        wish,
        card,
        quiet,
    }))
}

fn run(job: Job) -> Result<bool> {
    let start = Start {
        passing: true,
        safe: true,
        ..Start::default()
    };
    let desk = Desk::open_in(Folders::usual(), start, || {});
    desk.log_performance(None);
    let path = std::path::absolute(&job.scene)?;
    let asked = desk
        .open_now(&path)
        .and_then(|()| desk.final_of(&desk.now(), &job.wish));
    let local = desk.folders().map_or_else(std::env::temp_dir, |f| f.local.clone());
    desk.close();
    let (mut one, scene) = asked?;
    one.card = job.card.map_or(one.card, |c| c.as_str().into());
    let (finals, turn) = own(&local)?;
    finals.add(&one, &scene)?;
    let _awake = Awake::keep();
    let over = AtomicBool::new(false);
    let did = std::thread::scope(|scope| {
        scope.spawn(|| {
            let (mut told, mut said) = (vec![], Instant::now());
            loop {
                let last = over.load(Ordering::Acquire);
                name_files(&finals, &one, &mut told);
                if last {
                    break;
                }
                if !job.quiet && said.elapsed() > SAYS {
                    said = Instant::now();
                    if let Some(now) = finals.progress(&one.id) {
                        eprintln!("{}", line(&now, &one));
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let did = work(&finals, &one.id);
        over.store(true, Ordering::Release);
        did
    });
    let now = finals.progress(&one.id).unwrap_or_default();
    drop(turn);
    let _ = std::fs::remove_dir_all(finals.folder()); // else the next one does
    did?;
    let all = now.stage == Stage::Done;
    let video = now.file.as_ref().filter(|f| Some(*f) == one.video.as_ref());
    if let Some(video) = video {
        println!("{}", video.display());
    }
    if !job.quiet && one.renders {
        eprintln!(
            "{} pictures made, {} were there, in {}",
            now.done,
            now.skipped,
            long(now.spent)
        );
    }
    for (frame, why) in &now.failed {
        eprintln!("Frame {frame}: {why}");
    }
    for (what, frame) in &now.lacks {
        eprintln!("NOT WHOLE from frame {frame}: {what}");
    }
    if !all || !now.why.is_empty() {
        eprintln!("{}", now.why);
    }
    ensure!(
        all || !one.renders || now.done > 0 || !now.failed.is_empty(),
        "Nothing was rendered"
    );
    Ok(all)
}

/// A list of its own, so that several can run beside each other and beside a window. Takes away what others left that were ended by force.
fn own(local: &Path) -> Result<(Finals, std::fs::File)> {
    const NAME: &str = "render-by-command-";
    for left in std::fs::read_dir(local).into_iter().flatten().flatten() {
        // one that was just made may not be held yet by who made it
        let old = |m: std::fs::Metadata| m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 60));
        if left.file_name().to_string_lossy().starts_with(NAME) && left.metadata().is_ok_and(old) {
            let turn = Finals::new(left.path()).go();
            if let Ok(Some(turn)) = turn {
                drop(turn);
                let _ = std::fs::remove_dir_all(left.path()); // it only takes up room
            }
        }
    }
    let finals = Finals::new(local.join(format!("{NAME}{}", std::process::id())));
    let turn = finals.go()?.context("Another program renders here")?;
    Ok((finals, turn))
}

fn name_files(finals: &Finals, one: &Final, told: &mut Vec<i64>) {
    let mut out = std::io::stdout().lock();
    for frame in finals.made(&one.id) {
        if !told.contains(&frame) {
            told.push(frame);
            let _ = writeln!(out, "{}", one.file(frame).display()).and_then(|()| out.flush()); // whoever read it may have gone
        }
    }
}

fn line(now: &Progress, one: &Final) -> String {
    let mut parts = vec![];
    if !now.does.is_empty() {
        parts.push(now.does.clone());
        let frame = now.frame.map_or(String::new(), |f| format!("frame {f}, "));
        parts.push(format!("{frame}{:.0} %", now.part * 100.0));
    }
    let over = now.done + now.skipped + now.failed.len();
    if one.renders {
        parts.push(format!("{over} of {} pictures", one.frames.len()));
    }
    parts.extend(now.left.map(|left| format!("{} left", long(left))));
    parts.join(" | ")
}
