// SPDX-License-Identifier: GPL-3.0-or-later
//! Groups of nodes. The graph stays flat: a node says which group it is in, and a group which one it is in itself, so nothing that
//! works the nodes out has to know. Files hold them as "nets".

use std::collections::HashSet;

use crate::{Map, Name, Node, Scene, Value};

/// What a node, a frame or a note says about the group it is in.
pub const GROUP: &str = "net";

impl Scene {
    /// Every group by id, with what the file says about it.
    pub fn groups(&self) -> impl Iterator<Item = (&Name, &Map)> {
        let all = match self.graph("nets") {
            Some(Value::Map(all)) => Some(all),
            _ => None,
        };
        all.into_iter()
            .flat_map(|all| all.iter())
            .filter_map(|(id, one)| match one {
                Value::Map(one) => Some((id, one)),
                _ => None,
            })
    }

    pub fn group(&self, id: &str) -> Option<&Map> {
        match self.graph("nets")? {
            Value::Map(all) => all.map(id),
            _ => None,
        }
    }

    /// The group a node or a group is in. None at the top, and when that group is gone.
    pub fn group_of(&self, id: &str) -> Option<&Name> {
        let all = match self.nodes().get(id) {
            Some(node) => node.all(),
            None => self.group(id)?,
        };
        all.text(GROUP).filter(|group| self.group(group).is_some())
    }

    /// This group, the one it is in, and so on. Ends also where a broken file goes round in a circle.
    pub fn groups_around<'a>(&'a self, group: Option<&'a Name>) -> Vec<&'a Name> {
        let (mut all, mut next) = (vec![], group);
        while let Some(group) = next.filter(|g| !all.contains(g)) {
            all.push(group);
            next = self.group_of(group);
        }
        all
    }

    /// This group and all in it, however deep.
    pub fn groups_within(&self, group: &str) -> HashSet<&Name> {
        let within = |id: &&Name| self.groups_around(Some(id)).iter().any(|g| ***g == *group);
        self.groups().map(|(id, _)| id).filter(within).collect()
    }

    /// The nodes in a group, those of the groups in it too, sorted.
    pub fn nodes_within(&self, group: &str) -> Vec<Name> {
        let groups = self.groups_within(group);
        let mut all: Vec<Name> = groups.iter().flat_map(|g| self.nodes_of(g)).cloned().collect();
        all.sort();
        all
    }

    /// What stands for a node where only this group, or the top, is shown: itself, or the group there that it is in. None when it
    /// is somewhere else.
    pub fn stands_for<'a>(&'a self, node: &'a Name, shown: Option<&Name>) -> Option<&'a Name> {
        let around = self.groups_around(self.group_of(node));
        match shown {
            None => Some(around.last().copied().unwrap_or(node)),
            Some(shown) => match around.iter().position(|g| *g == shown)? {
                0 => Some(node),
                i => Some(around[i - 1]),
            },
        }
    }

    /// What people know a node or a group by: the name it was given, else what it does. Of a node inside an asset, `shelf/board`,
    /// both are said.
    pub fn title(&self, id: &str) -> String {
        let Some(node) = self.nodes().get(id) else {
            if let Some(label) = self.group(id).and_then(|g| g.text("label")) {
                return label.to_string();
            }
            let Some((outer, inner)) = id.split_once('/') else {
                return id.to_owned();
            };
            let mut title = self.title(outer);
            let mut asset = self.nodes().get(outer).and_then(|n| self.asset(n));
            for part in inner.split('/') {
                let node = asset.and_then(|a| a.nodes.iter().find(|(id, _)| **id == *part));
                let own = node.map_or(part, |(_, node)| self.titled(node));
                title = format!("{own} in {title}");
                asset = node.and_then(|(_, node)| self.asset(node));
            }
            return title;
        };
        self.titled(node).to_owned()
    }

    fn titled<'a>(&self, node: &'a Node) -> &'a str {
        let label = node.all().text("label").filter(|l| !l.is_empty());
        label.unwrap_or_else(|| self.kind(node).map_or(&node.kind, |k| &k.name))
    }

    /// Whether people know a node by this name.
    pub fn is_called(&self, node: &Node, name: &str) -> bool {
        self.titled(node) == name
    }
}
