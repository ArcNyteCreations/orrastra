// SPDX-License-Identifier: GPL-3.0-or-later
//! Adding lights. A light is a node with an object that says where it stands, so moving, aiming and changing one is what it is for all else.

use std::f64::consts::PI;

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::light::LIGHT;
use orrastra_nodes::sky::{SKY, skies, sky_of};
use orrastra_scene::{
    Kind, Name, Object, Range, Rotation, STILL, Setting, V3, Value, across, flipped, minus, neat, turned, unit,
};

use super::cameras::{joined, subject};
use super::objects::tidy;
use super::{Args, Command, Run, maybe, new, number, one_of, plain, text, three};
use crate::Edit;

const KINDS: [&str; 4] = ["area", "point", "sun", "spot"];
const SKIES: [&str; 3] = ["sky", "picture", "color"];

pub(super) fn list() -> Vec<Command> {
    let more = |id: &str, name: &str, help: &str| {
        maybe(Setting {
            kind: Kind::Number(Range {
                min: 0.0,
                max: 1e15,
                usual: None,
                step: 1.0,
                decimals: 3,
                whole: false,
            }),
            ..number(id, name, help, 0.0)
        })
    };
    let helped = |help: &str, s: Setting| maybe(Setting { help: help.into(), ..s });
    let sky =
        |id: &'static str, name: &'static str, kind: &str, words: &'static str, about: &'static str, run| Command {
            words,
            inputs: vec![
                Setting {
                    default: kind.into(),
                    ..one_of("kind", "Type", "", &SKIES)
                },
                text("path", "Picture", "The file of an HDRI, for a sky of that type"),
                new(),
            ],
            ..plain(id, name, ("Add", 2), about, run)
        };
    let mut all: Vec<Command> = [
        ("add_light", "Area Light", "area", "lamp create softbox window panel studio key fill rim"),
        ("add_point_light", "Point Light", "point", "lamp create bulb omni"),
        ("add_sun_light", "Sun Light", "sun", "lamp create sunlight daylight directional"),
        ("add_spot_light", "Spot Light", "spot", "lamp create cone stage torch headlight"),
    ]
    .map(|(id, name, kind, words)| Command {
        words,
        long: true, // looks for what there is to light
        inputs: vec![
            Setting {
                default: kind.into(),
                ..one_of("kind", "Type", "", &KINDS)
            },
            text("name", "Name", "Area, Area.001 and so on when left out"),
            helped(
                "Left out: a little above what is picked, on the side you look from",
                three("location", "Location", "m", 10.0),
            ),
            helped(
                "What it shines at. Left out: what is picked, or where you look",
                three("aim", "Aim", "m", 10.0),
            ),
            more(
                "power",
                "Power",
                "In watts, for a sun in watts for each square meter. Left out: bright enough to be seen at the exposure the scene has",
            ),
            helped("How the view is turned", three("view_axes", "View", "°", 180.0)),
            helped("The point the view turns about", three("looks_at", "Looks At", "m", 10.0)),
            more("looks_wide", "Looks Wide", "How much the view shows there, from its middle to its upper edge, in meters"),
            new(),
        ],
        ..plain(
            id,
            name,
            ("Add", 2),
            "Add a light that shines at what is picked, or where you look. Shift+T and a click turn it to another place",
            Run::Change(add),
        )
    })
    .into();
    all.push(sky(
        "add_sky",
        "Sky",
        "sky",
        "world sun daylight environment background atmosphere nishita outdoor dome",
        "Light everything by a clear sky with its sun. A scene has one sky: another Add changes that one",
        Run::Change(add_sky),
    ));
    all.push(sky(
        "add_sky_picture",
        "Sky Picture...",
        "picture",
        "world hdri hdr exr environment dome background panorama",
        "Light everything by an HDRI, a picture of all the light around a real place",
        Run::Change(add_sky),
    ));
    all
}

/// The sky of a scene, as one of a type. A new one is as bright as the exposure of the scene wants it.
fn add_sky(edit: &mut Edit, args: &Args) -> Result<()> {
    let (kind, path) = (args.text("kind").to_owned(), args.text("path").trim().to_owned());
    ensure!(kind != "picture" || !path.is_empty(), "Which picture?");
    let object = edit.id()?;
    let there = {
        let scene = &edit.state.scene;
        // the one in the back that is seen, or else any
        let mut all: Vec<_> = skies(scene).cloned().collect();
        all.sort();
        let node = |id: &Name| sky_of(scene, scene.objects().get(id)?).cloned();
        all.into_iter().find_map(|id| Some((node(&id)?, id)))
    };
    let is_new = there.is_none();
    let (node, object) = match there {
        Some((node, object)) => (node, object),
        None => {
            let below = edit.state.scene.nodes().len() as f64 * 62.0;
            let node = edit.add_node(SKY, [0.0, below])?;
            let mut record = Object::new(&edit.state.scene.free_label("Sky"), Some(&node));
            super::collections::into_active(edit, &mut record);
            edit.put_object(&object, record);
            (node, object)
        }
    };
    let was = edit
        .state
        .scene
        .nodes()
        .get(&node)
        .and_then(|n| n.setting("kind"))
        .cloned();
    edit.set(&node, "kind", kind.as_str().into())?;
    if !path.is_empty() {
        edit.set(&node, "image", path.as_str().into())?;
    }
    // for a white wall in the sun to be white. Pictures say themselves how bright they are, and are made for no exposure at all
    if is_new || was.is_some_and(|was| was.text() != Some(&kind)) {
        let stops = f64::from(edit.state.scene.grade().exposure);
        let usual = match &*kind {
            "sky" => 0.02,
            "color" => 0.25,
            _ => 1.0,
        };
        edit.set(&node, "strength", round(usual * (-stops).exp2()).into())?;
    }
    edit.pick(vec![object]);
    Ok(())
}

/// A number as a person would choose it.
fn round(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return x;
    }
    let by = 10f64.powf(x.log10().floor() - 1.0);
    neat((x / by).round() * by)
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let object = edit.id()?;
    let given = |name: &str| args.0.get(name).and_then(Value::numbers::<3>);
    let amount = |name: &str| args.0.get(name).and_then(Value::number);
    // what it is to light
    let picked = edit.state.picked.clone();
    let around = picked.iter().map(|id| subject(edit, Some(id))).reduce(joined);
    let (middle, wide) = match (around, given("looks_at"), amount("looks_wide")) {
        (None, Some(at), Some(wide)) => (at, wide * 0.4),
        _ => {
            let (low, high) = around.unwrap_or_else(|| subject(edit, None));
            let half: V3 = std::array::from_fn(|k| (high[k] - low[k]) / 2.0);
            let middle = std::array::from_fn(|k| low[k] + half[k]);
            (middle, half.iter().map(|x| x * x).sum::<f64>().sqrt())
        }
    };
    let aim = given("aim").unwrap_or(middle);
    // over the left shoulder of who looks at it, where one puts the first light
    let view = turned(given("view_axes").unwrap_or([60.0, 0.0, 30.0]));
    let level = |v: V3| unit([v[0], v[1], 0.0]);
    let (side, back) = (view.map(|row| row[0]), view.map(|row| row[2]));
    let side = level(side).unwrap_or(STILL[0]);
    let back = level(back).unwrap_or_else(|| across(side, STILL[2]));
    let from = unit(std::array::from_fn(|k| {
        back[k] * 0.6 - side[k] * 0.5 + STILL[2][k] * 0.8
    }))
    .unwrap_or(STILL[2]);
    let far = (wide * 2.6).clamp(1e-3, 1e6);
    let location = given("location")
        .unwrap_or_else(|| std::array::from_fn(|k| neat((aim[k] + from[k] * far) * 1e4).round() / 1e4));
    let way = minus(location, aim);
    let far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
    let back = unit(way).ok_or_else(|| anyhow!("A light can't shine at the place where it stands"))?;
    ensure!(far.is_finite(), "That is too far away");
    let side = unit(across(STILL[2], back)).unwrap_or(STILL[0]);
    let turn = flipped(&[side, across(back, side), back]);

    let of = args.text("kind");
    let (setting, usual) = match of {
        // what falls on a white wall that faces it, for the wall to be white
        "sun" => ("strength", 3.0),
        "area" => ("power", PI * PI * far * far),
        _ => ("power", 4.0 * PI * PI * far * far),
    };
    let stops = f64::from(edit.state.scene.grade().exposure);
    let power = amount("power").unwrap_or_else(|| round(usual * (-stops).exp2()));
    let below = edit.state.scene.nodes().len() as f64 * 62.0;
    let node = edit.add_node(LIGHT, [0.0, below])?;
    edit.set(&node, "kind", of.into())?;
    edit.set(&node, setting, power.into())?;
    match of {
        "sun" => {}
        "area" => edit.set(&node, "size", round(wide).max(1e-3).into())?,
        _ => edit.set(&node, "radius", round(wide * 0.1).max(1e-4).into())?,
    }
    let usual = of[..1].to_uppercase() + &of[1..];
    let name = tidy(args.text("name")).unwrap_or(usual);
    let mut record = Object::new(&edit.state.scene.free_label(&name), Some(&node));
    record.set("location", location.into());
    record.set("rotation", Rotation::of(&turn).into());
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}
