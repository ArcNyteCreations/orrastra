// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair, fur and tubes: curves with a radius of their own at each point. shaders/strands.slang is the other half.

use anyhow::{Result, ensure};
use orrastra_field::{Tree, V3};

use crate::plain::{Plain, Point, boxes_of, stand_ins};
use crate::subject::{Form, Kind};

/// Between two points a strand turns no farther than this in one stretch, in radians: then there is one place on it that is nearest to a ray
/// from the side.
const TURN: f32 = 0.7;
/// Nor does it go aslant through a box that is so many times as wide as itself, in no more stretches than these.
const ASLANT: f32 = 12.0;
const STRETCHES: f32 = 4.0;

/// Where it is, and its radius there.
type Place = [f32; 4];

/// A curve between two points, by the four places that hold it.
#[derive(Clone, Copy)]
struct Span([Place; 4]);

fn mix(a: Place, b: Place, t: f32) -> Place {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

impl Span {
    /// Smooth, as Blender goes through points: by the two beside them.
    fn smooth([a, b, c, d]: [Place; 4]) -> Span {
        let toward = |from: Place, x: Place, y: Place| std::array::from_fn(|k| from[k] + (y[k] - x[k]) / 6.0);
        Span([b, toward(b, a, c), toward(c, d, b), c])
    }

    /// What is before a place of it, and what is after.
    fn cut(&self, t: f32) -> [Span; 2] {
        let [a, b, c, d] = self.0;
        let (ab, bc, cd) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
        let middle = mix(abc, bcd, t);
        [Span([a, ab, abc, middle]), Span([middle, bcd, cd, d])]
    }

    fn part(&self, i: u32, of: u32) -> Span {
        let [from, to] = [i, i + 1].map(|i| i as f32 / of as f32);
        let whole = self.cut(to)[0];
        if i == 0 { whole } else { whole.cut(from / to)[1] }
    }

    /// The box around it, as wide as it is: each place of it lies between the four, with its radius.
    fn around(&self) -> [V3; 2] {
        self.0.iter().fold([[f32::MAX; 3], [f32::MIN; 3]], |[low, high], p| {
            let wide = p[3].max(0.0);
            [
                std::array::from_fn(|k| low[k].min(p[k] - wide)),
                std::array::from_fn(|k| high[k].max(p[k] + wide)),
            ]
        })
    }

    /// How far it turns on its way, at the most.
    fn turns(&self) -> f32 {
        let way = |i: usize| -> V3 { std::array::from_fn(|k| self.0[i + 1][k] - self.0[i][k]) };
        let long = |v: V3| v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let whole = (0..3).map(|i| long(way(i))).sum::<f32>();
        let ways: Vec<V3> = (0..3).map(way).filter(|w| long(*w) > 1e-6 * whole).collect();
        let angle = |two: &[V3]| {
            let along: f32 = (0..3).map(|k| two[0][k] * two[1][k]).sum();
            (along / (long(two[0]) * long(two[1]))).clamp(-1.0, 1.0).acos()
        };
        ways.windows(2).map(angle).sum()
    }

    /// In how many stretches it is best met.
    fn stretches(&self) -> u32 {
        let [low, high] = self.around();
        let mut wide: V3 = std::array::from_fn(|k| high[k] - low[k]);
        wide.sort_by(f32::total_cmp);
        let radius = self.0.iter().fold(0.0, |most: f32, p| most.max(p[3]));
        let aslant = (wide[1] / (ASLANT * radius).max(f32::MIN_POSITIVE)).clamp(1.0, STRETCHES);
        (self.turns() / TURN).max(aslant).ceil().clamp(1.0, 64.0) as u32
    }
}

impl Form {
    /// Strands, each through these points one after the other. `points`: where, and how wide from its middle ([`Point::ball`]). `columns`:
    /// what a material reads, three numbers for each point of each strand, one strand after the other. `None` when there is nothing of them.
    pub fn strands(points: &[Point], strands: &[Vec<u32>], columns: &[Vec<V3>]) -> Result<Option<Form>> {
        let many: usize = strands.iter().map(Vec::len).sum();
        ensure!(
            columns.iter().all(|c| c.len() == many),
            "a column has another number of points"
        );
        ensure!(
            strands.iter().flatten().all(|p| (*p as usize) < points.len()),
            "a strand goes through a point that isn't there"
        );
        let place = |p: u32| {
            let p = &points[p as usize];
            let [x, y, z] = p.at;
            [x, y, z, p.radius()]
        };
        // the points of each stretch with which one it is, the first of its two in the columns, and the box around it
        let (mut stretches, mut firsts, mut boxes, mut first) = (vec![], vec![], vec![], 0);
        for strand in strands {
            for i in 1..strand.len() {
                let at = |k: usize| strand[k.min(strand.len() - 1)];
                let around = [at((i - 1).saturating_sub(1)), at(i - 1), at(i), at(i + 1)];
                let all = around.map(place);
                let (span, straight) = (Span::smooth(all), [all[1], all[2]]);
                let many = span.stretches();
                for k in 0..many {
                    let [a, b, c, d] = around;
                    stretches.push([a, b, c, d, k | many << 16]);
                    firsts.push(first + i - 1);
                    // drawn straight from point to point it has to have room, too
                    let ends = [k, k + 1].map(|k| mix(straight[0], straight[1], k as f32 / many as f32));
                    let [one, two] = [
                        span.part(k, many).around(),
                        Span([ends[0], ends[0], ends[1], ends[1]]).around(),
                    ];
                    let box_ = [
                        std::array::from_fn(|k| one[0][k].min(two[0][k])),
                        std::array::from_fn(|k| one[1][k].max(two[1][k])),
                    ];
                    // what is rounded on the card is still in it
                    let more = (0..3)
                        .map(|k| box_[0][k].abs().max(box_[1][k].abs()))
                        .fold(0.0, f32::max)
                        * 1e-6;
                    boxes.push([box_[0].map(|x: f32| x - more), box_[1].map(|x: f32| x + more)]);
                }
            }
            first += strand.len();
        }
        ensure!(stretches.len() < 1 << 29, "it is too much for one form");
        let tree = Tree::new(&boxes, &|| Ok(()))?;
        let Some((mut inside, [low, high])) = boxes_of(&tree) else {
            return Ok(None);
        };
        let order = || tree.items().iter().map(|i| *i as usize);
        let corners: Vec<u32> = order().flat_map(|i| stretches[i]).collect();
        // seen from so far away that they are drawn thicker than they are, one stands for what lies closer
        let lines: Vec<([V3; 2], f32)> = order()
            .map(|i| {
                let [a, b, c, d, of] = stretches[i];
                let span = Span::smooth([a, b, c, d].map(place)).part(of & 0xffff, of >> 16);
                let at = |k: usize| -> V3 { std::array::from_fn(|i| span.0[k][i]) };
                let ends = [at(0), at(3)];
                let off = (0..4).map(|k| crate::plain::off_line(at(k), ends) + span.0[k][3].max(0.0));
                (ends, off.fold(0.0, f32::max))
            })
            .collect();
        stand_ins(&tree, &mut inside, |i| lines[i as usize]);
        let rows = order().flat_map(|i| [firsts[i], firsts[i] + 1]);
        let columns_there = rows.flat_map(|at| columns.iter().map(move |c| c[at]));
        Ok(Some(Form {
            shape: None,
            kind: Kind::Strands(Plain {
                points: points.into(),
                corners: corners.into(),
                boxes: inside.into(),
                columns: columns_there.collect(),
                told: 2 * stretches.len() as u32,
                closed: false,
            }),
            low,
            high,
        }))
    }
}

#[cfg(test)]
mod tests;
