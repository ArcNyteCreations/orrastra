// SPDX-License-Identifier: GPL-3.0-or-later
//! The programs of a render, in the order they are made: what a first picture needs, then the rest.

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use orrastra_gpu::{Card, Code, Compute};

use crate::recipes;
use crate::screen::SCREEN;

const QUEUES: Code = orrastra_gpu::code!("queues");

/// How first rays are asked on this card, for pictures without formulas or for all.
fn by(card: &Card, own: bool, formulas: bool) -> Code {
    match (card.asks_rays() && !own, formulas) {
        (true, false) => orrastra_gpu::code!("by_rays"),
        (true, true) => orrastra_gpu::code!("by_rays_formulas"),
        (false, false) => orrastra_gpu::code!("by_own"),
        (false, true) => orrastra_gpu::code!("by_own_formulas"),
    }
}

fn slow(formulas: bool) -> Code {
    match formulas {
        true => orrastra_gpu::code!("slow_formulas"),
        false => orrastra_gpu::code!("slow"),
    }
}

/// Those that ask materials come twice: for pictures without formulas, and for all. The second is several times as long, so it is made only
/// once there is a picture that needs it.
struct Twice<T>([OnceLock<T>; 2]);

impl<T> Twice<T> {
    fn get(&self, formulas: bool, make: impl FnOnce() -> Result<T>) -> Result<&T> {
        let place = &self.0[usize::from(formulas)];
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
    glance: Twice<Compute>,
    /// For [`crate::ToScreen`].
    pub screen: Arc<Compute>,
}

pub(crate) struct Rest {
    pub plan: Compute,
    pub make: Compute,
    pub show: Compute,
    /// Without lamps but a sun, and with all.
    bounce: [Twice<Compute>; 2],
    /// What follows shadow rays, and slow rays.
    beside: Twice<[Compute; 2]>,
}

impl First {
    /// `own`: all rays take our own walk, as on a card without ray hardware.
    pub fn new(card: &Arc<Card>, own: bool) -> Result<First> {
        let [take, cut, share, settle] = recipes::PROGRAMS;
        let [glance, screen, take, cut, share, settle] = side_by_side(
            card,
            [
                (by(card, own, false), "glance"),
                (SCREEN, "screen"),
                take,
                cut,
                share,
                settle,
            ],
        )?;
        Ok(First {
            sorting: Arc::new([take, cut, share, settle]),
            glance: Twice([glance.into(), OnceLock::new()]),
            screen: Arc::new(screen),
        })
    }

    pub fn glance(&self, card: &Arc<Card>, own: bool, formulas: bool) -> Result<&Compute> {
        let make = || Compute::new(card, by(card, own, formulas), "glance");
        self.glance.get(formulas, make)
    }
}

impl Rest {
    pub fn new(card: &Arc<Card>, own: bool) -> Result<Rest> {
        let [bounce, shadows, slow, plan, make, show] = side_by_side(
            card,
            [
                (by(card, own, false), "bounce"),
                (by(card, own, false), "shadows"),
                (slow(false), "slow"),
                (QUEUES, "plan"),
                (QUEUES, "make"),
                (QUEUES, "show"),
            ],
        )?;
        Ok(Rest {
            plan,
            make,
            show,
            bounce: [Twice([bounce.into(), OnceLock::new()]), Twice(Default::default())],
            beside: Twice([[shadows, slow].into(), OnceLock::new()]),
        })
    }

    /// What brings paths to their next surface, what follows the shadow rays from there, and what goes on with slow rays. `lamps`: the
    /// picture has more of them than a lone sun. That program too is made only once a picture needs it.
    pub fn follow(&self, card: &Arc<Card>, own: bool, formulas: bool, lamps: bool) -> Result<[&Compute; 3]> {
        let by = by(card, own, formulas);
        let name = if lamps { "bounce_lamps" } else { "bounce" };
        let bounce = || self.bounce[usize::from(lamps)].get(formulas, || Compute::new(card, by, name));
        let beside = || {
            let all = [(by, "shadows"), (slow(formulas), "slow")];
            self.beside.get(formulas, || side_by_side(card, all))
        };
        // side by side when both are to be made, and at no cost for every work after that
        std::thread::scope(|s| {
            if self.bounce[usize::from(lamps)].0[usize::from(formulas)].get().is_none() {
                s.spawn(|| bounce().map(drop));
            }
            beside().map(drop)
        })?;
        let (bounce, [shadows, slow]) = (bounce()?, beside()?);
        Ok([bounce, shadows, slow])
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
