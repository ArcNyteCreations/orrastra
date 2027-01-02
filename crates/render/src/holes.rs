// SPDX-License-Identifier: GPL-3.0-or-later
//! What is cut out of a surface by a formula, as leaflets are out of a frond, as a small map of the places that the formula reads: surely
//! open, surely closed, or to be asked. Rays go through what is open without a stop there, and the formula only runs at the edges. The map
//! never decides by itself what the formula would say otherwise: each cell holds for every place in it ([`Evaluator::between`]).

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_geometry::{ANYTHING, Evaluator, Line, Source, Span, What};

use crate::material::{Cut, column_of};

/// Cells on each side, in shaders/holes.slang too. They cover 0 to 1 of both numbers; what is beyond has to be asked.
const SIDE: u32 = 1024;
/// A cell is taken for so much of it larger on each side: places on the card are a little rough.
const MORE: f64 = 1.0 / 16.0;
/// Steps of formulas that one map may take. What was not looked at by then has to be asked.
const STEPS_MOST: usize = 1 << 22;

const OPEN: u32 = 1;
const CLOSED: u32 = 2;

/// Maps that were made, by the steps of their formulas. They stay for the next subject that has them too.
#[derive(Default)]
pub(crate) struct Holes(HashMap<Key, Option<Arc<[u32]>>>);

type Key = (Vec<Line>, Vec<Vec<Source>>, Vec<Option<[u32; 2]>>, bool);

impl Holes {
    /// What the card gets for each of these. `None`: nothing is sure anywhere, or there is no such formula.
    pub fn ready(&mut self, all: &[Option<Cut>]) -> Vec<Option<Arc<[u32]>>> {
        let mut old = std::mem::take(&mut self.0);
        let mut map = |cut: &Cut| {
            let evaluator = &cut.alpha;
            let reads = evaluator.lines().iter().map(|line| reads(evaluator, line)).collect();
            let key = (evaluator.lines().to_vec(), evaluator.outs().to_vec(), reads, cut.stops);
            let made = self.0.remove(&key).or_else(|| old.remove(&key));
            let made = made.unwrap_or_else(|| made_of(cut).map(Into::into));
            self.0.insert(key, made.clone());
            made
        };
        all.iter().map(|cut| map(cut.as_ref()?)).collect()
    }
}

/// Which number of which column a line reads.
fn reads(evaluator: &Evaluator, line: &Line) -> Option<[u32; 2]> {
    match line.what {
        What::Read { which, size, k } if size > 1 && k < 3 => Some([column_of(evaluator.attribute(which)?)?, k as u32]),
        _ => None,
    }
}

fn made_of(cut: &Cut) -> Option<Vec<u32>> {
    let evaluator = &cut.alpha;
    let mut axes: Vec<[u32; 2]> = evaluator
        .lines()
        .iter()
        .filter_map(|line| reads(evaluator, line))
        .collect();
    axes.sort_unstable();
    axes.dedup();
    let (column, across, up) = match axes[..] {
        [[a, k]] => (a, k, 3),
        [[a, k], [b, l]] if a == b => (a, k, l),
        _ => return None,
    };
    let mut work = vec![];
    let mut says = |at: [u32; 2], wide: u32| {
        let cell = 1.0 / f64::from(SIDE);
        let of = |k: usize| [f64::from(at[k]) - MORE, f64::from(at[k] + wide) + MORE].map(|x| x * cell);
        let read = |line: &Line| match reads(evaluator, line) {
            Some([_, k]) => of(usize::from(k != across)),
            None => ANYTHING,
        };
        let all: Vec<Span> = evaluator.between(read, &mut work);
        match all[0] {
            [_, most] if most <= 0.0 => Some(OPEN),
            [least, _] if least >= 1.0 && cut.stops => Some(CLOSED),
            [least, _] if least >= 1.0 => Some(0),
            _ => None,
        }
    };
    // from large cells to small ones: most of a map is far from any edge
    let mut map = vec![0u32; 1 + (SIDE * SIDE / 16) as usize];
    map[0] = column | across << 8 | up << 12;
    let mut left = STEPS_MOST / evaluator.lines().len().max(1);
    let mut cells = std::collections::VecDeque::from([([0, 0], SIDE)]);
    let mut any = false;
    while let Some((at, wide)) = cells.pop_front() {
        if left == 0 {
            break;
        }
        left -= 1;
        match says(at, wide) {
            Some(0) => {}
            Some(what) => {
                any = true;
                for y in at[1]..at[1] + wide {
                    for x in at[0]..at[0] + wide {
                        let cell = y * SIDE + x;
                        map[1 + cell as usize / 16] |= what << (2 * (cell % 16));
                    }
                }
            }
            None if wide == 1 => {}
            None => {
                let half = wide / 2;
                let all = [[0, 0], [half, 0], [0, half], [half, half]];
                cells.extend(all.map(|[x, y]| ([at[0] + x, at[1] + y], half)));
            }
        }
    }
    any.then_some(map)
}
