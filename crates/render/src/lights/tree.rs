// SPDX-License-Identifier: GPL-3.0-or-later
//! The tree that a path goes down to choose a lamp: at each fork the way that can bring more light to the place it asks for (after Conty
//! Estevez and Kulla, Importance Sampling of Many Lights with Adaptive Tree Splitting, 2018; without the splitting).

use bytemuck::{Pod, Zeroable};

type V = [f64; 3];

/// Set in [`Branch::next`] when it is a lamp and not a fork.
pub(crate) const LAMP: u32 = 1 << 31;
/// Set there when all in it are suns.
pub(crate) const SUNS: u32 = 1 << 30;

/// So many forks lie between the root and a lamp at most: a trail has a bit for each.
const DEEPEST: u32 = 32;

/// `Branch` in shaders/lamp_tree.slang. The two that a fork leads to lie one after the other.
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Branch {
    pub low: [f32; 3],
    /// How bright it is from a meter away, with all in it at one place; for suns, how much falls on what faces them.
    pub strong: f32,
    pub high: [f32; 3],
    /// See `pack_way16` in shaders/paths.slang. For suns the way to them.
    pub way: u32,
    /// All in it face a way in this cone around `way`, and shine no farther than the second one from there: both as cosines.
    pub faces: f32,
    pub shines: f32,
    /// The first of the two it leads to, or which lamp it is.
    pub next: u32,
    pub spare: u32,
}

/// Where the light of a lamp gets to, or that of several.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shine {
    low: V,
    high: V,
    way: V,
    /// Angles: how far those in it face away from `way`, and how far from that they shine.
    faces: f64,
    shines: f64,
    strong: f64,
}

const PI: f64 = std::f64::consts::PI;

impl Shine {
    pub fn sun(to: V, strong: f64) -> Shine {
        Shine::cone([[0.0; 3]; 2], to, PI, strong)
    }

    /// Endlessly far away too, and from everywhere.
    pub fn sky(strong: f64) -> Shine {
        Shine {
            faces: PI,
            ..Shine::sun([0.0, 0.0, 1.0], strong)
        }
    }

    pub fn cone([low, high]: [V; 2], way: V, shines: f64, strong: f64) -> Shine {
        Shine {
            low,
            high,
            way,
            faces: 0.0,
            shines,
            strong,
        }
    }

    pub fn all_around(around: [V; 2], strong: f64) -> Shine {
        Shine {
            faces: PI,
            ..Shine::cone(around, [0.0, 0.0, 1.0], PI / 2.0, strong)
        }
    }

    pub fn strong(&self) -> f64 {
        self.strong
    }

    pub fn as_strong_as(&mut self, strong: f64) {
        self.strong = strong;
    }

    fn middle(&self, k: usize) -> f64 {
        0.5 * (self.low[k] + self.high[k])
    }

    fn and(&self, other: &Shine) -> Shine {
        let (a, b) = if self.faces >= other.faces {
            (self, other)
        } else {
            (other, self)
        };
        let cos = (0..3).map(|k| a.way[k] * b.way[k]).sum::<f64>().clamp(-1.0, 1.0);
        let between = cos.acos();
        let mut both = Shine {
            low: std::array::from_fn(|k| a.low[k].min(b.low[k])),
            high: std::array::from_fn(|k| a.high[k].max(b.high[k])),
            shines: a.shines.max(b.shines),
            strong: a.strong + b.strong,
            ..*a
        };
        if (between + b.faces).min(PI) <= a.faces {
            return both;
        }
        // the cone around both cones
        both.faces = 0.5 * (a.faces + between + b.faces);
        let turn = both.faces - a.faces;
        let aside: V = std::array::from_fn(|k| b.way[k] - a.way[k] * cos);
        let long = aside.iter().map(|x| x * x).sum::<f64>().sqrt();
        if both.faces >= PI || long < 1e-9 {
            both.faces = PI;
            return both;
        }
        both.way = std::array::from_fn(|k| a.way[k] * turn.cos() + aside[k] / long * turn.sin());
        both
    }

    /// One that is here now and there later.
    pub fn or_later(&self, later: &Shine) -> Shine {
        Shine {
            strong: self.strong.max(later.strong),
            ..self.and(later)
        }
    }

    /// How much the light in it spreads over ways: the measure of its two cones.
    fn ways(&self) -> f64 {
        let (o, all) = (self.faces, (self.faces + self.shines).min(PI));
        let rest = 2.0 * all * o.sin() - (o - 2.0 * all).cos() - 2.0 * o * o.sin() + o.cos();
        2.0 * PI * (1.0 - o.cos()) + PI / 2.0 * rest
    }

    /// What it costs to have all in it in one branch: the less, the better its lamps can be told from others.
    fn cost(&self) -> f64 {
        let side = |k: usize| self.high[k] - self.low[k];
        self.strong * self.ways() * (side(0).powi(2) + side(1).powi(2) + side(2).powi(2))
    }

    fn on_card(&self, next: u32) -> Branch {
        let hair = |x: f64| x.abs() * 1e-6;
        Branch {
            low: self.low.map(|x| (x - hair(x)) as f32),
            strong: self.strong as f32,
            high: self.high.map(|x| (x + hair(x)) as f32),
            way: pack_way16(self.way),
            // a hair wider, for what is rounded
            faces: (self.faces.cos() - 2e-4) as f32,
            shines: (self.shines.cos() - 1e-3) as f32,
            next,
            spare: 0,
        }
    }
}

/// `pack_way16` in shaders/paths.slang.
fn pack_way16(w: V) -> u32 {
    let all = w.iter().map(|x| x.abs()).sum::<f64>();
    let [x, y] = [w[0] / all, w[1] / all];
    let sign = |x: f64| if x >= 0.0 { 1.0 } else { -1.0 };
    let flat = if w[2] >= 0.0 {
        [x, y]
    } else {
        [(1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y)]
    };
    let [x, y] = flat.map(|x| u32::from((x * 32767.0).round() as i16 as u16));
    x | y << 16
}

pub(crate) struct Tree {
    pub branches: Vec<Branch>,
    /// How to get to each lamp from the root: the lowest bit says which of the first two, and so on.
    pub trails: Vec<u32>,
}

impl Tree {
    /// The first of them are suns, so many. They stand beside all others, since nothing is near them.
    pub fn new(all: &[Shine], suns: usize) -> Tree {
        let mut tree = Tree {
            branches: vec![Branch::default()],
            trails: vec![0; all.len()],
        };
        let mut order: Vec<u32> = (0..all.len() as u32).collect();
        let (suns, others) = order.split_at_mut(suns);
        match (suns.is_empty(), others.is_empty()) {
            (true, true) => {}
            (false, true) => drop(tree.add(all, suns, 0, 0, 0, true)),
            (true, false) => drop(tree.add(all, others, 0, 0, 0, false)),
            (false, false) => {
                tree.branches.resize(3, Branch::default());
                let a = tree.add(all, suns, 1, 0, 1, true);
                let b = tree.add(all, others, 2, 1, 1, false);
                tree.branches[0] = a.and(&b).on_card(1);
            }
        }
        tree
    }

    fn add(&mut self, all: &[Shine], of: &mut [u32], me: usize, trail: u32, deep: u32, suns: bool) -> Shine {
        let kind = if suns { SUNS } else { 0 };
        if let [lamp] = of {
            self.trails[*lamp as usize] = trail;
            let shine = all[*lamp as usize];
            self.branches[me] = shine.on_card(LAMP | kind | *lamp);
            return shine;
        }
        let half = split(all, of, deep);
        let (a, b) = of.split_at_mut(half);
        let next = self.branches.len();
        self.branches.resize(next + 2, Branch::default());
        let a = self.add(all, a, next, trail, deep + 1, suns);
        let b = self.add(all, b, next + 1, trail | 1 << deep, deep + 1, suns);
        let both = a.and(&b);
        self.branches[me] = both.on_card(kind | next as u32);
        both
    }
}

/// Sorts them into two parts and says where the second begins.
fn split(all: &[Shine], of: &mut [u32], deep: u32) -> usize {
    const BINS: usize = 16;
    let halves = of.len().next_power_of_two().trailing_zeros();
    let ends = |k: usize| {
        of.iter().fold((f64::MAX, f64::MIN), |(l, h), &i| {
            let m = all[i as usize].middle(k);
            (l.min(m), h.max(m))
        })
    };
    let ends = [ends(0), ends(1), ends(2)];
    let long = |k: usize| ends[k].1 - ends[k].0;
    let longest = (0..3).fold(0.0, |l: f64, k| l.max(long(k)));
    // any more forks than a trail has room for would come from splits that leave one part nearly whole: then in halves from here on
    if longest > 0.0 && deep + 1 + halves < DEEPEST {
        let mut best: Option<(f64, usize, usize)> = None;
        let bin = |i: u32, k: usize| {
            let at = (all[i as usize].middle(k) - ends[k].0) / long(k) * BINS as f64;
            (at as usize).min(BINS - 1)
        };
        for k in (0..3).filter(|&k| long(k) > 0.0) {
            let mut bins: [Option<Shine>; BINS] = [None; BINS];
            for &i in of.iter() {
                let (bin, shine) = (&mut bins[bin(i, k)], &all[i as usize]);
                *bin = Some(bin.map_or(*shine, |b| b.and(shine)));
            }
            let join = |a: &mut Option<Shine>, b: &Option<Shine>| {
                *a = match (*a, b) {
                    (Some(a), Some(b)) => Some(a.and(b)),
                    (a, b) => a.or(*b),
                };
                Some(a.map_or(0.0, |a| a.cost()))
            };
            let below: Vec<f64> = bins.iter().scan(None, join).collect();
            let mut above: Vec<f64> = bins.iter().rev().scan(None, join).collect();
            above.reverse();
            // thin slices are better cut across
            let thin = longest / long(k);
            for at in 1..BINS {
                let cost = thin * (below[at - 1] + above[at]);
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, k, at));
                }
            }
        }
        if let Some((_, k, at)) = best {
            of.sort_unstable_by_key(|&i| (bin(i, k) >= at, i));
            let half = of.partition_point(|&i| bin(i, k) < at);
            if half > 0 && half < of.len() {
                return half;
            }
        }
    }
    let k = (0..3).fold(0, |best, k| if long(k) > long(best) { k } else { best });
    let half = of.len() / 2;
    of.select_nth_unstable_by(half, |&a, &b| {
        let middle = |i: u32| all[i as usize].middle(k);
        middle(a).total_cmp(&middle(b)).then(a.cmp(&b))
    });
    half
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// However lamps lie, also all in one place or each twice as far away as the one before, the trail of each leads to it, and every
    /// branch holds what is in it.
    #[test]
    fn every_lamp_is_found_by_its_trail() {
        let some = |i: u32| crate::trials::some(i) - 0.5;
        let lamp = |at: V, i: u32| {
            let way = crate::lights::unit([some(5 * i), some(5 * i + 1), some(5 * i + 2)]);
            Shine::cone([at, at], way, some(i) + 0.6, 1.0 + some(i))
        };
        let towns: [Vec<Shine>; 4] = [
            (0..3000)
                .map(|i| {
                    lamp(
                        [some(3 * i), some(3 * i + 1), 0.1 * some(3 * i + 2)].map(|x| x * 100.0),
                        i,
                    )
                })
                .collect(),
            (0..1000).map(|i| lamp([1.0, 2.0, 3.0], i)).collect(),
            (0..200)
                .map(|i| lamp([f64::from(i).exp2() * 1e-20, 0.0, 0.0], i))
                .collect(),
            vec![lamp([0.0; 3], 0)],
        ];
        for lamps in towns {
            let suns = lamps.len() / 100;
            let began = Instant::now();
            let tree = Tree::new(&lamps, suns);
            println!("{} lamps in {:?}", lamps.len(), began.elapsed());
            for (i, (lamp, trail)) in lamps.iter().zip(&tree.trails).enumerate() {
                let (mut at, mut deep) = (0, 0);
                loop {
                    let b = &tree.branches[at];
                    let own = lamp.on_card(0);
                    assert!((0..3).all(|k| b.low[k] <= own.low[k] && b.high[k] >= own.high[k]));
                    assert!(b.strong >= own.strong * 0.999);
                    if b.next & SUNS == 0 && at > 0 {
                        assert!(i >= suns);
                    }
                    let next = b.next & !(LAMP | SUNS);
                    if b.next & LAMP != 0 {
                        assert_eq!(next as usize, i);
                        break;
                    }
                    assert!(deep < DEEPEST);
                    at = next as usize + (trail >> deep & 1) as usize;
                    deep += 1;
                }
            }
        }
    }

    #[test]
    fn a_cone_around_two_holds_both() {
        let some = |i: u32| crate::trials::some(i);
        for i in 0..2000 {
            let one = |j: u32| Shine {
                faces: some(j) * some(j + 1) * PI,
                shines: some(j + 2) * PI / 2.0,
                ..Shine::cone(
                    [[0.0; 3]; 2],
                    crate::lights::unit([some(j + 3) - 0.5, some(j + 4) - 0.5, some(j + 5) - 0.5]),
                    0.0,
                    1.0,
                )
            };
            let (a, b) = (one(20 * i), one(20 * i + 10));
            let both = a.and(&b);
            for r in [a, b] {
                let cos: f64 = (0..3).map(|k| r.way[k] * both.way[k]).sum();
                let far = cos.clamp(-1.0, 1.0).acos() + r.faces;
                assert!(far.min(PI) <= both.faces + 1e-6, "{r:?} is not in {both:?}");
                assert!(r.shines <= both.shines);
            }
        }
    }
}
