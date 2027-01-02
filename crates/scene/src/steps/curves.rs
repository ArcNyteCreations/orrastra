// SPDX-License-Identifier: GPL-3.0-or-later
//! From form 5 to 6: Spline and Curve to Tube go along true curves.
//!
//! Before, they went straight from point to point. Those that were saved go on doing so, and look as they did.

use crate::{Map, Value};

pub(super) fn from_5(top: Map) -> Map {
    let mut top = super::in_assets(top, from_5);
    let Some(mut graph) = top.map("graph").cloned() else {
        return top;
    };
    let Some(mut nodes) = graph.map("nodes").cloned() else {
        return top;
    };
    let mut any = false;
    for (id, node) in graph.map("nodes").into_iter().flat_map(Map::iter) {
        let Value::Map(node) = node else { continue };
        let (setting, value): (_, Value) = match node.text("type").map(|t| &**t) {
            Some("field_spline") => ("smooth", false.into()),
            Some("field_curve") => ("corner_angle", 0.0.into()),
            _ => continue,
        };
        let mut settings = node.map("params").cloned().unwrap_or_default();
        settings.set(setting, value);
        let mut node = node.clone();
        node.set("params", Value::Map(settings));
        nodes.set(id, Value::Map(node));
        any = true;
    }
    if any {
        graph.set("nodes", Value::Map(nodes));
        top.set("graph", Value::Map(graph));
    }
    top
}
