// SPDX-License-Identifier: GPL-3.0-or-later
//! The finished tiles in a scene file, so that opening it plays nothing again and the shape is the same on every PC. The strokes
//! say how they were made, and count when the shape below is another one.
//!
//! One text for each page of tiles: a save writes only the pages that changed, into the packs beside the scene.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Gauge, Shape, Tile, Tiles};
use orrastra_jobs::Job;
use orrastra_scene::{Map, Name, Value, base64, from_base64};
use orrastra_store::Sum;

use crate::clay::{Clay, I3, QUANTUM, Slot};
use crate::kept::Strokes;

/// Raised when what stands in a page changes. Those of another form are not read, and the strokes are played.
const FORM: i64 = 1;
/// Tiles along a side of a page.
const PAGE: i64 = 8;
/// Every so many corners along each side the shape below is written down too, to see whether it is still the same there.
const LOOKS: usize = 7 / 3 + 1;
/// It may lie this part of a cell elsewhere: another build can come to another last digit.
const SAME: f64 = 0.004;

type Page = (i32, I3);
type Placed = Vec<(Slot, Arc<Tile>)>;

fn looks() -> impl Iterator<Item = usize> {
    (0..Tiles::CORNERS).filter(|i| {
        crate::blocks::on(*i)
            .iter()
            .all(|x| x % LOOKS == 0 || *x == Tiles::CELLS)
    })
}

fn shape_sum(on: &Arc<Shape>) -> String {
    Sum::of(format!("{on:?}").as_bytes()).to_string()
}

pub(crate) fn write(on: &Arc<Shape>, gauge: &Gauge, strokes: &Strokes, clay: &Clay) -> Result<Value> {
    let mut pages: BTreeMap<Page, Vec<(Slot, &Arc<Tile>)>> = BTreeMap::new();
    for (slot, tile) in clay.tiles() {
        let page = slot.at.map(|x| x.div_euclid(PAGE));
        pages.entry((slot.fine, page)).or_default().push((slot, tile));
    }
    let mut all = Map::default();
    all.set("form", FORM.into());
    all.set("strokes", (strokes.many() as i64).into());
    all.set("of", strokes.sum(strokes.many()).as_str().into());
    all.set("shape", shape_sum(on).as_str().into());
    let mut probe = gauge.probe();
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
        let mut numbers: Vec<i32> = vec![];
        for (slot, tile) in &tiles {
            let whole = |v: f64| (v / quantum).round() as i32;
            let first = numbers.len();
            numbers.extend(tile.corners().iter().map(|v| whole(f64::from(*v))));
            numbers.extend(tile.weights().into_iter().flatten().map(|w| i32::from(*w)));
            numbers.extend(looks().map(|i| whole(probe.value(slot.corner(i)))));
            for i in (first + 1..numbers.len()).rev() {
                numbers[i] = numbers[i].wrapping_sub(numbers[i - 1]);
            }
        }
        let folded: Vec<u32> = numbers.into_iter().map(|x| ((x << 1) ^ (x >> 31)) as u32).collect();
        for byte in 0..4 {
            bytes.extend(folded.iter().map(|x| (x >> (8 * byte)) as u8));
        }
        let packed = zstd::encode_all(Cursor::new(bytes), 3)?;
        let name = format!("{fine} {} {} {} {}", page[0], page[1], page[2], tiles.len());
        texts.set(&name, base64(&packed).as_str().into());
    }
    probe.check()?;
    all.set("pages", Value::Map(texts));
    Ok(Value::Map(all))
}

/// The tiles in a file, and how many of the strokes they are of. None when they are not of the first of these strokes, or the
/// shape below is another where they lie.
pub(crate) fn read(
    job: &Arc<Job>,
    value: &Value,
    on: &Arc<Shape>,
    gauge: &Arc<Gauge>,
    strokes: &Strokes,
) -> Result<Option<(Clay, usize)>> {
    let Some(all) = value.map() else { return Ok(None) };
    let number = |id: &str| all.get(id).and_then(Value::number).unwrap_or(-1.0) as i64;
    let many = number("strokes") as usize;
    let of = all.text("of").map_or("", |t| &**t);
    if number("form") != FORM || many > strokes.many() || strokes.sum(many) != of {
        return Ok(None);
    }
    let known = all.text("shape").is_some_and(|sum| **sum == *shape_sum(on));
    let texts = all.map("pages").into_iter().flat_map(Map::iter);
    let texts: Arc<[(Name, Value)]> = texts.map(|(name, text)| (name.clone(), text.clone())).collect();
    let gauge = gauge.clone();
    let pages = job.share(texts.len(), move |i| {
        let (name, text) = &texts[i];
        // what is damaged or was left behind is made again from the strokes
        let page = text.text().map(|text| page(name, text, (!known).then_some(&*gauge)));
        Ok(page.and_then(Result::ok).flatten())
    })?;
    let mut clay = Clay::default();
    for page in pages {
        let Some(tiles) = page else { return Ok(None) };
        tiles.into_iter().for_each(|(slot, tile)| clay.put(slot, Some(tile)));
    }
    Ok(Some((clay, many)))
}

/// None when the shape below, if it has to be asked, is another there.
fn page(name: &str, text: &str, below: Option<&Gauge>) -> Result<Option<Placed>> {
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
    let bytes = zstd::decode_all(Cursor::new(packed))?;
    ensure!(bytes.len() >= 4 * many, "it is cut off");
    let (heads, rest) = bytes.split_at(4 * many);
    let looks: Vec<usize> = looks().collect();
    let long = |head: &[u8]| Tiles::CORNERS * (1 + usize::from(head[3] != 0)) + looks.len();
    let all: usize = heads.chunks(4).map(long).sum();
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
        let mut next = |many: usize| -> Vec<i32> {
            let all = numbers.by_ref().take(many).map(|x| {
                before = before.wrapping_add(x);
                before
            });
            all.collect()
        };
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
    if let Some(probe) = probe {
        probe.check()?;
    }
    Ok(Some(tiles))
}
