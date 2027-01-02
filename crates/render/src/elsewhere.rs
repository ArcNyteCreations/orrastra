// SPDX-License-Identifier: GPL-3.0-or-later
//! Programs that are made ahead, by this same program started once more: see [`Card::make_elsewhere`].

use std::process::{Command, ExitCode, Stdio};
use std::sync::OnceLock;

use anyhow::{Context, Result};
use orrastra_gpu::{Card, Code};

use crate::programs;

/// The first argument of such a process, which then only calls [`make_here`].
pub const MAKE: &str = "--make-program";

static ANSWERS: OnceLock<()> = OnceLock::new();

/// Says that this program goes to [`make_here`] when it is started with [`MAKE`]. Without that nothing is made ahead for later.
pub fn can_make_elsewhere() {
    let _ = ANSWERS.set(());
}

pub(crate) fn can() -> bool {
    ANSWERS.get().is_some()
}

/// What the other process does: makes the one program it was started for, and ends.
pub fn make_here() -> ExitCode {
    match make() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn make() -> Result<()> {
    let mut words = std::env::args_os().skip(2);
    let mut next = || {
        words
            .next()
            .context("Orrastra starts this by itself, to make a program ready")
    };
    let (folder, card, name) = (next()?, next()?, next()?);
    let all = programs::all();
    let mut all = all.iter().filter(|(code, entry)| *code.name_of(entry) == *name);
    let (code, entry) = all.next().context("there is no such program")?;
    orrastra_gpu::make_for_another(folder.as_ref(), &card.to_string_lossy(), *code, entry)
}

/// Gives whether the program is there now.
pub(crate) fn make_elsewhere(card: &Card, (code, entry): (Code, &str), goes_on: impl Fn() -> bool) -> bool {
    let (Ok(program), Some(folder)) = (std::env::current_exe(), card.programs_folder()) else {
        return false;
    };
    let mut command = Command::new(program);
    command.arg(MAKE).arg(folder).arg(card.name()).arg(code.name_of(entry));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000 | 0x4000); // no console window, and below the others in line
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    card.make_elsewhere(code, entry, &mut command, goes_on)
}
