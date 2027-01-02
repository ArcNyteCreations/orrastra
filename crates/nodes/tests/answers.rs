// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether the nodes answer as the old app does (docs/DESIGN.md, "When a result is the same"): every case of
//! tests/old-app/answers/nodes for a type that is worked out. Its README says how to read one.

mod works;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, LazyLock, OnceLock};

use anyhow::Result;
use orrastra_field::{Gauge, Shape};
use orrastra_geometry::near::{Facing, Triangles};
use orrastra_geometry::{Bench, Column, ColumnKind, Cuts, Domain, Faces, Formula, Geometry, ValueKind};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Call, Data, FILLING, Lobe, NodeCode, RAYS, Reads, Shader, Sort, TOGETHER, Time, codes};
use orrastra_scene::{Action, Map, Node, Scene, Value};

use works::{Works, muted, node, want, wire};

const DOMAINS: [&str; 4] = ["point", "vertex", "prim", "detail"];
const FAMILIES: [&str; 11] = [
    "curves-and-surfaces",
    "lists-and-functions",
    "materials",
    "moves",
    "near-and-volumes",
    "points",
    "scene",
    "shapes",
    "texts",
    "values",
    "zones",
];
const BUILD: [&str; 3] = ["vertex_point", "prim_start", "prim_closed"];

/// Stands in for whatever a geometry comes from: a type that is not here yet and has a text.
const SOURCE_NODE: [&str; 2] = ["library_model", "item"];
const MORE: &[NodeCode] = &[NodeCode {
    of: SOURCE_NODE[0],
    version: 1,
    reads: &[Reads::Time],
    sort: Sort::Rows,
    work: |call| {
        let name = call.word(SOURCE_NODE[1]);
        let now = format!("{name} at {}", call.time().frame);
        let made = match name {
            _ if SOURCE.contains_key(&now) => read(call.bench, &now)?,
            "moving.geometry" => moving(call)?,
            _ => read(call.bench, name)?,
        };
        Ok(vec![made.into()])
    },
}];

/// The source that moves, which is wanted at frames the file does not have: what its line of code does to the sheet.
fn moving(call: &Call) -> Result<Geometry> {
    let (place, time) = (Formula::place(), call.time());
    let along = Formula::vector([0.1 * time.seconds(), 0.02 * time.frame, 0.0]);
    let up = place.pick(0) * (0.3 * (3.0 * time.seconds()).sin());
    let place = place + along + Formula::join([Formula::number(0.0), Formula::number(0.0), up]);
    let sheet = read(call.bench, "sheet.geometry")?;
    sheet.set(call.bench, Domain::Point, &[("P", place)], None)
}

/// The nodes that are wired in.
static GRAPH: LazyLock<Map> = LazyLock::new(|| match Value::read(&read_file("sources.json")).unwrap() {
    Value::Map(graph) => graph,
    _ => panic!("no nodes"),
});

/// What comes out of each source, by "name.output", all rows of it.
static SOURCE: LazyLock<HashMap<String, Map>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    for line in ["sources.jsonl", "sources-moving.jsonl"].into_iter().flat_map(lines) {
        for (out, result) in line.map("result").unwrap().iter() {
            if let Value::Map(result) = result {
                let mut name = format!("{}.{out}", text(&line, "source").unwrap());
                if let Some(frame) = line.get("frame").and_then(Value::number) {
                    name += &format!(" at {frame}");
                }
                all.insert(name, result.clone());
            }
        }
    }
    all
});

fn read_file(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/answers/nodes");
    let files = folder.join("../../files").canonicalize().unwrap();
    let text = std::fs::read_to_string(folder.join(name)).unwrap();
    text.replace("FILES", &files.display().to_string().replace('\\', "/"))
}

fn lines(file: &str) -> Vec<Map> {
    let text = read_file(file);
    let read = text.lines().map(|line| match Value::read(line).unwrap() {
        Value::Map(line) => line,
        _ => panic!("not a case"),
    });
    read.collect()
}

fn text<'a>(map: &'a Map, name: &str) -> Option<&'a str> {
    map.text(name).map(|text| &**text)
}

/// None for a matrix or a text.
fn value_kind(value: &Map) -> Option<ValueKind> {
    match text(value, "kind")? {
        "number" => Some(ValueKind::Number),
        "integer" => Some(ValueKind::Whole),
        "yes/no" => Some(ValueKind::Yes),
        "vector" => Some(ValueKind::Vector),
        "colour" => Some(ValueKind::Color),
        "rotation" => Some(ValueKind::Rotation),
        _ => None,
    }
}

/// The cases that we answer in another way on purpose, by type and name. Each has its reason in the file.
static DIFFERENT: LazyLock<BTreeSet<[String; 2]>> = LazyLock::new(|| {
    let all = include_str!("../../../tests/old-app/differences.tsv").lines().skip(1);
    all.map(|line| {
        let [of, case, _why] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("{line}")
        };
        [of.into(), case.into()]
    })
    .collect()
});

/// The first sources as our own nodes make them: the file has 7 digits of a number, and some answers need them all.
static EXACT: OnceLock<Geometry> = OnceLock::new();

fn make_exact(works: &Works) {
    let mut scene = Scene::new();
    for name in ["flat", "bent", "harder"] {
        let one = GRAPH.map("nodes").unwrap().map(name).unwrap();
        let settings = one.map("params").cloned().unwrap();
        scene.set_node(name, Node::new(text(one, "type").unwrap(), settings, [0.0; 2]));
    }
    wire(&mut scene, "flat.geometry", "bent.geometry");
    wire(&mut scene, "bent.geometry", "harder.geometry");
    let last = want("harder");
    let made = works.ask_at(
        &scene,
        Time { frame: 0.0, fps: 24.0 },
        vec![last.clone()],
        Urgency::View,
    );
    let Data::Geometry(made) = &made.all[&last].data.as_ref().unwrap()[0] else {
        panic!("no geometry")
    };
    EXACT.get_or_init(|| Geometry::clone(made));
}

#[test]
fn nodes_answer_as_the_old_app() {
    let works = Works::new(4, 1 << 30, MORE);
    let bench = works.bench();
    let here: BTreeSet<&str> = codes().map(|code| code.of).collect();
    make_exact(&works);
    let (mut seen, mut different) = (BTreeSet::new(), BTreeSet::new());
    let (mut checked, mut later, mut wrong) = (BTreeMap::new(), BTreeMap::new(), vec![]);
    for file in FAMILIES {
        for case in lines(&format!("{file}.jsonl")) {
            let of = text(&case, "type").unwrap();
            if !here.contains(of) {
                continue;
            }
            seen.insert(of.to_string());
            let name = text(&case, "name").unwrap();
            let is_different = DIFFERENT.contains(&[of.into(), name.into()]);
            match check(&works, &bench, &case) {
                Err(_) if is_different => {
                    different.insert([of.to_string(), name.to_string()]);
                }
                Ok(None) => *checked.entry(of.to_string()).or_insert(0) += 1,
                Ok(Some(what)) => *later.entry(what).or_insert(0) += 1,
                Err(why) => wrong.push(format!("{of}, {name}: {why}")),
            }
        }
    }
    println!("checked: {checked:?}\nnot yet: {later:?}");
    let same: Vec<_> = DIFFERENT
        .difference(&different)
        .filter(|[of, _]| here.contains(&**of))
        .collect();
    assert!(same.is_empty(), "listed as different, but they are the same: {same:?}");
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
    let sources = GRAPH.map("nodes").unwrap().iter();
    seen.extend(sources.filter_map(|(_, node)| match node {
        Value::Map(node) => text(node, "type").map(str::to_string),
        _ => None,
    }));
    // cut.rs, hardware.rs, kit.rs, objects.rs, extrude.rs, bridge.rs and move_faces.rs beside this look at cuts and faces; crates/view/tests/picture.rs, like_cycles.rs,
    // simulations.rs, copies.rs, linked.rs, sculpt.rs and strokes.rs look at these, crates/core/tests/lights.rs at lights, pull.rs
    // there at cages, sky.rs, smoke.rs and models.rs beside this at the sky, smoke and model files, cables.rs at what hangs, screens.rs at windows, and engine.rs of the view
    // at energy surfaces, hair and how thick curves are
    let others = [
        "cage",
        "cut",
        "hardware",
        "kit_piece",
        "object_shape",
        "extrude_faces",
        "bridge_faces",
        "pattern",
        "move_faces",
        "field_stretch",
        "particle_step",
        "curve_radius",
        "look_hair",
        "look_strand",
        "push_apart",
        "change_copy",
        "linked_scene",
        "file_geometry",
        "sculpt_layer",
        "look_normal_map",
        "light",
        "sky",
        "smoke",
        "energy_surface",
        "field_look",
        "hanging_cable",
        "loft", // loft.rs
        "flow", // sections.rs
        "paint_path",
        "paint_strokes",
    ];
    seen.extend(others.map(String::from));
    here.iter()
        // cameras.rs and paint.rs beside this look at them
        .filter(|of| {
            !["camera_", "mask_", "paint_", "tex_", "window"]
                .iter()
                .any(|start| of.starts_with(start))
        })
        .for_each(|of| assert!(seen.contains(*of), "no case for {of}"));
}

#[test]
fn point_code_does_what_it_did() {
    let works = Works::new(4, 1 << 30, MORE);
    make_exact(&works);
    let sheet = SOURCE["sheet.geometry"]
        .map("attributes")
        .unwrap()
        .map("point")
        .unwrap();
    let mut wrong = vec![];
    for case in lines("../tables/point-code.jsonl") {
        let code = text(&case, "code").unwrap();
        // longer than code may be, and only told of in the file; names that the old app kept for itself
        if code.ends_with(" spaces") || code == "A_x = 1" {
            continue;
        }
        let mut scene = Scene::new();
        source(&mut scene, "sheet.geometry", &Map::default()).unwrap();
        let numbers = [("a", 1.5), ("b", 0.25), ("c", -2.0), ("d", 10.0)].map(|(id, x)| (id, Value::from(x)));
        let settings = [("code", Value::from(code))].into_iter().chain(numbers);
        let settings = settings.map(|(id, value)| (id.into(), value)).collect();
        scene.set_node("it", Node::new("point_code", settings, [0.0; 2]));
        wire(&mut scene, "sheet.geometry", "it.geometry");
        let time = Time { frame: 10.0, fps: 24.0 };
        let results = works.ask_at(&scene, time, vec![want("it")], Urgency::View);
        let outcome = &results.all[&want("it")];
        let check = || match (case.map("result"), &outcome.wrong) {
            (None, Some(_)) => Ok(()),
            (None, None) => Err(format!("the old app refused it: {:?}", case.get("refused"))),
            (Some(_), Some(why)) => Err(why.to_string()),
            (Some(result), None) => {
                let Data::Geometry(made) = &outcome.data.as_ref().unwrap()[0] else {
                    panic!("no geometry")
                };
                let mut known: BTreeMap<&str, &Value> = sheet.iter().map(|(name, column)| (&**name, column)).collect();
                let changed = result.map("attributes").and_then(|all| all.map("point"));
                known.extend(
                    changed
                        .iter()
                        .flat_map(|all| all.iter())
                        .map(|(name, column)| (&**name, column)),
                );
                let ours: BTreeSet<&str> = made.points.attributes.iter().map(|(name, _)| &**name).collect();
                if !ours.iter().eq(known.keys()) {
                    return Err(format!("it has {ours:?}, not {:?}", known.keys()));
                }
                known.into_iter().try_for_each(|(name, theirs)| {
                    let Value::Map(theirs) = theirs else {
                        panic!("no column")
                    };
                    let ours = made.points.get(name).unwrap();
                    match text(theirs, "type") {
                        Some("text") => same_texts(name, ours, theirs),
                        _ => same_numbers(name, ours, theirs),
                    }
                })
            }
        };
        if let Err(why) = check() {
            wrong.push(format!("{code}: {why}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// Gives what a case needs that is not here yet, or how it differs.
fn check(works: &Works, bench: &Bench, case: &Map) -> Result<Option<&'static str>, String> {
    match text(case, "when") {
        Some("set") => return Ok(Some("settings refused when they are typed")),
        Some("broke") => return Ok(Some("mistakes of the old app")),
        _ => {}
    }
    if text(case, "type") == Some("point_math") && text(case, "name") == Some("operation = random") {
        return Ok(Some("made by chance from more digits than the file has"));
    }
    let wires = format!("{:?}", case.get("wires"));
    let ends = |from: &str, to: &str| wires.contains(&format!("{from:?}")) && wires.contains(&format!("{to:?}"));
    match text(case, "type") {
        // where an attribute N is 0 on some points, the old app gives 0 or up, by which of its two ways it goes
        Some("value_store") if ends("pos.normal", "it.value") && ends("parts.geometry", "it.geometry") => {
            return Ok(Some("facing nowhere"));
        }
        Some("attribute_transfer") if ends("mat.matrix", "it.index") => {
            return Ok(Some("a wire that can't be used, where it isn't used"));
        }
        // the old box is that of the bricks it kept paint in
        Some("field_paint") if wires.contains("it.layers") && text(case, "name") != Some("muted") => {
            return Ok(Some("a shape with paint on it"));
        }
        _ => {}
    }
    if case.get("final").is_some() {
        return Ok(Some("the final picture"));
    }
    let mut scene = Scene::new();
    if let Some(view) = case.map("view") {
        let size = ["width", "height"].map(|name| (name.into(), view.get(name).unwrap().clone()));
        let camera = ("camera".into(), Value::Map(view.clone()));
        scene.set_top("render", Value::Map(size.into_iter().chain([camera]).collect()));
    }
    for (name, one) in case.map("nodes").unwrap().iter() {
        let Value::Map(one) = one else { panic!("no node") };
        let mut settings = one.map("params").cloned().unwrap_or_default();
        if let Some(name) = text(&settings, "image").and_then(|path| path.strip_prefix("FILES/")) {
            let files = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app/files/");
            settings.set("image", (*format!("{files}{name}")).into());
        }
        as_it_was(text(one, "type").unwrap(), &mut settings);
        let mut made = Node::new(text(one, "type").unwrap(), settings, [0.0; 2]);
        if &*made.kind == "value_image" {
            // it knew of no other way
            made.set("alpha", "channel packed".into());
        }
        if let Some(keys) = one.map("keys") {
            let mut action = Action::new("Keys");
            for (channel, keys) in keys.iter() {
                action.set_channel(channel, Some(keys.clone()));
            }
            scene.set_action("keys", Some(action));
            made.set_all("action", "keys".into());
        }
        let is_muted = one.get("muted") == Some(&Value::Bool(true));
        scene.set_node(name, if is_muted { muted(&made) } else { made });
    }
    let frame = case.get("frame").and_then(Value::number).unwrap_or(0.0);
    let mut wires = BTreeSet::new();
    for ends in case.get("wires").and_then(Value::list).unwrap_or_default() {
        let [from, to] = [0, 1].map(|i| ends.list().unwrap()[i].text().unwrap());
        if !wires.insert((from, to)) {
            continue; // the old app makes no second wire between the same two
        }
        match source(&mut scene, from, case) {
            Ok(from) => wire(&mut scene, &from, to),
            Err(later) => return Ok(Some(later)),
        }
    }
    let time = Time { frame, fps: 24.0 };
    // what comes out of a zone is read at its end
    let read_at = text(case, "read").filter(|_| text(case, "type").unwrap().ends_with("_begin"));
    let of = read_at.map_or("it", |read| read.split_once('.').unwrap().0);
    let it = want(of);
    let ends = scene.nodes().iter().filter(|(_, node)| *node.kind == *"sim_end");
    for (end, _) in ends {
        let _ = works.simulate(&scene, end, frame as i64); // what is wrong with it is asked for next
    }
    let results = works.ask_at(&scene, time, vec![it.clone()], Urgency::View);
    let outcome = &results.all[&it];
    let (result, made) = match (case.map("result"), &outcome.wrong) {
        (None, Some(_)) => return Ok(None),
        (None, None) => {
            // the old app worked a value out to write its answer down, so that is where some fail
            let outcome = outcome.data.as_ref().unwrap();
            let on = text(case, "on").unwrap_or("sheet");
            let mut all = outcome
                .iter()
                .filter(|data| matches!(data, Data::Value(_) | Data::Matrix(_)));
            if all.any(|data| on_points(bench, data, on).is_err()) {
                return Ok(None);
            }
            return Err(format!("the old app refused it: {}", text(case, "refused").unwrap()));
        }
        (Some(_), Some(wrong)) => return Err(wrong.to_string()),
        (Some(result), None) => (result, outcome.data.clone().unwrap()),
    };
    let kind = scene.kind(scene.nodes().get(of).unwrap()).unwrap();
    for (output, made) in kind.outputs.iter().zip(made.iter()) {
        let Some(want) = result.get(&output.id) else {
            if *output.id != *"own_hit" && case.get("read").is_none() && !matches!(made, Data::Nothing) {
                return Err(format!("the old app gives no {}", output.id));
            }
            continue;
        };
        same_data(bench, &output.id, made, want, case)?;
    }
    Ok(None)
}

/// What a value or the rows of a matrix are on the points of a source.
fn on_points(bench: &Bench, data: &Data, on: &str) -> Result<Vec<Column>, String> {
    let rows = match data {
        Data::Value(formula) => vec![formula.clone()],
        Data::Matrix(matrix) => matrix.iter().map(|row| Formula::together(row)).collect(),
        _ => vec![],
    };
    let on = read(bench, &format!("{on}.geometry")).unwrap();
    let names = ["1", "2", "3", "4"].into_iter().zip(rows);
    let on = on.set(bench, Domain::Point, &names.clone().collect::<Vec<_>>(), None);
    let on = on.map_err(|e| e.to_string())?;
    Ok(names.map(|(name, _)| on.points.get(name).unwrap().clone()).collect())
}

/// What the old app called the numbers of a surface, and what they are in a material.
const SURFACE: [(&str, &str); 20] = [
    ("base", "base_color"),
    ("metallic", "metallic"),
    ("roughness", "roughness"),
    ("ior", "ior"),
    ("n", "normal"),
    ("diff_rough", "diffuse_roughness"),
    ("spec_level", "specular_ior_level"),
    ("spec", "specular_tint"),
    ("transmission", "transmission_weight"),
    ("coat_w", "coat_weight"),
    ("coat_rough", "coat_roughness"),
    ("coat_ior", "coat_ior"),
    ("coat", "coat_tint"),
    ("sheen_w", "sheen_weight"),
    ("sheen_rough", "sheen_roughness"),
    ("sheen", "sheen_tint"),
    ("sss", "subsurface_weight"),
    ("aniso", "anisotropic"),
    ("axis", "tangent"),
    ("tf_ior", "thin_film_ior"),
];

/// The same surfaces, as much of each, and the same light beside them. A number that only one of the two tells has to be as usual.
fn same_shader(bench: &Bench, made: &Shader, want: &Map, case: &Map) -> Result<(), String> {
    let value = |name: &str, f: &Formula, want: &Value| {
        let Value::Map(theirs) = want else { panic!("no value") };
        let f = f.named(value_kind(theirs).unwrap());
        same_data(bench, name, &Data::Value(f), want, case)
    };
    if let Some(theirs) = want.get("lobes").and_then(Value::list) {
        return match theirs.len() == made.parts.len() {
            true => Ok(()), // inside of a bundle the old app told it in another form
            false => Err(format!("it has {} surfaces", made.parts.len())),
        };
    }
    let none = Map::default();
    let (parts, made_parts) = (want.map("parts").unwrap_or(&none), &made.parts);
    if parts.iter().count() != made_parts.len() {
        return Err(format!("it has {} surfaces", made_parts.len()));
    }
    let start = |f: &Option<Formula>| f.clone().unwrap_or_else(|| Formula::fixed(&[0.0; 3], ValueKind::Color));
    let (mut open, mut glow) = (start(&made.open), start(&made.glow));
    for (i, part) in made_parts.iter().enumerate() {
        let theirs = parts.map(&i.to_string()).unwrap();
        let mode = match part.lobe {
            Lobe::Refraction => "refraction",
            Lobe::Toon => "toon",
            Lobe::ToonShine => "toon_glossy",
            Lobe::All if part.thin && text(theirs, "mode") == Some("translucent") => "translucent",
            Lobe::All => "",
            other => panic!("the old app had no {other:?}"),
        };
        if text(theirs, "mode") != Some(mode) {
            return Err(format!("a surface is {mode:?}, not {:?}", text(theirs, "mode")));
        }
        // what the old app took apart beforehand
        let alpha = part
            .has
            .iter()
            .find(|(n, _)| *n == "alpha")
            .map(|(_, f)| f.max(0.0).min(1.0));
        let alpha = alpha.unwrap_or_else(|| 1.0.into());
        value("how much", &(&part.much * &alpha), theirs.get("weight").unwrap())?;
        open = open + &part.much * (1.0 - &alpha);
        if let Some((_, f)) = part.has.iter().find(|(n, _)| *n == "emission_color") {
            glow = glow + f * &part.much * alpha;
        }
        let has = theirs.map("has").unwrap_or(&none);
        let ours = |name: &str| part.has.iter().find(|(n, _)| *n == name).map(|(_, f)| f);
        for (old, new) in SURFACE {
            match (ours(new), has.get(old)) {
                (Some(f), Some(want)) => value(new, f, want)?,
                // left to the shape itself: it says so of old
                (None, None) | (None, Some(_)) if matches!(new, "normal" | "tangent") => {}
                (None, None) => {}
                (Some(f), None) if f.everywhere().is_some() => {}
                _ => return Err(format!("only one of the two has {new}")),
            }
        }
        if let (Some(scale), Some(radius)) = (ours("subsurface_scale"), has.get("radius")) {
            value("radius", &(ours("subsurface_radius").unwrap() * scale), radius)?;
        }
        if let (Some(film), Some(want)) = (ours("thin_film_thickness"), has.get("tf_thick")) {
            value("film", &(film * 0.001), want)?;
        }
    }
    // the light through a thin wall is worked out by the engine, with the rest of the wall
    let is_wall = made_parts.iter().any(|p| p.thin && p.lobe == Lobe::All);
    let hole = made.hole.clone().unwrap_or_else(|| 0.0.into());
    for (name, ours) in [("emit", glow), ("through", open), ("hole", hole)] {
        match want.get(name) {
            _ if is_wall && name == "through" => {}
            Some(want) => value(name, &ours, want)?,
            None => {
                let ours = on_points(bench, &Data::Value(ours), text(case, "on").unwrap_or("sheet"))?;
                if all(&ours[0]).iter().any(|x| *x != 0.0) {
                    return Err(format!("only ours has {name}"));
                }
            }
        }
    }
    same_drawing(made, want)?;
    let volume = want.map("volume").unwrap_or(&none);
    let named = FILLING
        .into_iter()
        .zip(["density", "colour", "absorb", "anisotropy", "glow"]);
    for (name, old) in named {
        match (made.filling.iter().find(|(n, _)| *n == name), volume.get(old)) {
            (None, None) => {}
            (Some((_, f)), Some(want)) => value(name, f, want)?,
            _ => return Err(format!("only one of the two has {name}")),
        }
    }
    let layers = want.map("outs").unwrap_or(&none);
    if layers.iter().count() != made.layers.len() {
        return Err(format!("it has {} layers", made.layers.len()));
    }
    made.layers
        .iter()
        .try_for_each(|(name, f)| value(name, f, layers.get(name).ok_or("no such layer")?))
}

/// The same lines around it, and the same rays that don't see it.
fn same_drawing(made: &Shader, want: &Map) -> Result<(), String> {
    let lines = made.lines.as_ref().map(|l| {
        let all: [(&str, Value); 8] = [
            ("colour", l.color.map(|x| (x * 1e6).round() / 1e6).into()),
            ("width", l.width.into()),
            ("outline", l.outline.into()),
            ("inner", l.inner.into()),
            ("crease", l.crease.into()),
            ("together", TOGETHER[usize::from(l.together)].into()),
            ("number", f64::from(l.number).into()),
            ("steady", l.steady.into()),
        ];
        all
    });
    match (&lines, want.map("lines")) {
        (None, None) => {}
        (Some(ours), Some(theirs)) => {
            for (name, ours) in ours {
                let theirs = theirs.get(name).unwrap();
                let same = match (ours.number(), theirs.number()) {
                    (Some(a), Some(b)) => a == b,
                    _ => ours == theirs,
                };
                if !same {
                    return Err(format!("{name} of its lines is {ours:?}, not {theirs:?}"));
                }
            }
        }
        _ => return Err("only one of the two has lines".into()),
    }
    let none = Map::default();
    let (seen, ours) = (want.map("seen").unwrap_or(&none), &made.unseen);
    let is = |name: &str, usual: bool| seen.get(name).map_or(usual, |v| *v == true.into());
    let by: Vec<_> = RAYS.iter().map(|(id, _)| *id).filter(|id| !is(id, true)).collect();
    let texts = [("lit_by", &ours.lit_by), ("shadows_from", &ours.shadows_from)];
    let same = by == ours.by
        && is("holdout", false) == ours.holdout
        && is("shadow_catcher", false) == ours.shadow_catcher
        && texts
            .iter()
            .all(|(id, ours)| text(seen, id).unwrap_or_default() == **ours);
    same.then_some(())
        .ok_or_else(|| format!("other rays don't see it: {ours:?}"))
}

/// `on` names the geometry on whose points a value is worked out.
fn same_data(bench: &Bench, name: &str, made: &Data, want: &Value, case: &Map) -> Result<(), String> {
    let on = text(case, "on").unwrap_or("sheet");
    let frame = case.get("frame").and_then(Value::number).unwrap_or(0.0);
    match (made, want) {
        (Data::Nothing, Value::Null) => Ok(()),
        (Data::Text(made), Value::Text(want)) if made == want => Ok(()),
        (Data::Shader(made), Value::Map(want)) => same_shader(bench, made, want, case),
        (Data::Text(made), _) => Err(format!("{name} is {made:?}, not {want:?}")),
        (Data::Geometry(made), Value::Map(want)) if want.get("counts").is_some() => {
            same(bench, text(case, "type").unwrap(), made, want, frame)
        }
        (Data::Field(made), Value::Map(want)) => same_shape(made, want, text(case, "type") == Some("field_spline")),
        (Data::Objects(made), Value::Map(want)) => same_boxes(made, want),
        (Data::Nothing, Value::Map(want))
            if text(want, "is") == Some("Bundle") && want.get("rigid_boxes").is_none() =>
        {
            Ok(())
        }
        (Data::Value(made), Value::Map(want)) => {
            if Some(made.kind()) != value_kind(want) {
                return Err(format!(
                    "{name} is of kind {:?}, not {:?}",
                    made.kind(),
                    want.get("kind")
                ));
            }
            same_numbers(name, &on_points(bench, &Data::Value(made.clone()), on)?[0], want)
        }
        (Data::Matrix(made), Value::Map(want)) if text(want, "kind") == Some("matrix") => {
            let rows: Vec<Vec<f64>> = on_points(bench, &Data::Matrix(made.clone()), on)?
                .iter()
                .map(all)
                .collect();
            let many = rows[0].len() / 4;
            let cells = (0..many).flat_map(|i| rows.iter().flat_map(move |row| &row[i * 4..][..4]));
            let cells: Vec<f64> = cells.copied().collect();
            let biggest = cells.iter().fold(0.0, |a: f64, b| a.max(b.abs()));
            near(name, 16, &cells, want, |_| biggest * 1e-5)
        }
        (Data::Bundle(made), Value::Map(want)) => {
            let ours: Vec<&str> = made.iter().map(|(name, _)| &**name).collect();
            let theirs: Vec<&str> = want.iter().map(|(name, _)| &**name).collect();
            if ours != theirs {
                return Err(format!("{name} has {ours:?}, not {theirs:?}"));
            }
            let mut pairs = made.iter().zip(want.iter());
            pairs.try_for_each(|((name, made), (_, want))| same_data(bench, name, made, want, case))
        }
        _ => Err(format!("{name} is not {want:?}")),
    }
}

/// Puts in the node that a wire comes from, and what that needs. Gives where the wire starts then, or what is not
/// here yet.
fn source(scene: &mut Scene, from: &str, case: &Map) -> Result<String, &'static str> {
    let name = from.split_once('.').unwrap().0;
    if case.map("nodes").is_some_and(|nodes| nodes.get(name).is_some()) {
        return Ok(from.into());
    }
    let made = SOURCE.get(from);
    if made.is_some_and(|made| text(made, "is") == Some("geometry")) && name != "letters" {
        node(scene, name, SOURCE_NODE[0], [(SOURCE_NODE[1], from.into())]);
        return Ok(format!("{name}.geometry")); // also of a list, which the stand-in has no output for
    }
    let one = GRAPH.map("nodes").unwrap().map(name).unwrap();
    let of = text(one, "type").unwrap();
    if codes().any(|code| code.of == of) {
        let mut settings = one.map("params").cloned().unwrap_or_default();
        as_it_was(of, &mut settings);
        scene.set_node(name, Node::new(of, settings, [0.0; 2]));
        for ends in GRAPH.get("wires").and_then(Value::list).unwrap() {
            let [from, to] = [0, 1].map(|i| ends.list().unwrap()[i].text().unwrap());
            if to.split_once('.').unwrap().0 == name {
                let from = source(scene, from, case)?;
                wire(scene, &from, to);
            }
        }
        return Ok(from.into());
    }
    Err("wired to a type that is not here yet")
}

/// The volume of the old answers, made from the ball as the old app did it: the file has not all of its voxels.
fn fog(bench: &Bench) -> Result<Geometry> {
    const WIDE: f64 = 0.15;
    const BAND: f64 = 3.0 * WIDE;
    let ball = read(bench, "ball.geometry")?.held(bench)?;
    let on = &|| Ok(());
    let faces = Triangles::new(&ball, on)?;
    let facing = Facing::new(&ball, &faces);
    let (mut voxels, mut distance) = (vec![], vec![]);
    for i in 0..19 * 19 * 19 {
        let voxel = [i / 361, i / 19 % 19, i % 19].map(|x| f64::from(x) - 9.0);
        let p = voxel.map(|x| x * WIDE);
        let near = faces.nearest(p).unwrap();
        let far = near.far.sqrt()
            * if facing.behind(&ball, &faces, p, &near) {
                -1.0
            } else {
                1.0
            };
        if far <= BAND {
            voxels.extend(voxel.map(|x| x as f32));
            distance.push(far.max(-BAND) as f32);
        }
    }
    assert_eq!(distance.len(), 493, "as many as the old app had");
    let cuts = Cuts::even(493);
    let place = voxels.iter().map(|x| (f64::from(*x) * WIDE) as f32).collect();
    let mut made = Geometry::points(Column::from_vec(bench, &cuts, 3, place)?, cuts.clone());
    let density = distance.iter().map(|d| (-d / 0.1).clamp(0.0, 1.0)).collect();
    let numbers = voxels.iter().map(|x| x + 8.0).collect();
    for (name, size, all) in [
        ("voxel", 3, numbers),
        ("density", 1, density),
        ("distance", 1, distance),
    ] {
        made.points.set(name, Column::from_vec(bench, &cuts, size, all)?);
    }
    made.points
        .set_group("gas", Column::from_vec(bench, &cuts, 1, vec![1u8; 493])?);
    let told: [(&str, &[f32]); 3] = [
        ("gas_origin", &[-1.275; 3]),
        ("gas_dx", &[WIDE as f32]),
        ("outside_distance", &[BAND as f32]),
    ];
    for (name, all) in told {
        let column = Column::from_vec(bench, &Cuts::even(1), all.len(), all.to_vec())?;
        made.whole.set(name, column);
    }
    Ok(made)
}

/// A source as geometry.
fn read(bench: &Bench, name: &str) -> Result<Geometry> {
    if name == "fog.geometry" {
        return fog(bench);
    }
    let from = &SOURCE[name];
    let many = |of: &str| from.map("counts").unwrap().get(of).and_then(Value::number).unwrap() as u64;
    let [points, corners, faces] = ["point", "vertex", "prim"].map(many);
    let mut attributes = vec![];
    for (domain, called) in Domain::ALL.into_iter().zip(DOMAINS) {
        let all = from.map("attributes").unwrap().map(called);
        for (attribute, column) in all.iter().flat_map(|all| all.iter()) {
            let Value::Map(column) = column else {
                panic!("no column")
            };
            attributes.push((domain, attribute.to_string(), column));
        }
    }
    let real = |rows: u64, column: &Map| {
        let numbers: Vec<f32> = numbers(column, rows as usize).iter().map(|x| *x as f32).collect();
        let size = if rows == 0 {
            shape(column).max(1)
        } else {
            numbers.len() / rows as usize
        };
        Column::make(bench, &Cuts::even(rows), size, move |rows| {
            Ok(numbers[rows.start as usize * size..rows.end as usize * size].to_vec())
        })
    };
    let place = attributes.iter().find(|(_, name, _)| name == "P").unwrap().2;
    let mut made = Geometry::points(real(points, place)?, Cuts::even(points));
    let whole = |name: &str, rows: u64| {
        let all: Vec<i64> = numbers(from.map(name).unwrap(), rows as usize)
            .iter()
            .map(|x| *x as i64)
            .collect();
        Column::make(bench, &Cuts::even(rows), 1, move |rows| {
            Ok(all[rows.start as usize..rows.end as usize].to_vec())
        })
    };
    let closed: Vec<u8> = numbers(from.map("prim_closed").unwrap(), faces as usize)
        .iter()
        .map(|x| *x as u8)
        .collect();
    let build = Faces {
        point: whole("vertex_point", corners)?,
        start: whole("prim_start", faces)?,
        closed: Column::make(bench, &Cuts::even(faces), 1, move |rows| {
            Ok(closed[rows.start as usize..rows.end as usize].to_vec())
        })?,
    };
    made = made.with_faces(build, Cuts::even(corners), Cuts::even(faces));
    for (domain, attribute, column) in attributes {
        let rows = made.rows(domain).many();
        let column = if let Some(texts) = texts(column, rows as usize) {
            Column::texts(bench, &Cuts::even(rows), move |rows| {
                Ok(texts[rows.start as usize..rows.end as usize].to_vec())
            })?
        } else if text(column, "type") == Some("int64") {
            let whole: Vec<i64> = numbers(column, rows as usize).iter().map(|x| *x as i64).collect();
            Column::from_vec(bench, &Cuts::even(rows), 1, whole)?
        } else {
            real(rows, column)?
        };
        made.rows_mut(domain).set(&attribute, column);
    }
    if ["sheet.geometry", "moving.geometry"].contains(&name) {
        for (name, column) in EXACT.get().unwrap().points.attributes.iter() {
            made.points.set(name, column.clone());
        }
        // white noise needs the very last digit: how far the old app's z is from the true one, in the smallest steps
        const STEPS: [i32; 12] = [-3, 0, 1, 0, -1, -1, 1, 0, -1, 0, 1, 0];
        let mut places: Vec<f32> = all(made.points.get("P").unwrap()).iter().map(|x| *x as f32).collect();
        for (place, steps) in places.chunks_mut(3).zip(STEPS) {
            let [x, y] = [place[0], place[1]].map(|x| (f64::from(x) * 1e6).round() / 1e6);
            let z = (0.2 + 0.15 * (x * 5.0).sin() + 0.1 * y) as f32;
            place[2] = f32::from_bits(z.to_bits().wrapping_add_signed(steps));
        }
        made.points
            .set("P", Column::from_vec(bench, &Cuts::even(points), 3, places)?);
    }
    for (domain, group, members) in groups(from) {
        let rows = made.rows_mut(domain);
        let members = (0..rows.many()).map(|row| u8::from(members.contains(&(row as f64))));
        let column = Column::from_vec(bench, &rows.cuts, 1, members.collect())?;
        rows.set_group(group, column);
    }
    let things: &[&str] = match name {
        "copies.geometry" => &["solid.geometry", "stick.geometry"],
        "nested.geometry" => &["copies.geometry"],
        _ => &[],
    };
    let things = things.iter().map(|name| read(bench, name).map(Arc::new));
    made.things = things.collect::<Result<_>>()?;
    Ok(made)
}

/// The rows of a column of texts.
fn texts(column: &Map, rows: usize) -> Option<Vec<Arc<str>>> {
    if text(column, "type") != Some("text") {
        return None;
    }
    Some(match (text(column, "everywhere"), column.get("rows")) {
        (Some(one), _) => vec![one.into(); rows],
        (None, Some(Value::List(all))) => all.iter().map(|t| t.text().unwrap().into()).collect(),
        _ => vec![],
    })
}

/// Each named group with the rows that are in it.
fn groups(result: &Map) -> Vec<(Domain, &str, Vec<f64>)> {
    let mut all = vec![];
    for (domain, called) in Domain::ALL.into_iter().zip(DOMAINS) {
        let named = result
            .map("groups")
            .and_then(|all| all.map(&format!("{called} groups")));
        for (name, group) in named.iter().flat_map(|all| all.iter()) {
            let Value::Map(group) = group else { panic!("no group") };
            // of a big one only the number is known
            all.extend(group.get("members").map(|all| (domain, &**name, flat(all))));
        }
    }
    all
}

fn shape(column: &Map) -> usize {
    let shape = column.get("shape").and_then(Value::list).unwrap_or_default();
    shape.get(1).and_then(Value::number).unwrap_or(1.0) as usize
}

/// Every number of a column of so many rows, where the file has them all. It has 7 digits of each, and one that was typed has 8.
fn numbers(column: &Map, rows: usize) -> Vec<f64> {
    match (column.get("everywhere"), column.get("rows")) {
        (Some(one), _) => flat(one).repeat(rows),
        (None, Some(all)) => flat(all),
        _ => vec![],
    }
}

/// A source as it is at this frame.
fn source_at(name: &str, frame: f64) -> &'static Map {
    SOURCE
        .get(&format!("{name} at {frame}"))
        .unwrap_or_else(|| &SOURCE[name])
}

fn same(bench: &Bench, of: &str, made: &Geometry, want: &Map, frame: f64) -> Result<(), String> {
    let none = Map::default();
    let counts = want.map("counts").unwrap();
    for (domain, name) in Domain::ALL.into_iter().zip(DOMAINS) {
        let rows = made.rows(domain);
        let many = counts.get(name).and_then(Value::number);
        if many.is_some_and(|many| many != rows.many() as f64) {
            return Err(format!("{} times {name}, not {many:?}", rows.many()));
        }
        // what it says itself, and what is as in a source
        let mut known: BTreeMap<String, &Map> = BTreeMap::new();
        let own = want.map("attributes").and_then(|all| all.map(name)).unwrap_or(&none);
        for (source, parts) in want.map("same_as").unwrap_or(&none).iter() {
            let from = source_at(&format!("{source}.geometry"), frame)
                .map("attributes")
                .unwrap()
                .map(name);
            let Value::Map(parts) = parts else { panic!("no parts") };
            for attribute in parts.get(name).and_then(Value::list).unwrap_or_default() {
                let attribute = attribute.text().unwrap();
                known.insert(attribute.into(), from.unwrap().map(attribute).unwrap());
            }
        }
        for (attribute, column) in own.iter() {
            let Value::Map(column) = column else {
                panic!("no column")
            };
            // the old app leaves columns without rows on curves it just made: that says nothing
            let many = column
                .get("shape")
                .and_then(Value::list)
                .and_then(|all| all[0].number());
            if many != Some(0.0) || rows.many() == 0 {
                known.insert(attribute.to_string(), column);
            }
        }
        let ours: BTreeSet<&str> = rows.attributes.iter().map(|(name, _)| &**name).collect();
        let theirs: BTreeSet<&str> = known.keys().map(String::as_str).collect();
        if rows.many() == 0 {
            continue; // attributes of nothing say nothing
        }
        if ours != theirs {
            return Err(format!("{name} has {ours:?}, not {theirs:?}"));
        }
        for (attribute, theirs) in known {
            let ours = rows.get(&attribute).unwrap();
            match text(theirs, "type") {
                Some("text") => same_texts(&attribute, ours, theirs)?,
                _ if ours.kind == ColumnKind::Text => return Err(format!("{attribute} holds text")),
                _ => same_numbers(&attribute, ours, theirs)?,
            }
        }
        // and the groups
        let mut known: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for (source, parts) in want.map("same_as").unwrap_or(&none).iter() {
            let Value::Map(parts) = parts else { panic!("no parts") };
            let named = parts.get(&format!("{name} groups")).and_then(Value::list);
            for (of, group, members) in groups(source_at(&format!("{source}.geometry"), frame)) {
                if of == domain && named.is_some_and(|all| all.iter().any(|n| n.text() == Some(group))) {
                    known.insert(group, members);
                }
            }
        }
        let own = groups(want).into_iter().filter(|(of, ..)| *of == domain);
        known.extend(own.map(|(_, group, members)| (group, members)));
        let mut ours: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for (group, column) in &rows.groups {
            let members = all(column).into_iter().enumerate().filter(|(_, x)| *x != 0.0);
            ours.insert(group, members.map(|(row, _)| row as f64).collect());
        }
        let counted = want.map("groups").and_then(|all| all.map(&format!("{name} groups")));
        for (group, known) in counted.iter().flat_map(|all| all.iter()) {
            let Value::Map(known) = known else { panic!("no group") };
            let many = ours.get(&**group).map(|all| all.len() as f64);
            if known.get("count").and_then(Value::number) != many {
                return Err(format!("{many:?} {name}s are in {group}"));
            }
            if known.get("members").is_none() {
                ours.remove(&**group);
            }
        }
        if ours != known {
            return Err(format!("the groups of {name} are {ours:?}, not {known:?}"));
        }
    }
    if let Some(things) = want.get("copies_of").and_then(Value::list) {
        let theirs: Vec<Vec<f64>> = things
            .iter()
            .map(|thing| {
                let Value::Map(thing) = thing else { panic!("no thing") };
                DOMAINS[..3]
                    .iter()
                    .map(|d| thing.get(d).unwrap().number().unwrap())
                    .collect()
            })
            .collect();
        let rows = |g: &Arc<Geometry>| Domain::ALL[..3].iter().map(|d| g.rows(*d).many() as f64).collect();
        let ours: Vec<Vec<f64>> = made.things.iter().map(rows).collect();
        if ours != theirs {
            return Err(format!("copies of things with {ours:?}, not {theirs:?}"));
        }
    } else if !made.things.is_empty() {
        return Err("the old app has no copies there".into());
    }
    if let Some(real) = want.map("made_real") {
        let ours = made.real(bench).map_err(|e| e.to_string())?;
        let counts = real.map("counts").unwrap();
        for (domain, name) in Domain::ALL.into_iter().zip(&DOMAINS[..3]) {
            if counts.get(name).unwrap().number() != Some(ours.rows(domain).many() as f64) {
                return Err(format!(
                    "made real it has {} times {name}, not {counts:?}",
                    ours.rows(domain).many()
                ));
            }
        }
        let (ours, theirs) = (ours.points.get("P").unwrap(), real.map("P").unwrap());
        let same = if made.points.get("letter").is_some() {
            same_places(&all(ours), theirs)
        } else {
            same_numbers("P", ours, theirs)
        };
        same.map_err(|why| format!("made real: {why}"))?;
    }
    let mut starts = all(&made.build.start);
    starts.push(made.corners.many() as f64);
    let ours = [all(&made.build.point), starts, all(&made.build.closed)];
    for (name, ours) in BUILD.into_iter().zip(ours) {
        // points on one plane can be faces in several ways, and which of them is the first says nothing
        if of == "shape_hull" && name == "vertex_point" {
            continue;
        }
        let mut from = want.map(name);
        for (source, parts) in want.map("same_as").unwrap_or(&none).iter() {
            let Value::Map(parts) = parts else { panic!("no parts") };
            let shape = parts.get("shape").and_then(Value::list).unwrap_or_default();
            if shape.iter().any(|part| part.text().is_some_and(|part| *part == *name)) {
                from = source_at(&format!("{source}.geometry"), frame).map(name);
            }
        }
        near(name, 1, &ours, from.unwrap(), |_| 0.0)?;
    }
    Ok(())
}

/// What the old app always did, and only a choice does now.
fn as_it_was(of: &str, settings: &mut Map) {
    match of {
        "field_spline" => settings.set("smooth", false.into()),
        "field_curve" => settings.set("corner_angle", 0.0.into()),
        _ => {}
    }
}

/// Its box, on which side of the surface 64 places around it are, and how far a few rays go until they meet it. `tight`: ours may be
/// smaller, as the old app takes the same room all around a curve, and we know how far an outline goes.
fn same_shape(made: &Arc<Shape>, want: &Map, tight: bool) -> Result<(), String> {
    let gauge = Gauge::new(made);
    let [low, high] = gauge.bounds();
    let theirs = flat(want.get("bounds").unwrap());
    let size = (0..3).map(|k| theirs[k + 3] - theirs[k]).fold(0.0, f64::max);
    let most = (size * 1e-5).max(1e-5);
    let room = if tight { size * 0.06 } else { most };
    if (0..3).any(|k| {
        let inside = [low[k] - theirs[k], theirs[k + 3] - high[k]];
        inside.iter().any(|d| *d < -most || *d > room)
    }) {
        return Err(format!("its box is {low:?} to {high:?}, not {theirs:?}"));
    }
    let none = Map::default();
    let theirs_of = want.map("tags").unwrap_or(&none);
    let mut parts: Vec<&str> = gauge.materials().iter().map(|part| &*part.by).collect();
    parts.sort_unstable();
    parts.dedup();
    if !parts
        .iter()
        .copied()
        .eq(theirs_of.iter().map(|(name, _)| &**name).collect::<BTreeSet<_>>())
    {
        return Err(format!("its parts are {parts:?}, not {theirs_of:?}"));
    }
    for part in gauge.materials() {
        let theirs = theirs_of.map(&part.by).unwrap();
        let size = |name: &str| theirs.map("bar").and_then(|bar| bar.get(name)?.number());
        let bar = part.bar.map(|bar| (bar.size, bar.long));
        if text(theirs, "material") != Some(&part.name)
            || part.thickness.is_some() != (text(theirs, "form") == Some("shell"))
            || bar.is_some() != size("length").is_some()
            || bar.is_some_and(|(a, b)| {
                (a - size("diameter").unwrap()).abs() + (b - size("length").unwrap()).abs() > most
            })
        {
            return Err(format!("{part:?} is not {theirs:?}"));
        }
    }
    let mut probe = gauge.probe();
    let on = |k: usize, i: usize| {
        let (middle, half) = ((theirs[k] + theirs[k + 3]) / 2.0, (theirs[k + 3] - theirs[k]) * 0.6);
        middle + half * (i as f64 * 2.0 / 3.0 - 1.0)
    };
    for (i, d) in flat(want.get("distance").unwrap()).into_iter().enumerate() {
        let p = [on(0, i / 16), on(1, i / 4 % 4), on(2, i % 4)];
        let ours = probe.value(p);
        if d.abs() > most && (ours < 0.0) != (d < 0.0) {
            return Err(format!("{p:?} is {ours} from it, not {d}"));
        }
    }
    for ray in want.get("rays").and_then(Value::list).unwrap() {
        let ray = ray.list().unwrap();
        let [from, way] = [0, 1].map(|i| ray[i].numbers().unwrap());
        let ours = probe.hit(from, way, f64::INFINITY).map(|found| found.far);
        let theirs = ray[2].number();
        // The old app's rays took big steps and could pass a first surface. Theirs has to lie in the shape or on it then.
        let mut passed = |b: f64| probe.value(std::array::from_fn(|i| from[i] + way[i] * b)) < 2.0 * most;
        let apart = |(a, b): (f64, f64)| a > b + 2.0 * most || b > a + 2.0 * most && !passed(b);
        if ours.is_some() != theirs.is_some() || ours.zip(theirs).is_some_and(apart) {
            return Err(format!(
                "a ray from {from:?} along {way:?} meets it after {ours:?}, not {theirs:?}"
            ));
        }
    }
    probe.check().map_err(|e| e.to_string())
}

fn all(column: &Column) -> Vec<f64> {
    match column.kind {
        ColumnKind::Real(_) => column.all::<f32>().unwrap().iter().map(|x| f64::from(*x)).collect(),
        ColumnKind::Whole => column.all::<i64>().unwrap().iter().map(|x| *x as f64).collect(),
        ColumnKind::Yes => column.all::<u8>().unwrap().iter().map(|x| f64::from(*x)).collect(),
        ColumnKind::Text => panic!("text"),
    }
}

fn same_texts(name: &str, ours: &Column, theirs: &Map) -> Result<(), String> {
    if ours.kind != ColumnKind::Text {
        return Err(format!("{name} holds no text"));
    }
    let ours = ours.all_texts().unwrap();
    let picked: Vec<Arc<str>> = match theirs.get("at") {
        Some(at) => flat(at).iter().map(|row| ours[*row as usize].clone()).collect(),
        None => ours,
    };
    let theirs = texts(theirs, picked.len()).unwrap();
    if picked == theirs {
        Ok(())
    } else {
        Err(format!("{name} is {picked:?}, not {theirs:?}"))
    }
}

/// Rigid boxes, a row for each, and what the old app has as a list.
fn same_boxes(ours: &Geometry, theirs: &Map) -> Result<(), String> {
    let theirs = theirs.get("rigid_boxes").and_then(Value::list).unwrap_or_default();
    if ours.points.many() != theirs.len() as u64 {
        return Err(format!("{} boxes, not {}", ours.points.many(), theirs.len()));
    }
    let text_of = |name: &str| ours.points.get(name).unwrap().all_texts().unwrap();
    let (names, sounds) = (text_of("name"), text_of("sound_material"));
    for (i, theirs) in theirs.iter().enumerate() {
        let Value::Map(theirs) = theirs else { panic!("no box") };
        let name = text(theirs, "name").unwrap();
        let sound = text(theirs, "sound_material").unwrap();
        if name.trim_start_matches("it") != &*names[i] || sound != &*sounds[i] {
            return Err(format!("{} {}, not {name} {sound}", names[i], sounds[i]));
        }
        let said = [
            ("P", "position"),
            ("half_extents", "half_extents"),
            ("density", "density"),
            ("velocity", "velocity"),
            ("rotation", "rotation"),
        ];
        for (name, said) in said {
            let ours = all(ours.points.get(name).unwrap());
            let theirs = flat(theirs.get(said).unwrap());
            let size = theirs.len();
            let ours = &ours[i * size..(i + 1) * size];
            if ours
                .iter()
                .zip(&theirs)
                .any(|(a, b)| (a - b).abs() > 1e-6 * b.abs().max(1.0))
            {
                return Err(format!("{name} {i} is {ours:?}, not {theirs:?}"));
            }
        }
    }
    Ok(())
}

/// The points of letters, which come in another order than in the old app: they lie in the same box, have the same middle, and each
/// that the file has is there.
fn same_places(ours: &[f64], theirs: &Map) -> Result<(), String> {
    let ours = ours.as_chunks::<3>().0;
    let end = |pick: fn(f64, f64) -> f64, from: f64| {
        ours.iter()
            .fold([from; 3], |a, b| std::array::from_fn(|k| pick(a[k], b[k])))
    };
    let middle = end(|a, b| a + b, 0.0).map(|x| x / ours.len() as f64);
    let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
    for (name, ours) in [
        ("min", end(f64::min, f64::MAX)),
        ("max", end(f64::max, f64::MIN)),
        ("mean", middle),
    ] {
        if let Some(theirs) = theirs.get(name).map(flat).filter(|theirs| !near(&ours, theirs)) {
            return Err(format!("the {name} is {ours:?}, not {theirs:?}"));
        }
    }
    let rows = theirs.get("rows").map(flat).unwrap_or_default();
    match rows
        .as_chunks::<3>()
        .0
        .iter()
        .find(|p| !ours.iter().any(|q| near(*p, q)))
    {
        Some(missing) => Err(format!("there is no point at {missing:?}")),
        None => Ok(()),
    }
}

fn same_numbers(name: &str, ours: &Column, theirs: &Map) -> Result<(), String> {
    near(name, ours.size(), &all(ours), theirs, |biggest| match name {
        "P" => (biggest * 1e-5).min((biggest * 1e-6).max(1e-5)),
        _ => (biggest * 1e-5).max(1e-9),
    })
}

/// Whether these are the numbers of a column in the file, of which a long one has only some rows. `most` says how far off a
/// number may be, from the biggest in its place.
fn near(name: &str, size: usize, ours: &[f64], file: &Map, most: impl Fn(f64) -> f64) -> Result<(), String> {
    let rows = ours.len() / size;
    let picked: Vec<usize> = match file.get("at") {
        Some(at) => flat(at).iter().map(|x| *x as usize).collect(),
        None => (0..rows).collect(),
    };
    let theirs = numbers(file, picked.len());
    if theirs.len() != picked.len() * size || picked.iter().any(|row| *row >= rows) {
        return Err(format!(
            "{name} has {rows} rows of {size}, not {} numbers",
            theirs.len()
        ));
    }
    for k in 0..size {
        let end = |of: &str, pick: fn(f64, f64) -> f64, from: f64| {
            let ours = ours.iter().skip(k).step_by(size).copied().fold(from, pick);
            (ours, file.get(of).map(|all| flat(all)[k]))
        };
        let (low, high) = (end("min", f64::min, f64::MAX), end("max", f64::max, f64::MIN));
        let biggest = theirs.iter().skip(k).step_by(size).map(|x| x.abs()).fold(0.0, f64::max);
        let biggest = [low.1, high.1]
            .into_iter()
            .flatten()
            .map(f64::abs)
            .fold(biggest, f64::max);
        let most = most(biggest);
        let rows = picked
            .iter()
            .enumerate()
            .map(|(i, row)| (ours[row * size + k], Some(theirs[i * size + k])));
        for (row, (a, b)) in rows.chain([low, high]).enumerate() {
            if b.is_some_and(|b| (a - b).abs() > most) {
                return Err(format!("{name} {row}.{k} is {a}, not {b:?}"));
            }
        }
    }
    Ok(())
}

fn flat(value: &Value) -> Vec<f64> {
    match value {
        Value::List(all) => all.iter().flat_map(flat).collect(),
        Value::Bool(yes) => vec![f64::from(u8::from(*yes))],
        value => match value.number().unwrap() {
            12345.68 => vec![12345.678],
            x => vec![x],
        },
    }
}
