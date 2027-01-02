// SPDX-License-Identifier: GPL-3.0-or-later
//! Lamps placed by what their light is to do: shine at a place, face it, or throw a shadow there.

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::light::light_of;
use orrastra_scene::{Name, STILL, Turn, V3, across, after, dot, flipped, minus, neat, unit};

use super::places::{Numbers, own_axes, say_held, tops, turn_by};
use super::{Args, Command, PICKED, Run, Where, maybe, number, objects, one_of, plain, switch, three};
use crate::Edit;

const BY: [&str; 3] = ["shine", "face", "shadow"];

pub(super) fn list() -> Vec<Command> {
    let helped = |help: &str, mut input: orrastra_scene::Setting| {
        input.help = help.into();
        input
    };
    vec![Command {
        at: Where::View,
        words: "lamp place by shine highlight reflection direct shadow relight where falls",
        inputs: vec![
            objects(),
            helped("The place that is lit", three("at", "At", "m", 5.0)),
            helped("Out of the surface there", three("out", "Out", "", 1.0)),
            helped(
                "From that place to who looks, for a shine",
                three("toward", "Toward", "", 1.0),
            ),
            one_of(
                "by",
                "By",
                "shine: its reflection is seen at the place. face: it stands straight out from the surface. shadow: the place \
                 lies in the shadow of Caster",
                &BY,
            ),
            maybe(helped("What throws the shadow", three("caster", "Caster", "m", 5.0))),
            maybe(number(
                "distance",
                "Distance",
                "How far from the place it stands. Left out: as far as it is now",
                1.0,
            )),
            maybe(number(
                "times",
                "Distance Times",
                "So many times as far from the place as it is now, where Distance is left out",
                1.0,
            )),
            orrastra_scene::Setting {
                default: true.into(),
                ..switch(
                    "keep",
                    "Keep the Look",
                    "Another distance also sizes it and changes its power, so the place looks the same",
                )
            },
        ],
        refuses: PICKED,
        long: true,
        ..plain(
            "aim_light",
            "Aim Light",
            ("Object", 6),
            "Moves and turns each picked light so that its light does this at a place",
            Run::Change(aim),
        )
    }]
}

fn long(v: V3) -> f64 {
    dot(v, v).sqrt()
}

/// Axes by columns for a light that faces back along `back`, standing upright.
fn facing(back: V3) -> Turn {
    let side = unit(across(STILL[2], back)).unwrap_or(STILL[0]);
    flipped(&[side, across(back, side), back])
}

fn apply(turn: &Turn, v: V3) -> V3 {
    std::array::from_fn(|r| dot(turn[r], v))
}

fn aim(edit: &mut Edit, args: &Args) -> Result<()> {
    let at = args.three("at");
    let by = args.text("by");
    let lamps: Vec<Name> = {
        let scene = &edit.state.scene;
        let all = tops(scene, args.objects(&edit.state)?);
        all.into_iter()
            .filter(|id| scene.objects().get(id).is_some_and(|o| light_of(scene, o).is_some()))
            .collect()
    };
    let first = edit.state.active.clone().filter(|id| lamps.contains(id));
    let first = first
        .or_else(|| lamps.first().cloned())
        .ok_or_else(|| anyhow!("No light is picked"))?;

    let sun = is_sun(edit, &first);
    let stands = edit.frame_of(&first).at;
    let was_far = long(minus(stands, at));
    let given = |name: &str| args.0.get(name).and_then(orrastra_scene::Value::number);
    let mut far = given("distance").unwrap_or_else(|| was_far * given("times").unwrap_or(1.0));
    ensure!(far.is_finite() && far >= 0.0, "That is too far away");

    let out = unit(args.three("out")).ok_or_else(|| anyhow!("Which way does the surface there face?"))?;
    // the way from the place to the light
    let way = match by {
        "shine" => {
            let toward = unit(args.three("toward")).ok_or_else(|| anyhow!("From where is the place seen?"))?;
            // a surface that is seen faces who sees it
            let out = if dot(out, toward) < 0.0 { out.map(|x| -x) } else { out };
            let twice = 2.0 * dot(out, toward);
            unit(std::array::from_fn(|k| out[k] * twice - toward[k]))
        }
        "shadow" => {
            let caster = args.0.get("caster").and_then(orrastra_scene::Value::numbers::<3>);
            let caster = caster.ok_or_else(|| anyhow!("What is to throw the shadow?"))?;
            let reach = minus(caster, at);
            // the light stands past what throws the shadow
            far = far.max(long(reach) * 1.1);
            unit(reach)
        }
        _ => Some(out),
    };
    let way = way.ok_or_else(|| anyhow!("What throws the shadow can't be the place it falls on"))?;
    ensure!(
        !(sun && by == "shadow" && way[2] <= 0.0),
        "A sun below the ground can't throw that shadow"
    );
    ensure!(
        sun || far > 1e-9,
        "The light stands at that place already. Give a distance"
    );

    // what the first one turns by about the place, and all others with it
    let old = unit(minus(stands, at));
    let old = match sun {
        true => Some(own_axes(edit, &first).map(|row| row[2])),
        false => old,
    };
    let old = old.unwrap_or(way);
    let swing = after(&facing(way), &flipped(&facing(old)));

    let mut held = 0;
    for id in &lamps {
        let sun = is_sun(edit, id);
        let frame = edit.frame_of(id).at;
        let own = own_axes(edit, id);
        let off = minus(frame, at);
        let (turn, by_way) = if id == &first {
            let turn = after(&facing(way), &flipped(&own));
            let to: V3 = std::array::from_fn(|k| neat(at[k] + way[k] * far));
            (turn, if sun { [0.0; 3] } else { minus(to, frame) })
        } else {
            let scale = if was_far > 1e-9 { far / was_far } else { 1.0 };
            let to = apply(&swing, off);
            let to: V3 = std::array::from_fn(|k| neat(at[k] + to[k] * scale));
            (swing, if sun { [0.0; 3] } else { minus(to, frame) })
        };
        held += usize::from(turn_by(edit, id, &turn, Numbers::Any, by_way)?);
        let grown = if was_far > 1e-9 { far / was_far } else { 1.0 };
        if !sun && args.is("keep") && (grown - 1.0).abs() > 1e-9 {
            keep_the_look(edit, id, grown)?;
        }
    }
    say_held(edit, held);
    Ok(())
}

fn is_sun(edit: &Edit, id: &Name) -> bool {
    setting(edit, id, "kind").is_some_and(|v| v.text() == Some("sun"))
}

fn setting(edit: &Edit, id: &Name, name: &str) -> Option<orrastra_scene::Value> {
    let scene = &edit.state.scene;
    let node = light_of(scene, scene.objects().get(id)?)?;
    scene.nodes().get(node)?.setting(name).cloned()
}

/// A light that is `grown` times as far off is that much larger and `grown`² times as strong: it looks the same from the place.
fn keep_the_look(edit: &mut Edit, id: &Name, grown: f64) -> Result<()> {
    let Some(node) = edit
        .state
        .scene
        .objects()
        .get(id)
        .and_then(|o| light_of(&edit.state.scene, o).cloned())
    else {
        return Ok(());
    };
    let sizes: &[&str] = match setting(edit, id, "kind").as_ref().and_then(|v| v.text()) {
        Some("area") => &["size", "size_y"],
        _ => &["radius"],
    };
    let changes = sizes
        .iter()
        .map(|name| (*name, grown))
        .chain([("power", grown * grown)]);
    for (name, by) in changes.collect::<Vec<_>>() {
        // what an expression or a key gives is left as it is
        if let Some(value) = setting(edit, id, name).and_then(|v| v.number()) {
            edit.set(&node, name, neat(value * by).into())?;
        }
    }
    Ok(())
}
