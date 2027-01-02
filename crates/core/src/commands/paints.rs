// SPDX-License-Identifier: GPL-3.0-or-later
//! Painting by hand: the tool, which brush it holds, and a stroke as a command.

use anyhow::{Result, ensure};
use orrastra_scene::{Kind, Map, Name, Node, Scene, Setting, Value};

use super::layers::put_new;
use super::nodes::STEP;
use super::sculpts::read;
use super::steps::shape_of;
use super::{Args, Command, Run, Where, maybe, new, one_of, plain, text};
use crate::tools::PAINT;
use crate::{Edit, Kit, Look, Only, Shading, Steps};

pub(super) fn list() -> Vec<Command> {
    let tool = Command {
        words: "paint mode brush color eraser airbrush active tool texture",
        icon: Some("paint"),
        at: Where::View,
        ..plain(
            "tool_paint",
            "Paint Tool",
            ("Tools", 0),
            "Paint on the active object with brushes. Ctrl or Shift takes paint away, F and Shift+F set size and strength",
            Run::Window(|l, _| take(l)),
        )
    };
    let names = Kit::Paint.names();
    let names: Vec<&str> = names.iter().map(|name| &**name).collect();
    let brush = Command {
        menu: None,
        inputs: vec![one_of("name", "Brush", "Which brush", &names)],
        ..plain(
            "paint_brush",
            "Paint With",
            ("", 0),
            "Take this brush in the hand, with the Paint tool",
            Run::Window(|l, args| {
                take(l);
                l.paints.take(args.text("name"));
            }),
        )
    };
    let on = Setting {
        kind: Kind::Parts,
        default: Value::List([].into()),
        ..text(
            "on",
            "Hangs On",
            "The faces it lies on, each with the first point of the stroke there. It goes along when they move",
        )
    };
    let stroke = Command {
        menu: None,
        // what is there already is read, and its strokes are written again
        long: true,
        inputs: vec![
            maybe(text("object", "Object", "The active one when left out")),
            text(
                "stroke",
                "Stroke",
                "The brush and the places it came by, as layers of strokes have them",
            ),
            maybe(on),
            maybe(text(
                "id",
                "Id",
                "What the layer calls it. One of that name is replaced",
            )),
            new(),
        ],
        ..plain(
            "paint_stroke",
            "Paint",
            ("", 0),
            "Lay a stroke of a brush on an object. It goes into the picked layer or the topmost one when that is of strokes, or into a new one",
            Run::Change(lay),
        )
    };
    let ids: Vec<&str> = ["all"].into_iter().chain(Only::all().map(|o| o.named().0)).collect();
    let only = Command {
        at: Where::View,
        words: "channel alone solo single roughness mask unlit",
        inputs: vec![one_of(
            "name",
            "Shows",
            "Which channel, *mask* for that of the picked layer, or *all*",
            &ids,
        )],
        ..plain(
            "show_only",
            "Show One Channel",
            ("", 0),
            "Show one channel of materials and paint alone, or a mask, without light",
            Run::Window(|l, args| {
                let only = Only::all().find(|o| *o.named().0 == *args.text("name"));
                l.view_mut().show_only(only);
            }),
        )
    };
    let next = |id, name, keys, back: bool| Command {
        at: Where::View,
        keys,
        words: "channel alone solo single roughness mask unlit",
        ..plain(
            id,
            name,
            ("Overlays", 0),
            "Show the channels of materials and paint one after the other, without light: color, roughness, metal and so on, then the mask \
             of the picked layer, then all again",
            Run::Window(match back {
                false => |l, _| step(l, false),
                true => |l, _| step(l, true),
            }),
        )
    };
    vec![
        tool,
        brush,
        stroke,
        only,
        next("show_next_channel", "Next Channel Alone", &["V"], false),
        next("show_last_channel", "Previous Channel Alone", &["Shift+V"], true),
    ]
}

/// On to the next that a view shows alone, or back.
fn step(look: &mut Look, back: bool) {
    let view = look.view_mut();
    let mut all: Vec<Option<Only>> = [None].into_iter().chain(Only::all().map(Some)).collect();
    if back {
        all.reverse();
    }
    let at = all.iter().position(|o| *o == view.only).unwrap_or(0);
    view.show_only(all[(at + 1) % all.len()]);
}

/// The other ways of drawing the view show no paint.
fn take(look: &mut Look) {
    look.tool = Some(PAINT);
    look.view_mut().shading = Shading::Rendered;
}

/// The layer or the mask that a stroke on this object goes into, when it has one: the picked one of its paint, else the topmost, if that
/// is of strokes and shows.
pub fn painted_by(scene: &Scene, object: &str, picked: &[Name]) -> Option<Name> {
    let top = scene.objects().get(object)?.paint()?;
    let layers = Steps::layers(scene, top);
    let is_one = |id: &&Name| layers.rows.iter().any(|row| row.id == **id);
    let id = picked.last().filter(is_one).unwrap_or(top);
    let node = scene.nodes().get(id)?;
    let shows = !node.muted()
        && node.setting("enabled") != Some(&Value::Bool(false))
        && node.setting("opacity").and_then(Value::number) != Some(0.0);
    // the old app's are one text, and stay as they are
    let old = node.setting("strokes").and_then(Value::text);
    let takes = old.is_none_or(|text| ["", "[]"].contains(&text));
    (["paint_strokes", "mask_painted"].contains(&&*node.kind) && shows && takes).then(|| id.clone())
}

fn lay(edit: &mut Edit, args: &Args) -> Result<()> {
    let (object, shape) = shape_of(edit, args)?;
    let text = args.text("stroke");
    ensure!(!read(text)?.points.is_empty(), "This stroke comes by nowhere");
    let node = match painted_by(&edit.state.scene, &object, &edit.state.nodes) {
        Some(node) => node,
        None => {
            let top = edit.object(&object)?.paint().cloned();
            let top = top.filter(|p| edit.state.scene.nodes().get(p).is_some());
            let [x, y] = edit.place(top.as_ref().unwrap_or(&shape));
            let to = if top.is_some() { [x + STEP, y] } else { [x, y + STEP] };
            let node = edit.add_node("paint_strokes", to)?;
            put_new(edit, &node, top.as_ref(), &[object])?;
            edit.state.nodes = [node.clone()].into();
            node
        }
    };
    let id = match args.text("id") {
        "" => edit.id()?,
        id => id.into(),
    };
    let mut layer: Node = edit.node(&node)?;
    let on = args.0.get("on").filter(|on| on.list().is_some_and(|l| !l.is_empty()));
    for (setting, value) in [("strokes", Some(text.into())), ("on", on.cloned())] {
        let mut all: Map = layer.setting(setting).and_then(Value::map).cloned().unwrap_or_default();
        match value {
            Some(value) => all.set(&id, value),
            None => drop(all.take(&id)),
        }
        layer.set(setting, Value::Map(all));
    }
    edit.put_node(&node, layer);
    Ok(())
}
