// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether the nodes answer as the old app does (docs/DESIGN.md, "When a result is the same"): every case of
//! tests/old-app/answers/nodes for a type that is worked out. Its README says how to read one.

mod works;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use anyhow::Result;
use orrastra_geometry::{Bench, Column, ColumnKind, Cuts, Domain, Faces, Formula, Geometry, ValueKind};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Call, Data, NodeCode, Reads, Sort, Time, codes};
use orrastra_scene::{Action, Map, Node, Scene, Value};

use works::{Works, muted, node, want, wire};

const DOMAINS: [&str; 4] = ["point", "vertex", "prim", "detail"];
const BUILD: [&str; 3] = ["vertex_point", "prim_start", "prim_closed"];

/// Stand in for types that are wired in and are not here themselves.
const MORE: &[NodeCode] = &[
    // a source, as the file has it
    NodeCode {
        of: "point_code",
        version: 1,
        reads: &[Reads::Time],
        sort: Sort::Rows,
        work: |call| match call.word("code") {
            "moving.geometry" => moving(call),
            name => Ok(vec![read(call.bench, name)?.into()]),
        },
    },
    NodeCode {
        of: "value_attribute",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call: &Call| {
            let kinds = [ValueKind::Color, ValueKind::Vector, ValueKind::Number];
            let of = |kind| Data::Value(Formula::attribute(call.word("name"), kind, [0.0; 3]));
            Ok(kinds.map(of).into())
        },
    },
    // what the zones have between their ends
    NodeCode {
        of: "transform_geometry",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            let (sin, cos) = call.numbers::<3>("rotate")[2].to_radians().sin_cos();
            let size = call.numbers("scale");
            let turned = |v: Formula| {
                let [x, y, z] = [0, 1, 2].map(|i| v.pick(i));
                Formula::join([x.clone() * cos - y.clone() * sin, x * sin + y * cos, z])
            };
            let place = turned(Formula::place() * Formula::vector(size)) + Formula::vector(call.numbers("translate"));
            let speed = turned(Formula::attribute("v", ValueKind::Vector, [0.0; 3]));
            let (geometry, all) = (call.geometry("geometry")?, [("P", place), ("v", speed)]);
            let many = 1 + usize::from(geometry.points.get("v").is_some());
            let made = geometry.set(call.bench, Domain::Point, &all[..many], None)?;
            Ok(vec![made.into()])
        },
    },
];

/// The source that moves, which is wanted at frames the file does not have: what its line of code does to the sheet.
fn moving(call: &Call) -> Result<Vec<Data>> {
    let (place, time) = (Formula::place(), call.time());
    let along = Formula::vector([0.1 * time.seconds(), 0.02 * time.frame, 0.0]);
    let up = place.pick(0) * (0.3 * (3.0 * time.seconds()).sin());
    let place = place + along + Formula::join([Formula::number(0.0), Formula::number(0.0), up]);
    let sheet = read(call.bench, "sheet.geometry")?;
    Ok(vec![
        sheet.set(call.bench, Domain::Point, &[("P", place)], None)?.into(),
    ])
}

/// The nodes that are wired in.
static GRAPH: LazyLock<Map> = LazyLock::new(|| match Value::read(&read_file("sources.json")).unwrap() {
    Value::Map(graph) => graph,
    _ => panic!("no nodes"),
});

/// What comes out of each source, by "name.output", all rows of it.
static SOURCE: LazyLock<HashMap<String, Map>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    for line in lines("sources.jsonl") {
        for (out, result) in line.map("result").unwrap().iter() {
            if let Value::Map(result) = result {
                let name = format!("{}.{out}", text(&line, "source").unwrap());
                all.insert(name, result.clone());
            }
        }
    }
    all
});

fn read_file(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/answers/nodes");
    std::fs::read_to_string(folder.join(name)).unwrap()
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
        _ => None,
    }
}

#[test]
fn nodes_answer_as_the_old_app() {
    let works = Works::new(4, 1 << 30, MORE);
    let bench = works.bench();
    let here: BTreeSet<&str> = codes().map(|code| code.of).collect();
    let mut seen = BTreeSet::new();
    let (mut checked, mut later, mut wrong) = (BTreeMap::new(), BTreeMap::new(), vec![]);
    for file in ["curves-and-surfaces", "moves", "points", "shapes", "values", "zones"] {
        for case in lines(&format!("{file}.jsonl")) {
            let of = text(&case, "type").unwrap();
            if !here.contains(of) {
                continue;
            }
            seen.insert(of.to_string());
            match check(&works, &bench, &case) {
                Ok(None) => *checked.entry(of.to_string()).or_insert(0) += 1,
                Ok(Some(what)) => *later.entry(what).or_insert(0) += 1,
                Err(why) => wrong.push(format!("{of}, {}: {why}", text(&case, "name").unwrap())),
            }
        }
    }
    println!("checked: {checked:?}\nnot yet: {later:?}");
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
    assert_eq!(seen.len(), here.len(), "no case for some");
}

/// Gives what a case needs that is not here yet, or how it differs.
fn check(works: &Works, bench: &Bench, case: &Map) -> Result<Option<&'static str>, String> {
    match text(case, "when") {
        Some("set") => return Ok(Some("settings refused when they are typed")),
        Some("broke") => return Ok(Some("mistakes of the old app")),
        _ => {}
    }
    let mut scene = Scene::new();
    for (name, one) in case.map("nodes").unwrap().iter() {
        let Value::Map(one) = one else { panic!("no node") };
        let settings = one.map("params").cloned().unwrap_or_default();
        let mut made = Node::new(text(one, "type").unwrap(), settings, [0.0; 2]);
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
    let results = works.ask_at(&scene, time, vec![it.clone()], Urgency::View);
    let outcome = &results.all[&it];
    let (result, made) = match (case.map("result"), &outcome.wrong) {
        (None, Some(_)) => return Ok(None),
        (None, None) if text(case, "refused").unwrap().contains("string[") => return Ok(Some("columns of text")),
        (None, None) => return Err(format!("the old app refused it: {}", text(case, "refused").unwrap())),
        (Some(_), Some(_)) if text(case, "name") == Some("attribute = material") => return Ok(Some("columns of text")),
        (Some(_), Some(wrong)) => return Err(wrong.to_string()),
        (Some(result), None) => (result, outcome.data.clone().unwrap()),
    };
    let kind = scene.kind(scene.nodes().get(of).unwrap()).unwrap();
    for (output, made) in kind.outputs.iter().zip(made.iter()) {
        let Some(want) = result.map(&output.id) else {
            if case.get("read").is_none() && !matches!(made, Data::Nothing) {
                return Err(format!("the old app gives no {}", output.id));
            }
            continue;
        };
        match made {
            Data::Geometry(_) if want.get("copies_of").is_some() => return Ok(Some("copies")),
            Data::Geometry(made) => same(made, want)?,
            Data::Value(made) => {
                if Some(made.kind()) != value_kind(want) {
                    return Err(format!("{} is of kind {:?}", output.id, made.kind()));
                }
                let on = read(bench, &format!("{}.geometry", text(case, "on").unwrap_or("sheet"))).unwrap();
                let asked = [("answer", made.clone())];
                let on = on.set(bench, Domain::Point, &asked, None).map_err(|e| e.to_string())?;
                same_numbers(&output.id, on.points.get("answer").unwrap(), want)?;
            }
            Data::Nothing if text(want, "is") == Some("Bundle") => {} // none, and what holds them is not here yet
            Data::Field(_) => return Ok(Some("shapes, which crates/view/tests/picture.rs looks at")),
            _ => return Err(format!("nothing for {}", output.id)),
        }
    }
    Ok(None)
}

/// Puts in the node that a wire comes from, and what that needs. Gives where the wire starts then, or what is not
/// here yet.
fn source(scene: &mut Scene, from: &str, case: &Map) -> Result<String, &'static str> {
    let name = from.split_once('.').unwrap().0;
    if case.map("nodes").unwrap().get(name).is_some() {
        return Ok(from.into());
    }
    let made = &SOURCE[from];
    let out = match value_kind(made) {
        Some(ValueKind::Vector) => "vector",
        Some(ValueKind::Color) => "colour",
        _ => "number",
    };
    if text(made, "is") == Some("geometry") {
        node(scene, name, "point_code", [("code", from.into())]);
        return Ok(from.into());
    }
    let one = GRAPH.map("nodes").unwrap().map(name).unwrap();
    let of = text(one, "type").unwrap();
    if of == "value_attribute" || codes().any(|code| code.of == of) {
        let settings = one.map("params").cloned().unwrap_or_default();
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
    if value_kind(made).is_none() {
        return Err("matrices and texts");
    }
    // its numbers are known on the points of the sheet and nowhere else
    let wires = case.get("wires").and_then(Value::list).unwrap_or_default();
    let elsewhere = wires.iter().any(|ends| {
        let from = ends.list().unwrap()[0].text().unwrap();
        SOURCE
            .get(from)
            .is_some_and(|made| text(made, "is") == Some("geometry"))
            && from != "sheet.geometry"
    });
    let nodes = case.map("nodes").unwrap().map("it").unwrap();
    let on_faces = nodes.map("params").and_then(|all| text(all, "on")) == Some("prim");
    if elsewhere || on_faces {
        return Err("wired to values that are not here");
    }
    let name = from.replace('.', " ");
    node(scene, &name, "value_attribute", [("name", from.into())]);
    Ok(format!("{name}.{out}"))
}

/// A source as geometry. The sheet also has what each value source gives on its points, for the stand-ins to read.
fn read(bench: &Bench, name: &str) -> Result<Geometry> {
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
            if text(column, "type") != Some("text") {
                attributes.push((domain, attribute.to_string(), column));
            }
        }
    }
    if name == "sheet.geometry" {
        let values = SOURCE.iter().filter(|(_, value)| value_kind(value).is_some());
        let values = values.map(|(name, value)| (Domain::Point, name.clone(), value));
        attributes.extend(values.filter(|(.., value)| !numbers(value, points as usize).is_empty()));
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
        made.rows_mut(domain).set(&attribute, real(rows, column)?);
    }
    Ok(made)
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

fn same(made: &Geometry, want: &Map) -> Result<(), String> {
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
            let from = SOURCE[&format!("{source}.geometry")]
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
            known.insert(attribute.to_string(), column);
        }
        known.retain(|_, column| text(column, "type") != Some("text"));
        let ours: BTreeSet<&str> = rows.attributes.iter().map(|(name, _)| &**name).collect();
        let ours: BTreeSet<&str> = ours.into_iter().filter(|name| !SOURCE.contains_key(*name)).collect();
        let theirs: BTreeSet<&str> = known.keys().map(String::as_str).collect();
        if ours != theirs {
            return Err(format!("{name} has {ours:?}, not {theirs:?}"));
        }
        for (attribute, theirs) in known {
            same_numbers(&attribute, rows.get(&attribute).unwrap(), theirs)?;
        }
    }
    let mut starts = all(&made.build.start);
    starts.push(made.corners.many() as f64);
    let ours = [all(&made.build.point), starts, all(&made.build.closed)];
    for (name, ours) in BUILD.into_iter().zip(ours) {
        let mut from = want.map(name);
        for (source, parts) in want.map("same_as").unwrap_or(&none).iter() {
            let Value::Map(parts) = parts else { panic!("no parts") };
            let shape = parts.get("shape").and_then(Value::list).unwrap_or_default();
            if shape.iter().any(|part| part.text().is_some_and(|part| *part == *name)) {
                from = SOURCE[&format!("{source}.geometry")].map(name);
            }
        }
        near(name, 1, &ours, from.unwrap(), |_| 0.0)?;
    }
    Ok(())
}

fn all(column: &Column) -> Vec<f64> {
    match column.kind {
        ColumnKind::Real(_) => column.all::<f32>().unwrap().iter().map(|x| f64::from(*x)).collect(),
        ColumnKind::Whole => column.all::<i64>().unwrap().iter().map(|x| *x as f64).collect(),
        ColumnKind::Yes => column.all::<u8>().unwrap().iter().map(|x| f64::from(*x)).collect(),
    }
}

fn same_numbers(name: &str, ours: &Column, theirs: &Map) -> Result<(), String> {
    near(name, ours.size(), &all(ours), theirs, |biggest| match name {
        "P" => (biggest * 1e-5).min((biggest * 1e-6).max(1e-5)),
        _ => biggest * 1e-5,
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
