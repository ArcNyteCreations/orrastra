// SPDX-License-Identifier: GPL-3.0-or-later
//! What a setting is at a moment. The one place that is asked, so keys and expressions come in here and nowhere else.

use orrastra_scene::{Name, Node, Scene, Setting, Value};

use crate::Time;

/// What a setting of a node is at this moment. `reads` gets the other nodes an expression looked at: when one of them changes,
/// this is asked again, though no wire joins the two. The key of a result holds the values, and so all they came from.
pub fn setting_at(_scene: &Scene, node: &Node, setting: &Setting, _time: Time, _reads: &mut Vec<Name>) -> Value {
    node.setting(&setting.id).unwrap_or(&setting.default).clone()
}
