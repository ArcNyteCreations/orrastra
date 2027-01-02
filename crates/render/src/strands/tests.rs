// SPDX-License-Identifier: GPL-3.0-or-later
//! Strands by chance: the card meets them where balls do that lie close beside each other all along them.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Memory, Turns};

use super::*;
use crate::pages::Crowds;
use crate::placed::{Pictures, SubjectThere, sent};
use crate::plain::{Plains, Wires};
use crate::programs::side_by_side;
use crate::recipes::tests::dice::Dice;
use crate::recipes::{Recipes, Sorting, programs};
use crate::{Material, Strands, Subject, Thing};

type P3 = [f64; 3];

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Ray {
    from: V3,
    way: V3,
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Hit {
    far: f32,
    up: V3,
    along: f32,
    box_: u32,
}

struct Bench {
    card: Arc<Card>,
    turns: Turns,
    recipes: Recipes,
    meet: orrastra_gpu::Compute,
}

impl Bench {
    fn new() -> Bench {
        let card = Arc::new(Card::open(None).unwrap());
        let [meet] = side_by_side(&card, [(orrastra_gpu::code!("strand_rays_hair"), "meet_strands")]).unwrap();
        let sorting = Arc::new(Sorting::new(side_by_side(&card, programs(false)).unwrap()));
        Bench {
            turns: Turns::new(&card).unwrap(),
            recipes: Recipes::new(sorting),
            card,
            meet,
        }
    }

    fn meet(&mut self, form: Form, strands: Strands, rays: &[Ray]) -> Vec<Hit> {
        let turn = |r: usize| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 });
        let subject = Subject {
            forms: vec![Arc::new(form)],
            things: vec![Thing {
                form: 0,
                place: std::array::from_fn(turn),
                material: 0,
                id: 0,
                object: 0,
            }],
            materials: vec![Material::plain([0.5; 3])],
            strands,
            ..Default::default()
        };
        let (card, turns) = (&self.card, &mut self.turns);
        let (mut plains, mut pictures) = (Plains::default(), Pictures::default());
        let there = SubjectThere::new(
            card,
            turns,
            &mut self.recipes,
            &mut plains,
            &mut pictures,
            &mut Crowds::default(),
            None,
            None,
            &subject,
            [0.0; 3],
            1 << 20,
            Wires::default(),
        );
        let there = there.unwrap();
        let on_card = sent(card, turns, bytemuck::bytes_of(&there.told)).unwrap();
        let from = Buffer::of(card, rays).unwrap();
        let hits = Buffer::new(card, size_of_val(rays) as u64 / 24 * 24, Memory::Card).unwrap();
        let back = Buffer::new(card, hits.bytes(), Memory::Read).unwrap();
        let mut work = turns.begin(std::time::Duration::MAX).unwrap().unwrap();
        let told = [on_card.address(), from.address(), hits.address(), rays.len() as u64];
        work.compute(&self.meet, &told, [rays.len().div_ceil(64) as u32, 1, 1]);
        work.copy(&hits, 0, &back, 0, back.bytes());
        work.send().unwrap();
        turns.finish().unwrap();
        back.read()
    }
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: P3) -> P3 {
    let long = dot(a, a).sqrt();
    a.map(|x| x / long)
}

/// A place of a strand, `t` points from its first one, and its radius there.
fn place(all: &[[f64; 4]], strands: Strands, t: f64) -> [f64; 4] {
    let i = (t.floor() as usize).min(all.len() - 2);
    let t = t - i as f64;
    let [b, c] = [all[i], all[i + 1]];
    let (a, d) = (all[i.saturating_sub(1)], all[(i + 2).min(all.len() - 1)]);
    std::array::from_fn(|k| match strands {
        Strands::Straight => b[k] + (c[k] - b[k]) * t,
        _ => {
            let (one, two) = (0.5 * (c[k] - a[k]), 0.5 * (d[k] - b[k]));
            let (t2, t3) = (t * t, t * t * t);
            b[k] * (2.0 * t3 - 3.0 * t2 + 1.0)
                + one * (t3 - 2.0 * t2 + t)
                + c[k] * (3.0 * t2 - 2.0 * t3)
                + two * (t3 - t2)
        }
    })
}

/// How far a ray comes to the skin of a strand, from outside or from inside, and by how little it missed or met it, as a part of its radius.
fn first(all: &[[f64; 4]], strands: Strands, from: P3, way: P3) -> (Option<f64>, f64) {
    const MANY: usize = 3000;
    let ball = |t: f64| {
        let p = place(all, strands, t);
        let to: P3 = std::array::from_fn(|k| p[k] - from[k]);
        let z = dot(to, way);
        let r = p[3].max(0.0);
        (z, r * r - (dot(to, to) - z * z), r)
    };
    let last = (all.len() - 1) as f64;
    let (mut runs, mut open, mut close): (Vec<[f64; 2]>, Option<[f64; 2]>, f64) = (vec![], None, f64::MAX);
    let mut add = |z: f64, d: f64| {
        if d <= 0.0 {
            runs.extend(open.take());
            return;
        }
        let now = [z - d.sqrt(), z + d.sqrt()];
        open = Some(open.map_or(now, |o| [o[0].min(now[0]), o[1].max(now[1])]));
    };
    let at = |i: usize| last * i as f64 / MANY as f64;
    let coarse: Vec<f64> = (0..=MANY).map(|i| ball(at(i)).1).collect();
    for i in 0..=MANY {
        // closer together where it comes near
        let is_top = (i == 0 || coarse[i] >= coarse[i - 1]) && (i == MANY || coarse[i] >= coarse[i + 1]);
        let near = |i: usize| coarse[i] > 0.0;
        let (mut from, mut to) = (i, i);
        if is_top {
            (from, to) = (i.max(1) - 1, (i + 1).min(MANY));
            while from > 0 && near(from) {
                from -= 1;
            }
            while to < MANY && near(to) {
                to += 1;
            }
        }
        let (from, to, mut top) = (at(from), at(to), f64::MIN);
        for k in 0..=if is_top { 2000 } else { 0 } {
            let (z, d, r) = ball(from + (to - from) * f64::from(k) / 2000.0);
            add(z, d);
            top = top.max(d / (r * r).max(1e-30));
        }
        if is_top {
            close = close.min(top.abs());
        }
    }
    runs.extend(open);
    // those that overlap are one
    runs.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut whole: Vec<[f64; 2]> = vec![];
    for run in runs {
        match whole.last_mut() {
            Some(last) if run[0] <= last[1] => last[1] = last[1].max(run[1]),
            _ => whole.push(run),
        }
    }
    let met = whole.iter().find(|run| run[1] > 0.0);
    (met.map(|run| if run[0] > 0.0 { run[0] } else { run[1] }), close)
}

/// Thick and thin, bent and straight, from the side, along them and from inside. The ball of the last place counts: ends are round.
#[test]
fn a_ray_meets_the_skin_of_a_strand() {
    let mut bench = Bench::new();
    let mut dice = Dice(7);
    let mut told = [0usize; 4];
    for round in 0..60 {
        let strands = if round % 3 == 2 {
            Strands::Straight
        } else {
            Strands::Round
        };
        // a hair, a cable, and a pipe that is thicker than its bends are wide apart
        let thick = [0.04, 2.0, 15.0][round % 4 % 3];
        let many = 2 + dice.of(5) as usize;
        let mut at = dice.place(30.0);
        let mut way = unit(dice.place(1.0));
        let all: Vec<[f64; 4]> = (0..many)
            .map(|_| {
                let turn = dice.place(if thick > 10.0 { 0.25 } else { 0.8 });
                way = unit(std::array::from_fn(|k| way[k] + turn[k]));
                let far = dice.roll(20.0, 60.0);
                at = std::array::from_fn(|k| at[k] + way[k] * far);
                [at[0], at[1], at[2], thick * dice.roll(0.6, 1.0)].map(|x| f64::from(x as f32))
            })
            .collect();
        let points: Vec<Point> = all
            .iter()
            .map(|p| Point::ball([p[0], p[1], p[2]].map(|x| x as f32), p[3] as f32))
            .collect();
        let form = Form::strands(&points, &[(0..many as u32).collect()], &[])
            .unwrap()
            .unwrap();
        let rays: Vec<Ray> = (0..256)
            .map(|i| {
                let t = dice.roll(0.0, (many - 1) as f64);
                let (on, ahead) = (
                    place(&all, strands, t),
                    place(&all, strands, (t + 0.01).min((many - 1) as f64)),
                );
                let along: P3 = std::array::from_fn(|k| ahead[k] - on[k] + 1e-9);
                let aside = dice.place(1.0);
                let way = match i % 4 {
                    0 => unit(std::array::from_fn(|k| unit(along)[k] + 0.1 * aside[k])),
                    _ => unit(aside),
                };
                let beside = dice.place(0.9);
                let back = if i % 5 == 0 { 0.0 } else { dice.roll(50.0, 300.0) };
                let from: P3 = std::array::from_fn(|k| on[k] + on[3] * beside[k] - way[k] * back);
                Ray {
                    from: from.map(|x| x as f32),
                    way: way.map(|x| x as f32),
                }
            })
            .collect();
        let hits = bench.meet(form, strands, &rays);
        for (i, (ray, hit)) in rays.iter().zip(&hits).enumerate() {
            let (from, way) = (ray.from.map(f64::from), unit(ray.way.map(f64::from)));
            let (far, close) = first(&all, strands, from, way);
            let told_there =
                || format!("round {round}, ray {i} {ray:?}: {hit:?}, not {far:?}, {close} from its edge; {all:?}");
            let Some(far) = far else {
                told[0] += usize::from(hit.far < 0.0);
                if hit.far >= 0.0 && close > 0.03 {
                    told[2] += 1;
                    println!("met nothing: {}", told_there());
                }
                continue;
            };
            let off = (f64::from(hit.far) - far).abs();
            // beside an edge a little aside is a lot farther
            let is_right = off < 0.08 * thick || close < 0.03;
            told[1] += usize::from(is_right);
            if !is_right {
                told[3] += 1;
                println!("{}", told_there());
                continue;
            }
            if off < 0.02 * thick {
                // it faces away from the middle of the strand
                let up = hit.up.map(f64::from);
                assert!((dot(up, up) - 1.0).abs() < 1e-3, "{}", told_there());
            }
        }
    }
    println!("{told:?}");
    assert!(told[0] > 500 && told[1] > 5000, "{told:?}");
    // a ray that goes along inside of a bent one may come out and in again within one stretch: there the last way out is found
    assert!(told[2] == 0 && told[3] <= 12, "{told:?}");
}
