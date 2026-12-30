// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things are: the one place that says in which order location, rotation, scale, origin and parents count.
//!
//! A point `p` of an object's shape stands at
//!
//! `parent * kept * (location + slant * rotation * scale * axes⁻¹ * (p - origin))`
//!
//! `kept` is `parent_inverse`: the parent's inverse from the moment of parenting, so nothing jumps then. The delta is added to
//! the location and comes over the rotation and the scale. Constraints will come after the parent, from first to last. `parent` is
//! where the parent's origin stands and how it is turned and sized: its shape and origin don't count, only its place.

use std::collections::HashMap;

use crate::matrix::{
    Matrix, Turn, after, apart, flipped, lengths, plus, rotation_in, sized, times, turned, volume, way,
};
use crate::{Name, Object, Scene, Transform, Value};

impl Transform {
    /// Where the origin stands, how the axes are turned and sized: without the parent.
    pub fn frame(&self) -> Matrix {
        let rotation = after(&turned(self.delta.rotation), &self.rotation.turn());
        let straight = after(&rotation, &sized(times(self.scale, self.delta.scale)));
        Matrix {
            turn: after(&self.slant, &straight),
            at: plus(self.location, self.delta.location),
        }
    }

    /// From the shape's own space to the origin's.
    pub fn from_shape(&self) -> Matrix {
        let turn = flipped(&turned(self.origin_rotation));
        let at = way(&turn, self.origin).map(|x| 0.0 - x);
        Matrix { turn, at }
    }

    /// The same way of writing it, standing at `frame`. The delta stays as it is. None when `frame` is flat, or the delta is.
    pub fn at(&self, frame: &Matrix) -> Option<Transform> {
        let (rotation, scale, slant) = apart(&frame.turn, times(self.scale, self.delta.scale))?;
        if self.delta.scale.contains(&0.0) {
            return None;
        }
        let own = after(&flipped(&turned(self.delta.rotation)), &rotation);
        Some(Transform {
            location: std::array::from_fn(|i| crate::matrix::neat(frame.at[i] - self.delta.location[i])),
            rotation: self.rotation.with(&own),
            scale: std::array::from_fn(|i| crate::matrix::neat(scale[i] / self.delta.scale[i])),
            slant,
            ..*self
        })
    }
}

/// What an object takes from its parent's place.
pub(crate) fn taken(parent: &Matrix, object: &Object) -> Matrix {
    let takes = object.setting("parent_takes").and_then(Value::list).unwrap_or_default();
    let [location, rotation, scale] = std::array::from_fn(|i| takes.get(i) != Some(&Value::Bool(false)));
    if location && rotation && scale {
        return *parent;
    }
    let mut size = lengths(&parent.turn).map(|x| if x < 1e-12 { 1.0 } else { x });
    if volume(&parent.turn) < 0.0 {
        size[2] = -size[2];
    }
    let turn: Turn = if rotation {
        rotation_in(&parent.turn)
    } else {
        crate::matrix::STILL
    };
    Matrix {
        turn: after(&turn, &sized(if scale { size } else { [1.0; 3] })),
        at: if location { parent.at } else { [0.0; 3] },
    }
}

impl Scene {
    /// An object, its parent, that one's parent, and so on. A file can hold a circle, though no tool makes one: it ends there.
    pub fn line(&self, object: &str) -> Vec<(&Name, &Object)> {
        let mut all: Vec<(&Name, &Object)> = vec![];
        let mut next = self.objects().full(object);
        while let Some((name, one)) = next {
            // long lines are rare, and a circle is found the second time round at the latest
            if all.len() >= 32 && all.len().is_power_of_two() {
                let mut seen = std::collections::HashSet::new();
                if let Some(again) = all.iter().position(|(n, _)| !seen.insert(*n)) {
                    all.truncate(again);
                    break;
                }
            }
            if all.len() < 32 && all.iter().any(|(n, _)| *n == name) {
                break;
            }
            all.push((name, one));
            next = one.parent().and_then(|p| self.objects().full(p));
        }
        all
    }

    /// Where an object's origin stands in the world, and how its axes are turned and sized.
    pub fn frame(&self, object: &str) -> Option<Matrix> {
        let line = self.line(object);
        let first = line.last()?;
        let mut now = self.held_by_none(first.1).of(&first.1.transform().frame());
        for (_, object) in line.iter().rev().skip(1) {
            now = held(&now, object).of(&object.transform().frame());
        }
        Some(now)
    }

    /// From the space of an object's shape to the world, in meters.
    pub fn world(&self, object: &str) -> Option<Matrix> {
        let own = self.objects().get(object)?.transform();
        Some(self.frame(object)?.of(&own.from_shape()))
    }

    /// What stands before an object's own place: its parent, and what was kept when it got it.
    pub fn held(&self, object: &str) -> Matrix {
        let Some(one) = self.objects().get(object) else {
            return Matrix::NONE;
        };
        let parent = one.parent().filter(|p| ***p != *object);
        match parent.and_then(|p| self.frame(p)) {
            Some(parent) => held(&parent, one),
            None => self.held_by_none(one),
        }
    }

    /// The same for one whose parent is no object, or nothing at all: that one stays where it was last.
    fn held_by_none(&self, object: &Object) -> Matrix {
        match object.parent() {
            Some(parent) if self.objects().get(parent).is_none() => object
                .all()
                .get("parent_was")
                .and_then(Matrix::read)
                .map_or(Matrix::NONE, |was| held(&was, object)),
            _ => kept(object),
        }
    }
}

fn kept(object: &Object) -> Matrix {
    let kept = object.all().get("parent_inverse").and_then(Matrix::read);
    kept.unwrap_or(Matrix::NONE)
}

fn held(parent: &Matrix, object: &Object) -> Matrix {
    if on_a_part(object) {
        return Matrix::NONE;
    }
    taken(parent, object).of(&kept(object))
}

/// It goes along with a point or a joint of its parent. Those are not worked out yet.
pub(crate) fn on_a_part(object: &Object) -> bool {
    object.all().text("parent_type").is_some_and(|t| &**t != "OBJECT")
}

/// What to keep so that an object is held by `parent` just as `before`. None when what it takes from the parent is flat.
pub fn keep(object: &Object, parent: &Matrix, before: &Matrix) -> Option<Matrix> {
    Some(taken(parent, object).back()?.of(before))
}

/// Where many objects are, for whoever asks about all of them: each parent is worked out once.
pub struct Places<'a> {
    scene: &'a Scene,
    frames: HashMap<&'a str, Matrix>,
}

impl<'a> Places<'a> {
    pub fn new(scene: &'a Scene) -> Places<'a> {
        Places {
            scene,
            frames: HashMap::new(),
        }
    }

    /// [`Scene::frame`]
    pub fn frame(&mut self, name: &str, object: &'a Object) -> Matrix {
        let Some(parent) = object.parent() else {
            return kept(object).of(&object.transform().frame());
        };
        let parent = match self.frames.get(&**parent) {
            Some(known) => Some(*known),
            None => {
                let line = self.scene.line(parent);
                let round = line.iter().any(|(n, _)| ***n == *name);
                if round || line.is_empty() {
                    return self.scene.frame(name).unwrap_or(Matrix::NONE);
                }
                let known = line.iter().position(|(n, _)| self.frames.contains_key(&***n));
                let mut now = known.map(|i| self.frames[&**line[i].0]);
                for (name, object) in line[..known.unwrap_or(line.len())].iter().rev() {
                    let before = now.map_or_else(|| self.scene.held_by_none(object), |now| held(&now, object));
                    let frame = before.of(&object.transform().frame());
                    self.frames.insert(name, frame);
                    now = Some(frame);
                }
                now
            }
        };
        let before = parent.map_or(Matrix::NONE, |p| held(&p, object));
        before.of(&object.transform().frame())
    }

    /// [`Scene::world`]
    pub fn world(&mut self, name: &str, object: &'a Object) -> Matrix {
        self.frame(name, object).of(&object.transform().from_shape())
    }
}
