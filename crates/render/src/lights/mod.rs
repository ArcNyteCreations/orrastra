// SPDX-License-Identifier: GPL-3.0-or-later
//! What gives light: the list of lamps, and how the card has it. shaders/lamps.slang says how one of them is asked, and
//! shaders/lamp_tree.slang which.

mod front;
mod thrown;
mod tree;

use orrastra_field::V3;
use orrastra_geometry::LightPicture;
use std::sync::Arc;

use crate::groups::Groups;
use crate::paths::{FrontOnCard, LampOnCard};
use crate::subject::Subject;
pub use front::{Doors, Front, Slide};
pub(crate) use thrown::aims;
use tree::Shine;
pub(crate) use tree::{Branch, Tree};

/// Something that only gives light. A path asks one lamp at each surface it comes to.
///
/// All of its light is told by how much it gives off, not by how bright it is, so a lamp without any size is as good as a large one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Red, green and blue. For a sun, in watts for each square meter that faces it. For the others in watts, as Blender counts them: what
    /// all of the lamp gives off together. Less than nothing, or no number, counts as nothing.
    pub light: V3,
    pub kind: LampKind,
    /// Whether things stand in the way of its light.
    pub shadow: bool,
    /// By the camera itself. What is asked here doesn't count in mirrors and behind glass.
    pub seen: bool,
    /// How much of its light counts for what scatters it, for what shines, mirrors too, and for what lets it through.
    pub shares: V3,
    /// It sends light through objects that are chosen for it ([`crate::Object::throws`]), for the bright patterns they throw. Small lamps
    /// hardly make them otherwise. Only with shadow and with all shares 1.
    pub throws: bool,
    /// A gel is no part of it: that is in `light`.
    pub front: Option<Front>,
    /// The group it is in, counted from 0. Each can have a layer of its own: see [`crate::Tracer::groups`].
    pub group: Option<u32>,
}

/// Places are in the world, in meters. Angles are in degrees, from side to side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LampKind {
    /// Endlessly far away.
    Sun {
        /// The way to it.
        to: [f64; 3],
        /// How wide it is in the sky. The real one is 0.53. From a hundredth up to 180.
        wide: f64,
    },
    /// A picture of the light from everywhere, endlessly far away. The lamp's own light is what the picture's is multiplied by.
    Sky {
        /// Which of the subject's light pictures.
        picture: u32,
        /// Where its own x, y and z point to. They stand upright on each other.
        axes: [[f64; 3]; 3],
    },
    /// A ball, bright alike all around.
    Point { at: [f64; 3], radius: f64 },
    /// A ball that shines into a cone only. The light in there is as if it shone all around, so a narrower cone is no brighter.
    Spot {
        at: [f64; 3],
        radius: f64,
        /// The middle of its cone.
        way: [f64; 3],
        /// Up to 180.
        wide: f64,
        /// How much of the cone its soft edge takes, from 0 to 1.
        blend: f64,
    },
    /// A flat sheet, bright on one side.
    Area {
        /// Its middle.
        at: [f64; 3],
        /// The way to its right side and to its upper one, for who looks along with its light: as the x and y of an area lamp in Blender.
        axes: [[f64; 3]; 2],
        /// From side to side along each. It may be nothing.
        size: [f64; 2],
        /// An ellipse that fits into that, instead of all of it.
        round: bool,
        /// How far its light spreads: 180 is like paper, 0 goes straight ahead.
        spread: f64,
    },
}

const SUN: u32 = 0;
const POINT: u32 = 1;
const SPOT: u32 = 2;
const AREA: u32 = 3;
const DISK: u32 = 4;
const SKY: u32 = 5;

const ALONE: u32 = 1;
const NO_SHADOW: u32 = 2;
const SEEN: u32 = 4;
const THROWN: u32 = 128;
const COVERED: u32 = 8;
const DARK_RED: u32 = 16;

/// The smallest a lamp gets on the card, in meters: too small to see in any shadow, and large enough for a card's numbers.
const LEAST: f64 = 1e-4;

/// In meters. Farther away, or larger, the squares of its lengths are too large for a card's numbers.
const FARTHEST: f32 = 1e18;

type V = [f64; 3];

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    let k = |i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
    [k(1, 2), k(2, 0), k(0, 1)]
}

/// Without a length it points up.
fn unit(v: V) -> V {
    let long = dot(v, v).sqrt();
    if long > 0.0 && long.is_finite() {
        v.map(|x| x / long)
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn single(v: V) -> V3 {
    v.map(|x| x as f32)
}

impl Lamp {
    /// One that is seen, and does to everything what light does.
    pub const fn new(light: V3, kind: LampKind) -> Lamp {
        Lamp {
            light,
            kind,
            shadow: true,
            seen: true,
            shares: [1.0; 3],
            throws: false,
            front: None,
            group: None,
        }
    }

    pub fn is_sun(&self) -> bool {
        matches!(self.kind, LampKind::Sun { .. })
    }

    /// The lamp for the card, with places counted from `middle`, and where its light can get to. None when it gives none, or stands nowhere.
    fn on_card(&self, middle: V, number: u32, skies: &[SkyThere]) -> Option<(LampOnCard, Shine)> {
        // whoever asks a lamp gets its light as that of a bright surface
        let light = self.light.map(|x| if x > 0.0 { f64::from(x) } else { 0.0 });
        let mean = light.iter().sum::<f64>() / 3.0;
        let guess = mean * self.shares.iter().fold(0.0, |most: f64, s| most.max(f64::from(*s))); // for the tree
        let bright = |by: f64| light.map(|x| (x * by) as f32);
        let from_middle = |at: V| -> V { std::array::from_fn(|k| at[k] - middle[k]) };
        let shares = self.shares.map(|s| if s > 0.0 { s.min(1e6) } else { 0.0 });
        let alone = !self.shadow || shares != [1.0; 3];
        let flag = |on, flag| if on { flag } else { 0 };
        let mut lamp = LampOnCard {
            number,
            flags: flag(alone, ALONE)
                | flag(!self.shadow, NO_SHADOW)
                | flag(self.seen, SEEN)
                | flag(self.throws && !alone, THROWN),
            shares,
            ..Default::default()
        };
        let shine;
        match self.kind {
            LampKind::Sun { to, wide } => {
                let to = unit(to);
                let half = wide.clamp(0.01, 180.0).to_radians() / 2.0;
                let less = 2.0 * (half / 2.0).sin().powi(2); // 1 - cos, without losing its digits
                lamp.kind = SUN;
                lamp.at = single(to);
                lamp.half_x = less as f32;
                lamp.light = bright(1.0 / (std::f64::consts::PI * less * (2.0 - less)));
                shine = Shine::sun(to, guess);
            }
            LampKind::Sky { picture, axes } => {
                let (picture, at) = skies.get(picture as usize)?;
                let most = self.shares.iter().fold(0.0, |most: f64, s| most.max(f64::from(*s)));
                let falls = (0..3).map(|k| light[k] * picture.mean()[k]).sum::<f64>() / 3.0 * std::f64::consts::PI;
                lamp.kind = SKY;
                [lamp.at, lamp.x, lamp.y] = axes.map(|axis| single(unit(axis)));
                lamp.light = bright(f64::from(picture.unit()));
                lamp.picture = *at;
                shine = Shine::sky(falls * most);
                if falls.is_nan() || falls <= 0.0 {
                    return None;
                }
            }
            LampKind::Point { at, radius } | LampKind::Spot { at, radius, .. } => {
                let (at, radius) = (from_middle(at), radius.max(LEAST));
                lamp.kind = POINT;
                lamp.at = single(at);
                lamp.half_x = radius as f32;
                lamp.light = bright(1.0 / (4.0 * std::f64::consts::PI.powi(2) * radius * radius));
                let around = [at.map(|x| x - radius), at.map(|x| x + radius)];
                let strong = guess / (4.0 * std::f64::consts::PI);
                if let LampKind::Spot { way, wide, blend, .. } = self.kind {
                    let (way, half) = (unit(way), wide.clamp(0.01, 180.0).to_radians() / 2.0);
                    lamp.kind = SPOT;
                    lamp.x = single(way);
                    // from where on it shines, and how quickly it gets there: both of how much less than 1 the cosine is
                    let less = 2.0 * (half / 2.0).sin().powi(2);
                    lamp.edge = less as f32;
                    lamp.soft = (1.0 / (less * blend.clamp(1e-4, 1.0))) as f32;
                    shine = Shine::cone(around, way, half, strong);
                } else {
                    shine = Shine::all_around(around, strong);
                }
            }
            LampKind::Area {
                at,
                axes,
                size,
                round,
                spread,
            } => {
                let at = from_middle(at);
                let x = unit(axes[0]);
                let way = unit(cross(axes[1], x));
                let y = cross(x, way);
                let [half_x, half_y] = size.map(|s| s.max(LEAST) / 2.0);
                let half = spread.clamp(0.02, 180.0).to_radians() / 2.0;
                let tan = half.tan().min(1e12);
                // the same watts whatever the spread
                let gathered = 1.0 / (tan - half);
                let area = 4.0 * half_x * half_y * if round { std::f64::consts::FRAC_PI_4 } else { 1.0 };
                lamp.kind = if round { DISK } else { AREA };
                lamp.at = single(at);
                lamp.x = single(x);
                lamp.y = single(y);
                (lamp.half_x, lamp.half_y) = (half_x as f32, half_y as f32);
                lamp.edge = tan as f32;
                lamp.light = bright(gathered / (std::f64::consts::PI * area));
                let wide: V = std::array::from_fn(|k| (x[k] * half_x).abs() + (y[k] * half_y).abs());
                let around = [
                    std::array::from_fn(|k| at[k] - wide[k]),
                    std::array::from_fn(|k| at[k] + wide[k]),
                ];
                // straight ahead it is `tan * gathered` times as bright as paper, but no more light falls on anything than leaves it
                let strong = guess / std::f64::consts::PI * (tan * gathered).min(16.0);
                shine = Shine::cone(around, way, half, strong);
            }
        }
        let lengths = [lamp.at, lamp.x, lamp.y, [lamp.half_x, lamp.half_y, 0.0]];
        let fits = lengths.as_flattened().iter().all(|x| x.abs() < FARTHEST)
            && lamp.light.iter().chain([&lamp.soft]).all(|x| x.is_finite());
        (fits && mean > 0.0 && lamp.light.iter().any(|x| *x > 0.0)).then_some((lamp, shine))
    }
}

/// A picture of a sky, and where the card has what it is told of it.
pub(crate) type SkyThere = (Arc<LightPicture>, u64);

/// A lamp at all of its moments, and where its light can get to at any. None when it isn't the same kind of lamp at each. A sky
/// stands still, and so does one that gets or loses something in front of it meanwhile.
fn moving(all: &[Lamp], middle: V, number: u32, kind: u32) -> Option<(Vec<LampOnCard>, Shine)> {
    let has = |lamp: &Lamp| {
        lamp.front
            .map(|f| [f.slide.is_some(), f.profile.is_some(), f.doors.is_some()])
    };
    if all.iter().any(|lamp| has(lamp) != has(&all[0])) {
        return None;
    }
    let made: Option<Vec<_>> = all.iter().map(|lamp| lamp.on_card(middle, number, &[])).collect();
    let made = made.filter(|made| made.len() > 1 && made.iter().all(|(lamp, _)| lamp.kind == kind))?;
    let shine = made.iter().map(|(_, shine)| *shine).reduce(|a, b| a.or_later(&b))?;
    let mut moments: Vec<_> = made.into_iter().map(|(lamp, _)| lamp).collect();
    moments[0].moves = moments.len() as u32;
    Some((moments, shine))
}

/// The light of all skies, as if it came from everywhere alike.
fn around(lamps: &[Lamp], skies: &[SkyThere]) -> V3 {
    std::array::from_fn(|k| {
        let of = |lamp: &Lamp| match lamp.kind {
            LampKind::Sky { picture, .. } if lamp.shares[0] > 0.0 => {
                let mean = skies.get(picture as usize).map_or(0.0, |(p, _)| p.mean()[k]);
                lamp.light[k].max(0.0) * lamp.shares[0] * mean as f32
            }
            _ => 0.0,
        };
        lamps.iter().map(of).sum()
    })
}

/// All lamps that give light, as the card has them.
pub(crate) struct Lamps {
    /// Suns come first, the strongest before all, and then skies.
    pub all: Vec<LampOnCard>,
    /// Those that move, at each moment: they come after all others and one more.
    pub moments: Vec<LampOnCard>,
    /// What stands in front of them. Until [`Lamps::hang`] each lamp has the number of its own, counted from 1.
    pub fronts: Vec<FrontOnCard>,
    /// With the skies.
    pub suns: u32,
    pub skies: u32,
    /// The light of all skies, as if it came from everywhere alike.
    pub around: V3,
    pub tree: Vec<Branch>,
}

impl Lamps {
    /// Those of a subject. Where `groups` has layers, some are worked out that give nothing, or nothing of some colors.
    pub fn of(subject: &Subject, groups: &Groups, middle: V, skies: &[SkyThere]) -> Lamps {
        let Some((lamps, moves)) = groups.lamps(subject) else {
            return Lamps::new(&subject.lamps, &subject.moves.lamps, middle, skies);
        };
        let mut all = Lamps::made(&lamps, &moves, middle, skies, |i| groups.dark(i));
        all.around = around(&subject.lamps, skies);
        all
    }

    /// `moves`: what [`crate::Moves`] says of them.
    pub fn new(lamps: &[Lamp], moves: &[(u32, Vec<Lamp>)], middle: V, skies: &[SkyThere]) -> Lamps {
        Lamps::made(lamps, moves, middle, skies, |_| [false; 3])
    }

    /// `dark`: the colors of a lamp that only its layer gets.
    fn made(
        lamps: &[Lamp],
        moves: &[(u32, Vec<Lamp>)],
        middle: V,
        skies: &[SkyThere],
        dark: impl Fn(usize) -> [bool; 3],
    ) -> Lamps {
        let order = |lamp: &Lamp| match lamp.kind {
            LampKind::Sun { .. } => 0,
            LampKind::Sky { .. } => 1,
            _ => 2,
        };
        let suns_first = (0..3).flat_map(|turn| {
            let numbered = lamps.iter().zip(0..);
            numbered.filter(move |(lamp, _)| order(lamp) == turn)
        });
        let mut made: Vec<_> = suns_first
            .filter_map(|(lamp, number)| {
                let still = lamp.on_card(middle, number, skies)?;
                let moves = moves.iter().find(|(of, _)| *of == number);
                let moved = moves.and_then(|(_, all)| moving(all, middle, number, still.0.kind));
                Some(match moved {
                    Some((moments, shine)) => (still.0, shine, moments),
                    None => (still.0, still.1, vec![]),
                })
            })
            .collect();
        // the strongest of those that shine in truth
        let truly = |l: &LampOnCard| {
            let dark = dark(l.number as usize);
            (0..3).filter(|k| !dark[*k]).map(|k| l.light[k]).sum::<f32>()
        };
        let strong = |l: &LampOnCard| truly(l) * l.half_x * (2.0 - l.half_x);
        let suns = made.iter().filter(|(l, ..)| l.kind == SUN).count();
        made[..suns].sort_by(|(a, ..), (b, ..)| strong(b).total_cmp(&strong(a)));
        let is_sky = made.iter().filter(|(l, ..)| l.kind == SKY).count();
        let suns = suns + is_sky;
        // one that gives nothing is asked as often as the others are on the whole, or it would take all the paths from them
        for part in [0..suns, suns..made.len()] {
            let (out, lit): (Vec<_>, Vec<_>) = part.partition(|i| dark(made[*i].0.number as usize) == [true; 3]);
            let mean = lit.iter().map(|i| made[*i].1.strong()).sum::<f64>() / lit.len() as f64;
            out.into_iter()
                .filter(|_| mean > 0.0)
                .for_each(|i| made[i].1.as_strong_as(mean));
        }
        let shines: Vec<_> = made.iter().map(|(_, shine, _)| *shine).collect();
        let tree = Tree::new(&shines, suns);
        let (mut all, mut moments, mut fronts) = (vec![], vec![], vec![]);
        for ((mut lamp, _, mut own), trail) in made.into_iter().zip(tree.trails) {
            lamp.trail = trail;
            for k in (0..3).filter(|k| dark(lamp.number as usize)[*k]) {
                lamp.flags |= DARK_RED << k;
            }
            let of = &lamps[lamp.number as usize..][..1];
            let moved = moves.iter().find(|(of, _)| *of == lamp.number && !own.is_empty());
            let at_each = moved.map_or(of, |(_, all)| all);
            let hangs = |l: &Lamp| (l.front.as_ref()?).on_card(&l.kind, middle, skies, moved.is_some());
            if let Some(hung) = at_each.iter().map(hangs).collect::<Option<Vec<_>>>() {
                for (l, number) in own.iter_mut().zip(fronts.len() as u64 + 1..) {
                    (l.flags, l.front) = (l.flags | COVERED, number);
                }
                (lamp.flags, lamp.front) = (lamp.flags | COVERED, fronts.len() as u64 + 1);
                fronts.extend(hung);
            }
            if !own.is_empty() {
                lamp.moves = (shines.len() + 1 + moments.len()) as u32;
                moments.extend(own);
            }
            all.push(lamp);
        }
        Lamps {
            all,
            moments,
            fronts,
            suns: suns as u32,
            skies: is_sky as u32,
            around: around(lamps, skies),
            tree: tree.branches,
        }
    }

    /// Tells each lamp where on the card its front is, once all are there.
    pub fn hang(&mut self, at: u64) {
        for lamp in self.all.iter_mut().chain(&mut self.moments).filter(|l| l.front > 0) {
            lamp.front = at + (lamp.front - 1) * size_of::<FrontOnCard>() as u64;
        }
    }

    /// Whether the program for a lone sun does for all of them.
    pub fn are_plain(&self) -> bool {
        self.all.is_empty()
            || self.suns == 1
                && self.skies == 0
                && self.all.len() == 1
                && self.moments.is_empty()
                && self.all[0].flags & (ALONE | COVERED) == 0
    }

    /// What the camera sees: 1 for the strongest sun, 2 for any lamp that is neither sun nor sky.
    pub fn seen(&self) -> u32 {
        let (suns, others) = self.all.split_at(self.suns as usize);
        let is = |l: &LampOnCard| l.flags & SEEN != 0;
        u32::from(suns.first().is_some_and(is)) | u32::from(others.iter().any(is)) << 1
    }

    /// For the first look, which has only that one.
    pub fn strongest_sun(&self) -> Option<&LampOnCard> {
        let first = self.all[..(self.suns - self.skies) as usize].first();
        first.filter(|sun| (sun.flags / DARK_RED) & 7 != 7)
    }
}
