// SPDX-License-Identifier: GPL-3.0-or-later
//! Kit pieces: keeping parts one made, and putting them on faces, where each is one step that can be changed afterwards.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_field::{Gauge, HandleKind, Shape};
use orrastra_nodes::Anchor;
use orrastra_scene::{Matrix, Name, Object, Scene, Setting, V3, Value, kind, turned};

use super::nodes::STEP;
use super::objects::{delete_unused, solid};
use super::steps::put_on;
use super::{Args, Command, PICKED, Run, groups, new, nodes, objects, one_of, plain, switch, text, three, tied};
use crate::{Desk, Edit, State, Urgency, kit, lock};

/// The type of the step that puts one on a face.
pub(super) const KIND: &str = "kit_piece";
const NONE: &str = "Pick a kit piece first: with Kit Piece in the hand, click one that is on a part";
/// What of a piece joins and what cuts: an input of the step, and what its asset calls that.
pub(super) const ROLES: [&str; 2] = ["joins", "cuts"];

/// What can be said about one anywhere: not where it is.
fn looks() -> impl Iterator<Item = &'static Setting> {
    let place = ["center", "rotation", "on", "stays"];
    let own = kind(KIND).expect("it is in the list");
    own.settings.iter().filter(move |s| !place.contains(&&*s.id))
}

pub(super) fn list() -> Vec<Command> {
    let on = Setting {
        help: "The face it is on, as app.get_parts() gives it: it goes along with it. With none it stays".into(),
        ..kind(KIND).and_then(|k| k.setting("on")).expect("it has one").clone()
    };
    let piece = || text("piece", "Piece", "The text of its file");
    let called = || text("called", "Name", "What its step is called");
    let keep = Command {
        words: "insert plug library asset kitbash kitops meshmachine save greeble author",
        inputs: vec![
            objects(),
            text("name", "Name", "What it is called in the box of kit pieces"),
            one_of(
                "does",
                "It",
                "by itself: what is not in renders cuts, as what Cut with Objects cuts with, and the rest joins. Or all of it does the same",
                &["by itself", "joins", "cuts"],
            ),
            switch("replace", "Replace", "Write over the one that has this name already"),
        ],
        refuses: PICKED,
        ..plain(
            "keep_kit_piece",
            "Keep as Kit Piece...",
            ("Object", 4),
            "Keep what is picked, to put it on any face of any scene with a click. With a flat face of it picked it sits on that face, else on its \
             bottom; what only cuts begins at its top",
            Run::Outside(keep),
        )
    };
    let puts = Command {
        words: "insert plug kitbash kitops meshmachine place drop greeble",
        inputs: [objects()]
            .into_iter()
            .chain([
                three("location", "Location", "m", 10.0),
                three("rotation", "Rotation", "°", 180.0),
                on,
                super::mirrored::one_side(),
                piece(),
                called(),
            ])
            .chain(looks().cloned())
            .chain([new()])
            .collect(),
        refuses: PICKED,
        ..plain(
            "put_kit_piece",
            "Put a Kit Piece on a Face...",
            ("Object", 4),
            "Put a piece that was kept on a face. It stays one step: size, turn and depth can be changed there",
            Run::Change(put),
        )
    };
    let swaps = Command {
        words: "replace insert exchange kitops",
        inputs: vec![nodes(), piece(), called(), new()],
        refuses: |s| s.kit_pieces().next().is_none().then_some(NONE),
        ..plain(
            "swap_kit_piece",
            "Swap a Kit Piece...",
            ("Object", 4),
            "Put another piece in the place of the picked ones, as large, turned and deep as those",
            Run::Change(swap),
        )
    };
    let shows = Command {
        words: "insert library asset browser kitbash kitops meshmachine plug greeble find",
        ..plain(
            "show_kit",
            "Kit Pieces...",
            ("Object", 4),
            "All parts you kept, with pictures. Click one, then the face it goes on",
            Run::Window(|l, _| l.boxed = Some("kit")),
        )
    };
    let removes = Command {
        words: "delete insert library",
        inputs: vec![text("name", "Name", "One of those that were kept")],
        ..plain(
            "forget_kit_piece",
            "Remove a Kit Piece...",
            ("Object", 4),
            "Take a kept piece out of the box. What was made with it stays, and its file goes into a folder beside the others",
            Run::Outside(|desk, _, args| {
                let name = args.text("name").trim().to_owned();
                desk.quietly(move |desk| {
                    let home = desk.home().context("There is no folder for your own things")?;
                    let to = home.take_from_kit(&name)?;
                    desk.tell(&format!("{name} is in {} now", to.display()), false);
                    Ok(())
                });
                Ok(())
            }),
        )
    };
    vec![shows, keep, puts, swaps, removes]
}

impl State {
    /// The picked steps that are kit pieces on a face.
    pub fn kit_pieces(&self) -> impl Iterator<Item = &Name> {
        let is = |n: &&Name| self.scene.nodes().get(n).is_some_and(|n| *n.kind == *KIND);
        self.nodes.iter().filter(is)
    }
}

// Keeping one

/// One of the objects that are kept: its shape now, and where it stands.
struct Part {
    id: Name,
    shape: Arc<Shape>,
    place: Matrix,
    cuts: bool,
}

fn keep(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let home = desk.home().context("There is no folder for your own things")?;
    let (name, replace) = (args.text("name").trim().to_owned(), args.is("replace"));
    let all = args.objects(state)?;
    let state = State {
        picked: all.clone().into(),
        ..state.clone()
    };
    let mut parts = vec![];
    for (id, shape, place) in super::parts::shapes(desk, &state)? {
        let object = state.scene.objects().get(&id).context("It is gone")?;
        let cuts = match args.text("does") {
            "joins" => false,
            "cuts" => true,
            _ => !state.scene.shows(object, "render"),
        };
        parts.push(Part { id, shape, place, cuts });
    }
    for id in &all {
        let has = parts.iter().any(|p| p.id == *id);
        ensure!(
            has,
            "{} is no solid, so it can't be in a kit piece",
            state.scene.label(id)
        );
    }
    ensure!(!parts.is_empty(), "Pick what it is made of first");
    let is_face = |p: &&Anchor| p.handle.kind == HandleKind::Face && p.object.as_ref().is_some_and(|o| all.contains(o));
    let face = state.parts.iter().rev().find(is_face).cloned();
    let (nets, tell) = (desk.nets().clone(), desk.clone());
    let work = move |job: &Arc<crate::Job>| {
        let seat = match &face {
            Some(face) => on_face(&nets, job, &parts, face)?,
            None => on_end(&parts)?,
        };
        let seen = seat
            .back()
            .ok_or_else(|| anyhow!("It is too small to stand on a face"))?;
        let (scene, without) = scene_of(&state, &parts, &seen)?;
        let shapes = |cuts: bool| {
            let all = parts.iter().filter(move |p| p.cuts == cuts);
            all.map(|p| kit::placed(&p.shape, &seen.of(&p.place)))
                .collect::<Vec<_>>()
        };
        let picture = kit::picture(shapes(false), shapes(true), || job.check())?;
        home.keep_in_kit(&name, &scene, &picture, replace)?;
        Ok((name, without))
    };
    desk.jobs()
        .start("", "Keeping a kit piece", Urgency::Hand, work, move |did| match did {
            Ok((name, without)) => tell.tell(&format!("{name} is among your kit pieces{without}"), false),
            Err(why) => tell.tell(&format!("{why:#}"), true),
        });
    Ok(())
}

/// The seat of a piece on the face that was picked, in the world: what joins sits on it, and what cuts begins there.
fn on_face(nets: &crate::picks::Nets, job: &Arc<crate::Job>, parts: &[Part], face: &Anchor) -> Result<Matrix> {
    let part = parts.iter().find(|p| Some(&p.id) == face.object.as_ref());
    let part = part.context("The picked face is of something else")?;
    let known = nets.of(&part.shape, job)?;
    let at = known.which(&face.handle, face.rest);
    let outline = known.net.outline(at, 1e-6, |p| part.place.point(p));
    let outline = outline.context("It can't sit on a round face. Pick a flat one, or none")?;
    let [middle, right, up, out] = outline.plane;
    let [low, high] = orrastra_field::outline::bounds(&outline.lines.concat());
    let [x, y] = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
    // what joins looks into the part with this face, so it is seen from behind: one way is turned over
    let side = if part.cuts { 1.0 } else { -1.0 };
    Ok(Matrix {
        turn: std::array::from_fn(|i| [side * right[i], up[i], side * out[i]]),
        at: std::array::from_fn(|i| middle[i] + x * right[i] + y * up[i]),
    })
}

/// The same where none was picked: the middle of its bottom, or of its top when all of it cuts.
fn on_end(parts: &[Part]) -> Result<Matrix> {
    let joins = parts.iter().any(|p| !p.cuts);
    let all = parts.iter().filter(|p| p.cuts != joins);
    let boxes = all.map(|p| Gauge::new(&kit::placed(&p.shape, &p.place)).tight());
    let (low, high) = boxes.fold(([f64::MAX; 3], [f64::MIN; 3]), |(a, b), [low, high]| {
        (
            std::array::from_fn(|i| a[i].min(low[i])),
            std::array::from_fn(|i| b[i].max(high[i])),
        )
    });
    ensure!(
        low.iter().chain(&high).all(|x| x.is_finite()),
        "It has no end, so it can't be a kit piece"
    );
    Ok(Matrix::moved([
        0.5 * (low[0] + high[0]),
        0.5 * (low[1] + high[1]),
        if joins { low[2] } else { high[2] },
    ]))
}

/// A scene of these alone, as seen from the seat. And what could not come with them, in words.
fn scene_of(state: &State, parts: &[Part], seen: &Matrix) -> Result<(Scene, String)> {
    let mut edit = Edit::new(state.clone());
    edit.begin(&orrastra_scene::new_id(super::chance()))?;
    let ids: Vec<Name> = parts.iter().map(|p| p.id.clone()).collect();
    tied::untie(&mut edit, &ids)?;
    let mut bare = false;
    for part in parts {
        let was = edit.object(&part.id)?;
        bare |= was.paint().is_some();
        let label = edit.label(&part.id);
        let (node, out) = solid(&edit, &part.id)?;
        let (node, _) = super::places::put_step(&mut edit, &node, &out, &seen.of(&part.place), &label)?;
        let mut object = Object::new(&label, Some(&node));
        if let Some(material) = was.material() {
            object.set("material", Value::Text(material.clone()));
        }
        if part.cuts {
            object.set("shown_as", "BOUNDS".into());
            object.set("render", false.into());
        }
        edit.put_object(&part.id, object);
    }
    let scene = edit.state.scene.piece(&ids, &[], &[]);
    let mut without = vec![];
    if !scene.left_out().is_empty() {
        without.push("what was sculpted");
    }
    if bare {
        without.push("its paint");
    }
    let without = match without.is_empty() {
        true => String::new(),
        false => format!(
            ". It came without {}, which can't be kept in one yet",
            without.join(" and ")
        ),
    };
    Ok((scene, without))
}

// Putting one on a face

/// The nodes of a piece as one node of a type of its own, in a scene of its own: so each that is put on a face has faces with names of
/// its own. The last one stays, for while it is moved by hand it is put on a face for each picture.
fn as_node(piece: &Name, called: &str) -> Result<(Arc<Scene>, Name)> {
    type Kept = (Name, String, Arc<Scene>, Name);
    static LAST: Mutex<Option<Kept>> = Mutex::new(None);
    if let Some((text, name, scene, node)) = &*lock(&LAST)
        && *text == *piece
        && name == called
    {
        return Ok((scene.clone(), node.clone()));
    }
    ensure!(!piece.is_empty(), "No kit piece was chosen");
    let Ok(scene) = Scene::read(piece) else {
        bail!("This is no kit piece of Orrastra");
    };
    let mut edit = Edit::new(State {
        scene,
        ..State::default()
    });
    // ids in there are the same each time, so a piece is known again as one that the scene has already
    let sum = orrastra_store::Sum::of(format!("{called}\n{piece}").as_bytes());
    let first = u128::from_le_bytes(std::array::from_fn(|i| sum.0[i]));
    edit.begin(&orrastra_scene::new_id(first))?;
    let all = edit.state.scene.objects().in_order().into_iter();
    let all: Vec<Name> = all
        .filter(|(_, o)| o.node().is_some())
        .map(|(id, _)| id.clone())
        .collect();
    // what others are cut with is in those already
    let cutters = tied::cutters_of(&edit.state.scene, &all);
    let all: Vec<Name> = all.into_iter().filter(|id| !cutters.contains(id)).collect();
    tied::untie(&mut edit, &all)?;
    let mut roles = [vec![], vec![]];
    for id in &all {
        let object = edit.object(id)?;
        let (mut node, mut out) = solid(&edit, id)?;
        if let Some(material) = object.material() {
            let [x, y] = edit.place(&node);
            let step = edit.add_node("field_material", [x + STEP, y])?;
            edit.set(&step, "material", Value::Text(material.clone()))?;
            edit.connect(&node, &out, &step, "field")?;
            (node, out) = (step, "field".into());
        }
        let label = edit.label(id);
        let way = edit.world(id);
        let cuts = !edit.state.scene.shows(&object, "render");
        roles[usize::from(cuts)].push(super::places::put_step(&mut edit, &node, &out, &way, &label)?);
    }
    let all: Vec<Name> = edit.state.scene.objects().iter().map(|(id, _)| id.clone()).collect();
    all.iter().for_each(|id| edit.remove_object(id));
    let mut ends = vec![];
    for (role, all) in ROLES.into_iter().zip(roles) {
        for (node, out) in tied::as_one(&mut edit, all)? {
            ends.push((role, node, out));
        }
    }
    ensure!(!ends.is_empty(), "There is no solid in this kit piece");
    let asset = edit.id()?;
    let sum: String = sum.0[..8].iter().map(|b| format!("{b:02x}")).collect();
    groups::into_asset(&mut edit, &ends, &format!("kit_{sum}"), called, &asset)?;
    let scene = Arc::new(edit.state.scene.piece(&[], std::slice::from_ref(&asset), &[]));
    *lock(&LAST) = Some((piece.clone(), called.to_owned(), scene.clone(), asset.clone()));
    Ok((scene, asset))
}

/// Wires a piece into a step, which takes its name.
fn fill(edit: &mut Edit, step: &Name, args: &Args) -> Result<()> {
    let called = Some(args.text("called").trim())
        .filter(|c| !c.is_empty())
        .unwrap_or("Kit Piece");
    let piece = args
        .0
        .get("piece")
        .and_then(Value::text)
        .map(Name::from)
        .unwrap_or_default();
    let (scene, asset) = as_node(&piece, called)?;
    let [x, y] = edit.place(step);
    let new = super::bring::put(edit, &scene, Some([x - STEP, y + 140.0]))?;
    let asset = &new[&asset];
    let gives = edit.state.scene.kind(&edit.node(asset)?).context("It can't be read")?;
    for role in ROLES {
        if gives.outputs.iter().any(|o| *o.id == *role) {
            edit.connect(asset, role, step, role)?;
        }
    }
    let group = crate::graph::group_of(&edit.state.scene, step);
    edit.put_into(asset, group.as_ref())?;
    let mut inside = edit.node(asset)?;
    inside.put("label", format!("{called}: Inside").as_str().into());
    edit.put_node(asset, inside);
    let mut node = edit.node(step)?;
    node.put("label", called.into());
    edit.put_node(step, node);
    Ok(())
}

fn put(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = args.0.get("on").and_then(Value::list).and_then(<[_]>::first);
    let on = on.map(Anchor::read).transpose()?;
    let object = match on.as_ref().and_then(|a| a.object.clone()) {
        Some(object) => object,
        None => args
            .objects(&edit.state)?
            .first()
            .cloned()
            .context("Pick the object it goes on")?,
    };
    let picked = edit.state.clone();
    let shape = edit.object(&object)?.node().cloned();
    let shape = shape.ok_or_else(|| anyhow!("{} has no shape", edit.label(&object)))?;
    let (at, turn): (V3, _) = (args.three("location"), turned(args.three("rotation")));
    let super::cut::Stands { all, size, side, under } =
        super::cut::stands(edit, &object, at, &turn, on.as_ref(), args.is("one_side"))?;
    let [x, y] = edit.place(&shape);
    let node = edit.add_node(KIND, [x + STEP, y])?;
    let mut one = edit.node(&node)?;
    for setting in looks() {
        let Some(value) = args.0.get(&setting.id) else { continue };
        let number = value.number().unwrap_or_default();
        let value = match &*setting.id {
            // it is as large in the world as its numbers say
            "scale" | "lift" | "bevel" => (number / size).into(),
            "turn" => (side * number).into(),
            "mirror" if side < 0.0 => (*value != true.into()).into(),
            _ => value.clone(),
        };
        one.set(&setting.id, value);
    }
    all.iter().for_each(|(name, value)| one.set(name, value.clone()));
    edit.put_node(&node, one);
    put_on(edit, &object, &node, &node)?;
    under.put(edit, &node, &object)?;
    fill(edit, &node, args)?;
    super::steps::name_apart(edit, &node, &HashSet::from([node.clone()]))?;
    edit.pick(picked.picked.to_vec());
    edit.state.nodes = [node].into();
    Ok(())
}

fn swap(edit: &mut Edit, args: &Args) -> Result<()> {
    let steps: Vec<Name> = match args.given("nodes")? {
        Some(all) => all,
        None => edit.state.kit_pieces().cloned().collect(),
    };
    ensure!(!steps.is_empty(), NONE);
    for step in &steps {
        let title = edit.state.scene.title(step);
        ensure!(*edit.node(step)?.kind == *KIND, "{title} is no kit piece");
        let of_piece = |into: &str| ROLES.contains(&into);
        let had = edit.state.scene.wires_in(step).filter(|w| of_piece(&w.into));
        let had: Vec<Name> = had.map(|w| w.from.clone()).collect();
        edit.wires_into(step, |all| all.retain(|w| !of_piece(&w.into)));
        had.into_iter().for_each(|node| delete_unused(edit, node));
        fill(edit, step, args)?;
        super::steps::name_apart(edit, step, &HashSet::from([step.clone()]))?;
    }
    edit.state.nodes = steps.into();
    Ok(())
}
