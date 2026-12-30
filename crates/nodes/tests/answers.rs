// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether the nodes answer as the old app does (docs/DESIGN.md, "When a result is the same"): every case of
//! tests/old-app/answers/nodes for a type that is worked out. Its README says how to read one.

mod works;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, LazyLock};

use anyhow::Result;
use orrastra_geometry::{
    Bench, Column, ColumnKind, Compare, Cuts, Domain, Faces, Formula, Geometry, ValueKind, rows_of,
};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Call, Data, NodeCode, Sort, Time, codes};
use orrastra_scene::{Map, Node, Scene, Value, kind};

use works::{Works, muted, node, want, wire};

const DOMAINS: [&str; 4] = ["point", "vertex", "prim", "detail"];
const BUILD: [&str; 3] = ["vertex_point", "prim_start", "prim_closed"];

/// Stand in for types that are wired in and are not here themselves.
const MORE: &[NodeCode] = &[
    // a source, as the file has it
    NodeCode {
        of: "point_code",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| Ok(vec![read(call.bench, call.word("code"))?.into()]),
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
    // values that sources are made of, as far as they use them, until the nodes are here
    NodeCode {
        of: "value_compare",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| {
            let how = match call.word("operation") {
                "less_than" => Compare::Less,
                _ => Compare::Greater,
            };
            Ok(vec![Data::Value(call.value("a").is(how, call.number("than")))])
        },
    },
    NodeCode {
        of: "value_rotation",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| {
            assert_eq!(call.word("from"), "euler");
            let angles = call.vector("euler");
            Ok(vec![Data::Value(angles.to(ValueKind::Rotation))])
        },
    },
    NodeCode {
        of: "value_round",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| {
            let whole = (call.value("value") + 0.5).floor().to(ValueKind::Whole);
            Ok(vec![Data::Value(whole)])
        },
    },
    NodeCode {
        of: "value_transform",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| {
            let (turn, scale, place) = (
                rows_of(&call.turn("turn")),
                call.numbers::<3>("scale"),
                call.vector("move"),
            );
            let place: [Formula; 3] = place.picks();
            let rows = std::array::from_fn(|row| {
                std::array::from_fn(|k| match (row, k) {
                    (3, _) => Formula::number(if k == 3 { 1.0 } else { 0.0 }),
                    (_, 3) => place[row].clone(),
                    _ => &turn[row][k] * scale[k],
                })
            });
            Ok(vec![Data::Matrix(Box::new(rows))])
        },
    },
    NodeCode {
        of: "value_vector_math",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| Ok(vec![Data::Value(call.vector("a") + call.vector("b"))]),
    },
];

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
        "rotation" => Some(ValueKind::Rotation),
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
    for file in [
        "curves-and-surfaces",
        "lists-and-functions",
        "moves",
        "points",
        "shapes",
        "values",
    ] {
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
        _ => {}
    }
    let mut scene = Scene::new();
    for (name, one) in case.map("nodes").unwrap().iter() {
        let Value::Map(one) = one else { panic!("no node") };
        if one.map("keys").is_some() || one.get("keys").is_some() {
            return Ok(Some("keys"));
        }
        let settings = one.map("params").cloned().unwrap_or_default();
        let made = Node::new(text(one, "type").unwrap(), settings, [0.0; 2]);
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
        match source(&mut scene, from, frame, case) {
            Ok(from) => wire(&mut scene, &from, to),
            Err(later) => return Ok(Some(later)),
        }
    }
    let time = Time { frame, fps: 24.0 };
    let it = want("it");
    let results = works.ask_at(&scene, time, vec![it.clone()], Urgency::View);
    let outcome = &results.all[&it];
    let (result, made) = match (case.map("result"), &outcome.wrong) {
        (None, Some(_)) => return Ok(None),
        (None, None) => return Err(format!("the old app refused it: {}", text(case, "refused").unwrap())),
        (Some(_), Some(wrong)) => return Err(wrong.to_string()),
        (Some(result), None) => (result, outcome.data.clone().unwrap()),
    };
    let kind = kind(text(case, "type").unwrap()).unwrap();
    for (output, made) in kind.outputs.iter().zip(made.iter()) {
        let Some(want) = result.map(&output.id) else {
            if case.get("read").is_none() && !matches!(made, Data::Nothing) {
                return Err(format!("the old app gives no {}", output.id));
            }
            continue;
        };
        match made {
            Data::Nothing if text(want, "is") == Some("Bundle") && want.get("rigid_boxes").is_none() => {}
            Data::Geometry(made) => same(bench, made, want, frame)?,
            Data::Value(made) => {
                if Some(made.kind()) != value_kind(want) {
                    return Err(format!("{} is of kind {:?}", output.id, made.kind()));
                }
                let on = read(bench, &format!("{}.geometry", text(case, "on").unwrap_or("sheet"))).unwrap();
                let asked = [("answer", made.clone())];
                let on = on.set(bench, Domain::Point, &asked, None).map_err(|e| e.to_string())?;
                same_numbers(&output.id, on.points.get("answer").unwrap(), want)?;
            }
            Data::Objects(made) => same_boxes(made, want)?,
            Data::Field(_) => return Ok(Some("shapes, which crates/view/tests/picture.rs looks at")),
            _ => return Err(format!("nothing for {}", output.id)),
        }
    }
    Ok(None)
}

/// Puts in the node that a wire comes from, and what that needs. Gives where the wire starts then, or what is not
/// here yet.
fn source(scene: &mut Scene, from: &str, frame: f64, case: &Map) -> Result<String, &'static str> {
    let name = from.split_once('.').unwrap().0;
    let Some(made) = SOURCE.get(from) else {
        return Err("rotations and texts");
    };
    let out = match value_kind(made) {
        Some(ValueKind::Vector) => "vector",
        Some(ValueKind::Color) => "colour",
        _ => "number",
    };
    if name == "fog" {
        return Err("volumes");
    }
    if text(made, "is") == Some("geometry") {
        let at = format!("{from} at {frame}");
        let which = if SOURCE.contains_key(&at) { &at } else { from };
        node(scene, name, "point_code", [("code", which.into())]);
        return Ok(from.into());
    }
    let one = GRAPH.map("nodes").unwrap().map(name).unwrap();
    let of = text(one, "type").unwrap();
    let same = [
        "swing", "yes", "yes2", "whole", "turn", "three", "mat", "vna", "vnb", "vi", "vv",
    ]
    .contains(&name);
    if same || of == "value_attribute" || codes().any(|code| code.of == of) {
        let settings = one.map("params").cloned().unwrap_or_default();
        scene.set_node(name, Node::new(of, settings, [0.0; 2]));
        for ends in GRAPH.get("wires").and_then(Value::list).unwrap() {
            let [from, to] = [0, 1].map(|i| ends.list().unwrap()[i].text().unwrap());
            if to.split_once('.').unwrap().0 == name {
                let from = source(scene, from, frame, case)?;
                wire(scene, &from, to);
            }
        }
        return Ok(from.into());
    }
    if value_kind(made).is_none() {
        return Err("rotations and texts");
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
    let on_faces = nodes.map("params").and_then(|all| text(all, "on")) == Some("prim")
        || text(nodes, "type") == Some("material_change");
    let is_muted = nodes.get("muted") == Some(&Value::Bool(true));
    let goes_on = is_muted && matches!(value_kind(made), Some(ValueKind::Whole | ValueKind::Yes));
    if elsewhere && case.map("result").is_some() || on_faces || goes_on {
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
            attributes.push((domain, attribute.to_string(), column));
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

fn same(bench: &Bench, made: &Geometry, want: &Map, frame: f64) -> Result<(), String> {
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
        let ours: BTreeSet<&str> = ours.into_iter().filter(|name| !name.contains('.')).collect();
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
        same_numbers("P", ours.points.get("P").unwrap(), real.map("P").unwrap())
            .map_err(|why| format!("made real: {why}"))?;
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
                from = source_at(&format!("{source}.geometry"), frame).map(name);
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
