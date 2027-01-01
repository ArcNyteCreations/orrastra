// SPDX-License-Identifier: GPL-3.0-or-later
//! Objects that go along with a face, an edge, a point or a hole of their parent, and origins that do with one of their own shape. Where
//! the part is lies in the file, so nothing has to be worked out to draw a scene. After every command those whose shape changed are
//! looked at again. Knows no window and no jobs.

use std::collections::{BTreeSet, HashMap};

use orrastra_nodes::{Anchor, Followed, Footing, footing, footings_before};
use orrastra_scene::{Map, Matrix, Name, Object, Rotation, Scene, V3, Value, after, minus, neat, turned};

use crate::Edit;
use crate::commands::{hold, rides_itself, set_origin};

/// What a command knows about followers of which the shape is taken elsewhere. The newest counts.
#[derive(Default)]
pub(crate) struct Carried {
    /// Where a child has to be in the new shape, in its space.
    children: HashMap<Name, Matrix>,
    /// Objects whose origin was put where it has to be.
    origins: Vec<Name>,
}

/// Where a part is, when it can be found. `place` is where what follows stands, in the space of the shape: in the middle of a hole it
/// goes by that, else by the place on the part itself.
pub(crate) fn taken_hold(
    scene: &Scene,
    node: &Name,
    part: &Anchor,
    place: V3,
    time: orrastra_nodes::Time,
) -> Option<Followed> {
    let on = footing(scene, node, time);
    let plain = Followed::of(part, false, &on)?;
    let Some(center) = Followed::of(part, true, &on) else {
        return Some(plain);
    };
    let far = |v: V3| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let (middle, axis) = (center.frame.at, center.frame.turn.map(|row| row[2]));
    let off = minus(place, middle);
    let along: f64 = (0..3).map(|i| off[i] * axis[i]).sum();
    let beside: V3 = std::array::from_fn(|i| off[i] - along * axis[i]);
    let is_in_it = far(beside) < 0.5 * far(minus(plain.frame.at, middle));
    Some(if is_in_it { center } else { plain })
}

/// Has the origin of an object go along with a part of its own shape from now on. It stays where it is. False when there is no such part.
pub(crate) fn tie_origin(edit: &mut Edit, id: &Name, part: &Anchor) -> anyhow::Result<bool> {
    let mut object = edit.bare_object(id)?;
    let origin = edit.object(id)?.transform().origin;
    let node = object.node().cloned();
    let found = node.and_then(|node| taken_hold(&edit.state.scene, &node, part, origin, edit.time()));
    let Some(found) = found else { return Ok(false) };
    object.set("origin_part", found.write(Map::default()));
    edit.put_bare_object(id, object);
    Ok(true)
}

/// After a command: those that go along with a part of a shape that is another one now.
pub(crate) fn keep_up(edit: &mut Edit, before: Option<&Scene>) {
    let carried = std::mem::take(&mut edit.carried);
    let scene = edit.state.scene.clone();
    let all: Vec<Name> = scene.followers().cloned().collect();
    if all.is_empty() {
        if before.is_some() {
            orrastra_nodes::let_go();
        }
        return;
    }
    if before.is_some_and(|before| before.stamp() == scene.stamp()) {
        return;
    }
    let time = edit.time();
    let was = |id: &Name| before.and_then(|before| before.objects().get(id));
    // what each node gave before
    let mut old: HashMap<Name, (orrastra_nodes::Key, bool)> = HashMap::new();
    if let Some(before) = before {
        let objects = all.iter().filter_map(|id| scene.objects().get(id));
        let parents = objects.clone().filter_map(|o| scene.objects().get(o.parent()?));
        let nodes: BTreeSet<&Name> = objects.chain(parents).filter_map(|o| o.node()).collect();
        let nodes = nodes.into_iter().filter(|node| before.nodes().get(node).is_some());
        let nodes: Vec<Name> = nodes.cloned().collect();
        let was = footings_before(before, &nodes, time, &scene);
        old.extend(nodes.into_iter().zip(was));
    }
    // what it gives now, and whether that is the same
    let mut known: HashMap<Name, (Footing, bool)> = HashMap::new();
    let mut shape = |node: &Name| {
        let (on, same) = known.entry(node.clone()).or_insert_with(|| {
            let on = footing(&scene, node, time);
            let same = old.get(node) == Some(&(on.key, on.moves));
            (on, same)
        });
        (on.clone(), *same)
    };
    let (mut lost, mut round, mut stuck) = (vec![], vec![], vec![]);
    for id in &all {
        let Some(object) = scene.objects().get(id) else {
            continue;
        };
        let is_old = was(id).is_some_and(|o| std::sync::Arc::ptr_eq(o, object));
        if let Some(part) = object.followed_part() {
            let parent = object.parent().and_then(|p| Some((p, scene.objects().get(p)?)));
            let node = parent.and_then(|(_, o)| o.node());
            let same_node = parent.is_some_and(|(p, _)| was(p).is_some_and(|o| o.node() == node));
            let mut found = node.map(&mut shape);
            let changed = !is_old || !same_node || found.as_ref().is_none_or(|(_, same)| !same);
            if let Some(old) = Followed::read(&Value::Map(part.clone())).filter(|_| changed) {
                let rides = rides_itself(&scene, id);
                found = found.filter(|_| !rides);
                let mut now = looked_at(&old, found.as_ref().map(|(on, _)| on));
                now.moves &= !rides;
                if now.lost && !old.lost {
                    if rides { &mut round } else { &mut lost }.push(id);
                }
                let to = carried.children.get(id);
                if now != old || to.is_some() {
                    let mut one = Object::clone(object);
                    one.set("parent_part", now.write(part.clone()));
                    if let Some(to) = to {
                        let _ = hold(&mut one, &now.frame, to); // neither of the two is flat
                    }
                    edit.put_bare_object(id, one);
                }
            }
        }
        if let Some(part) = object.origin_part() {
            let same_node = was(id).is_some_and(|o| o.node() == object.node());
            let found = object.node().map(&mut shape);
            let changed = !is_old && !same_node || found.as_ref().is_none_or(|(_, same)| !same);
            let Some(old) = Followed::read(&Value::Map(part.clone())).filter(|_| changed) else {
                continue;
            };
            let now = looked_at(&old, found.as_ref().map(|(on, _)| on));
            if now.lost && !old.lost {
                lost.push(id);
            }
            let stays = carried.origins.contains(id) || now.frame.same(&old.frame, 1.0);
            if !stays && !with_part(edit, id, &old.frame, &now.frame) {
                stuck.push(id);
                continue;
            }
            if now != old
                && let Ok(mut one) = edit.bare_object(id)
            {
                one.set("origin_part", now.write(part.clone()));
                edit.put_bare_object(id, one);
            }
        }
    }
    let says = |all: &[&Name], what: [&str; 2]| match all {
        [] => None,
        [one] => Some(format!("{} {}", scene.label(one), what[0])),
        many => Some(format!("{} objects {}", many.len(), what[1])),
    };
    let lost = says(
        &lost,
        [
            "stays where it was: the part it goes along with is gone",
            "stay where they were: the parts they go along with are gone",
        ],
    );
    let round = says(
        &round,
        [
            "stays where it was: it makes the part itself that it goes along with",
            "stay where they were: they make the parts themselves that they go along with",
        ],
    );
    let stuck = says(
        &stuck,
        [
            "has keys, so its origin can't go along with the part it follows",
            "have keys, so their origins can't go along with the parts they follow",
        ],
    );
    for what in [lost, round, stuck].into_iter().flatten() {
        edit.say(what);
    }
}

fn looked_at(old: &Followed, on: Option<&Footing>) -> Followed {
    let mut now = match on {
        Some(on) => old.now(on),
        None => Followed {
            lost: true,
            ..old.clone()
        },
    };
    if now.frame.same(&old.frame, 1.0) {
        now.frame = old.frame; // no dust in the file
    }
    now
}

/// Takes an origin from where its part was to where that is now. False when its keys don't let it.
fn with_part(edit: &mut Edit, id: &Name, from: &Matrix, to: &Matrix) -> bool {
    let Some((by, object)) = from.back().map(|back| to.of(&back)).zip(edit.object(id).ok()) else {
        return false;
    };
    let was = object.transform();
    let straight = by.turn == Matrix::NONE.turn
        || by.same(
            &Matrix {
                at: by.at,
                ..Matrix::NONE
            },
            1.0,
        );
    let axes = match straight {
        true => was.origin_rotation,
        false => Rotation::of(&after(&by.turn, &turned(was.origin_rotation))).map(neat),
    };
    set_origin(edit, id, by.point(was.origin).map(neat), axes, false).is_ok()
}

fn change(edit: &mut Edit, id: &Name, what: &str, new: impl Fn(&Value) -> Option<Value>) {
    let Ok(mut object) = edit.bare_object(id) else { return };
    if let Some(now) = object.all().get(what).and_then(&new) {
        object.set(what, now);
        edit.put_bare_object(id, object);
    }
}

/// Has them go by other ids of nodes.
pub(crate) fn rename(edit: &mut Edit, new: impl Fn(&str) -> Option<Name> + Copy) {
    let all: Vec<Name> = edit.state.scene.followers().cloned().collect();
    for id in &all {
        for what in ["parent_part", "origin_part"] {
            change(edit, id, what, |was| Anchor::rename_written(was, new));
        }
    }
}

/// Those on this one object.
fn on_it(scene: &Scene, object: &Name) -> Vec<Name> {
    let follows = |id: &&Name| scene.objects().get(id).is_some_and(|o| o.followed_part().is_some());
    scene.children(object).filter(follows).cloned().collect()
}

/// The copy of a step. One inside of an asset is called by the id of that before the first `/`.
pub(crate) fn copy_of(copies: &HashMap<Name, Name>, id: &str) -> Option<Name> {
    let Some((first, inner)) = id.split_once('/') else {
        return copies.get(id).cloned();
    };
    Some(format!("{}/{inner}", copies.get(first)?).into())
}

/// This one object got a shape of its own, whose nodes have other ids now.
pub(crate) fn own_copy(edit: &mut Edit, object: &Name, copies: &HashMap<Name, Name>) {
    let new = |was: &Value| Anchor::rename_written(was, |id| copy_of(copies, id));
    for child in on_it(&edit.state.scene, object) {
        change(edit, &child, "parent_part", new);
    }
    change(edit, object, "origin_part", new);
}

/// The shape of an object is another one, or a part of that of another object, where `place` leads from the one to the other. What goes along
/// with it stays on it.
pub(crate) fn go_over(edit: &mut Edit, from: &Name, to: &Name, place: &Matrix) {
    for child in on_it(&edit.state.scene, from) {
        let Ok(mut object) = edit.bare_object(&child) else {
            continue;
        };
        let Some(Value::Map(mut part)) = object.all().get("parent_part").cloned() else {
            continue;
        };
        let frame = part.get("frame").and_then(Matrix::read).unwrap_or(Matrix::NONE);
        let kept = object.all().get("parent_inverse").and_then(Matrix::read);
        let held = edit.carried.children.get(&child).copied();
        let held = held.unwrap_or_else(|| frame.of(&kept.unwrap_or(Matrix::NONE)));
        part.set("frame", place.of(&frame).value());
        object.set("parent_part", Value::Map(part));
        object.set("parent", Value::Text(to.clone()));
        edit.put_bare_object(&child, object);
        edit.carried.children.insert(child, place.of(&held));
    }
    if from == to {
        change(edit, from, "origin_part", |was| {
            let mut all = was.map()?.clone();
            let frame = Matrix::read(all.get("frame")?)?;
            all.set("frame", place.of(&frame).value());
            Some(Value::Map(all))
        });
        edit.carried.origins.push(from.clone());
    }
}

/// A plain solid took a scale into its own numbers, along its own axes: the places on it go along.
pub(crate) fn resized(edit: &mut Edit, node: &Name, by: V3) {
    let all: Vec<Name> = edit.state.scene.followers().cloned().collect();
    for id in &all {
        for what in ["parent_part", "origin_part"] {
            change(edit, id, what, |was| {
                let part = Anchor::read(was).ok()?;
                part.handle.of.get(part.on).filter(|face| *face.by == **node)?;
                let mut all: Map = was.map()?.clone();
                all.set(
                    "rest",
                    std::array::from_fn::<f64, 3, _>(|i| part.rest[i] * by[i]).into(),
                );
                Some(Value::Map(all))
            });
        }
    }
}
