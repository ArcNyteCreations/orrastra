// SPDX-License-Identifier: GPL-3.0-or-later
//! The programs of a render, in the order they are made: what a first picture needs, then the rest.

use std::sync::Arc;

use anyhow::Result;
use orrastra_gpu::{Card, Code, Compute};

use crate::screen::SCREEN;

use crate::recipes;

const QUEUES: Code = orrastra_gpu::code!("queues");
const SLOW: Code = orrastra_gpu::code!("slow");

/// How first rays are asked on this card.
fn by(card: &Card, own: bool) -> Code {
    match card.asks_rays() && !own {
        true => orrastra_gpu::code!("by_rays"),
        false => orrastra_gpu::code!("by_own"),
    }
}

/// Enough for a picture of one step from the eye.
pub(crate) struct First {
    /// For the shapes, see [`crate::recipes::Recipes`].
    pub sorting: Arc<[Compute; 2]>,
    pub glance: Compute,
    /// For [`crate::ToScreen`].
    pub screen: Arc<Compute>,
}

pub(crate) struct Rest {
    pub plan: Compute,
    pub make: Compute,
    pub bounce: Compute,
    pub slow: Compute,
    pub show: Compute,
}

impl First {
    /// `own`: all rays take our own walk, as on a card without ray hardware.
    pub fn new(card: &Arc<Card>, own: bool) -> Result<First> {
        let [glance, take, cut, screen] = side_by_side(
            card,
            [
                (by(card, own), "glance"),
                (recipes::CODE, "take_blocks"),
                (recipes::CODE, "cut_up"),
                (SCREEN, "screen"),
            ],
        )?;
        Ok(First {
            sorting: Arc::new([take, cut]),
            glance,
            screen: Arc::new(screen),
        })
    }
}

impl Rest {
    pub fn new(card: &Arc<Card>, own: bool) -> Result<Rest> {
        let [bounce, slow, plan, make, show] = side_by_side(
            card,
            [
                (by(card, own), "bounce"),
                (SLOW, "slow"),
                (QUEUES, "plan"),
                (QUEUES, "make"),
                (QUEUES, "show"),
            ],
        )?;
        Ok(Rest {
            plan,
            make,
            bounce,
            slow,
            show,
        })
    }
}

pub(crate) fn side_by_side<const N: usize>(card: &Arc<Card>, what: [(Code, &str); N]) -> Result<[Compute; N]> {
    let made: Vec<_> = std::thread::scope(|s| {
        let all = what.map(|(code, name)| s.spawn(move || Compute::new(card, code, name)));
        all.into_iter()
            .map(|t| {
                t.join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("making a program broke")))
            })
            .collect::<Result<_>>()
    })?;
    Ok(made.try_into().unwrap_or_else(|_| unreachable!("one for each")))
}
