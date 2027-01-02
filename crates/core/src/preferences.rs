// SPDX-License-Identifier: GPL-3.0-or-later
//! What belongs to the person on this PC and not to a scene: how Orrastra behaves, their keys, their favorites. Whoever has
//! something to choose adds an entry to [`preferences`]; the page that shows them, search and the file need no more.
//!
//! The file holds only what the person changed. What this Orrastra doesn't know in it, because a newer one wrote it, stays.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_scene::{Kind, Map, Name, Range, Setting, Value, write_whole};

use crate::commands::{Command, Where, command, commands, own_commands};
use crate::memory::usual_memory;
use crate::{Colors, Folders};

/// Counts the changes that make an older file say something else.
const FORMAT: i64 = 1;
const BIGGEST: u64 = 16 << 20; // bytes; more is no file of ours
const RECENT: usize = 12; // commands that search shows first

/// One thing to choose.
pub struct Preference {
    pub setting: Setting,
    /// The section of the page it stands in.
    pub part: &'static str,
    /// Other words people look for.
    pub words: &'static str,
}

pub fn preferences() -> &'static [Preference] {
    &ALL
}

/// By section, in the order of the page.
static ALL: LazyLock<Vec<Preference>> = LazyLock::new(|| {
    let switch = |id: &str, name: &str, help: &str, on: bool| Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: "".into(),
        kind: Kind::Switch,
        default: on.into(),
    };
    let count = |id: &str, name: &str, help: &str, usual: i64, max: f64| Setting {
        kind: Kind::Number(Range {
            min: 0.0,
            max,
            usual: None,
            step: 1.0,
            decimals: 0,
            whole: true,
        }),
        default: Value::Int(usual),
        ..switch(id, name, help, true)
    };
    vec![
        Preference {
            part: "Interface",
            words: "theme dark light bright high contrast windows system look accessibility",
            setting: Setting {
                kind: Kind::Choice(Colors::ALL.iter().map(|c| c.1.into()).collect()),
                default: Colors::default().name().into(),
                ..switch(
                    "colors",
                    "Colors",
                    "The colors of all windows. The 3D view keeps its own",
                    true,
                )
            },
        },
        Preference {
            part: "Interface",
            words: "ui scale text bigger smaller zoom resolution",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 0.75,
                    max: 2.0,
                    usual: None,
                    step: 0.05,
                    decimals: 2,
                    whole: false,
                }),
                default: 1.0.into(),
                ..switch(
                    "interface_size",
                    "Interface Size",
                    "How large everything is, on top of what Windows has set for the screen",
                    true,
                )
            },
        },
        Preference {
            part: "Interface",
            words: "animation glide smooth accessibility",
            setting: switch(
                "reduce_motion",
                "Reduce Motion",
                "The view jumps where it would glide. Always so when Windows' own animations are off",
                false,
            ),
        },
        Preference {
            part: "Interface",
            words: "image editor display type f12 slots picture",
            setting: Setting {
                kind: Kind::Choice(["Window", "Panel", "Nothing"].map(Into::into).into()),
                default: "Window".into(),
                ..switch(
                    "render_opens",
                    "A Render Opens",
                    "Where its picture is shown while it comes. F11 shows and hides it at any time",
                    true,
                )
            },
        },
        Preference {
            part: "Interface",
            words: "help hover hints popup",
            setting: switch(
                "tooltips",
                "Tooltips",
                "Say what a thing is when the mouse rests on it. Why something can't be used is always said",
                true,
            ),
        },
        Preference {
            part: "Interface",
            words: "help status bar buttons keys",
            setting: switch(
                "mouse_hints",
                "Mouse Hints",
                "Show in the bar at the bottom what the mouse buttons do where the mouse is",
                true,
            ),
        },
        Preference {
            part: "Interface",
            words: "count objects memory status bar",
            setting: switch(
                "statistics",
                "Scene Statistics",
                "Show in the bar at the bottom how much is in the scene",
                true,
            ),
        },
        Preference {
            part: "Editing",
            words: "history back steps limit",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 10.0,
                    max: 100_000.0,
                    usual: None,
                    step: 10.0,
                    decimals: 0,
                    whole: true,
                }),
                default: Value::Int(1000),
                ..switch(
                    "undo_steps",
                    "Undo Steps",
                    "How many changes can be undone. The oldest go first",
                    true,
                )
            },
        },
        Preference {
            part: "Editing",
            words: "history back limit ram",
            setting: Setting {
                unit: "GB".into(),
                kind: Kind::Number(Range {
                    min: 0.1,
                    max: 1024.0,
                    usual: None,
                    step: 0.5,
                    decimals: 1,
                    whole: false,
                }),
                default: 1.0.into(),
                ..switch(
                    "undo_memory",
                    "Undo Memory",
                    "How much memory the changes that can be undone may take. The last one can always be undone",
                    true,
                )
            },
        },
        Preference {
            part: "Editing",
            words: "copy linked instance shift+d data",
            setting: switch(
                "duplicate_shares",
                "Duplicate Shares the Shape",
                "A copy made with Duplicate shows the same shape, so a change to one shows in all, as with Duplicate Linked",
                false,
            ),
        },
        Preference {
            part: "Editing",
            words: "cutter boxcutter quick execute depth release",
            setting: switch(
                "cut_at_once",
                "Cut on Letting Go",
                "A cut is done when its outline is, as deep as the last one. Off: the depth goes with the mouse until a click",
                false,
            ),
        },
        Preference {
            part: "Editing",
            words: "cutter boxcutter hotkeys shortcuts keymap preset",
            setting: Setting {
                kind: Kind::Choice(vec!["Orrastra".into(), "BoxCutter".into()]),
                default: "Orrastra".into(),
                ..switch(
                    "cut_keys",
                    "Keys While Cutting",
                    "Which keys do what while a cut is drawn. BoxCutter: X slices, J joins, A makes, Y extracts, B is for the corners, \
                     Q for the far edge, and Space cuts all the way through. The bar below says them",
                    true,
                )
            },
        },
        Preference {
            part: "Files",
            words: "backup older versions kept save",
            setting: count(
                "save_versions",
                "Save Versions",
                "How many of the files before a save are kept beside the scene, for File, Older Versions",
                1,
                100.0,
            ),
        },
        Preference {
            part: "Files",
            words: "history list open",
            setting: count(
                "recent_files",
                "Recent Files",
                "How many files Open Recent remembers",
                20,
                1000.0,
            ),
        },
        Preference {
            part: "Files",
            words: "network share nas trust textures missing",
            setting: Setting {
                kind: Kind::Text,
                default: "".into(),
                ..switch(
                    "servers",
                    "Trusted Servers",
                    "Names of servers, with commas between, where Orrastra looks for the files of a scene by itself. Looking \
                     signs in there, and a scene from someone else can name any server",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "keymap preset orbit pan middle button alt",
            setting: Setting {
                kind: Kind::Choice(vec![
                    "Blender".into(),
                    "Maya".into(),
                    "3ds Max".into(),
                    "Houdini".into(),
                ]),
                default: "Blender".into(),
                ..switch(
                    "navigation_ways",
                    "Mouse As In",
                    "Which buttons turn, slide and zoom a view, as people know it from another program",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "cursor wheel",
            setting: switch(
                "zoom_to_mouse",
                "Zoom to Mouse",
                "Zoom to what is under the mouse, not to the middle",
                true,
            ),
        },
        Preference {
            part: "Navigation",
            words: "orbit selection pivot",
            setting: switch(
                "turn_about_picked",
                "Turn About Selected",
                "Turn about what is picked, not about what is under the mouse",
                false,
            ),
        },
        Preference {
            part: "Navigation",
            words: "trackball free turntable orbit",
            setting: switch(
                "turn_as_ball",
                "Turn Without Horizon",
                "The view rolls like a ball under the mouse",
                false,
            ),
        },
        Preference {
            part: "Navigation",
            words: "orbit sensitivity",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 0.1,
                    max: 10.0,
                    usual: None,
                    step: 0.1,
                    decimals: 2,
                    whole: false,
                }),
                default: 1.0.into(),
                ..switch(
                    "turn_speed",
                    "Turning Speed",
                    "How far a view turns when it is dragged",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "orbit rotation angle numpad",
            setting: Setting {
                unit: "°".into(),
                kind: Kind::Number(Range {
                    min: 1.0,
                    max: 90.0,
                    usual: None,
                    step: 1.0,
                    decimals: 1,
                    whole: false,
                }),
                default: 15.0.into(),
                ..switch(
                    "turn_step",
                    "Turning Step",
                    "How far the keys that turn or roll a view go each time",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "auto perspective orthographic",
            setting: switch(
                "flat_from_sides",
                "Flat from the Sides",
                "Looking straight from a side takes the perspective away, and turning on brings it back",
                true,
            ),
        },
        Preference {
            part: "Navigation",
            words: "axis dolly vertical horizontal",
            setting: Setting {
                kind: Kind::Choice(vec!["Up and Down".into(), "To the Side".into()]),
                default: "Up and Down".into(),
                ..switch("zoom_drag", "Zoom Drag", "Which way to drag to zoom", true)
            },
        },
        Preference {
            part: "Navigation",
            words: "invert dolly",
            setting: switch(
                "zoom_reversed",
                "Zoom Drag Reversed",
                "Dragging the other way goes nearer. The wheel stays as it is",
                false,
            ),
        },
        Preference {
            part: "Navigation",
            words: "smooth animate transition",
            setting: switch(
                "glides",
                "Gliding Views",
                "A view glides to a new place in a fifth of a second",
                true,
            ),
        },
        Preference {
            part: "Navigation",
            words: "click distance tablet",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 1.0,
                    max: 50.0,
                    usual: None,
                    step: 1.0,
                    decimals: 0,
                    whole: true,
                }),
                default: Value::Int(3),
                ..switch(
                    "drag_threshold",
                    "Drag Threshold",
                    "How far the mouse goes with a button down before a click is a drag. More helps an unsteady hand or a pen",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "gizmo navigate axis",
            setting: switch(
                "navigation_ball",
                "Ball and Buttons in the View",
                "Show the ball with the axes, and the buttons under it",
                true,
            ),
        },
        Preference {
            part: "Navigation",
            words: "emulate numpad laptop",
            setting: switch(
                "digits_are_pad",
                "Digits as Number Pad",
                "In the view, the digits above the letters look from the sides",
                false,
            ),
        },
        Preference {
            part: "Navigation",
            words: "touchpad trackpad laptop",
            setting: switch(
                "two_fingers_turn",
                "Two Fingers Turn",
                "Two fingers on a touchpad turn the view; with Shift they slide, with Ctrl or a pinch they zoom",
                false,
            ),
        },
        Preference {
            part: "Navigation",
            words: "load ui camera layout",
            setting: switch(
                "scene_views",
                "Open Scenes with Their Views",
                "A scene opens with the views and at the frame it was saved with. Otherwise the view shows all of it",
                true,
            ),
        },
        Preference {
            part: "Navigation",
            words: "spacemouse 3dconnexion ndof",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 0.1,
                    max: 10.0,
                    usual: None,
                    step: 0.1,
                    decimals: 2,
                    whole: false,
                }),
                default: 1.0.into(),
                ..switch("puck_speed", "3D Mouse Speed", "How fast a 3D mouse moves a view", true)
            },
        },
        Preference {
            part: "Navigation",
            words: "spacemouse 3dconnexion ndof",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 0.0,
                    max: 0.5,
                    usual: None,
                    step: 0.01,
                    decimals: 2,
                    whole: false,
                }),
                default: 0.04.into(),
                ..switch(
                    "puck_rests",
                    "3D Mouse Dead Zone",
                    "So much of its way the cap can be off the middle before the view moves",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "spacemouse 3dconnexion ndof invert axis",
            setting: Setting {
                kind: Kind::Switches,
                default: Value::List([false.into(), false.into(), false.into()].into()),
                ..switch(
                    "puck_slides_reversed",
                    "3D Mouse Slides Reversed",
                    "Turned round: X to the side, Y up and down, Z nearer and further",
                    true,
                )
            },
        },
        Preference {
            part: "Navigation",
            words: "spacemouse 3dconnexion ndof invert axis",
            setting: Setting {
                kind: Kind::Switches,
                default: Value::List([false.into(), false.into()].into()),
                ..switch(
                    "puck_turns_reversed",
                    "3D Mouse Turns Reversed",
                    "Turned round: X tipping it, Y turning it",
                    true,
                )
            },
        },
        Preference {
            part: "System",
            words: "ram cache results budget gigabytes",
            setting: Setting {
                unit: "GB".into(),
                kind: Kind::Number(Range {
                    min: 0.5,
                    max: 100_000.0,
                    usual: None,
                    step: 1.0,
                    decimals: 2,
                    whole: false,
                }),
                default: usual_memory().into(),
                ..switch(
                    "memory_limit",
                    "Memory Limit",
                    "How much memory results may take. What is more goes to the disk. Usually half of what the PC has",
                    true,
                )
            },
        },
        Preference {
            part: "System",
            words: "cache results drive space gigabytes",
            setting: Setting {
                unit: "GB".into(),
                kind: Kind::Number(Range {
                    min: 1.0,
                    max: 100_000.0,
                    usual: None,
                    step: 1.0,
                    decimals: 2,
                    whole: false,
                }),
                default: 100.0.into(),
                ..switch(
                    "disk_limit",
                    "Disk Limit",
                    "How much of the disk results may take. What was not used for longest goes first",
                    true,
                )
            },
        },
        Preference {
            part: "System",
            words: "gpu vram video budget detail gigabytes",
            setting: Setting {
                unit: "GB".into(),
                kind: Kind::Number(Range {
                    min: 0.0,
                    max: 1000.0,
                    usual: None,
                    step: 1.0,
                    decimals: 2,
                    whole: false,
                }),
                default: 0.0.into(),
                ..switch(
                    "card_limit",
                    "Graphics Card Limit",
                    "How much of the graphics card's memory shapes in the 3D view may take. With less, far things are plainer. 0 is what the card can spare",
                    true,
                )
            },
        },
        Preference {
            part: "System",
            words: "gpu video driver device nvidia amd intel",
            setting: Setting {
                kind: Kind::Text,
                default: "".into(),
                ..switch(
                    "graphics_card",
                    "Graphics Card",
                    "Which one draws, on a PC with several. Counts from the next start",
                    true,
                )
            },
        },
        Preference {
            part: "System",
            words: "crash resume disk drive write wear ssd final",
            setting: Setting {
                kind: Kind::Number(Range {
                    min: 1.0,
                    max: 60.0,
                    usual: None,
                    step: 1.0,
                    decimals: 0,
                    whole: true,
                }),
                default: Value::Int(5),
                unit: "min".into(),
                ..switch(
                    "render_saves",
                    "Save Renders Every",
                    "How far a picture is gets written down so often, to go on from after a crash. Large pictures less often, to spare the drive",
                    true,
                )
            },
        },
        Preference {
            part: "System",
            words: "speed slow record processor cpu gpu usage load file private",
            setting: switch(
                "performance_log",
                "Performance Log",
                "Write down each second how busy the PC and Orrastra are, to explain slow moments later. It has no names of files or objects and stays on this PC",
                true,
            ),
        },
    ]
});

fn preference(id: &str) -> Option<&'static Setting> {
    ALL.iter().map(|p| &p.setting).find(|s| *s.id == *id)
}

/// Where in the file something is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Settings,
    /// By command, all its keys. An empty text is a key that was taken away.
    Keys,
    Favorites,
    Recent,
    /// Colors the person saved, each as its three numbers.
    Swatches,
    /// By command, what its tool was set to last.
    Tools,
    /// By name, the shapes a person keeps to cut with.
    Cutters,
}

impl Kept {
    fn name(self) -> &'static str {
        match self {
            Kept::Settings => "settings",
            Kept::Keys => "keys",
            Kept::Favorites => "favorites",
            Kept::Recent => "recent",
            Kept::Swatches => "swatches",
            Kept::Tools => "tools",
            Kept::Cutters => "cutters",
        }
    }
}

/// One change. Only these reach the file, so two running copies of Orrastra don't undo each other's.
#[derive(Clone, Debug)]
pub enum PreferenceChange {
    /// Nothing for a value: as it comes with Orrastra.
    Set(Kept, Name, Option<Value>),
    /// All of it at once, from another file. Nothing: all as it comes with Orrastra.
    All(Map),
}

/// The preferences at one moment. They never change: the next ones replace them.
#[derive(Clone, Default)]
pub struct Preferences {
    /// As in the file.
    all: Map,
    keys: Arc<Keys>,
}

/// What each command answers to, for those where that is not what comes with Orrastra, and for those of add-ons.
#[derive(Default)]
struct Keys {
    own: HashMap<&'static str, Vec<Name>>,
}

/// What comes with Orrastra. The keys of add-ons are in [`Keys`].
static USUAL: LazyLock<HashMap<&'static str, Vec<Name>>> = LazyLock::new(|| {
    let keys = |c: &Command| c.keys.iter().map(|k| Name::from(*k)).collect();
    own_commands().iter().map(|c| (c.id, keys(c))).collect()
});

impl Preferences {
    /// What a file or another copy of it says. What is wrong in it is left out and told, one line each.
    fn of(all: Map) -> (Preferences, Vec<String>) {
        let mut wrong = vec![];
        if let Some(settings) = all.map(Kept::Settings.name()) {
            for (id, value) in settings.iter() {
                wrong.extend(preference(id).and_then(|s| s.refuses(value)));
            }
        }
        let keys = Keys::of(all.map(Kept::Keys.name()), &mut wrong);
        let keys = Arc::new(keys);
        (Preferences { all, keys }, wrong)
    }

    /// The value in use: the usual one also where the file has one that doesn't fit.
    pub fn get(&self, id: &str) -> Value {
        let setting = preference(id).expect("asked for by a name in the list");
        let own = self.all.map(Kept::Settings.name()).and_then(|s| s.get(id));
        let own = own.filter(|v| setting.refuses(v).is_none());
        own.unwrap_or(&setting.default).clone()
    }

    pub fn is(&self, id: &str) -> bool {
        self.get(id) == Value::Bool(true)
    }

    pub fn number(&self, id: &str) -> f64 {
        self.get(id).number().unwrap_or_default()
    }

    pub fn text(&self, id: &str) -> Name {
        self.get(id).text().unwrap_or_default().into()
    }

    /// The keys of a command. An empty one is a place where the person took one away.
    pub fn keys(&self, command: &Command) -> &[Name] {
        let keys = self.keys.own.get(command.id).or_else(|| USUAL.get(command.id));
        keys.map_or(&[], |k| k)
    }

    /// The key to show for a command, or nothing.
    pub fn key(&self, command: &Command) -> &str {
        self.keys(command).iter().find(|k| !k.is_empty()).map_or("", |k| k)
    }

    /// Whether the person gave this command keys of their own.
    pub fn has_own_keys(&self, command: &Command) -> bool {
        let own = self.all.map(Kept::Keys.name());
        own.is_some_and(|k| k.get(command.id).is_some())
    }

    /// Commands the person keeps at hand, in their order.
    pub fn favorites(&self) -> Vec<&'static Command> {
        self.listed(Kept::Favorites)
    }

    /// Commands found by search, the last first.
    pub fn recent(&self) -> Vec<&'static Command> {
        let mut all = self.listed(Kept::Recent);
        all.reverse();
        all
    }

    /// Colors the person saved, in their order, linear.
    pub fn swatches(&self) -> Vec<[f64; 3]> {
        let all = self.all.map(Kept::Swatches.name());
        let read = |(text, _): (&Name, &Value)| {
            let parts: Option<Vec<f64>> = text.split(' ').map(|x| x.parse().ok()).collect();
            let color: [f64; 3] = parts?.try_into().ok()?;
            color.iter().all(|x| x.is_finite() && *x >= 0.0).then_some(color)
        };
        all.into_iter().flat_map(Map::iter).filter_map(read).collect()
    }

    /// Saves a color, or no longer.
    pub fn keep_swatch(color: [f64; 3], on: bool) -> PreferenceChange {
        let name = color.map(|x| x.to_string()).join(" ");
        PreferenceChange::Set(Kept::Swatches, name.into(), on.then_some(true.into()))
    }

    fn listed(&self, kept: Kept) -> Vec<&'static Command> {
        let all = self.all.map(kept.name());
        all.into_iter()
            .flat_map(Map::iter)
            .filter_map(|(id, _)| command(id))
            .collect()
    }

    /// What has to change so that this place among the command's keys holds this one: `""` takes a key away. Refuses in words
    /// what can't be one, and gives the commands that have the key already: two can, in
    /// different places, when this one works in both.
    pub fn bind(
        &self,
        to: &Command,
        place: usize,
        key: &str,
    ) -> Result<Result<PreferenceChange, Vec<&'static Command>>> {
        if !key.is_empty() {
            can_be_key(to, key)?;
            let owners: Vec<_> = self.owners(key, to).collect();
            if !owners.is_empty() {
                return Ok(Err(owners));
            }
        }
        let mut keys = self.keys(to).to_vec();
        keys.retain(|k| **k != *key || k.is_empty());
        if keys.len() <= place {
            keys.resize(place + 1, "".into());
        }
        keys[place] = key.into();
        Ok(Ok(self.with_keys(to, keys)))
    }

    /// The same when others have the key: each gets what stood in this place before, where nothing else has that.
    pub fn swap(&self, to: &Command, place: usize, key: &str) -> Vec<PreferenceChange> {
        let mut mine = self.keys(to).to_vec();
        if mine.len() <= place {
            mine.resize(place + 1, "".into());
        }
        let old = std::mem::replace(&mut mine[place], key.into());
        let mut changes = vec![];
        for other in self.owners(key, to) {
            let gets = if self.gets_old(other, to, &old) { &*old } else { "" };
            let keys = self.keys(other).iter().map(|k| if **k == *key { gets } else { k });
            changes.push(self.with_keys(other, keys.map(Name::from).collect()));
        }
        changes.push(self.with_keys(to, mine));
        changes
    }

    /// Whether a command can have the key that another one gives up.
    pub fn gets_old(&self, command: &Command, from: &Command, old: &str) -> bool {
        !old.is_empty() && self.owners(old, command).all(|c| c.id == from.id)
    }

    fn with_keys(&self, of: &Command, mut keys: Vec<Name>) -> PreferenceChange {
        while keys.last().is_some_and(|k| k.is_empty()) {
            keys.pop();
        }
        let usual = USUAL.get(of.id).is_some_and(|u| *u == keys);
        let keys = (!usual).then(|| Value::List(keys.into_iter().map(Value::Text).collect()));
        PreferenceChange::Set(Kept::Keys, of.id.into(), keys)
    }

    /// The other commands that answer to this key where this one does.
    fn owners(&self, key: &str, but: &Command) -> impl Iterator<Item = &'static Command> {
        let there = |c: &&Command| c.id != but.id && meet(c.at, but.at);
        let has = |c: &&Command| self.keys(c).iter().any(|k| **k == *key);
        commands().iter().copied().filter(move |c| there(c) && has(c))
    }

    /// What a person can call the commands with this key.
    pub fn with_key<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'static Command> + 'a {
        let has = move |c: &&Command| self.keys(c).iter().any(|k| **k == *key);
        commands().iter().copied().filter(has)
    }

    pub fn is_changed(&self, id: &str) -> bool {
        let own = self.all.map(Kept::Settings.name());
        own.is_some_and(|s| s.get(id).is_some())
    }

    /// What the tool of this command was set to last.
    pub fn of_tool(&self, command: &str) -> Map {
        let all = self.section(Kept::Tools);
        all.and_then(|all| all.map(command)).cloned().unwrap_or_default()
    }

    pub(crate) fn section(&self, kept: Kept) -> Option<&Map> {
        self.all.map(kept.name())
    }

    /// The change that sets a preference, or takes the person's own value away where it is the usual one again.
    pub fn set(id: &str, value: Value) -> PreferenceChange {
        let usual = preference(id).is_some_and(|s| s.default == value);
        PreferenceChange::Set(Kept::Settings, id.into(), (!usual).then_some(value))
    }

    /// All that takes a section back, or everything in it for `Keys`.
    pub fn reset(&self, kept: Kept, part: Option<&str>) -> Vec<PreferenceChange> {
        let all = self.all.map(kept.name());
        let ours = |id: &Name| match part {
            Some(part) => ALL.iter().any(|p| p.part == part && *p.setting.id == **id),
            None => true,
        };
        let ids = all.into_iter().flat_map(Map::iter).map(|(id, _)| id);
        ids.filter(|id| ours(id))
            .map(|id| PreferenceChange::Set(kept, id.clone(), None))
            .collect()
    }

    /// These with some changes.
    pub(crate) fn with(&self, changes: &[PreferenceChange]) -> Preferences {
        let mut all = self.all.clone();
        changes.iter().for_each(|c| apply(&mut all, c));
        Preferences::of(all).0
    }

    /// As a file, to take to another PC.
    pub fn write(&self) -> String {
        written(&self.all)
    }
}

impl Keys {
    /// The person's keys come before those that come with Orrastra, so a new version never takes one over.
    fn of(own: Option<&Map>, wrong: &mut Vec<String>) -> Keys {
        let mut keys = Keys::default();
        let mut taken: HashMap<Name, Vec<&'static Command>> = HashMap::new();
        for (id, value) in own.into_iter().flat_map(Map::iter) {
            let Some(command) = command(id) else { continue }; // of a newer Orrastra, or an add-on
            let texts = value
                .list()
                .and_then(|all| all.iter().map(Value::text).collect::<Option<Vec<_>>>());
            let Some(texts) = texts else {
                let name = plain_name(command);
                wrong.push(format!("The keys of {name} can't be read, so it has its usual ones"));
                continue;
            };
            let mut mine = vec![];
            for key in texts {
                let other = taken
                    .get(key)
                    .and_then(|all| all.iter().find(|c| meet(c.at, command.at)));
                let why = match other {
                    _ if key.is_empty() => None,
                    Some(other) => Some(anyhow!(
                        "{key} is given to both {} and {}: {0} keeps it",
                        plain_name(other),
                        plain_name(command)
                    )),
                    None => can_be_key(command, key).err(),
                };
                if let Some(why) = why {
                    wrong.push(why.to_string());
                    mine.push("".into());
                    continue;
                }
                let key = Name::from(key);
                if !key.is_empty() {
                    taken.entry(key.clone()).or_default().push(command);
                }
                mine.push(key);
            }
            keys.own.insert(command.id, mine);
        }
        for command in commands() {
            if keys.own.contains_key(command.id) {
                continue;
            }
            let lost = |key: &str| {
                taken
                    .get(key)
                    .is_some_and(|all| all.iter().any(|c| meet(c.at, command.at)))
            };
            if command.keys.iter().any(|k| lost(k)) || !USUAL.contains_key(command.id) {
                let left = command.keys.iter().map(|k| if lost(k) { "" } else { k });
                keys.own.insert(command.id, left.map(Name::from).collect());
            }
        }
        keys
    }
}

/// Whether two commands can be asked for with the mouse in one place.
fn meet(a: Where, b: Where) -> bool {
    // in the render window its own keys go before those of everywhere
    let here = a == Where::Render || b == Where::Render;
    a == b || !here && (a == Where::Anywhere || b == Where::Anywhere)
}

/// The name of a command in a sentence.
pub fn plain_name(command: &Command) -> &'static str {
    command.name.trim_end_matches("...")
}

/// Why this can't be the key of a command. What a command comes with can always be its key.
fn can_be_key(of: &Command, key: &str) -> Result<()> {
    if of.keys.contains(&key) {
        return Ok(());
    }
    ensure!(key.len() <= 40, "That is no key");
    let mut bare = key;
    for held in ["Ctrl+", "Shift+", "Alt+"] {
        bare = bare.strip_prefix(held).unwrap_or(bare);
    }
    let whole = !bare.is_empty() && (bare.len() == 1 || !bare.contains('+') || bare == "Num +");
    ensure!(whole, "{key} is no key");
    match bare {
        "Escape" => bail!("Escape always stops or closes something, so it can't be the key of a tool"),
        "Tab" if key != "Ctrl+Tab" => bail!("Tab goes from field to field, so it can't be the key of a tool"),
        "Return" if key == bare => bail!("Return confirms, so it can't be the key of a tool"),
        "Control" | "Shift" | "Alt" | "AltGraph" | "Super" | "Meta" => bail!("Hold {bare} and press another key"),
        _ => Ok(()),
    }
}

fn apply(all: &mut Map, change: &PreferenceChange) {
    let (kept, id, value) = match change {
        PreferenceChange::All(new) => return *all = new.clone(),
        PreferenceChange::Set(kept, id, value) => (*kept, id, value),
    };
    let mut part = all.map(kept.name()).cloned().unwrap_or_default();
    if kept == Kept::Recent {
        part.take(id); // the last one stands last
    }
    match value {
        Some(value) => part.set(id, value.clone()),
        None => drop(part.take(id)),
    }
    while kept == Kept::Recent && part.len() > RECENT {
        let first = part.iter().next().map(|(id, _)| id.clone());
        part.take(&first.expect("there is more than one"));
    }
    if part.is_empty() {
        all.take(kept.name());
    } else {
        all.set(kept.name(), Value::Map(part));
    }
}

fn written(all: &Map) -> String {
    let mut whole = all.clone();
    if whole
        .get("format")
        .and_then(Value::number)
        .is_none_or(|f| f < FORMAT as f64)
    {
        whole.set("format", FORMAT.into());
    }
    Value::Map(whole).write() + "\n"
}

/// What a file holds, if it is one of ours.
fn read(text: &str) -> Result<Map> {
    match Value::read(text)? {
        Value::Map(all) if all.is_empty() || all.get("format").and_then(Value::number).is_some() => Ok(all),
        _ => bail!("These are no preferences of Orrastra"),
    }
}

/// Preferences someone else wrote down, or this person on another PC. With what in them can't be used here. Which servers are
/// trusted stays as it is in `own`: nobody else can say that.
pub fn import(path: &Path, own: &Preferences) -> Result<(PreferenceChange, Vec<String>)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let all = there(path).and_then(|text| read(&text.ok_or_else(|| anyhow!("it is not there"))?));
    let mut all = all.with_context(|| format!("{name} can't be used"))?;
    let servers = Preferences::set("servers", own.get("servers"));
    apply(&mut all, &servers);
    let (_, wrong) = Preferences::of(all.clone());
    Ok((PreferenceChange::All(all), wrong))
}

/// The text of a file; nothing when there is none.
fn there(path: &Path) -> Result<Option<String>> {
    match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(is) => ensure!(is.is_file() && is.len() <= BIGGEST, "it is no text file of ours"),
    }
    Ok(Some(String::from_utf8(fs::read(path)?)?))
}

/// Where the preferences are on disk.
#[derive(Clone, Debug)]
pub(crate) struct Drawer {
    path: PathBuf,
}

impl Drawer {
    pub(crate) fn of(folders: &Folders) -> Drawer {
        Drawer {
            path: folders.person.join("preferences.json"),
        }
    }

    /// Reads them, whatever state they are in: what can't be used is as it comes with Orrastra, and told, one line each. A file
    /// that can't be read at all is put aside and kept. Reads one small file, before there is a window.
    pub(crate) fn open(&self) -> (Preferences, Vec<String>) {
        let text = match there(&self.path) {
            Ok(None) => return Default::default(),
            Ok(Some(text)) => text,
            Err(e) if self.is_damaged(&e) => return self.put_aside(),
            Err(e) => {
                let said = format!("Your preferences can't be read now, so all is as it comes with Orrastra: {e:#}");
                return (Preferences::default(), vec![said]);
            }
        };
        match read(&text) {
            Ok(all) => {
                let (preferences, wrong) = Preferences::of(all);
                let wrong = wrong
                    .into_iter()
                    .map(|w| format!("In your preferences: {w}. The usual is used"));
                (preferences, wrong.collect())
            }
            Err(_) => self.put_aside(),
        }
    }

    /// Whether the file itself is wrong, and not only the way to it.
    fn is_damaged(&self, e: &anyhow::Error) -> bool {
        !e.is::<std::io::Error>()
    }

    fn put_aside(&self) -> (Preferences, Vec<String>) {
        let names = (1..).map(|i| match i {
            1 => "preferences-damaged.json".to_owned(),
            _ => format!("preferences-damaged-{i}.json"),
        });
        let mut free = names.map(|n| self.path.with_file_name(n)).filter(|p| !p.exists());
        let aside = free.next().expect("one is free");
        let said = match fs::rename(&self.path, &aside) {
            Ok(()) => format!(
                "Your preferences were damaged, so all is as it comes with Orrastra. The damaged file is kept: {}",
                aside.display()
            ),
            Err(e) => format!("Your preferences are damaged, and can't be put aside: {e}"),
        };
        (Preferences::default(), vec![said])
    }

    /// Puts changes into the file as it is now, which another Orrastra may have written since. `now` is taken when there is no
    /// usable file any more.
    pub(crate) fn save(&self, changes: &[PreferenceChange], now: &Preferences) -> Result<()> {
        let folder = self.path.parent().context("it lies in no folder")?;
        fs::create_dir_all(folder)?;
        let lock = File::create(self.path.with_extension("lock"))?;
        lock.lock()?; // let go when it is dropped, also by a crash
        if changes.iter().any(|c| matches!(c, PreferenceChange::All(_))) {
            self.keep_copy()?;
        }
        let there = there(&self.path);
        let all = match there.map(|text| text.map(|t| read(&t))) {
            Ok(Some(Ok(mut all))) => {
                changes.iter().for_each(|c| apply(&mut all, c));
                all
            }
            Ok(None) => now.all.clone(),
            Ok(Some(Err(_))) => {
                self.put_aside();
                now.all.clone()
            }
            Err(e) if self.is_damaged(&e) => {
                self.put_aside();
                now.all.clone()
            }
            Err(e) => return Err(e),
        };
        write_whole(&self.path, &mut written(&all).as_bytes())
    }

    /// Keeps a copy of the file beside it, before all of it is replaced.
    fn keep_copy(&self) -> Result<()> {
        match fs::copy(&self.path, self.path.with_file_name("preferences-before.json")) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
