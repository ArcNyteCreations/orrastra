// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts, and work in the background.

use std::path::PathBuf;

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Kind, Map, Range, Setting, Time, Value, kind};

use super::{Args, Command, Does, Run, command, commands, maybe, objects, one_of, plain, switch, text, unknown};
use crate::events::{SceneScript, WHEN, scene_scripts};
use crate::lines::python;
use crate::near::meant;
use crate::python::{get_data, list_data, measure, weigh};
use crate::{Arrange, Edit, Editor, Script};

pub(super) fn list() -> Vec<Command> {
    let outside = Run::Outside;
    vec![
        Command {
            keys: &["Ctrl+Return"],
            words: "code",
            inputs: vec![
                text("code", "Code", "Python; the scene is `app`"),
                text("name", "Name", "What it is called in the history and the output"),
                switch(
                    "keep",
                    "Keep Variables",
                    "Run it with the variables of the console, and leave its own there",
                ),
            ],
            ..plain(
                "run_script",
                "Run Script",
                ("Script", 0),
                "Run the Python in the panel",
                outside(|d, _, a| {
                    let name = match a.text("name") {
                        "" => "Script",
                        name => name,
                    };
                    let script = Script {
                        name: name.into(),
                        code: a.text("code").into(),
                        kept: a.is("keep"),
                        ..Script::default()
                    };
                    d.python().run(d, script);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Alt+Return"],
            words: "part lines highlighted",
            ..plain(
                "run_selection",
                "Run Selection",
                ("Script", 0),
                "Run only what is selected in the editor, or the line the cursor is in",
                Run::Window(|l, _| l.run_selection = true),
            )
        },
        Command {
            keys: &["Ctrl+."],
            words: "cancel kill endless",
            ..plain(
                "stop_script",
                "Stop Script",
                ("Script", 0),
                "Stop the running script, whatever it is doing",
                outside(|d, _, _| {
                    d.python().stop();
                    Ok(())
                }),
            )
        },
        Command {
            words: "cancel",
            ..plain(
                "stop_jobs",
                "Stop Background Work",
                ("Edit", 3),
                "Stop everything that runs in the background",
                outside(|d, _, _| {
                    d.jobs().now().iter().filter(|j| !j.must).for_each(|j| j.stop());
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![
                maybe(text("object", "Object", "Whose shape")),
                maybe(text("node", "Node", "Or the node that gives it")),
                one_of(
                    "domain",
                    "Domain",
                    "What has the numbers",
                    &["point", "corner", "face", "object"],
                ),
                Setting {
                    default: "P".into(),
                    ..text("attribute", "Attribute", "Its name, as list_data tells. P is the place")
                },
            ],
            ..plain(
                "get_data",
                "Get Data",
                ("", 0),
                "All numbers of an attribute at once, in the shape's own space. numpy.asarray takes them without a copy",
                Run::Data(get_data),
            )
        },
        Command {
            menu: None,
            inputs: vec![
                maybe(text("object", "Object", "Whose shape")),
                maybe(text("node", "Node", "Or the node that gives it")),
            ],
            ..plain(
                "list_data",
                "List Data",
                ("", 0),
                "How many points, corners and faces a shape has, and their attributes",
                Run::Data(list_data),
            )
        },
        Command {
            menu: None,
            words: "size dimensions distance apart gap overlap touch bounds box how big far tall height ground",
            inputs: vec![objects()],
            ..plain(
                "measure",
                "Measure",
                ("", 0),
                "The box around each object in the scene, in meters. For the boxes of every two: how far apart, whether they touch or overlap, and the gap along x, y and z, below 0 where they reach past each other",
                Run::Data(measure),
            )
        },
        Command {
            menu: None,
            words: "mass weight heavy kilograms density",
            inputs: vec![objects()],
            ..plain(
                "weigh",
                "Weigh",
                ("", 0),
                "What each object weighs in kg, by its size in the scene and its material, and all of them together. An object without a weight says why, and about means that its shape was too hard to measure exactly",
                Run::Data(weigh),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_frame",
                "Get Frame",
                ("", 0),
                "The frame that is shown. Every tool works at this one, or at another with frame=",
                Run::Answer(|s, a| Ok(a.frame().unwrap_or(Time::first(&s.scene).frame).into())),
            )
        },
        Command {
            words: "new file python",
            ..plain(
                "new_script",
                "New Script",
                ("Script", 1),
                "Open an empty page for a script",
                outside(|d, _, _| {
                    d.scripts().add("", "");
                    Ok(())
                }),
            )
        },
        Command {
            words: "load file python",
            inputs: vec![text("path", "File", "The script to open")],
            ..plain(
                "open_script",
                "Open Script...",
                ("Script", 1),
                "Open a Python file in the editor",
                outside(|d, _, a| {
                    d.scripts().open_file(d, path(a)?);
                    Ok(())
                }),
            )
        },
        Command {
            words: "undo close tab",
            ..plain(
                "open_closed_script",
                "Open Closed Script",
                ("Script", 1),
                "Bring back the script that was closed last, as it was",
                outside(|d, _, _| d.scripts().open_again()),
            )
        },
        Command {
            words: "store file python",
            ..plain(
                "save_script",
                "Save Script",
                ("Script", 1),
                "Save the script in the editor to its file",
                outside(|d, _, _| {
                    let page = d.scripts().active().ok_or_else(|| anyhow!("No script is open"))?;
                    d.scripts().save(d, page.id, None, false)
                }),
            )
        },
        Command {
            words: "store file python copy",
            inputs: vec![text("path", "File", "Where to save the script")],
            ..plain(
                "save_script_as",
                "Save Script As...",
                ("Script", 1),
                "Save the script in the editor to a new file",
                outside(|d, _, a| {
                    let page = d.scripts().active().ok_or_else(|| anyhow!("No script is open"))?;
                    let mut path = path(a)?;
                    if path.extension().is_none() {
                        path.set_extension("py");
                    }
                    d.scripts().save(d, page.id, Some(path), true)
                }),
            )
        },
        Command {
            words: "handler event store embed",
            inputs: vec![
                text("name", "Name", "What it is called in the scene"),
                text("code", "Code", "Python; the scene is `app`"),
                one_of(
                    "on",
                    "Runs",
                    "By itself, or never. Whoever opens the scene is asked first",
                    &WHEN,
                ),
            ],
            ..plain(
                "keep_script",
                "Keep Script in Scene...",
                ("Script", 2),
                "Save a script in the scene, to have it wherever the scene goes",
                Run::Change(|e, a| {
                    let name = a.text("name").trim();
                    ensure!(!name.is_empty(), "Give the script a name");
                    ensure!(!a.text("code").trim().is_empty(), "There is no script to keep");
                    let script = [("code", "code"), ("on", "on")].map(|(n, i)| (n.into(), a.text(i).into()));
                    in_scene(e, name, Some(Value::Map(script.into_iter().collect())));
                    Ok(())
                }),
            )
        },
        Command {
            words: "delete embed handler",
            inputs: vec![text("name", "Name", "The script to remove")],
            ..plain(
                "remove_script",
                "Remove Script from Scene...",
                ("Script", 2),
                "Take a script out of the scene",
                Run::Change(|e, a| {
                    let (name, all) = (a.text("name"), scene_scripts(&e.state.scene));
                    let there = all.iter().any(|k| *k.name == *name);
                    let have = all.iter().map(|k| &*k.name);
                    ensure!(there, "The scene has no script {name}{}", meant(name, have));
                    in_scene(e, name, None);
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_scripts",
                "List Scripts",
                ("", 0),
                "The scripts in the scene, and when each runs",
                Run::Answer(|s, _| {
                    let one = |k: SceneScript| {
                        let said = [("code".into(), Value::Text(k.code)), ("on".into(), Value::Text(k.when))];
                        (k.name, Value::Map(said.into_iter().collect()))
                    };
                    Ok(Value::Map(scene_scripts(&s.scene).into_iter().map(one).collect()))
                }),
            )
        },
        Command {
            words: "empty log print",
            ..plain(
                "clear_output",
                "Clear Output",
                ("Script", 3),
                "Forget what scripts have printed",
                outside(|d, _, _| {
                    d.python().clear(d);
                    Ok(())
                }),
            )
        },
        Command {
            words: "log export text print",
            inputs: vec![text("path", "File", "Where to save it")],
            ..plain(
                "save_output",
                "Save Output...",
                ("Script", 3),
                "Save what scripts have printed as a text file",
                outside(|d, _, a| {
                    let (path, desk, text) = (path(a)?, d.clone(), d.python().output());
                    let work = move |_: &_| crate::paper::write(&path, text.as_bytes());
                    d.jobs().must("Saving the output", work, move |did| match did {
                        Ok(()) => desk.tell("Saved the output", false),
                        Err(e) => desk.tell(&format!("The output can't be saved: {e:#}"), true),
                    });
                    Ok(())
                }),
            )
        },
        Command {
            words: "copy python name tooltip api",
            ..plain(
                "toggle_script_names",
                "Script Names",
                ("Script", 3),
                "Have tooltips say what scripts call each tool, as those of settings always do",
                Run::Window(|l, _| l.script_names = !l.script_names),
            )
        },
        Command {
            words: "forget variables python restart",
            ..plain(
                "reset_console",
                "Reset Console",
                ("Script", 3),
                "Forget the variables of the console, and start Python anew",
                outside(|d, _, _| {
                    ensure!(
                        d.python().running().is_none(),
                        "A script is still running. Stop it first"
                    );
                    d.python().reset();
                    d.tell("The console has no variables now", false);
                    Ok(())
                }),
            )
        },
        Command {
            words: "gb ram maximum",
            inputs: vec![Setting {
                kind: Kind::Number(Range {
                    min: 0.0,
                    max: 4096.0,
                    usual: Some([1.0, 64.0]),
                    step: 1.0,
                    decimals: 1,
                    whole: false,
                }),
                default: 8.0.into(),
                unit: "GB".into(),
                ..text("limit", "Limit", "0 sets none")
            }],
            ..plain(
                "script_memory",
                "Memory for Scripts...",
                ("Script", 3),
                "How much memory a script or an add-on may use before it is ended, so that it can't take all of it",
                outside(|d, _, a| {
                    d.set_memory(a.0.get("limit").and_then(Value::number).unwrap_or(8.0));
                    Ok(())
                }),
            )
        },
        Command {
            words: "plugin extension manage list",
            ..plain(
                "toggle_addons",
                "Add-ons",
                ("Script", 4),
                "See what is installed, turn it on and off, and set it up",
                Run::Window(|l, _| l.arrange.push(Arrange::Toggle(Editor::Addons))),
            )
        },
        Command {
            words: "claude mcp agent assistant chat connect model",
            ..plain(
                "toggle_ai",
                "AI",
                ("Script", 4),
                "Let AI programs work on the scene beside you, see what they did, and take it back",
                Run::Window(|l, _| l.arrange.push(Arrange::Toggle(Editor::Ai))),
            )
        },
        Command {
            words: "plugin extension zip package",
            inputs: vec![text("path", "File", "The .zip, or the folder of an add-on")],
            ..plain(
                "install_addon",
                "Install Add-on...",
                ("Script", 4),
                "Look at an add-on and what it wants to use, and then install it or not",
                outside(|d, _, a| {
                    d.addons().look(d, path(a)?);
                    Ok(())
                }),
            )
        },
        Command {
            words: "plugin extension reload refresh",
            ..plain(
                "read_addons",
                "Read Add-ons Again",
                ("Script", 4),
                "Take in what has changed in the folder of add-ons, for those who write one",
                outside(|d, _, _| {
                    d.addons().read_again(d);
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![text(
                "command",
                "Command",
                "Its name in scripts. All of them when left out",
            )],
            ..plain(
                "help",
                "Help",
                ("", 0),
                "What a tool does, what it takes, and in which units",
                Run::Answer(|_, a| match a.text("command") {
                    "" => {
                        let line = |c: &&Command| format!("{:<24} {}", c.id, c.help);
                        let all: Vec<String> = commands().iter().map(line).collect();
                        Ok(all.join("\n").as_str().into())
                    }
                    id => Ok(help(command(id).ok_or_else(|| unknown(id))?).as_str().into()),
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "version",
                "Version",
                ("", 0),
                "The version of Orrastra, and of its list of tools",
                Run::Answer(|_, _| {
                    let all = [
                        ("orrastra", env!("CARGO_PKG_VERSION").into()),
                        ("tools", Value::Int(TOOLS)),
                        ("scene", Value::Int(orrastra_scene::FORMAT)),
                    ];
                    Ok(Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect()))
                }),
            )
        },
    ]
}

/// Scripts to begin with, by what they do.
pub const EXAMPLES: [(&str, &str); 5] = [
    ("A Row of Cubes", include_str!("../examples/row.py")),
    ("Scatter Copies", include_str!("../examples/scatter.py")),
    ("List Objects", include_str!("../examples/list.py")),
    ("Read the Points", include_str!("../examples/points.py")),
    ("Make and Save Scenes", include_str!("../examples/files.py")),
];

/// Counts up when a tool or one of its inputs goes or means something else. `tests/names.txt` has them all.
const TOOLS: i64 = 1;

fn path(args: &Args) -> Result<PathBuf> {
    ensure!(!args.text("path").is_empty(), "Which file?");
    Ok(args.text("path").into())
}

fn in_scene(edit: &mut Edit, name: &str, script: Option<Value>) {
    let old = edit.state.scene.top("scripts").cloned();
    let mut all = match &old {
        Some(Value::Map(all)) => all.clone(),
        _ => Map::default(),
    };
    match script {
        Some(script) => all.set(name, script),
        None => drop(all.take(name)),
    }
    let all = Value::Map(all);
    if old.as_ref() != Some(&all) {
        edit.bytes += all.added(old.as_ref());
        edit.scene().set_top("scripts", all);
    }
}

/// One input of a tool, or one setting: what it is called, and what it takes.
pub(crate) fn takes(input: &Setting) -> String {
    let takes = match &input.kind {
        Kind::Number(r) if r.whole => "a whole number".into(),
        Kind::Number(_) => "a number".into(),
        // only what goes along three axes has no usual value
        Kind::Numbers(_) => format!("{} numbers", input.default.list().map_or(3, <[_]>::len)),
        Kind::Color(_) => "red, green and blue, where 1 is white".into(),
        Kind::Parts => "points, edges and faces, as app.get_parts() gives them".into(),
        Kind::Object => "an object, by its id or its name".into(),
        Kind::Collection => "a collection, by its id or its name".into(),
        Kind::Strokes => "strokes of brushes, by their ids".into(),
        Kind::Materials => "a map with the id of a material for each name in the file".into(),
        Kind::Cage => "a map with points and faces, as the setting itself gives it".into(),
        Kind::Made => "nothing: Orrastra writes it".into(),
        Kind::Switch => "True or False".into(),
        Kind::Switches => "3 times True or False".into(),
        Kind::Choice(all) => all.iter().map(|c| format!("'{c}'")).collect::<Vec<_>>().join(" or "),
        Kind::Text | Kind::Drawn(_) => String::new(),
    };
    let unit = Some(&input.unit).filter(|u| !u.is_empty()).map(|u| format!(" in {u}"));
    let mut line = format!("  {}: {takes}{}", input.id, unit.unwrap_or_default());
    if !input.help.is_empty() {
        line += if takes.is_empty() { "" } else { ". " };
        line += &input.help;
    }
    line
}

/// What a tool does and takes, for people who write scripts.
pub fn help(command: &Command) -> String {
    let mut lines = vec![];
    let usual = |i: &Setting| format!("{}={}", i.id, python(&i.default));
    // what makes something passes on its id by itself, and a shape its type
    let own = |i: &&Setting| *i.id != *"new" && !i.name.is_empty() && !(*i.id == *"type" && i.help.is_empty());
    let inputs: Vec<_> = command.inputs.iter().filter(own).collect();
    let given: Vec<_> = inputs.iter().map(|i| usual(i)).collect();
    lines.push(format!("app.{}({})", command.id, given.join(", ")));
    lines.push(format!(
        "{}. {}.",
        command.name.trim_end_matches("..."),
        command.help.trim_end_matches('.')
    ));
    lines.extend(inputs.into_iter().map(takes));
    let makes = command
        .inputs
        .iter()
        .find(|i| *i.id == *"type")
        .and_then(|i| kind(i.default.text()?));
    if let Some(kind) = makes {
        let sizes = kind.settings.iter().filter(|s| ["m", "mm"].contains(&&*s.unit));
        let sizes: Vec<_> = sizes
            .map(|s| format!("{}={} {}", s.id, python(&s.default), s.unit))
            .collect();
        lines.push(format!(
            "It begins with {}, and stands on the ground. These are settings of its node, a {}: \
             app.get_objects(names=[it])[it]['node'], where it is the id this gives.",
            sizes.join(", "),
            kind.id
        ));
    }
    match command.does() {
        Does::Reads => lines.push("It only answers and changes nothing.".into()),
        Does::Beyond => lines.push("It does more than change the scene, so an AI can't use it.".into()),
        Does::Changes | Does::Shows | Does::Addon => {}
    }
    if let Some((menu, _)) = command.menu.filter(|(menu, _)| !menu.is_empty()) {
        let key = command.keys.first().map(|k| format!(", {k}")).unwrap_or_default();
        lines.push(format!("In the menu {menu}{key}."));
    }
    lines.join("\n")
}
