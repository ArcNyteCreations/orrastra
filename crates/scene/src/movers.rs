// SPDX-License-Identifier: GPL-3.0-or-later
//! Which objects can stand elsewhere, or be another way, at another frame. The rest of a scene is worked out once and then only
//! looked at while it plays.

use std::collections::{HashMap, HashSet};

use crate::motion;
use crate::{Map, Name, Object, Scene, Value};

impl Scene {
    /// Every object that is not the same at every frame: by its own keys and expressions, or by what it goes along with. In doubt
    /// an object is among them. For the settings of nodes, [`crate::motion::still_frames`] and those like it say when they stand still: what
    /// is new and changes with time belongs in one of the two.
    pub fn movers(&self) -> HashSet<Name> {
        let mut movers = HashSet::new();
        for (id, object) in self.objects().iter() {
            if self.moves_itself(object) {
                movers.insert(id.clone());
            }
        }
        let mut after = self.after();
        // what goes along with a shape follows the nodes that move it, though its object stands still
        let carries = |id: &&Name| {
            let node = self.objects().get(id).and_then(|o| o.node());
            node.is_some_and(|node| motion::moves(self, node))
        };
        let mut left: Vec<&Name> = after
            .keys()
            .copied()
            .filter(|id| movers.contains(*id) || carries(id))
            .collect();
        while let Some(id) = left.pop() {
            for other in after.remove(id).into_iter().flatten() {
                movers.insert(other.clone());
                left.push(other);
            }
        }
        movers
    }

    /// By what an object goes by: those that do. Most of a scene goes by nothing.
    fn after(&self) -> HashMap<&Name, Vec<&Name>> {
        let mut after: HashMap<&Name, Vec<&Name>> = HashMap::new();
        for (id, object) in self.objects().iter().filter(|(_, o)| o.goes_by_others()) {
            let by = self.goes_by(object).into_iter();
            by.for_each(|by| after.entry(by).or_default().push(id));
        }
        after
    }

    /// The objects that can stand elsewhere when the shapes of these nodes change: what follows a part of one, an origin that does, and
    /// all that goes by those.
    pub fn followers_of(&self, nodes: &HashSet<Name>) -> HashSet<Name> {
        let is_of = |object: Option<&Object>| object.and_then(|o| o.node()).is_some_and(|n| nodes.contains(n));
        let follows = |id: &&Name| {
            self.objects().get(id).is_some_and(|o| {
                let parent = o.parent().and_then(|p| self.objects().get(p));
                o.origin_part().is_some() && is_of(Some(o))
                    || o.followed_part().is_some() && is_of(parent.map(|p| &**p))
            })
        };
        let mut left: Vec<&Name> = self.followers().filter(follows).collect();
        let mut all: HashSet<Name> = left.iter().map(|id| (*id).clone()).collect();
        if !left.is_empty() {
            let after = self.after();
            while let Some(id) = left.pop() {
                let others = after.get(id).into_iter().flatten().copied();
                left.extend(others.filter(|other| all.insert((*other).clone())));
            }
        }
        all
    }

    fn moves_itself(&self, object: &Object) -> bool {
        let all = object.all();
        let action = all.text("action").and_then(|a| self.actions().get(a));
        action.is_some_and(|a| a.moves())
            || says(all).next().is_some()
            || all.get("parent_later").is_some()
            || object
                .followed_part()
                .is_some_and(|p| p.get("moves") == Some(&Value::Bool(true)))
            || object.constraints().any(|c| !c.muted() && (c.trails() || c.curve()))
    }

    /// Whether keys or an expression can change a constraint of an object.
    pub(crate) fn drives_constraints(&self, object: &Object) -> bool {
        let all = object.all();
        let action = all.text("action").and_then(|a| self.actions().get(a));
        let keyed = action.into_iter().flat_map(|a| a.every_channel()).map(|(path, _)| path);
        keyed.chain(says(all)).any(|path| path.starts_with("constraints."))
    }

    /// Finds out of nodes and objects whether keys or an expression can change one of these settings, none of which has parts. It is
    /// given what the file says about them. For many: every action is looked at once.
    pub fn all_driven(&self, settings: &'static [&str]) -> impl Fn(&Map) -> bool {
        let one = |path: &Name| settings.contains(&&**path);
        let actions = self.actions().iter();
        let keyed = actions.filter(|(_, action)| action.every_channel().any(|(path, _)| one(path)));
        let keyed: HashSet<&Name> = keyed.map(|(id, _)| id).collect();
        move |all| !keyed.is_empty() && all.text("action").is_some_and(|a| keyed.contains(a)) || says(all).any(one)
    }
}

/// The channels that have expressions.
fn says(all: &Map) -> impl Iterator<Item = &Name> {
    all.map("expr").into_iter().flat_map(|e| e.iter()).map(|(path, _)| path)
}
