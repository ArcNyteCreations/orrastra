// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes and their files.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};

use orrastra_scene::{Kind, Setting};

use super::{Args, Command, Run, plain, text};
use crate::Urgency;

pub(super) fn list() -> Vec<Command> {
    let outside = Run::Outside;
    vec![
        Command {
            keys: &["Ctrl+N"],
            words: "empty clear",
            ..plain(
                "new_scene",
                "New",
                ("File", 0),
                "Start an empty scene",
                outside(|d, s, _| {
                    d.put(orrastra_scene::Scene::new(), None, s.version, true);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+O"],
            words: "load file",
            inputs: vec![text("path", "File", "The scene file to open")],
            ..plain(
                "load_scene",
                "Open...",
                ("File", 0),
                "Open a scene file",
                outside(|d, s, a| {
                    d.open_file(path(a)?, s.version, || {});
                    Ok(())
                }),
            )
        },
        Command {
            words: "practice demo test big hall",
            ..plain(
                "open_practice",
                "Storage Hall",
                ("File", 0),
                "Open a made-up scene of 2,406 objects and 5,032 nodes, to try things in",
                outside(|d, s, _| {
                    let (desk, over) = (d.clone(), s.version);
                    let put = move |scene| match scene {
                        Ok(scene) => desk.put(scene, None, over, true),
                        Err(e) => desk.tell(&format!("{e:#}"), true),
                    };
                    d.jobs()
                        .start("open", "Building the hall", Urgency::Hand, |_| Ok(crate::hall()), put);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+S"],
            words: "write store",
            inputs: vec![replace()],
            ..plain(
                "save",
                "Save",
                ("File", 1),
                "Save the scene to its file",
                outside(|d, s, a| {
                    let path = s
                        .file
                        .clone()
                        .ok_or_else(|| anyhow!("Use Save As first: this scene has no file yet"))?;
                    d.save_file(s, path, a.is("replace"));
                    Ok(())
                }),
            )
        },
        Command {
            words: "crash lost autosave last session unsaved",
            ..plain(
                "recover",
                "Recover...",
                ("File", 0),
                "Open work that was not saved: after a crash, or closed in the last 7 days",
                Run::Window(|l, _| l.recover = true),
            )
        },
        Command {
            keys: &["Ctrl+Shift+S"],
            words: "write store copy",
            inputs: vec![text("path", "File", "Where to save the scene")],
            ..plain(
                "save_scene",
                "Save As...",
                ("File", 1),
                "Save the scene to a new file",
                outside(|d, s, a| {
                    let mut path = path(a)?;
                    if path.extension().is_none() {
                        path.set_extension("orrastra");
                    }
                    d.save_file(s, path, true);
                    Ok(())
                }),
            )
        },
    ]
}

fn path(args: &Args) -> Result<PathBuf> {
    match args.text("path") {
        "" => bail!("Which file?"),
        path => Ok(PathBuf::from(path)),
    }
}

fn replace() -> Setting {
    Setting {
        kind: Kind::Switch,
        default: false.into(),
        ..text(
            "replace",
            "Replace",
            "Also when someone else changed the file since. Theirs is kept beside it",
        )
    }
}
