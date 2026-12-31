// SPDX-License-Identifier: GPL-3.0-or-later
//! Pairs of pictures for a person to judge without knowing which is which. Every pair is shown both ways around, and
//! some show the same picture twice. Who makes them doesn't learn the order either: it hangs on a number drawn by
//! chance, which lies in the key and is only read once every pair has its answer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::flip::Map;
use super::picture::is_picture;
use super::{Picture, flip, frame_pairs, write_moving};

/// How many times a crop is enlarged.
const ENLARGED: usize = 3;
/// The side of a crop, in pixels of the picture.
const CROP: usize = 256;
/// Between two pictures and around them, in pixels of the sheet.
const GAP: usize = 24;
/// The strip above them, with the number of the pair.
const HEAD: usize = 60;
/// Neither dark nor bright, and without a color, so it doesn't change how the pictures look.
const GRAY: [u8; 3] = [118; 3];

/// What to show.
pub struct Wanted {
    /// Two pictures, or two folders that hold pictures or clips by the same names. A clip is a folder of frames in there.
    pub one: PathBuf,
    pub other: PathBuf,
    /// Corners of the crops. Empty: where the two differ most, `crops` for each picture.
    pub at: Vec<[usize; 2]>,
    pub crops: usize,
    /// At least this many pairs with a difference. 15 right of 20 is past chance.
    pub pairs: usize,
    /// Frames each second, for clips.
    pub per_second: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    One,
    Other,
}

/// One numbered pair: which of the things shown, and what is left and right.
struct Pair {
    shown: usize,
    sides: [Side; 2],
}

/// Whatever is shown, in its order: a picture or clip in both versions, and the corner of the crop.
struct Shown {
    name: String,
    /// Of each frame, what ONE and OTHER have.
    frames: Vec<[PathBuf; 2]>,
    at: [usize; 2],
}

/// Numbers that follow from a first one, the same on every PC (SplitMix64).
struct Chance(u64);

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((u128::from(z ^ (z >> 31)) * end as u128) >> 64) as usize
    }
}

/// Everything both ways around until there are enough, and one pair of twice the same for every five others.
fn deal(shown: usize, pairs: usize, seed: u64) -> Vec<Pair> {
    let mut chance = Chance(seed);
    let rounds = pairs.div_ceil(shown * 2).max(1);
    let mut all = Vec::new();
    for shown in (0..rounds).flat_map(|_| 0..shown) {
        all.push(Pair {
            shown,
            sides: [Side::One, Side::Other],
        });
        all.push(Pair {
            shown,
            sides: [Side::Other, Side::One],
        });
    }
    for _ in 0..all.len().div_ceil(5) {
        let side = [Side::One, Side::Other][chance.below(2)];
        all.push(Pair {
            shown: chance.below(shown),
            sides: [side; 2],
        });
    }
    for last in (1..all.len()).rev() {
        all.swap(last, chance.below(last + 1));
    }
    all
}

/// Writes the numbered pairs into a new folder, and the key beside it. Gives the key and how many pairs there are.
pub fn make(wanted: &Wanted, folder: &Path) -> Result<(PathBuf, usize)> {
    let key = folder.with_extension("key");
    ensure!(
        !folder.exists() && !key.exists(),
        "{} is there already: pairs that were shown stay as they are",
        folder.display()
    );
    let shown = find(wanted)?;
    let seed = RandomState::new().build_hasher().finish();
    let pairs = deal(shown.len(), wanted.pairs, seed);
    fs::create_dir_all(folder)?;
    for (at, pair) in pairs.iter().enumerate() {
        let thing = &shown[pair.shown];
        let frame = |files: &[PathBuf; 2]| sheet(at + 1, pair.sides.map(|s| &files[s as usize]), thing.at);
        let sheets: Vec<_> = thing.frames.iter().map(frame).collect::<Result<_>>()?;
        let size = sheets[0].0;
        ensure!(
            sheets.iter().all(|s| s.0 == size),
            "the frames of {} have different sizes",
            thing.name
        );
        let sheets: Vec<_> = sheets.into_iter().map(|s| s.1).collect();
        write_moving(
            &folder.join(format!("pair-{:02}.png", at + 1)),
            size,
            &sheets,
            wanted.per_second,
        )?;
    }
    let names: Vec<String> = shown
        .iter()
        .map(|s| format!("{} at {}, {}", s.name, s.at[0], s.at[1]))
        .collect();
    let text = json!({
        "read this": "Not before every pair has its answer. Then: orrastra-judge open",
        "one": wanted.one.display().to_string(), "other": wanted.other.display().to_string(),
        "shown": names, "pairs": wanted.pairs, "seed": seed,
    });
    fs::write(&key, serde_json::to_string_pretty(&text)?)?;
    Ok((key, pairs.len()))
}

fn find(wanted: &Wanted) -> Result<Vec<Shown>> {
    let (one, other) = (&wanted.one, &wanted.other);
    ensure!(one.is_dir() == other.is_dir(), "one is a folder and the other a file");
    let mut names: Vec<(String, [PathBuf; 2])> = Vec::new();
    if one.is_dir() {
        let (in_one, in_other) = (things_in(one)?, things_in(other)?);
        let alone: Vec<&str> = in_one.symmetric_difference(&in_other).map(String::as_str).collect();
        ensure!(alone.is_empty(), "only one of the two folders has {}", alone.join(", "));
        names.extend(
            in_one
                .into_iter()
                .map(|name| (name.clone(), [one.join(&name), other.join(&name)])),
        );
    } else {
        names.push((
            one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            [one.clone(), other.clone()],
        ));
    }
    let mut shown = Vec::new();
    for (name, [one, other]) in names {
        let frames: Vec<[PathBuf; 2]> = frame_pairs(&one, &other)?
            .into_iter()
            .map(|(one, other)| [one, other])
            .collect();
        for at in places(wanted, &frames).with_context(|| name.clone())? {
            shown.push(Shown {
                name: name.clone(),
                frames: frames.clone(),
                at,
            });
        }
    }
    ensure!(!shown.is_empty(), "{} holds no pictures", one.display());
    Ok(shown)
}

/// The names of the pictures and clips in a folder.
fn things_in(folder: &Path) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for entry in folder.read_dir()? {
        let entry = entry?;
        if is_picture(&entry.path()) || entry.path().is_dir() {
            names.insert(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

/// The corners of the crops: as asked, or where the pictures differ most, over all frames of a clip. In each of them something
/// differs: otherwise the answers would say of two versions what is only true of the same picture twice.
fn places(wanted: &Wanted, frames: &[[PathBuf; 2]]) -> Result<Vec<[usize; 2]>> {
    let mut sum: Option<Map> = None;
    let mut differs: Vec<bool> = Vec::new();
    for [one, other] in frames {
        let (one, other) = (Picture::read(one)?, Picture::read(other)?);
        let map = flip(&one, &other)?;
        let now = one
            .shown()
            .into_iter()
            .zip(other.shown())
            .map(|(one, other)| one != other);
        match &mut sum {
            None => (sum, differs) = (Some(map), now.collect()),
            Some(sum) => {
                ensure!(sum.size == map.size, "the frames have different sizes");
                sum.values.iter_mut().zip(&map.values).for_each(|(sum, v)| *sum += v);
                differs.iter_mut().zip(now).for_each(|(differs, now)| *differs |= now);
            }
        }
    }
    let map = sum.context("there are no frames")?;
    ensure!(differs.contains(&true), "the two are the same");
    let [width, height] = map.size;
    // by the pixels that are shown, not by the map, which reaches a little beyond them
    let differs_in = |at: [usize; 2]| {
        let mut rows = at[1]..(at[1] + CROP).min(height);
        rows.any(|y| differs[y * width + at[0]..y * width + (at[0] + CROP).min(width)].contains(&true))
    };
    if !wanted.at.is_empty() {
        let whole = |asked: &[usize; 2]| {
            let [x, y] = *asked;
            ensure!(
                x < width && y < height,
                "a crop starts outside the picture, which is {width} x {height}"
            );
            // moved in from the edge, so that every crop is whole
            let at = [x.min(width.saturating_sub(CROP)), y.min(height.saturating_sub(CROP))];
            ensure!(differs_in(at), "in the crop at {x}, {y} the two are the same");
            Ok(at)
        };
        return wanted.at.iter().map(whole).collect();
    }
    let (mut taken, mut found) = (Vec::new(), Vec::new());
    while found.len() < wanted.crops.max(1) {
        let Some((_, at)) = map.worst([CROP; 2], 16, &taken).filter(|w| w.0 > 0.0) else {
            break;
        };
        taken.push(at);
        if differs_in(at) {
            found.push(at);
        }
    }
    Ok(found)
}

type Sheet = ([usize; 2], Vec<[u8; 3]>);

/// Two crops side by side, enlarged without smoothing, under the number of their pair.
fn sheet(number: usize, files: [&PathBuf; 2], at: [usize; 2]) -> Result<Sheet> {
    let pictures = [Picture::read(files[0])?, Picture::read(files[1])?];
    pictures[0].ensure_same_size(&pictures[1])?;
    let size = pictures[0].size();
    let crop = [0, 1].map(|i| CROP.min(size[i] - at[i]));
    let large = crop.map(|c| c * ENLARGED);
    let whole = [large[0] * 2 + GAP * 3, large[1] + HEAD + GAP];
    let mut out = vec![GRAY; whole[0] * whole[1]];
    for (side, picture) in pictures.iter().enumerate() {
        let from = picture.shown();
        let left = GAP + side * (large[0] + GAP);
        for y in 0..large[1] {
            for x in 0..large[0] {
                out[(HEAD + y) * whole[0] + left + x] = from[(at[1] + y / ENLARGED) * size[0] + at[0] + x / ENLARGED];
            }
        }
    }
    // digits of 3 x 5 dots, each row three bits
    const DIGITS: [u16; 10] = [
        0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
    ];
    const DOT: usize = 7;
    for (place, digit) in number.to_string().bytes().enumerate() {
        for (y, x) in (0..5 * DOT).flat_map(|y| (0..3 * DOT).map(move |x| (y, x))) {
            if DIGITS[usize::from(digit - b'0')] >> (14 - (y / DOT * 3 + x / DOT)) & 1 == 1 {
                out[(12 + y) * whole[0] + GAP + place * 4 * DOT + x] = [255; 3];
            }
        }
    }
    Ok((whole, out))
}

/// What a person said about a pair: the left one, the right one, or that they look the same.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Left,
    Right,
    Same,
}

/// "1 left, 2 right, 3 same", or shorter: "1L 2R 3=".
fn answers(text: &str) -> Result<BTreeMap<usize, Answer>> {
    let mut all = BTreeMap::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let number: usize = rest[..digits]
            .parse()
            .with_context(|| format!("no number at {rest:?}"))?;
        rest = rest[digits..].trim_start_matches([' ', ':', '.', ')']);
        let word = rest
            .find(|c: char| !c.is_alphabetic() && c != '=')
            .unwrap_or(rest.len());
        let answer = match rest[..word].to_lowercase().as_str() {
            "l" | "left" => Answer::Left,
            "r" | "right" => Answer::Right,
            "s" | "same" | "=" => Answer::Same,
            other => bail!("pair {number}: {other:?} is not left, right or same"),
        };
        ensure!(all.insert(number, answer).is_none(), "pair {number} has two answers");
        rest = rest[word..].trim_start_matches([' ', ',', ';', '\n', '\r', '\t']);
    }
    Ok(all)
}

/// Writes the answers down beside the key, then says what they mean. Says nothing before every pair has one.
pub fn open(key: &Path, text: &str) -> Result<String> {
    let all: Value =
        serde_json::from_str(&fs::read_to_string(key).with_context(|| format!("can't read {}", key.display()))?)?;
    let part = |name: &str| all.get(name).with_context(|| format!("the key has no {name:?}"));
    let shown = part("shown")?.as_array().context("the key is damaged")?;
    let pairs = usize::try_from(part("pairs")?.as_u64().context("the key is damaged")?)?;
    let seed = part("seed")?.as_u64().context("the key is damaged")?;
    ensure!(!shown.is_empty(), "the key is damaged");
    let pairs = deal(shown.len(), pairs, seed);
    let given = answers(text)?;
    let missing: Vec<String> = (1..=pairs.len())
        .filter(|n| !given.contains_key(n))
        .map(|n| n.to_string())
        .collect();
    ensure!(
        missing.is_empty(),
        "these pairs have no answer yet: {}",
        missing.join(", ")
    );
    ensure!(given.len() == pairs.len(), "there are only {} pairs", pairs.len());
    let kept = key.with_extension("answers");
    ensure!(
        !kept.exists(),
        "it was opened before, with the answers in {}",
        kept.display()
    );
    fs::write(&kept, text)?;

    let picked = |pair: &Pair, answer: Answer| match answer {
        Answer::Left => Some(pair.sides[0]),
        Answer::Right => Some(pair.sides[1]),
        Answer::Same => None,
    };
    let (mut each, mut twice, mut seen_same) = (BTreeMap::<usize, [usize; 3]>::new(), 0, 0);
    for (pair, answer) in pairs.iter().zip(given.values()) {
        if pair.sides[0] == pair.sides[1] {
            twice += 1;
            seen_same += usize::from(*answer == Answer::Same);
        } else {
            each.entry(pair.shown).or_default()[picked(pair, *answer).map_or(2, |s| s as usize)] += 1;
        }
    }
    let sum = each
        .values()
        .fold([0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
    let count: usize = sum.iter().sum();
    let name = |side: &str| part(side).map(|v| v.as_str().unwrap_or_default().to_owned());
    let (one, other) = (name("one")?, name("other")?);
    let most = sum[0].max(sum[1]);
    let mut lines = vec![
        format!(
            "Picked {one}: {} of {count}. Picked {other}: {}. The same: {}.",
            sum[0], sum[1], sum[2]
        ),
        if count < 6 {
            "Too few pairs to say anything: even all right could be chance.".into()
        } else if is_past_chance(most, count) {
            format!(
                "Past chance: the person can tell them apart, and picks {}.",
                if sum[0] > sum[1] { &one } else { &other }
            )
        } else {
            "Not past chance: these answers don't show that the person can tell them apart.".into()
        },
        format!("Of the {twice} that were the same picture twice, {seen_same} were called the same."),
    ];
    for (thing, [a, b, same]) in each {
        lines.push(format!(
            "  {}: {a} to {b}, the same {same}",
            shown[thing].as_str().unwrap_or_default()
        ));
    }
    Ok(lines.join("\n"))
}

/// Whether tossing a coin gives one side this often, or more, in fewer than 5 of 100 tries, whichever side it is. "The same" counts
/// as not picked, so 15 of 20 is past chance and 14 is not.
fn is_past_chance(most: usize, count: usize) -> bool {
    let mut ways = 0.5f64.powi(i32::try_from(count).unwrap_or(i32::MAX)); // of exactly `k` of `count`
    let mut at_least = 0.0;
    for k in 0..=count {
        if k >= most {
            at_least += ways;
        }
        ways *= (count - k) as f64 / (k + 1) as f64;
    }
    2.0 * at_least < 0.05
}
