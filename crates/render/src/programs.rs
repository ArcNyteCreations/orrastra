// SPDX-License-Identifier: GPL-3.0-or-later
//! The programs of a render, in the order they are made: what a first picture needs, then the rest.

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use orrastra_gpu::{Card, Code, Compute};

use crate::recipes::{self, Sorting};
use crate::screen::SCREEN;

pub(crate) const QUEUES: Code = orrastra_gpu::code!("queues");

/// What a picture has that not all have. It takes much code, and code slows all rays on a real card, also when it never runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Has {
    pub asks: Asks,
    /// Some of its shapes are of many pieces, or have bevels (`PIECES` in recipe.slang).
    pub pieces: bool,
    /// Of those it has only bevels. Only plain views ask, which have programs for that (`BEVELS`).
    pub bevels: bool,
    /// Some of them are clear and have an inside, or light goes under their surface. Those programs have formulas and pieces too. Only bounces ask what a path is in.
    pub glass: bool,
    /// Light goes under the surface of some. Then those for glass are taken: nothing else asks for more code in a bounce.
    pub deep: bool,
    /// Light goes straight through some of those, so shadow rays ask it too.
    pub straight: bool,
    /// Hair, fur or tubes. Those programs have formulas and pieces too, and with glass or probes they are those for what moves.
    pub hair: bool,
    /// Something moves while the shutter is open. The programs for that have all the rest in them, but for probes.
    pub moves: bool,
    /// It has pages with a space of their own, for crowds and large geometries, which only plain views have (`TURNED` in shapes.slang).
    pub turned: bool,
    /// There is smoke or fog. The programs for that have everything in them, and only bounces ask about it.
    pub smoke: bool,
}

/// Of its materials, whichever asks most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Asks {
    #[default]
    Numbers,
    Formulas,
    /// Formulas that send rays themselves (probes.slang). Only bounces do that.
    Probes,
}

/// The programs for what few pictures have. Each more of them takes minutes to build, so what is rarely there together is in one.
#[derive(Clone, Copy)]
enum More {
    Glass,
    /// That, where materials send rays, as many worn and dirty ones do. Made in a third of the time of the one that has it all.
    GlassAndProbes,
    Hair,
    All,
    AndProbes,
    /// That one, with smoke.
    Smoke,
}

impl Has {
    fn more(self) -> Option<More> {
        Some(match self {
            _ if self.smoke => More::Smoke,
            _ if !self.moves && !self.glass && !self.hair => return None,
            _ if self.asks == Asks::Probes && (self.moves || self.hair || self.pieces) => More::AndProbes,
            _ if self.asks == Asks::Probes => More::GlassAndProbes,
            _ if self.moves || self.glass && (self.pieces || self.hair) => More::All,
            _ if self.glass => More::Glass,
            _ => More::Hair,
        })
    }

    /// As much as what follows no path any farther needs.
    fn plainer(self) -> Has {
        Has {
            asks: self.asks.min(Asks::Formulas),
            glass: self.straight,
            smoke: false,
            ..self
        }
    }

    /// Which of the two programs follows light under a surface: the second is for shapes of many pieces and what moves.
    fn deep_in(self) -> usize {
        usize::from(self.pieces || self.moves)
    }

    /// What sends light out of chosen lamps: there is a program for plain glass and one for all else.
    fn thrown(self) -> Has {
        match self.pieces || self.hair || self.moves {
            true => Has {
                asks: Asks::Probes,
                ..self
            },
            false => self,
        }
    }

    /// What makes the bounces. `lamps`: there are more than a lone sun. Programs with glass in them have only the one for all lamps.
    fn bounce(self, lamps: bool) -> &'static str {
        match self.more() {
            None | Some(More::Hair) if !lamps => "bounce",
            _ => "bounce_lamps",
        }
    }
}

/// How first rays are asked on this card, for pictures that have at most this.
fn by(card: &Card, own: bool, has: Has) -> Code {
    asked_by(card.asks_rays() && !own, has)
}

/// `rays`: by the card's ray hardware.
fn asked_by(rays: bool, has: Has) -> Code {
    if let Some(more) = has.more() {
        return match (rays, more) {
            (true, More::Glass) => orrastra_gpu::code!("by_rays_formulas_glass"),
            (true, More::GlassAndProbes) => orrastra_gpu::code!("by_rays_formulas_glass_probes"),
            (true, More::Hair) => orrastra_gpu::code!("by_rays_formulas_hair_pieces"),
            (true, More::All) => orrastra_gpu::code!("by_rays_formulas_glass_hair_moves_pieces"),
            (true, More::AndProbes) => orrastra_gpu::code!("by_rays_formulas_glass_hair_moves_pieces_probes"),
            (true, More::Smoke) => orrastra_gpu::code!("by_rays_formulas_glass_hair_moves_pieces_probes_smokes"),
            (false, More::Glass) => orrastra_gpu::code!("by_own_formulas_glass"),
            (false, More::GlassAndProbes) => orrastra_gpu::code!("by_own_formulas_glass_probes"),
            (false, More::Hair) => orrastra_gpu::code!("by_own_formulas_hair_pieces"),
            (false, More::All) => orrastra_gpu::code!("by_own_formulas_glass_hair_moves_pieces"),
            (false, More::AndProbes) => orrastra_gpu::code!("by_own_formulas_glass_hair_moves_pieces_probes"),
            (false, More::Smoke) => orrastra_gpu::code!("by_own_formulas_glass_hair_moves_pieces_probes_smokes"),
        };
    }
    match (rays, has.asks, has.pieces) {
        (true, Asks::Numbers, false) => orrastra_gpu::code!("by_rays"),
        (true, Asks::Formulas, false) => orrastra_gpu::code!("by_rays_formulas"),
        (true, Asks::Probes, false) => orrastra_gpu::code!("by_rays_formulas_probes"),
        (true, Asks::Numbers, true) => orrastra_gpu::code!("by_rays_pieces"),
        (true, Asks::Formulas, true) => orrastra_gpu::code!("by_rays_formulas_pieces"),
        (true, Asks::Probes, true) => orrastra_gpu::code!("by_rays_formulas_pieces_probes"),
        (false, Asks::Numbers, false) => orrastra_gpu::code!("by_own"),
        (false, Asks::Formulas, false) => orrastra_gpu::code!("by_own_formulas"),
        (false, Asks::Probes, false) => orrastra_gpu::code!("by_own_formulas_probes"),
        (false, Asks::Numbers, true) => orrastra_gpu::code!("by_own_pieces"),
        (false, Asks::Formulas, true) => orrastra_gpu::code!("by_own_formulas_pieces"),
        (false, Asks::Probes, true) => orrastra_gpu::code!("by_own_formulas_pieces_probes"),
    }
}

fn slow(has: Has) -> Code {
    match has.more() {
        None => (),
        Some(More::Hair) => return orrastra_gpu::code!("slow_formulas_hair_pieces"),
        Some(_) => return orrastra_gpu::code!("slow_formulas_glass_hair_moves_pieces"),
    }
    match (has.asks, has.pieces) {
        (Asks::Numbers, false) => orrastra_gpu::code!("slow"),
        (_, false) => orrastra_gpu::code!("slow_formulas"),
        (Asks::Numbers, true) => orrastra_gpu::code!("slow_pieces"),
        (_, true) => orrastra_gpu::code!("slow_formulas_pieces"),
    }
}

fn deep(all: bool) -> Code {
    if all {
        orrastra_gpu::code!("deep_moves_pieces")
    } else {
        orrastra_gpu::code!("deep")
    }
}

/// Those that follow rays and ask materials, for each thing that a picture may have. One is made only once there is a picture that needs it.
pub(crate) struct Each<T>([OnceLock<T>; 16]);

impl<T> Default for Each<T> {
    fn default() -> Each<T> {
        Each(Default::default())
    }
}

impl<T> Each<T> {
    /// With that of the plainest pictures.
    pub fn new(plain: T) -> Each<T> {
        let all = Each::default();
        let _ = all.of(Has::default()).set(plain);
        all
    }

    fn of(&self, has: Has) -> &OnceLock<T> {
        &self.0[match has.more() {
            _ if has.turned => 12 + if has.hair { 2 } else { usize::from(has.pieces) },
            None if has.bevels => 15,
            None => has.asks as usize + 3 * usize::from(has.pieces),
            Some(more) => 6 + more as usize,
        }]
    }

    pub fn get(&self, has: Has, make: impl FnOnce() -> Result<T>) -> Result<&T> {
        let place = self.of(has);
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
    pub sorting: Arc<Sorting>,
    glance: Each<Compute>,
    /// For [`crate::Tracer::grainy`], once somebody asks.
    learn: Each<Compute>,
    /// For [`crate::ToScreen`].
    pub screen: Arc<Compute>,
}

pub(crate) struct Rest {
    pub plan: Compute,
    pub make: Compute,
    pub show: Compute,
    pub calm: crate::calm::Programs,
    /// Without lamps but a sun, and with all.
    bounce: [Each<Compute>; 2],
    /// What chosen lamps send out.
    throws: Each<Compute>,
    /// What follows shadow rays, and slow rays.
    beside: Each<[Compute; 2]>,
    /// What takes paths further that are under a surface: for shapes of few pieces that stand still, and for all.
    deep: [OnceLock<Compute>; 2],
}

impl First {
    pub fn new(card: &Arc<Card>) -> Result<First> {
        let [take, cut, share, settle] = recipes::programs(false);
        let [screen, take, cut, share, settle] = side_by_side(card, [(SCREEN, "screen"), take, cut, share, settle])?;
        Ok(First {
            sorting: Arc::new(Sorting::new([take, cut, share, settle])),
            glance: Each::default(),
            learn: Each::default(),
            screen: Arc::new(screen),
        })
    }

    /// `own`: all rays take our own walk, as on a card without ray hardware.
    pub fn glance(&self, card: &Arc<Card>, own: bool, has: Has) -> Result<&Compute> {
        let has = has.plainer();
        let make = || Compute::new(card, by(card, own, has), "glance");
        self.glance.get(has, make)
    }

    pub fn learn(&self, card: &Arc<Card>, own: bool, has: Has) -> Result<&Compute> {
        let has = has.plainer();
        self.learn.get(has, || Compute::new(card, by(card, own, has), "learn"))
    }
}

impl Rest {
    /// What a rendered view will want once a material reads something, as paint and worn edges do, or there are lamps, glass or shapes of
    /// many pieces.
    pub fn later(card: &Card, own: bool) -> Vec<(Code, &'static str)> {
        let has = |asks, pieces| Has {
            asks,
            pieces,
            ..Has::default()
        };
        let plain = Has::default();
        let mut all = vec![
            (by(card, own, plain), "bounce_lamps"),
            (deep(false), "deep"),
            (deep(true), "deep"),
        ];
        for has in [
            has(Asks::Formulas, false),
            has(Asks::Formulas, true), // paint on what has bevels or was sculpted
            has(Asks::Probes, false),
            has(Asks::Numbers, true),
            Has {
                glass: true,
                ..has(Asks::Formulas, false)
            },
            Has {
                glass: true,
                ..has(Asks::Probes, false)
            },
        ] {
            let plainer = has.plainer();
            all.extend((!has.glass).then(|| (by(card, own, has), has.bounce(false))));
            all.push((by(card, own, has), has.bounce(true)));
            if has == plainer {
                all.extend([
                    (by(card, own, has), "glance"),
                    (by(card, own, has), "shadows"),
                    (slow(has), "slow"),
                ]);
            }
        }
        // glass with bevels, and the bright patterns it throws: among the longest, and wanted least often
        for pieces in [false, true] {
            let glass = Has {
                glass: true,
                ..has(Asks::Formulas, pieces)
            };
            all.extend(pieces.then(|| (by(card, own, glass), glass.bounce(true))));
            all.push((by(card, own, glass.thrown()), "throws"));
        }
        all
    }

    /// What a picture of something with paint on it will ask for, all that can take a driver long. `pieces`, `glass` and `lamps`: as
    /// for what is painted on.
    pub fn for_paint(card: &Card, own: bool, [pieces, glass, lamps]: [bool; 3]) -> [(Code, &'static str); 4] {
        let has = Has {
            asks: Asks::Formulas,
            pieces,
            glass,
            ..Has::default()
        };
        let plainer = has.plainer();
        [
            (by(card, own, has), has.bounce(lamps)),
            (by(card, own, plainer), "glance"),
            (by(card, own, plainer), "shadows"),
            (slow(plainer), "slow"),
        ]
    }

    pub fn new(card: &Arc<Card>, own: bool) -> Result<Rest> {
        let [bounce, shadows, slow, plan, make, show] = side_by_side(
            card,
            [
                (by(card, own, Has::default()), "bounce"),
                (by(card, own, Has::default()), "shadows"),
                (slow(Has::default()), "slow"),
                (QUEUES, "plan"),
                (QUEUES, "make"),
                (QUEUES, "show"),
            ],
        )?;
        Ok(Rest {
            calm: crate::calm::Programs::new(card)?,
            plan,
            make,
            show,
            bounce: [Each::new(bounce), Each::default()],
            throws: Each::default(),
            beside: Each::new([shadows, slow]),
            deep: Default::default(),
        })
    }

    /// Made only once light goes under a surface.
    pub fn deep(&self, card: &Arc<Card>, has: Has) -> Result<&Compute> {
        let place = &self.deep[has.deep_in()];
        if let Some(made) = place.get() {
            return Ok(made);
        }
        let made = Compute::new(card, deep(has.deep_in() == 1), "deep")?;
        Ok(place.get_or_init(|| made))
    }

    /// Made only once a lamp is chosen for that.
    pub fn throws(&self, card: &Arc<Card>, own: bool, has: Has) -> Result<&Compute> {
        let has = has.thrown();
        self.throws
            .get(has, || Compute::new(card, by(card, own, has), "throws"))
    }

    fn bounces(&self, has: Has, lamps: bool) -> &Each<Compute> {
        &self.bounce[usize::from(has.bounce(lamps) == "bounce_lamps")]
    }

    /// Whether all is there that such a picture needs. `throws`: a lamp sends light out in it.
    pub fn are_there(&self, has: Has, lamps: bool, throws: bool) -> bool {
        self.bounces(has, lamps).of(has).get().is_some()
            && self.beside.of(has.plainer()).get().is_some()
            && (!throws || self.throws.of(has.thrown()).get().is_some())
            && (!has.deep || self.deep[has.deep_in()].get().is_some())
    }

    /// Makes what is missing of that, side by side.
    pub fn makes(&self, card: &Arc<Card>, own: bool, has: Has, lamps: bool, throws: bool) -> Result<()> {
        std::thread::scope(|s| {
            let sent = throws.then(|| s.spawn(move || self.throws(card, own, has).map(drop)));
            let under = has.deep.then(|| s.spawn(move || self.deep(card, has).map(drop)));
            let followed = self.follow(card, own, has, lamps).map(drop);
            [sent, under].into_iter().flatten().fold(followed, |all, one| {
                all.and(
                    one.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("making a program broke"))),
                )
            })
        })
    }

    /// What brings paths to their next surface, what follows the shadow rays from there, and what goes on with slow rays. `lamps`: the
    /// picture has more of them than a lone sun. That program too is made only once a picture needs it.
    pub fn follow(&self, card: &Arc<Card>, own: bool, has: Has, lamps: bool) -> Result<[&Compute; 3]> {
        let plainer = has.plainer();
        let name = has.bounce(lamps);
        let bounces = self.bounces(has, lamps);
        let bounce = || {
            bounces.get(has, || {
                side_by_side(card, [(by(card, own, has), name)]).map(|[made]| made)
            })
        };
        let all = [(by(card, own, plainer), "shadows"), (slow(plainer), "slow")];
        let beside = || self.beside.get(plainer, || side_by_side(card, all));
        if bounces.of(has).get().is_none() {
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

/// All programs that take a driver long, the longest first, each once.
pub(crate) fn all() -> Vec<(Code, &'static str)> {
    let mut all = vec![];
    for bits in 0..1 << 6 {
        let on = |bit: u32| bits >> bit & 1 != 0;
        for asks in [Asks::Numbers, Asks::Formulas, Asks::Probes] {
            let has = Has {
                asks,
                pieces: on(0),
                glass: on(1),
                hair: on(2),
                moves: on(3),
                smoke: on(4),
                ..Has::default()
            };
            let code = asked_by(on(5), has);
            all.extend(["bounce", "bounce_lamps", "throws", "glance", "shadows", "learn"].map(|name| (code, name)));
            all.push((slow(has), "slow"));
        }
    }
    all.extend([deep(false), deep(true)].map(|code| (code, "deep")));
    all.extend(crate::solid::all());
    all.extend(crate::solid::later(false));
    all.retain(|(code, name)| code.has(name));
    all.sort_by_key(|(code, name)| (std::cmp::Reverse(code.bytes()), code.name_of(name)));
    all.dedup_by_key(|(code, name)| code.name_of(name));
    all
}

/// A name that isn't there would only show by someone waiting for a program.
#[test]
fn what_is_made_for_later_is_there() {
    let card = Card::open(None).unwrap();
    for own in [false, true] {
        for (code, name) in crate::solid::later(own).into_iter().chain(Rest::later(&card, own)) {
            assert!(code.has(name), "{name}");
        }
    }
}
