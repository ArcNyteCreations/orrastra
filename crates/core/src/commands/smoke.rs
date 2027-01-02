// SPDX-License-Identifier: GPL-3.0-or-later
//! Adding smoke: a node with an object that says where it stands, as a light is.

use anyhow::Result;
use orrastra_nodes::smoke::SMOKE;
use orrastra_scene::{Object, Value};

use super::{Args, Command, Run, new, plain};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        words: "volume mist fog cloud steam haze dust plume puff",
        inputs: [super::planes::standing(), vec![new()]].concat(),
        ..plain(
            "add_smoke",
            "Smoke",
            ("Add", 2),
            "Add a cloud of smoke at the 3D cursor. Rendered shows it, other views the box it is in",
            Run::Change(add),
        )
    }]
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0;
    let node = edit.add_node(SMOKE, [0.0, below])?;
    let scene = &edit.state.scene;
    let setting = |id: &str| scene.nodes().get(&node)?.setting(id).and_then(Value::numbers::<3>);
    let high = setting("size").map_or(0.0, |[_, _, z]| z);
    let mut record = Object::new(&scene.free_label("Smoke"), Some(&node));
    super::planes::stand_new(scene, &mut record, -high / 2.0, args);
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}
