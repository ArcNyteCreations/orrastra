// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps that the shapes of a scene lack because they can't be done, in the words people read.

use std::collections::{HashMap, HashSet};

use orrastra_nodes::{Results, Wrong};
use orrastra_scene::{Name, Scene};

/// A step that is left out of an object.
pub struct LeftOut {
    pub object: Name,
    /// As many others lack it too.
    others: usize,
    /// Of an asset's or a linked scene's, its node, then a slash and the one inside.
    pub step: Name,
    title: String,
    why: String,
}

/// All steps that the objects of a scene lack, each once, in the order of the objects and of their steps.
pub fn left_out(scene: &Scene, results: &Results) -> Vec<LeftOut> {
    let short = results.all.iter().filter(|(_, outcome)| !outcome.without.is_empty());
    let short: HashMap<&Name, _> = short.map(|(want, o)| (&want.node, &o.without)).collect();
    let mut all: Vec<LeftOut> = vec![];
    if short.is_empty() {
        return all;
    }
    let mut at: HashMap<&Name, usize> = HashMap::new();
    for (id, object) in scene.objects().iter() {
        let mut seen = HashSet::new();
        let steps = [object.node(), object.paint()].into_iter().flatten();
        for step in steps.filter_map(|node| short.get(node)).flat_map(|steps| steps.iter()) {
            if !seen.insert(step) {
                continue;
            }
            if let Some(known) = at.get(step) {
                all[*known].others += 1;
                continue;
            }
            at.insert(step, all.len());
            all.push(LeftOut {
                object: id.clone(),
                others: 0,
                step: step.clone(),
                title: scene.title(step),
                why: results.wrong.get(step).map_or(String::new(), |why| why_not(scene, why)),
            });
        }
    }
    all
}

impl LeftOut {
    /// Plate is without Hole: its outline is open
    pub fn said(&self, scene: &Scene) -> String {
        let others = match self.others {
            0 => " is".into(),
            1 => " and 1 more object are".into(),
            many => format!(" and {many} more objects are"),
        };
        let gap = if self.why.is_empty() { "" } else { ": " };
        let label = scene.label(&self.object);
        format!("{label}{others} without {}{gap}{}", self.title, self.why)
    }
}

/// Why there is no result, with the names people see.
pub fn why_not(scene: &Scene, wrong: &Wrong) -> String {
    match wrong {
        Wrong::Waits(id) => format!("Waits for {}", scene.title(id)),
        _ => wrong.to_string(),
    }
}
