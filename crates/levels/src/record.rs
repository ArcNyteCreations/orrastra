// SPDX-License-Identifier: GPL-3.0-or-later
//! Levels in a few bytes, to be kept: their patches, with sums in place of the blocks. Each that is used more than once is there
//! once.
//!
//! Whoever changes what is written here, or how levels are made, raises [`FORM`].

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_geometry::Geometry;
use orrastra_store::{Block, Store, Sum};

use crate::{Levels, Patch};

const FORM: u64 = 6;

/// What the levels of a geometry are found by.
pub(crate) fn key(geometry: &Geometry, deep: usize) -> [u8; 32] {
    let mut all = b"levels".to_vec();
    all.extend([FORM, deep as u64].map(u64::to_le_bytes).as_flattened());
    geometry.write(&mut all);
    *blake3::hash(&all).as_bytes()
}

/// All levels in it, each after those it needs.
fn all(levels: &Levels) -> Vec<&Levels> {
    fn add<'a>(one: &'a Levels, known: &mut HashMap<*const Levels, ()>, all: &mut Vec<&'a Levels>) {
        if known.insert(one, ()).is_none() {
            one.things.iter().for_each(|thing| add(thing, known, all));
            all.push(one);
        }
    }
    let mut found = vec![];
    add(levels, &mut HashMap::new(), &mut found);
    found
}

impl Levels {
    pub(crate) fn all_blocks(&self) -> Vec<Block> {
        all(self)
            .into_iter()
            .flat_map(|one| one.blocks.iter().cloned())
            .collect()
    }
}

pub(crate) fn write(levels: &Levels) -> Vec<u8> {
    let all = all(levels);
    let number: HashMap<*const Levels, u64> = all.iter().map(|one| *one as *const Levels).zip(0..).collect();
    let mut to = vec![];
    let mut put = |x: u64| to.extend_from_slice(&x.to_le_bytes());
    put(all.len() as u64);
    let mut rest: Vec<u8> = vec![];
    for one in all {
        let numbers = [
            one.patches.len(),
            one.things.len(),
            one.lost.len(),
            usize::from(one.partly),
        ];
        numbers.iter().for_each(|x| rest.extend((*x as u64).to_le_bytes()));
        for (patch, block) in one.patches.iter().zip(&one.blocks) {
            rest.extend_from_slice(bytemuck::bytes_of(patch));
            rest.extend((block.len() as u64).to_le_bytes());
            rest.extend(block.sum().0);
        }
        one.things
            .iter()
            .for_each(|thing| rest.extend(number[&Arc::as_ptr(thing)].to_le_bytes()));
        for (name, at) in &one.lost {
            rest.extend((name.len() as u64).to_le_bytes());
            rest.extend_from_slice(name.as_bytes());
            rest.extend(at.map(f64::to_le_bytes).as_flattened());
        }
    }
    to.extend(rest);
    to
}

/// None when a block is not there any more.
pub(crate) fn read(mut from: &[u8], store: &Store) -> Option<Arc<Levels>> {
    let from = &mut from;
    let number = |from: &mut &[u8]| {
        let bytes = from.split_off(..8)?;
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    };
    let mut all: Vec<Arc<Levels>> = vec![];
    for _ in 0..number(from)? {
        let [patches, things, lost, partly] = [number(from)?, number(from)?, number(from)?, number(from)?];
        let mut one = Levels {
            patches: vec![],
            blocks: vec![],
            things: vec![],
            lost: vec![],
            partly: partly == 1,
            far: Default::default(),
            moved: false,
        };
        for _ in 0..patches {
            let patch: Patch = bytemuck::pod_read_unaligned(from.split_off(..size_of::<Patch>())?);
            let long = number(from)?;
            let sum = Sum(from.split_off(..32)?.try_into().ok()?);
            one.patches.push(patch);
            one.blocks.push(store.find(sum, long)?);
        }
        for _ in 0..things {
            one.things.push(all.get(usize::try_from(number(from)?).ok()?)?.clone());
        }
        for _ in 0..lost {
            let long = usize::try_from(number(from)?).ok()?;
            let name = std::str::from_utf8(from.split_off(..long)?).ok()?.into();
            let at = [number(from)?, number(from)?, number(from)?].map(f64::from_bits);
            one.lost.push((name, at));
        }
        all.push(Arc::new(one));
    }
    all.pop()
}
