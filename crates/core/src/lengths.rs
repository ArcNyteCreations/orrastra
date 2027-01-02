// SPDX-License-Identifier: GPL-3.0-or-later
//! Lengths in a material that can't be meant for the object it is on: most come of a file that counts in centimeters, or of an object
//! that was made larger or smaller.

use orrastra_scene::{Material, Name, Scene};

/// So many nodes behind a material are looked at.
const MOST: usize = 500;
/// Of a length smaller than this share of the longest side nobody sees anything.
const SMALLEST: f64 = 1e-5;

/// A length of a node that is far off, and which way.
#[derive(Debug, PartialEq)]
pub struct FarOff {
    pub node: Name,
    /// What people call the node, and its setting.
    pub called: [Name; 2],
    pub meters: f64,
    pub is_large: bool,
}

/// What of a material is far too large or small for something whose longest side is so long, in meters.
pub fn far_off(scene: &Scene, material: &Material, longest: f64) -> Vec<FarOff> {
    let mut found: Vec<FarOff> = vec![];
    if !(longest.is_finite() && longest > 0.0) {
        return found;
    }
    for (_, node, _) in material.feeds() {
        for id in scene.steps(&node.into(), MOST) {
            let Some(node) = scene.nodes().get(&id).filter(|_| !found.iter().any(|f| f.node == id)) else {
                continue;
            };
            // how many times as long as the object is too much. What is scaled can be small itself
            let (length, most) = match &*node.kind {
                "look_bump" => ("distance", 2.0),
                "look_displace" => ("scale", 10.0),
                _ => continue,
            };
            let Some(kind) = scene.kind(node) else { continue };
            let setting = kind.settings.iter().find(|s| *s.id == *length);
            // wired, it can be anything
            let Some(setting) = setting.filter(|_| !scene.wires_in(&id).any(|w| *w.into == *length)) else {
                continue;
            };
            let said = node.setting(length);
            let Some(meters) = said.unwrap_or(&setting.default).number() else {
                continue;
            };
            let share = meters.abs() / longest;
            // none at all is meant, and so is what nobody touched
            let is_small = share < SMALLEST && meters != 0.0 && said.is_some_and(|x| *x != setting.default);
            if share > most || is_small {
                found.push(FarOff {
                    node: id,
                    called: [kind.name.clone(), setting.name.clone()],
                    meters,
                    is_large: !is_small,
                });
            }
        }
    }
    found
}
