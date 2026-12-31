// SPDX-License-Identifier: GPL-3.0-or-later
//! What a setting is at a moment. The one place that is asked, so keys and expressions come in here and nowhere else.

use std::borrow::Cow;

use orrastra_scene::{Channel, Kind, Map, Moment, Name, Node, Places, Range, Scene, Setting, Value, kind, value_at};

use crate::Time;

/// What a setting of a node is at this moment. `reads` gets the other nodes an expression looked at: when one of them changes,
/// this is asked again, though no wire joins the two. The key of a result holds the values, and so all they came from.
pub fn setting_at(scene: &Scene, node: &Node, setting: &Setting, time: Time, reads: &mut Vec<Name>) -> Value {
    let typed = node.setting(&setting.id).unwrap_or(&setting.default);
    let action = node.action().and_then(|a| scene.actions().get(a));
    if action.is_none() && node.all().map("expr").is_none() {
        return typed.clone();
    }
    let mut says =
        |channel: &str, frame: f64, value: f64| said(scene, node.all(), channel, Time { frame, ..time }, value, reads);
    let now = value_at(action.map(|a| &**a), &setting.id, typed, time.frame, &mut says);
    fitted(setting, now, typed)
}

/// What the expression of a channel makes of the value it has without. None when it has none.
fn said(_scene: &Scene, all: &Map, channel: &str, _time: Time, _value: f64, _reads: &mut Vec<Name>) -> Option<f64> {
    let _text = all.map("expr")?.text(channel)?;
    None // piece 8 works it out
}

/// A curve can swing over what a setting takes: it stops there, as a hand does.
fn fitted(setting: &Setting, now: Value, typed: &Value) -> Value {
    let one = |r: &Range, v: &Value| {
        let x = v.number().unwrap_or_default().clamp(r.min, r.max.max(r.min));
        if r.whole {
            Value::from(x.round_ties_even() as i64)
        } else {
            x.into()
        }
    };
    let now = match (&setting.kind, now) {
        (Kind::Number(r), now) if now != *typed => one(r, &now),
        (Kind::Numbers(r), Value::List(all)) if Value::List(all.clone()) != *typed => {
            Value::List(all.iter().map(|v| one(r, v)).collect())
        }
        (_, now) => now,
    };
    if setting.refuses(&now).is_some() {
        typed.clone()
    } else {
        now
    }
}

/// Whether anything but its wires makes a node another one at another frame.
pub(crate) fn moves(scene: &Scene, node: &Node) -> bool {
    let action = node.action().and_then(|a| scene.actions().get(a));
    action.is_some_and(|a| a.every_channel().any(|(_, c)| Channel::read(c).moves()))
        || node.all().map("expr").is_some_and(|e| !e.is_empty())
}

/// A moment of a scene, with keys and expressions worked out.
pub fn at(time: Time) -> Moment {
    Moment {
        time,
        object: |scene, _, object, time| {
            let mut says = |channel: &str, frame: f64, value: f64| {
                said(scene, object.all(), channel, Time { frame, ..time }, value, &mut vec![])
            };
            orrastra_scene::object_at(scene, object, time.frame, &mut says)
        },
        node: |scene, _, node, time| {
            let driven = scene.driven(node.all());
            let Some(kind) = kind(&node.kind).filter(|_| !driven.is_empty()) else {
                return Cow::Borrowed(node);
            };
            let mut now = node.clone();
            for setting in driven.iter().filter_map(|s| kind.setting(s)) {
                now.set(&setting.id, setting_at(scene, node, setting, time, &mut vec![]));
            }
            Cow::Owned(now)
        },
    }
}

/// Where the objects of a scene are at a moment.
pub fn places(scene: &Scene, time: Time) -> Places<'_> {
    Places::new(scene, at(time))
}
