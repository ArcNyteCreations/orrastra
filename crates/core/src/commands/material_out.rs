// SPDX-License-Identifier: GPL-3.0-or-later
//! A material goes into a file for other programs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_jobs::Job;
use orrastra_nodes::Time;
use orrastra_scene::{Name, Scene, outside};

use super::{Args, Command, Run, one_of, plain, text};
use crate::leaving::{Leaving, MaterialFile};
use crate::surface::wants;
use crate::{Desk, State, Urgency, paper};

/// How large its pictures get: as large as those it reads, or so many dots across.
pub const SIZES: [&str; 6] = ["auto", "512", "1024", "2048", "4096", "8192"];

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        words: "gltf glb usd usdz mtlx materialx openpbr shader textures bake save write send",
        refuses: |s| {
            let none = s.scene.materials().iter().next().is_none();
            none.then_some("The scene has no materials")
        },
        inputs: vec![
            text(
                "path",
                "File",
                "Where to write it: .glb is glTF with all in one file, .usdz is USD with all in one file, .mtlx is MaterialX with its pictures in a folder beside it",
            ),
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
            "Write a material for other programs, as glTF or USD on a ball, or as MaterialX. What is made by nodes becomes pictures, and what the file can't say is listed",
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
    let file = MaterialFile::of(&path);
    let file = file.ok_or_else(|| anyhow!("A material can be written as .glb, .mtlx or .usdz"))?;
    let size = args.text("size").parse().ok().map(|x: usize| [x; 2]);
    leave(desk, state, &id, file, move |desk, leaving, job| {
        let leaving = leaving?;
        let size = size.unwrap_or(leaving.size);
        let (name, lost, baked) = (leaving.name.clone(), leaving.lost.clone(), !leaving.baked.is_empty());
        let files = leaving.files(&path, &desk.engine().bench(job), size)?;
        for (path, bytes) in &files[1..] {
            let folder = path.parent().unwrap_or(Path::new(""));
            let why = || format!("The folder {} can't be made", folder.display());
            std::fs::create_dir_all(folder).with_context(why)?;
            paper::write(path, bytes)?;
        }
        // last, so that it names nothing that isn't there
        paper::write(&files[0].0, &files[0].1)?;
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
    file: MaterialFile,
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
            file,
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
    file: MaterialFile,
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
            let leaving = Leaving::of(&of.scene, material, &results, of.file);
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
