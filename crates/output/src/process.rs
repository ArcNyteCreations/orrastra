// SPDX-License-Identifier: GPL-3.0-or-later
//! The processes that render. One goes through the list of finals and has nothing that can break: no card and no scene. It starts another
//! for each final, and starts that again when a driver or a mistake of ours took it down.

use std::process::{Child, Command, ExitCode, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use orrastra_core::{Finals, Progress, RENDER, Stage, apart};

use crate::work::work;

/// So many ends in a row without getting further, and the frame counts as failed.
const TRIES: usize = 3;
/// So many frames in a row that failed so, and nothing more is tried.
const FRAMES: usize = 3;

/// All that a program started with [`RENDER`] does.
pub fn render_here() -> ExitCode {
    let mut words = std::env::args_os().skip(2);
    let Some(folder) = words.next() else {
        eprintln!("Orrastra starts this by itself, to render");
        return ExitCode::FAILURE;
    };
    let finals = Finals::new(folder);
    let did = match words.next() {
        None => go_through(&finals),
        Some(id) => {
            end_with_the_other();
            let _awake = Awake::keep();
            work(&finals, &id.to_string_lossy())
        }
    };
    match did {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Renders one after the other until there are none.
fn go_through(finals: &Finals) -> Result<()> {
    loop {
        let mut turn = finals.go()?;
        for _ in 0..20 {
            if turn.is_some() {
                break;
            }
            // most likely someone only looks whether it is taken
            std::thread::sleep(Duration::from_millis(25));
            turn = finals.go()?;
        }
        let Some(turn) = turn else {
            return Ok(()); // the other one takes care of all
        };
        finals.has_started();
        while let Some(id) = finals.next() {
            one(finals, &id)?;
        }
        drop(turn);
        if finals.next().is_none() {
            return Ok(()); // whoever adds one from here on sees that nobody is there
        }
    }
}

/// Has one rendered, by as many processes as it takes.
fn one(finals: &Finals, id: &str) -> Result<()> {
    let mut best = far(&finals.progress(id).unwrap_or_default());
    let (mut tries, mut frames, mut done) = (0, 0, 0);
    loop {
        let mut child = start(finals, id)?;
        let held = child.stdin.take(); // `wait` would close it, and the child end
        let ended = child.wait()?;
        drop(held);
        let mut now = finals.progress(id).unwrap_or_default();
        let wanted = finals.wanted(id);
        if now.stage.is_over() || now.stage == Stage::Paused {
            return Ok(());
        }
        if wanted.pause && !wanted.stop {
            now.stage = Stage::Paused; // it ended before it could say so
            return finals.say(id, &now);
        }
        if wanted.stop {
            now.stage = Stage::Stopped;
            return finals.say(id, &now);
        }
        finals.log(id, &format!("Its process ended without a word ({ended})"));
        if now.done > done {
            (frames, done) = (0, now.done); // a picture came out since the last frame that failed
        }
        let there = far(&now);
        tries = if there > best { 1 } else { tries + 1 };
        best = best.max(there);
        if tries < TRIES {
            continue;
        }
        let why = "Its process ended without a word, three times in a row";
        let frame = now.frame.filter(|_| frames + 1 < FRAMES);
        let total = finals.get(id).map_or(1, |f| f.frames.len());
        match frame {
            Some(frame) if total > 1 => {
                now.failed.push((frame, why.into()));
                finals.say(id, &now)?;
                (tries, frames) = (0, frames + 1);
            }
            _ => {
                (now.stage, now.why) = (Stage::Failed, why.into());
                return finals.say(id, &now);
            }
        }
    }
}

/// To compare how far it came: pictures that are over, and samples of the one after.
fn far(now: &Progress) -> (usize, u64) {
    (now.done + now.skipped + now.failed.len(), (now.part * 1e6) as u64)
}

fn start(finals: &Finals, id: &str) -> Result<Child> {
    let program = std::env::current_exe().context("Orrastra can't find itself")?;
    let mut command = Command::new(program);
    apart(command.arg(RENDER).arg(finals.folder()).arg(id)).stdin(Stdio::piped());
    match command.spawn() {
        Ok(child) => Ok(child),
        Err(e) => bail!("The process that renders can't start: {e}"),
    }
}

/// When the process that started this one is ended by force, the next one starts another for the same final. So this one must go.
fn end_with_the_other() {
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        std::process::exit(1);
    });
}

/// The PC doesn't go to sleep as long as this is there. The screen may.
pub struct Awake;

impl Awake {
    pub fn keep() -> Awake {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
            // SAFETY: it only sets what this thread asks of the system, and may be called at any time.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        }
        Awake
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            // SAFETY: as above.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        }
    }
}
