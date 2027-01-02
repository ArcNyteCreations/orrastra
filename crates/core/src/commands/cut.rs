// SPDX-License-Identifier: GPL-3.0-or-later
//! Cutting an outline into shapes, or putting one on. What is given is in the world. Each object it reaches gets a step of its own
//! for it, which stays changeable and goes along with the face it was drawn on.

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_field::outline::{LinePoint, bounds};
use orrastra_field::{Face, Handle, HandleKind};
use orrastra_nodes::Anchor;
use orrastra_scene::{
    Kind, Map, Matrix, Name, Node, OutlinePoint, Range, Rotation, Scene, Setting, Turn, V3, Value, Wire, after,
    flipped, kind, lengths, minus, neat, turned, volume, write_outline,
};

use super::mirrored::{Under, across, one_side};
use super::nodes::STEP;
use super::places::set_origin;
use super::steps::put_on;
use super::{Args, Command, PICKED, Run, maybe, new, objects, plain, switch, text, three};
use crate::cutters::{Lines, about_middle, cutter_of, one_line, read_lines, way_of};
use crate::{Desk, Edit, Kept, PreferenceChange, State};

/// The type of node that is one cut.
const CUT: &str = "cut";
/// Its output for what becomes an object of its own, and the ways of cutting that have something there.
const PIECE: &str = "piece";
const WITH_PIECE: [&str; 3] = ["slice", "extract", "make"];

const NO_SHAPE: &str =
    "This cut took off a whole side, as large as that part needs, so it is nothing to cut with elsewhere";

pub(super) fn list() -> Vec<Command> {
    let own = kind(CUT).expect("it is in the list");
    let given = |s: &&Setting| !["center", "rotation", "off", "on", "stays", "mirror_at"].contains(&&*s.id);
    let settings = own.settings.iter().filter(given).cloned().map(|mut s| {
        // what is drawn to the left or down, and what is drawn out of the face, is below 0
        if let ("size" | "depth", Kind::Number(range) | Kind::Numbers(range)) = (&*s.id, &mut s.kind) {
            *range = Range {
                min: -range.max,
                ..*range
            };
        }
        s
    });
    let from_middle = Setting {
        default: true.into(),
        ..switch(
            "centered",
            "From the Middle",
            "The location is the middle of the outline. Off: it is one corner, and the size goes on from there. Of a circle and equal \
             sides it is always the middle: off, the size goes from there to the rim",
        )
    };
    let edge_to_edge = switch(
        "across",
        "From Edge to Edge",
        "Of a circle and equal sides: the location is on the rim, and the size goes on from there to the other side",
    );
    let on = Setting {
        help: "The face it is drawn on, as app.get_parts() gives it: the cut goes along with it. With none it stays"
            .into(),
        ..own.setting("on").expect("it has one").clone()
    };
    let place = [
        three("location", "Location", "m", 10.0),
        three("rotation", "Rotation", "°", 180.0),
    ];
    let draws = Command {
        words: "boolean difference union hole pocket slot boxcutter hard surface knife slice groove inset",
        inputs: [objects()]
            .into_iter()
            .chain(place)
            .chain([from_middle, edge_to_edge, on, one_side()])
            .chain(settings)
            .chain([new()])
            .collect(),
        refuses: PICKED,
        ..plain(
            "draw_cut",
            "Draw Cut...",
            ("Object", 4),
            "Cut an outline into what is picked, or put one on. It stays a step: size, depth and edges can be changed later",
            Run::Change(cut),
        )
    };
    let shows = Command {
        words: "boxcutter slice extract separate split",
        inputs: vec![
            maybe(text("node", "Cut", "The cut's step; the picked one when left out")),
            new(),
        ],
        ..plain(
            "piece_of_cut",
            "Piece of a Cut",
            ("Object", 4),
            "Make what a cut took out an object of its own, or pick that when it is one already",
            Run::Change(piece_of_cut),
        )
    };
    let keeps = Command {
        words: "boxcutter custom shape library save cutter",
        inputs: vec![
            text(
                "name",
                "Name",
                "What it is called from now on. A shape of this name is replaced",
            ),
            maybe(text(
                "node",
                "Cut",
                "The cut whose shape it is. Left out: the picked one, or what was cut with last",
            )),
        ],
        // before a name is asked for
        refuses: |s| {
            let node = s.nodes.iter().rev().find(|n| is_cut(&s.scene, n))?;
            let step = s.scene.nodes().get(node)?;
            takes_a_side(&s.scene, node, step).then_some(NO_SHAPE)
        },
        ..plain(
            "keep_cut_shape",
            "Keep Shape to Cut With...",
            ("Object", 4),
            "Keep the outline, depth and edges of a cut on this PC, to cut with it again in any scene",
            Run::Outside(keep),
        )
    };
    let forgets = Command {
        inputs: vec![text("name", "Name", "One of those that were kept")],
        words: "boxcutter custom library delete",
        ..plain(
            "forget_cut_shape",
            "Remove a Shape to Cut With...",
            ("Object", 4),
            "Take a kept shape off the list. What was cut with it stays as it is",
            Run::Outside(|desk, _, args| {
                let name = args.text("name").trim();
                let known = desk.preferences().cutters().any(|(n, _)| **n == *name);
                ensure!(known, "No shape is kept as {name}");
                desk.prefer([PreferenceChange::Set(Kept::Cutters, name.into(), None)]);
                Ok(())
            }),
        )
    };
    let like = Command {
        words: "boxcutter extract repeat same stamp copy outline",
        inputs: vec![maybe(text("node", "Cut", "The cut; the picked one when left out"))],
        refuses: |s| {
            let Some(node) = s.nodes.iter().rev().find(|n| is_cut(&s.scene, n)) else {
                return Some("Pick a cut first: click one of its walls with Shape, or its step");
            };
            let step = s.scene.nodes().get(node)?;
            takes_a_side(&s.scene, node, step).then_some(NO_SHAPE)
        },
        ..plain(
            "cut_like",
            "Cut Like This One",
            ("Object", 4),
            "Take the outline, size, depth and edges of a cut that is there, and put the same in other places with a click each",
            Run::Outside(|desk, state, args| {
                let cutter = cutter_in(state, picked_cut(state, args).context("Pick a cut first")?)?;
                cut_again_with(desk, cutter)
            }),
        )
    };
    let around = Command {
        words: "extract outline profile same shape project",
        refuses: |s| {
            let is_face = s.parts.iter().any(|p| p.handle.kind == HandleKind::Face);
            (!is_face).then_some("Pick a flat face first")
        },
        ..plain(
            "cut_like_face",
            "Cut with the Outline of This Face",
            ("Object", 4),
            "Take the line around a flat face, with its holes and round sides, and cut the same in other places with a click each",
            Run::Outside(|desk, state, args| {
                let tell = desk.clone();
                super::parts::look(desk, state, args, "Cut with the Outline of This Face", move |among| {
                    cut_again_with(&tell, drawn(&tell, lines_of(among.outline()?.lines)))
                })
            }),
        )
    };
    let from_file = Command {
        words: "svg dxf vector drawing import outline logo laser",
        inputs: vec![text("path", "File", "The SVG or DXF file")],
        ..plain(
            "cut_like_file",
            "Cut with a Drawing...",
            ("Object", 4),
            "Take the closed lines of an SVG or DXF file, at their size, and cut them with a click. What lies inside another is a hole",
            Run::Outside(|desk, _, args| {
                let path = std::path::PathBuf::from(args.text("path"));
                let tell = desk.clone();
                let work = move |_: &std::sync::Arc<crate::Job>| crate::drawings::read(&path);
                let done = move |read: Result<crate::drawings::Drawn>| {
                    let cuts = read.and_then(|read| {
                        if read.open > 0 {
                            let open = read.open;
                            tell.tell(&format!("{open} lines that are not closed were left out"), false);
                        }
                        cut_again_with(&tell, drawn(&tell, lines_of(read.lines)))
                    });
                    if let Err(why) = cuts {
                        tell.tell(&format!("{why:#}"), true);
                    }
                };
                desk.jobs()
                    .start("", "Reading the drawing", crate::Urgency::Hand, work, done);
                Ok(())
            }),
        )
    };
    vec![draws, shows, keeps, forgets, like, around, from_file]
}

fn lines_of(lines: Vec<Vec<LinePoint>>) -> Lines {
    let point = |p: LinePoint| OutlinePoint {
        at: [p[0], p[1]],
        id: None,
        bend: p[2],
    };
    lines
        .into_iter()
        .map(|line| line.into_iter().map(point).collect())
        .collect()
}

/// Makes this the last cutter, and has the hand cut with it.
fn cut_again_with(desk: &Desk, cutter: Map) -> Result<()> {
    desk.prefer([desk.preferences().cut_with(cutter)]);
    let tool = crate::command("tool_cut_again").expect("it is in the list");
    desk.ask_window(tool, Args::default())
}

/// A cutter with this outline, as deep as what was cut with last. Its points get names, which its walls are called by from then on.
fn drawn(desk: &Desk, mut lines: Lines) -> Map {
    for (i, point) in lines.iter_mut().flatten().enumerate() {
        point.id = Some(format!("p{i}").into());
    }
    let points = write_outline(&about_middle(lines).0).write_short();
    let last = desk.preferences().last_cutters().into_iter().next();
    let depth = last.and_then(|last| last.get("depth").cloned());
    let all = [
        ("shape", "drawn".into()),
        ("points", points.as_str().into()),
        ("depth", depth.unwrap_or(0.02.into())),
    ];
    all.into_iter().map(|(name, value)| (name.into(), value)).collect()
}

/// An outline in the world: where its middle is, which way its axes point, and its size.
struct Outline {
    at: V3,
    turn: Turn,
    size: [f64; 2],
    points: Lines,
    /// From its middle to the farthest of it.
    wide: f64,
}

fn number(args: &Args, name: &str) -> f64 {
    args.0.get(name).and_then(Value::number).unwrap_or_default()
}

fn cut(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = args.0.get("on").and_then(Value::list).and_then(<[_]>::first);
    let on = on.map(Anchor::read).transpose()?;
    let drawn_on = on.as_ref().and_then(|a| a.object.clone());
    let mut all = match (args.given("objects")?, &drawn_on) {
        (Some(all), _) => all,
        (None, Some(on)) if !edit.state.picked.contains(on) => vec![on.clone()],
        (None, _) => args.objects(&edit.state)?,
    };
    if let Some(on) = drawn_on.filter(|on| !all.contains(on)) {
        all.insert(0, on);
    }
    let outline = outline(args)?;
    let depth = number(args, "depth");
    let mode = way_of(args.text("mode"), args.text("until"), depth);
    let (mut made, mut pieces): (Vec<Name>, Vec<Name>) = (vec![], vec![]);
    let mut faces: Vec<(Name, Name)> = vec![];
    for object in &all {
        let first = on.as_ref().is_some_and(|a| a.object.as_ref() == Some(object));
        let Some(shape) = edit.object(object)?.node().cloned() else {
            // picked beside the part: a light or a camera
            ensure!(!first && all.len() > 1, "{} has no shape", edit.label(object));
            continue;
        };
        // of objects that share a shape the first is enough: all of them show it
        if made.contains(&shape) || !first && !reaches(edit, object, &shape, &outline, args, mode) {
            continue;
        }
        let (settings, under) = settings(edit, object, &outline, args, mode, on.as_ref().filter(|_| first))?;
        let [x, y] = edit.place(&shape);
        let node = edit.add_node(CUT, [x + STEP, y])?;
        let mut one = edit.node(&node)?;
        settings.iter().for_each(|(name, value)| one.set(name, value.clone()));
        edit.put_node(&node, one);
        put_on(edit, object, &node, &node)?;
        under.put(edit, &node, object)?;
        if WITH_PIECE.contains(&mode) {
            pieces.push(piece(edit, object, &node)?);
        }
        if mode == "face" {
            faces.push((object.clone(), node.clone()));
        }
        made.push(node);
    }
    if made.is_empty() {
        bail!("The outline reaches none of the shapes that are picked");
    }
    if !pieces.is_empty() {
        edit.pick(pieces);
    }
    if mode == "face" {
        // what was drawn is picked, to go on with it
        let faces = faces.iter().map(|(object, node)| drawn_face(edit, object, node));
        edit.state.parts = faces.collect::<Result<Vec<_>>>()?.into();
    }
    edit.state.nodes = made.into();
    Ok(())
}

/// The face that a step has just drawn on an object, where it lies flat.
fn drawn_face(edit: &Edit, object: &Name, step: &Name) -> Result<Anchor> {
    let step = (step, edit.node(step)?);
    let numbers = |name| step.1.setting(name).and_then(Value::numbers::<3>).unwrap_or_default();
    let turn = step.1.setting("turn").and_then(Value::number).unwrap_or_default();
    let axes = after(&turned(numbers("rotation")), &turned([0.0, 0.0, turn]));
    let axes = flipped(&axes);
    Ok(Anchor {
        object: Some(object.clone()),
        handle: Handle {
            kind: HandleKind::Face,
            of: vec![Face {
                by: (&**step.0).into(),
                solid: 0,
                side: "+z".into(),
                copies: vec![],
            }],
        },
        on: 0,
        rest: [0.0; 3],
        at: numbers("center"),
        axes: Some(axes),
        out: Some(axes[2]),
    })
}

/// An object that shows the piece of a cut, where it was cut from. Its origin is in the middle of it.
fn piece(edit: &mut Edit, of: &Name, cut: &Name) -> Result<Name> {
    let step = edit.node(cut)?;
    let numbers = |name| step.setting(name).and_then(Value::numbers::<3>).unwrap_or_default();
    let word = |name| step.setting(name).and_then(Value::text).unwrap_or_default();
    let deep = step.setting("depth").and_then(Value::number).unwrap_or_default();
    let (at, turn) = (numbers("center"), turned(numbers("rotation")));
    let out: V3 = turn.map(|row| row[2]);
    let along = |p: V3| (0..3).map(|i| (p[i] - at[i]) * out[i]).sum::<f64>();
    let middle = match (word("mode"), word("until")) {
        (_, "both") => 0.0,
        ("make", _) => 0.5 * deep,
        (_, "depth") => -0.5 * deep,
        // as deep as the shape is there, as far as that is known without working it out
        _ => edit.state.scene.bounds(cut).map_or(0.0, |(low, high)| {
            along(std::array::from_fn(|i| 0.5 * (low[i] + high[i])))
        }),
    };
    let [x, y] = step.at();
    let shows = edit.add_node("field_transform", [x + STEP, y + STEP])?;
    edit.connect(cut, PIECE, &shows, "field")?;
    let id = piece_of(edit, of, &shows)?;
    let axes = edit.object(&id)?.transform().origin_rotation;
    let at = std::array::from_fn(|i| neat(at[i] + middle * out[i]));
    set_origin(edit, &id, at, axes, false)?;
    Ok(id)
}

/// An object for what was cut out of another one.
pub(super) fn piece_of(edit: &mut Edit, of: &Name, shows: &Name) -> Result<Name> {
    let (id, was) = (edit.id()?, edit.state.scene.clone());
    let mut object = edit.object(of)?;
    // it stands where the other does now, and has nothing that moves it
    for moves in ["action", "expr", "constraints", "parent_later"] {
        object.take(moves);
    }
    let label = edit.state.scene.free_label(&format!("{} Piece", edit.label(of)));
    object.set("label", label.as_str().into());
    object.set("node", Value::Text(shows.clone()));
    edit.put_object(&id, object);
    super::tied::stays_open(edit, &was)?; // the part may lie in the collection it is cut with, but not its piece
    Ok(id)
}

fn keep(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let name = args.text("name").trim();
    ensure!(!name.is_empty(), "Give it a name");
    let last = || desk.preferences().last_cutters().into_iter().next();
    let cutter = match picked_cut(state, args) {
        Some(node) => cutter_in(state, node)?,
        None => last().ok_or_else(|| anyhow!("Nothing was cut yet"))?,
    };
    desk.prefer([PreferenceChange::Set(
        Kept::Cutters,
        name.into(),
        Some(Value::Map(cutter)),
    )]);
    desk.tell(
        &format!("{name} is among the shapes to cut with, in the ring of the cutter"),
        false,
    );
    Ok(())
}

/// The cut that is named, or the picked one.
fn picked_cut(state: &State, args: &Args) -> Option<Name> {
    let given = args.0.get("node").and_then(Value::text).map(Name::from);
    given.or_else(|| state.nodes.iter().rev().find(|n| is_cut(&state.scene, n)).cloned())
}

/// What a step cuts with, as large as it is in the world.
fn cutter_in(state: &State, node: Name) -> Result<Map> {
    let step = state.scene.nodes().get(&node).filter(|n| *n.kind == *CUT);
    let step = step.ok_or_else(|| anyhow!("{} is no cut", state.scene.title(&node)))?;
    ensure!(!takes_a_side(&state.scene, &node, step), NO_SHAPE);
    let all = &kind(CUT).expect("it is in the list").settings;
    let all = all
        .iter()
        .map(|s| (s.id.clone(), step.setting(&s.id).unwrap_or(&s.default).clone()));
    let shown = shown(&state.scene, node);
    let scale = shown.map_or(1.0, |id| lengths(&Edit::new(state.clone()).world(&id).turn)[0]);
    Ok(cutter_of(&all.collect(), scale))
}

fn is_cut(scene: &Scene, node: &Name) -> bool {
    scene.nodes().get(node).is_some_and(|n| *n.kind == *CUT)
}

/// Whether its outline is all there is on one side of a line: far larger than what it cuts. Nothing in the scene says so.
fn takes_a_side(scene: &Scene, node: &Name, step: &Node) -> bool {
    let word = |name| step.setting(name).and_then(Value::text).unwrap_or_default();
    let cuts = scene.wires_in(node).find(|w| *w.into == *"field");
    let around = cuts.and_then(|w| scene.bounds(&w.from));
    let (("drawn", "through"), Some((low, high))) = ((word("shape"), word("until")), around) else {
        return false;
    };
    let lines = read_lines(word("points")).unwrap_or_default();
    let far = lines
        .iter()
        .flatten()
        .map(|p| p.at[0].hypot(p.at[1]))
        .fold(0.0, f64::max);
    far > 1.5 * minus(high, low).iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn piece_of_cut(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = args.0.get("node").and_then(Value::text).map(Name::from);
    let node = given.or_else(|| edit.state.nodes.last().cloned());
    let node = node.ok_or_else(|| anyhow!("Pick the cut first, in the view with the cutter or among the nodes"))?;
    let title = edit.state.scene.title(&node);
    let step = edit.node(&node)?;
    ensure!(*step.kind == *CUT, "{title} is no cut");
    let mode = step.setting("mode").and_then(Value::text).unwrap_or_default();
    ensure!(
        WITH_PIECE.contains(&mode),
        "This cut has no piece. Its Mode has to be slice, extract or make"
    );
    let scene = &edit.state.scene;
    let is_piece = |w: &&std::sync::Arc<Wire>| *w.out == *PIECE;
    let is_there = scene
        .wires_out(&node)
        .filter(is_piece)
        .find_map(|w| shown(scene, w.to.clone()));
    if let Some(id) = is_there {
        edit.pick(vec![id]);
        return Ok(());
    }
    let of = shown(scene, node.clone()).ok_or_else(|| anyhow!("No object shows {title}"))?;
    let id = piece(edit, &of, &node)?;
    edit.pick(vec![id]);
    edit.state.nodes = [node].into();
    Ok(())
}

/// An object that shows this step, or one further on.
pub(super) fn shown(scene: &Scene, node: Name) -> Option<Name> {
    let mut all = vec![node];
    let mut at = 0;
    while let Some(node) = all.get(at).cloned() {
        if let Some(object) = scene.objects_of(&node).next() {
            return Some(object.clone());
        }
        for wire in scene.wires_out(&node).filter(|w| *w.out != *PIECE) {
            if !all.contains(&wire.to) {
                all.push(wire.to.clone());
            }
        }
        at += 1;
    }
    None
}

/// Puts the numbers of the hand in order: a corner and how far on from there, or the middle and the whole.
fn outline(args: &Args) -> Result<Outline> {
    let (mut at, turn) = (args.three("location"), turned(args.three("rotation")));
    let mut size: [f64; 2] = args.0.get("size").and_then(Value::numbers).unwrap_or_default();
    let round = ["circle", "ngon"].contains(&args.text("shape"));
    let points = match args.text("shape") {
        "drawn" | "line" => read_lines(args.text("points")),
        _ => Some(vec![]),
    };
    let points = points.ok_or_else(|| anyhow!("The points of a drawn outline are a list: [[x, y], ...]"))?;
    // it is turned about its middle, wherever the first point was
    let (points, [x, y]) = about_middle(points);
    at = Matrix { turn, at }.point([x, y, 0.0]);
    if round && args.is("across") {
        at = Matrix { turn, at }.point([0.5 * size[0], 0.5 * size[1], 0.0]);
        size = [size[0].hypot(size[1]); 2];
    } else if args.0.get("centered") == Some(&false.into()) {
        if round {
            size = [2.0 * size[0].hypot(size[1]); 2];
        } else if args.text("shape") == "box" {
            let half = [0.5 * size[0], 0.5 * size[1], 0.0];
            at = Matrix { turn, at }.point(half);
        }
    }
    let size = size.map(f64::abs);
    let mut wide = if round {
        0.5 * size[0]
    } else {
        0.5 * size[0].hypot(size[1])
    };
    if let "drawn" | "line" = args.text("shape") {
        let is_line = args.text("shape") == "line";
        ensure!(!is_line || number(args, "band") > 0.0, "Give the line a width, in Band");
        let is_round = |line: &[OutlinePoint]| line.len() == 2 && (is_line || line.iter().any(|p| p.bend != 0.0));
        ensure!(
            points.iter().all(|line| line.len() > 2 || is_round(line)),
            "{}",
            if is_line {
                "A line needs at least 2 points"
            } else {
                "A drawn outline needs at least 3 points"
            }
        );
        let [low, high] = bounds(&one_line(&points));
        wide = [low[0], high[0]]
            .iter()
            .flat_map(|x| [x.hypot(low[1]), x.hypot(high[1])])
            .fold(0.0, f64::max);
    } else {
        ensure!(size.iter().all(|x| *x > 1e-6), "The outline has no size");
    }
    Ok(Outline {
        at,
        turn,
        size,
        points,
        wide,
    })
}

/// How many meters of the world one of an object is, the same every way.
pub(super) fn even_size(edit: &Edit, object: &Name) -> Result<f64> {
    let turn = edit.world(object).turn;
    let long = lengths(&turn);
    let size = long[0];
    let label = edit.label(object);
    ensure!(
        size > 1e-9,
        "The scale of {label} is zero, so nothing can be drawn on it"
    );
    let square = {
        let across = |a: usize, b: usize| turn.iter().map(|row| row[a] * row[b]).sum::<f64>().abs();
        let even = long.iter().all(|x| (x / size - 1.0).abs() < 1e-6);
        even && [(0, 1), (0, 2), (1, 2)]
            .iter()
            .all(|(a, b)| across(*a, *b) < 1e-6 * size * size)
    };
    ensure!(
        square,
        "{label} is scaled unevenly, which would press the cut out of shape. Use Apply > Scale first"
    );
    Ok(size)
}

/// What the step in this object says: the same in its own space.
fn settings(
    edit: &Edit,
    object: &Name,
    outline: &Outline,
    args: &Args,
    mode: &str,
    on: Option<&Anchor>,
) -> Result<(Map, Under)> {
    let Stands {
        mut all,
        size,
        side,
        under,
    } = stands(edit, object, outline.at, &outline.turn, on, args.is("one_side"))?;
    let real = |x: f64| Value::from(x / size);
    let point = |p: &OutlinePoint| OutlinePoint {
        at: [side * p.at[0] / size, p.at[1] / size],
        id: p.id.clone(),
        bend: side * p.bend,
    };
    for setting in &kind(CUT).expect("it is in the list").settings {
        let Some(value) = args.0.get(&setting.id) else { continue };
        let value = match &*setting.id {
            "mode" => mode.into(),
            "size" => outline.size.map(|x| x / size).into(),
            "points" if outline.points.is_empty() => "".into(),
            "points" => {
                let all: Lines = outline
                    .points
                    .iter()
                    .map(|line| line.iter().map(point).collect())
                    .collect();
                write_outline(&all).write_short().as_str().into()
            }
            "turn" => (side * number(args, "turn")).into(),
            "up_to" => {
                // the face to go up to is one of this very object, or it is of no use to it
                let to = value.list().and_then(<[_]>::first).map(Anchor::read).transpose()?;
                let own = to.filter(|to| to.object.as_ref().is_none_or(|of| of == object));
                let own = own.map(|to| {
                    Anchor {
                        object: None,
                        ..under.source(&to).0
                    }
                    .write()
                });
                Value::List(own.into_iter().collect())
            }
            "rotation" | "on" => continue,
            "wedge_side" if side < 0.0 => across(&setting.id, value)?,
            "depth" => real(number(args, "depth").abs()),
            _ if *setting.unit == *"m" => real(value.number().unwrap_or_default()),
            _ => value.clone(),
        };
        all.set(&setting.id, value);
    }
    if args.text("mirror") != "none" {
        all.set("mirror_at", edit.object(object)?.transform().origin.into());
    }
    Ok((all, under))
}

/// A place of the world as an object has it.
pub(super) struct Stands {
    /// The settings that say so: `center`, `rotation` and `on`.
    pub all: Map,
    /// How many meters of the world one of the object is.
    pub size: f64,
    /// -1 in a mirrored object: what is drawn along X has to be mirrored there, to be seen in the world as it was drawn.
    pub side: f64,
    /// The mirrors of the part that the step goes under.
    pub under: Under,
}

/// With `one_side` a mirror of the part doesn't count, and only the side where this is has it.
pub(super) fn stands(
    edit: &Edit,
    object: &Name,
    at: V3,
    turn: &Turn,
    on: Option<&Anchor>,
    one_side: bool,
) -> Result<Stands> {
    let world = edit.world(object);
    let size = even_size(edit, object)?;
    // its own axes, each of length 1
    let own: Turn = world.turn.map(|row| row.map(|x| x / size));
    let back = flipped(&own);
    let at = minus(at, world.at);
    let mut at: V3 = std::array::from_fn(|i| (0..3).map(|k| back[i][k] * at[k]).sum::<f64>() / size);
    let mut turn = after(&back, turn);
    let mut on = on.cloned();
    let under = match edit.object(object)?.node() {
        Some(shape) if !one_side => Under::of(edit, shape, on.as_slice()),
        _ => Under::default(),
    };
    under.place(&mut at, &mut turn, &mut on);
    let side = if volume(&turn) < 0.0 { -1.0 } else { 1.0 };
    turn.iter_mut().for_each(|row| row[0] *= side);
    let mut all = Map::default();
    all.set("center", at.into());
    all.set("rotation", Rotation::of(&turn).into());
    if let Some(mut on) = on {
        on.object = None;
        all.set("on", Value::List([on.write()].into()));
    }
    Ok(Stands { all, size, side, under })
}

/// Whether the outline comes to this shape at all, by the boxes around both. When that is not known without working the shape out, it
/// does: a cut beside a shape changes nothing.
fn reaches(edit: &Edit, object: &Name, shape: &Name, outline: &Outline, args: &Args, mode: &str) -> bool {
    let Some((low, high)) = edit.state.scene.bounds(shape) else {
        return true;
    };
    let world = edit.world(object);
    let own = flipped(&outline.turn);
    let corners = (0..8).map(|i| {
        let p = world.point(std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] }));
        let p = minus(p, outline.at);
        let p: V3 = std::array::from_fn(|k| (0..3).map(|j| own[k][j] * p[j]).sum());
        p
    });
    let first = ([f64::MAX; 3], [f64::MIN; 3]);
    let (low, high) = corners.fold(first, |(a, b), p| {
        (
            std::array::from_fn(|i| a[i].min(p[i])),
            std::array::from_fn(|i| b[i].max(p[i])),
        )
    });
    let deep = number(args, "depth").abs();
    let [bottom, top] = match (mode, args.text("until")) {
        ("add" | "make", _) => [0.0, deep],
        (_, "both") => [-deep, deep],
        (_, "through" | "wall" | "face") => [f64::MIN, 0.0],
        _ => [-deep, 0.0],
    };
    let band = number(args, "band");
    let wide = outline.wide
        + match args.text("band_side") {
            _ if args.text("shape") == "line" => 0.5 * band,
            "middle" => 0.5 * band,
            "outside" => band,
            _ => 0.0,
        };
    let edge = 1e-6 * wide;
    let beside = (0..2).all(|i| low[i] < wide - edge && high[i] > edge - wide);
    if mode == "face" {
        // one that the plane goes through may have no face there
        return beside && high[2].abs() <= 1e-4 * wide;
    }
    // what is added has to touch it, a cut to go into it
    beside && low[2] < top + if ["add", "make"].contains(&mode) { edge } else { -edge } && high[2] > bottom - edge
}
