// SPDX-License-Identifier: GPL-3.0-or-later
//! For a name that is not there: the ones that were probably meant.

/// " Did you mean move, remove or rename?", or nothing when no name is like it. It goes behind the sentence that says what is
/// missing.
pub(crate) fn meant<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> String {
    let wanted = name.to_lowercase();
    let mut near: Vec<(usize, &str)> = all
        .filter_map(|one| {
            let have = one.to_lowercase();
            let far = distance(&wanted, &have);
            let part = wanted.len() > 2 && (have.contains(&wanted) || have.len() > 2 && wanted.contains(&have));
            let close = far <= 1 + wanted.chars().count() / 4;
            (close || part).then_some((if close { far } else { 100 + have.len() }, one))
        })
        .collect();
    near.sort();
    near.dedup();
    let nearest = near.first().map_or(0, |n| n.0);
    near.retain(|n| n.0 == nearest || nearest >= 100);
    near.truncate(3);
    let names: Vec<&str> = near.into_iter().map(|(_, n)| n).collect();
    match names.split_last() {
        None => String::new(),
        Some((one, [])) => format!(". Did you mean {one}?"),
        Some((last, rest)) => format!(". Did you mean {} or {last}?", rest.join(", ")),
    }
}

/// How many letters have to be put in, taken out, changed or swapped with the next one to make one word of the other.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().take(64).collect(), b.chars().take(64).collect());
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j - 1] + same).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

#[test]
fn near_names_come_nearest_first() {
    let all = ["add_cube", "add_cone", "move", "rename", "remove_custom"];
    let near = |name| meant(name, all.into_iter());
    assert_eq!(near("add_cueb"), ". Did you mean add_cube?");
    assert_eq!(near("Move"), ". Did you mean move?");
    assert_eq!(near("cube"), ". Did you mean add_cube?");
    assert_eq!(near("render"), "");
}
