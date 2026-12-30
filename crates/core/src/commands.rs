// SPDX-License-Identifier: GPL-3.0-or-later
//! The one list of tools. Menus, search, keys, the tool column, scripts and AI are all made from it, so a tool is added
//! here and nowhere else.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail};
use orrastra_scene::{Kind, Map, Name, Range, Setting, Value, kind, kinds};

use crate::look::{Look, Panel, Seen, Shading, Workspace};
use crate::{Desk, Edit, State, Urgency};

/// One thing a person, a script or an AI can do.
pub struct Command {
    /// What scripts call it. Old names stay where they fit.
    pub id: &'static str,
    pub name: &'static str,
    /// One line for the tooltip.
    pub help: &'static str,
    /// Other words people look for.
    pub words: &'static str,
    /// "Ctrl+Z"; the first is shown.
    pub keys: &'static [&'static str],
    /// The menu it is in; a line is drawn where the number changes. None only for what scripts ask.
    pub menu: Option<(&'static str, u8)>,
    /// In the tool column, with this icon.
    pub icon: Option<&'static str>,
    pub at: Where,
    pub inputs: Vec<Setting>,
    /// May take longer than a moment in a huge scene. The others are held to one millisecond by a test.
    pub long: bool,
    /// Why it can't be used now, in words.
    pub refuses: fn(&State) -> Option<&'static str>,
    pub run: Run,
}

/// What the mouse is over decides which keys count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Anywhere,
    View,
    Nodes,
}

/// What a command does.
#[derive(Clone, Copy)]
pub enum Run {
    /// Changes the state, and depends on nothing but the state and its inputs: it can be written down and done again.
    Change(fn(&mut Edit, &Args) -> Result<()>),
    /// Answers a question of a script.
    Answer(fn(&State, &Args) -> Result<Value>),
    /// Does something outside the scene: files, scripts, jobs, undo. Never done again by itself.
    Outside(fn(&Desk, &State, &Args) -> Result<()>),
    /// Changes only what this window shows, on the window's own thread.
    Window(fn(&mut Look, &Args)),
}

/// What a command is given, by the names of its inputs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args(pub Map);

impl FromIterator<(Name, Value)> for Args {
    fn from_iter<I: IntoIterator<Item = (Name, Value)>>(all: I) -> Args {
        Args(all.into_iter().collect())
    }
}

/// The inputs that name nodes.
const NODES: [&str; 4] = ["nodes", "node", "source", "target"];

impl Args {
    fn text(&self, name: &str) -> &str {
        self.0.get(name).and_then(Value::text).unwrap_or_default()
    }

    /// Names separated by commas or in a list. None when the input was left out; an empty list is no names.
    fn given(&self, name: &str) -> Result<Option<Vec<Name>>> {
        let names = match self.0.get(name) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Text(t)) => t
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(Name::from)
                .collect(),
            Some(Value::List(l)) => {
                let one = |v: &Value| v.text().map(Name::from);
                l.iter()
                    .map(one)
                    .collect::<Option<_>>()
                    .ok_or_else(|| anyhow!("A name is a text"))?
            }
            Some(_) => bail!("Names are a text or a list of texts"),
        };
        Ok(Some(names))
    }

    /// The nodes to work on: what is picked when none are named.
    fn nodes(&self, state: &State) -> Result<Vec<Name>> {
        Ok(self.given("nodes")?.unwrap_or_else(|| state.picked.to_vec()))
    }

    /// The same with other names for nodes.
    pub(crate) fn renamed(&self, names: &HashMap<Name, Name>) -> Args {
        let new = |n: &str| names.get(n).map_or(n, |n| n).to_owned();
        let one = |(id, v): (&Name, &Value)| {
            let v = match v {
                Value::Text(t) if NODES.contains(&&**id) => {
                    let all: Vec<String> = t.split(',').map(|n| new(n.trim())).collect();
                    all.join(",").as_str().into()
                }
                Value::List(l) if NODES.contains(&&**id) => Value::List(
                    l.iter()
                        .map(|v| v.text().map_or(v.clone(), |n| new(n).as_str().into()))
                        .collect(),
                ),
                v => v.clone(),
            };
            (id.clone(), v)
        };
        self.0.iter().map(one).collect()
    }

    fn three(&self, name: &str) -> [f64; 3] {
        self.0.get(name).and_then(Value::numbers).unwrap_or_default()
    }
}

impl Command {
    /// The given inputs, checked, with defaults for the rest.
    pub fn fill(&self, args: &Args) -> Result<Args> {
        for (name, _) in args.0.iter() {
            if !self.inputs.iter().any(|i| i.id == *name) {
                bail!("{} has no input {name}", self.name);
            }
        }
        let fill = |i: &Setting| {
            let Some(value) = args.0.get(&i.id) else {
                return Ok((i.id.clone(), i.default.clone()));
            };
            let free = matches!(i.kind, Kind::Text); // a script may give a list of names, or any value of a setting
            match i.refuses(value).filter(|_| !free) {
                Some(why) => Err(anyhow!(why)),
                None => Ok((i.id.clone(), value.clone())),
            }
        };
        self.inputs.iter().map(fill).collect()
    }
}

pub fn command(id: &str) -> Option<&'static Command> {
    commands().iter().find(|c| c.id == id)
}

pub fn commands() -> &'static [Command] {
    &ALL
}

/// Something search found: a command, with what to give it.
pub struct Found {
    pub command: &'static Command,
    pub name: Name,
    pub args: Args,
}

/// Commands and node types whose name or other words fit, the best first.
pub fn search(query: &str) -> Vec<Found> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    // Every word has to be somewhere. Better: at the start of the name, then at the start of a word, then anywhere.
    let rate = |name: &str, more: &str| -> Option<usize> {
        let (name, more) = (name.to_lowercase(), more.to_lowercase());
        let each = words.iter().map(|w| {
            let starts = |t: &str| t.split_whitespace().any(|x| x.starts_with(w.as_str()));
            match () {
                () if name.starts_with(w.as_str()) => Some(0),
                () if starts(&name) => Some(1),
                () if starts(&more) => Some(2),
                () if name.contains(w.as_str()) => Some(3),
                () if more.contains(w.as_str()) => Some(4),
                () => None,
            }
        });
        Some(each.sum::<Option<usize>>()? * 100 + name.len())
    };
    let shown = commands().iter().filter(|c| c.menu.is_some());
    let mut all: Vec<(usize, Found)> = shown
        .filter_map(|c| {
            let found = Found {
                command: c,
                name: c.name.into(),
                args: Args::default(),
            };
            Some((rate(c.name, &format!("{} {}", c.words, c.help))?, found))
        })
        .collect();
    if !words.is_empty() {
        let add = command("add_node").expect("it is in the list");
        all.extend(kinds().iter().filter_map(|k| {
            let found = Found {
                command: add,
                name: format!("Add {}", k.name).into(),
                args: [("type".into(), Value::Text(k.id.clone()))].into_iter().collect(),
            };
            Some((rate(&k.name, &format!("add node {} {}", k.group, k.id))? + 50, found))
        }));
    }
    all.sort_by_key(|(rate, _)| *rate);
    all.into_iter().map(|(_, f)| f).collect()
}

fn text(id: &str, name: &str, help: &str) -> Setting {
    Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: "".into(),
        kind: Kind::Text,
        default: "".into(),
    }
}

fn three(id: &str, name: &str, unit: &str, usual: f64) -> Setting {
    Setting {
        id: id.into(),
        name: name.into(),
        help: "".into(),
        unit: unit.into(),
        kind: Kind::Numbers(Range {
            min: -1e9,
            max: 1e9,
            usual: Some([-usual, usual]),
            step: 0.01,
            decimals: 3,
            whole: false,
        }),
        default: [0.0; 3].into(),
    }
}

const ALWAYS: fn(&State) -> Option<&'static str> = |_| None;
const PICKED: fn(&State) -> Option<&'static str> = |s| s.picked.is_empty().then_some("Nothing is picked");

/// A command with nothing special about it, to fill in the rest from.
fn plain(id: &'static str, name: &'static str, menu: (&'static str, u8), help: &'static str, run: Run) -> Command {
    Command {
        id,
        name,
        help,
        words: "",
        keys: &[],
        menu: Some(menu),
        icon: None,
        long: false,
        at: Where::Anywhere,
        inputs: vec![],
        refuses: ALWAYS,
        run,
    }
}

static ALL: LazyLock<Vec<Command>> = LazyLock::new(|| {
    let (change, answer, outside) = (Run::Change, Run::Answer, Run::Outside);
    let window = Run::Window;
    let names = |id, name, help| Setting {
        default: Value::Null,
        ..text(id, name, help)
    };
    let nodes = || {
        names(
            "nodes",
            "Nodes",
            "Names with commas between; what is picked when left out",
        )
    };
    let mut all = vec![
        Command {
            keys: &["Ctrl+N"],
            words: "empty clear",
            ..plain(
                "new_scene",
                "New",
                ("File", 0),
                "Start an empty scene",
                outside(|d, s, _| {
                    d.put(orrastra_scene::Scene::new(), None, s.version);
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
                    d.open_file(path(a)?, s.version);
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
                "Open a made-up scene of 2,406 objects and 5,832 nodes, to try things in",
                outside(|d, s, _| {
                    let (desk, over) = (d.clone(), s.version);
                    let put = move |scene| match scene {
                        Ok(scene) => desk.put(scene, None, over),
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
            ..plain(
                "save",
                "Save",
                ("File", 1),
                "Save the scene to its file",
                outside(|d, s, _| {
                    let path = s
                        .file
                        .clone()
                        .ok_or_else(|| anyhow!("Use Save As first: this scene has no file yet"))?;
                    d.save_file(s, path);
                    Ok(())
                }),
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
                        path.set_extension("orrun");
                    }
                    d.save_file(s, path);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+Q"],
            words: "exit close",
            ..plain(
                "quit",
                "Quit",
                ("File", 9),
                "Close Orrastra",
                window(|l, _| l.quit = true),
            )
        },
        Command {
            keys: &["Ctrl+Z"],
            words: "back",
            refuses: |s| s.undo.is_none().then_some("There is nothing to undo"),
            ..plain(
                "undo",
                "Undo",
                ("Edit", 0),
                "Take back the last change",
                outside(|_, _, _| Ok(())),
            )
        },
        Command {
            keys: &["Ctrl+Shift+Z", "Ctrl+Y"],
            words: "again forward",
            refuses: |s| s.redo.is_none().then_some("There is nothing to redo"),
            ..plain(
                "redo",
                "Redo",
                ("Edit", 0),
                "Bring back what was undone",
                outside(|_, _, _| Ok(())),
            )
        },
        Command {
            keys: &["X", "Delete"],
            words: "remove erase",
            inputs: vec![nodes()],
            refuses: PICKED,
            long: true,
            ..plain(
                "delete_nodes",
                "Delete",
                ("Edit", 1),
                "Remove what is picked",
                change(delete),
            )
        },
        Command {
            keys: &["Shift+D"],
            words: "copy",
            inputs: vec![nodes()],
            refuses: PICKED,
            long: true,
            ..plain(
                "duplicate",
                "Duplicate",
                ("Edit", 1),
                "Copy what is picked",
                change(duplicate),
            )
        },
        Command {
            keys: &["Ctrl+K", "F3"],
            words: "find command",
            ..plain(
                "search",
                "Search...",
                ("Edit", 2),
                "Find any tool by name",
                window(|l, _| l.search = true),
            )
        },
        Command {
            keys: &["A"],
            words: "everything",
            long: true,
            ..plain(
                "select_all",
                "All",
                ("Select", 0),
                "Pick every object",
                change(|e, _| {
                    let ends = e
                        .state
                        .scene
                        .objects()
                        .iter()
                        .filter_map(|(_, o)| o.text("node").cloned());
                    let ends = ends.collect();
                    e.pick(ends);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Alt+A"],
            words: "deselect nothing",
            ..plain(
                "select_none",
                "None",
                ("Select", 0),
                "Pick nothing",
                change(|e, _| {
                    e.pick(vec![]);
                    Ok(())
                }),
            )
        },
        Command {
            words: "pick",
            inputs: vec![nodes(), {
                let mut more = text(
                    "how",
                    "How",
                    "New: only these. More: these too. Toggle: turn each one around",
                );
                more.kind = Kind::Choice(["new", "more", "toggle"].map(Name::from).into());
                more.default = "new".into();
                more
            }],
            ..plain(
                "select",
                "By Name...",
                ("Select", 1),
                "Pick nodes and objects by name",
                change(select),
            )
        },
        Command {
            keys: &["Num ."],
            words: "zoom to focus",
            at: Where::Anywhere,
            refuses: PICKED,
            ..plain(
                "frame_picked",
                "Frame Selected",
                ("View", 0),
                "Show what is picked",
                window(|l, _| l.frame = Some(Seen::Picked)),
            )
        },
        Command {
            keys: &["Home"],
            words: "zoom fit everything",
            ..plain(
                "frame_all",
                "Frame All",
                ("View", 0),
                "Show everything",
                window(|l, _| l.frame = Some(Seen::All)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 1"],
            ..plain(
                "view_front",
                "Front",
                ("View", 1),
                "Look from the front, without perspective",
                window(|l, _| l.camera.from(-90.0, 0.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 3"],
            words: "side",
            ..plain(
                "view_right",
                "Right",
                ("View", 1),
                "Look from the right, without perspective",
                window(|l, _| l.camera.from(0.0, 0.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 7"],
            words: "above",
            ..plain(
                "view_top",
                "Top",
                ("View", 1),
                "Look from above, without perspective",
                window(|l, _| l.camera.from(-90.0, 90.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 5"],
            words: "orthographic",
            ..plain(
                "view_flat",
                "Perspective",
                ("View", 1),
                "Turn perspective on or off",
                window(|l, _| l.camera.flat = !l.camera.flat),
            )
        },
        Command {
            words: "shading",
            ..plain(
                "shade_solid",
                "Solid",
                ("View", 2),
                "Every object in the same gray",
                window(|l, _| l.shading = Shading::Solid),
            )
        },
        Command {
            words: "shading random",
            ..plain(
                "shade_color",
                "Color",
                ("View", 2),
                "Each object in a color of its own",
                window(|l, _| l.shading = Shading::Color),
            )
        },
        Command {
            words: "ground floor",
            ..plain(
                "toggle_grid",
                "Grid",
                ("View", 2),
                "Show or hide the grid",
                window(|l, _| l.grid = !l.grid),
            )
        },
        Command {
            keys: &["N"],
            words: "properties panel outliner",
            ..plain(
                "toggle_sidebar",
                "Sidebar",
                ("Window", 0),
                "Show or hide the object list and settings",
                window(|l, _| l.sidebar = !l.sidebar),
            )
        },
        Command {
            keys: &["T"],
            words: "tools column",
            ..plain(
                "toggle_tools",
                "Toolbar",
                ("Window", 0),
                "Show or hide the tool column",
                window(|l, _| l.tools = !l.tools),
            )
        },
        Command {
            keys: &["Shift+F3"],
            words: "graph network",
            ..plain(
                "toggle_nodes",
                "Node Editor",
                ("Window", 1),
                "Show or hide the nodes",
                window(|l, _| l.toggle(Panel::Nodes)),
            )
        },
        Command {
            keys: &["Shift+F4"],
            words: "script console",
            ..plain(
                "toggle_python",
                "Python",
                ("Window", 1),
                "Show or hide the place to write scripts",
                window(|l, _| l.toggle(Panel::Python)),
            )
        },
        Command {
            words: "speed fps measure stop",
            ..plain(
                "toggle_meter",
                "Speed",
                ("Window", 2),
                "Show how fast the window is",
                window(|l, _| l.meter = !l.meter),
            )
        },
        Command {
            words: "benchmark fps measure",
            ..plain(
                "run_trial",
                "Speed Trial",
                ("Window", 2),
                "Play half a minute of work in the storage hall and show how fast the window was",
                window(|l, _| l.trial = true),
            )
        },
        Command {
            inputs: vec![
                text("type", "Type", "Which node"),
                text("at", "Place", "Where its card goes"),
            ],
            words: "create new",
            ..plain(
                "add_node",
                "Node...",
                ("Add", 9),
                "Add any node by its type",
                change(add_node),
            )
        },
        Command {
            inputs: vec![nodes(), three("by", "By", "m", 2.0)],
            keys: &["G"],
            at: Where::View,
            words: "translate location",
            icon: Some("move"),
            refuses: PICKED,
            ..plain(
                "move",
                "Move",
                ("Object", 0),
                "Move what is picked",
                change(|e, a| moved(e, a, false)),
            )
        },
        Command {
            inputs: vec![
                nodes(),
                three("by", "By", "°", 180.0),
                Setting {
                    default: Value::Null,
                    help: "The point to turn about; each one's own center or pivot when left out".into(),
                    ..three("about", "About", "m", 10.0)
                },
            ],
            keys: &["R"],
            at: Where::View,
            words: "turn",
            icon: Some("rotate"),
            refuses: PICKED,
            ..plain(
                "rotate",
                "Rotate",
                ("Object", 0),
                "Turn what is picked",
                change(|e, a| moved(e, a, true)),
            )
        },
        Command {
            keys: &["Ctrl+Num -"],
            at: Where::View,
            words: "boolean subtract difference",
            icon: Some("cut"),
            refuses: two,
            ..plain(
                "cut",
                "Cut",
                ("Object", 1),
                "Cut the others out of the last picked",
                change(|e, _| combine(e, "subtract")),
            )
        },
        Command {
            keys: &["Ctrl+J"],
            at: Where::View,
            words: "boolean union merge",
            icon: Some("join"),
            refuses: two,
            ..plain(
                "join",
                "Join",
                ("Object", 1),
                "Make one object of what is picked",
                change(|e, _| combine(e, "union")),
            )
        },
        Command {
            keys: &["H"],
            words: "invisible",
            inputs: vec![nodes()],
            refuses: PICKED,
            long: true,
            ..plain(
                "hide",
                "Hide",
                ("Object", 2),
                "Hide what is picked in the view",
                change(|e, a| seen(e, a, "view", Some(false))),
            )
        },
        Command {
            keys: &["Alt+H"],
            words: "unhide visible",
            long: true,
            ..plain(
                "show_all",
                "Show All",
                ("Object", 2),
                "Show everything that is hidden",
                change(show_all),
            )
        },
        Command {
            words: "eye visible",
            inputs: vec![nodes()],
            refuses: PICKED,
            long: true,
            ..plain(
                "toggle_view",
                "Show in View",
                ("Object", 2),
                "Show or hide in the view",
                change(|e, a| seen(e, a, "view", None)),
            )
        },
        Command {
            words: "camera visible",
            inputs: vec![nodes()],
            refuses: PICKED,
            long: true,
            ..plain(
                "toggle_render",
                "Show in Renders",
                ("Object", 2),
                "Show or hide in final renders",
                change(|e, a| seen(e, a, "render", None)),
            )
        },
        Command {
            keys: &["F2"],
            words: "name label",
            inputs: vec![nodes(), text("label", "Name", "The new name")],
            refuses: PICKED,
            ..plain(
                "rename",
                "Rename...",
                ("Object", 3),
                "Give the picked object a name",
                change(rename),
            )
        },
        Command {
            words: "node value",
            inputs: vec![
                text("node", "Node", ""),
                text("param", "Setting", ""),
                text("value", "Value", ""),
            ],
            ..plain(
                "set_node_param",
                "Set a Setting...",
                ("Node", 0),
                "Change one setting of a node",
                change(|e, a| {
                    let value = a.0.get("value").cloned().unwrap_or(Value::Null);
                    e.set(a.text("node"), a.text("param"), value)
                }),
            )
        },
        Command {
            words: "wire link",
            inputs: ends(),
            ..plain(
                "connect",
                "Connect...",
                ("Node", 1),
                "Wire an output into an input",
                change(|e, a| {
                    let end = |n| a.text(n);
                    e.connect(end("source"), end("output"), end("target"), end("input"))
                }),
            )
        },
        Command {
            words: "unwire unlink",
            inputs: ends().split_off(2),
            ..plain(
                "disconnect",
                "Disconnect...",
                ("Node", 1),
                "Take the wires out of an input",
                change(|e, a| {
                    let (node, into) = (a.text("target"), a.text("input"));
                    e.node(node)?;
                    e.scene().unplug(node, into);
                    Ok(())
                }),
            )
        },
        Command {
            words: "position card",
            inputs: vec![nodes(), three("by", "By", "", 100.0)],
            ..plain(
                "move_nodes",
                "Move Cards...",
                ("Node", 2),
                "Move the cards of nodes in the editor",
                change(move_nodes),
            )
        },
        Command {
            keys: &["Ctrl+Return"],
            words: "code",
            inputs: vec![text("code", "Code", "Python; the scene is `app`")],
            ..plain(
                "run_script",
                "Run Script",
                ("Script", 0),
                "Run the Python in the panel",
                outside(|d, _, a| {
                    d.python().run(d, a.text("code"));
                    Ok(())
                }),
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
        // What scripts ask. It is all on screen, so none is in a menu.
        Command {
            menu: None,
            ..plain(
                "list_nodes",
                "Nodes",
                ("", 0),
                "The names of all nodes",
                answer(|s, _| {
                    Ok(Value::List(
                        s.scene.nodes().iter().map(|(n, _)| Value::Text(n.clone())).collect(),
                    ))
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![names("names", "Names", "The nodes to ask about; all when left out")],
            ..plain(
                "get_nodes",
                "Nodes in full",
                ("", 0),
                "Everything about many nodes at once",
                answer(|s, a| {
                    let one = |(name, node): (&Name, &std::sync::Arc<orrastra_scene::Node>)| {
                        (name.clone(), Value::Map(node.all().clone()))
                    };
                    let nodes = s.scene.nodes();
                    let Some(names) = a.given("names")? else {
                        return Ok(Value::Map(nodes.iter().map(one).collect()));
                    };
                    let get = |n: &Name| {
                        nodes
                            .get(n)
                            .map(|node| one((n, node)))
                            .ok_or_else(|| anyhow!("There is no node {n}"))
                    };
                    Ok(Value::Map(names.iter().map(get).collect::<Result<_>>()?))
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_picked",
                "Picked",
                ("", 0),
                "The names of what is picked",
                answer(|s, _| Ok(Value::List(s.picked.iter().map(|n| Value::Text(n.clone())).collect()))),
            )
        },
    ];
    for (id, name, icon, help) in [
        ("add_cube", "Cube", "cube", "field_box"),
        ("add_cylinder", "Cylinder", "cylinder", "field_cylinder"),
        ("add_sphere", "Sphere", "sphere", "field_sphere"),
        ("add_cone", "Cone", "cone", "field_cone"),
        ("add_torus", "Torus", "torus", "field_torus"),
        ("add_capsule", "Capsule", "capsule", "field_capsule"),
    ] {
        let mut kind = text("type", "Type", "");
        kind.default = help.into();
        all.push(Command {
            icon: Some(icon),
            words: "shape mesh primitive object create",
            inputs: vec![kind],
            ..plain(id, name, ("Add", 0), "Add this shape on the ground", change(add_shape))
        });
    }
    for (id, name, to) in [
        ("go_layout", "Layout", |l: &mut Look, _: &Args| l.go(Workspace::Layout)),
        ("go_modeling", "Modeling", |l: &mut Look, _: &Args| {
            l.go(Workspace::Modeling)
        }),
        ("go_shading", "Shading", |l: &mut Look, _: &Args| {
            l.go(Workspace::Shading)
        }),
    ] as [(_, _, fn(&mut Look, &Args)); 3]
    {
        all.push(Command {
            words: "workspace tab",
            ..plain(id, name, ("Window", 3), "Go to this workspace", window(to))
        });
    }
    all
});

fn ends() -> Vec<Setting> {
    vec![
        text("source", "From", "The node it starts at"),
        text("output", "Output", ""),
        text("target", "To", "The node it ends in"),
        text("input", "Input", ""),
    ]
}

fn two(state: &State) -> Option<&'static str> {
    (state.picked.len() < 2).then_some("Pick two or more objects first; the last one stays")
}

fn path(args: &Args) -> Result<PathBuf> {
    match args.text("path") {
        "" => bail!("Which file?"),
        path => Ok(PathBuf::from(path)),
    }
}

fn select(edit: &mut Edit, args: &Args) -> Result<()> {
    let state = &edit.state;
    let given = args.given("nodes")?.unwrap_or_default();
    // an object is picked through the node it ends in
    let end = |name: Name| match state.scene.objects().get(&name).and_then(|o| o.text("node")) {
        Some(node) => node.clone(),
        None => name,
    };
    let given: Vec<Name> = given.into_iter().map(end).collect();
    if let Some(unknown) = given.iter().find(|n| state.scene.nodes().get(n).is_none()) {
        bail!("There is no {unknown}");
    }
    let how = args.text("how");
    let before = if how == "new" { &[][..] } else { &state.picked };
    let old: HashSet<&Name> = before.iter().collect();
    let mut new = HashSet::new();
    let given: Vec<&Name> = given.iter().filter(|n| new.insert(*n)).collect(); // each once
    let stay = before.iter().filter(|n| !new.contains(n));
    let come = given.into_iter().filter(|n| how != "toggle" || !old.contains(n));
    let picked = stay.chain(come).cloned().collect();
    edit.pick(picked);
    Ok(())
}

fn delete(edit: &mut Edit, args: &Args) -> Result<()> {
    let names = args.nodes(&edit.state)?;
    names.iter().try_for_each(|n| edit.node(n).map(drop))?;
    for name in names {
        if edit.node(&name).is_err() {
            continue; // it went along with one before
        }
        // an object goes with the steps only it was made of
        let object = edit.state.scene.object_of(&name).cloned();
        let mut next = vec![name];
        while let Some(name) = next.pop() {
            if object.is_some() {
                next.extend(edit.state.scene.wires_in(&name).map(|w| w.from.clone()).filter(|from| {
                    let mut users = edit.state.scene.wires_out(from);
                    users.all(|w| w.to == name) && edit.state.scene.object_of(from).is_none()
                }));
            }
            edit.scene().remove_node(&name);
        }
        if let Some(object) = object {
            edit.scene().remove_object(&object);
        }
    }
    let nodes = edit.state.scene.nodes().clone();
    edit.pick(
        edit.state
            .picked
            .iter()
            .filter(|n| nodes.get(n).is_some())
            .cloned()
            .collect(),
    );
    Ok(())
}

fn duplicate(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut picked = vec![];
    for name in args.nodes(&edit.state)? {
        // the node with everything it is made of
        let mut copies: Vec<(Name, Name)> = vec![];
        let mut next = vec![name.clone()];
        while let Some(old) = next.pop() {
            if copies.iter().any(|(o, _)| *o == old) {
                continue;
            }
            let mut node = edit.node(&old)?;
            let [x, y] = node.at();
            node.put_at([x + 40.0, y + 40.0]);
            let new = edit.name(&format!("{old}_"));
            edit.scene().set_node(&new, node);
            next.extend(edit.state.scene.wires_in(&old).map(|w| w.from.clone()));
            copies.push((old, new));
        }
        let new = |old: &Name| copies.iter().find(|(o, _)| o == old).map(|(_, n)| n.clone());
        for (old, copy) in &copies {
            let wires: Vec<_> = edit.state.scene.wires_in(old).cloned().collect();
            for w in wires {
                let from = new(&w.from).expect("everything it is made of was copied");
                edit.scene().add_wire(w.between(&from, copy));
            }
        }
        let copy = new(&name).expect("copied first");
        if let Some(object) = edit.state.scene.object_of(&name).cloned() {
            let mut record = edit.object(&object);
            record.set("node", Value::Text(copy.clone()));
            record.take("label");
            edit.scene().set_object(&copy, record);
        }
        picked.push(copy);
    }
    edit.pick(picked);
    Ok(())
}

fn add_node(edit: &mut Edit, args: &Args) -> Result<()> {
    let at = args.0.get("at").and_then(Value::numbers).unwrap_or_default();
    edit.add(args.text("type"), at).map(drop)
}

fn add_shape(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = args.text("type");
    let below = edit.state.scene.nodes().len() as f64 * 62.0; // a free spot in the node editor, without looking at all
    let name = edit.add(id, [0.0, below])?;
    // stands on the ground, a hand's width apart from nothing in particular
    let node = edit.node(&name)?;
    let size = |s: &str| node.setting(s).and_then(Value::number).unwrap_or_default();
    let up = match id {
        "field_box" => node
            .setting("size")
            .and_then(Value::numbers::<3>)
            .map_or(0.5, |s| s[2] / 2.0),
        "field_sphere" => size("radius"),
        "field_torus" => size("minor_radius"),
        "field_capsule" => size("length") / 2.0 + size("radius"),
        _ => size("height") / 2.0,
    };
    edit.set(&name, "center", [0.0, 0.0, up].into())?;
    let number = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    let label = format!("{} {number}", kind(id).map_or(id, |k| &k.name));
    let record = [("node", &*name), ("label", &label)];
    let record = record.into_iter().map(|(n, v)| (n.into(), v.into())).collect();
    edit.scene().set_object(&name, record);
    Ok(())
}

/// Moves or turns: through the shape's own place where it has one, otherwise with a Transform at its end.
fn moved(edit: &mut Edit, args: &Args, turn: bool) -> Result<()> {
    let by = args.three("by");
    let (picked, mut ends) = (edit.state.picked.clone(), HashMap::new());
    for name in args.nodes(&edit.state)? {
        let node = edit.node(&name)?;
        let kind = kind(&node.kind).ok_or_else(|| anyhow!("{name} is of a type Orrastra doesn't have"))?;
        let own = [["center", "rotation"], ["translate", "rotate"]];
        let (target, [place, turned]) = match own.iter().find(|s| kind.setting(s[usize::from(turn)]).is_some()) {
            Some(settings) => (name, *settings),
            None => {
                let Some(out) = kind.outputs.iter().find(|o| &*o.carries == "field") else {
                    bail!("{} can't be moved", kind.name);
                };
                let [x, y] = node.at();
                let after = edit.add("field_transform", [x + 220.0, y])?;
                edit.connect(&name, &out.id, &after, "field")?;
                if let Some(object) = edit.state.scene.object_of(&name).cloned() {
                    let mut record = edit.object(&object);
                    record.set("node", Value::Text(after.clone()));
                    edit.scene().set_object(&object, record);
                }
                ends.insert(name, after.clone());
                (after, own[1])
            }
        };
        let node = edit.node(&target)?;
        let was = |s: &str| node.setting(s).and_then(Value::numbers::<3>);
        let neat = |x: f64| (x * 1e9).round() / 1e9; // 0.1 + 0.2 is 0.3
        let at = was(place).unwrap_or_default();
        if !turn {
            edit.set(&target, place, add(at, by).map(neat).into())?;
            continue;
        }
        edit.set(
            &target,
            turned,
            then(was(turned).unwrap_or_default(), by).map(neat).into(),
        )?;
        if let Some(about) = args.0.get("about").and_then(Value::numbers::<3>)
            && was(place).is_some()
        {
            let pivot = was("pivot").unwrap_or_default(); // a Transform turns about this, then moves
            let from = add(add(at, pivot), about.map(|x| -x));
            let to = matrix(by).map(|row| row[0] * from[0] + row[1] * from[1] + row[2] * from[2]);
            edit.set(&target, place, add(add(about, to), pivot.map(|x| -x)).map(neat).into())?;
        }
    }
    // what was picked stays picked, through its new end
    edit.pick(picked.iter().map(|n| ends.get(n).unwrap_or(n).clone()).collect());
    Ok(())
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

/// A rotation as it is in files: degrees about X, then Y, then Z of the world.
fn matrix(turned: [f64; 3]) -> [[f64; 3]; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = turned.map(|d| d.to_radians().sin_cos());
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

/// Two rotations, one after the other, as one.
fn then(first: [f64; 3], next: [f64; 3]) -> [f64; 3] {
    // Turning on about an axis that came last only adds up, and the numbers stay as they were typed.
    if (0..3).all(|i| next[i] == 0.0 || first[i + 1..].iter().all(|x| *x == 0.0))
        && next.iter().filter(|x| **x != 0.0).count() < 2
    {
        return add(first, next);
    }
    let (a, b) = (matrix(next), matrix(first));
    let m = |r: usize, c: usize| (0..3).map(|i| a[r][i] * b[i][c]).sum::<f64>();
    let y = (-m(2, 0)).clamp(-1.0, 1.0).asin();
    let (x, z) = if y.cos().abs() > 1e-6 {
        (m(2, 1).atan2(m(2, 2)), m(1, 0).atan2(m(0, 0)))
    } else {
        ((-m(1, 2)).atan2(m(1, 1)), 0.0) // X and Z turn about the same axis here
    };
    [x, y, z].map(f64::to_degrees)
}

fn combine(edit: &mut Edit, mode: &str) -> Result<()> {
    let mut picked = edit.state.picked.to_vec();
    let main = picked.pop().ok_or_else(|| anyhow!("Nothing is picked"))?;
    let [x, y] = edit.node(&main)?.at();
    let object = edit.state.scene.object_of(&main).cloned();
    let both = edit.add("field_boolean", [x + 220.0, y])?;
    edit.set(&both, "mode", mode.into())?;
    edit.connect(&main, "field", &both, "a")?;
    for other in picked {
        edit.connect(&other, "field", &both, "b")?;
        if let Some(object) = edit.state.scene.object_of(&other).cloned() {
            edit.scene().remove_object(&object);
        }
    }
    let name = object.unwrap_or_else(|| both.clone());
    let mut record = edit.object(&name);
    record.set("node", Value::Text(both));
    edit.scene().set_object(&name, record);
    Ok(())
}

/// Turns the eye of objects for the view or for renders on, off or around.
fn seen(edit: &mut Edit, args: &Args, eye: &str, to: Option<bool>) -> Result<()> {
    for name in args.nodes(&edit.state)? {
        let object = match edit.state.scene.objects().get(&name) {
            Some(_) => name,
            None => edit
                .state
                .scene
                .object_of(&name)
                .cloned()
                .ok_or_else(|| anyhow!("{name} is not an object of its own"))?,
        };
        let mut record = edit.object(&object);
        let on = record.get(eye) != Some(&Value::Bool(false));
        match to.unwrap_or(!on) {
            true => drop(record.take(eye)), // the file only says what is hidden
            false => record.set(eye, false.into()),
        }
        edit.scene().set_object(&object, record);
    }
    Ok(())
}

fn show_all(edit: &mut Edit, _: &Args) -> Result<()> {
    let hidden = |(name, o): (&Name, &std::sync::Arc<Map>)| {
        (o.get("view") == Some(&Value::Bool(false))).then(|| (name.clone(), Map::clone(o)))
    };
    let hidden: Vec<_> = edit.state.scene.objects().iter().filter_map(hidden).collect();
    for (name, mut record) in hidden {
        record.take("view");
        edit.scene().set_object(&name, record);
    }
    Ok(())
}

fn rename(edit: &mut Edit, args: &Args) -> Result<()> {
    let label = args.text("label").trim().to_owned();
    if label.is_empty() || label.chars().count() > 64 || label.chars().any(char::is_control) {
        bail!("A name has 1 to 64 letters");
    }
    let name = args.nodes(&edit.state)?.pop().unwrap_or_default();
    if edit.state.scene.nodes().get(&name).is_none() {
        bail!("There is no {name}");
    }
    let object = edit
        .state
        .scene
        .object_of(&name)
        .cloned()
        .ok_or_else(|| anyhow!("{name} is not an object of its own"))?;
    let mut record = edit.object(&object);
    if *label == *object {
        record.take("label");
    } else {
        record.set("label", label.as_str().into());
    }
    edit.scene().set_object(&object, record);
    Ok(())
}

fn move_nodes(edit: &mut Edit, args: &Args) -> Result<()> {
    let by = args.three("by");
    for name in args.nodes(&edit.state)? {
        let mut node = edit.node(&name)?;
        let [x, y] = node.at();
        node.put_at([x + by[0], y + by[1]]);
        edit.scene().set_node(&name, node);
    }
    Ok(())
}
