// SPDX-License-Identifier: GPL-3.0-or-later
//! What is done in the render window, and with the slots that keep the pictures of the last renders.

use anyhow::{Context, Result, ensure};
use orrastra_scene::{Kind, Map, Range, Scene, Setting, Value};

use super::{Args, Command, Run, Where, maybe, number, plain, switch, text};
use crate::Desk;
use crate::finals::{SLOTS, SlotAct};
use crate::look::{Channel, Compare, Look, RenderAsk};
use crate::python::Host;

/// The name of a command, its id, keys, group of the menu, other words for it, its help and what it asks of the render window.
type Row = (
    &'static str,
    &'static str,
    &'static [&'static str],
    u8,
    &'static str,
    &'static str,
    fn(&mut Look, &Args),
);

macro_rules! ask {
    ($what:expr) => {
        |l, _| l.render.push($what)
    };
}

fn slot(help: &str) -> Setting {
    Setting {
        kind: Kind::Number(Range {
            min: 1.0,
            max: SLOTS as f64,
            usual: None,
            step: 1.0,
            decimals: 0,
            whole: true,
        }),
        default: 1.into(),
        ..number("number", "Slot", help, 1.0)
    }
}

pub(super) fn list() -> Vec<Command> {
    let rows: [Row; 15] = [
        (
            "Fit",
            "picture_fit",
            &["Home"],
            0,
            "zoom all whole frame",
            "Show all of the render",
            ask!(RenderAsk::Fit),
        ),
        (
            "100 %",
            "picture_exact",
            &["Num 1", "Ctrl+Home"],
            0,
            "zoom actual size pixel one to one",
            "A pixel of the render for each pixel of the screen",
            ask!(RenderAsk::Exact),
        ),
        (
            "Red",
            "show_red",
            &["R"],
            1,
            "channel",
            "Only the red of the render, as gray. Again: all colors",
            ask!(RenderAsk::Channel(Channel::Red)),
        ),
        (
            "Green",
            "show_green",
            &["G"],
            1,
            "channel",
            "Only the green of the render, as gray. Again: all colors",
            ask!(RenderAsk::Channel(Channel::Green)),
        ),
        (
            "Blue",
            "show_blue",
            &["B"],
            1,
            "channel",
            "Only the blue of the render, as gray. Again: all colors",
            ask!(RenderAsk::Channel(Channel::Blue)),
        ),
        (
            "Depth",
            "show_depth",
            &["Z"],
            1,
            "channel distance pass",
            "How far away everything in the render is: what is near is white. Again: all colors",
            ask!(RenderAsk::Channel(Channel::Depth)),
        ),
        (
            "Compare by Wipe",
            "compare_wipe",
            &["W"],
            2,
            "a b split line before after",
            "Two renders with a line between them that can be moved and turned. Again: only one",
            ask!(RenderAsk::Compare(Compare::Wipe)),
        ),
        (
            "Compare Side by Side",
            "compare_side",
            &["S"],
            2,
            "a b beside before after",
            "Two renders beside each other, zoomed and moved together. Again: only one",
            ask!(RenderAsk::Compare(Compare::Side)),
        ),
        (
            "Show Difference",
            "compare_difference",
            &["D"],
            2,
            "a b compare subtract before after",
            "What differs between two renders. Black: nothing does. Again: only one",
            ask!(RenderAsk::Compare(Compare::Difference)),
        ),
        (
            "Flip",
            "swap_slots",
            &["X"],
            2,
            "a b swap compare toggle before after",
            "Show the render that is compared with in place of this one, and the other way round",
            ask!(RenderAsk::Flip),
        ),
        (
            "Settings That Differ",
            "show_made",
            &["I"],
            2,
            "info compare how made lights camera",
            "How this render was made, or while two are compared, what was set differently",
            ask!(RenderAsk::Made),
        ),
        (
            "Next Slot",
            "next_slot",
            &["J"],
            3,
            "cycle history render",
            "Show the next slot that has a render",
            ask!(RenderAsk::Along(true)),
        ),
        (
            "Previous Slot",
            "previous_slot",
            &["Alt+J", "Shift+J"],
            3,
            "cycle history render back",
            "Show the slot before that has a render",
            ask!(RenderAsk::Along(false)),
        ),
        (
            "Newest Render",
            "newest_slot",
            &["N"],
            3,
            "last latest follow",
            "Show the newest render, and each that comes",
            ask!(RenderAsk::Newest),
        ),
        (
            "Save Picture As...",
            "save_picture",
            &["Alt+S"],
            4,
            "export image png jpeg tiff exr render",
            "Save the render that is shown: PNG, TIFF and JPEG as it looks here, EXR with its light",
            ask!(RenderAsk::Save),
        ),
    ];
    let rows = rows
        .into_iter()
        .map(|(name, id, keys, group, words, help, run)| Command {
            keys,
            words,
            at: Where::Render,
            ..plain(id, name, ("Picture", group), help, Run::Window(run))
        });
    let which = || maybe(slot("Left out: the slot of the newest render"));
    let more = [
        Command {
            keys: &["1", "2", "3", "4", "5", "6", "7", "8"],
            at: Where::Render,
            words: "history number render",
            inputs: vec![slot("")],
            ..plain(
                "show_slot",
                "Show Slot...",
                ("Slot", 0),
                "Show the render in this slot. With Shift and a click on a slot it is compared with the one that is shown",
                Run::Window(|l, a| l.render.push(RenderAsk::Show(place(a.number("number"))))),
            )
        },
        Command {
            keys: &["L"],
            at: Where::Render,
            words: "keep protect history",
            inputs: vec![
                which(),
                maybe(switch("on", "Locked", "Left out: the other way than it is now")),
            ],
            ..plain(
                "lock_slot",
                "Lock Slot",
                ("Slot", 1),
                "Keep this render: no other one takes its slot",
                Run::Outside(|d, _, a| {
                    let at = meant(d, a)?;
                    let on = match a.0.get("on") {
                        Some(Value::Bool(on)) => *on,
                        _ => !d.slots().all[at].locked,
                    };
                    d.do_with_slot(at, SlotAct::Lock(on));
                    Ok(())
                }),
            )
        },
        Command {
            words: "label title history",
            inputs: vec![which(), maybe(text("name", "Name", "Empty: none"))],
            ..plain(
                "rename_slot",
                "Rename Slot...",
                ("Slot", 1),
                "Give this render a name, to know it again",
                Run::Outside(|d, _, a| {
                    d.do_with_slot(meant(d, a)?, SlotAct::Name(a.text("name").into()));
                    Ok(())
                }),
            )
        },
        Command {
            words: "delete remove empty history",
            inputs: vec![which()],
            ..plain(
                "clear_slot",
                "Clear Slot",
                ("Slot", 2),
                "Take this render out of its slot. Its file stays",
                Run::Outside(|d, _, a| {
                    d.do_with_slot(meant(d, a)?, SlotAct::Clear);
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            ..plain(
                "slots",
                "Slots",
                ("", 0),
                "What the slots of the render window have: the id of the render, its name, and whether the slot is locked",
                Run::Data(slots),
            )
        },
    ];
    rows.chain(more).collect()
}

fn place(number: f64) -> usize {
    (number as usize).clamp(1, SLOTS) - 1
}

/// The one that is named, or that of the newest render.
fn meant(desk: &Desk, args: &Args) -> Result<usize> {
    let slots = desk.slots();
    let at = match args.0.get("number").and_then(Value::number) {
        Some(number) => place(number),
        None => slots.newest().context("No slot has a render yet")?,
    };
    ensure!(slots.all[at].of.is_some(), "Slot {} is empty", at + 1);
    Ok(at)
}

fn slots(desk: &Desk, _: &Scene, _: &Args, _: &Host) -> Result<Value> {
    let slots = desk.slots();
    let all = slots.all.iter().zip(1..).map(|(slot, number)| {
        let mut all = Map::default();
        all.set("number", Value::Int(number));
        all.set("render", slot.of.clone().map_or(Value::Null, Value::Text));
        all.set("name", slot.name.as_str().into());
        all.set("locked", slot.locked.into());
        Value::Map(all)
    });
    Ok(Value::List(all.collect()))
}
