// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs.

use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use orrastra_exchange::{ENDINGS, Form, Model, is_model};
use orrastra_scene::{Object, outside};

use super::{Args, Command, Run, collections, new, plain, text};
use crate::{Desk, Edit, State, Urgency};

const NODE: &str = "file_geometry";

pub(super) fn list() -> Vec<Command> {
    let path = || text("path", "File", "The model file");
    vec![
        Command {
            words: "gltf glb mesh load append external",
            inputs: vec![path()],
            ..plain(
                "import_scene",
                "Import Model...",
                ("File", 3),
                "Show a model file of another program as an object. It follows its file: what is changed there changes here",
                Run::Outside(import),
            )
        },
        Command {
            menu: None, // what Import Model ends with
            inputs: vec![path(), new()],
            ..plain(
                "add_model",
                "Import Model",
                ("", 0),
                "Add an object that shows a model file, without a look at whether it can be read",
                Run::Change(add),
            )
        },
    ]
}

/// What can be told of a model once all of it was read.
#[derive(Default)]
struct Found {
    triangles: u64,
    lines: u64,
    dots: u64,
    reach: Option<[[f32; 3]; 2]>,
    left_out: Vec<String>,
}

/// Reads the whole file before anything changes: one that is damaged leaves the scene as it is.
fn import(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let path = PathBuf::from(args.text("path").trim());
    let name = outside::file_name(&path.to_string_lossy()).to_owned();
    ensure!(!name.is_empty(), "Which file?");
    ensure!(
        outside::is_full(&path.to_string_lossy()),
        "Give the whole path of the file"
    );
    ensure!(
        is_model(&path),
        "{name} can't be imported yet. Models that can end in {}",
        ENDINGS.map(|ending| format!(".{ending}")).join(" or ")
    );
    let (desk, from, fps) = (desk.clone(), path.clone(), state.scene.fps());
    let (jobs, title) = (desk.jobs().clone(), name.clone());
    // no job is called like another: of several files that are dropped together each comes in
    jobs.start(
        "",
        ("Importing", &*title),
        Urgency::Hand,
        move |job| {
            let model = Model::open(&from, fps)?;
            let all = model.chosen("");
            let many = model.size(&all).points.max(1);
            let (mut found, mut done) = (Found::default(), 0);
            model.read(model.frames[0], &all, |piece| {
                done += piece.points.len() as u64;
                job.is_at(done as f32 / many as f32)?;
                match piece.form {
                    Form::Triangles => found.triangles += piece.corners.len() as u64 / 3,
                    Form::Curves => found.lines += piece.curves.len() as u64,
                    Form::Dots => found.dots += piece.points.len() as u64,
                }
                for p in piece.points.iter().filter(|p| p.iter().all(|x| x.is_finite())) {
                    let [low, high] = found.reach.get_or_insert([*p; 2]);
                    for k in 0..3 {
                        (low[k], high[k]) = (low[k].min(p[k]), high[k].max(p[k]));
                    }
                }
                Ok(())
            })?;
            ensure!(
                found.reach.is_some(),
                "There is nothing to show in {}: no triangles, lines or points",
                model.name()
            );
            found.left_out = model.left_out;
            Ok(found)
        },
        move |found| match found {
            Ok(found) => {
                desk.run("add_model", [("path", path.to_string_lossy().as_ref().into())]);
                desk.tell(&said(&name, &found), false);
            }
            Err(e) => desk.tell(&format!("{e:#}"), true),
        },
    );
    Ok(())
}

fn said(name: &str, found: &Found) -> String {
    let counted = [
        (found.triangles, "triangle"),
        (found.lines, "line"),
        (found.dots, "point"),
    ];
    let counted = counted.iter().filter(|(many, _)| *many > 0);
    let counted = counted.map(|(many, what)| format!("{many} {what}{}", if *many == 1 { "" } else { "s" }));
    let [low, high] = found.reach.unwrap_or_default();
    let long = (0..3).map(|k| f64::from(high[k] - low[k])).fold(0.0, f64::max);
    let mut text = format!("Imported {name}: {}", counted.collect::<Vec<_>>().join(", "));
    // most often a file that was made in other units than it says
    if long < 0.001 || long > 1000.0 {
        let size = if long < 1.0 {
            format!("{:.2} mm", long * 1000.0)
        } else {
            format!("{long:.0} m")
        };
        text += &format!(". It is {size} long. Scale in its settings changes that");
    }
    if !found.left_out.is_empty() {
        text += &format!(". Not shown: {}", found.left_out.join("; "));
    }
    text
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let path = args.text("path").trim();
    ensure!(outside::is_full(path), "Give the whole path of the file");
    let stem = Path::new(outside::file_name(path)).file_stem().unwrap_or_default();
    let stem = stem.to_string_lossy();
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0;
    let node = edit.add_node(NODE, [0.0, below])?;
    let mut settings = edit.bare_node(&node)?;
    settings.set("path", path.into());
    edit.put_node(&node, settings);
    let mut record = Object::new(&edit.state.scene.free_label(&stem), Some(&node));
    record.set("location", edit.state.scene.cursor().unwrap_or_default().0.into());
    collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}
