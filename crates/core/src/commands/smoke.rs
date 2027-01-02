// SPDX-License-Identifier: GPL-3.0-or-later
//! Adding smoke, fire and fog: a node with an object that says where it stands, as a light is.

use anyhow::Result;
use orrastra_nodes::fog::FOG;
use orrastra_nodes::smoke::SMOKE;
use orrastra_scene::{Object, Value};

use super::lights::round;
use super::{Args, Command, Run, new, plain};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let one = |id, name, words, about, run| Command {
        words,
        inputs: [super::planes::standing(), vec![new()]].concat(),
        ..plain(id, name, ("Add", 2), about, Run::Change(run))
    };
    vec![
        one(
            "add_smoke",
            "Smoke",
            "volume mist cloud steam haze dust plume puff",
            "Add a cloud of smoke at the 3D cursor. Rendered shows it, other views the box it is in",
            |edit, args| add(edit, args, (SMOKE, "Smoke"), vec![]),
        ),
        one(
            "add_fire",
            "Fire",
            "volume flame burning campfire torch candle explosion",
            "Add a fire at the 3D cursor, which lights what is around it. Rendered shows it, other views the box it is in",
            |edit, args| {
                // as bright as a white wall in the sun, whatever exposure the scene has
                let strength = round(0.02 * (-f64::from(edit.state.scene.grade().exposure)).exp2());
                let settings = vec![
                    ("shape", "flame".into()),
                    ("fire", true.into()),
                    ("fire_strength", strength.into()),
                    ("size", [1.0, 1.0, 1.8].into()),
                    ("density", 4.0.into()),
                    ("color", [0.2; 3].into()),
                    ("softness", 0.5.into()),
                    ("billow_size", 0.4.into()),
                    ("rise", 1.5.into()),
                ];
                add(edit, args, (SMOKE, "Fire"), settings)
            },
        ),
        one(
            "add_fog",
            "Fog",
            "volume mist haze atmosphere air beams rays depth weather",
            "Add fog over the whole scene, from the 3D cursor's height up. Lights get beams in it. Rendered shows it",
            |edit, args| add(edit, args, (FOG, "Fog"), vec![]),
        ),
    ]
}

fn add(edit: &mut Edit, args: &Args, (kind, name): (&str, &str), settings: Vec<(&str, Value)>) -> Result<()> {
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0;
    let node = edit.add_node(kind, [0.0, below])?;
    for (id, value) in settings {
        edit.set(&node, id, value)?;
    }
    let scene = &edit.state.scene;
    let setting = |id: &str| scene.nodes().get(&node)?.setting(id).and_then(Value::numbers::<3>);
    let high = setting("size").map_or(0.0, |[_, _, z]| z);
    let mut record = Object::new(&scene.free_label(name), Some(&node));
    super::planes::stand_new(scene, &mut record, -high / 2.0, args);
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}
