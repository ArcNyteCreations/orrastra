// SPDX-License-Identifier: GPL-3.0-or-later
//! A material goes into a file for other programs.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow, ensure};
use orrastra_jobs::Job;
use orrastra_nodes::Time;
use orrastra_scene::{Name, Scene, outside};

use super::{Args, Command, Run, one_of, plain, text};
use crate::gltf_out::Leaving;
use crate::surface::wants;
use crate::{Desk, State, Urgency, paper};

/// How large its pictures get: as large as those it reads, or so many dots across.
pub const SIZES: [&str; 6] = ["auto", "512", "1024", "2048", "4096", "8192"];

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        words: "gltf glb shader textures bake save write send",
        refuses: |s| {
            let none = s.scene.materials().iter().next().is_none();
            none.then_some("The scene has no materials")
        },
        inputs: vec![
            text("path", "File", "Where to write it. It ends with .glb"),
            text("material", "Material", "Which one. Left out: that of what is picked"),
            one_of(
                "size",
                "Picture Size",
                "What differs from place to place goes out as pictures, so many dots across. auto: as large as the pictures it is made with",
                &SIZES,
            ),
        ],
        ..plain(
            "export_material",
            "Export Material to File...",
            ("File", 3),
            "Write a material as glTF, on a ball, for other programs. What is made by nodes becomes pictures, and what a glTF can't say is listed",
            Run::Outside(export),
        )
    }]
}

/// The material that is meant: the one named, else that of what was picked last.
pub fn meant(state: &State, said: &str) -> Result<Name> {
    if !said.is_empty() {
        let found = state.scene.material_said(said);
        return Ok(found.ok_or_else(|| anyhow!("There is no material {said}"))?.0.clone());
    }
    let object = state.picked.iter().rev().find_map(|id| state.scene.objects().get(id));
    let object = object.ok_or_else(|| anyhow!("Pick an object that has the material"))?;
    let (id, _) = state.scene.material_of(object);
    id.cloned().ok_or_else(|| anyhow!("What is picked has no material"))
}

fn export(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let id = meant(state, args.text("material"))?;
    let mut path = PathBuf::from(args.text("path").trim());
    let full = path.to_string_lossy();
    ensure!(outside::is_full(&full), "Give the whole path of the file");
    if path.extension().is_none() {
        path.set_extension("glb");
    }
    let is_ours = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    ensure!(is_ours, "A material can be written as .glb so far");
    let size = args.text("size").parse().ok().map(|x: usize| [x; 2]);
    leave(desk, state, &id, move |desk, leaving, job| {
        let leaving = leaving?;
        let size = size.unwrap_or(leaving.size);
        let (name, lost, baked) = (leaving.name.clone(), leaving.lost.clone(), !leaving.baked.is_empty());
        let bytes = leaving.write(&desk.engine().bench(job), size)?;
        paper::write(&path, &bytes)?;
        let file = outside::file_name(&path.to_string_lossy()).to_owned();
        let mut said = format!("Exported {name} to {file}");
        if baked {
            said += &format!(", with pictures of {} by {}", size[0], size[1]);
        }
        if !lost.is_empty() {
            said += &format!(". Not in it: {}", lost.join("; "));
        }
        desk.tell(&said, false);
        Ok(())
    });
    Ok(())
}

/// Has what a material becomes worked out, and then does this with it, in a job.
pub fn leave(
    desk: &Desk,
    state: &State,
    id: &Name,
    does: impl FnOnce(&Desk, Result<Leaving>, &Arc<Job>) -> Result<()> + Send + 'static,
) {
    static ROUND: AtomicU64 = AtomicU64::new(1);
    let round = ROUND.fetch_add(1, Ordering::Relaxed);
    let (who, scene) = (format!("material out {round}"), state.scene.clone());
    let time = desk.time(&scene);
    let all = scene.materials().get(id).map(|m| wants(m)).unwrap_or_default();
    desk.engine()
        .want(&who, round, &scene, time, Urgency::Hand, move |_| all);
    wait(
        desk,
        Waiting {
            who,
            round,
            scene,
            time,
            id: id.clone(),
        },
        does,
    );
}

struct Waiting {
    who: String,
    round: u64,
    scene: Scene,
    time: Time,
    id: Name,
}

fn wait<F>(desk: &Desk, of: Waiting, does: F)
where
    F: FnOnce(&Desk, Result<Leaving>, &Arc<Job>) -> Result<()> + Send + 'static,
{
    let (here, after) = (desk.clone(), desk.clone());
    let title = of.scene.materials().get(&of.id).and_then(|m| m.label().cloned());
    let title = title.unwrap_or_else(|| of.id.clone());
    let name = title.to_string();
    desk.jobs().start(
        "",
        ("Exporting", &*name),
        Urgency::Hand,
        move |job| {
            let results = here.engine().results(&of.who);
            if results.version != of.round || !results.done {
                std::thread::sleep(Duration::from_millis(3));
                return Ok(Some((of, does))); // the worker may be needed for that
            }
            let material = of
                .scene
                .materials()
                .get(&of.id)
                .ok_or_else(|| anyhow!("The material is gone"))?;
            let leaving = Leaving::of(&of.scene, material, &results);
            let leaving = leaving.map_err(|why| anyhow!("{title} can't be exported: {why:#}"));
            let did = does(&here, leaving, job);
            // nobody wants it any more: what was worked out may go
            here.engine()
                .want(&of.who, of.round, &of.scene, of.time, Urgency::Panel, |_| vec![]);
            did.map(|()| None)
        },
        move |done| match done {
            Ok(None) => {}
            Ok(Some((of, does))) => wait(&after, of, does),
            Err(why) => after.tell(&format!("{why:#}"), true),
        },
    );
}
