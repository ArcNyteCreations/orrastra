// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the letters of a text go: lines that break, and how they lie in their box, as in Blender.

use anyhow::{Result, ensure};

use super::font::Face;
use super::marks::Mark;

/// Letters in one text.
const MOST: usize = 100_000;

/// What a text is written with.
pub(crate) struct Writing {
    pub letters: Vec<char>,
    /// How each letter is written. Empty for a text without marks.
    pub marks: Vec<Mark>,
    /// The font, then those for bold, italic and both, where there are some.
    pub faces: [Option<Face>; 4],
    /// How big small capitals are beside big ones.
    pub small: f64,
}

/// What one letter is drawn as.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Drawn {
    pub letter: char,
    pub face: usize,
    pub size: f64,
    /// Made italic or bold from a font that isn't.
    pub lean: bool,
    pub fat: bool,
}

impl Writing {
    pub fn face(&self, i: usize) -> &Face {
        self.faces[i]
            .as_ref()
            .expect("a letter is only drawn with a font that is there")
    }

    pub fn drawn(&self, i: usize) -> Drawn {
        let letter = self.letters[i];
        let mark = self.marks.get(i).copied().unwrap_or_default();
        let mut big = letter.to_uppercase();
        let capital = big.next().filter(|c| mark.caps && *c != letter && big.next().is_none());
        let there = |face: usize| self.faces[face].is_some();
        let (face, lean, fat) = match (mark.bold, mark.italic) {
            (true, true) if there(3) => (3, false, false),
            (true, true) if there(2) => (2, false, true),
            (true, true) if there(1) => (1, true, false),
            (true, true) => (0, true, true),
            (true, false) if there(1) => (1, false, false),
            (true, false) => (0, false, true),
            (false, true) if there(2) => (2, false, false),
            (false, true) => (0, true, false),
            (false, false) => (0, false, false),
        };
        Drawn {
            letter: capital.unwrap_or(letter),
            face,
            size: if capital.is_some() { self.small } else { 1.0 },
            lean,
            fat,
        }
    }
}

pub(crate) struct Layout<'a> {
    pub size: f64,
    /// How far apart letters, words and lines are: 1 is what the font says.
    pub spacing: [f64; 3],
    pub across: &'a str,
    pub up: &'a str,
    /// The box, 0 for no end.
    pub room: [f64; 2],
    pub over: &'a str,
    pub kerning: bool,
}

/// Where each letter starts on its base line, for those that fit.
pub(crate) struct Page {
    pub at: Vec<[f64; 2]>,
    pub line: Vec<i64>,
    pub word: Vec<i64>,
    /// The room of each letter.
    pub wide: Vec<f64>,
    pub size: f64,
}

struct Line {
    from: usize,
    to: usize,
    /// Whether the text ends it itself.
    ends: bool,
}

fn broken(letters: &[char], wide: &[f64], room: f64) -> Vec<Line> {
    let (mut all, mut from, mut x, mut gap) = (vec![], 0, 0.0, None);
    let mut i = 0;
    while i < letters.len() {
        let letter = letters[i];
        if letter == '\n' {
            all.push(Line {
                from,
                to: i + 1,
                ends: true,
            });
            (from, x, gap) = (i + 1, 0.0, None);
        } else if room > 0.0 && !letter.is_whitespace() && x + wide[i] > room + 1e-6 && i > from {
            // behind the last space, or in a word that is too long by itself
            let to = gap.map_or(i, |gap: usize| gap + 1);
            all.push(Line { from, to, ends: false });
            (from, gap) = (to, None);
            x = wide[from..i].iter().sum();
            continue;
        } else {
            if letter.is_whitespace() {
                gap = Some(i);
            }
            x += wide[i];
        }
        i += 1;
    }
    all.push(Line {
        from,
        to: letters.len(),
        ends: true,
    });
    all
}

impl Line {
    /// Its end without spaces.
    fn last(&self, letters: &[char]) -> usize {
        let spaces = letters[self.from..self.to]
            .iter()
            .rev()
            .take_while(|c| c.is_whitespace());
        self.to - spaces.count()
    }
}

pub(crate) fn laid_out(text: &Writing, how: &Layout) -> Result<Page> {
    let letters = &text.letters;
    ensure!(
        letters.len() <= MOST,
        "The text has {} letters; {MOST} is the most",
        letters.len()
    );
    let drawn: Vec<Drawn> = (0..letters.len()).map(|i| text.drawn(i)).collect();
    let [apart, words, lines] = how.spacing;
    let mut wide: Vec<f64> = (0..letters.len())
        .map(|i| {
            let more = text.marks.get(i).map_or(0.0, |mark| mark.apart);
            let own = text.face(drawn[i].face).width(drawn[i].letter) * drawn[i].size + more;
            let own = own * if letters[i] == ' ' { words } else { 1.0 };
            own + if letters[i] == '\n' { 0.0 } else { 0.5 * (apart - 1.0) }
        })
        .collect();
    if how.kerning {
        let alike = |i: &usize| drawn[*i].face == drawn[*i + 1].face && drawn[*i].size == drawn[*i + 1].size;
        let pair = |i: usize| [drawn[i].letter, drawn[i + 1].letter];
        let all: Vec<usize> = (0..letters.len().max(1) - 1).filter(alike).collect();
        for (k, face) in text.faces.iter().enumerate() {
            let Some(face) = face else { continue };
            let here = || all.iter().copied().filter(|i| drawn[*i].face == k);
            let known = face.pairs(here().map(pair));
            here().for_each(|i| wide[i] += known[&pair(i)] * drawn[i].size);
        }
    }
    let [room, high] = how.room;
    let mut size = how.size;
    let long = |from: usize, to: usize| wide[from..to].iter().sum::<f64>();
    let fits = |size: f64| {
        let all = broken(letters, &wide, room / size);
        let widest = all
            .iter()
            .map(|line| long(line.from, line.last(letters)))
            .fold(0.0, f64::max);
        all.len() as f64 * size * lines <= high + 1e-6 && (room <= 0.0 || widest <= room / size + 1e-6)
    };
    if how.over == "shrink" && high > 0.0 && !fits(size) {
        let (mut low, mut top) = (0.0, size);
        for _ in 0..40 {
            let middle = 0.5 * (low + top);
            if fits(middle) { low = middle } else { top = middle }
        }
        size = f64::max(low, 1e-9);
    }
    let mut rows = broken(letters, &wide, room / size);
    if how.over == "cut" && high > 0.0 && lines > 0.0 {
        rows.truncate((high / (size * lines) + 1e-6).floor() as usize);
    }
    if letters.is_empty() {
        rows.clear();
    }
    let many = rows.last().map_or(0, |line| line.to);
    let face = text.face(0);
    let (top, down) = (face.up * size, face.down * size);
    let below = (rows.len().max(1) - 1) as f64 * lines * size;
    let up = match how.up {
        "top" => -top,
        "middle" => 0.5 * (below + down - top),
        "last line" => below,
        "bottom" => below + down,
        _ => 0.0,
    };
    let mut page = Page {
        at: vec![],
        line: vec![],
        word: vec![],
        wide: vec![],
        size,
    };
    for (k, row) in rows.iter().enumerate() {
        let last = row.last(letters);
        let free = room.max(0.0) - long(row.from, last) * size;
        let gaps = letters[row.from..last].iter().filter(|c| c.is_whitespace()).count();
        let mut x = match how.across {
            "middle" => 0.5 * free,
            "right" => free,
            _ => 0.0,
        };
        for i in row.from..row.to {
            if how.across == "justify" && room > 0.0 && !row.ends && i < last && letters[i].is_whitespace() {
                x += free / gaps as f64;
            }
            page.at.push([x, up - k as f64 * lines * size]);
            page.line.push(k as i64);
            x += wide[i] * size;
            if how.across == "spread" && room > 0.0 && last - row.from > 1 {
                x += free / (last - row.from - 1) as f64;
            }
        }
    }
    let mut word = 0;
    for i in 0..many {
        let begins = i > 0 && letters[i - 1].is_whitespace() && !letters[i].is_whitespace();
        word += i64::from(begins);
        page.word.push(word);
    }
    page.wide = wide[..many].iter().map(|w| w * size).collect();
    Ok(page)
}
