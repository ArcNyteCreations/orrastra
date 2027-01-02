// SPDX-License-Identifier: GPL-3.0-or-later
//! Adding lights. A light is a node with an object that says where it stands, so moving, aiming and changing one is what it is for all else.

use std::f64::consts::PI;

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::light::{LIGHT, Light, Shines, light_of, lights};
use orrastra_nodes::places;
use orrastra_nodes::sky::{SKY, skies, sky_of};
use orrastra_scene::{
    Kind, Material, Name, Object, Range, Rotation, STILL, SURFACE, Scene, Setting, V3, Value, across, dot, flipped,
    matter, minus, neat, turned, unit,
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
    for (id, name, words, about, run) in CARDS {
        all.push(Command {
            words,
            long: true, // looks for what there is to light
            inputs: vec![new()],
            ..plain(id, name, ("Add", 2), about, Run::Change(run))
        });
    }
    all
}

type Change = fn(&mut Edit, &Args) -> Result<()>;

/// Cards that stand around a light on a film set. All are ordinary objects that no camera sees.
const CARDS: [(&str, &str, &str, &str, Change); 4] = [
    (
        "add_flag",
        "Flag",
        "light blocker gobo cutter card shadow black",
        "Put a black card between the active light and what it lights, to keep light off a part of it. Move it and scale it as any object",
        |edit, args| add_card(edit, args, "add_flag"),
    ),
    (
        "add_net",
        "Net",
        "light scrim blocker half stop card",
        "Put a net between the active light and what it lights, which lets half of the light through. The color in its material says how much",
        |edit, args| add_card(edit, args, "add_net"),
    ),
    (
        "add_diffusion",
        "Diffusion",
        "light silk frost paper soften soft card",
        "Put white cloth between the active light and what it lights, which makes the light soft",
        |edit, args| add_card(edit, args, "add_diffusion"),
    ),
    (
        "add_bounce_card",
        "Bounce Card",
        "light reflector fill white board card",
        "Put a white card on the other side of what the active light lights, which gives some of its light back into the shadows",
        |edit, args| add_card(edit, args, "add_bounce_card"),
    ),
];

fn add_card(edit: &mut Edit, _: &Args, id: &str) -> Result<()> {
    let object = edit.id()?;
    let (light, subject_at) = {
        let scene = &edit.state.scene;
        let is = |id: &&Name| scene.objects().get(id).is_some_and(|o| light_of(scene, o).is_some());
        let active = edit.state.active.as_ref().filter(is);
        let mut others: Vec<&Name> = lights(scene).collect();
        others.sort();
        // right after another card it is for the light that one faces
        let last = edit.state.active.as_ref().filter(|id| is_card(scene, id));
        let faced = last.and_then(|card| {
            let mut places = places(scene, edit.time());
            let card = places.frame(card)?;
            let faces = card.turn.map(|row| row[2]);
            let mut best: Option<(f64, &Name)> = None;
            for id in &others {
                let Some(place) = places.frame(id) else { continue };
                let light = scene.objects().get(id).and_then(|o| Light::at(scene, o, edit.time()));
                let way = match light.map(|l| l.shape) {
                    Some(Shines::Sun { .. }) => place.turn.map(|row| row[2]),
                    _ => minus(place.at, card.at),
                };
                let along = unit(way).map_or(-1.0, |way| dot(way, faces));
                if best.is_none_or(|(most, _)| along > most) {
                    best = Some((along, id));
                }
            }
            best.map(|(_, id)| id)
        });
        let light = active.or(faced).or_else(|| others.first().copied()).cloned();
        let picked = edit.state.picked.iter();
        let lit: Vec<&Name> = picked.filter(|id| !is(id) && !is_card(scene, id)).collect();
        let around = lit.into_iter().map(|id| subject(edit, Some(id))).reduce(joined);
        (light, around)
    };
    let (low, high) = subject_at.unwrap_or_else(|| subject(edit, None));
    let middle: V3 = std::array::from_fn(|k| (low[k] + high[k]) / 2.0);
    let wide = (minus(high, low).iter().map(|x| x * x).sum::<f64>().sqrt() / 2.0).max(1e-3);
    let place = light
        .as_ref()
        .and_then(|id| places(&edit.state.scene, edit.time()).frame(id));
    // without a light as if one stood where a first one goes
    let mut way = [-0.5, -0.6, 0.8];
    let mut far = wide * 2.6;
    let mut room = f64::INFINITY;
    if let Some(place) = place {
        let sun = light.as_ref().and_then(|id| {
            let object = edit.state.scene.objects().get(id)?;
            let light = Light::at(&edit.state.scene, object, edit.time())?;
            matches!(light.shape, Shines::Sun { .. }).then(|| place.turn.map(|row| row[2]))
        });
        way = sun.unwrap_or_else(|| minus(place.at, middle));
        if sun.is_none() {
            far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
            room = far * 0.9;
        }
    }
    let to = unit(way).unwrap_or(STILL[2]);
    let (from, faces, side) = match id {
        "add_bounce_card" => {
            let away = unit([-to[0], -to[1], 0.0]).unwrap_or(STILL[0]);
            (away.map(|x| x * wide * 1.6), away.map(|x| -x), wide * 1.6)
        }
        // outside of what it shades, and halfway where there is room, but never behind the light
        _ => (to.map(|x| x * (far / 2.0).max(wide * 1.1).min(room)), to, wide * 1.2),
    };
    let location: V3 = std::array::from_fn(|k| (neat((middle[k] + from[k]) * 1e4)).round() / 1e4);
    let right = unit(across(STILL[2], faces)).unwrap_or(STILL[0]);
    let turn = flipped(&[right, across(faces, right), faces]);

    let name = CARDS.iter().find(|card| card.0 == id).map_or("Card", |card| card.1);
    let node = edit.add_node("field_box", [0.0, edit.state.scene.nodes().len() as f64 * 62.0])?;
    let side = round(side).min(1e4); // as large as a box can be
    edit.set(&node, "size", [side, side, round(side * 0.01)].into())?;
    let mut record = Object::new(&edit.state.scene.free_label(name), Some(&node));
    record.set("location", location.into());
    record.set("rotation", Rotation::of(&turn).into());
    let material = card_material(edit, id, name)?;
    record.set("material", Value::Text(material));
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}

/// If an object stands around a light, out of sight of every camera. Nobody lights one.
pub(super) fn is_card(scene: &Scene, id: &Name) -> bool {
    let Some(object) = scene.objects().get(id) else {
        return false;
    };
    let Some((node, _)) = scene.material_of(object).1.fed(SURFACE) else {
        return false;
    };
    let node = scene.nodes().get(node).filter(|n| *n.kind == *"look_seen");
    node.and_then(|n| n.setting("ray_camera")) == Some(&false.into())
}

/// What a card is made of: its own, so a change to one leaves the others.
fn card_material(edit: &mut Edit, id: &str, name: &str) -> Result<Name> {
    let (kind, color) = match id {
        "add_flag" => ("matt", 0.0),
        // light goes through both of its sides
        "add_net" => ("transparent", 0.5_f64.sqrt()),
        "add_diffusion" => ("translucent", 0.9),
        _ => ("matt", 0.9),
    };
    let look = edit.add_node("look_lobe", [0.0; 2])?;
    edit.set(&look, "kind", kind.into())?;
    edit.set(&look, "colour", [color; 3].into())?;
    let seen = edit.add_node("look_seen", [220.0, 0.0])?;
    edit.set(&seen, "ray_camera", false.into())?;
    if id != "add_bounce_card" {
        edit.set(&seen, "ray_glossy", false.into())?;
    }
    // what comes through one side of cloth has to find the other
    if ["add_flag", "add_net"].contains(&id) {
        edit.set(&seen, "ray_transmission", false.into())?;
    }
    edit.connect(&look, "shader", &seen, "shader")?;
    let material = edit.id()?;
    let label = edit.state.scene.free_material_label(name);
    let mut made = Material::new(&label, matter("plastic").expect("it is in the table"));
    made.feed(SURFACE, Some((&*seen, "shader")));
    edit.put_material(&material, made);
    Ok(material)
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
pub(super) fn round(x: f64) -> f64 {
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
