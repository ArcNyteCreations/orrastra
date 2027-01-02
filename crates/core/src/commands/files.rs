// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes and their files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_scene::one_file::{self, Without};
use orrastra_scene::{Kind, Map, Name, Object, Range, Scene, Setting, Value, data, outside};

use super::{Args, Command, Run, Where, bring, maybe, one_of, plain, switch, text};
use crate::desk::{Put, Save};
use crate::{Desk, Edit, State, Urgency};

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
                        move |_| {
                            desk.put_first(over);
                            Ok(())
                        },
                        |_| {},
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
                    d.open_file(path(a)?, false, s.version, || {});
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
            words: "practice demo test cuts boxcutter",
            inputs: vec![
                count("cuts", "Cuts", [0.0, 50.0], 50),
                switch("crowded", "Crowded", "Half of them into each other on one spot"),
            ],
            ..plain(
                "open_panel",
                "Practice Panel",
                ("File", 0),
                "Open a made-up block with up to 50 cuts of all kinds, to try cutting on",
                outside(|d, s, a| {
                    let (desk, over) = (d.clone(), s.version);
                    let panel = crate::panel(a.number("cuts") as usize, a.is("crowded"));
                    desk.put(Put::new(panel), over);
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
                "Open a made-up scene of 2,442 objects and 5,068 nodes, to try things in",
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
            words: "practice demo test jungle river valley trees plants grass woods",
            inputs: vec![
                one_of(
                    "woods",
                    "Woods",
                    "A river with trees up to its banks, or meadows with trees up the slopes",
                    &["River", "Valley"],
                ),
                Setting {
                    help: "Meters from one side to the other. Twice as many have four times the plants".into(),
                    ..count("across", "Across", [40.0, 1000.0], 200)
                },
                switch("thick", "Thick", "Twice as many plants"),
            ],
            long: true,
            ..plain(
                "open_forest",
                "Forest...",
                ("File", 0),
                "Open made-up woods with a camera in them, to try how Orrastra does with many plants",
                outside(|d, s, a| {
                    let (desk, over) = (d.clone(), s.version);
                    desk.put(Put::new(forest(a)), over);
                    Ok(())
                }),
            )
        },
        Command {
            words: "practice demo test city huge many big generate",
            inputs: vec![
                file("Where to save the town. Its districts go into a folder beside it"),
                Setting {
                    help: "Each is a scene of its own, 120 m wide, with 64 houses and 400 trees".into(),
                    ..count("districts", "Districts", [1.0, 10_000.0], 16)
                },
                Setting {
                    help: "Cells along each house. Twice as many need four times the room".into(),
                    ..count("detail", "Detail", [16.0, 400.0], 96)
                },
            ],
            long: true,
            ..plain(
                "make_town",
                "Town...",
                ("File", 0),
                "Make a town of any size and open it, to try how Orrastra does with a scene bigger than the memory",
                outside(|d, s, a| {
                    let path = named(path(a)?);
                    let many = |id: &str| a.0.get(id).and_then(Value::number).map(|x| x as usize);
                    let (districts, detail) = many("districts").zip(many("detail")).context("How many?")?;
                    let (desk, over, to) = (d.clone(), s.version, path.clone());
                    let work = move |job: &std::sync::Arc<crate::Job>| {
                        crate::write_town(&to, districts, detail, |part| job.is_at(part))
                    };
                    let put = move |did: Result<PathBuf>| match did {
                        Ok(folder) => {
                            desk.tell(&format!("The districts are in {}", folder.display()), false);
                            desk.open_file(path, false, over, || {});
                        }
                        Err(e) => desk.tell(&format!("{e:#}"), true),
                    };
                    d.jobs().start("open", "Building the town", Urgency::Hand, work, put);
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
                    d.open_file(s.file.clone().context("It has no file")?, false, s.version, || {});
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
                    d.open_file(path(a)?, true, s.version, || {});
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
                ("File", 2),
                "Save the scene to its file",
                outside(|d, s, a| {
                    let path = s.file.clone().context(NO_FILE)?;
                    d.save_file(s, path, if a.is("replace") { Save::Over } else { Save::Own });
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
            words: "write store",
            inputs: vec![file("Where to save the scene")],
            ..plain(
                "save_scene",
                "Save As...",
                ("File", 2),
                "Save the scene to a new file, and go on with that one",
                outside(|d, s, a| {
                    d.save_file(s, named(path(a)?), Save::Over); // the person was asked when they chose it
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
                    d.save_file(s, elsewhere(s, a)?, Save::Copy);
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
                    "Objects",
                    "Names or ids of its objects, with commas between",
                )),
                maybe(text(
                    "groups",
                    "Collections",
                    "Names or ids of its collections; all of the scene when both are left out",
                )),
            ],
            ..plain(
                "bring_in",
                "Bring In from Scene...",
                ("File", 3),
                "Copy objects and collections of another scene into this one",
                outside(|d, _, a| {
                    let (path, things, groups) = (path(a)?, a.given("things")?, a.given("groups")?);
                    let (from, desk) = (path.clone(), d.clone());
                    d.jobs().start(
                        "bring in",
                        ("Bringing in from", &*crate::desk::file_name(&path)),
                        Urgency::Hand,
                        move |job| {
                            let (scene, _) = one_file::open_any(&from, |p| job.is_at(p))?;
                            Ok(from_scene(&scene, things, groups)?.write())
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
            words: "append reference instance collection import library",
            inputs: vec![file("The scene file to show in this one"), super::new()],
            ..plain(
                "link_scene",
                "Link Scene...",
                ("File", 3),
                "Show another scene in this one as a single object. It follows its file: what is changed there changes here",
                change(link),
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
                    *e.scene() = e.state.scene.replaced_by(&e.state.scene.with_paths(&new));
                    e.bytes += new.len() * 1024;
                    Ok(())
                }),
            )
        },
        Command {
            words: "gather project consolidate copy textures pack",
            refuses: HAS_FILE,
            inputs: vec![maybe(text(
                "files",
                "Files",
                "The paths of those to copy; the others stay where they are",
            ))],
            ..plain(
                "collect_files",
                "Collect Files...",
                ("File", 4),
                "Copy outside files into a folder beside the scene, and use those",
                outside(|d, s, a| {
                    let may = a.given("files")?.unwrap_or_default();
                    let (scene, path, desk) = (s.scene.clone(), s.file.clone().context("It has no file")?, d.clone());
                    let others = made_of_scenes(&scene);
                    d.jobs().start(
                        "collect",
                        "Collecting files",
                        Urgency::Hand,
                        move |job| one_file::collect(&scene, &path, &may, |p| job.is_at(p)),
                        move |new| match new {
                            Ok((new, left)) => {
                                let mut said = match new.len() {
                                    0 if left.is_empty() => {
                                        "All files that are there are beside the scene already".to_owned()
                                    }
                                    0 => "Nothing was copied".to_owned(),
                                    many => format!("{} copied beside the scene", files(many)),
                                };
                                if !left.is_empty() {
                                    said += &format!(". Left where they are: {}", some_of(&left));
                                }
                                if others {
                                    said += ", but not what the scenes it is made of use";
                                }
                                desk.tell(&said, others);
                                if !new.is_empty() {
                                    change_paths(&desk, new);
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
            words: "send zip archive project share another computer",
            inputs: vec![
                file("Where to write it"),
                maybe(text(
                    "files",
                    "Files",
                    "The paths of those that may come along; any other stays out, and is named after. When left out, those in the \
                     scene's folder that a picture, a shape or a sound is read from",
                )),
            ],
            ..plain(
                "pack_scene",
                "Pack into One File...",
                ("File", 4),
                "Write the scene with everything it uses into one file, to send it or put it away",
                outside(|d, s, a| {
                    let (to, desk) = (elsewhere(s, a)?, d.clone());
                    let may = a.given("files")?;
                    let (scene, from) = (s.scene.clone(), s.source().map(Path::to_owned));
                    let (gone, others) = (scene.unfilled(), made_of_scenes(&scene));
                    let simulates = scene.nodes().iter().any(|(_, node)| *node.kind == *"sim_end");
                    let name = crate::desk::file_name(&to);
                    d.jobs().start(
                        "pack",
                        ("Packing", &*crate::desk::file_name(&to)),
                        Urgency::Hand,
                        move |job| one_file::pack(&scene, from.as_deref(), &to, may.as_deref(), |p| job.is_at(p)),
                        move |did| match did {
                            Ok(Without { missing, left }) => {
                                let mut without = vec![];
                                if !missing.is_empty() {
                                    without.push(format!("missing files ({})", some_of(&missing)));
                                }
                                if !left.is_empty() {
                                    without.push(format!("files that were not chosen ({})", some_of(&left)));
                                }
                                if gone > 0 {
                                    without.push("data of the scene itself that is missing".to_owned());
                                }
                                if others {
                                    without.push("the files that the scenes it is made of use".to_owned());
                                }
                                if simulates {
                                    without.push("the frames of its simulations, baked ones too".to_owned());
                                }
                                if without.is_empty() {
                                    desk.tell(&format!("Everything is in {name}"), false);
                                } else {
                                    let text = format!("{name} is written, but without {}", without.join(", and "));
                                    desk.tell(&text, true);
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
                "Remove nodes and materials that nothing is made of, but for those marked to keep",
                change(|e, _| {
                    let (nodes, assets) = unused(&e.state.scene);
                    let materials = e.state.scene.unused_materials();
                    let many = nodes.len() + assets.len() + materials.len();
                    ensure!(many > 0, "Everything here is used");
                    materials.iter().for_each(|id| e.remove_material(id));
                    nodes.iter().for_each(|id| e.remove_node(id));
                    if !assets.is_empty() {
                        e.scene().remove_assets(&assets);
                    }
                    e.pick_what_is_left();
                    e.say_done(format!("{} removed", things(many)));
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
                        let mut node = e.node(&id)?;
                        node.keep("keep", a.is("keep").then_some(true.into()));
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
                    d.save_to(s, made, Save::Copy);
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

/// The woods that were asked for.
pub(crate) fn forest(args: &Args) -> Scene {
    let woods = match args.text("woods") {
        "Valley" => crate::Woods::Valley,
        _ => crate::Woods::River,
    };
    crate::forest(woods, args.number("across"), if args.is("thick") { 2.0 } else { 1.0 })
}

fn count(id: &str, name: &str, [min, max]: [f64; 2], usual: i64) -> Setting {
    let range = Range {
        min,
        max,
        usual: None,
        step: 1.0,
        decimals: 0,
        whole: true,
    };
    Setting {
        kind: Kind::Number(range),
        default: usual.into(),
        ..text(id, name, "")
    }
}

/// An object that shows another scene, at the 3D cursor.
fn link(edit: &mut Edit, args: &Args) -> Result<()> {
    let path = args.text("path").trim();
    ensure!(outside::is_full(path), "Give the whole path of the scene file");
    let name = outside::file_name(path);
    let Some((stem, ending)) = name.rsplit_once('.') else {
        bail!("{name} is no scene file")
    };
    ensure!(
        ["orrastra", "orrun"].contains(&&*ending.to_lowercase()),
        "{name} is no scene file: those end in .orrastra or .orrun"
    );
    ensure!(
        edit.state.file.as_deref() != Some(Path::new(path)),
        "{name} is this scene. It can't be a part of itself"
    );
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0;
    let node = edit.add_node("linked_scene", [0.0, below])?;
    let mut settings = edit.bare_node(&node)?;
    settings.set("path", path.into());
    edit.put_node(&node, settings);
    let mut record = Object::new(&edit.state.scene.free_label(stem), Some(&node));
    record.set("location", edit.state.scene.cursor().unwrap_or_default().0.into());
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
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

/// With our ending: without it nobody could open it again by hand. The old app's, and those of kept files, are refused when it
/// comes to writing.
fn named(path: PathBuf) -> PathBuf {
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if ending == "orrun" || ending.starts_with("orrastra") {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".orrastra");
    name.into()
}

/// Whether it is put together from other scene files, as the old app could.
fn made_of_scenes(scene: &Scene) -> bool {
    let parts = scene.top("compose").and_then(Value::map);
    let any = |name| {
        parts
            .and_then(|p| p.get(name)?.list())
            .is_some_and(|all| !all.is_empty())
    };
    any("sublayers") || any("references")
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

/// The names of the first few.
fn some_of(paths: &[Name]) -> String {
    let names: Vec<_> = paths.iter().take(3).map(|p| outside::file_name(p)).collect();
    let more = if paths.len() > 3 { " and others" } else { "" };
    format!("{}{more}", names.join(", "))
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
    outside::trust(&folder.to_string_lossy()); // the person chose it there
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
                let (sure, several): (Vec<_>, Vec<_>) = found.into_iter().partition(|(_, found)| found.sure);
                let left = many - sure.len() - several.len();
                let mut said = format!("{} found", files(sure.len()));
                if !several.is_empty() {
                    said += &format!(", {} to choose by hand", several.len());
                }
                if left > 0 {
                    said += &format!(", {left} not");
                }
                done.tell(&said, left > 0);
                done.found_several(several.into_iter().map(|(old, new)| (old, new.places)).collect());
                if !sure.is_empty() {
                    change_paths(
                        &done,
                        sure.into_iter()
                            .map(|(old, new)| (old, new.places[0].clone()))
                            .collect(),
                    );
                }
            }
            Err(e) => done.tell(&format!("{e:#}"), true),
        },
    );
    Ok(())
}

/// These objects and collections of another scene, by name or id, with what goes along. All of it when nothing is named.
fn from_scene(scene: &Scene, things: Option<Vec<Name>>, groups: Option<Vec<Name>>) -> Result<Scene> {
    let state = State {
        scene: scene.clone(),
        ..State::default()
    };
    if things.is_none() && groups.is_none() {
        let objects: Vec<Name> = scene.objects().iter().map(|(id, _)| id.clone()).collect();
        let collections: Vec<Name> = scene.collections().iter().map(|(id, _)| id.clone()).collect();
        return bring::of(&state, &objects, &collections);
    }
    let named = |all: Option<Vec<Name>>, find: fn(&State, &Name) -> Result<Name>| {
        let all = all.unwrap_or_default();
        all.iter().map(|name| find(&state, name)).collect::<Result<Vec<_>>>()
    };
    let (mut objects, collections) = (named(things, super::find_object)?, named(groups, super::collection)?);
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
