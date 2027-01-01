// SPDX-License-Identifier: GPL-3.0-or-later
//! The programs of a render, in the order they are made: what a first picture needs, then the rest.

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use orrastra_gpu::{Card, Code, Compute};

use crate::recipes;
use crate::screen::SCREEN;

const QUEUES: Code = orrastra_gpu::code!("queues");

/// What the materials of a picture ask of the programs. Code slows all rays on a real card, also when it never runs, so each has programs
/// without what it doesn't need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Asks {
    Numbers,
    Formulas,
    /// Formulas that send rays themselves. Only bounces do that.
    Probes,
}

/// How first rays are asked on this card.
fn by(card: &Card, own: bool, asks: Asks) -> Code {
    match (card.asks_rays() && !own, asks) {
        (true, Asks::Numbers) => orrastra_gpu::code!("by_rays"),
        (true, Asks::Formulas) => orrastra_gpu::code!("by_rays_formulas"),
        (true, Asks::Probes) => orrastra_gpu::code!("by_rays_probes"),
        (false, Asks::Numbers) => orrastra_gpu::code!("by_own"),
        (false, Asks::Formulas) => orrastra_gpu::code!("by_own_formulas"),
        (false, Asks::Probes) => orrastra_gpu::code!("by_own_probes"),
    }
}

fn slow(asks: Asks) -> Code {
    match asks {
        Asks::Numbers => orrastra_gpu::code!("slow"),
        _ => orrastra_gpu::code!("slow_formulas"),
    }
}

/// Those that ask materials come several times. The later ones are several times as long, so each is made only once there is a picture
/// that needs it.
struct Each<T>([OnceLock<T>; 3]);

impl<T> Each<T> {
    fn new(first: T) -> Each<T> {
        Each([first.into(), OnceLock::new(), OnceLock::new()])
    }

    fn get(&self, asks: Asks, make: impl FnOnce() -> Result<T>) -> Result<&T> {
        let place = &self.0[asks as usize];
        if let Some(made) = place.get() {
            return Ok(made);
        }
        let made = make()?;
        Ok(place.get_or_init(|| made))
    }
}

/// Enough for a picture of one step from the eye.
pub(crate) struct First {
    /// For the shapes, see [`crate::recipes::Recipes`].
    pub sorting: Arc<[Compute; 4]>,
    glance: Each<Compute>,
    /// For [`crate::ToScreen`].
    pub screen: Arc<Compute>,
}

pub(crate) struct Rest {
    pub plan: Compute,
    pub make: Compute,
    pub show: Compute,
    bounce: Each<Compute>,
    /// The shadow rays, and the slow ones.
    beside: Each<[Compute; 2]>,
}

impl First {
    /// `own`: all rays take our own walk, as on a card without ray hardware.
    pub fn new(card: &Arc<Card>, own: bool) -> Result<First> {
        let [take, cut, share, settle] = recipes::PROGRAMS;
        let [glance, screen, take, cut, share, settle] = side_by_side(
            card,
            [
                (by(card, own, Asks::Numbers), "glance"),
                (SCREEN, "screen"),
                take,
                cut,
                share,
                settle,
            ],
        )?;
        Ok(First {
            sorting: Arc::new([take, cut, share, settle]),
            glance: Each::new(glance),
            screen: Arc::new(screen),
        })
    }

    pub fn glance(&self, card: &Arc<Card>, own: bool, asks: Asks) -> Result<&Compute> {
        let asks = asks.min(Asks::Formulas);
        let make = || Compute::new(card, by(card, own, asks), "glance");
        self.glance.get(asks, make)
    }
}

impl Rest {
    pub fn new(card: &Arc<Card>, own: bool) -> Result<Rest> {
        let [bounce, shadows, slow, plan, make, show] = side_by_side(
            card,
            [
                (by(card, own, Asks::Numbers), "bounce"),
                (by(card, own, Asks::Numbers), "shadows"),
                (slow(Asks::Numbers), "slow"),
                (QUEUES, "plan"),
                (QUEUES, "make"),
                (QUEUES, "show"),
            ],
        )?;
        Ok(Rest {
            plan,
            make,
            show,
            bounce: Each::new(bounce),
            beside: Each::new([shadows, slow]),
        })
    }

    /// What brings paths to their next surface, what follows the shadow rays from there, and what goes on with slow rays.
    pub fn follow(&self, card: &Arc<Card>, own: bool, asks: Asks) -> Result<[&Compute; 3]> {
        let most = asks.min(Asks::Formulas);
        let bounce = || {
            self.bounce
                .get(asks, || Compute::new(card, by(card, own, asks), "bounce"))
        };
        let all = [(by(card, own, most), "shadows"), (slow(most), "slow")];
        let beside = || self.beside.get(most, || side_by_side(card, all));
        if self.bounce.0[asks as usize].get().is_none() {
            // both at once; what went wrong comes again below
            std::thread::scope(|s| {
                s.spawn(|| drop(bounce()));
                drop(beside());
            });
        }
        let [shadows, slow] = beside()?;
        Ok([bounce()?, shadows, slow])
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
