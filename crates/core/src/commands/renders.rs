// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures into files, and what waits to be rendered.

use anyhow::{Context, Result, bail};
use orrastra_nodes::camera;
use orrastra_scene::{Kind, Map, Name, Object, Scene, Setting, Value, render_settings};

use super::{Args, Command, Run, Where, maybe, number, plain, switch, text};
use crate::edit::checked;
use crate::finals::{Act, VideoOf, Wish, to_value};
use crate::look::{Opens, Task};
use crate::python::Host;
use crate::{Desk, Eye, Stage, State};

/// Those that a script may give for one render only.
const FOR_ONE: [&str; 4] = ["output", "spp", "width", "height"];

pub(super) fn list() -> Vec<Command> {
    let outside = Run::Outside;
    let menu = |group| ("Render", group);
    let all = render_settings().iter().map(|(_, s)| maybe(s.clone())).collect();
    let anyway = || {
        switch(
            "anyway",
            "Render Anyway",
            "Also when files are missing that the scene uses",
        )
    };
    let picked = || {
        switch(
            "picked",
            "Only Picked",
            "Nothing but the picked objects is seen in the picture",
        )
    };
    // the window knows where a view looks from
    let eye = || Setting {
        default: Value::Null,
        ..text(
            "eye",
            "Eye",
            "Where it is seen from: 14 numbers. The place, the ways right, up and back, half the height at 1 m, and 1 without perspective",
        )
    };
    let camera = || {
        let help = "Its name. Left out: the one in use, with the scene's cuts";
        maybe(text("camera", "Camera", help))
    };
    let which = || {
        let help = "Its id, from renders(). Left out: the one it fits, and Pause and Go On take all";
        maybe(text("render", "Render", help))
    };
    let cameras = || {
        let help = "Their names with commas between. Left out: all that have Include in Render All Cameras on";
        maybe(text("cameras", "Cameras", help))
    };
    let for_one = || FOR_ONE.iter().map(|id| maybe(setting(id).clone()));
    let frames = || {
        let help = "10-20, 1-48x2 or 1, 5, 9. Left out: what the render settings say";
        maybe(text("frames", "Frames", help))
    };
    let act = |id, name, group, help, run| Command {
        inputs: vec![which()],
        ..plain(id, name, menu(group), help, outside(run))
    };
    vec![
        Command {
            words: "picture image f12 final save export output",
            keys: &["F12"],
            inputs: [frame(), camera(), anyway(), picked(), eye()]
                .into_iter()
                .chain(for_one())
                .collect(),
            ..plain(
                "render_still",
                "Render Image",
                menu(0),
                "Render the frame you are at into a file. You can go on working, or close Orrastra, meanwhile",
                outside(|d, s, a| render(d, s, "render_still", a)),
            )
        },
        Command {
            words: "movie film frames sequence final export output",
            keys: &["Ctrl+F12"],
            inputs: [frames(), camera(), anyway(), picked(), eye()]
                .into_iter()
                .chain(for_one())
                .collect(),
            ..plain(
                "render_animation",
                "Render Animation",
                menu(0),
                "Render all frames, each into a file. You can go on working, or close Orrastra, meanwhile",
                outside(|d, s, a| render(d, s, "render_animation", a)),
            )
        },
        Command {
            words: "takes angles all cameras coverage",
            inputs: [frames(), cameras(), anyway(), picked()]
                .into_iter()
                .chain(for_one())
                .collect(),
            ..plain(
                "render_takes",
                "Render All Cameras",
                menu(0),
                "Render all frames once through each camera, into files with the camera's name",
                outside(|d, s, a| render(d, s, "render_takes", a)),
            )
        },
        Command {
            words: "viewport opengl playblast picture image screenshot without camera",
            inputs: [eye(), frame(), anyway(), picked()]
                .into_iter()
                .chain(for_one())
                .collect(),
            ..plain(
                "render_view",
                "Render View",
                menu(0),
                "Render the frame you are at as this view sees it, without a camera",
                outside(|d, s, a| render(d, s, "render_view", a)),
            )
        },
        Command {
            menu: None,
            inputs: [frames(), camera(), eye()]
                .into_iter()
                .chain(for_one())
                .chain([anyway(), picked()])
                .collect(),
            ..plain(
                "render_final",
                "Render to Files",
                menu(0),
                "Renders these frames into files. A script goes on at once; renders(wait=True) waits for the files",
                outside(|d, s, a| render(d, s, "render_final", a)),
            )
        },
        Command {
            words: "movie film encode ffmpeg mp4 mov prores dnxhr h264 sequence export",
            inputs: vec![
                maybe(text(
                    "pictures",
                    "Pictures",
                    "Where they are: shots/shot_####.exr, or the name of one of them. Left out: what Render File says",
                )),
                maybe(text(
                    "render",
                    "Render",
                    "In place of that the id of a render in the list, whose pictures are meant",
                )),
                maybe(setting("video_file").clone()),
                maybe(setting("video_codec").clone()),
                maybe(setting("video_sound").clone()),
                switch(
                    "anyway",
                    "Make It Anyway",
                    "Also when frames are missing: the picture before stays until the next one",
                ),
            ],
            ..plain(
                "make_video",
                "Make Video...",
                menu(0),
                "Make a video of pictures that are rendered already, without rendering again. The pictures stay. The other settings are in the scene's \
                 settings, under Render Video",
                outside(|d, s, a| render(d, s, "make_video", a)),
            )
        },
        Command {
            words: "wait hold break",
            ..act(
                "pause_render",
                "Pause",
                1,
                "Let the graphics card rest. What is there stays, also when the PC is off",
                |d, _, a| one(d, a, Act::Pause, |s| matches!(s, Stage::Renders | Stage::Waits)),
            )
        },
        Command {
            words: "resume continue again retry failed broken off crash",
            ..act(
                "resume_render",
                "Go On",
                1,
                "Go on with a render that is paused, stopped, broken off or has frames that failed. Finished frames stay",
                |d, _, a| {
                    one(d, a, Act::GoOn, |s| {
                        !matches!(s, Stage::Renders | Stage::Waits | Stage::Done)
                    })
                },
            )
        },
        Command {
            words: "cancel abort end",
            ..act(
                "stop_render",
                "Stop",
                1,
                "Stop it. Finished frames stay in their files, and Go On goes on after them",
                |d, _, a| one(d, a, Act::Stop, |s| !s.is_over()),
            )
        },
        Command {
            words: "queue list progress renders jobs",
            ..plain(
                "show_renders",
                "Renders",
                menu(2),
                "Everything that is rendered into files: how far it is, what waits, and what went wrong",
                Run::Window(|l, _| l.opens = Some(Opens::Renders)),
            )
        },
        Command {
            words: "queue order earlier up first",
            ..act(
                "render_sooner",
                "Render Sooner",
                2,
                "Before the one that it comes after now",
                |d, _, a| one(d, a, Act::Sooner, |s| s == Stage::Waits),
            )
        },
        Command {
            words: "queue delete clear list",
            ..act(
                "remove_render",
                "Remove from List",
                2,
                "Take a render out of the list that isn't at work. Its pictures stay",
                |d, _, a| one(d, a, Act::Remove, |s| s != Stage::Renders),
            )
        },
        Command {
            words: "output resolution samples format file size quality region",
            inputs: all,
            ..plain(
                "set_render_settings",
                "Render Settings...",
                menu(3),
                "How large and how clean pictures are, which frames, and into which files",
                Run::Change(|e, a| {
                    for (_, setting) in render_settings() {
                        let Some(value) = a.0.get(&setting.id).filter(|v| **v != Value::Null) else {
                            continue;
                        };
                        let value = checked(setting, value.clone())?;
                        if *e.state.scene.render_setting(&setting.id) != value {
                            e.scene().set_render(&setting.id, value);
                        }
                    }
                    Ok(())
                }),
            )
        },
        Command {
            at: Where::View,
            words: "border crop part box only",
            keys: &["Ctrl+B"],
            ..plain(
                "render_region",
                "Set Render Region",
                menu(3),
                "Draw a box in the camera's picture: renders make only what is in it",
                Run::Window(|l, _| l.task = Some(Task::RenderRegion)),
            )
        },
        Command {
            at: Where::View,
            words: "border crop part box whole",
            keys: &["Ctrl+Alt+B"],
            ..plain(
                "clear_render_region",
                "Clear Render Region",
                menu(3),
                "Renders make all of the picture again",
                Run::Change(|e, _| {
                    if *e.state.scene.render_setting("region") == true.into() {
                        e.scene().set_render("region", false.into());
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "hidden missing camera icon eye visible difference",
            ..plain(
                "compare_shown",
                "What Renders Don't Show",
                menu(3),
                "Lists the objects that are seen in the view but not in renders, and the other way round",
                outside(|d, s, _| {
                    d.note(&compared(&s.scene));
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_render_settings",
                "Render Settings",
                ("", 0),
                "All settings of renders with the values this scene has",
                Run::Answer(|s, _| {
                    let all = render_settings().iter();
                    let all = all.map(|(_, one)| (one.id.clone(), s.scene.render_setting(&one.id).clone()));
                    Ok(Value::Map(all.collect()))
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![switch(
                "wait",
                "Wait",
                "First wait until none is under way or waits its turn",
            )],
            ..plain(
                "renders",
                "Renders",
                ("", 0),
                "Every render in the list: its id, how far it is, where its files go, and what failed",
                Run::Data(renders),
            )
        },
    ]
}

fn setting(id: &str) -> &'static Setting {
    let one = render_settings().iter().find(|(_, s)| *s.id == *id);
    &one.expect("it is one of them").1
}

fn frame() -> Setting {
    let help = "Left out: the frame you are at";
    let one = maybe(number("at", "Frame", help, 0.0));
    let Kind::Number(range) = one.kind else { return one };
    Setting {
        kind: Kind::Number(orrastra_scene::Range {
            whole: true,
            decimals: 0,
            ..range
        }),
        ..one
    }
}

fn wish(args: &Args, still: bool) -> Result<Wish> {
    let mut settings = Map::default();
    for id in FOR_ONE {
        if let Some(value) = args.0.get(id).filter(|v| **v != Value::Null) {
            settings.set(id, checked(setting(id), value.clone())?);
        }
    }
    let eye = match args.0.get("eye").filter(|v| **v != Value::Null) {
        None => None,
        Some(eye) => Some(Eye::read(eye).context("An eye is 14 numbers")?),
    };
    let frames = match args.0.get("frames") {
        // a script may give a list of numbers, or one
        Some(Value::List(all)) => {
            let all: Option<Vec<String>> = all.iter().map(|v| Some(v.number()?.to_string())).collect();
            Some(all.context("Frames are numbers")?.join(","))
        }
        Some(Value::Text(text)) => Some(text.to_string()),
        other => other.and_then(Value::number).map(|n| n.to_string()),
    };
    Ok(Wish {
        still,
        frame: args.0.get("at").and_then(Value::number).or(args.frame()),
        frames,
        eye,
        camera: Some(args.text("camera")).filter(|c| !c.is_empty()).map(Into::into),
        take: None,
        settings,
        anyway: args.is("anyway"),
        picked: args.is("picked"),
        video_of: None,
    })
}

/// A video of pictures that are there.
fn video(desk: &Desk, args: &Args) -> Result<Wish> {
    let mut settings = Map::default();
    for id in ["video_file", "video_codec", "video_sound"] {
        if let Some(value) = args.0.get(id).filter(|v| **v != Value::Null) {
            settings.set(id, checked(setting(id), value.clone())?);
        }
    }
    let of = match args.text("render") {
        "" => VideoOf::Named(args.text("pictures").into()),
        id => {
            let all = desk.finals();
            let one = all.iter().find(|f| *f.of.id == *id);
            VideoOf::Files(
                one.context("This render is not in the list any more")?
                    .of
                    .output
                    .clone(),
            )
        }
    };
    Ok(Wish {
        settings,
        anyway: args.is("anyway"),
        video_of: Some(of),
        ..Wish::default()
    })
}

/// The same frames through each camera that is meant.
fn takes(state: &State, args: &Args) -> Result<Vec<Wish>> {
    let known = camera::cameras(&state.scene);
    let named: Vec<&str> = match args.0.get("cameras") {
        Some(Value::List(all)) => all.iter().filter_map(Value::text).collect(),
        Some(Value::Text(all)) => all.split(',').map(str::trim).filter(|n| !n.is_empty()).collect(),
        _ => vec![],
    };
    let ids: Vec<Name> = if named.is_empty() {
        let takes = known.iter().filter(|c| c.node.setting("take") != Some(&false.into()));
        takes.map(|c| c.id.clone()).collect()
    } else {
        let find = |name: &&str| super::cameras::find(state, name, 0.0);
        named.iter().map(find).collect::<Result<_>>()?
    };
    if known.is_empty() {
        bail!("There is no camera yet. Take Add > Camera");
    }
    if ids.is_empty() {
        bail!("No camera has Include in Render All Cameras on");
    }
    let common = wish(args, false)?;
    let mut names: Vec<String> = vec![];
    let wishes = ids.into_iter().map(|id| {
        let name = known.iter().find(|c| *c.id == id).map_or(&id, |c| c.name);
        let tries = std::iter::once(name.to_string()).chain((2..).map(|i| format!("{name} {i}")));
        let own = tries
            .into_iter()
            .find(|n| !names.contains(n))
            .expect("some number is free");
        names.push(own.clone());
        Wish {
            camera: Some(id),
            take: Some(own.as_str().into()),
            ..common.clone()
        }
    });
    Ok(wishes.collect())
}

/// Does it to the render that is named, or to the first one that is so.
fn one(desk: &Desk, args: &Args, act: Act, fits: fn(Stage) -> bool) -> Result<()> {
    let all = desk.finals();
    let named = args.text("render");
    if named.is_empty() {
        // nothing is to go on after a pause but what was paused, and then all of it
        let many = |s: Stage| match act {
            Act::Pause => fits(s),
            Act::GoOn => matches!(s, Stage::Paused | Stage::BrokenOff),
            _ => false,
        };
        let many: Vec<_> = all.iter().filter(|f| many(f.now.stage)).collect();
        if !many.is_empty() {
            many.iter().for_each(|f| desk.do_with_final(&f.of.id, act));
            return Ok(());
        }
    }
    let mut fit = all.iter().filter(|f| fits(f.now.stage));
    // the one at work comes before those that wait, and of those that are over the newest is meant
    let found = match act {
        _ if !named.is_empty() => {
            let one = all
                .iter()
                .find(|f| *f.of.id == *named)
                .context("This render is not in the list any more")?;
            fits(one.now.stage).then_some(one)
        }
        Act::GoOn => fit.next_back(),
        _ => fit.next(),
    };
    let Some(found) = found else {
        bail!(
            "{}",
            match act {
                Act::Pause | Act::Stop => "Nothing is being rendered",
                Act::GoOn => "No render is paused or broken off",
                Act::Sooner => "Only a render that waits can come sooner",
                Act::Remove => "It is rendering. Stop it first",
            }
        );
    };
    desk.do_with_final(&found.of.id, act);
    Ok(())
}

/// Which objects only the view shows, and which only renders do.
fn compared(scene: &Scene) -> String {
    let [view, render] = ["view", "render"].map(|sight| scene.all_shown(sight));
    let list = |only: &dyn Fn(&Object) -> bool, text: &str| {
        let all: Vec<&Name> = scene
            .objects()
            .iter()
            .filter(|(_, o)| only(o))
            .map(|(id, o)| o.label().unwrap_or(id))
            .collect();
        let some: Vec<&str> = all.iter().take(20).map(|n| &***n).collect();
        let more = if all.len() > some.len() {
            format!(" and {} more", all.len() - some.len())
        } else {
            String::new()
        };
        (!all.is_empty()).then(|| format!("{text}: {}{more}", some.join(", ")))
    };
    let said = [
        list(&|o| view(o) && !render(o), "Seen in the view, not in renders"),
        list(&|o| !view(o) && render(o), "Seen in renders, not in the view"),
    ];
    let said: Vec<String> = said.into_iter().flatten().collect();
    if said.is_empty() {
        "Renders show the same objects as the view".into()
    } else {
        said.join(". ")
    }
}

/// What these commands want rendered. None when it is another command.
pub(crate) fn wishes(desk: &Desk, state: &State, id: &str, args: &Args) -> Result<Option<Vec<Wish>>> {
    Ok(Some(match id {
        "render_still" | "render_view" => vec![wish(args, true)?],
        "render_animation" | "render_final" => vec![wish(args, false)?],
        "render_takes" => takes(state, args)?,
        "make_video" => vec![video(desk, args)?],
        _ => return Ok(None),
    }))
}

fn render(desk: &Desk, state: &State, id: &str, args: &Args) -> Result<()> {
    desk.render(state, wishes(desk, state, id, args)?.unwrap_or_default());
    Ok(())
}

fn renders(desk: &Desk, _: &Scene, args: &Args, host: &Host) -> Result<Value> {
    if args.is("wait") {
        while !desk.finals_rest() {
            if host.stopped() {
                bail!("Stopped while it was rendering");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let all: Vec<Value> = desk.finals().iter().map(to_value).collect();
    Ok(Value::List(all.into()))
}
