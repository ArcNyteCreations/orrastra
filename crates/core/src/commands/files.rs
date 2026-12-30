// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes and their files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Name, Scene, Value, data, one_file, outside};

use super::{Args, Command, Run, Where, bring, maybe, plain, switch, text};
use crate::desk::Put;
use crate::{Desk, State, Urgency};

const NO_FILE: &str = "This scene has no file yet. Use Save As first";
const HAS_FILE: fn(&State) -> Option<&'static str> = |s| s.file.is_none().then_some(NO_FILE);

pub(super) fn list() -> Vec<Command> {
    let (change, answer, outside) = (Run::Change, Run::Answer, Run::Outside);
    let file = |help| text("path", "File", help);
    vec![
        Command {
            keys: &["Ctrl+N"],
            words: "empty clear",
            ..plain(
                "new_scene",
                "New",
                ("File", 0),
                "Start with an empty scene, or with your startup scene",
                outside(|d, s, _| {
                    let (desk, over) = (d.clone(), s.version);
                    d.jobs().start(
                        "open",
                        "New scene",
                        Urgency::Hand,
                        {
                            let desk = d.clone();
                            move |_| Ok(desk.home().map_or_else(|| (Scene::new(), None), |h| h.first()))
                        },
                        move |first| match first {
                            Ok((scene, said)) => {
                                desk.put(Put::new(scene), over);
                                if let Some(said) = said {
                                    desk.tell(&said, true);
                                }
                            }
                            Err(e) => desk.tell(&format!("{e:#}"), true),
                        },
                    );
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+O"],
            words: "load file",
            inputs: vec![file("The scene file to open")],
            ..plain(
                "load_scene",
                "Open...",
                ("File", 0),
                "Open a scene file, or one with everything in it",
                outside(|d, s, a| {
                    d.open_file(path(a)?, false, s.version);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+Shift+O"],
            words: "last files history",
            ..plain(
                "show_recent",
                "Open Recent",
                ("File", 0),
                "The scenes you had open before",
                Run::Window(|l, _| l.boxed = Some("recent")),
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
                        Ok(scene) => desk.put(Put::new(scene), over),
                        Err(e) => desk.tell(&format!("{e:#}"), true),
                    };
                    d.jobs()
                        .start("open", "Building the hall", Urgency::Hand, |_| Ok(crate::hall()), put);
                    Ok(())
                }),
            )
        },
        Command {
            words: "reload go back last saved",
            refuses: HAS_FILE,
            ..plain(
                "revert",
                "Revert",
                ("File", 1),
                "Open the file of this scene again, as it was saved last",
                outside(|d, s, _| {
                    d.open_file(s.file.clone().context("It has no file")?, false, s.version);
                    Ok(())
                }),
            )
        },
        Command {
            words: "backup previous versions",
            refuses: HAS_FILE,
            ..plain(
                "show_older",
                "Older Versions",
                ("File", 1),
                "The files of this scene from before the last saves",
                Run::Window(|l, _| l.boxed = Some("older")),
            )
        },
        Command {
            inputs: vec![file("The kept file to open")],
            ..plain(
                "open_older",
                "Open Older Version...",
                ("Files", 0),
                "Open a kept file as a scene without a name, so that saving it changes none of the others",
                outside(|d, s, a| {
                    d.open_file(path(a)?, true, s.version);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+S"],
            words: "write store",
            ..plain(
                "save",
                "Save",
                ("File", 2),
                "Save the scene to its file",
                outside(|d, s, _| {
                    let path = s.file.clone().context(NO_FILE)?;
                    d.save_file(s, path, false);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+Shift+S"],
            words: "write store",
            inputs: vec![file("Where to save the scene")],
            ..plain(
                "save_scene",
                "Save As...",
                ("File", 2),
                "Save the scene to a new file, and go on with that one",
                outside(|d, s, a| {
                    d.save_file(s, named(path(a)?), false);
                    Ok(())
                }),
            )
        },
        Command {
            words: "write store duplicate",
            inputs: vec![file("Where to save the copy")],
            ..plain(
                "save_copy",
                "Save Copy...",
                ("File", 2),
                "Save a copy elsewhere, and go on with this file",
                outside(|d, s, a| {
                    d.save_file(s, elsewhere(s, a)?, true);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+Alt+S"],
            words: "write store increment version number plus",
            ..plain(
                "save_incremental",
                "Save Incremental",
                ("File", 2),
                "Save under the next number, shot_003 after shot_002, and go on with that one",
                outside(|d, s, _| {
                    let path = s.file.clone().context(NO_FILE)?;
                    d.save_next(s, path);
                    Ok(())
                }),
            )
        },
        Command {
            words: "append import library link",
            inputs: vec![
                file("The scene file to take something from"),
                maybe(text(
                    "things",
                    "Things",
                    "Their names or ids with commas between; all when left out",
                )),
            ],
            ..plain(
                "bring_in",
                "Bring In from Scene...",
                ("File", 3),
                "Copy objects and collections of another scene into this one",
                outside(|d, _, a| {
                    let (path, things) = (path(a)?, a.given("things")?);
                    let (from, desk) = (path.clone(), d.clone());
                    d.jobs().start(
                        "bring in",
                        &format!("Bringing in from {}", crate::desk::file_name(&path)),
                        Urgency::Hand,
                        move |job| {
                            let scene = orrastra_scene::open(&from, |p| job.is_at(p))?;
                            Ok(from_scene(&scene, things)?.write())
                        },
                        move |piece| match piece {
                            Ok(piece) => desk.run("paste", [("piece", piece.as_str().into())]),
                            Err(e) => desk.tell(&format!("{e:#}"), true),
                        },
                    );
                    Ok(())
                }),
            )
        },
        Command {
            words: "missing textures pictures relink paths external data dependencies",
            ..plain(
                "show_files",
                "Outside Files",
                ("File", 4),
                "All files this scene uses, and which of them are missing",
                Run::Window(|l, _| l.boxed = Some("files")),
            )
        },
        Command {
            words: "missing textures pictures relink search",
            inputs: vec![text("folder", "Folder", "Where to look, also in all folders in it")],
            ..plain(
                "find_files",
                "Find Missing Files...",
                ("File", 4),
                "Look for the missing files in a folder and all below it",
                outside(find),
            )
        },
        Command {
            inputs: vec![text("paths", "Paths", "For each old path the new one")],
            long: true,
            ..plain(
                "change_paths",
                "Change Paths...",
                ("Files", 0),
                "Use other files in place of these, wherever the scene names them",
                change(|e, a| {
                    let new = match a.0.get("paths") {
                        Some(Value::Map(all)) => all.clone(),
                        Some(Value::Text(t)) => Value::read(t)?.map().cloned().unwrap_or_default(),
                        _ => Map::default(),
                    };
                    let new: HashMap<Name, Name> = new
                        .iter()
                        .filter_map(|(old, new)| Some((old.clone(), new.text()?.into())))
                        .collect();
                    ensure!(!new.is_empty(), "Which files?");
                    ensure!(
                        new.values().all(|p| outside::is_full(p)),
                        "A path starts with a drive or a server"
                    );
                    *e.scene() = e.state.scene.with_paths(&new);
                    e.bytes += new.len() * 1024;
                    Ok(())
                }),
            )
        },
        Command {
            words: "gather project consolidate copy textures pack",
            refuses: HAS_FILE,
            ..plain(
                "collect_files",
                "Collect Files",
                ("File", 4),
                "Copy all outside files into a folder beside the scene, and use those",
                outside(|d, s, _| {
                    let (scene, path, desk) = (s.scene.clone(), s.file.clone().context("It has no file")?, d.clone());
                    d.jobs().start(
                        "collect",
                        "Collecting files",
                        Urgency::Hand,
                        move |job| one_file::collect(&scene, &path, |p| job.is_at(p)),
                        move |new| match new {
                            Ok(new) if new.is_empty() => desk.tell("All files are beside the scene already", false),
                            Ok(new) => {
                                desk.tell(&format!("{} copied beside the scene", files(new.len())), false);
                                change_paths(&desk, new);
                            }
                            Err(e) => desk.tell(&format!("{e:#}"), true),
                        },
                    );
                    Ok(())
                }),
            )
        },
        Command {
            words: "send zip archive project share another computer",
            inputs: vec![file("Where to write it")],
            ..plain(
                "pack_scene",
                "Pack into One File...",
                ("File", 4),
                "Write the scene with everything it uses into one file, to send it or put it away",
                outside(|d, s, a| {
                    let (to, desk) = (elsewhere(s, a)?, d.clone());
                    let (scene, from) = (s.scene.clone(), s.file.clone().or_else(|| s.beside.clone()));
                    let name = crate::desk::file_name(&to);
                    d.jobs().start(
                        "pack",
                        &format!("Packing {name}"),
                        Urgency::Hand,
                        move |job| one_file::pack(&scene, from.as_deref(), &to, |p| job.is_at(p)),
                        move |missing| match missing {
                            Ok(missing) if missing.is_empty() => desk.tell(&format!("Everything is in {name}"), false),
                            Ok(missing) => {
                                let names: Vec<_> = missing.iter().take(3).map(|p| outside::file_name(p)).collect();
                                let more = if missing.len() > 3 { " and others" } else { "" };
                                let text = format!(
                                    "{name} is written, but without what is missing: {}{more}",
                                    names.join(", ")
                                );
                                desk.tell(&text, true);
                            }
                            Err(e) => desk.tell(&format!("{e:#}"), true),
                        },
                    );
                    Ok(())
                }),
            )
        },
        Command {
            words: "purge orphan unused remove data size",
            ..plain(
                "show_unused",
                "Clean Up",
                ("File", 4),
                "What nothing in the scene uses, to keep it or to remove it",
                Run::Window(|l, _| l.boxed = Some("unused")),
            )
        },
        Command {
            long: true,
            ..plain(
                "remove_unused",
                "Remove Unused",
                ("Files", 0),
                "Remove the nodes that nothing is made of, but for those marked to keep",
                change(|e, _| {
                    let (nodes, assets) = unused(&e.state.scene);
                    ensure!(!nodes.is_empty() || !assets.is_empty(), "Everything here is used");
                    nodes.iter().for_each(|id| e.remove_node(id));
                    if !assets.is_empty() {
                        e.scene().remove_assets(&assets);
                    }
                    e.pick_what_is_left();
                    e.say(format!("{} removed", things(nodes.len() + assets.len())));
                    Ok(())
                }),
            )
        },
        Command {
            words: "protect fake user",
            inputs: vec![
                super::nodes(),
                switch("keep", "Keep", "Leave it when what is unused is removed"),
            ],
            refuses: super::NODES_PICKED,
            at: Where::Nodes,
            ..plain(
                "keep_nodes",
                "Keep...",
                ("Node", 3),
                "Keep nodes when what is unused is removed",
                change(|e, a| {
                    for id in a.nodes(&e.state)? {
                        let node = e.node(&id)?.kept(a.is("keep"));
                        e.put_node(&id, node);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            refuses: HAS_FILE,
            ..plain(
                "clean_up_data",
                "Clean Up Data",
                ("Files", 0),
                "Remove from the disk the data that neither the scene nor its older versions use",
                outside(|d, s, _| {
                    let (path, desk) = (s.file.clone().context("It has no file")?, d.clone());
                    // not beside a save: that one may just have written what the file will name
                    d.alone(
                        "Cleaning up",
                        move || data::clean_up(&path, false),
                        move |did| match did {
                            Ok(did) => desk.tell(&format!("{} MB freed", (did.before - did.after) >> 20), false),
                            Err(e) => desk.tell(&format!("{e:#}"), true),
                        },
                    );
                    Ok(())
                }),
            )
        },
        Command {
            words: "text describe comment",
            inputs: vec![
                text("note", "Note", "For whoever opens the scene"),
                maybe(text(
                    "collections",
                    "Collections",
                    "Collections it is about; the scene itself when left out",
                )),
            ],
            ..plain(
                "set_note",
                "Scene Note...",
                ("File", 5),
                "Write a note for whoever opens the scene",
                change(|e, a| {
                    let note = match a.text("note").trim() {
                        "" => Value::Null,
                        note => note.into(),
                    };
                    let Some(all) = a.given("collections")? else {
                        if e.state.scene.top("note").unwrap_or(&Value::Null) != &note {
                            e.bytes += a.text("note").len();
                            e.scene().set_top("note", note);
                        }
                        return Ok(());
                    };
                    for id in all {
                        let mut one = e.collection(&id)?;
                        one.set("note", note.clone());
                        e.put_collection(&id, one);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "default template preferences",
            ..plain(
                "save_startup",
                "Save Startup Scene",
                ("File", 5),
                "Let New start with the scene as it is now",
                outside(|d, s, _| {
                    let home = d.home().context("There is no folder for your own things")?;
                    let path = home.startup();
                    let made = move || {
                        // the first of the person's own things may be this one; a failure is told by the save
                        let _ = path.parent().map(std::fs::create_dir_all);
                        path
                    };
                    d.save_to(s, made, true);
                    Ok(())
                }),
            )
        },
        Command {
            words: "default factory settings preferences",
            ..plain(
                "forget_startup",
                "Reset Startup Scene",
                ("File", 5),
                "Let New start with Orrastra's own empty scene again",
                outside(|d, _, _| {
                    let path = d.home().context("There is no folder for your own things")?.startup();
                    d.quietly(move |desk| {
                        match std::fs::remove_file(path) {
                            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                            _ => desk.tell("New starts with Orrastra's own scene again", false),
                        }
                        Ok(())
                    });
                    Ok(())
                }),
            )
        },
        Command {
            inputs: vec![maybe(file("The file; all when left out"))],
            ..plain(
                "forget_recent",
                "Clear Recent Files",
                ("Files", 0),
                "Empty the list of recent files. The files themselves stay",
                outside(|d, _, a| {
                    let path = Some(PathBuf::from(a.text("path"))).filter(|p| !p.as_os_str().is_empty());
                    d.quietly(move |desk| desk.home().map_or(Ok(()), |h| h.forget(path.as_deref())));
                    Ok(())
                }),
            )
        },
        Command {
            inputs: vec![maybe(file("What to show; the scene's own file when left out"))],
            ..plain(
                "show_in_folder",
                "Show in Folder",
                ("File", 5),
                "Show the scene's file where it is, in the system's own window",
                outside(|d, s, a| {
                    let own = s.file.clone().filter(|_| a.text("path").is_empty());
                    let path = own.map_or_else(|| path(a), Ok).context(NO_FILE)?;
                    d.quietly(move |_| show(&path));
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_files",
                "Outside Files",
                ("", 0),
                "Every outside file the scene uses: its path, and the ids of what uses it",
                answer(|s, _| {
                    let one = |user: orrastra_scene::User| match user {
                        orrastra_scene::User::Object(id) | orrastra_scene::User::Node(id) => Value::Text(id),
                        orrastra_scene::User::Part(name) => Value::Text(name),
                    };
                    let all = s.scene.outside().into_iter();
                    Ok(Value::Map(
                        all.map(|(path, users)| (path, Value::List(users.into_iter().map(one).collect())))
                            .collect(),
                    ))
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

/// With our ending, when none was typed.
fn named(mut path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension("orrastra");
    }
    path
}

/// The same, and not the file the scene itself is in.
fn elsewhere(state: &State, args: &Args) -> Result<PathBuf> {
    let path = named(path(args)?);
    let same = |own: &PathBuf| {
        *own == path
            || own
                .canonicalize()
                .is_ok_and(|a| path.canonicalize().is_ok_and(|b| a == b))
    };
    ensure!(
        !state.file.as_ref().is_some_and(same),
        "That is the file of this scene. Choose another name"
    );
    Ok(path)
}

fn files(many: usize) -> String {
    format!("{many} file{}", if many == 1 { "" } else { "s" })
}

fn things(many: usize) -> String {
    format!("{many} thing{}", if many == 1 { "" } else { "s" })
}

/// What nothing in the scene uses: nodes, and nodes made of nodes.
pub fn unused(scene: &Scene) -> (Vec<Name>, Vec<Name>) {
    // of a type that isn't worked out here yet nobody can say that it does nothing
    scene.unused(|kind| !orrastra_nodes::codes().any(|c| *c.of == *kind))
}

fn change_paths(desk: &Desk, new: HashMap<Name, Name>) {
    let new = new.into_iter().map(|(old, new)| (old, Value::Text(new)));
    desk.run("change_paths", [("paths", Value::Map(new.collect()))]);
}

fn find(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let folder = PathBuf::from(args.text("folder"));
    ensure!(folder.is_dir(), "Which folder?");
    let (scene, done) = (state.scene.clone(), desk.clone());
    desk.jobs().start(
        "find",
        "Looking for files",
        Urgency::Hand,
        move |job| {
            let mut looker = outside::Looker::default();
            let all = scene.outside().into_keys();
            let missing: Vec<Name> = all.filter(|p| looker.find(p).is_none()).collect();
            let found = outside::search(&scene, &missing, &folder, || job.check())?;
            Ok((missing.len(), found))
        },
        move |found| match found {
            Ok((0, _)) => done.tell("No file is missing", false),
            Ok((many, found)) => {
                let (sure, several): (Vec<_>, Vec<_>) = found.into_iter().partition(|(_, places)| places.len() == 1);
                let left = many - sure.len() - several.len();
                let mut said = format!("{} found", files(sure.len()));
                if !several.is_empty() {
                    said += &format!(", {} in several places: choose which", several.len());
                }
                if left > 0 {
                    said += &format!(", {left} not");
                }
                done.tell(&said, left > 0);
                done.found_several(several.into_iter().collect());
                if !sure.is_empty() {
                    change_paths(
                        &done,
                        sure.into_iter().map(|(old, new)| (old, new[0].clone())).collect(),
                    );
                }
            }
            Err(e) => done.tell(&format!("{e:#}"), true),
        },
    );
    Ok(())
}

/// These objects and collections of another scene, by name or id, with what goes along. All of it when nothing is named.
fn from_scene(scene: &Scene, things: Option<Vec<Name>>) -> Result<Scene> {
    let state = State {
        scene: scene.clone(),
        ..State::default()
    };
    let Some(things) = things else {
        let objects: Vec<Name> = scene.objects().iter().map(|(id, _)| id.clone()).collect();
        let collections: Vec<Name> = scene.collections().iter().map(|(id, _)| id.clone()).collect();
        return bring::of(&state, &objects, &collections);
    };
    let (mut objects, mut collections) = (vec![], vec![]);
    for name in things {
        match super::collection(&state, &name) {
            Ok(id) => collections.push(id),
            Err(_) => objects.push(super::object(&state, &name)?),
        }
    }
    let collections = super::collections::sub(scene, &collections);
    objects.extend(super::collections::members(scene, &collections));
    let mut seen = std::collections::HashSet::new();
    objects.retain(|id| seen.insert(id.clone()));
    let objects = super::objects::with_children(scene, &objects);
    bring::of(&state, &objects, &collections)
}

fn show(path: &Path) -> Result<()> {
    let folder = path.parent().filter(|_| !path.is_dir()).unwrap_or(path);
    ensure!(folder.is_dir(), "{} is not there", folder.display());
    let mut command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command = std::process::Command::new("explorer.exe");
        // it reads its own line, with the marks around the path only
        match path.exists() {
            true => command.raw_arg(format!("/select,\"{}\"", path.display())),
            false => command.arg(folder),
        };
    }
    #[cfg(not(windows))]
    {
        command = std::process::Command::new("xdg-open");
        command.arg(folder);
    }
    command
        .spawn()
        .map(drop)
        .map_err(|e| anyhow!("The folder can't be shown: {e}"))
}
