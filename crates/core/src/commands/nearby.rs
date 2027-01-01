// SPDX-License-Identifier: GPL-3.0-or-later
//! Move, turn and size with what is near: the objects around go along, the less the farther away they are.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use orrastra_nodes::{Time, places};
use orrastra_scene::{Kind, Name, Range, Scene, Setting, V3, dot, minus};

use super::places::tops;
use super::{Args, number, one_of, switch};
use crate::Edit;

/// The settings of a command that can take what is near along.
pub(super) fn settings() -> [Setting; 3] {
    let reach = "How far from the nearest picked origin others still go along";
    let falloff = "How they go along less the farther away they are";
    [
        switch(
            "pull_along",
            "Pull Nearby Along",
            "Objects around go along too, the less the farther away they are",
        ),
        Setting {
            unit: "m".into(),
            kind: Kind::Number(Range {
                min: 0.001,
                max: 1e6,
                usual: Some([0.1, 10.0]),
                step: 0.1,
                decimals: 3,
                whole: false,
            }),
            ..number("reach", "Reach", reach, 1.0)
        },
        one_of(
            "falloff",
            "Falloff",
            falloff,
            &["smooth", "sphere", "sharp", "linear", "constant"],
        ),
    ]
}

/// What a command of [`settings`] goes over: those it was given, whole, and with *Pull Nearby Along* those near them, each with how
/// much of it they get.
pub(super) fn taken_along(edit: &Edit, args: &Args) -> Result<Vec<(Name, f64)>> {
    let scene = &edit.state.scene;
    let all = tops(scene, args.objects(&edit.state)?);
    let reach = args.number("reach");
    let near = match args.is("pull_along") {
        true => nearby(scene, edit.time(), &all, reach),
        false => vec![],
    };
    let falloff = args.text("falloff");
    let near = near.into_iter().map(|(id, far)| (id, weight(falloff, far / reach)));
    let all = all.into_iter().map(|id| (id, 1.0));
    Ok(all.chain(near.filter(|(_, much)| *much > 0.0)).collect())
}

/// The objects whose origins are this near to one of these, and how far away they are. Not what hangs on these or holds them, and of
/// what hangs on another one near, only that one: the rest goes along with it. Nor what can't be seen or picked.
pub fn nearby(scene: &Scene, time: Time, of: &[Name], reach: f64) -> Vec<(Name, f64)> {
    let mut places = places(scene, time);
    let from: Vec<V3> = of.iter().filter_map(|id| Some(places.frame(id)?.at)).collect();
    let ends = |end: fn(f64, f64) -> f64, none: f64| -> V3 {
        std::array::from_fn(|i| from.iter().map(|p| p[i]).fold(none, end))
    };
    // most are far from all of them
    let (low, high) = (ends(f64::min, f64::INFINITY), ends(f64::max, f64::NEG_INFINITY));
    let about = |at: V3| (0..3).all(|i| at[i] > low[i] - reach && at[i] < high[i] + reach);
    let shows = scene.all_shown("view");
    let hangs_on = |id: &Name| {
        scene
            .line(id)
            .iter()
            .skip(1)
            .map(|(id, _)| (*id).clone())
            .collect::<Vec<_>>()
    };
    let held: HashSet<&Name> = of.iter().collect();
    let holds: HashSet<Name> = of.iter().flat_map(hangs_on).collect();
    let mut near = vec![];
    for (id, at) in origins(scene, time).iter().filter(|(_, at)| about(*at)) {
        let apart = from.iter().map(|p| minus(*at, *p)).map(|by| dot(by, by));
        let far = apart.fold(f64::INFINITY, f64::min);
        if far < reach * reach
            && !held.contains(id)
            && let Some(object) = scene.objects().get(id)
            && !holds.contains(id)
            && shows(object)
            && !scene.is_locked(object)
            && !hangs_on(id).iter().any(|up| held.contains(up))
        {
            near.push((id.clone(), far.sqrt()));
        }
    }
    let tops: HashSet<Name> = tops(scene, near.iter().map(|(id, _)| id.clone()).collect())
        .into_iter()
        .collect();
    near.retain(|(id, _)| tops.contains(id));
    near
}

/// Where the origins of all objects are. Known from the time before for the same scene: each picture of a drag asks anew what stood
/// around as it began.
fn origins(scene: &Scene, time: Time) -> Arc<[(Name, V3)]> {
    type Known = (u64, Time, Arc<[(Name, V3)]>);
    static LAST: Mutex<Option<Known>> = Mutex::new(None);
    let of = (scene.stamp(), time);
    let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, _, all)) = last().as_ref().filter(|(stamp, time, _)| (*stamp, *time) == of) {
        return all.clone();
    }
    let mut places = places(scene, time);
    let all = scene.objects().iter();
    let all: Arc<[_]> = all
        .filter_map(|(id, _)| Some((id.clone(), places.frame(id)?.at)))
        .collect();
    *last() = Some((of.0, of.1, all.clone()));
    all
}

/// From 1 in the middle to 0 at the rim, where `t` is 1: as the brushes have it.
fn weight(falloff: &str, t: f64) -> f64 {
    match falloff {
        _ if t >= 1.0 => 0.0,
        "sphere" => (1.0 - t * t).sqrt(),
        "sharp" => (1.0 - t) * (1.0 - t),
        "linear" => 1.0 - t,
        "constant" => 1.0,
        _ => 1.0 - t * t * (3.0 - 2.0 * t),
    }
}
