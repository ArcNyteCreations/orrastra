// SPDX-License-Identifier: GPL-3.0-or-later
//! Working on a part that is mirrored. A new step goes in before the mirror, so both sides have it, whichever of them the hand was on.
//! And a mirror of a part, which is a step of its own.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::{Face, HandleKind, Which, face_axes};
use orrastra_nodes::{Anchor, footing};
use orrastra_scene::{
    Map, Name, Node, OutlinePoint, Rotation, Scene, Setting, Time, Turn, V3, Value, flipped, kind, turned, unit,
    write_outline,
};

use super::nodes::STEP;
use super::step_list::{PICKED, home, in_order, move_to, moved};
use super::steps::put_on;
use super::{Args, Command, Run, maybe, new, nodes, objects, one_of, plain, switch, text};
use crate::cutters::read_lines;
use crate::steps::{Steps, main_wire};
use crate::{Edit, State};

/// The type of node that mirrors a part.
const MIRROR: &str = "field_mirror";
/// Steps that a new one can go under: each does the same to the part whether that is there or not.
const PASSED: [&str; 11] = [
    "cut",
    "extrude_faces",
    "move_faces",
    "field_edge_bevel",
    "hardware",
    super::kit::KIND,
    "pattern",
    "field_material",
    "field_inside",
    "field_uncut",
    "field_boolean",
];

/// Whether the active object is mirrored by a step of it.
pub fn has_mirrors(state: &State) -> bool {
    let scene = &state.scene;
    let object = state.active.as_ref().and_then(|a| scene.objects().get(a));
    let (mut at, mut left) = (object.and_then(|o| o.node().cloned()), scene.nodes().len());
    while let Some(id) = at.take().filter(|_| left > 0) {
        if is_mirror(scene, &id) && scene.nodes().get(&id).is_some_and(|n| !n.muted()) {
            return true;
        }
        at = main_wire(scene, &id).map(|wire| wire.from.clone());
        left -= 1; // wires can go round in a broken file
    }
    false
}

pub(super) fn is_mirror(scene: &Scene, step: &str) -> bool {
    scene.nodes().get(step).is_some_and(|n| *n.kind == *MIRROR)
}

/// Across a plane: a point on it, and which way it faces.
#[derive(Clone)]
struct Plane([V3; 2]);

impl Plane {
    fn way(&self, v: V3) -> V3 {
        let out = self.0[1];
        let far: f64 = (0..3).map(|i| v[i] * out[i]).sum();
        std::array::from_fn(|i| v[i] - 2.0 * far * out[i])
    }

    fn point(&self, p: V3) -> V3 {
        let at = self.0[0];
        let to = self.way(std::array::from_fn(|i| p[i] - at[i]));
        std::array::from_fn(|i| at[i] + to[i])
    }

    /// Whether a place is on the side that the plane doesn't face.
    fn is_behind(&self, p: V3) -> bool {
        let [at, out] = self.0;
        (0..3).map(|i| (p[i] - at[i]) * out[i]).sum::<f64>() < 0.0
    }

    /// The place of the part, as it is on the other side.
    fn anchor(&self, part: &Anchor) -> Anchor {
        Anchor {
            at: self.point(part.at),
            axes: part.axes.map(|all| all.map(|a| self.way(a))),
            out: part.out.map(|out| self.way(out)),
            ..part.clone()
        }
    }
}

/// A mirror that a new step goes under.
struct Over {
    step: Name,
    plane: Plane,
    /// The half behind the plane is an image of the other one, and nothing of the part is there.
    folds: bool,
}

/// The mirrors a new step goes under.
#[derive(Default)]
pub(super) struct Under {
    /// The last of the shape first.
    all: Vec<Over>,
}

/// What of a mirror a part is on: 1 is the image.
fn side_of(part: &Face, step: &str) -> Option<i64> {
    part.copies.iter().find_map(|(by, which)| match which {
        Which::Copy(i) if **by == *step => Some(*i),
        _ => None,
    })
}

/// Whether a part lies in the image that this mirror makes. None when it is where the two halves meet, or on both.
fn is_image(part: &Anchor, step: &str) -> Option<bool> {
    let every = |f: &Face| f.copies.iter().any(|(by, w)| **by == *step && *w == Which::Every);
    let mut all = part.handle.of.iter().map(|face| side_of(face, step) == Some(1));
    let first = all.next()?;
    (all.all(|one| one == first) && !part.handle.of.iter().any(every)).then_some(first)
}

/// The same part with another name for this mirror.
fn named(part: &Anchor, change: impl Fn(&mut Face)) -> Anchor {
    let mut part = part.clone();
    let on = part.on;
    part.handle.of.iter_mut().for_each(change);
    let own = part.handle.of.get(on).cloned();
    part.handle.of.sort();
    part.on = part.handle.of.iter().position(|f| Some(f) == own.as_ref()).unwrap_or(0);
    part
}

impl Under {
    /// Those at the end of this shape, for a step that hangs on these parts of it.
    pub fn of(edit: &Edit, shape: &Name, hangs: &[Anchor]) -> Under {
        Under::at(&edit.state.scene, edit.time(), shape, hangs)
    }

    fn at(scene: &Scene, time: Time, shape: &Name, hangs: &[Anchor]) -> Under {
        let mut under = Under::default();
        let steps = Steps::of(scene, shape);
        let chain = &steps.chains[0].steps;
        // no step that made what it hangs on can come after it
        let mut least = 0;
        for face in hangs.iter().flat_map(|part| &part.handle.of) {
            match holder(&steps, &face.by) {
                Some(at) => least = least.max(at),
                None => return under,
            }
        }
        for (i, id) in chain.iter().enumerate().skip(least + 1).rev() {
            let Some(node) = scene.nodes().get(id) else { break };
            if node.muted() || PASSED.contains(&&*node.kind) {
                continue;
            }
            // an edge on the plane is there only when both halves are
            let meets = hangs.iter().any(|part| is_image(part, id).is_none());
            if *node.kind != *MIRROR || i == 0 || meets {
                break;
            }
            let Some(plane) = footing(scene, id, time).mirror(id) else {
                break;
            };
            under.all.push(Over {
                step: id.clone(),
                plane: Plane(plane),
                folds: node.setting("whole") != Some(&true.into()),
            });
        }
        under
    }

    /// For a step that takes these faces elsewhere: not under what only one side has on them, which would stay behind, closed over.
    pub fn moving(edit: &Edit, shape: &Name, faces: &[Anchor]) -> Under {
        let under = Under::of(edit, shape, faces);
        let Some(first) = under.all.last() else { return under };
        let steps = Steps::of(&edit.state.scene, shape);
        let chain = &steps.chains[0].steps;
        let after = chain.iter().skip_while(|id| **id != first.step);
        let nodes = after
            .filter_map(|id| edit.state.scene.nodes().get(id))
            .filter(|n| !n.muted());
        let is = |a: &Face, b: &Face| (&a.by, a.solid, &a.side) == (&b.by, b.solid, &b.side);
        let moves = |part: Anchor| {
            let mut all = faces.iter().flat_map(|f| &f.handle.of);
            all.any(|face| part.handle.of.iter().any(|of| is(of, face)))
        };
        match nodes.flat_map(|n| parts_of(n)).any(moves) {
            true => Under::default(),
            false => under,
        }
    }

    pub fn many(&self) -> usize {
        self.all.len()
    }

    /// The part that this one is an image of, and whether left and right are the other way round there.
    pub fn source(&self, part: &Anchor) -> (Anchor, bool) {
        let (mut part, mut turned) = (part.clone(), false);
        for over in &self.all {
            if is_image(&part, &over.step) == Some(true) {
                (part, turned) = (over.plane.anchor(&part), !turned);
            }
            part = named(&part, |face| face.copies.retain(|(by, _)| **by != *over.step));
        }
        (part, turned)
    }

    /// Where the planes at which the halves meet go through X and Y of a place on the part, as lines there and back. What a pattern
    /// puts on both sides of one would lie in its own image.
    pub fn middle_lines(&self, center: V3, turn: &Turn, far: f64) -> Vec<Vec<OutlinePoint>> {
        let [x, y, _] = flipped(turn);
        let dot = |a: V3, b: V3| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
        let line = |over: &Over| {
            let [at, out] = over.plane.0;
            let goes = [dot(x, out), dot(y, out)];
            let long = goes[0].hypot(goes[1]);
            if !over.folds || long < 1e-6 {
                return None;
            }
            let off = dot(std::array::from_fn(|i| at[i] - center[i]), out) / (long * long);
            let far = (far + off.abs() * long) / long;
            let end = |by: f64| OutlinePoint {
                at: [goes[0] * off - goes[1] * by, goes[1] * off + goes[0] * by],
                id: None,
                bend: 0.0,
            };
            Some(vec![end(-far), end(far), end(-far)])
        };
        self.all.iter().filter_map(line).collect()
    }

    /// The image of a part that a new step made, where `of` is.
    pub fn image(&self, part: &Anchor, of: &Anchor) -> Anchor {
        let (mut image, mut of, mut went) = (part.clone(), of.clone(), vec![]);
        for over in &self.all {
            let is = is_image(&of, &over.step) == Some(true);
            if is {
                of = over.plane.anchor(&of);
            }
            went.push((over, is));
        }
        for (over, _) in went.into_iter().rev().filter(|(_, is)| *is) {
            image = named(&over.plane.anchor(&image), |face| {
                face.copies.push(((&*over.step).into(), Which::Copy(1)));
            });
        }
        image
    }

    /// Where what stands here stands on the part itself: by what it hangs on, else by the side it is on. Gives whether left and right
    /// are the other way round there; `turn` then says so too, and is no turn any more.
    pub fn place(&self, at: &mut V3, turn: &mut Turn, on: &mut Option<Anchor>) -> bool {
        let mut mirrored = false;
        for over in &self.all {
            let is = match &*on {
                Some(on) => is_image(on, &over.step) == Some(true),
                None => over.folds && over.plane.is_behind(*at),
            };
            if is {
                *at = over.plane.point(*at);
                *turn = flipped(&flipped(turn).map(|way| over.plane.way(way)));
                *on = on.as_ref().map(|on| over.plane.anchor(on));
                mirrored = !mirrored;
            }
            let name = |on: &Anchor| named(on, |face| face.copies.retain(|(by, _)| **by != *over.step));
            *on = on.as_ref().map(name);
        }
        mirrored
    }

    /// Which of these mirrors show something at `own` of the part near to a place.
    fn near(&self, own: V3, mut near: V3) -> Vec<bool> {
        let far = |p: V3| (0..3).map(|i| (p[i] - own[i]).powi(2)).sum::<f64>();
        let mut all = vec![];
        for over in &self.all {
            let back = over.plane.point(near);
            let is = match over.folds {
                true => over.plane.is_behind(near),
                false => far(back) < far(near),
            };
            if is {
                near = back;
            }
            all.push(is);
        }
        all
    }

    /// Takes a step that was just put on an object to where it goes.
    pub fn put(&self, edit: &mut Edit, step: &Name, object: &Name) -> Result<()> {
        let Some(first) = self.all.last() else { return Ok(()) };
        let last = edit.object(object)?.node().cloned();
        let last = last.ok_or_else(|| anyhow!("{} has no shape", edit.label(object)))?;
        let scene = edit.state.scene.clone();
        let stays = |id: &Name| {
            let node = scene.nodes().get(id);
            node.is_some_and(|n| n.setting("keep_last") == Some(&true.into()))
        };
        let steps = Steps::of(&scene, &last);
        let (at, over) = steps.place(&first.step).ok_or_else(|| anyhow!("No mirror is there"))?;
        let before = &steps.chains[at].steps[..over];
        let kept = before.iter().rev().take_while(|id| stays(id) && !stays(step)).count();
        let mut why = None;
        for after in &before[(over - kept).saturating_sub(1)..] {
            match moved(&scene, &steps, std::slice::from_ref(step), after) {
                Ok((at, order)) => return move_to(edit, &steps, at, std::slice::from_ref(step), &order),
                Err(err) => why = Some(err),
            }
        }
        why.map_or(Ok(()), Err)
    }
}

/// How a mirrored part shows what stands on it, where the hand has it.
#[derive(Clone, Default)]
pub struct Image(Vec<Plane>);

impl Image {
    /// Where a part of this object is that a step of it made.
    pub fn of_part(scene: &Scene, time: Time, object: &str, part: &Anchor) -> Image {
        let Some(shape) = scene.objects().get(object).and_then(|o| o.node()) else {
            return Image::default();
        };
        let under = Under::at(scene, time, shape, std::slice::from_ref(part))
            .all
            .into_iter();
        let all = under.filter(|over| is_image(part, &over.step) == Some(true));
        Image(all.map(|over| over.plane).collect())
    }

    /// Of what stands at `own` on a step of the shape, near to `near`. Both are in the shape's space.
    pub(super) fn of(edit: &Edit, shape: &Name, step: &Name, own: V3, near: V3) -> Image {
        let under = Under::of(edit, shape, &[]);
        let steps = Steps::of(&edit.state.scene, shape);
        let place = |id: &Name| steps.place(id).filter(|(chain, _)| *chain == 0).map(|(_, at)| at);
        let after = |over: &Over| place(&over.step) > place(step);
        let under = Under {
            all: under.all.into_iter().filter(after).collect(),
        };
        let is = under.near(own, near);
        let all = under.all.into_iter().zip(is).filter(|(_, is)| *is);
        Image(all.map(|(over, _)| over.plane).collect())
    }

    pub fn point(&self, p: V3) -> V3 {
        self.0.iter().rev().fold(p, |p, plane| plane.point(p))
    }

    /// The same way on the part and in the image.
    pub fn way(&self, v: V3) -> V3 {
        self.0.iter().rev().fold(v, |v, plane| plane.way(v))
    }

    /// Whether left and right are the other way round.
    pub fn turns_around(&self) -> bool {
        self.0.len() % 2 == 1
    }

    /// A way in the image, as it is on the part.
    pub fn back(&self, v: V3) -> V3 {
        self.0.iter().fold(v, |v, plane| plane.way(v))
    }
}

/// Which step of the shape itself has made this, or has it from something that goes into it.
fn holder(steps: &Steps, by: &str) -> Option<usize> {
    let by = by.split('/').next().unwrap_or(by);
    let mut row = steps.rows.iter().find(|r| *r.id == *by)?;
    while let Some(into) = &row.into {
        row = steps.rows.iter().find(|r| r.id == *into)?;
    }
    steps.chains[0].steps.iter().position(|s| *s == row.id)
}

/// For commands that make such a step.
pub(super) fn one_side() -> Setting {
    switch(
        "one_side",
        "This Side Only",
        "On a mirrored part only the side where it is made gets it. Off: both sides do",
    )
}

/// The steps a mirror can be before or after: those that are about a place.
const PLACED: [&str; 6] = [
    "cut",
    "hardware",
    super::kit::KIND,
    "extrude_faces",
    "move_faces",
    "field_edge_bevel",
];

/// What made the faces that are picked, else the steps that are.
fn meant(state: &State) -> Vec<Name> {
    let placed = |n: &Name| state.scene.nodes().get(n).is_some_and(|n| PLACED.contains(&&*n.kind));
    let mut all = vec![];
    for part in state.parts.iter() {
        let by = Name::from(&*part.handle.of[part.on].by);
        if placed(&by) && !all.contains(&by) {
            all.push(by);
        }
    }
    if all.is_empty() {
        all.extend(state.nodes.iter().filter(|n| placed(n)).cloned());
    }
    all
}

fn with_meant(edit: &Edit, args: &Args) -> Args {
    let mut args = args.clone();
    let all = meant(&edit.state);
    if args.0.get("nodes").is_none_or(|v| *v == Value::Null) && !all.is_empty() {
        args.0
            .set("nodes", Value::List(all.into_iter().map(Value::Text).collect()));
    }
    args
}

pub(super) fn list() -> Vec<Command> {
    let object = || {
        let help = "Whose steps they are; the active one when left out";
        maybe(text("object", "Object", help))
    };
    let sides = |id, name, help, words, run| Command {
        words,
        inputs: vec![nodes(), object()],
        refuses: |s| match meant(s).is_empty() {
            false => None,
            true => PICKED(s).or(Some("Pick a cut first, or something else that was made on a face")),
        },
        long: true,
        ..plain(id, name, ("Steps", 1), help, Run::Change(run))
    };
    let setting = |id: &str| {
        let own = kind(MIRROR).expect("it is in the list");
        own.setting(id).expect("it has one").clone()
    };
    vec![
        Command {
            words: "symmetry symmetrize symmetrise half bisect reflect modifier live both sides",
            inputs: vec![
                objects(),
                one_of(
                    "axis",
                    "Axis",
                    "Which way the plane faces, of the object's own axes",
                    &["X", "Y", "Z"],
                ),
                one_of(
                    "across",
                    "Across",
                    "Where the plane is. origin: through the object's origin. middle: through the middle of the part. cursor: through \
                     the 3D cursor. face: on the face that is picked, which it goes along with. object: through the middle of the other \
                     object that is picked, which it goes along with",
                    &["origin", "middle", "cursor", "face", "object"],
                ),
                setting("flip"),
                setting("whole"),
                setting("blend"),
                new(),
            ],
            refuses: super::PICKED,
            long: true,
            ..plain(
                "mirror_part",
                "Mirror the Part...",
                ("Object", 4),
                "Keep one half of the part and show it on the other side too. It stays so: what is cut or pulled later, on either side, \
                 is on both",
                Run::Change(mirror),
            )
        },
        Command {
            inputs: vec![
                text(
                    "node",
                    "Mirror",
                    "The step that mirrors the part; the picked one when left out",
                ),
                Setting {
                    unit: "m".into(),
                    ..super::number("by", "By", "How far the plane goes, the way it faces", 0.0)
                },
            ],
            refuses: |s| match s.nodes.iter().any(|n| is_mirror(&s.scene, n)) {
                true => None,
                false => PICKED(s).or(Some("Pick a mirror in the list of steps first")),
            },
            words: "symmetry center shift plane",
            long: true,
            ..plain(
                "move_mirror",
                "Move the Mirror",
                ("Steps", 1),
                "Move the plane that a part is mirrored across. In the view: drag the arrow in its middle",
                Run::Change(shift),
            )
        },
        sides(
            "one_side_only",
            "Only on This Side",
            "Do a step after the mirror, so only one side of the part has it: the side whose face is picked, else the half that was made",
            "mirror symmetry uneven asymmetric detail",
            for_one_side,
        ),
        sides(
            "on_both_sides",
            "On Both Sides",
            "Do a step before the mirror, so both sides of the part have it",
            "mirror symmetry",
            for_both_sides,
        ),
    ]
}

fn mirror(edit: &mut Edit, args: &Args) -> Result<()> {
    let across = args.text("across");
    let mut all = args.objects(&edit.state)?;
    let axis = ["X", "Y", "Z"]
        .iter()
        .position(|a| *a == args.text("axis"))
        .unwrap_or(0);
    let mut face = None;
    let mut other = None;
    match across {
        "face" => {
            let is_face = |p: &&Anchor| p.handle.kind == HandleKind::Face;
            let on = edit.state.parts.iter().find(is_face).cloned();
            let on = on.ok_or_else(|| anyhow!("Pick the face first: with the Shape tool (Tab) a click picks one"))?;
            all = vec![
                on.object
                    .clone()
                    .or(edit.state.active.clone())
                    .ok_or_else(|| anyhow!("No object is active"))?,
            ];
            face = Some(on);
        }
        "object" => {
            // the active one is what the others are mirrored across, as the last that was picked
            let last = edit.state.active.clone().filter(|a| all.contains(a) && all.len() > 1);
            let last = last.ok_or_else(|| anyhow!("Pick the part, and then the object it is mirrored across"))?;
            ensure!(
                edit.object(&last)?.node().is_some(),
                "{} has no shape",
                edit.label(&last)
            );
            all.retain(|o| *o != last);
            other = Some(last);
        }
        _ => {}
    }
    let (mut made, mut done): (Vec<Name>, Vec<Name>) = (vec![], vec![]);
    for object in &all {
        let Some(shape) = edit.object(object)?.node().cloned() else {
            ensure!(all.len() > 1, "{} has no shape", edit.label(object));
            continue;
        };
        if done.contains(&shape) {
            continue;
        }
        let mut one = Map::default();
        one.set("axis", ["x", "y", "z"][axis].into());
        for id in ["flip", "whole", "blend"] {
            if let Some(value) = args.0.get(id) {
                one.set(id, value.clone());
            }
        }
        let size = match args.0.get("blend").and_then(Value::number) {
            Some(x) if x > 0.0 => super::cut::even_size(edit, object)?,
            _ => 1.0,
        };
        one.set("blend", (args.number("blend") / size).into());
        let center: V3 = match across {
            "middle" => {
                let bounds = edit.state.scene.bounds(&shape);
                let (low, high) = bounds.ok_or_else(|| anyhow!("{} isn't worked out yet", edit.label(object)))?;
                std::array::from_fn(|i| 0.5 * (low[i] + high[i]))
            }
            "cursor" => {
                let back = edit.world(object).back();
                let back = back.ok_or_else(|| anyhow!("The scale of {} is zero", edit.label(object)))?;
                back.point(edit.state.scene.cursor().unwrap_or_default().0)
            }
            "face" => {
                let on = face.as_ref().expect("it was looked for");
                let axes = on.axes.zip(on.out).and_then(|(axes, out)| face_axes(axes, out));
                let axes = axes.ok_or_else(|| anyhow!("That face has no direction"))?;
                // what is kept is the side the part is on
                one.set("axis", "z".into());
                one.set("rotation", Rotation::of(&flipped(&axes)).into());
                one.set("flip", (!args.is("flip")).into());
                let on = Anchor {
                    object: None,
                    ..on.clone()
                };
                one.set("on", Value::List([on.write()].into()));
                on.at
            }
            "object" => [0.0; 3],
            _ => edit.object(object)?.transform().origin,
        };
        one.set("center", center.into());
        let [x, y] = edit.place(&shape);
        let node = edit.add_node(MIRROR, [x + STEP, y])?;
        let mut step = edit.node(&node)?;
        one.iter().for_each(|(name, value)| step.set(name, value.clone()));
        edit.put_node(&node, step);
        put_on(edit, object, &node, &node)?;
        if let Some(other) = &other {
            let of = edit.add_node("object_shape", [x, y + STEP])?;
            edit.set(&of, "object", Value::Text(other.clone()))?;
            edit.set(&of, "from", Value::Text(object.clone()))?;
            edit.connect(&of, "field", &node, "across")?;
        }
        done.push(node.clone());
        made.push(node);
    }
    ensure!(!made.is_empty(), "Nothing that is picked has a shape");
    edit.state.parts = [].into();
    edit.state.nodes = made.into();
    Ok(())
}

/// Where the plane of a mirror is in the world.
pub struct MirrorPlane {
    pub step: Name,
    pub object: Name,
    pub at: V3,
    /// Toward the half that is kept.
    pub out: V3,
}

/// That of the picked step, when it is a mirror of the active object.
pub fn mirror_plane(state: &State, time: Time) -> Option<MirrorPlane> {
    let (scene, step) = (&state.scene, state.nodes.last()?);
    if !is_mirror(scene, step) || scene.nodes().get(step)?.muted() {
        return None;
    }
    let object = state.active.clone()?;
    let last = scene.objects().get(&object)?.node()?;
    Steps::of(scene, last).place(step).filter(|(chain, _)| *chain == 0)?;
    let [at, out] = footing(scene, step, time).mirror(step)?;
    let edit = Edit::new(state.clone());
    let world = edit.world(&object);
    Some(MirrorPlane {
        step: step.clone(),
        at: world.point(at),
        out: unit(world.way(out))?,
        object,
    })
}

fn shift(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = Some(args.text("node")).filter(|t| !t.is_empty()).map(Name::from);
    let scene = edit.state.scene.clone();
    let step = given
        .or_else(|| edit.state.nodes.iter().find(|n| is_mirror(&scene, n)).cloned())
        .filter(|n| is_mirror(&scene, n))
        .ok_or_else(|| anyhow!("Pick a mirror in the list of steps first"))?;
    // by its own numbers: what it hangs on can have gone elsewhere since
    let mut node = edit.node(&step)?;
    let numbers = |id| node.setting(id).and_then(Value::numbers::<3>).unwrap_or_default();
    let axis = node.setting("axis").and_then(Value::text).unwrap_or("x");
    let axis = ["x", "y", "z"].iter().position(|a| *a == axis).unwrap_or(0);
    let way = flipped(&turned(numbers("rotation")))[axis];
    let sign = if node.setting("flip") == Some(&true.into()) {
        -1.0
    } else {
        1.0
    };
    let shows = |o: &&Name| {
        let last = scene.objects().get(o).and_then(|o| o.node());
        last.is_some_and(|last| Steps::of(&scene, last).has(&step))
    };
    let all = scene.objects().iter().map(|(id, _)| id);
    let object = edit.state.active.as_ref().into_iter().chain(all).find(shows).cloned();
    let size = object.map_or(Ok(1.0), |o| super::cut::even_size(edit, &o))?;
    let center = numbers("center");
    let by = sign * args.number("by") / size;
    let center: V3 = std::array::from_fn(|i| center[i] + by * way[i]);
    node.set("center", center.into());
    edit.put_node(&step, node);
    edit.state.nodes = [step].into();
    Ok(())
}

/// The mirrors among the steps of a shape, by their places.
fn mirrors_in(scene: &Scene, chain: &[Name]) -> Vec<usize> {
    let is = |id: &Name| scene.nodes().get(id).is_some_and(|n| *n.kind == *MIRROR && !n.muted());
    (0..chain.len()).filter(|i| is(&chain[*i])).collect()
}

fn for_one_side(edit: &mut Edit, args: &Args) -> Result<()> {
    let args = &with_meant(edit, args);
    let (_, steps) = home(edit, args)?;
    let scene = edit.state.scene.clone();
    let nodes = in_order(&scene, &steps, &args.nodes(&edit.state)?)?;
    let chain = steps.chains[0].steps.clone();
    let place = |id: &Name| chain.iter().position(|s| s == id);
    let first = place(&nodes[0]).ok_or_else(|| anyhow!("{} goes into another step", scene.title(&nodes[0])))?;
    // as far as the last one that nothing but such steps lie before
    let passes = |id: &Name| {
        let kind = scene.nodes().get(id).map(|n| n.kind.clone());
        kind.is_some_and(|k| *k == *MIRROR || PASSED.contains(&&*k))
    };
    let until = first + chain[first..].iter().take_while(|id| passes(id)).count();
    let mirrors: Vec<usize> = mirrors_in(&scene, &chain[..until])
        .into_iter()
        .filter(|i| *i > first)
        .collect();
    let Some(last) = mirrors.last() else {
        bail!(
            "No mirror comes after {}, so it is on one side already",
            scene.title(&nodes[0])
        );
    };
    let planes: Vec<(Name, Plane)> = mirrors
        .iter()
        .filter_map(|i| {
            Some((
                chain[*i].clone(),
                Plane(footing(&scene, &chain[*i], edit.time()).mirror(&chain[*i])?),
            ))
        })
        .collect();
    for id in &nodes {
        // on the side where a face of it is picked
        let own = edit
            .state
            .parts
            .iter()
            .find(|p| p.handle.of.iter().any(|f| *f.by == **id))
            .cloned();
        let Some(own) = own else { continue };
        for (mirror, plane) in &planes {
            if is_image(&own, mirror) == Some(true) {
                let mut node = edit.node(id)?;
                reflect(&mut node, plane, |part| {
                    named(&part, |f| f.copies.push(((&**mirror).into(), Which::Copy(1))))
                })?;
                edit.put_node(id, node);
            }
        }
    }
    let after = chain[*last].clone();
    let steps = Steps::of(&edit.state.scene, chain.last().expect("it has steps"));
    let (at, order) = moved(&edit.state.scene, &steps, &nodes, &after)?;
    move_to(edit, &steps, at, &nodes, &order)?;
    edit.state.parts = [].into();
    edit.state.nodes = nodes.into();
    Ok(())
}

fn for_both_sides(edit: &mut Edit, args: &Args) -> Result<()> {
    let args = &with_meant(edit, args);
    let (mut last, steps) = home(edit, args)?;
    let scene = edit.state.scene.clone();
    let nodes = in_order(&scene, &steps, &args.nodes(&edit.state)?)?;
    let object = scene.objects_of(&last).next().cloned();
    let object = object.ok_or_else(|| anyhow!("No object shows {}", scene.title(&nodes[0])))?;
    let mut any = false;
    for id in &nodes {
        let steps = Steps::of(&edit.state.scene, &last);
        let chain = &steps.chains[0].steps;
        let Some(at) = chain.iter().position(|s| s == id).filter(|at| *at > 0) else {
            continue;
        };
        let mut node = edit.node(id)?;
        let under = Under::of(edit, &chain[at - 1], &parts_of(&node));
        if under.all.is_empty() {
            continue;
        }
        let at = node.setting("center").and_then(Value::numbers::<3>).unwrap_or_default();
        let mut on = parts_of(&node).into_iter().next();
        for over in &under.all {
            let is = match &on {
                Some(on) => is_image(on, &over.step) == Some(true),
                None => over.folds && over.plane.is_behind(at),
            };
            let short = |part: Anchor| named(&part, |f| f.copies.retain(|(by, _)| **by != *over.step));
            match is {
                true => reflect(&mut node, &over.plane, short)?,
                false => each_part(&mut node, |part| Some(short(part))),
            }
            on = parts_of(&node).into_iter().next();
        }
        edit.put_node(id, node);
        under.put(edit, id, &object)?;
        // the last step of the shape may be another one now
        last = edit.object(&object)?.node().cloned().unwrap_or(last);
        any = true;
    }
    ensure!(
        any,
        "{} is on both sides already, or hangs on what only one side has",
        scene.title(&nodes[0])
    );
    edit.state.parts = [].into();
    edit.state.nodes = nodes.into();
    Ok(())
}

/// The parts that a step says it hangs on or is about.
fn parts_of(node: &Node) -> Vec<Anchor> {
    let all = ["on", "faces", "edges", "up_to"]
        .iter()
        .filter_map(|id| node.setting(id)?.list());
    all.flatten().filter_map(|part| Anchor::read(part).ok()).collect()
}

fn each_part(node: &mut Node, change: impl Fn(Anchor) -> Option<Anchor>) {
    for id in ["on", "faces", "edges", "up_to"] {
        let Some(all) = node.setting(id).and_then(Value::list) else {
            continue;
        };
        let new = |part: &Value| {
            let new = Anchor::read(part).ok().and_then(&change).map(|p| p.write());
            new.unwrap_or_else(|| part.clone())
        };
        let all: Vec<Value> = all.iter().map(new).collect();
        if !all.is_empty() {
            node.set(id, Value::List(all.into()));
        }
    }
}

/// Makes a step the mirror image of itself. `name` gives the parts it hangs on their names there.
fn reflect(node: &mut Node, plane: &Plane, name: impl Fn(Anchor) -> Anchor) -> Result<()> {
    each_part(node, |part| Some(name(plane.anchor(&part))));
    if let Some(at) = node.setting("center").and_then(Value::numbers::<3>) {
        let turn = turned(
            node.setting("rotation")
                .and_then(Value::numbers::<3>)
                .unwrap_or_default(),
        );
        let mut ways = flipped(&turn).map(|way| plane.way(way));
        ways[0] = ways[0].map(|x| -x);
        node.set("center", plane.point(at).into());
        node.set("rotation", Rotation::of(&flipped(&ways)).into());
    }
    if let Some(at) = node.setting("mirror_at").and_then(Value::numbers::<3>) {
        node.set("mirror_at", plane.point(at).into());
    }
    let all: Vec<(Name, Value)> = match &*node.kind {
        "move_faces" => vec![("tilt_x".into(), other_way(node.setting("tilt_x")))],
        super::kit::KIND => vec![
            ("turn".into(), other_way(node.setting("turn"))),
            ("mirror".into(), (node.setting("mirror") != Some(&true.into())).into()),
        ],
        _ => {
            let own = ["points", "places", "turn", "off", "wedge_side"];
            let own = own.into_iter().filter_map(|id| Some((id, node.setting(id)?)));
            own.map(|(id, value)| Ok((id.into(), across(id, value)?)))
                .collect::<Result<_>>()?
        }
    };
    all.into_iter().for_each(|(id, value)| node.set(&id, value));
    Ok(())
}

fn other_way(value: Option<&Value>) -> Value {
    (-value.and_then(Value::number).unwrap_or_default()).into()
}

/// A setting of an outline on a face, when its X goes the other way.
pub(super) fn across(id: &str, value: &Value) -> Result<Value> {
    Ok(match id {
        "turn" => other_way(Some(value)),
        "off" => {
            let [x, y]: [f64; 2] = value.numbers().unwrap_or_default();
            [-x, y].into()
        }
        "wedge_side" => match value.text() {
            Some("+x") => "-x".into(),
            Some("-x") => "+x".into(),
            _ => value.clone(),
        },
        "places" if value.text().is_some_and(|t| !t.trim().is_empty()) => {
            super::hardware::mirrored(value.text().unwrap_or_default())?
        }
        "points" if value.text().is_some_and(|t| !t.trim().is_empty()) => {
            let lines = read_lines(value.text().unwrap_or_default());
            let mut lines = lines.ok_or_else(|| anyhow!("The points of the outline can't be read"))?;
            for point in lines.iter_mut().flatten() {
                (point.at[0], point.bend) = (-point.at[0], -point.bend);
            }
            write_outline(&lines).write_short().as_str().into()
        }
        _ => value.clone(),
    })
}
