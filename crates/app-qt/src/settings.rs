// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings page: the node that was picked last and the steps it is made of, one box each.

use std::collections::HashSet;

use orrastra_core::State;
use orrastra_scene::{Kind, Name, Range, Setting, Value, kind};

const BOXES: usize = 24; // more steps than this are for the node editor

/// One line of the page: the head of a box, or a setting (one number of it, when it has several).
#[derive(Clone, Default)]
pub struct Entry {
    pub what: What,
    pub label: String,
    /// The label by itself, without the lines above: for screen readers.
    pub said: String,
    pub node: Name,
    pub setting: Name,
    /// Which of its numbers; -1 when it has one value.
    pub part: i32,
    pub value: String,
    pub number: f64,
    /// Where it lies in its usual range, 0 to 1; -1 without one.
    pub fill: f64,
    pub step: f64,
    pub low: f64,
    pub high: f64,
    pub help: Name,
    pub on: bool,
    pub changed: bool,
    pub open: bool,
    /// The last line of its box.
    pub last: bool,
}

#[derive(Clone, Default, PartialEq)]
pub enum What {
    #[default]
    Title,
    Number,
    Choice(Vec<Name>),
    Switch,
    Text,
}

/// `turned` are the boxes the person has opened or closed; without that, the first few are open.
pub fn entries(state: &State, turned: &HashSet<Name>) -> Vec<Entry> {
    let Some(first) = state.picked.last() else {
        return vec![];
    };
    let mut all = vec![];
    let (mut seen, mut next) = (HashSet::new(), std::collections::VecDeque::from([first.clone()]));
    while let Some(name) = next.pop_front() {
        let Some(node) = state.scene.nodes().get(&name) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        if seen.len() > BOXES {
            break;
        }
        next.extend(state.scene.wires_in(&name).map(|w| w.from.clone()));
        let kind = kind(&node.kind);
        let open = (seen.len() <= 2) != turned.contains(&name);
        all.push(Entry {
            label: kind.map_or(node.kind.to_string(), |k| k.name.to_string()),
            node: name.clone(),
            open,
            ..Entry::default()
        });
        for setting in kind.iter().flat_map(|k| &k.settings).filter(|_| open) {
            let value = node.setting(&setting.id).unwrap_or(&setting.default);
            one(&mut all, &name, setting, value);
        }
        if let Some(line) = all.last_mut() {
            line.last = true;
        }
    }
    all
}

fn one(all: &mut Vec<Entry>, node: &Name, setting: &Setting, value: &Value) {
    let base = Entry {
        label: setting.name.to_string(),
        said: setting.name.to_string(),
        node: node.clone(),
        setting: setting.id.clone(),
        part: -1,
        help: setting.help.clone(),
        fill: -1.0,
        ..Entry::default()
    };
    match &setting.kind {
        Kind::Number(r) => all.push(number(base, r, setting, value, &setting.default)),
        Kind::Numbers(r) => {
            let (values, defaults) = (
                value.list().unwrap_or_default(),
                setting.default.list().unwrap_or_default(),
            );
            for (i, (value, default)) in values.iter().zip(defaults).enumerate() {
                let axis = match defaults.len() {
                    2..=4 => ["X", "Y", "Z", "W"][i].to_owned(),
                    _ => (i + 1).to_string(),
                };
                let mut entry = number(base.clone(), r, setting, value, default);
                entry.said = format!("{} {axis}", setting.name);
                entry.label = if i == 0 { entry.said.clone() } else { axis };
                entry.part = i as i32;
                all.push(entry);
            }
        }
        Kind::Choice(choices) => all.push(Entry {
            what: What::Choice(choices.clone()),
            value: value.text().unwrap_or_default().to_owned(),
            changed: *value != setting.default,
            ..base
        }),
        Kind::Switch => all.push(Entry {
            what: What::Switch,
            on: *value == Value::Bool(true),
            changed: *value != setting.default,
            ..base
        }),
        Kind::Text => all.push(Entry {
            what: What::Text,
            value: value.text().unwrap_or_default().to_owned(),
            changed: *value != setting.default,
            ..base
        }),
    }
}

fn number(base: Entry, range: &Range, setting: &Setting, value: &Value, default: &Value) -> Entry {
    let number = value.number().unwrap_or_default();
    let unit = if setting.unit.is_empty() { "" } else { " " };
    Entry {
        what: What::Number,
        value: format!("{number:.*}{unit}{}", range.decimals, setting.unit),
        number,
        fill: range
            .usual
            .filter(|_| base.part < 0 && matches!(setting.kind, Kind::Number(_)))
            .map_or(-1.0, |[a, b]| ((number - a) / (b - a)).clamp(0.0, 1.0)),
        step: range.step,
        low: range.min.max(-1e12),
        high: range.max.min(1e12),
        changed: default.number() != Some(number),
        ..base
    }
}

/// What a person typed, as a value for this setting. Numbers may have a unit behind them and a comma for a point.
pub fn typed(state: &State, node: &str, id: &str, part: i32, text: &str) -> Result<Value, String> {
    let node = state.scene.nodes().get(node).ok_or("It is gone")?;
    let setting = kind(&node.kind).and_then(|k| k.setting(id)).ok_or("It is gone")?;
    let number = || {
        let text = text.trim().trim_end_matches(&*setting.unit).trim().replace(',', ".");
        let number = text.parse::<f64>().ok().filter(|x| x.is_finite());
        number.ok_or_else(|| format!("{} takes a number", setting.name))
    };
    Ok(match &setting.kind {
        Kind::Number(_) => Value::Real(number()?),
        Kind::Numbers(_) => {
            let mut all = node
                .setting(id)
                .unwrap_or(&setting.default)
                .list()
                .unwrap_or_default()
                .to_vec();
            *all.get_mut(part as usize).ok_or("It is gone")? = Value::Real(number()?);
            Value::List(all.into())
        }
        Kind::Switch => Value::Bool(text == "true"),
        Kind::Choice(_) | Kind::Text => text.into(),
    })
}

/// For a form that asks for the inputs of a command: from text, by the kind of input.
pub fn input(setting: &Setting, text: &str) -> Value {
    match &setting.kind {
        Kind::Numbers(_) => {
            let parts = text.split([' ', ';']).filter(|t| !t.is_empty());
            Value::List(
                parts
                    .filter_map(|t| t.replace(',', ".").parse().ok())
                    .map(Value::Real)
                    .collect(),
            )
        }
        _ if text.is_empty() => setting.default.clone(),
        Kind::Number(_) => text.trim().replace(',', ".").parse().map_or(Value::Null, Value::Real),
        Kind::Switch => Value::Bool(text == "true"),
        Kind::Choice(_) | Kind::Text => match text.parse::<f64>() {
            Ok(number) if &*setting.id == "value" => Value::Real(number), // of any setting
            _ => text.into(),
        },
    }
}
