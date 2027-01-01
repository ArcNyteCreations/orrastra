// SPDX-License-Identifier: GPL-3.0-or-later
//! Objects that turn towards a point, and objects that go a little anywhere by chance.

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{
    Kind, Name, Range, STILL, Setting, Transform, Turn, V3, across, after, dot, flipped, minus, neat, turned, unit,
};

use super::places::{Numbers, factor, own_axes, say_held, shift, tops, turn_by};
use super::select::type_of;
use super::{Args, Command, PICKED, Run, Where, number, objects, one_of, plain, switch, three};
use crate::Edit;

const FRONTS: [&str; 7] = ["AUTO", "X", "Y", "Z", "-X", "-Y", "-Z"];

pub(super) fn list() -> Vec<Command> {
    vec![
        Command {
            at: Where::View,
            words: "look at aim track face camera",
            inputs: vec![
                objects(),
                three("at", "At", "m", 5.0),
                one_of(
                    "front",
                    "Front",
                    "Which of its axes points there. AUTO: a camera looks and a light shines along its -Z, all else faces with its -Y",
                    &FRONTS,
                ),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "turn_towards",
                "Turn Towards",
                ("Object", 6),
                "Turns each picked object about its origin until its front points to a place, standing upright",
                Run::Change(turn_towards),
            )
        },
        Command {
            at: Where::View,
            words: "random chance scatter jitter vary messy",
            inputs: vec![
                objects(),
                three("location", "Location", "m", 1.0),
                three("rotation", "Rotation", "°", 30.0),
                Setting {
                    help: "At most so many times as large, or as small".into(),
                    ..factor("scale", "Scale")
                },
                Setting {
                    default: true.into(),
                    ..switch("even", "Even Scale", "The same size along all three axes")
                },
                Setting {
                    kind: Kind::Number(Range {
                        min: 0.0,
                        max: 1e9,
                        usual: None,
                        step: 1.0,
                        decimals: 0,
                        whole: true,
                    }),
                    ..number(
                        "seed",
                        "Seed",
                        "Another number, another result. The same one gives the same again",
                        0.0,
                    )
                },
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "randomize",
                "Randomize Places",
                ("Object", 6),
                "Moves, turns and sizes each picked object by chance, at most by so much either way, about its own origin",
                Run::Change(randomize),
            )
        },
    ]
}

/// One of the axes a [`FRONTS`] word names.
fn axis(word: &str) -> V3 {
    let k = word
        .bytes()
        .last()
        .map_or(0, |b| usize::from(b.saturating_sub(b'X')).min(2));
    STILL[k].map(|x| if word.starts_with('-') { -x } else { x })
}

fn turn_towards(edit: &mut Edit, args: &Args) -> Result<()> {
    let at = args.three("at");
    let mut held = 0;
    for id in tops(&edit.state.scene, args.objects(&edit.state)?) {
        let label = edit.label(&id);
        let there = unit(minus(at, edit.frame_of(&id).at));
        let there = there.ok_or_else(|| anyhow!("{label} stands there already, so it can't turn towards it"))?;
        let looks = ["CAMERA", "LIGHT"].contains(&type_of(&edit.state.scene, &id));
        let front = match (args.text("front"), looks) {
            ("AUTO", true) => axis("-Z"),
            ("AUTO", false) => axis("-Y"),
            (word, _) => axis(word),
        };
        // the top of a camera and of a light is its Y, and that of all else its Z, but for what looks along that itself
        let top = if front[2] == 0.0 { STILL[2] } else { STILL[1] };
        let own = own_axes(edit, &id);
        let flat =
            |v: V3| unit(minus(v, there.map(|x| x * dot(v, there)))).filter(|_| dot(v, there).abs() < 1.0 - 1e-9);
        let mine = |v: V3| std::array::from_fn(|r| dot(own[r], v));
        // straight up or down there is no upright: then it keeps its own as far as it can
        let up = [STILL[2], mine(top), mine(front)]
            .into_iter()
            .find_map(flat)
            .unwrap_or(STILL[0]);
        let stands = |front: V3, top: V3| -> Turn { flipped(&[front, top, across(front, top)]) };
        let to = after(&stands(there, up), &flipped(&stands(front, top)));
        let turn = after(&to, &flipped(&own));
        held += usize::from(turn_by(edit, &id, &turn, Numbers::Any, [0.0; 3])?);
    }
    say_held(edit, held);
    Ok(())
}

/// Numbers by chance between -1 and 1, always the same ones for a seed and a place in the row.
struct Chance(u64);

impl Chance {
    fn new(seed: u64, i: usize) -> Chance {
        Chance((seed << 32) ^ i as u64)
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 31;
        2.0 * (x >> 11) as f64 / (1u64 << 53) as f64 - 1.0
    }

    fn three(&mut self, most: V3) -> V3 {
        most.map(|most| most * self.next())
    }
}

fn randomize(edit: &mut Edit, args: &Args) -> Result<()> {
    let (far, turns, sizes) = (args.three("location"), args.three("rotation"), args.three("scale"));
    ensure!(
        sizes.iter().all(|s| *s > 0.0),
        "A size by chance is more than zero: 2 is from half to twice the size"
    );
    let seed = args.number("seed") as u64;
    let mut held = 0;
    let all: Vec<Name> = tops(&edit.state.scene, args.objects(&edit.state)?);
    for (i, id) in all.iter().enumerate() {
        let mut chance = Chance::new(seed, i);
        let (by, turn) = (chance.three(far), chance.three(turns));
        let mut by_chance = [chance.next(), chance.next(), chance.next()];
        if args.is("even") {
            by_chance = [by_chance[0]; 3];
        }
        let sizes: V3 = std::array::from_fn(|k| sizes[k].powf(by_chance[k]));
        let mut stopped = shift(edit, id, by, |was| Transform {
            scale: std::array::from_fn(|k| neat(was.scale[k] * sizes[k])),
            ..was
        })?;
        if turn != [0.0; 3] {
            stopped |= turn_by(edit, id, &turned(turn), Numbers::Any, [0.0; 3])?;
        }
        held += usize::from(stopped);
    }
    say_held(edit, held);
    Ok(())
}
