// SPDX-License-Identifier: GPL-3.0-or-later
//! Fog: one node, and one setting of it says how much. It lies over the whole scene, up to the height of the object that shows it, and gets
//! thinner above that.

use anyhow::Result;
use orrastra_scene::{Name, Object, Scene, V3};

use crate::values::quick;
use crate::{Call, Data, NodeCode, Sort};

/// The type of node that an object shows when it is fog.
pub const FOG: &str = "fog";

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
    sort: Sort::Rows,
    ..quick(FOG, |call| Ok(vec![Data::Fog(fog(call)?)]))
}];

/// What a fog node gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Fog {
    /// How much of the light a meter of it meets, up to its object.
    pub density: f64,
    /// How much of that goes on.
    pub color: V3,
    /// Where it goes: 1 is ahead, -1 back.
    pub anisotropy: f64,
    /// So many meters above its object it is as thick as 1 / e of what it is there.
    pub height: f64,
}

impl Fog {
    /// How far one sees through it, as weather people say it: to where a fiftieth is left of how much something dark stands out.
    pub fn sees(&self) -> Option<f64> {
        (self.density > 0.0).then(|| GONE / self.density)
    }
}

const GONE: f64 = 3.912;
/// How far one sees at 1, in meters. At half of that it is four times as far: small numbers are for thin haze, which is seen over kilometers.
const NEAREST: f64 = 10.0;

fn fog(call: &Call) -> Result<Fog> {
    Ok(Fog {
        density: GONE / NEAREST * call.number("amount").max(0.0).powi(2),
        color: call.numbers("color"),
        anisotropy: call.number("anisotropy"),
        height: call.number("height"),
    })
}

/// The node of the fog that an object is.
pub fn fog_of<'a>(scene: &'a Scene, object: &'a Object) -> Option<&'a Name> {
    let node = object.node()?;
    (*scene.nodes().get(node)?.kind == *FOG).then_some(node)
}

/// All objects that are fog, found without looking at the others.
pub fn fogs(scene: &Scene) -> impl Iterator<Item = &Name> {
    scene.nodes_typed(FOG).flat_map(|node| scene.objects_of(node))
}
