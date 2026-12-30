// SPDX-License-Identifier: GPL-3.0-or-later
//! What was done, written as a script that does it again.

use std::collections::HashMap;

use orrastra_scene::{Map, Name, Scene, Value};

use crate::commands::{NODES, OBJECTS};
use crate::{Command, History, Last};

/// The steps of the history as Python, the oldest first. `scene` is the one there is now: for what was there before the first
/// step, its names are easier to read than its ids.
pub fn lines(history: &History, scene: &Scene) -> Vec<String> {
    let mut names = Names {
        made: HashMap::new(),
        used: HashMap::new(),
        scene,
    };
    let steps = history.done.iter().zip(&history.did);
    steps
        .map(|((name, _), did)| match did {
            Some(did) => names.line(did),
            None => format!("# {name}, which is more than one tool"),
        })
        .collect()
}

/// One use of a tool as Python, with the inputs that say something.
pub fn line(command: &Command, args: &Map) -> String {
    let given = args.iter().filter(|(n, v)| {
        let usual = command.inputs.iter().find(|i| i.id == **n).map(|i| &i.default);
        ***n != *"new" && usual != Some(*v)
    });
    let given: Vec<String> = given.map(|(n, v)| format!("{n}={}", python(v))).collect();
    format!("app.{}({})", command.id, given.join(", "))
}

struct Names<'a> {
    /// How the script gets at what it made.
    made: HashMap<Name, String>,
    used: HashMap<String, usize>,
    scene: &'a Scene,
}

impl Names<'_> {
    fn line(&mut self, did: &Last) -> String {
        let command = did.command;
        let mut all = vec![];
        for input in &command.inputs {
            let Some(value) = did.args.0.get(&input.id).filter(|v| **v != input.default) else {
                continue;
            };
            let text = match &*input.id {
                "new" => continue,
                id if OBJECTS.contains(&id) || NODES.contains(&id) => self.ids(value),
                _ => python(value),
            };
            all.push(format!("{}={text}", input.id));
        }
        // a script has no pick of its own at first, so it says what this worked on
        let objects = command.inputs.iter().any(|i| *i.id == *"objects");
        if objects && !all.iter().any(|a| a.starts_with("objects=")) && !did.picked.is_empty() {
            let picked = Value::List(did.picked.iter().cloned().map(Value::Text).collect());
            all.insert(0, format!("objects={}", self.ids(&picked)));
        }
        let line = format!("app.{}({})", command.id, all.join(", "));
        let objects: Vec<&Name> = did
            .made
            .iter()
            .filter(|m| self.scene.objects().get(m).is_some())
            .collect();
        let nodes: Vec<&Name> = did
            .made
            .iter()
            .filter(|m| self.scene.nodes().get(m).is_some())
            .collect();
        let given = if objects.is_empty() { &nodes } else { &objects };
        if given.is_empty() {
            return line;
        }
        let name = command.id.trim_start_matches("add_");
        let many = self.used.entry(name.into()).or_default();
        *many += 1;
        let var = if *many == 1 {
            name.into()
        } else {
            format!("{name}_{many}")
        };
        for (i, id) in given.iter().enumerate() {
            let text = if given.len() == 1 {
                var.clone()
            } else {
                format!("{var}[{i}]")
            };
            // a tool that takes a node takes the object that shows it as well
            let node = self.scene.objects().get(id).and_then(|o| o.node().cloned());
            if let Some(node) = node.filter(|n| did.made.contains(n)) {
                self.made.insert(node, text.clone());
            }
            self.made.insert((*id).clone(), text);
        }
        format!("{var} = {line}")
    }

    fn ids(&self, value: &Value) -> String {
        let one = |v: &Value| match v {
            Value::Text(id) => self.made.get(id).cloned().unwrap_or_else(|| {
                let label = self.scene.objects().get(id).and_then(|o| o.label());
                let label = label.filter(|l| self.scene.called(l).count() == 1);
                python(&Value::Text(label.unwrap_or(id).clone()))
            }),
            v => python(v),
        };
        match value {
            Value::List(all) => format!("[{}]", all.iter().map(one).collect::<Vec<_>>().join(", ")),
            v => one(v),
        }
    }
}

/// A value as Python writes it.
pub fn python(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::List(all) => format!("[{}]", all.iter().map(python).collect::<Vec<_>>().join(", ")),
        Value::Map(all) => {
            let all = all
                .iter()
                .map(|(n, v)| format!("{}: {}", python(&Value::Text(n.clone())), python(v)));
            format!("{{{}}}", all.collect::<Vec<_>>().join(", "))
        }
        v => v.write_short(), // numbers and texts are the same in both
    }
}
