// SPDX-License-Identifier: GPL-3.0-or-later
//! The network of Open Image Denoise: which convolution follows on which, and their weights.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use half::f16;

/// Channels come in blocks of so many.
pub(crate) const BLOCK: usize = 16;

/// Its own file, as Intel gives it out: see `weights/README.md`.
const WEIGHTS: &[u8] = include_bytes!("../weights/rt_hdr_alb_nrm.tza");

/// What a convolution reads: what goes into the network, or what the one of this place in the list made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum From {
    Known,
    Made(usize),
}

pub(crate) struct Convolution {
    /// The second one lies behind the first. Both are as large, except that the first is half as large when the picture `grows`.
    pub from: [Option<From>; 2],
    pub grows: bool,
    /// What it makes is half as large as what it reads.
    pub shrinks: bool,
    /// Of channels: what comes from each, and what it makes.
    pub from_blocks: [usize; 2],
    pub blocks: usize,
    /// Where its numbers begin in [`Network::weights`] and [`Network::add`].
    pub weights: usize,
    pub add: usize,
    /// How much smaller than the picture each side is of what it makes, and of what it goes over.
    pub smaller: usize,
    pub over: usize,
}

pub(crate) struct Network {
    pub all: Vec<Convolution>,
    /// For each convolution, each block it makes, each it reads and each of 9 places: 16 x 16 numbers, what goes in first.
    pub weights: Vec<f16>,
    pub add: Vec<f32>,
}

/// Its name in the file, what it reads, whether it grows, whether it shrinks.
const PLAN: [(&str, &str, &str, bool, bool); 16] = [
    ("enc_conv0", "", "", false, false),
    ("enc_conv1", "enc_conv0", "", false, true),
    ("enc_conv2", "enc_conv1", "", false, true),
    ("enc_conv3", "enc_conv2", "", false, true),
    ("enc_conv4", "enc_conv3", "", false, true),
    ("enc_conv5a", "enc_conv4", "", false, false),
    ("enc_conv5b", "enc_conv5a", "", false, false),
    ("dec_conv4a", "enc_conv5b", "enc_conv3", true, false),
    ("dec_conv4b", "dec_conv4a", "", false, false),
    ("dec_conv3a", "dec_conv4b", "enc_conv2", true, false),
    ("dec_conv3b", "dec_conv3a", "", false, false),
    ("dec_conv2a", "dec_conv3b", "enc_conv1", true, false),
    ("dec_conv2b", "dec_conv2a", "", false, false),
    ("dec_conv1a", "dec_conv2b", "known", true, false),
    ("dec_conv1b", "dec_conv1a", "", false, false),
    ("dec_conv0", "dec_conv1b", "", false, false),
];

/// So many channels of what goes in are used.
const KNOWN: usize = 9;

impl Network {
    pub fn read() -> Result<Network> {
        let file = tensors(WEIGHTS).context("the weights are damaged")?;
        let mut all: Vec<Convolution> = vec![];
        let (mut weights, mut add) = (vec![], vec![]);
        let mut channels: Vec<usize> = vec![];
        for (name, one, other, grows, shrinks) in PLAN {
            let from = |name: &str| match name {
                "known" => From::Known,
                _ => From::Made(PLAN.iter().position(|p| p.0 == name).expect("it is in the plan")),
            };
            let one = if one.is_empty() { From::Known } else { from(one) };
            let from = [Some(one), (!other.is_empty()).then(|| from(other))];
            let of = from.map(|f| {
                f.map_or(0, |f| match f {
                    From::Known => KNOWN,
                    From::Made(i) => channels[i],
                })
            });
            let get = |what| file.get(&format!("{name}.{what}")).context("one is missing");
            let (w, b) = (get("weight")?, get("bias")?);
            let many = b.values.len();
            ensure!(w.sizes == [many, of[0] + of[1], 3, 3], "{name} has another size");
            let from_blocks = of.map(|o| o.div_ceil(BLOCK));
            let blocks = many.div_ceil(BLOCK);
            let smaller = match from[0] {
                Some(From::Made(i)) => all[i].smaller,
                _ => 1,
            };
            let over = if grows { smaller / 2 } else { smaller };
            all.push(Convolution {
                from,
                grows,
                shrinks,
                from_blocks,
                blocks,
                weights: weights.len(),
                add: add.len(),
                smaller: if shrinks { over * 2 } else { over },
                over,
            });
            channels.push(many);
            let wide = from_blocks[0] * BLOCK;
            for into in 0..blocks {
                for i in 0..(from_blocks[0] + from_blocks[1]) * BLOCK * 9 {
                    // blocks, then the 9 places, then the channels of a block
                    let (block, by, k) = (i / (9 * BLOCK), i / BLOCK % 9, i % BLOCK);
                    let channel = block * BLOCK + k;
                    let channel = match channel.checked_sub(wide) {
                        None => Some(channel).filter(|c| *c < of[0]),
                        Some(c) => Some(c).filter(|c| *c < of[1]).map(|c| of[0] + c),
                    };
                    weights.extend((into * BLOCK..(into + 1) * BLOCK).map(|made| match channel {
                        Some(c) if made < many => w.values[(made * (of[0] + of[1]) + c) * 9 + by],
                        _ => f16::ZERO,
                    }));
                }
            }
            add.extend((0..blocks * BLOCK).map(|i| b.values.get(i).map_or(0.0, |x| x.to_f32())));
        }
        Ok(Network { all, weights, add })
    }
}

struct Tensor {
    sizes: Vec<usize>,
    values: Vec<f16>,
}

/// Reads a file of weights, format 2: its head says where the table is, which has a name, sizes, kind and place for each tensor.
fn tensors(file: &[u8]) -> Option<HashMap<String, Tensor>> {
    let mut at = 0;
    let mut take = |many: usize| {
        let got = file.get(at..at + many)?;
        at += many;
        Some(got)
    };
    let number = |b: &[u8]| b.iter().rev().fold(0usize, |n, b| n << 8 | usize::from(*b));
    if take(4)? != [0xd7, 0x41, 2, 0] {
        return None;
    }
    let table = number(take(8)?);
    at = table;
    let mut take = |many: usize| {
        let got = file.get(at..at.checked_add(many)?)?;
        at += many;
        Some(got)
    };
    let many = number(take(4)?);
    let mut all = HashMap::new();
    for _ in 0..many {
        let long = number(take(2)?);
        let name = String::from_utf8(take(long)?.to_vec()).ok()?;
        let sides = number(take(1)?);
        let sizes: Vec<usize> = take(4 * sides)?.chunks(4).map(number).collect();
        take(sides)?; // what each side stands for, always the same
        if take(1)? != b"h" {
            return None;
        }
        let place = number(take(8)?);
        let bytes = file.get(place..place + 2 * sizes.iter().product::<usize>())?;
        let values = bytes.as_chunks().0.iter().map(|b| f16::from_le_bytes(*b)).collect();
        all.insert(name, Tensor { sizes, values });
    }
    Some(all)
}
