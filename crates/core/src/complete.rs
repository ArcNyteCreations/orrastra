// SPDX-License-Identifier: GPL-3.0-or-later
//! What a line of Python that is being typed can go on with: tools, their inputs, choices, and the names of things.

use orrastra_scene::{Kind, Scene};

use crate::commands::{COLLECTIONS, MATERIALS, NODES, OBJECTS};
use crate::{command, commands};

/// The most that is offered; more than that nobody reads.
const MOST: usize = 200;

/// One way to go on: what comes in place of the letters that were typed, and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub text: String,
    pub help: String,
}

/// How many bytes at the end of `before`, the line up to the cursor, go, and what can come in their place. Those that begin with
/// what was typed come first.
pub fn complete(before: &str, scene: &Scene) -> (usize, Vec<Offered>) {
    let one = |text: String, help: &str| Offered {
        text,
        help: help.into(),
    };
    let (call, quoted) = open_call(before);
    if let Some(from) = quoted {
        // a text: one of the choices, or the name of something in the scene
        let typed = &before[from + 1..];
        let quote = &before[from..=from];
        let input = call.and_then(|(id, _)| command(id)).and_then(|c| {
            let name = before[..from]
                .trim_end()
                .trim_end_matches('[')
                .trim_end()
                .strip_suffix('=')?;
            let name = &name[start_of_word(name)..];
            c.inputs.iter().find(|i| *i.id == *name)
        });
        let Some(input) = input else { return (0, vec![]) };
        let all: Vec<Offered> = match &input.kind {
            Kind::Choice(all) => all.iter().map(|c| one(format!("{c}{quote}"), "")).collect(),
            _ if OBJECTS.contains(&&*input.id) => {
                let all = scene.objects().iter().map(|(id, _)| scene.label(id));
                all.map(|label| one(format!("{label}{quote}"), "Object")).collect()
            }
            _ if COLLECTIONS.contains(&&*input.id) => {
                let all = scene.collections().iter().filter_map(|(_, c)| c.label());
                all.map(|label| one(format!("{label}{quote}"), "Collection")).collect()
            }
            _ if MATERIALS.contains(&&*input.id) => {
                let all = scene.materials().iter().filter_map(|(_, m)| m.label());
                all.map(|label| one(format!("{label}{quote}"), "Material")).collect()
            }
            _ if NODES.contains(&&*input.id) => {
                let all = scene.nodes().iter();
                all.map(|(id, n)| one(format!("{id}{quote}"), &n.kind)).collect()
            }
            _ => vec![],
        };
        return (typed.len(), fitting(by_name(all), typed));
    }
    let word = start_of_word(before);
    let typed = &before[word..];
    if before[..word].ends_with("app.") {
        let mut all: Vec<Offered> = commands().iter().map(|c| one(format!("{}(", c.id), c.help)).collect();
        all.push(one("progress(".into(), "Say how much is done, out of how much"));
        return (typed.len(), fitting(by_name(all), typed));
    }
    let mut all = vec![];
    if let Some((id, from)) = call
        && let Some(command) = command(id)
    {
        let given = &before[from..word];
        let inputs = command.inputs.iter().filter(|i| *i.id != *"new" && !i.name.is_empty());
        let free = inputs.filter(|i| !given.contains(&format!("{}=", i.id)));
        // after `by=` comes a value, not another input
        if !given.trim_end().ends_with('=') {
            all.extend(free.map(|i| one(format!("{}=", i.id), &i.help)));
        }
    }
    if !before[..word].ends_with('.') {
        all.push(one("app.".into(), "All tools"));
    }
    // in the order the command has them, which puts first what is given most
    (typed.len(), fitting(all, typed))
}

fn start_of_word(text: &str) -> usize {
    let end = text.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
    end.len()
}

fn by_name(mut all: Vec<Offered>) -> Vec<Offered> {
    all.sort_by(|a, b| a.text.cmp(&b.text));
    all.dedup();
    all
}

fn fitting(mut all: Vec<Offered>, typed: &str) -> Vec<Offered> {
    let low = typed.to_lowercase();
    all.retain(|o| o.text.to_lowercase().contains(&low));
    all.sort_by_cached_key(|o| !o.text.to_lowercase().starts_with(&low));
    all.truncate(MOST);
    all
}

/// The call of a tool the end of the line is in, with where its inputs begin, and where a text that is still open begins.
fn open_call(line: &str) -> (Option<(&str, usize)>, Option<usize>) {
    let (mut open, mut quoted) = (vec![], None);
    let mut letters = line.char_indices();
    while let Some((at, c)) = letters.next() {
        match (quoted, c) {
            (Some(_), '\\') => drop(letters.next()),
            (Some(from), c) if line[from..].starts_with(c) => quoted = None,
            (Some(_), _) => {}
            (None, '#') => return (None, None),
            (None, '"' | '\'') => quoted = Some(at),
            (None, '(' | '[' | '{') => open.push(at),
            (None, ')' | ']' | '}') => drop(open.pop()),
            _ => {}
        }
    }
    let call = open.iter().rev().find_map(|at| {
        let word = start_of_word(&line[..*at]);
        line[..word].ends_with("app.").then_some((&line[word..*at], at + 1))
    });
    (call, quoted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_on_with_what_fits_there() {
        let scene = Scene::default();
        let first = |line: &str| {
            let (typed, all) = complete(line, &scene);
            let line = &line[..line.len() - typed];
            all.first().map(|o| format!("{line}{}", o.text)).unwrap_or_default()
        };
        assert_eq!(first("x = app.add_sph"), "x = app.add_sphere(");
        assert_eq!(first("app.move(b"), "app.move(by=");
        assert_eq!(first("app.move(by=[1, 2, 3], ob"), "app.move(by=[1, 2, 3], objects=");
        assert_eq!(first("app.select(how='tog"), "app.select(how='toggle'");
        assert_eq!(first("print(ap"), "print(app.");
        assert_eq!(first("# app.mo"), "# app.move(");
        assert_eq!(complete("say('app.mo", &scene).1, []);
    }
}
