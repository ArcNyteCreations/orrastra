// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies of objects: one or many in equal steps, the same step again, and what stands across a mirror.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::{Time, places as places_at};
use orrastra_scene::{
    Kind, Matrix, Name, Range, Rotation, STILL, Setting, Turn, V3, Value, after, flipped, minus, neat, plus, turned,
    way,
};

use super::objects::{copy_all, with_children};
use super::places::{self, Numbers};
use super::{Args, Command, PICKED, Run, Where, new, objects, one_of, plain, switch, text, three};
use crate::desk::Copies;
use crate::{Edit, State};

/// The most copies that are made at once.
const MOST: f64 = 1000.0;

pub(super) fn list() -> Vec<Command> {
    let copies = |keys, id, name, words, help, run| Command {
        keys,
        at: Where::View, // over the nodes it copies nodes
        words,
        inputs: vec![
            objects(),
            Setting {
                help: "How far the first copy stands from the original, and each one from the copy before it".into(),
                ..three("by", "By", "m", 2.0)
            },
            places::orientation(&["GLOBAL", "LOCAL", "AXES"]),
            places::axes(),
            places::facing(),
            places::base(),
            count("How many copies"),
            switch(
                "fill",
                "Fill the Way",
                "By, Turn and Grow say where the last copy stands, and the others share the way. 360° comes round \
                 without a copy on top of the original",
            ),
            Setting {
                help: "How far each copy is turned on from the one before it".into(),
                ..three("turn", "Turn", "°", 180.0)
            },
            places::about(),
            switch("children", "With Children", "Also copy what goes along with it"),
            Setting {
                help: "How many times as big each copy is as the one before it, along its own axes".into(),
                ..places::factor("grow", "Grow")
            },
            new(),
        ],
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Edit", 1), help, Run::Change(run))
    };
    vec![
        copies(
            &["Shift+D"],
            "duplicate",
            "Duplicate",
            "copy copies clone array pattern radial row repeat",
            "Copy what is picked, shapes too. Count makes a row, Turn a ring or a stair",
            |e, a| duplicate(e, a, false),
        ),
        copies(
            &["Alt+D"],
            "duplicate_linked",
            "Duplicate Linked",
            "copy copies instance clone share array pattern radial row repeat",
            "Copy what is picked, with the same shape: a change to one shape shows in all",
            |e, a| duplicate(e, a, true),
        ),
        Command {
            words: "again array multiply divide pattern step copies row",
            inputs: vec![
                count("How many more copies"),
                one_of(
                    "where",
                    "Where",
                    "On: past the last copy, each as far from the one before as that is from its original. Between: from the \
                     original to the copy, in equal steps",
                    &["ON", "BETWEEN"],
                ),
                new(),
            ],
            refuses: |s| {
                last_copies(s)
                    .is_none()
                    .then_some("Copy something and move the copy first")
            },
            long: true,
            ..plain(
                "repeat_copy",
                "Repeat Copy",
                ("Edit", 1),
                "More copies in the step that was made last: copy something, move, turn or size the copy, then this. \
                 Repeat Last does the same",
                Run::Change(repeat),
            )
        },
        Command {
            words: "flip reflect symmetry",
            inputs: vec![
                objects(),
                one_of("axis", "Axis", "Across which axis it is mirrored", &["X", "Y", "Z"]),
                switch("copy", "Copy", "Mirror a copy, and leave the original"),
                places::orientation(&["GLOBAL", "LOCAL", "AXES"]),
                places::axes(),
                places::about(),
                new(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "mirror",
                "Mirror",
                ("Object", 0),
                "Turn what is picked round as a mirror shows it",
                Run::Change(mirror),
            )
        },
    ]
}

fn count(help: &str) -> Setting {
    Setting {
        kind: Kind::Number(Range {
            min: 1.0,
            max: MOST,
            usual: Some([1.0, 20.0]),
            step: 1.0,
            decimals: 0,
            whole: true,
        }),
        default: 1i64.into(),
        ..text("count", "Count", help)
    }
}

/// How many the inputs ask for.
fn many(args: &Args) -> usize {
    args.0
        .get("count")
        .and_then(Value::number)
        .unwrap_or(1.0)
        .clamp(1.0, MOST) as usize
}

fn power(turn: &Turn, times: usize) -> Turn {
    (0..times).fold(STILL, |all, _| after(turn, &all))
}

fn duplicate(edit: &mut Edit, args: &Args, linked: bool) -> Result<()> {
    let mut all = args.objects(&edit.state)?;
    if args.is("children") {
        all = with_children(&edit.state.scene, &all);
    }
    let (count, fill) = (many(args), args.is("fill"));
    let (mut by, mut turn, mut grow) = (args.three("by"), args.three("turn"), args.three("grow"));
    ensure!(!grow.contains(&0.0), "A size of zero makes it flat");
    if fill {
        // all the way round the last would stand on the first
        let round = turn.iter().filter(|x| **x != 0.0).count() == 1 && turn.iter().any(|x| x.abs() == 360.0);
        let turns = if round { count + 1 } else { count } as f64;
        ensure!(grow.iter().all(|x| *x > 0.0), "Only sizes above zero can be shared out");
        by = by.map(|x| x / count as f64);
        turn = turn.map(|x| x / turns);
        grow = grow.map(|x| x.powf(1.0 / count as f64));
    }
    let (about, axes) = (args.0.get("about").and_then(Value::numbers::<3>), places::axes_of(args));
    let single = turn.iter().filter(|x| **x != 0.0).count() < 2;
    let mut one = turned(turn);
    if fill && !single {
        // a turn about several axes isn't shared out by sharing its numbers
        let whole = Matrix {
            turn: turned(args.three("turn")),
            at: [0.0; 3],
        };
        one = share(&whole, count)
            .ok_or_else(|| anyhow!("This turn can't be shared out"))?
            .turn;
    }
    let stood: HashMap<Name, (V3, Turn)> = all
        .iter()
        .map(|id| (id.clone(), (edit.frame_of(id).at, places::own_axes(edit, id))))
        .collect();
    let mut before: HashMap<Name, Name> = all.iter().map(|id| (id.clone(), id.clone())).collect();
    let mut held = 0;
    // along axes that turn with each copy the way bends: what each step adds, seen from the copy it leads to
    let bends = !fill && args.text("orientation") == "LOCAL" && about.is_none() && turn != [0.0; 3];
    let (back, mut bent) = (flipped(&one), [0.0; 3]);
    for k in 1..=count {
        bent = plus(way(&back, bent), by);
        let copies = copy_all(edit, &all, linked)?;
        let ids: Vec<Name> = all.iter().map(|id| copies[id].clone()).collect();
        let far = Args(
            args.0
                .iter()
                .map(|(name, value)| match &**name {
                    "by" if bends => (name.clone(), bent.into()),
                    "by" => (name.clone(), by.map(|x| x * k as f64).into()),
                    _ => (name.clone(), value.clone()),
                })
                .collect(),
        );
        if turn != [0.0; 3] || grow != [1.0; 3] {
            let whose: HashMap<&Name, &Name> = copies.iter().map(|(old, copy)| (copy, old)).collect();
            for id in places::tops(&edit.state.scene, ids.clone()) {
                let (at, own) = stood[whose[&id]];
                let along = axes.unwrap_or(own);
                let turns = if single {
                    turned(turn.map(|x| x * k as f64))
                } else {
                    power(&one, k)
                };
                let world = after(&along, &after(&turns, &flipped(&along)));
                let from = about.map_or([0.0; 3], |about| minus(at, about));
                // the numbers as they were typed, where the rotation can hold them
                let numbers = match single && args.text("orientation") == "GLOBAL" {
                    true => Numbers::On(turn.map(|x| x * k as f64)),
                    false => Numbers::Any,
                };
                let to = minus(way(&world, from), from);
                held += usize::from(places::turn_by(edit, &id, &world, numbers, to)?);
                held += usize::from(places::shift(edit, &id, [0.0; 3], |was| orrastra_scene::Transform {
                    scale: std::array::from_fn(|i| neat(was.scale[i] * grow[i].powi(k as i32))),
                    ..was
                })?);
            }
        }
        if by != [0.0; 3] || args.0.get("facing").is_some() {
            places::move_all(edit, ids, &far)?;
        }
        if k == count {
            done(edit, &all, &before, &copies, linked);
        }
        before = copies;
    }
    places::say_held(edit, held);
    Ok(())
}

/// Picks these copies, and remembers whose they are.
fn done(edit: &mut Edit, all: &[Name], before: &HashMap<Name, Name>, copies: &HashMap<Name, Name>, linked: bool) {
    let active = edit.state.active.as_ref().and_then(|a| copies.get(a)).cloned();
    let mut picked: Vec<Name> = all.iter().map(|id| copies[id].clone()).collect();
    if let Some(active) = active {
        picked.retain(|p| *p != active);
        picked.push(active);
    }
    edit.pick(picked);
    let pairs = all.iter().map(|id| (copies[id].clone(), before[id].clone())).collect();
    edit.state.copies = Some(Arc::new(Copies { pairs, linked }));
}

/// The copies made last, while they are what is picked and those they were made of are there.
fn last_copies(state: &State) -> Option<&Arc<Copies>> {
    let last = state.copies.as_ref()?;
    let picked: HashSet<&Name> = state.picked.iter().collect();
    let is_there = |id: &Name| state.scene.objects().get(id).is_some();
    let is_it = |(copy, old): &(Name, Name)| picked.contains(copy) && is_there(copy) && is_there(old);
    (last.pairs.len() == picked.len() && last.pairs.iter().all(is_it)).then_some(last)
}

/// Whether there are copies that stand elsewhere than what they were made of, so that there is a step to go on in.
pub(crate) fn goes_on(state: &State, time: Time) -> bool {
    last_copies(state).is_some_and(|last| {
        let mut places = places_at(&state.scene, time);
        last.pairs
            .iter()
            .any(|(copy, old)| match (places.world(copy), places.world(old)) {
                (Some(a), Some(b)) => !a.same(&b, 1.0),
                _ => false,
            })
    })
}

fn repeat(edit: &mut Edit, args: &Args) -> Result<()> {
    let last = last_copies(&edit.state).cloned();
    let last = last.ok_or_else(|| anyhow!("Copy something and move the copy first"))?;
    let (count, between) = (many(args), args.text("where") == "BETWEEN");
    // the last one is the active one, as it was picked
    let all: Vec<Name> = edit.state.picked.to_vec();
    let olds: HashMap<Name, Name> = last.pairs.iter().cloned().collect();
    let mut steps: HashMap<Name, (Matrix, Matrix, Matrix)> = HashMap::new();
    for id in &all {
        // of the shape, whose origin can have been moved since
        let (now, was) = (edit.world(id), edit.world(&olds[id]));
        let label = edit.label(id);
        let back = was.back().ok_or_else(|| anyhow!("The scale of {label} is zero"))?;
        let mut step = now.of(&back);
        if (0..9).all(|i| (step.turn[i / 3][i % 3] - STILL[i / 3][i % 3]).abs() < 1e-12) {
            step = Matrix::moved(minus(now.at, was.at));
        }
        if between {
            step = share(&step, count + 1)
                .ok_or_else(|| anyhow!("{label} was sized unevenly or mirrored, so the way can't be shared out"))?;
        }
        let start = if between {
            edit.frame_of(&olds[id])
        } else {
            edit.frame_of(id)
        };
        steps.insert(id.clone(), (step, start, start));
    }
    let mut before: HashMap<Name, Name> = match between {
        true => olds.clone(),
        false => all.iter().map(|id| (id.clone(), id.clone())).collect(),
    };
    let mut held = 0;
    for k in 1..=count {
        let copies = copy_all(edit, &all, last.linked)?;
        let whose: HashMap<&Name, &Name> = copies.iter().map(|(old, copy)| (copy, old)).collect();
        let ids: Vec<Name> = all.iter().map(|id| copies[id].clone()).collect();
        for id in places::tops(&edit.state.scene, ids) {
            let (step, start, at) = steps.get_mut(whose[&id]).expect("all have one");
            let straight = step.turn == STILL;
            *at = match straight {
                true => Matrix {
                    at: plus(start.at, step.at.map(|x| x * k as f64)),
                    ..*start
                },
                false => step.of(at),
            };
            let near = edit.object(&id)?.transform();
            held += usize::from(places::put_at(edit, &id, at, near)?);
        }
        if k == count && !between {
            done(edit, &all, &before, &copies, last.linked);
        }
        before = copies;
    }
    if between {
        // the copy stays what is picked, and the one before it is the last that was put in
        let pairs = all.iter().map(|id| (id.clone(), before[id].clone())).collect();
        edit.state.copies = Some(Arc::new(Copies {
            pairs,
            linked: last.linked,
        }));
    }
    edit.say_done(match (count, between) {
        (1, false) => "One more copy, in the step of the last one".into(),
        (_, false) => format!("{count} more copies, each in the step of the last one"),
        (_, true) => format!("{count} more between the original and the copy"),
    });
    places::say_held(edit, held);
    Ok(())
}

/// What done so many times gives this. None when it sizes unevenly or mirrors.
fn share(whole: &Matrix, parts: usize) -> Option<Matrix> {
    let (turn, size, slant) = whole.apart()?;
    let even = size
        .iter()
        .all(|s| (s - size[0]).abs() < 1e-9 * size[0].abs() && *s > 0.0);
    let straight = (0..9).all(|i| (slant[i / 3][i % 3] - STILL[i / 3][i % 3]).abs() < 1e-9);
    if !even || !straight {
        return None;
    }
    let n = parts as f64;
    let Rotation::AxisAngle([angle, x, y, z]) = Rotation::AxisAngle([0.0, 0.0, 0.0, 1.0]).with(&turn) else {
        return None;
    };
    let one = Rotation::AxisAngle([angle / n, x, y, z]).turn();
    let size = size[0].powf(1.0 / n);
    let one: Turn = one.map(|row| row.map(|x| x * size));
    // all the parts of the way together, each turned and sized as far as it comes
    let (mut sum, mut each) = ([[0.0; 3]; 3], STILL);
    for _ in 0..parts {
        for (row, more) in sum.iter_mut().zip(&each) {
            *row = plus(*row, *more);
        }
        each = after(&one, &each);
    }
    let sum = Matrix {
        turn: sum,
        at: [0.0; 3],
    };
    Some(Matrix {
        turn: one,
        at: sum.back()?.way(whole.at),
    })
}

fn mirror(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut all = args.objects(&edit.state)?;
    let axis = ["X", "Y", "Z"]
        .iter()
        .position(|a| *a == args.text("axis"))
        .unwrap_or(0);
    let (about, axes) = (args.0.get("about").and_then(Value::numbers::<3>), places::axes_of(args));
    if args.is("copy") {
        let copies = copy_all(edit, &all, false)?;
        let itself = all.iter().map(|id| (id.clone(), id.clone())).collect();
        done(edit, &all, &itself, &copies, false);
        all = edit.state.picked.to_vec();
    }
    let mut held = 0;
    for id in places::tops(&edit.state.scene, all) {
        let (frame, own) = (edit.frame_of(&id), places::own_axes(edit, &id));
        let out = axes.unwrap_or(own).map(|row| row[axis]);
        let about = about.unwrap_or(frame.at);
        let turn: Turn = std::array::from_fn(|r| std::array::from_fn(|c| STILL[r][c] - 2.0 * out[r] * out[c]));
        let over = Matrix {
            turn,
            at: minus(about, way(&turn, about)),
        };
        // the size that turns negative is the one that lies nearest to the way across
        let mut near = edit.object(&id)?.transform();
        let along = |i: &usize| (0..3).map(|r| own[r][*i] * out[r]).sum::<f64>().abs();
        let i = (0..3).max_by(|a, b| along(a).total_cmp(&along(b))).unwrap_or(0);
        near.scale[i] = -near.scale[i];
        held += usize::from(places::put_at(edit, &id, &over.of(&frame), near)?);
    }
    places::say_held(edit, held);
    Ok(())
}
