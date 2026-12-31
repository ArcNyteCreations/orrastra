// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs a Python script on a scene without a window: for jobs at night, on servers, and in other people's tools.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_core::{Allow, Desk, Folders, LineKind, RENDER, SIMULATE, Script, Start, simulate_here};

const HELP: &str = "\
Runs a Python script on a scene, without a window.

  orrastra-run [scene.orrastra] --python job.py [options] [-- words for the script]
  orrastra-run [scene.orrastra] --code \"print(app.list_objects())\"

  --save      saves the scene to its file afterwards
  --trust     also runs the scripts in the scene that run when it is opened
  --safe      without add-ons and start scripts
  --offline   add-ons can't go online

What the script prints goes to the output, everything else to the error output. The exit code is 0 only when all went well.
The words after -- are in sys.argv.";

#[derive(Default)]
struct Job {
    scene: Option<PathBuf>,
    script: Option<Script>,
    save: bool,
    trust: bool,
    start: Start,
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some(SIMULATE) => return simulate_here(),
        Some(RENDER) => return orrastra_output::render_here(),
        _ => {}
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
    let mut job = Job::default();
    let mut given = vec![];
    while let Some(word) = words.next() {
        match &*word {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            "--python" => {
                let file = words.next().ok_or_else(|| anyhow!("Which script? --python job.py"))?;
                let code = std::fs::read_to_string(&file).with_context(|| format!("{file} can't be read"))?;
                job.script = Some(Script {
                    name: file,
                    code: code.trim_start_matches('\u{feff}').into(),
                    ..Script::default()
                });
            }
            "--code" => {
                job.script = Some(Script {
                    name: "code".into(),
                    code: words.next().ok_or_else(|| anyhow!("Which code? --code \"...\""))?,
                    ..Script::default()
                });
            }
            "--save" => job.save = true,
            "--trust" => job.trust = true,
            "--safe" => job.start.safe = true,
            "--offline" => job.start.offline = true,
            "--" => given.extend(words.by_ref()),
            word if word.starts_with('-') => bail!("There is no option {word}. --help lists them"),
            word => {
                ensure!(job.scene.is_none(), "One scene at a time: {word} is a second one");
                job.scene = Some(word.into());
            }
        }
    }
    match &mut job.script {
        Some(script) => script.given = given,
        None => bail!("There is nothing to run.\n\n{HELP}"),
    }
    Ok(Some(job))
}

fn run(job: Job) -> Result<bool> {
    let desk = Desk::open_in(
        Folders::usual(),
        Start {
            passing: true,
            ..job.start
        },
        || {},
    );
    desk.log_performance(None);
    orrastra_window::drops::open(&desk, Default::default());
    let said = desk.python().hear();
    let printer = std::thread::spawn(move || {
        for line in said {
            // whoever reads it may have gone: then there is nobody to tell
            let _ = match line.kind {
                LineKind::Printed => {
                    let mut out = std::io::stdout().lock();
                    out.write_all(line.text.as_bytes()).and_then(|()| out.flush())
                }
                _ => std::io::stderr().write_all(line.text.as_bytes()),
            };
        }
    });
    let mut opened = Ok(());
    desk.begin_here(|desk| {
        if let Some(scene) = &job.scene {
            opened = std::path::absolute(scene)
                .map_err(Into::into)
                .and_then(|path| desk.open_now(&path));
        }
    });
    let did = opened.and_then(|()| work(&desk, job));
    desk.close();
    desk.python().quiet();
    let _ = printer.join();
    did
}

fn work(desk: &Desk, job: Job) -> Result<bool> {
    if job.scene.is_some() {
        if job.trust {
            desk.allow(Allow::Once);
        } else if !desk.waiting().is_empty() {
            eprintln!("The scene has scripts that run by themselves. They did not: --trust lets them");
        }
        desk.wait_for_events();
    }
    let good = job.script.is_none_or(|s| desk.python().wait(desk, s));
    if job.save && good {
        desk.save_now()?;
        desk.wait_for_events();
    } else if desk.now().changed() {
        eprintln!("The scene was changed and not saved. --save does that, or app.save() in the script");
    }
    Ok(good)
}
