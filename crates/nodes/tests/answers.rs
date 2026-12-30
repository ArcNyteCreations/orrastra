// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether the nodes answer as the old app does (docs/DESIGN.md, "When a result is the same").

mod works;

use orrastra_geometry::{ColumnKind, Domain, Geometry};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time};
use orrastra_scene::{Map, Node, Scene, Value};

use works::{Works, muted, want, wire};

#[test]
fn nodes_answer_as_the_old_app() {
    let file = std::env::var("ANSWERS").unwrap();
    let works = Works::new(4, 1 << 30, &[]);
    let (mut all, mut wrong) = (0, vec![]);
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let Value::Map(case) = Value::read(line).unwrap() else {
            panic!("not a case")
        };
        all += 1;
        if let Err(why) = check(&works, &case) {
            wrong.push(format!("{}: {why}", case.text("name").unwrap()));
        }
    }
    assert!(
        all > 0 && wrong.is_empty(),
        "{} of {all} wrong: {wrong:#?}",
        wrong.len()
    );
}

fn check(works: &Works, case: &Map) -> Result<(), String> {
    let list = |name: &str| case.get(name).and_then(Value::list).unwrap_or_default();
    let mut scene = Scene::new();
    for node in list("nodes") {
        let Value::Map(node) = node else { panic!("no node") };
        let settings = node.map("params").cloned().unwrap_or_default();
        let made = Node::new(node.text("type").unwrap(), settings, [0.0; 2]);
        let made = if node.get("flags").is_some() {
            muted(&made)
        } else {
            made
        };
        scene.set_node(node.text("id").unwrap(), made);
    }
    for ends in list("wires") {
        let [from, out, to, into] = [0, 1, 2, 3].map(|i| ends.list().unwrap()[i].text().unwrap());
        wire(&mut scene, &format!("{from}.{out}"), &format!("{to}.{into}"));
    }
    let time = Time {
        frame: case.get("frame").and_then(Value::number).unwrap_or(0.0),
        fps: 24.0,
    };
    let last = want(case.text("last").unwrap());
    let results = works.ask_at(&scene, time, vec![last.clone()], Urgency::View);
    let outcome = &results.all[&last];
    match (case.map("result"), &outcome.wrong) {
        (None, Some(_)) => Ok(()),
        (None, None) => Err("the old app refused it".into()),
        (Some(_), Some(wrong)) => Err(wrong.to_string()),
        (Some(want), None) => {
            let made = outcome
                .data
                .iter()
                .flat_map(|all| all.iter())
                .find_map(|data| match data {
                    Data::Geometry(geometry) => Some(geometry),
                    _ => None,
                });
            same(made.expect("a geometry"), want)
        }
    }
}

fn same(made: &Geometry, want: &Map) -> Result<(), String> {
    let known = want.map("attributes").unwrap();
    for (domain, name) in Domain::ALL.into_iter().zip(["point", "vertex", "prim", "detail"]) {
        let none = Map::default();
        let known = known.map(name).unwrap_or(&none);
        let rows = made.rows(domain);
        let names = |all: Vec<&str>| {
            let mut all = all;
            all.sort_unstable();
            all.join(" ")
        };
        let ours = names(rows.attributes.iter().map(|(n, _)| &**n).collect());
        let theirs = names(known.iter().map(|(n, _)| &**n).collect());
        if ours != theirs {
            return Err(format!("{name} has {ours}, not {theirs}"));
        }
        for (attribute, theirs) in known.iter() {
            let Value::Map(theirs) = theirs else {
                panic!("no column")
            };
            let column = rows.get(attribute).unwrap();
            let ours: Vec<f64> = match column.kind {
                ColumnKind::Real(_) => column.all::<f32>().unwrap().iter().map(|x| f64::from(*x)).collect(),
                ColumnKind::Whole => column.all::<i64>().unwrap().iter().map(|x| *x as f64).collect(),
                ColumnKind::Yes => column.all::<u8>().unwrap().iter().map(|x| f64::from(*x)).collect(),
            };
            let theirs = flat(theirs.get("rows").unwrap());
            let size = column.size();
            if ours.len() != theirs.len() {
                return Err(format!("{attribute} has {} numbers, not {}", ours.len(), theirs.len()));
            }
            for k in 0..size {
                let both = || ours.iter().zip(&theirs).skip(k).step_by(size);
                let biggest = both().map(|(_, b)| b.abs()).fold(0.0, f64::max);
                let mut most = biggest * 1e-5;
                if &**attribute == "P" {
                    most = most.min((biggest * 1e-6).max(1e-5));
                }
                for (row, (a, b)) in both().enumerate() {
                    if (a - b).abs() > most {
                        return Err(format!("{attribute} {row}.{k} is {a}, not {b}"));
                    }
                }
            }
        }
    }
    let whole = |c: &orrastra_geometry::Column| c.all::<i64>().unwrap().iter().map(|x| *x as f64).collect::<Vec<_>>();
    let mut starts = whole(&made.build.start);
    starts.push(made.corners.many() as f64);
    let closed: Vec<f64> = made
        .build
        .closed
        .all::<u8>()
        .unwrap()
        .iter()
        .map(|x| f64::from(*x))
        .collect();
    let build = [
        ("vertex_point", whole(&made.build.point)),
        ("prim_start", starts),
        ("prim_closed", closed),
    ];
    for (name, ours) in build {
        let theirs = flat(want.get(name).unwrap());
        if ours != theirs {
            return Err(format!("{name} is {ours:?}, not {theirs:?}"));
        }
    }
    Ok(())
}

fn flat(value: &Value) -> Vec<f64> {
    match value {
        Value::List(all) => all.iter().flat_map(flat).collect(),
        Value::Bool(yes) => vec![f64::from(u8::from(*yes))],
        value => vec![value.number().unwrap()],
    }
}
