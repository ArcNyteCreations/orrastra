// SPDX-License-Identifier: GPL-3.0-or-later
//! Marks in square brackets, which say how letters are written.

/// How one letter is written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mark {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    /// Small capitals.
    pub caps: bool,
    /// A number of its own, for a material or a color.
    pub style: i64,
    /// Further from the next letter, in lines.
    pub apart: f64,
}

/// What stands in one pair of brackets.
struct Tag<'a> {
    ends: bool,
    name: &'a str,
    number: Option<f64>,
    /// Bytes, with the brackets.
    long: usize,
}

/// Reads brackets at the start of `text`: a word of small letters, perhaps a digit, perhaps `=` and a number.
fn tag(text: &str) -> Option<Tag<'_>> {
    let end = text.find(']')?;
    let inside = text.get(1..end)?;
    let (ends, inside) = inside.strip_prefix('/').map_or((false, inside), |rest| (true, rest));
    let (name, number) = match inside.split_once('=') {
        Some((name, number)) => {
            let good = |c: char| c.is_ascii_digit() || c == '.' || c == '-';
            (
                name,
                Some(number)
                    .filter(|n| n.chars().all(good))
                    .and_then(|n| n.parse().ok())
                    .map(Some)?,
            )
        }
        None => (inside, None),
    };
    let word = name.strip_suffix(|c: char| c.is_ascii_digit()).unwrap_or(name);
    let good = word.chars().all(|c| c.is_ascii_lowercase()) && (!word.is_empty() || name.is_empty());
    good.then_some(Tag {
        ends,
        name,
        number,
        long: end + 1,
    })
}

/// The number of the first style that has a name.
pub(crate) const NAMED: usize = 10;

fn put(mark: &mut Mark, name: &str, styles: &[&str]) -> bool {
    if let Some(i) = styles.iter().position(|style| *style == name) {
        mark.style = (NAMED + i) as i64;
        return true;
    }
    match (name, name.strip_prefix('c').and_then(|n| n.parse().ok())) {
        ("b", _) => mark.bold = true,
        ("i", _) => mark.italic = true,
        ("u", _) => mark.under = true,
        ("sc", _) => mark.caps = true,
        (_, Some(style @ 1..)) => mark.style = style,
        _ => return false,
    }
    true
}

/// A text without its marks, and how each letter is written: `[b]bold[/b]`, `[i]`, `[u]` underlined, `[sc]` small capitals, `[c1]` to
/// `[c9]` a style, `[k=0.1]` room after the letter before it, and `[/]` ends the last one. Other brackets stay as they are. `styles`
/// are marks too, and count on from [`NAMED`].
pub(crate) fn read(text: &str, styles: &[&str]) -> (Vec<char>, Vec<Mark>) {
    let (mut letters, mut marks) = (vec![], vec![]);
    let mut on: Vec<&str> = vec![];
    let mut now = Mark::default();
    let mut rest = text;
    while let Some(letter) = rest.chars().next() {
        let found = if letter == '[' { tag(rest) } else { None };
        let used = found.is_some_and(|tag| {
            let long = tag.long;
            let known = match tag {
                Tag {
                    ends: false,
                    name: "k",
                    number: Some(more),
                    ..
                } => {
                    if let Some(last) = marks.last_mut() {
                        let last: &mut Mark = last;
                        last.apart += more;
                    }
                    true
                }
                Tag { number: Some(_), .. } => false,
                Tag { ends: false, name, .. } => {
                    let known = put(&mut Mark::default(), name, styles);
                    if known {
                        on.push(name);
                    }
                    known
                }
                Tag { name, .. } => {
                    let last = on.iter().rposition(|one| *one == name || name.is_empty());
                    last.map(|i| on.remove(i)).is_some()
                }
            };
            if known {
                now = Mark::default();
                on.iter().for_each(|name| {
                    put(&mut now, name, styles);
                });
                rest = &rest[long..];
            }
            known
        });
        if !used {
            letters.push(letter);
            marks.push(now);
            rest = &rest[letter.len_utf8()..];
        }
    }
    (letters, marks)
}

/// The text with its marks again.
pub(crate) fn write(letters: &[char], marks: &[Mark]) -> String {
    let mut text = String::new();
    let mut on: Vec<String> = vec![];
    for (letter, mark) in letters.iter().zip(marks) {
        let words = [
            ("b", mark.bold),
            ("i", mark.italic),
            ("u", mark.under),
            ("sc", mark.caps),
        ];
        let mut want: Vec<String> = words
            .iter()
            .filter(|(_, on)| *on)
            .map(|(name, _)| (*name).into())
            .collect();
        if mark.style > 0 {
            want.push(format!("c{}", mark.style));
        }
        on.iter()
            .filter(|name| !want.contains(name))
            .for_each(|name| text += &format!("[/{name}]"));
        want.iter()
            .filter(|name| !on.contains(name))
            .for_each(|name| text += &format!("[{name}]"));
        on = want;
        text.push(*letter);
        if mark.apart != 0.0 {
            text += &format!("[k={:.6}]", mark.apart);
        }
    }
    on.iter().for_each(|name| text += &format!("[/{name}]"));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is no mark stays, marks can cross, and what doesn't fit a box goes on with its marks.
    #[test]
    fn marks_come_out_as_they_went_in() {
        let (letters, marks) = read("[Skill] a[b]b[i]c[/b]d[/][k=0.1]e[]é[c3]f[/x][=1][k]", &[]);
        assert_eq!(String::from_iter(&letters), "[Skill] abcde[]éf[/x][=1][k]");
        assert!(marks[9].bold && marks[10].bold && marks[10].italic && !marks[11].bold && marks[11].italic);
        assert_eq!((marks[11].apart, marks[12], marks[16].style), (0.1, Mark::default(), 3));
        assert_eq!(read(&write(&letters, &marks), &[]), (letters, marks));
    }
}
