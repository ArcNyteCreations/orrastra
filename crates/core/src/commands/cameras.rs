// SPDX-License-Identifier: GPL-3.0-or-later
//! Cameras: adding them, looking through one, where they stand, what they are sharp on, how they move, and cuts. A camera is a
//! chain of ordinary nodes with an object that shows where it is, so all of this can be done in the panels too.

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_nodes::camera::{self, Around, CAMERA, Lens, READY_SHOTS, ReadyShot};
use orrastra_nodes::{Data, Time, Want, places};
use orrastra_scene::{Kind, Map, Name, Object, Range, Scene, Setting, V3, Value};

use super::lights::is_card;
use super::nodes::STEP;
use super::places::{degrees, set_origin};
use super::{Args, Command, Run, find_object, maybe, new, number, one_of, plain, switch, text, three};
use crate::python::{Host, worked_out};
use crate::view_settings::{self, VIEWING};
use crate::{Desk, Edit, State};

const EYE: &str = "eye";
/// Not "target": that is a node.
const AIM: &str = "aim";

fn menu(group: u8) -> (&'static str, u8) {
    ("Camera", group)
}

fn which() -> Setting {
    text(
        "camera",
        "Camera",
        "Its name; the picked one when left out, else the one in use",
    )
}

fn between(id: &str, name: &str, help: &str, min: f64, max: f64) -> Setting {
    maybe(Setting {
        kind: Kind::Number(Range {
            min,
            max,
            usual: None,
            step: 1.0,
            decimals: 2,
            whole: false,
        }),
        ..number(id, name, help, 0.0)
    })
}

/// Where it stands, where it looks, and how much it sees.
fn aims() -> Vec<Setting> {
    vec![
        maybe(three(EYE, "Location", "m", 10.0)),
        maybe(three(AIM, "Target", "m", 10.0)),
        Setting {
            unit: "°".into(),
            ..between(
                "fov",
                "Field of View",
                "From the bottom of the picture to its top",
                1.0,
                170.0,
            )
        },
    ]
}

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let shots: Vec<&str> = READY_SHOTS.iter().map(|shot| shot.id).collect();
    let used = Setting {
        default: true.into(),
        ..switch(
            "use",
            "Use It",
            "Renders go by it from now on. View > Look Through Object shows what it sees",
        )
    };
    vec![
        Command {
            icon: Some("view_camera"),
            words: "film shot new create lens portrait drone dolly",
            long: true, // looks for what there is to film
            inputs: [
                vec![
                    text("name", "Name", "Camera, Camera 2 and so on when left out"),
                    one_of("shot", "Shot", "A ready shot to begin with", &shots),
                    maybe(Setting {
                        kind: Kind::Object,
                        ..text("object", "Of", "What it films; all there is when left out")
                    }),
                ],
                aims(),
                vec![
                    maybe(text(
                        "around",
                        "Around",
                        "The box of what it films, its lowest and its highest corner: six numbers. Left out: as the settings of the nodes \
                         tell it, which for a shape that is sculpted, bent or repeated they don't",
                    )),
                    used,
                    new(),
                ],
            ]
            .concat(),
            ..plain(
                "create_camera",
                "Camera...",
                ("Add", 1),
                "Add a camera that shows an object or all there is, as one of the ready shots",
                change(create),
            )
        },
        Command {
            words: "active look through switch",
            long: true,
            inputs: vec![text("camera", "Camera", "Its name. Empty: the view itself, no camera")],
            ..plain(
                "use_camera",
                "Use Camera...",
                menu(0),
                "Renders and the view through the camera go by this one, up to the first cut",
                change(|e, a| {
                    let id = match a.text("camera") {
                        "" => "".into(),
                        _ => meant_camera(e, a)?,
                    };
                    put_render(e, "active_camera", Value::Text(id));
                    Ok(())
                }),
            )
        },
        Command {
            words: "place move point look at fov lens lean roll",
            long: true,
            inputs: [
                vec![which()],
                aims(),
                vec![
                    Setting {
                        unit: "°".into(),
                        ..between("roll", "Roll", "Leans the horizon", -1e6, 1e6)
                    },
                    new(),
                ],
            ]
            .concat(),
            ..plain(
                "aim_camera",
                "Aim Camera...",
                menu(1),
                "Put a camera somewhere, point it, and set how much it sees. What is left out stays",
                change(aim),
            )
        },
        Command {
            words: "sharp depth of field blur aperture rack pull",
            long: true,
            inputs: vec![
                which(),
                text(
                    "on",
                    "On",
                    "An object's name, a distance in meters, or a point as x, y, z",
                ),
                between("fstop", "F-Stop", "The lower, the more is blurred", 0.0, 256.0),
                between(
                    "pull_from",
                    "Rack from Frame",
                    "Goes over to it from what it is on now, from this frame on",
                    -1e6,
                    1e6,
                ),
                Setting {
                    default: 18.0.into(),
                    ..between("pull_over", "Rack over", "How many frames that takes", 0.0, 1e6)
                },
                new(),
            ],
            ..plain(
                "focus_camera",
                "Focus Camera...",
                menu(1),
                "Choose what a camera is sharp on",
                change(focus),
            )
        },
        Command {
            words: "move shake rig operator steps",
            long: true,
            inputs: vec![
                which(),
                text(
                    "shot",
                    "Shot",
                    r#"A list of steps, each the settings of a camera node and "do": {"do": "move", "move": "push in", "amount": 2}"#,
                ),
                new(),
            ],
            ..plain(
                "direct_camera",
                "Direct Camera...",
                menu(1),
                "Tell a camera what to do: body, lens, focus, rig, operator, move, shake, impact or stereo. A move or a shake comes on top, \
                 the others change what is there",
                change(direct),
            )
        },
        Command {
            words: "edit switch marker bind",
            long: true,
            inputs: vec![which()],
            ..plain(
                "cut_to_camera",
                "Cut to Camera...",
                menu(2),
                "From this frame on, look through this camera",
                change(cut_to),
            )
        },
        Command {
            words: "edit switch marker delete",
            long: true,
            ..plain(
                "remove_cut",
                "Remove Cut",
                menu(2),
                "Take away the cut that brought the camera of this frame",
                change(|e, _| {
                    let now = e.time().frame;
                    let cut = camera::cuts(&e.state.scene).into_iter().rev().find(|at| *at <= now);
                    let cut = cut.ok_or_else(|| anyhow!("There is no cut before this frame"))?;
                    put_marker(e, cut, None);
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_cameras",
                "Cameras",
                ("", 0),
                "The cameras, the one in use, the frames of the cuts, and where each camera is and what it sees",
                Run::Data(cameras),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_shots",
                "Ready Shots",
                ("", 0),
                "The ready shots that create_camera can begin with",
                Run::Answer(|_, _| {
                    let one = |shot: &ReadyShot| {
                        let nodes: Vec<Value> = shot.kinds().map(Value::from).collect();
                        let said = [
                            ("label", shot.name.into()),
                            ("help", shot.help.into()),
                            ("nodes", Value::List(nodes.into())),
                        ];
                        (Name::from(shot.id), map(said))
                    };
                    Ok(Value::Map(READY_SHOTS.iter().map(one).collect()))
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_view_settings",
                "View Settings of Cameras",
                ("", 0),
                "What the view through a camera shows: the frame, guides, safe areas",
                Run::Answer(|s, _| Ok(Value::Map(view_settings::of(&s.scene)))),
            )
        },
        Command {
            words: "guides thirds safe areas passepartout overlay",
            inputs: vec![text("settings", "Settings", "Any of get_view_settings by their names")],
            ..plain(
                "set_view_settings",
                "Camera View Settings...",
                menu(3),
                "Change what the view through a camera shows. No render changes",
                change(|e, a| {
                    let Value::Map(new) = written(a, "settings")? else {
                        bail!(r#"Give settings by their names, as in {{"thirds": true}}"#);
                    };
                    let all = view_settings::with(&e.state.scene, &new)?;
                    put_render(e, VIEWING, Value::Map(all));
                    Ok(())
                }),
            )
        },
    ]
}

fn map<const N: usize>(all: [(&str, Value); N]) -> Value {
    Value::Map(crate::graph::map(all))
}

/// Changes one thing of the render settings.
fn put_render(edit: &mut Edit, name: &str, value: Value) {
    let render = edit.state.scene.top("render").and_then(Value::map);
    let mut render = render.cloned().unwrap_or_default();
    if render.get(name) != Some(&value) {
        render.set(name, value);
        edit.scene().set_top("render", Value::Map(render));
    }
}

/// The camera that is meant: by its node, its object or its name. The picked one when none is named, else the one in use.
pub(crate) fn find(state: &State, name: &str, frame: f64) -> Result<Name> {
    let scene = &state.scene;
    let known = camera::cameras(scene);
    if name.is_empty() {
        let picked = state.active.as_ref();
        let picked = picked.and_then(|object| known.iter().find(|c| c.object == Some(object)));
        let used = || camera::in_use(scene, frame);
        return picked
            .map(|c| c.id.clone())
            .or_else(used)
            .ok_or_else(|| anyhow!("Pick a camera first, or name one"));
    }
    if let Some(one) = known
        .iter()
        .find(|c| **c.id == *name || c.object.is_some_and(|o| **o == *name))
    {
        return Ok(one.id.clone());
    }
    let mut called = known.iter().filter(|c| **c.name == *name);
    match (called.next(), called.next()) {
        (Some(one), None) => Ok(one.id.clone()),
        (Some(_), _) => bail!("Several cameras are called {name}. Use the id of the one you mean"),
        _ if known.is_empty() => bail!("There is no camera yet. Add one first"),
        _ => {
            let near = crate::near::meant(name, known.iter().map(|c| &**c.name));
            bail!("There is no camera {name}{near}")
        }
    }
}

fn meant_camera(edit: &Edit, args: &Args) -> Result<Name> {
    find(&edit.state, args.text("camera"), edit.time().frame)
}

/// The nodes of a camera from its body on, itself the last.
fn chain(scene: &Scene, camera: &Name) -> Vec<Name> {
    let mut all = vec![camera.clone()];
    let before = |id: &Name| {
        let wire = scene.wires_in(id).find(|w| &*w.into == "camera" && !w.muted())?;
        Some(wire.from.clone())
    };
    while let Some(next) = before(&all[all.len() - 1]).filter(|next| !all.contains(next)) {
        all.push(next);
    }
    all.reverse();
    all
}

fn node_of(edit: &Edit, camera: &Name, kind: &str) -> Option<Name> {
    let scene = &edit.state.scene;
    let is = |id: &Name| scene.nodes().get(id).is_some_and(|node| *node.kind == *kind);
    chain(scene, camera).into_iter().find(is)
}

/// A new node on the wire that comes out of another one of this camera. What comes after moves aside.
fn put_after(edit: &mut Edit, camera: &Name, before: &Name, kind: &str) -> Result<Name> {
    let all = chain(&edit.state.scene, camera);
    let at = all.iter().position(|id| id == before).unwrap_or(0);
    let next = all
        .get(at + 1)
        .ok_or_else(|| anyhow!("Nothing can come after a camera"))?;
    let place = edit.place(next);
    let node = edit.add_node(kind, place)?;
    for id in &all[at + 1..] {
        edit.shift(id, [STEP, 0.0])?;
    }
    edit.connect(before, "camera", &node, "camera")?;
    edit.connect(&node, "camera", next, "camera")?;
    Ok(node)
}

/// The box around an object, or around all that has one by itself but the cards around lights.
pub(super) fn subject(edit: &Edit, object: Option<&Name>) -> (V3, V3) {
    const MANY: usize = 5_000;
    const ONE: (V3, V3) = ([-0.5, -0.5, 0.0], [0.5, 0.5, 1.0]);
    let opened = edit.state.scene.with_assets_opened();
    let scene = opened.as_ref().unwrap_or(&edit.state.scene);
    let mut places = places(scene, edit.time());
    let mut around = |id: &Name, object: &Object| {
        let (low, high) = scene.bounds_here(object.node()?)?;
        let place = places.world(id)?;
        let corner = |i: usize| place.point(std::array::from_fn(|k| [low, high][i >> k & 1][k]));
        Some((0..8).map(corner).map(|at| (at, at)).reduce(joined).unwrap_or(ONE))
    };
    let known = object.and_then(|id| around(id, scene.objects().get(id)?));
    if let Some(id) = object
        && known.is_none()
    {
        let at = edit.world(id).at; // its shape isn't worked out: something of a meter
        return (
            std::array::from_fn(|k| at[k] + ONE.0[k]),
            std::array::from_fn(|k| at[k] + ONE.1[k]),
        );
    }
    let all = || {
        // of very many, some from everywhere among them tell enough
        let step = scene.objects().len().div_ceil(MANY).max(1);
        let some = scene.objects().iter().step_by(step);
        let some = some.filter(|(id, _)| !is_card(scene, id));
        some.filter_map(|(id, o)| around(id, o)).reduce(joined)
    };
    known.or_else(all).unwrap_or(ONE)
}

pub(super) fn joined(a: (V3, V3), b: (V3, V3)) -> (V3, V3) {
    (
        std::array::from_fn(|k| a.0[k].min(b.0[k])),
        std::array::from_fn(|k| a.1[k].max(b.1[k])),
    )
}

fn free_name(scene: &Scene, name: &str) -> String {
    let known = camera::cameras(scene);
    let taken = |name: &str| known.iter().any(|c| **c.name == *name) || scene.called(name).next().is_some();
    let mut all = std::iter::once(name.to_owned()).chain((2..).map(|i| format!("{name} {i}")));
    all.find(|name| !taken(name)).unwrap_or_default()
}

fn create(edit: &mut Edit, args: &Args) -> Result<()> {
    let object = edit.id()?;
    let shot = READY_SHOTS
        .iter()
        .find(|shot| *shot.id == *args.text("shot"))
        .ok_or_else(|| anyhow!("There is no ready shot {}", args.text("shot")))?;
    let of = args.0.text("object").filter(|id| !id.is_empty());
    let (low, high) = match args.0.get("around").and_then(Value::numbers::<6>) {
        Some([a, b, c, d, e, f]) => ([a, b, c], [d, e, f]),
        None => subject(edit, of),
    };
    ensure!(
        (0..3).all(|k| low[k] <= high[k]),
        "The box it films has its lowest corner first"
    );
    let none = Value::Int(0);
    let aspect = camera::aspect(&edit.state.scene, &none, &none);
    let mut nodes = shot.build(&Around {
        subject: of.cloned().map(Value::Text),
        center: std::array::from_fn(|k| (low[k] + high[k]) / 2.0),
        size: std::array::from_fn(|k| high[k] - low[k]),
        aspect,
    });
    for (input, setting) in [(EYE, "position"), (AIM, "target")] {
        if let Some(at) = args.0.get(input).and_then(Value::numbers::<3>) {
            nodes[0].1.set(setting, at.into());
        }
    }
    if let Some(angle) = args.0.get("fov").and_then(Value::number) {
        let aspect = shot.size().map_or(aspect, |[w, h]| f64::from(w) / f64::from(h));
        let lens = Lens::of(nodes[0].1.iter().chain(nodes[1].1.iter()));
        let focal = rounded(lens.focal_for(aspect, angle));
        nodes[1].1.set("focal", focal.into());
    }
    let name = super::objects::tidy(args.text("name")).unwrap_or_else(|| "Camera".into());
    let name = free_name(&edit.state.scene, &name);
    let [width, height] = shot.size().unwrap_or_default().map(|x| Value::Int(x.into()));
    let end = crate::graph::map([("name", name.as_str().into()), ("width", width), ("height", height)]);
    nodes.push((CAMERA, end));

    let below = edit.state.scene.nodes().len() as f64 * 62.0; // a free spot, without looking at all
    let mut last: Option<Name> = None;
    for (i, (kind, settings)) in nodes.iter().enumerate() {
        let node = edit.add_node(kind, [STEP * i as f64, below])?;
        for (setting, value) in settings.iter() {
            edit.set(&node, setting, value.clone())?;
        }
        if let Some(last) = &last {
            edit.connect(last, "camera", &node, "camera")?;
        }
        last = Some(node);
    }
    let end = last.ok_or_else(|| anyhow!("A camera has nodes"))?;
    let mut record = Object::new(&name, Some(&end));
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    stand(edit, &end)?;
    if args.is("use") {
        put_render(edit, "active_camera", Value::Text(end));
    }
    edit.pick(vec![object]);
    Ok(())
}

fn rounded(x: f64) -> f64 {
    (x * 1e3).round() / 1e3
}

/// Has the object of a camera show where its body stands: there is its origin, with -Z the way it looks. One whose body has
/// keys stays: it can't go along with them.
fn stand(edit: &mut Edit, camera: &Name) -> Result<()> {
    let Some(object) = edit.state.scene.objects_of(camera).next().cloned() else {
        return Ok(());
    };
    let Some(body) = node_of(edit, camera, "camera_body") else {
        return Ok(());
    };
    let bare = edit.state.scene.nodes().get(&body);
    if bare.is_none_or(|node| !edit.state.scene.driven(node.all()).is_empty()) {
        return Ok(());
    }
    let shot = camera::body(&edit.node(&body)?)?;
    let was = edit.object(&object)?.transform().origin_rotation;
    let axes = degrees(&shot.frame().turn, was);
    set_origin(edit, &object, shot.eye.map(orrastra_scene::neat), axes, true)
}

fn aim(edit: &mut Edit, args: &Args) -> Result<()> {
    let camera = meant_camera(edit, args)?;
    let label = name_of(&edit.state.scene, &camera);
    let Some(body) = node_of(edit, &camera, "camera_body") else {
        bail!("{label} has no Camera Body to move");
    };
    // the nodes don't know what takes the camera along
    let back = camera::carried(&edit.state.scene, &camera, edit.time()).back();
    let back = back.ok_or_else(|| anyhow!("The scale of {label} is zero, so nothing can be found from it"))?;
    let point = |input| Some(back.point(args.0.get(input)?.numbers()?).map(orrastra_scene::neat));
    if let Some(eye) = point(EYE) {
        edit.set(&body, "position", eye.into())?;
    }
    if let Some(target) = point(AIM) {
        edit.set(&body, "aim", "at a point".into())?;
        edit.set(&body, "target", target.into())?;
    }
    if let Some(roll) = args.0.get("roll").and_then(Value::number) {
        edit.set(&body, "roll", roll.into())?;
    }
    if let Some(angle) = args.0.get("fov").and_then(Value::number) {
        let lens = match node_of(edit, &camera, "camera_lens") {
            Some(lens) => lens,
            None => put_after(edit, &camera, &body, "camera_lens")?,
        };
        edit.set(&lens, "lens_unit", "millimetres".into())?;
        let (body, end) = (edit.node(&body)?, edit.node(&camera)?);
        let node = edit.node(&lens)?;
        let settings = [&body, &node].into_iter().filter_map(|n| n.all().map("params"));
        let of = Lens::of(settings.flat_map(Map::iter));
        let size = ["width", "height"].map(|s| end.setting(s).cloned().unwrap_or(Value::Int(0)));
        let aspect = camera::aspect(&edit.state.scene, &size[0], &size[1]);
        edit.set(&lens, "focal", rounded(of.focal_for(aspect, angle)).into())?;
    }
    stand(edit, &camera)
}

fn name_of(scene: &Scene, camera: &Name) -> Name {
    let known = camera::cameras(scene);
    known.iter().find(|c| c.id == camera).map_or(camera, |c| c.name).clone()
}

/// An object as a camera's settings name it. "hero/head" is a part of one.
fn object_named(state: &State, name: &str) -> Result<Value> {
    let (object, part) = match name.split_once('/') {
        Some((object, part)) if state.scene.called(name).next().is_none() => (object, Some(part)),
        _ => (name, None),
    };
    let id = find_object(state, &object.into())?;
    Ok(match part {
        Some(part) => format!("{id}/{part}").as_str().into(),
        None => Value::Text(id),
    })
}

/// What to be sharp on: how, and which.
fn sharp_on(state: &State, on: &Value) -> Result<(&'static str, Value)> {
    let typed = on.text().and_then(|text| {
        let numbers = text.split([',', ' ']).filter(|t| !t.is_empty()).map(str::parse::<f64>);
        let numbers = numbers.collect::<Result<Vec<_>, _>>().ok()?;
        match numbers[..] {
            [far] => Some(far.into()),
            [x, y, z] => Some(Value::from([x, y, z])),
            _ => None,
        }
    });
    let called = on.text().is_some_and(|name| state.scene.called(name).next().is_some());
    let on = typed.as_ref().filter(|_| !called).unwrap_or(on);
    match (on, on.numbers::<3>(), on.number()) {
        (Value::Text(name), ..) if !name.is_empty() => Ok(("object", object_named(state, name)?)),
        (_, Some(point), _) => Ok(("point", point.into())),
        (_, _, Some(far)) if far > 0.0 => Ok(("distance", far.into())),
        _ => bail!("Say what to be sharp on: an object, a distance above 0, or a point as three numbers"),
    }
}

fn focus(edit: &mut Edit, args: &Args) -> Result<()> {
    let camera = meant_camera(edit, args)?;
    let (kind, value) = sharp_on(&edit.state, args.0.get("on").unwrap_or(&Value::Null))?;
    let node = match node_of(edit, &camera, "camera_focus") {
        Some(node) => node,
        None => {
            let before = node_of(edit, &camera, "camera_lens").or_else(|| node_of(edit, &camera, "camera_body"));
            let before = before.ok_or_else(|| anyhow!("{} has no Camera Body", name_of(&edit.state.scene, &camera)))?;
            put_after(edit, &camera, &before, "camera_focus")?
        }
    };
    const FROM: [&str; 4] = ["on", "object", "point", "focus"];
    const TO: [&str; 4] = ["to_on", "to_object", "to_point", "to_distance"];
    let pull = args.0.get("pull_from").and_then(Value::number);
    let now = edit.node(&node)?;
    let pulled = now.setting("pull") == Some(&true.into());
    if pull.is_some() && pulled {
        // it is on what the last one went to
        for (from, to) in FROM.iter().zip(TO) {
            if let Some(value) = now.setting(to) {
                edit.set(&node, from, value.clone())?;
            }
        }
    }
    let [on, object, point, far] = if pull.is_some() { TO } else { FROM };
    let place = match kind {
        "object" => object,
        "point" => point,
        _ => far,
    };
    // what it is on comes first: one that names no object can't be
    edit.set(&node, place, value)?;
    edit.set(&node, on, kind.into())?;
    edit.set(&node, "pull", pull.is_some().into())?;
    if let Some(start) = pull {
        edit.set(&node, "start", start.into())?;
        let over = args.0.get("pull_over").and_then(Value::number).unwrap_or(18.0);
        edit.set(&node, "length", over.into())?;
    }
    if let Some(stop) = args.0.get("fstop").and_then(Value::number) {
        edit.set(&node, "fstop", stop.into())?;
    }
    Ok(())
}

/// A list or settings, as a script gives them or as they are typed.
fn written(args: &Args, input: &str) -> Result<Value> {
    match args.0.get(input) {
        Some(Value::Text(text)) => Value::read(text).with_context(|| format!("{text:?} can't be read")),
        value => Ok(value.cloned().unwrap_or(Value::Null)),
    }
}

fn direct(edit: &mut Edit, args: &Args) -> Result<()> {
    const CAN: [&str; 9] = [
        "body", "lens", "focus", "rig", "operator", "move", "shake", "impact", "stereo",
    ];
    let camera = meant_camera(edit, args)?;
    let steps = written(args, "shot")?;
    let steps = steps.list().unwrap_or_default();
    ensure!(
        !steps.is_empty(),
        r#"A shot is a list of steps like {{"do": "move", "move": "push in"}}"#
    );
    for step in steps {
        let step = step.map().ok_or_else(|| anyhow!("A step is settings by their names"))?;
        let what = step.text("do").map_or("", |t| t);
        ensure!(
            CAN.contains(&what),
            "A camera can't do {what:?}. It can {}",
            CAN.join(", ")
        );
        let kind = format!("camera_{what}");
        let there = node_of(edit, &camera, &kind).filter(|_| !["move", "shake"].contains(&what));
        let node = match there {
            Some(node) => node,
            None => {
                let all = chain(&edit.state.scene, &camera);
                let last = all.len().checked_sub(2).map(|i| all[i].clone());
                put_after(
                    edit,
                    &camera,
                    &last.ok_or_else(|| anyhow!("It has no Camera Body"))?,
                    &kind,
                )?
            }
        };
        let known = edit.state.scene.kind_of(&kind);
        for (id, value) in step.iter().filter(|(id, _)| &***id != "do") {
            let named = known
                .and_then(|kind| kind.setting(id))
                .is_some_and(|s| matches!(s.kind, Kind::Object));
            let value = match value.text().filter(|name| named && !name.is_empty()) {
                Some(name) => object_named(&edit.state, name)?,
                None => value.clone(),
            };
            edit.set(&node, id, value)?;
        }
    }
    stand(edit, &camera)
}

/// Puts a marker at a frame, in place of the one that is there, or takes it away.
fn put_marker(edit: &mut Edit, frame: f64, marker: Option<Value>) {
    let at = |marker: &Value| marker.map().and_then(|m| m.get("frame")?.number()).unwrap_or(0.0);
    let all = edit
        .state
        .scene
        .top("markers")
        .and_then(Value::list)
        .unwrap_or_default();
    let mut all: Vec<Value> = all.iter().filter(|m| at(m) != frame).cloned().collect();
    all.extend(marker);
    all.sort_by(|a, b| at(a).total_cmp(&at(b)));
    edit.scene().set_top("markers", Value::List(all.into()));
}

fn cut_to(edit: &mut Edit, args: &Args) -> Result<()> {
    let camera = meant_camera(edit, args)?;
    let frame = edit.time().frame.round();
    let marker = map([
        ("frame", Value::Int(frame as i64)),
        ("name", Value::Text(name_of(&edit.state.scene, &camera))),
        ("note", "".into()),
        ("camera", Value::Text(camera.clone())),
    ]);
    put_marker(edit, frame, Some(marker));
    let render = edit.state.scene.top("render").and_then(Value::map);
    if render
        .and_then(|r| r.text("active_camera"))
        .is_none_or(|id| id.is_empty())
    {
        put_render(edit, "active_camera", Value::Text(camera));
    }
    Ok(())
}

/// The answer to `list_cameras`.
fn cameras(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let first = Time::first(scene);
    let time = Time {
        frame: args.frame().unwrap_or(first.frame),
        ..first
    };
    let mut all = vec![];
    for one in camera::cameras(scene) {
        let setting = |id: &str| one.node.setting(id).cloned().unwrap_or(Value::Null);
        let nodes = chain(scene, one.id).into_iter().map(Value::Text).collect();
        let mut said = crate::graph::map([
            ("camera", Value::Text(one.id.clone())),
            ("object", one.object.cloned().map_or(Value::Null, Value::Text)),
            ("name", Value::Text(one.name.clone())),
            ("take", setting("take")),
            ("size", Value::List([setting("width"), setting("height")].into())),
            ("nodes", Value::List(nodes)),
        ]);
        let want = Want {
            node: one.id.clone(),
            facts: false,
        };
        match worked_out(desk, scene, time, want, one.name, host) {
            Ok(Data::CameraPath(path)) => {
                let shot = path.at(time.frame).carried(&camera::carried(scene, one.id, time));
                said.set("at", Value::Map(shot.written()));
            }
            Ok(_) => {}
            Err(_) if host.stopped() => bail!("Stopped"),
            Err(why) => said.set("error", format!("{why:#}").as_str().into()),
        }
        all.push(Value::Map(said));
    }
    let used = camera::in_use(scene, time.frame).unwrap_or_else(|| "".into());
    let cuts = camera::cuts(scene).into_iter().map(Value::from).collect();
    Ok(map([
        ("in_use", Value::Text(used)),
        ("cuts", Value::List(cuts)),
        ("cameras", Value::List(all.into())),
    ]))
}
