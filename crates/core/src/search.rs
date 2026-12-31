// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds things by name: tools, node types, preferences, and what the window adds from the scene.

use orrastra_scene::{Name, NodeKind, kinds};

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
    /// Adds a node of this type.
    Node(&'static NodeKind),
    Preference(&'static Preference),
    /// An object, by its id.
    Object(Name),
    /// A setting of what is picked, by its name.
    Setting(Name),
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
    all.extend(kinds().iter().filter_map(|k| {
        let found = Found {
            what: FoundKind::Node(k),
            name: format!("Add {}", k.name).into(),
        };
        let more = format!("add node {} {}", k.group, k.id);
        Some((search.rate(&k.name, &more)? + 50, found))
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
}
