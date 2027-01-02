// SPDX-License-Identifier: GPL-3.0-or-later
//! Cuts, holes, screws, vents, panels and kit pieces go along the face they stand on.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::{add, cross, dot, long, scale, sub, unit};
use orrastra_nodes::{Anchor, stands_now};
use orrastra_scene::{Name, Rotation, V3, Value, after, flipped, kind, neat, turned, way};

use super::expressions::is_said;
use super::mirrored::Image;
use super::settings::free;
use super::{Args, Command, Run, maybe, nodes, places, plain, text, three};
use crate::{Edit, State, Steps};

/// The types of node that stand on a face.
const KINDS: [&str; 3] = ["cut", "hardware", super::kit::KIND];

const NONE: &str =
    "Pick a cut, a hole, a screw, a vent, a panel or a kit piece first: with a tool of the cutter, click it";

impl State {
    /// The picked steps that stand on a face, and can go along it.
    pub fn on_faces(&self) -> impl Iterator<Item = &Name> {
        self.nodes.iter().filter(|id| self.is_on_face(id))
    }

    pub fn is_on_face(&self, step: &str) -> bool {
        let node = self.scene.nodes().get(step);
        node.is_some_and(|n| KINDS.contains(&&*n.kind))
    }

    /// The step that put a face there: of a kit piece, whose faces are made by what is in it, the one it goes into.
    pub fn puts(&self, by: &str) -> Option<Name> {
        let (outer, _) = by.split_once('/').unwrap_or((by, ""));
        if self.is_on_face(outer) {
            return Some(outer.into());
        }
        let pieces = self
            .scene
            .wires_out(outer)
            .filter(|w| super::kit::ROLES.contains(&&*w.into));
        let mut goes = pieces.map(|w| &w.to);
        goes.find(|to| self.scene.nodes().get(to).is_some_and(|n| *n.kind == *super::kit::KIND))
            .cloned()
    }

    /// The object whose step it is: of several that share it a picked one.
    pub fn object_of_step(&self, step: &str) -> Option<Name> {
        let has = |id: &&Name| {
            let last = self.scene.objects().get(id).and_then(|o| o.node());
            last.is_some_and(|last| Steps::of(&self.scene, last).rows.iter().any(|row| *row.id == *step))
        };
        let picked = || self.active.iter().chain(self.picked.iter());
        let all = || self.scene.objects().iter().map(|(id, _)| id);
        picked().find(has).or_else(|| all().find(has)).cloned()
    }
}

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        words: "slide shift place screw hole vent panel cut reposition",
        inputs: vec![
            nodes(),
            three("by", "Move", "m", 10.0),
            places::orientation(&["GLOBAL", "AXES"]),
            places::axes(),
            maybe(text(
                "parts",
                "Held",
                "Parts of them, as app.get_parts() gives them. When one is in the image that a mirror makes, it goes this way there, and the \
                 step the other way round",
            )),
        ],
        refuses: |s| s.on_faces().next().is_none().then_some(NONE),
        ..plain(
            "move_on_face",
            "Move on the Face",
            ("Object", 4),
            "Move the picked cuts, holes, screws, vents, panels and kit pieces along the face they stand on. On a round wall they go around it. What leads out of the face doesn't count",
            Run::Change(moves),
        )
    }]
}

fn moves(edit: &mut Edit, args: &Args) -> Result<()> {
    let steps: Vec<Name> = match args.given("nodes")? {
        Some(all) => all,
        None => edit.state.on_faces().cloned().collect(),
    };
    ensure!(!steps.is_empty(), NONE);
    let axes = places::axes_of(args).expect("these two are the same for all");
    let by = way(&axes, args.three("by"));
    let held = args.0.get("parts").and_then(Value::list).unwrap_or_default();
    let held: Vec<Anchor> = held.iter().map(Anchor::read).collect::<Result<_>>()?;
    for step in steps {
        let title = edit.state.scene.title(&step);
        ensure!(edit.state.is_on_face(&step), "{title} doesn't stand on a face");
        let object = edit.state.object_of_step(&step);
        let object = object.ok_or_else(|| anyhow!("{title} is no step of an object"))?;
        let Some(here) = edit.world(&object).back() else {
            bail!(
                "The scale of {} is zero, so nothing can go along it",
                edit.label(&object)
            );
        };
        let (now, radius) =
            stands_now(&edit.state.scene, &step, edit.time()).ok_or_else(|| anyhow!("{title} is gone"))?;
        let mut node = edit.node(&step)?;
        let three = |name: &str| node.setting(name).and_then(Value::numbers).unwrap_or_default();
        let (center, turn) = (three("center"), turned(three("rotation")));
        // its place is written down as its face was then, and that may have turned since
        let own = held
            .iter()
            .find(|part| part.handle.of.iter().any(|face| *face.by == *step));
        let own = own.map(|part| Image::of_part(&edit.state.scene, edit.time(), &object, part));
        let by = own.map_or(here.way(by), |image| image.back(here.way(by)));
        let [x, y, _] = way(&flipped(&now.turn), by);
        let goes = way(&turn, [x, y, 0.0]);
        let mut on = node.setting("on").and_then(Value::list).unwrap_or_default().to_vec();
        let anchor = on.first().and_then(|on| Anchor::read(on).ok());
        let wall = anchor.and_then(|anchor| Some((wall_of(&anchor)?, anchor)));
        let (center, turned) = match wall {
            Some((wall, mut anchor)) => {
                let (center, by) = around(wall, center, goes, radius);
                // its place on the wall goes along, so that it stays on the wall when that gets another radius
                hangs_on(&mut anchor, wall, &by);
                on[0] = anchor.write();
                node.set("on", Value::List(on.into()));
                (center, Some(by))
            }
            None => (add(center, goes), None),
        };
        let mut set = |name: &str, value: V3| {
            let setting = kind(&node.kind).and_then(|k| k.setting(name)).expect("both have it");
            let said = is_said(node.all(), setting, name, None);
            free(&title, &setting.name, node.locked(name), said)?;
            node.set(name, value.map(neat).into());
            Ok::<_, anyhow::Error>(())
        };
        set("center", center)?;
        if let Some(by) = turned {
            set("rotation", Rotation::of(&after(&by, &turn)))?;
        }
        edit.put_node(&step, node);
    }
    Ok(())
}

/// The middle line of a round wall: a place on it, and which way it goes. None for any other face.
fn wall_of(on: &Anchor) -> Option<[V3; 2]> {
    let ([x, y, z], out) = (on.axes?, on.out?);
    let side = &on.handle.of.get(on.on)?.side;
    let from = add(scale(x, on.rest[0]), scale(y, on.rest[1]));
    // what widens, and a ball, has no middle line that it keeps its distance to
    let is_round = side == "wall" && dot(unit(from), out).abs() > 0.9999;
    is_round.then(|| [sub(on.at, from), unit(z)])
}

/// Goes so far along a wall: what goes across its middle line goes around it. How that turned it comes with it. The radius is that of
/// the wall as it is now.
fn around([middle, line]: [V3; 2], from: V3, goes: V3, radius: Option<f64>) -> (V3, [V3; 3]) {
    const STILL: [V3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let off = sub(from, middle);
    let up = scale(line, dot(off, line));
    let side = sub(off, up);
    let far = long(side);
    if far < 1e-9 {
        return (add(from, goes), STILL);
    }
    let round = cross(line, scale(side, 1.0 / far));
    let (sin, cos) = libm::sincos(dot(goes, round) / radius.map_or(far, f64::abs).max(1e-9));
    let about = |v: V3| {
        let flat = scale(line, dot(v, line));
        let v = sub(v, flat);
        add(flat, add(scale(v, cos), scale(cross(line, v), sin)))
    };
    let along = add(up, scale(line, dot(goes, line)));
    (add(add(middle, along), about(side)), flipped(&STILL.map(about)))
}

/// Turns the place where something hangs on a wall around the middle of that wall.
fn hangs_on(anchor: &mut Anchor, [middle, _]: [V3; 2], by: &[V3; 3]) {
    let off = way(by, sub(anchor.at, middle));
    anchor.at = add(middle, off);
    anchor.out = anchor.out.map(|out| way(by, out));
    if let Some([x, y, _]) = anchor.axes {
        anchor.rest[0] = dot(off, x) / dot(x, x);
        anchor.rest[1] = dot(off, y) / dot(y, y);
    }
}
