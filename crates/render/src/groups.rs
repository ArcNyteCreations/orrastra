// SPDX-License-Identifier: GPL-3.0-or-later
//! Lamps in groups, each with a layer of its own light, so that a picture can be mixed anew once it is there: how strong a group is, and
//! what color it has. shaders/groups.slang is the other half.
//!
//! What a layer holds is the light as it was rendered. Where no lamp of a group gives any red, green or blue, it is worked out as if they
//! did, for the layer alone: a group can be turned up from nothing, and a red lamp can become a blue one. So each group has a neutral
//! [`Mix`] that says what the picture is without any change: 1 where its lamps shine, and 0 where they only would.

use orrastra_field::V3;

use crate::lights::{Lamp, LampKind};
use crate::paths::shared;
use crate::subject::{Moves, Subject};

/// What the light of each layer is multiplied by, for red, green and blue.
pub type Mix = Vec<V3>;

/// So many a picture can have: `NO_GROUP` in shaders/groups.slang is the number after them.
pub const GROUPS_MOST: usize = 255;

/// Bytes of a pixel in one layer.
pub(crate) const LAYER: u64 = 24;

const NO_GROUP: u32 = 255;
const DARK: u32 = 8;

/// What a group without any light is worked out as, before anyone turns it up: watts of a lamp, and for a sun watts for each square meter.
pub const AS_IF: f32 = 100.0;
pub const AS_IF_SUN: f32 = 1.0;

shared!(LayersOnCard {
    of_lamp: u64,
    of_object: u64,
    /// The address of each.
    all: u64,
    many: u32,
    spare: u32,
});

shared!(MixOnCard { counts: V3, before: V3 });

/// Lamps that move, by their number, at each of their moments.
type Moments = Vec<(u32, Vec<Lamp>)>;

/// Which lamps and things go into which layer, and how the lamps are worked out for that.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Groups {
    /// How many layers there are. 0: no light is kept apart.
    pub many: usize,
    /// For each: whether none of its light is red, green or blue in truth.
    dark: Vec<[bool; 3]>,
    of_lamp: Vec<Option<u32>>,
    of_object: Vec<Option<u32>>,
}

fn shines(x: f32) -> bool {
    x > 0.0
}

/// A lamp's light at all of its moments.
fn each_light<'a>(number: u32, lamp: &'a Lamp, moves: &'a Moves) -> impl Iterator<Item = &'a V3> {
    let moved = moves.lamps.iter().filter(move |(of, _)| *of == number);
    std::iter::once(&lamp.light).chain(moved.flat_map(|(_, all)| all.iter().map(|l| &l.light)))
}

impl Groups {
    /// Of the subject's groups the first `most`. The others count as in none.
    pub fn of(subject: &Subject, most: usize) -> Groups {
        let kept = |group: Option<u32>| group.filter(|g| (*g as usize) < most.min(GROUPS_MOST));
        let of_lamp: Vec<_> = subject.lamps.iter().map(|l| kept(l.group)).collect();
        let of_object: Vec<_> = subject.objects.iter().map(|o| kept(o.group)).collect();
        let all = of_lamp.iter().chain(&of_object).flatten();
        let many = all.max().map_or(0, |last| *last as usize + 1);
        let mut dark = vec![[false; 3]; many];
        for (group, dark) in (0..).zip(&mut dark) {
            // what glows is as it is
            if of_object.contains(&Some(group)) {
                continue;
            }
            let mine = (0..).zip(&subject.lamps).zip(&of_lamp);
            let mine: Vec<_> = mine.filter(|(_, of)| **of == Some(group)).map(|(l, _)| l).collect();
            *dark = std::array::from_fn(|k| {
                let any = |(i, lamp): &(u32, &Lamp)| each_light(*i, lamp, &subject.moves).any(|l| shines(l[k]));
                !mine.iter().any(any)
            });
        }
        Groups {
            many,
            dark,
            of_lamp,
            of_object,
        }
    }

    /// Whether red, green and blue of a lamp are only there for its layer.
    pub fn dark(&self, lamp: usize) -> [bool; 3] {
        let group = self.of_lamp.get(lamp).copied().flatten();
        group.map_or([false; 3], |g| self.dark[g as usize])
    }

    /// The lamps as they are worked out, with their moments. None: as they are.
    pub fn lamps(&self, subject: &Subject) -> Option<(Vec<Lamp>, Moments)> {
        if !(0..subject.lamps.len()).any(|i| self.dark(i) != [false; 3]) {
            return None;
        }
        let one = |i: usize, lamp: &Lamp| Lamp {
            light: as_if(lamp, self.dark(i)),
            ..*lamp
        };
        let all = subject.lamps.iter().enumerate().map(|(i, l)| one(i, l)).collect();
        let moments = subject.moves.lamps.iter();
        let moments = moments.map(|(i, all)| (*i, all.iter().map(|l| one(*i as usize, l)).collect()));
        Some((all, moments.collect()))
    }

    /// The mix that changes nothing.
    pub fn neutral(&self) -> Mix {
        let one = |dark: &[bool; 3]| dark.map(|d| if d { 0.0 } else { 1.0 });
        self.dark.iter().map(one).collect()
    }

    /// The groups of all lamps and of all objects, one more of each than there are, as no list may be empty.
    pub fn on_card(&self) -> [Vec<u32>; 2] {
        let pack = |group: &Option<u32>| match group {
            Some(g) => {
                let bits = (0..3)
                    .filter(|k| self.dark[*g as usize][*k])
                    .map(|k| 1 << (DARK + k as u32));
                g | bits.sum::<u32>()
            }
            None => NO_GROUP,
        };
        let all = |of: &[Option<u32>]| of.iter().map(pack).chain([NO_GROUP]).collect();
        [all(&self.of_lamp), all(&self.of_object)]
    }
}

/// The light of a lamp of which none is there in these colors: as strong in them as in the strongest of the others.
fn as_if(lamp: &Lamp, dark: [bool; 3]) -> V3 {
    let most = lamp.light.iter().copied().filter(|x| shines(*x)).fold(0.0, f32::max);
    let known = match lamp.kind {
        LampKind::Sun { .. } | LampKind::Sky { .. } => AS_IF_SUN,
        _ => AS_IF,
    };
    // in a group where others shine in one color, one that gives nothing stays without light
    let stands_for = if most > 0.0 {
        most
    } else if dark == [true; 3] {
        known
    } else {
        0.0
    };
    std::array::from_fn(|k| if dark[k] { stands_for } else { lamp.light[k] })
}

/// How a picture of `old` has to be mixed to be one of `new`, where nothing but the light of groups is another: each of its lamps so many
/// times as strong as before. None: it has to be rendered. `most`: as many groups have layers.
pub fn mix_for(old: &Subject, new: &Subject, most: usize) -> Option<Mix> {
    let groups = Groups::of(old, most);
    if groups.many == 0 || old.lamps.len() != new.lamps.len() || old.materials.iter().any(|m| m.asks_lamps()) {
        return None;
    }
    // but for their light they have to be the same
    let with_light_of = |to: &Subject| {
        let mut lamps = new.lamps.clone();
        for (i, lamp) in lamps.iter_mut().enumerate() {
            lamp.light = to.lamps[i].light;
        }
        lamps
    };
    if with_light_of(old) != old.lamps || !old.same_but_lamps(new) {
        return None;
    }
    let mut ratios: Vec<[Option<f64>; 3]> = vec![[None; 3]; groups.many];
    let clean = |x: f32| if shines(x) { f64::from(x) } else { 0.0 };
    let mut one = |i: usize, old: &Lamp, new: &Lamp| -> Option<()> {
        let Some(group) = groups.of_lamp[i] else {
            return (old == new).then_some(());
        };
        let was = as_if(old, groups.dark(i));
        for k in 0..3 {
            let (was, is) = (clean(was[k]), clean(new.light[k]));
            if was == 0.0 {
                if is != 0.0 {
                    return None;
                }
                continue;
            }
            let ratio = is / was;
            let known = ratios[group as usize][k].get_or_insert(ratio);
            if (*known - ratio).abs() > 1e-5 * known.max(ratio) {
                return None;
            }
        }
        Some(())
    };
    for (i, (old, new)) in old.lamps.iter().zip(&new.lamps).enumerate() {
        one(i, old, new)?;
    }
    if old.moves.lamps.len() != new.moves.lamps.len() {
        return None;
    }
    for ((i, was), (j, is)) in old.moves.lamps.iter().zip(&new.moves.lamps) {
        if i != j || was.len() != is.len() {
            return None;
        }
        for (was, is) in was.iter().zip(is) {
            if (Lamp {
                light: was.light,
                ..*is
            }) != *was
            {
                return None;
            }
            one(*i as usize, was, is)?;
        }
    }
    let neutral = groups.neutral();
    // what glows shares its layer: then the lamps in there can't get stronger alone
    let glows = |group: u32| groups.of_object.contains(&Some(group));
    let mixed = (0..).zip(ratios).zip(neutral);
    mixed
        .map(|((group, ratio), neutral)| {
            let mix: V3 = std::array::from_fn(|k| ratio[k].map_or(neutral[k], |r| r as f32));
            (!glows(group) || mix == neutral).then_some(mix)
        })
        .collect()
}

/// For the card, and one more. `mix` may have fewer than there are layers: the rest stays as it was rendered.
pub(crate) fn mix_on_card(groups: &Groups, mix: &[V3]) -> Vec<MixOnCard> {
    let neutral = groups.neutral();
    let counts = |i: usize| mix.get(i).copied().unwrap_or(neutral[i]);
    let one = |(i, before): (usize, &V3)| MixOnCard {
        counts: counts(i).map(|x| if x.is_finite() { x.max(0.0) } else { 0.0 }),
        before: *before,
    };
    let all = neutral.iter().enumerate().map(one);
    all.chain([bytemuck::Zeroable::zeroed()]).collect()
}
