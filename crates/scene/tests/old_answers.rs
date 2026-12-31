// SPDX-License-Identifier: GPL-3.0-or-later
//! The old app's answers in `tests/old-app` leave nothing out: a gap there would let a wrong node pass unseen.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use orrastra_scene::{Map, Value};

fn read(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/old-app")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn lines(name: &str) -> Vec<Map> {
    let line = |l| match Value::read(l) {
        Ok(Value::Map(line)) => line,
        other => panic!("{name}: {other:?}"),
    };
    read(name).lines().map(line).collect()
}

/// The lines of `coming.tsv`: (node or command, name, stage).
fn coming() -> Vec<(String, String, String)> {
    let text = read("coming.tsv");
    let rows: Vec<&str> = text.lines().collect();
    assert!(
        rows.is_sorted(),
        "coming.tsv is kept in order, so two changes to it seldom meet"
    );
    rows.iter()
        .map(|row| {
            let cells: Vec<&str> = row.split('\t').collect();
            assert!(
                cells.len() == 4 && ["2", "3", "4", "5", "dropped"].contains(&cells[2]),
                "coming.tsv: {row:?} is not kind, name, stage, group"
            );
            (cells[0].into(), cells[1].into(), cells[2].into())
        })
        .collect()
}

#[test]
fn every_old_node_type_and_command_has_a_stage_or_is_dropped() {
    let told: Vec<(String, String)> = coming().into_iter().map(|(kind, name, _)| (kind, name)).collect();
    let mut old = Vec::new();
    for (kind, key, file) in [
        ("command", "command", "answers/commands.jsonl"),
        ("node", "type", "answers/node-types.jsonl"),
    ] {
        old.extend(
            lines(file)
                .iter()
                .map(|row| (kind.to_string(), row.text(key).unwrap().to_string())),
        );
    }
    old.sort();
    assert_eq!(told, old);
}

#[test]
fn every_node_type_of_stage_2_was_asked_everything() {
    let stage_2: BTreeSet<String> = coming()
        .into_iter()
        .filter(|(kind, _, stage)| kind == "node" && stage == "2")
        .map(|(_, name, _)| name)
        .collect();
    let mut cases: BTreeMap<String, Vec<Map>> = BTreeMap::new();
    for family in [
        "curves-and-surfaces",
        "lists-and-functions",
        "moves",
        "near-and-volumes",
        "points",
        "scene",
        "shapes",
        "texts",
        "values",
        "zones",
    ] {
        for case in lines(&format!("answers/nodes/{family}.jsonl")) {
            cases
                .entry(case.text("type").unwrap().to_string())
                .or_default()
                .push(case);
        }
    }
    let unasked: Vec<&String> = stage_2.iter().filter(|name| !cases.contains_key(*name)).collect();
    assert!(unasked.is_empty(), "no cases for {unasked:?}");

    let mut missing = Vec::new();
    for kind in lines("answers/node-types.jsonl") {
        let name = kind.text("type").unwrap();
        let Some(cases) = cases.get(&**name) else { continue };
        let fine: Vec<&Map> = cases.iter().filter(|c| c.get("result").is_some()).collect();
        let settings = kind.map("settings").unwrap();
        let takes_nothing = kind.get("inputs").and_then(Value::list).unwrap().is_empty();
        for frame in [0.0, 1.0, 24.0] {
            if !fine
                .iter()
                .any(|c| c.get("frame").map_or(0.0, |f| f.number().unwrap()) == frame)
            {
                missing.push(format!("{name}: an answer at frame {frame}"));
            }
        }
        if !takes_nothing
            && fine
                .iter()
                .all(|c| c.get("wires").and_then(Value::list).unwrap().is_empty())
        {
            missing.push(format!("{name}: an answer with something wired in"));
        }
        for (setting, spec) in settings.iter() {
            let Value::Map(spec) = spec else {
                panic!("{name}: {setting}")
            };
            let usual = spec.get("default").unwrap();
            let given = |c: &&Map| {
                let node = c.map("nodes").and_then(|n| n.map("it")).unwrap();
                node.map("params").and_then(|p| p.get(setting)).unwrap_or(usual).clone()
            };
            let seen: Vec<Value> = fine.iter().map(given).collect();
            if let Some(choices) = spec.get("choices").and_then(Value::list) {
                let gone = choices.iter().filter(|c| !seen.contains(c));
                missing.extend(gone.map(|c| format!("{name}: {setting} = {}", c.text().unwrap())));
                continue;
            }
            let others: BTreeSet<String> = seen.iter().filter(|v| *v != usual).map(|v| format!("{v:?}")).collect();
            let numbers = spec.get("toggle").is_none() && spec.get("text").is_none();
            if others.len() < if numbers { 2 } else { 1 } {
                missing.push(format!("{name}: other values of {setting}"));
            }
        }
        // whatever takes an input or a setting can be given a wrong one
        if !(settings.is_empty() && takes_nothing) && cases.iter().all(|c| c.get("refused").is_none()) {
            missing.push(format!("{name}: something it refuses"));
        }
    }
    assert!(
        missing.is_empty(),
        "not in tests/old-app/answers/nodes:\n{}",
        missing.join("\n")
    );
}
