// SPDX-License-Identifier: GPL-3.0-or-later
//! What a stroke of paint hangs on: the faces it was drawn on, so that it goes along when they do. A layer keeps it beside its strokes,
//! in its setting `on`, as a list for each: parts with a `from`, the first point of the stroke that lies on them.

use orrastra_field::{Stands, Twin, dot};
use orrastra_scene::Value;
use orrastra_strokes::Stroke;

use crate::Anchor;

/// On something round another part of a stroke begins where it turned this far, in degrees: if it becomes larger, both go out their own way.
const TURNS: f64 = 15.0;

/// The faces a stroke lies on.
pub fn hang(twin: &Twin, stands: &mut Stands, stroke: &Stroke) -> Value {
    let mut all: Vec<Value> = vec![];
    let mut last: Option<Anchor> = None;
    for (from, point) in stroke.points.iter().enumerate() {
        let Some(mut on) = twin.face_at(point.at, 0.1 * point.radius) else {
            continue;
        };
        let face = on.handle.of.remove(0);
        // as it will be found again, to the last digit
        let Ok(stand) = stands.find(&face, on.rest, on.at) else {
            continue;
        };
        let same = last.as_ref().is_some_and(|last| {
            let out = last.out.expect("a face has one");
            last.handle.of[0] == face && dot(out, stand.out) > TURNS.to_radians().cos()
        });
        if same {
            continue;
        }
        on.handle.of.push(face);
        let anchor = Anchor {
            object: None,
            handle: on.handle,
            on: 0,
            rest: on.rest,
            at: stand.at,
            axes: Some(stand.axes),
            out: Some(stand.out),
        };
        let Value::Map(mut written) = anchor.write() else {
            unreachable!("it is a map")
        };
        written.set("from", Value::Int(from as i64));
        all.push(Value::Map(written));
        last = Some(anchor);
    }
    Value::List(all.into())
}

/// From which of its points on a stroke hangs on which face.
pub fn hangs_on(written: &Value) -> Vec<(usize, Anchor)> {
    let one = |part: &Value| {
        let from = part.map()?.get("from").and_then(Value::number).unwrap_or(0.0);
        Some((from as usize, Anchor::read(part).ok()?)) // of a later build
    };
    written.list().unwrap_or_default().iter().filter_map(one).collect()
}
