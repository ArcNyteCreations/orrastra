// SPDX-License-Identifier: GPL-3.0-or-later
//! The finished tiles in a scene file, so that opening it plays nothing again and the shape is the same on every PC. The strokes
//! say how they were made, and count when the shape below is another one.
//!
//! With them stand some distances of the shape below, also where a brush met nothing: so another build, which may write the same shape
//! down in other words, can see whether it is the same wherever a stroke goes. What is smaller than two cells can pass between them.
//!
//! One text for each page of tiles: a save writes only the pages that changed, into the packs beside the scene.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Gauge, Probe, Tile, Tiles};
use orrastra_jobs::Job;
use orrastra_scene::{Map, Name, Value, base64, from_base64};
use orrastra_store::Sum;

use crate::Below;
use crate::clay::{Clay, PAGE, Page, QUANTUM, Slot};
use crate::kept::Strokes;

/// The code that works out shapes, as a sum: what two builds with the same one write down is the same.
const BUILD: &str = env!("SHAPES_BUILD");

/// Raised when what stands in a page changes. Those of another form are not read, and the strokes are played.
const FORM: i64 = 1;
/// Every so many corners along each side the shape below is written down too, to see whether it is still the same there.
const LOOKS: usize = 7 / 3 + 1;
/// It may lie this part of a cell elsewhere: another build can come to another last digit.
const SAME: f64 = 0.004;

/// Tiles in a page.
const ALL: usize = PAGE.pow(3) as usize;
/// Farther from the middle of a tile than this, in cells, no surface goes through it.
const FAR: f64 = 7.0;

type Placed = Vec<(Slot, Arc<Tile>)>;

fn looks() -> impl Iterator<Item = usize> {
    (0..Tiles::CORNERS).filter(|i| {
        crate::blocks::on(*i)
            .iter()
            .all(|x| x % LOOKS == 0 || *x == Tiles::CELLS)
    })
}

/// Each tile of a page, there or not.
fn places(fine: i32, page: [i64; 3]) -> impl Iterator<Item = Slot> {
    let on = (0..PAGE.pow(3)).map(|i| [i / PAGE / PAGE, i / PAGE % PAGE, i % PAGE]);
    on.map(move |on| Slot {
        fine,
        at: std::array::from_fn(|k| page[k].wrapping_mul(PAGE).wrapping_add(on[k])),
    })
}

/// How far the shape below is from the middle of a tile, up to where it doesn't matter.
fn from_middle(probe: &mut Probe, slot: Slot) -> f64 {
    let far = FAR * slot.cell();
    probe.value(slot.middle()).clamp(-far, far)
}

fn shape_sum(below: &Below) -> String {
    Sum::of(format!("{:?}", below.shape).as_bytes()).to_string()
}

/// Of what strokes of Project go onto. None when that is nothing.
fn onto_sum(below: &Below) -> Option<String> {
    let onto = below.given()?;
    Some(Sum::of(format!("{onto:?}").as_bytes()).to_string())
}

pub(crate) fn write(below: &Below, strokes: &Strokes, clay: &Clay) -> Result<Value> {
    let mut pages: BTreeMap<Page, Vec<(Slot, &Arc<Tile>)>> =
        clay.reached().iter().map(|page| (*page, vec![])).collect();
    for (slot, tile) in clay.tiles() {
        let page = slot.at.map(|x| x.div_euclid(PAGE));
        pages.entry((slot.fine, page)).or_default().push((slot, tile));
    }
    let mut all = Map::default();
    all.set("form", FORM.into());
    all.set("strokes", (strokes.many() as i64).into());
    all.set("of", strokes.sum(strokes.many()).as_str().into());
    all.set("shape", shape_sum(below).as_str().into());
    if let Some(onto) = onto_sum(below).filter(|_| strokes.project()) {
        all.set("onto", onto.as_str().into());
    }
    all.set("build", BUILD.into());
    let mut probe = below.probe();
    let mut texts = Map::default();
    for ((fine, page), mut tiles) in pages {
        tiles.sort_unstable_by_key(|(slot, _)| *slot);
        let mut bytes: Vec<u8> = vec![];
        for (slot, tile) in &tiles {
            let at = slot.at.map(|x| x.rem_euclid(PAGE) as u8);
            bytes.extend(at);
            bytes.push(tile.weights().is_some().into());
        }
        let quantum = QUANTUM * crate::clay::cell(fine);
        // numbers beside each other are nearly the same, and so are their bytes when each stands with its like
        let (mut numbers, mut firsts): (Vec<i32>, Vec<usize>) = (vec![], vec![]);
        for (slot, tile) in &tiles {
            let whole = |v: f64| (v / quantum).round() as i32;
            numbers.extend(tile.corners().iter().map(|v| whole(f64::from(*v))));
            numbers.extend(tile.weights().into_iter().flatten().map(|w| i32::from(*w)));
            numbers.extend(looks().map(|i| whole(probe.value(slot.corner(i)))));
            firsts.push(numbers.len());
        }
        let there: HashSet<Slot> = tiles.iter().map(|(slot, _)| *slot).collect();
        numbers.extend(places(fine, page).map(|slot| {
            // those that are there have looks of their own
            if there.contains(&slot) {
                0
            } else {
                (from_middle(&mut probe, slot) / quantum).round() as i32
            }
        }));
        // each begins anew
        for i in (1..numbers.len()).rev().filter(|i| firsts.binary_search(i).is_err()) {
            numbers[i] = numbers[i].wrapping_sub(numbers[i - 1]);
        }
        let folded: Vec<u32> = numbers.into_iter().map(|x| ((x << 1) ^ (x >> 31)) as u32).collect();
        for byte in 0..4 {
            bytes.extend(folded.iter().map(|x| (x >> (8 * byte)) as u8));
        }
        let mut packed = zstd::Encoder::new(vec![], 3)?;
        packed.include_checksum(true)?;
        packed.write_all(&bytes)?;
        let packed = packed.finish()?;
        let name = format!("{fine} {} {} {} {}", page[0], page[1], page[2], tiles.len());
        texts.set(&name, base64(&packed).as_str().into());
    }
    probe.check()?;
    all.set("many", (texts.iter().count() as i64).into());
    all.set("pages", Value::Map(texts));
    Ok(Value::Map(all))
}

/// Whether tiles in a file are of these strokes, or of the first of them.
pub(crate) fn are_of(tiles: &Value, strokes: &Strokes) -> Option<usize> {
    let all = tiles.map()?;
    let number = |id: &str| all.get(id).and_then(Value::number).unwrap_or(-1.0) as i64;
    let many = usize::try_from(number("strokes")).ok()?;
    let fits = number("form") == FORM && many <= strokes.many() && *strokes.sum(many) == **all.text("of")?;
    fits.then_some(many)
}

/// The tiles in a file, and how many of the strokes they are of. None when they are not of the first of these strokes, or the
/// shape below is another where they lie.
pub(crate) fn read(
    job: &Arc<Job>,
    value: &Value,
    below: &Arc<Below>,
    strokes: &Strokes,
) -> Result<Option<(Clay, usize)>> {
    let (Some(all), Some(many)) = (value.map(), are_of(value, strokes)) else {
        return Ok(None);
    };
    let known = all.text("shape").is_some_and(|sum| **sum == *shape_sum(below));
    if !known && all.text("build").is_some_and(|build| **build == *BUILD) {
        return Ok(None);
    }
    // where all that they went onto is gone, what was done stays
    let other = |onto: String| all.text("onto").is_none_or(|was| **was != *onto);
    if strokes.project() && onto_sum(below).is_some_and(other) {
        return Ok(None);
    }
    let texts = all.map("pages").into_iter().flat_map(Map::iter);
    let texts: Arc<[(Name, Value)]> = texts.map(|(name, text)| (name.clone(), text.clone())).collect();
    if all.get("many").and_then(Value::number) != Some(texts.len() as f64) {
        return Ok(None);
    }
    let seen = below.clone();
    let pages = job.share(texts.len(), move |i| {
        let (name, text) = &texts[i];
        // what is damaged or was left behind is made again from the strokes
        let page = text.text().map(|text| page(name, text, (!known).then_some(&**seen)));
        Ok(page.and_then(Result::ok).flatten())
    })?;
    let (mut clay, mut reached) = (Clay::on(below), BTreeSet::new());
    for page in pages {
        let Some((page, tiles)) = page else { return Ok(None) };
        reached.insert(page);
        tiles.into_iter().for_each(|(slot, tile)| clay.put(slot, Some(tile)));
    }
    clay.reach(&reached);
    Ok(Some((clay, many)))
}

/// The next so many numbers, of which the file has the steps from one to the next.
fn summed(steps: &mut impl Iterator<Item = i32>, many: usize, before: &mut i32) -> Vec<i32> {
    let all = steps.take(many).map(|x| {
        *before = before.wrapping_add(x);
        *before
    });
    all.collect()
}

/// None when the shape below, if it has to be asked, is another there.
fn page(name: &str, text: &str, below: Option<&Gauge>) -> Result<Option<(Page, Placed)>> {
    let parts: Option<Vec<i64>> = name.split(' ').map(|x| x.parse().ok()).collect();
    let parts = parts.context("its name is none")?;
    let [fine, x, y, z, many] = parts[..] else {
        anyhow::bail!("its name is none")
    };
    ensure!(
        (-40..=60).contains(&fine) && (0..=PAGE.pow(3)).contains(&many),
        "its name is none"
    );
    let (fine, many) = (fine as i32, many as usize);
    let packed = from_base64(text).context("it is no text of bytes")?;
    let looks: Vec<usize> = looks().collect();
    // no more than it can be, whatever a damaged one unpacks to
    let most = many * (4 + 4 * (2 * Tiles::CORNERS + looks.len())) + 4 * ALL;
    let mut bytes = vec![];
    zstd::Decoder::new(Cursor::new(packed))?
        .take(most as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() >= 4 * many, "it is cut off");
    let (heads, rest) = bytes.split_at(4 * many);
    let long = |head: &[u8]| Tiles::CORNERS * (1 + usize::from(head[3] != 0)) + looks.len();
    let all: usize = heads.chunks(4).map(long).sum::<usize>() + ALL;
    ensure!(rest.len() == 4 * all, "it is cut off");
    let mut numbers = (0..all).map(|i| {
        let folded = (0..4).fold(0u32, |x, byte| x | u32::from(rest[byte * all + i]) << (8 * byte));
        (folded >> 1) as i32 ^ -((folded & 1) as i32)
    });
    let quantum = QUANTUM * crate::clay::cell(fine);
    let mut probe = below.map(Gauge::probe);
    let mut tiles = vec![];
    for head in heads.chunks(4) {
        ensure!(head[..3].iter().all(|x| i64::from(*x) < PAGE), "it has a tile outside");
        let at = std::array::from_fn(|k| [x, y, z][k].wrapping_mul(PAGE).wrapping_add(i64::from(head[k])));
        let slot = Slot { fine, at };
        let mut before = 0i32;
        let mut next = |many: usize| summed(&mut numbers, many, &mut before);
        let values = next(Tiles::CORNERS)
            .into_iter()
            .map(|v| (f64::from(v) * quantum) as f32)
            .collect();
        let weights = (head[3] != 0).then(|| next(Tiles::CORNERS).into_iter().map(|w| w as u16).collect());
        let was = next(looks.len());
        if let Some(probe) = &mut probe {
            let other = |(i, was): (&usize, &i32)| {
                let is = probe.value(slot.corner(*i));
                (is - f64::from(*was) * quantum).abs() > SAME * slot.cell()
            };
            if looks.iter().zip(&was).any(other) {
                return Ok(None);
            }
        }
        tiles.push((slot, Arc::new(Tile::new(values, weights))));
    }
    if let Some(mut probe) = probe {
        let there: HashSet<Slot> = tiles.iter().map(|(slot, _)| *slot).collect();
        let was = summed(&mut numbers, ALL, &mut 0);
        let mut other = |(slot, was): (Slot, i32)| {
            let is = from_middle(&mut probe, slot);
            !there.contains(&slot) && (is - f64::from(was) * quantum).abs() > SAME * slot.cell()
        };
        if places(fine, [x, y, z]).zip(was).any(&mut other) {
            return Ok(None);
        }
        probe.check()?;
    }
    Ok(Some(((fine, [x, y, z]), tiles)))
}
