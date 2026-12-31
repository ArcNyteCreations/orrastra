// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes the keys on an object's place anew when the place itself is written another way: another origin, or a rotation that went
//! into the shape. The object has to stay where it is at every frame. Most often every key only moves or grows by the same
//! amount. Where that is not enough, each frame gets a key, when the person asked for that.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::at;
use orrastra_scene::{
    Action, Channel, Matrix, Name, Object, PLACE, Time, Transform, Value, channel_at, each_key, setting_of,
};

use crate::Edit;
use crate::keyed::Keyed;
use crate::keyed::{channels_of, part_of};

const MOST: f64 = 100_000.0; // frames

impl Edit {
    /// The settings of an object's place that have keys or an expression.
    pub(crate) fn driven_place(&self, object: &Object) -> Vec<Name> {
        let all = self.state.scene.driven(object.all());
        all.into_iter().filter(|s| PLACE.contains(s)).map(Name::from).collect()
    }

    /// Makes the keys of an object fit `now`, which is how it is to be written at this frame. Its shape stands `way` in its own
    /// space from now on. Gives the object with what its keys leave free.
    pub(crate) fn remake(&mut self, id: &Name, now: &Object, way: &Matrix, every: bool) -> Result<Object> {
        let label = self.label(id);
        let bare = self.bare_object(id)?;
        let time = self.time();
        let driven = self.driven_place(&bare).join(", ").replace('_', " ");
        let said = bare.all().map("expr").into_iter().flat_map(|e| e.iter());
        for (path, _) in said {
            ensure!(
                !PLACE.contains(&setting_of(path)),
                "{label} has an expression on its {}. Take it away first",
                setting_of(path).replace('_', " ")
            );
        }
        let mut new = now.clone();
        self.own_action_if_shared(id, &mut new);
        let action_id = new.action().cloned().ok_or_else(|| anyhow!("{label} has no keys"))?;
        let action = Action::clone(
            self.state
                .scene
                .actions()
                .get(&action_id)
                .ok_or_else(|| anyhow!("{label} has no keys"))?,
        );

        // the frames that are looked at: from the first key to the last, and a few beyond
        let on_place = |path: &str| PLACE.contains(&setting_of(path));
        let mut keyed: Vec<f64> = vec![];
        for (_, channel) in action.every_channel().filter(|(p, _)| on_place(p)) {
            keyed.extend(Channel::read(channel).keys().map(|k| k.frame));
        }
        keyed.sort_by(f64::total_cmp);
        let first = keyed.first().map_or(time.frame, |f| f.floor());
        let last = keyed.last().map_or(time.frame, |f| f.ceil());
        ensure!(
            last - first <= MOST,
            "The keys of {label} go over too many frames for this"
        );
        let whole = (0..=(last - first) as usize).map(|i| first + i as f64);
        let beyond = [1.0, 7.0, 30.0].into_iter().flat_map(|by| [first - by, last + by]);
        let mut frames: Vec<f64> = whole.chain(keyed).chain(beyond).chain([time.frame]).collect();
        frames.sort_by(f64::total_cmp);
        frames.dedup();

        // how the object is written at each of them: from here outward, so rotations go on without a jump
        let back = way.back().ok_or_else(|| anyhow!("{label} has a scale of zero"))?;
        let to = now.transform();
        let shape = to
            .from_shape()
            .back()
            .ok_or_else(|| anyhow!("Those axes can't be used"))?;
        let object = |frame: f64| (at(time).object)(&self.state.scene, id, &bare, Time { frame, ..time }).into_owned();
        let start = frames.iter().position(|f| *f == time.frame).unwrap_or(0);
        let mut wanted: Vec<Option<Transform>> = vec![None; frames.len()];
        for steps in [(start..frames.len()).collect::<Vec<_>>(), (0..=start).rev().collect()] {
            let mut near = to;
            for i in steps {
                let was = object(frames[i]).transform();
                let goal = was.frame().of(&was.from_shape()).of(&back).of(&shape);
                near = near.at(&goal).ok_or_else(|| {
                    anyhow!(
                        "The scale of {label} is zero at frame {}, so this can't be done",
                        frames[i]
                    )
                })?;
                let slant = near.slant;
                ensure!(
                    (0..9).all(|k| (slant[k / 3][k % 3] - to.slant[k / 3][k % 3]).abs() < 1e-6),
                    "The keys of {label} would stretch it askew, which keys can't hold"
                );
                wanted[i] = Some(near);
            }
        }
        let wanted: Vec<Object> = wanted
            .into_iter()
            .map(|t| {
                let mut object = now.clone();
                object.set_transform(&t.expect("each was looked at"));
                object
            })
            .collect();
        let was: Vec<Object> = frames.iter().map(|f| object(*f)).collect();

        // each number of the place, before and after
        let mut fits = action.clone();
        let mut each = action.clone();
        each.change_channels(|path, channel| (!on_place(path)).then(|| (path.clone(), channel.clone())));
        let settings = PLACE
            .iter()
            .filter(|s| now.setting(s).is_some_and(|v| v.list().is_some()));
        for setting in settings {
            let usual = now.setting(setting).cloned().unwrap_or(Value::Null);
            for path in channels_of(setting, &usual) {
                let line = |all: &[Object]| -> Vec<f64> {
                    let one = |o: &Object| o.setting(setting).and_then(|v| part_of(&path, v)?.number());
                    all.iter().map(|o| one(o).unwrap_or_default()).collect()
                };
                let (from, to) = (line(&was), line(&wanted));
                if let Some(channel) = action.channel(&path) {
                    let end = |by: fn(f64, f64) -> f64| {
                        (0..from.len()).reduce(|a, b| if by(from[a], from[b]) == from[a] { a } else { b })
                    };
                    let (a, b) = (end(f64::min).unwrap_or(0), end(f64::max).unwrap_or(0));
                    let by = if same(from[a], from[b]) {
                        1.0
                    } else {
                        (to[b] - to[a]) / (from[b] - from[a])
                    };
                    let more = to[a] - from[a] * by;
                    let moved = each_key(
                        channel,
                        |key| {
                            (
                                key.frame,
                                key.value.number().map_or(key.value.clone(), |v| (v * by + more).into()),
                            )
                        },
                        |handle| handle * by,
                    );
                    fits.set_channel(&path, Some(moved));
                }
                if to.iter().any(|x| !same(*x, to[start])) {
                    let keys = frames
                        .iter()
                        .zip(&to)
                        .filter(|(f, _)| f.fract() == 0.0 && (first..=last).contains(f));
                    let keys = keys.map(|(f, x)| Value::List([(*f).into(), (*x).into(), "linear".into()].into()));
                    let keys = [("keys".into(), Value::List(keys.collect()))];
                    each.set_channel(&path, Some(Value::Map(keys.into_iter().collect())));
                }
            }
        }
        // whether the new keys say what they should, beyond the last of them too
        let right = |action: &Action| {
            frames.iter().zip(&wanted).all(|(frame, wanted)| {
                PLACE.iter().all(|setting| {
                    let Some(typed) = now.setting(setting) else { return true };
                    let is = channel_at(action, setting, typed, *frame);
                    let goal = wanted.setting(setting);
                    match (is.list(), goal.and_then(Value::list)) {
                        (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| match (a.number(), b.number()) {
                            (Some(a), Some(b)) => same(a, b),
                            _ => a == b,
                        }),
                        _ => true,
                    }
                })
            })
        };
        let action = match () {
            () if right(&fits) => fits,
            () if !every => bail!(
                "{label} has keys on its {driven}, and moving them along is not enough for this. Turn on A Key on Each Frame, or take the keys away first"
            ),
            () if right(&each) => each,
            () => bail!(
                "The keys of {label} go on before the first or after the last, which a key on each frame can't hold"
            ),
        };
        self.put_action(&action_id, action);
        if self.state.scene.actions().get(&action_id).is_none() {
            new.take("action"); // no key was left, so the record is gone
        }
        Ok(new)
    }

    pub(crate) fn own_action_if_shared<T: Keyed>(&mut self, id: &str, thing: &mut T) {
        let Some(action) = thing.action().cloned() else { return };
        let scene = &self.state.scene;
        if scene.objects_acting(&action).count() + scene.nodes_acting(&action).count() > 1 {
            self.own_action(id, thing);
        }
    }
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-7 * (1.0 + a.abs().max(b.abs()))
}
