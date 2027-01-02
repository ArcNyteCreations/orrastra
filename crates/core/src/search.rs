// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds things by name: tools, node types, preferences, and what the window adds from the scene.

use std::collections::HashSet;

use orrastra_nodes::codes;
use orrastra_scene::{Name, NodeKind, kinds};

use crate::brushes::Kit;
use crate::commands::{Command, commands};
use crate::preferences::{Preference, Preferences, preferences};

/// Something search found.
pub struct Found {
    pub what: FoundKind,
    pub name: Name,
}

#[derive(Clone)]
pub enum FoundKind {
    Command(&'static Command),
    /// Adds a node of this type, if Orrastra can work it out already.
    Node {
        kind: &'static NodeKind,
        ready: bool,
    },
    /// A type of node the person made, by its id.
    Asset(Name),
    /// A tool people know from elsewhere that is not here yet, and what to know about that.
    Later(&'static str),
    /// A brush, by what it is for and its name.
    Brush(Kit, Name),
    Preference(&'static Preference),
    /// An object, by its id.
    Object(Name),
    /// A setting of what is picked, by its name.
    Setting(Name),
}

/// What people look for that is not here yet: its name, other words for it, and what it comes with. A tool that is built goes out
/// of here.
const LATER: [(&str, &str, &str); 1] = [(
    "Knife",
    "cut topology",
    "It comes with the cutter: an outline drawn on a face splits it, and what is inside can be pulled",
)];

/// The kind of zone, as `create_zone` calls it, that a type of node is the start or the end of; true for the start.
pub fn zone_of(kind: &str) -> Option<(&'static str, bool)> {
    let (of, end) = kind.rsplit_once('_')?;
    let zone = match of {
        "foreach" => "each",
        "repeat" => "repeat",
        "sim" => "simulation",
        _ => return None,
    };
    matches!(end, "begin" | "end").then_some((zone, end == "begin"))
}

/// What else people call some types of nodes.
pub fn more_words(kind: &str) -> &'static str {
    match kind {
        "field_boolean" => "cut subtract difference union add join intersect carve hole",
        "field_edge_bevel" => "round chamfer fillet",
        "field_array" | "copies_array" => "copies copy duplicate repeat row line grid pattern many",
        "field_radial" => "copies copy duplicate repeat ring circle round pattern many",
        "field_shell" => "hollow shell thickness wall",
        "field_simple_deform" => "bend twist taper stretch",
        "field_displace" => "engrave emboss",
        "text_shape" => "letters font words",
        "foreach_begin" | "repeat_begin" => "loop zone iterate",
        "sim_begin" => "zone physics simulate loop",
        _ => "",
    }
}

/// How well something fits what was typed.
pub struct Search {
    words: Vec<String>,
}

impl Search {
    pub fn new(query: &str) -> Search {
        Search {
            words: query.split_whitespace().map(str::to_lowercase).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The lower the better; nothing when it doesn't fit. Every word has to be somewhere, in any order. Better: at the start of
    /// the name, then at the start of a word, then anywhere, then with one letter wrong.
    pub fn rate(&self, name: &str, more: &str) -> Option<usize> {
        let (short, more) = (name.to_lowercase(), more.to_lowercase());
        let each = self.words.iter().map(|w| {
            let parts = |t: &str, fits: &dyn Fn(&str) -> bool| t.split(|c: char| !c.is_alphanumeric()).any(fits);
            let starts = |t: &str| parts(t, &|x| x.starts_with(w.as_str()));
            let nearly = |t: &str| parts(t, &|x| is_near(w, x));
            match () {
                () if short.starts_with(w.as_str()) => Some(0),
                () if starts(&short) => Some(1),
                () if starts(&more) => Some(2),
                () if short.contains(w.as_str()) => Some(3),
                () if more.contains(w.as_str()) => Some(4),
                () if nearly(&short) => Some(6),
                () if nearly(&more) => Some(8),
                () => None,
            }
        });
        Some(each.sum::<Option<usize>>()? * 100 + name.len())
    }
}

/// Whether a word is the start of another but for one letter: missing, wrong, too many, or two that changed places.
fn is_near(word: &str, of: &str) -> bool {
    let (word, of): (Vec<char>, Vec<char>) = (word.chars().collect(), of.chars().collect());
    if word.len() < 4 || of.len() + 1 < word.len() {
        return false;
    }
    let same = word.iter().zip(&of).take_while(|(a, b)| a == b).count();
    let rest = |from: usize, into: usize| {
        let (a, b) = (&word[from.min(word.len())..], &of[into.min(of.len())..]);
        b.starts_with(a)
    };
    let changed = word.get(same).is_some() && word.get(same) == of.get(same + 1) && word.get(same + 1) == of.get(same);
    rest(same + 1, same + 1) || rest(same + 1, same) || rest(same, same + 1) || changed && rest(same + 2, same + 2)
}

/// Tools, node types and preferences whose name or other words fit, the best first. When nothing is typed: the tools, those that
/// were found last in front.
pub fn search(query: &str, chosen: &Preferences) -> Vec<(usize, Found)> {
    let search = Search::new(query);
    let shown = commands().iter().copied().filter(|c| c.menu.is_some());
    let of_command = |c: &'static Command| Found {
        what: FoundKind::Command(c),
        name: c.name.into(),
    };
    if search.is_empty() {
        let recent = chosen.recent();
        let rest = shown.filter(|c| !recent.iter().any(|r| r.id == c.id));
        let all = recent.iter().copied().chain(rest);
        return all.map(|c| (0, of_command(c))).collect();
    }
    let mut all: Vec<(usize, Found)> = shown
        .filter_map(|c| Some((search.rate(c.name, &format!("{} {}", c.words, c.help))?, of_command(c))))
        .collect();
    all.extend(LATER.iter().filter_map(|(name, words, why)| {
        let found = Found {
            what: FoundKind::Later(why),
            name: (*name).into(),
        };
        Some((search.rate(name, words)? + 150, found))
    }));
    for (kit, before, words) in [
        (Kit::Sculpt, "Sculpt With", "sculpt brush"),
        (Kit::Paint, "Paint With", "paint brush color"),
    ] {
        all.extend(kit.names().into_iter().filter_map(|name| {
            let rate = search.rate(&name, words)?;
            let found = Found {
                name: format!("{before} {name}").into(),
                what: FoundKind::Brush(kit, name),
            };
            Some((rate + 30, found))
        }));
    }
    let ready: HashSet<&str> = codes().map(|c| c.of).collect();
    // the end of a zone comes with its start
    let all_kinds = kinds().iter().filter(|k| zone_of(&k.id).is_none_or(|(_, first)| first));
    all.extend(all_kinds.filter_map(|k| {
        let ready = ready.contains(&*k.id);
        let found = Found {
            what: FoundKind::Node { kind: k, ready },
            name: format!("Add {}", k.name).into(),
        };
        let more = format!("add node {} {} {}", k.group, k.id, more_words(&k.id));
        // what can't be used yet comes after all that can
        Some((search.rate(&k.name, &more)? + if ready { 50 } else { 10_000 }, found))
    }));
    all.extend(preferences().iter().filter_map(|p| {
        let found = Found {
            what: FoundKind::Preference(p),
            name: p.setting.name.clone(),
        };
        let more = format!("preferences {} {} {}", p.part, p.words, p.setting.help);
        Some((search.rate(&p.setting.name, &more)? + 20, found))
    }));
    all.sort_by_key(|(rate, _)| *rate);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_wrong_letter_is_forgiven() {
        for typed in ["cylidner", "cylnder", "cylimder", "cyllinder", "zylinder", "cylinde"] {
            assert!(is_near(typed, "cylinder") || "cylinder".starts_with(typed), "{typed}");
        }
        for typed in ["cyl", "cone", "sphere", "clyidner"] {
            assert!(!is_near(typed, "cylinder"), "{typed}");
        }
    }

    #[test]
    fn what_is_built_is_not_said_to_come_later() {
        let built = |name: &str| crate::commands().iter().any(|c| c.name.trim_end_matches("...") == name);
        let all: Vec<_> = super::LATER.iter().map(|l| l.0).filter(|name| built(name)).collect();
        assert!(all.is_empty(), "take {all:?} out of LATER");
    }
}
