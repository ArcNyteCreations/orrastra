// SPDX-License-Identifier: GPL-3.0-or-later
//! New names for many objects at once.

use std::borrow::Cow;
use std::collections::HashSet;

use anyhow::{Result, anyhow, ensure};
use fancy_regex::{Regex, RegexBuilder};
use orrastra_scene::{Kind, Name, Range, Setting, Value};

use super::objects::tidy;
use super::{Args, Command, Run, Where, objects, one_of, plain, switch, text};
use crate::Edit;
use crate::outliner::{Sort, objects_in_list};

/// So many letters a name has at most.
pub(super) const LONGEST: usize = 255;

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        keys: &["Ctrl+F2"],
        at: Where::View,
        words: "batch multiple all name label find replace prefix suffix number",
        inputs: vec![
            objects(),
            switch("all", "All Objects", "Not only what is picked"),
            text(
                "new_name",
                "New Name",
                "The same for all, with a number behind it. Empty: each keeps its own",
            ),
            text("find", "Find", "What to look for in each name"),
            text(
                "replace",
                "Replace With",
                "What comes in its place. Empty takes it away",
            ),
            switch("match_case", "Match Case", "Leg and leg are not the same"),
            switch(
                "pattern",
                "Find by Pattern",
                r"Find is a regular expression: \d+ is any number, and $1 in Replace With is what the first ( ) found",
            ),
            one_of(
                "strip",
                "Take Away",
                "At the end of each name: the number, with the dot or space before it, or everything that is no letter",
                &["NOTHING", "NUMBER", "NO_LETTERS"],
            ),
            one_of(
                "letters",
                "Letters",
                "Large, small, or each word with a large one",
                &["AS_THEY_ARE", "LARGE", "SMALL", "TITLE"],
            ),
            text("in_front", "In Front", "Put before each name"),
            text("behind", "Behind", "Put after each name"),
            switch(
                "number_all",
                "Number Them",
                "A number behind each. Order says which comes first",
            ),
            one_of(
                "order",
                "Order",
                "Of the numbers: as in the scene list sorted by name or by hand, or as they were picked",
                &["NAME", "BY_HAND", "PICKED"],
            ),
            Setting {
                kind: Kind::Number(Range {
                    min: 0.0,
                    max: 1e6,
                    usual: None,
                    step: 1.0,
                    decimals: 0,
                    whole: true,
                }),
                default: 1i64.into(),
                ..text("first_number", "First Number", "Where the numbers begin")
            },
        ],
        refuses: |s| s.scene.objects().is_empty().then_some("There are no objects"),
        long: true,
        ..plain(
            "rename_many",
            "Rename Many...",
            ("Object", 7),
            "Change the names of all that is picked by the same rule. What is left empty changes nothing",
            Run::Change(rename_many),
        )
    }]
}

fn rename_many(edit: &mut Edit, args: &Args) -> Result<()> {
    let scene = &edit.state.scene;
    let mut all = match args.is("all") {
        true => {
            let all = scene.objects().in_order();
            all.into_iter().map(|(id, _)| id.clone()).collect()
        }
        false => args.objects(&edit.state)?,
    };
    let sort = match args.text("order") {
        "PICKED" => None,
        "BY_HAND" => Some(Sort::ByHand),
        _ => Some(Sort::Name),
    };
    if let Some(sort) = sort.filter(|_| args.is("number_all")) {
        let these: HashSet<Name> = all.into_iter().collect();
        all = objects_in_list(scene, sort)?;
        all.retain(|id| these.contains(id));
    }
    let find = finder(args)?;
    let first = args.0.get("first_number").and_then(Value::number).unwrap_or(1.0) as i64;
    let last = first + all.len() as i64 - 1;
    let wide = last.to_string().len();
    let mut new: Vec<(Name, String)> = vec![];
    for (i, id) in all.iter().enumerate() {
        let old = edit.label(id);
        let mut label = match args.text("new_name").trim() {
            "" => old.to_string(),
            name => name.to_owned(),
        };
        if let Some(find) = &find {
            let with = args.text("replace");
            let made = match args.is("pattern") {
                true => find.try_replacen(&label, 0, with),
                false => find.try_replacen(&label, 0, fancy_regex::NoExpand(with)),
            };
            let made = made.map_err(|_| anyhow!("This pattern takes too long. Try a simpler one"))?;
            if let Cow::Owned(made) = made {
                label = made;
            }
        }
        label = letters(stripped(&label, args.text("strip")), args.text("letters"));
        label = [args.text("in_front"), &*label, args.text("behind")].concat();
        if args.is("number_all") {
            label = format!("{label} {:0wide$}", first + i as i64);
        }
        let label = tidy(&label).ok_or_else(|| anyhow!("Nothing would be left of the name {old}"))?;
        ensure!(
            label.chars().count() <= LONGEST,
            "A name has {LONGEST} letters at most, and {old} would get more"
        );
        if *label != *old {
            new.push((id.clone(), label));
        }
    }
    // out of each other's way first, so that A may become B while B becomes C
    for (id, _) in &new {
        put(edit, id, id)?;
    }
    let mut numbered = 0;
    for (id, label) in &new {
        let free = edit.state.scene.free_label(label);
        numbered += usize::from(free != *label);
        put(edit, id, &free)?;
    }
    let what = format!("{} of {} renamed", new.len(), all.len());
    edit.say_done(match numbered {
        0 => what,
        _ if args.text("new_name").trim().is_empty() => {
            format!("{what}. {numbered} got a number, as there was one of that name")
        }
        _ => what,
    });
    Ok(())
}

fn put(edit: &mut Edit, id: &Name, label: &str) -> Result<()> {
    let mut object = edit.object(id)?;
    object.set("label", label.into());
    edit.put_object(id, object);
    Ok(())
}

fn finder(args: &Args) -> Result<Option<Regex>> {
    let find = args.text("find");
    if find.is_empty() {
        return Ok(None);
    }
    let pattern = match args.is("pattern") {
        true => Cow::Borrowed(find),
        false => fancy_regex::escape(find),
    };
    let made = RegexBuilder::new(&pattern)
        .case_insensitive(!args.is("match_case"))
        .build();
    made.map(Some)
        .map_err(|why| anyhow!("{find} is not a pattern that can be read: {why}"))
}

fn stripped<'a>(label: &'a str, what: &str) -> &'a str {
    match what {
        "NUMBER" => {
            let left = label.trim_end_matches(char::is_numeric);
            match left.len() < label.len() {
                true => left.trim_end_matches([' ', '.', '_', '-']),
                false => label,
            }
        }
        "NO_LETTERS" => label.trim_end_matches(|c: char| !c.is_alphabetic()),
        _ => label,
    }
}

fn letters(label: &str, how: &str) -> String {
    match how {
        "LARGE" => label.to_uppercase(),
        "SMALL" => label.to_lowercase(),
        "TITLE" => {
            let mut inside = false;
            let mut made = String::new();
            for c in label.chars() {
                match inside {
                    true => made.extend(c.to_lowercase()),
                    false => made.extend(c.to_uppercase()),
                }
                inside = c.is_alphanumeric() || inside && c == '\'';
            }
            made
        }
        _ => label.to_owned(),
    }
}
