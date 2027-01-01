// SPDX-License-Identifier: GPL-3.0-or-later
//! One face laid on another: a side of what is picked, and a side of something else that it goes to.

use anyhow::{Result, anyhow};
use orrastra_scene::{
    Kind, Range, STILL, Setting, Turn, V3, Value, across, after, dot, flipped, minus, plus, standing, turned, unit,
};

use super::places::{Numbers, say_held, tops, turn_by};
use super::{Args, Command, PICKED, Run, Where, number, objects, plain, switch, text};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let side = |id, name, help| Setting {
        kind: Kind::Numbers(Range {
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            usual: None,
            step: 0.1,
            decimals: 3,
            whole: false,
        }),
        default: Value::List(vec![0.0.into(); 9].into()),
        ..text(id, name, help)
    };
    vec![Command {
        at: Where::View,
        words: "align match snap touch mate flush faces",
        inputs: vec![
            objects(),
            side(
                "my_side",
                "My Side",
                "Nine numbers in the world: a spot on the side that is laid on the other, the way out of it, and the way of an edge in it",
            ),
            side("its_side", "Its Side", "The same of the side it comes to"),
            switch(
                "flush",
                "Flush",
                "Both sides look the same way, as two tops of one height. Else they face each other and touch",
            ),
            Setting {
                unit: "m".into(),
                ..number("gap", "Gap", "So far from the other side", 0.0)
            },
            Setting {
                unit: "°".into(),
                ..number("spin", "Spin", "Turned about the way out of the side", 0.0)
            },
            switch(
                "edges",
                "Edges in Line",
                "Turn it until the edges at the two sides are parallel too. Else it turns as little as it can",
            ),
            switch(
                "keep_turn",
                "Only Move",
                "Bring the two spots together and turn nothing",
            ),
        ],
        refuses: PICKED,
        long: true,
        ..plain(
            "lay_on",
            "Lay on a Face",
            ("Object", 6),
            "Moves and turns what is picked until a side of it lies on a side of something else. Face to Face asks for both by clicks",
            Run::Change(lay_on),
        )
    }]
}

fn lay_on(edit: &mut Edit, args: &Args) -> Result<()> {
    let side = |id: &str| -> Result<(V3, V3, V3)> {
        let all = args.0.get(id).and_then(Value::numbers::<9>);
        let all =
            all.ok_or_else(|| anyhow!("A side is nine numbers: a spot, the way out of it and the way of an edge"))?;
        let three = |from: usize| -> V3 { std::array::from_fn(|k| all[from + k]) };
        let out = unit(three(3)).ok_or_else(|| anyhow!("The way out of a side has no length"))?;
        Ok((three(0), out, three(6)))
    };
    let (mine, its) = (side("my_side")?, side("its_side")?);
    let to = if args.is("flush") { its.1 } else { its.1.map(|x| -x) };
    let turn = match (args.is("keep_turn"), args.is("edges")) {
        (true, _) => STILL,
        (_, false) => least(mine.1, to),
        (_, true) => {
            let least = least(mine.1, to);
            let edge = |way: V3| standing(to, Some(way)).map(|t| t.map(|row| row[0]));
            let now = edge(orrastra_scene::way(&least, mine.2));
            let spin = match (now, edge(its.2)) {
                (Some(a), Some(b)) => {
                    // an edge has no direction, so never more than a quarter
                    let b = if dot(a, b) < 0.0 { b.map(|x| -x) } else { b };
                    about(to, dot(across(a, b), to).atan2(dot(a, b)))
                }
                _ => STILL,
            };
            after(&spin, &least)
        }
    };
    let turn = match args.is("keep_turn") {
        true => turn,
        false => after(&about(its.1, args.number("spin").to_radians()), &turn),
    };
    let there = plus(its.0, its.1.map(|x| x * args.number("gap")));
    let mut held = 0;
    for id in tops(&edit.state.scene, args.objects(&edit.state)?) {
        let at = edit.frame_of(&id).at;
        let from = minus(at, mine.0);
        let goes = plus(there, orrastra_scene::way(&turn, from));
        held += usize::from(turn_by(edit, &id, &turn, Numbers::Any, minus(goes, at))?);
    }
    say_held(edit, held);
    Ok(())
}

fn about(axis: V3, angle: f64) -> Turn {
    let stands = standing(axis, None).unwrap_or(STILL);
    let spin = turned([0.0, 0.0, angle.to_degrees()]);
    after(&stands, &after(&spin, &flipped(&stands)))
}

/// The smallest turn that takes one way to another.
fn least(from: V3, to: V3) -> Turn {
    let axis = across(from, to);
    let angle = axis.iter().map(|x| x * x).sum::<f64>().sqrt().atan2(dot(from, to));
    match unit(axis) {
        Some(axis) => about(axis, angle),
        None if dot(from, to) > 0.0 => STILL,
        // half round, about whatever lies across: upright things stay upright then where they can
        None => {
            let over = standing(from, None).unwrap_or(STILL);
            about(over.map(|row| row[0]), std::f64::consts::PI)
        }
    }
}
