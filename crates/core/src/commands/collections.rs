// SPDX-License-Identifier: GPL-3.0-or-later
//! Collections: groups of objects that can be hidden together. They move nothing.

use anyhow::{Result, anyhow};
use orrastra_scene::{Map, Name, Value};

use super::{Args, Command, PICKED, Run, new, objects, plain, text};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    vec![
        Command {
            keys: &["Ctrl+G"],
            words: "collection folder together",
            inputs: vec![
                objects(),
                text("label", "Name", "What the new collection is called"),
                new(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "group",
                "Group",
                ("Object", 6),
                "Put what is picked into a new collection",
                change(group),
            )
        },
        Command {
            keys: &["Ctrl+Alt+G"],
            words: "collection folder take out",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "ungroup",
                "Ungroup",
                ("Object", 6),
                "Take what is picked out of its collections",
                change(ungroup),
            )
        },
    ]
}

fn group(edit: &mut Edit, args: &Args) -> Result<()> {
    let label = super::objects::tidy(args.text("label")).unwrap_or_else(|| "Collection".into());
    let taken = |label: &str| {
        let all = edit.state.scene.collections();
        all.iter().any(|(id, c)| match c {
            Value::Map(c) => c.text("label").unwrap_or(id).as_ref() == label,
            _ => false,
        })
    };
    let free = (1..).map(|i| format!("{label}.{i:03}"));
    let label = std::iter::once(label.clone()).chain(free).find(|l| !taken(l));
    let record: Map = [("label".into(), Value::from(&*label.unwrap_or_default()))]
        .into_iter()
        .collect();
    let id = edit.id()?;
    edit.scene().set_collection(&id, Some(record));
    for object in args.objects(&edit.state)? {
        let mut one = edit.object(&object)?;
        let ids = one.collections().map(Name::from).chain([id.clone()]);
        let ids = Value::List(ids.map(Value::Text).collect());
        one.set("collections", ids);
        edit.put_object(&object, one);
    }
    Ok(())
}

fn ungroup(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut left = false;
    for object in args.objects(&edit.state)? {
        let mut one = edit.object(&object)?;
        left |= one.take("collections").is_some();
        edit.put_object(&object, one);
    }
    left.then_some(())
        .ok_or_else(|| anyhow!("Nothing of this is in a collection"))
}
