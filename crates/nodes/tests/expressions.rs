// SPDX-License-Identifier: GPL-3.0-or-later
//! Expressions in settings, against what the old app gave (tests/old-app/answers/tables/expressions.jsonl).

use std::path::Path;

use anyhow::bail;
use orrastra_nodes::{Expression, Time};
use orrastra_scene::Value;

#[test]
fn expressions_give_what_the_old_app_gave() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/answers/tables/expressions.jsonl");
    let mut wrong = vec![];
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let Value::Map(case) = Value::read(line).unwrap() else {
            panic!("no case")
        };
        let text = case.text("text").unwrap();
        let read = Expression::read(text);
        for (i, frame) in [0.0, 1.0, 10.5, -7.0].into_iter().enumerate() {
            let known = case.get("at").and_then(|all| all.list()?[i].number());
            let time = Time { frame, fps: 24.0 };
            let ours = read.as_ref().ok().and_then(|read| {
                let other = &mut |name: &str| match name {
                    "box.size.x" => Ok(0.75),
                    "ball.radius" => Ok(1.25),
                    _ => bail!("nothing there"),
                };
                read.at(time, 2.5, 3.0, other).ok()
            });
            let same = match (ours, known) {
                (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * b.abs().max(1e-3),
                (a, b) => a == b,
            };
            if !same {
                wrong.push(format!("{text} at {frame}: {ours:?}, not {known:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
