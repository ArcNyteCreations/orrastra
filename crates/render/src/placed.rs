// SPDX-License-Identifier: GPL-3.0-or-later
//! A [`Subject`] on the card.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Cells, Packed, V3};
use orrastra_gpu::{BoxTree, Buffer, Card, Memory, Placed, PlacedTree, Turns};

use crate::material::{Material, flags};
use crate::paths::{
    Field, FormOnCard, LightsOnCard, MaterialOnCard, MaterialsOnCard, Page, ShapesOnCard, SubjectOnCard, ThingOnCard,
};
use crate::plain::{PlainThere, Wires};
use crate::programs::First;
use crate::subject::{Form, Kind, Rows, Subject};
use crate::tables::tables;
use crate::tree::{NONE, Node, Tree};

/// So many bytes at most go to the card in one work, and so many solids are worked out to sort steps into cells.
const BYTES: usize = 32 << 20;
const SOLIDS: u64 = 4 << 20;

/// The kinds of form as shaders/shapes.slang numbers them.
const RECIPE: u32 = 0;
const CONE: u32 = 1;
const TORUS: u32 = 2;
const TRIANGLES: u32 = 3;
const LINES: u32 = 4;
const DOTS: u32 = 5;

/// Everything of a subject the programs look at. Lengths on the card are counted from `middle`.
pub(crate) struct SubjectThere {
    pub told: SubjectOnCard,
    pub middle: [f64; 3],
    pub bytes: u64,
    /// How thick lines and dots may get before their boxes are too small. None without any.
    wires: Option<Wires>,
    _plain: PlainThere,
    _held: Vec<Buffer>,
    _trees: Vec<PlacedTree>,
    _box: Option<BoxTree>,
}

impl SubjectThere {
    /// Whether it is good for lines this thick.
    pub fn holds(&self, wires: &Wires) -> bool {
        self.wires.is_none_or(|w| w.holds(wires))
    }

    /// `most` is how many things a page holds, and `wires` how thick lines may get.
    pub fn new(
        card: &Arc<Card>,
        turns: &mut Turns,
        first: &First,
        subject: &Subject,
        middle: [f64; 3],
        most: usize,
        wires: Wires,
    ) -> Result<SubjectThere> {
        let mut held = vec![];
        let mut send = |turns: &mut Turns, what: &[u8]| -> Result<u64> {
            let to = sent(card, turns, what)?;
            let at = to.address();
            held.push(to);
            Ok(at)
        };

        let plain = PlainThere::new(card, turns, &subject.forms)?;
        // what each other kind needs, all of a kind one after the other: first counted from 0, then from where it came to lie
        let (mut steps, mut fields, mut rounds, mut cells) = (vec![], vec![], vec![], 0);
        let place = |(form, plain): (&Arc<Form>, &u64)| {
            let (kind, data) = match &form.kind {
                Kind::Recipe {
                    steps: own,
                    many,
                    cells: sorted,
                } => {
                    fields.push(Field {
                        steps: steps.len() as u64,
                        cells,
                        low: sorted.low,
                        size: sorted.size,
                        count: sorted.count,
                        many: *many,
                    });
                    steps.extend_from_slice(bytemuck::cast_slice(own));
                    cells += sorted.many() * Cells::BYTES;
                    (RECIPE, fields.len() as u64 - 1)
                }
                Kind::Cone(one) => (CONE, add(&mut rounds, *one)),
                Kind::Torus(one) => (TORUS, add(&mut rounds, *one)),
                Kind::Triangles(_) => (TRIANGLES, *plain),
                Kind::Lines(_) => (LINES, *plain),
                Kind::Dots(_) => (DOTS, *plain),
            };
            FormOnCard {
                low: form.low,
                kind,
                high: form.high,
                spare: 0,
                data,
            }
        };
        let mut forms: Vec<FormOnCard> = subject.forms.iter().zip(&plain.at).map(place).collect();
        let steps = send(turns, &steps)?;
        let room = Buffer::new(card, cells.max(1), Memory::Card)?;
        for field in &mut fields {
            field.steps += steps;
            field.cells += room.address();
        }
        let fields_at = send(turns, bytemuck::cast_slice(&fields))?;
        let rounds_at = send(turns, bytemuck::cast_slice(&rounds))?;
        for form in &mut forms {
            form.data = match form.kind {
                RECIPE => fields_at + form.data * size_of::<Field>() as u64,
                CONE | TORUS => rounds_at + form.data * size_of::<Packed>() as u64,
                _ => form.data,
            };
        }
        let forms_at = send(turns, bytemuck::cast_slice(&forms))?;

        let (mut things, mut boxes, mut placed) = (vec![], vec![], vec![]);
        for thing in &subject.things {
            let form = subject
                .forms
                .get(thing.form as usize)
                .context("a thing without a form")?;
            ensure!(
                (thing.material as usize) < subject.materials.len(),
                "a thing without a material"
            );
            let Some((back, least)) = turned_back(&thing.place) else {
                continue; // it is flat or not there at all: nothing to see
            };
            let at = std::array::from_fn(|k| (thing.place[k][3] - middle[k]) as f32);
            things.push(ThingOnCard {
                back,
                at,
                least,
                form: thing.form,
                material: thing.material,
                id: thing.id,
            });
            let (mut around, mut rows) = box_of(&thing.place, middle, form.low, form.high);
            if form.kind.is_wire() {
                let thick = wires.most(around);
                let wider = back.map(|row| thick * row.iter().map(|x| x * x).sum::<f32>().sqrt());
                let (low, high) = (0..3).fold((form.low, form.high), |(mut low, mut high), k| {
                    (low[k], high[k]) = (low[k] - wider[k], high[k] + wider[k]);
                    (low, high)
                });
                (around, rows) = box_of(&thing.place, middle, low, high);
            }
            if plain.trees[thing.form as usize].is_some() {
                rows = std::array::from_fn(|r| {
                    let [x, y, z, at] = thing.place[r];
                    [x, y, z, at - middle[r]].map(|x| x as f32)
                });
            }
            boxes.push(around);
            placed.push(rows);
        }
        let tree = Tree::new(&boxes, most);
        let things: Vec<_> = tree.order.iter().map(|&i| things[i as usize]).collect();
        let things_at = send(turns, bytemuck::cast_slice(&things))?;
        // with nothing to see there is still a box, which nothing meets
        let nothing = Node {
            low: [f32::MAX; 3],
            past: 1,
            high: [f32::MAX; 3],
            thing: NONE,
        };
        let nodes = if tree.nodes.is_empty() {
            vec![nothing]
        } else {
            tree.nodes
        };
        let nodes_at = send(turns, bytemuck::cast_slice(&nodes))?;
        // the numbers and instructions of all materials one after the other
        let (mut data, mut materials) = (vec![], Vec::with_capacity(subject.materials.len()));
        for m in subject.materials.iter().map(Material::packed) {
            let mut put = |bytes: &[u8]| {
                data.resize(data.len().next_multiple_of(8), 0);
                let at = data.len() as u64;
                data.extend_from_slice(bytes);
                at
            };
            materials.push(MaterialOnCard {
                values: put(bytemuck::cast_slice(&m.values)),
                instructions: put(bytemuck::cast_slice(&m.instructions)),
                open: put(bytemuck::cast_slice(&m.open)),
                values_many: m.values.len() as u32,
                instructions_many: m.instructions.len() as u32,
                open_many: m.open.len() as u32,
                flags: m.flags,
            });
        }
        let data = send(turns, &data)?;
        for m in &mut materials {
            m.values += data;
            m.instructions += data;
            m.open += data;
        }
        let all = MaterialsOnCard {
            all: send(turns, bytemuck::cast_slice(&materials))?,
            tables: send(turns, bytemuck::cast_slice(tables().numbers()))?,
        };
        let materials_at = send(turns, bytemuck::bytes_of(&all))?;
        let lights_at = send(turns, bytemuck::bytes_of(&lights(subject)))?;

        // the ray hardware's trees, one a page
        let (mut trees, mut pages, mut one_box) = (vec![], vec![], None);
        if card.asks_rays() && !things.is_empty() {
            let mut work = turns
                .begin(Duration::MAX)?
                .context("the graphics card did not finish")?;
            let one = BoxTree::new(card, &mut work)?;
            work.send()?;
            // as `is_solid` in shaders/material.slang
            let open = flags::OPEN_SHADOWS | flags::HIDDEN_BACK_SHADOWS;
            let solid = |thing: &ThingOnCard| materials[thing.material as usize].flags & open == 0;
            let all: Vec<Placed> = tree
                .pages
                .iter()
                .flat_map(|(run, _)| run.clone().zip(run.clone().map(|i| i - run.start)))
                .map(|(i, number)| {
                    let rows = placed[tree.order[i as usize] as usize];
                    match &plain.trees[things[i as usize].form as usize] {
                        Some(triangles) => Placed::triangles(rows, number, 0xff, solid(&things[i as usize]), triangles),
                        None => Placed::new(rows, number, 0xff, &one),
                    }
                })
                .collect();
            for (run, _) in &tree.pages {
                let from = sent(
                    card,
                    turns,
                    bytemuck::cast_slice(&all[run.start as usize..run.end as usize]),
                )?;
                let made = PlacedTree::new(card, run.end - run.start)?;
                let mut work = turns
                    .begin(Duration::MAX)?
                    .context("the graphics card did not finish")?;
                made.build(&mut work, &from, run.end - run.start)?;
                work.send()?;
                trees.push(made);
            }
            one_box = Some(one);
        }
        for (i, (run, [low, high])) in tree.pages.iter().enumerate() {
            pages.push(Page {
                low: *low,
                first_thing: run.start,
                high: *high,
                spare: 0,
                tree: trees.get(i).map_or(0, PlacedTree::address),
            });
        }
        let pages_many = pages.len() as u32;
        let pages_at = send(turns, bytemuck::cast_slice(&pages))?;

        // which steps matter in which cell, as many forms in one work as fit
        let solids = |f: &Field| f.count.iter().map(|c| u64::from(*c)).product::<u64>() * u64::from(f.many);
        let mut left = &fields[..];
        while !left.is_empty() {
            let mut much = 0;
            let fit = left.iter().take_while(|f| {
                much += solids(f);
                much <= SOLIDS
            });
            let (now, rest) = left.split_at(fit.count().max(1));
            let mut work = turns
                .begin(Duration::MAX)?
                .context("the graphics card did not finish")?;
            for field in now {
                work.compute(&first.sort, field, field.count.map(|c| c.div_ceil(4)));
            }
            work.send()?;
            left = rest;
        }

        held.push(room);
        Ok(SubjectThere {
            told: SubjectOnCard {
                shapes: ShapesOnCard {
                    forms: forms_at,
                    things: things_at,
                    nodes: nodes_at,
                    pages: pages_at,
                    pages_many,
                    nodes_many: nodes.len() as u32,
                    ..Default::default()
                },
                materials: materials_at,
                lights: lights_at,
            },
            middle,
            bytes: plain.bytes()
                + held.iter().map(Buffer::bytes).sum::<u64>()
                + trees.iter().map(PlacedTree::bytes).sum::<u64>(),
            wires: subject.forms.iter().any(|f| f.kind.is_wire()).then_some(wires),
            _plain: plain,
            _held: held,
            _trees: trees,
            _box: one_box,
        })
    }
}

fn add<T>(all: &mut Vec<T>, one: T) -> u64 {
    all.push(one);
    all.len() as u64 - 1
}

fn lights(subject: &Subject) -> LightsOnCard {
    let sun = subject.sun;
    let half = sun.map_or(1.0, |s| s.wide.max(0.01)).to_radians() / 2.0;
    LightsOnCard {
        sun: sun.map_or([0.0, 0.0, 1.0], |s| unit(s.to)).map(|x| x as f32),
        sun_wide: (2.0 * (half / 2.0).sin().powi(2)) as f32, // 1 - cos, without losing its digits
        sunlight: sun.map_or([0.0; 3], |s| s.light),
        sky: subject.sky,
        ..Default::default()
    }
}

/// A new buffer on the card with these bytes, sent there in pieces.
pub(crate) fn sent(card: &Arc<Card>, turns: &mut Turns, what: &[u8]) -> Result<Buffer> {
    sent_all(card, turns, &[what])
}

/// The same with several, one right after the other.
pub(crate) fn sent_all(card: &Arc<Card>, turns: &mut Turns, all: &[&[u8]]) -> Result<Buffer> {
    let bytes = all.iter().map(|what| what.len()).sum::<usize>();
    let to = Buffer::new(card, bytes.max(4) as u64, Memory::Card)?;
    let mut all = all.iter().filter(|what| !what.is_empty());
    let (mut left, mut at): (&[u8], _) = (&[], 0);
    while at < bytes {
        // as much as fits one work
        let (mut from, mut full) = (Buffer::new(card, BYTES.min(bytes - at) as u64, Memory::Write)?, 0);
        while full < from.bytes() as usize {
            if left.is_empty() {
                left = all.next().expect("all together are so many bytes");
            }
            let (now, rest) = left.split_at(left.len().min(from.bytes() as usize - full));
            from.write(full as u64, now);
            full += now.len();
            left = rest;
        }
        let mut work = turns
            .begin(Duration::MAX)?
            .context("the graphics card did not finish")?;
        work.copy(&from, 0, &to, at as u64, full as u64);
        work.send()?;
        at += full;
    }
    Ok(to)
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if long > 0.0 {
        v.map(|x| x / long)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// From the world to the form's own space, by rows, and the smallest part of a length that is left on the way.
fn turned_back(m: &Rows) -> Option<([V3; 3], f32)> {
    let cross = |a: usize, b: usize| {
        let (a, b) = (&m[a], &m[b]);
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let columns = [cross(1, 2), cross(2, 0), cross(0, 1)];
    let whole: f64 = (0..3).map(|k| m[0][k] * columns[0][k]).sum();
    let back: [[f64; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| columns[c][r] / whole));
    let longest = longest(m);
    let holds = |m: &[f64]| m.iter().all(|x| (*x as f32).is_finite());
    let fits = holds(back.as_flattened()) && holds(m.as_flattened()) && longest.is_finite() && longest > 0.0;
    // numbers that differ by more than a card's can hold: too flat to see
    (fits && whole != 0.0).then(|| (back.map(|row| row.map(|x| x as f32)), (1.0 / longest) as f32))
}

/// How long a length of 1 becomes at most: the root of the largest number that `m` times its own turn leaves a way as it is by.
fn longest(m: &Rows) -> f64 {
    let s = |a: usize, b: usize| (0..3).map(|r| m[r][a] * m[r][b]).sum::<f64>();
    let (a, b, c, d, e, f) = (s(0, 0), s(1, 1), s(2, 2), s(0, 1), s(0, 2), s(1, 2));
    let mean = (a + b + c) / 3.0;
    let p =
        (((a - mean).powi(2) + (b - mean).powi(2) + (c - mean).powi(2) + 2.0 * (d * d + e * e + f * f)) / 6.0).sqrt();
    if p <= mean * 1e-12 {
        return mean.sqrt();
    }
    let (x, y, z) = ((a - mean) / p, (b - mean) / p, (c - mean) / p);
    let (d, e, f) = (d / p, e / p, f / p);
    let half = (x * (y * z - f * f) - d * (d * z - f * e) + e * (d * f - y * e)) / 2.0;
    (mean + 2.0 * p * (half.clamp(-1.0, 1.0).acos() / 3.0).cos()).sqrt()
}

/// The box around a thing in the world, and the rows that bring the box from 0 to 1 around it. Both a hair larger than it is, so that
/// nothing on its sides is lost in the last digit.
fn box_of(m: &Rows, middle: [f64; 3], low: V3, high: V3) -> ([V3; 2], [[f32; 4]; 3]) {
    let size: [f64; 3] = std::array::from_fn(|k| f64::from(high[k]) - f64::from(low[k]));
    let more = size.iter().fold(0.0, |a: f64, b| a.max(*b)) * 1e-5 + 1e-3;
    // the card rounds by how far away it is from the middle, whatever its own size
    let away = (0..3).map(|r| (m[r][3] - middle[r]).abs()).fold(64.0, f64::max) * 1e-6;
    let long = |k: usize| (0..3).map(|r| m[r][k] * m[r][k]).sum::<f64>().sqrt();
    let more: [f64; 3] = std::array::from_fn(|k| more + away / long(k));
    let low: [f64; 3] = std::array::from_fn(|k| f64::from(low[k]) - more[k]);
    let size: [f64; 3] = std::array::from_fn(|k| size[k] + 2.0 * more[k]);
    let rows: [[f64; 4]; 3] = std::array::from_fn(|r| {
        let start = (0..3).map(|k| m[r][k] * low[k]).sum::<f64>() + m[r][3] - middle[r];
        [m[r][0] * size[0], m[r][1] * size[1], m[r][2] * size[2], start]
    });
    let around = |side: f64| -> V3 {
        std::array::from_fn(|r| {
            let end = rows[r][3] + (0..3).map(|k| (rows[r][k] * side).max(0.0)).sum::<f64>() * side;
            let hair = end.abs() * 1e-6;
            (end + side * hair) as f32
        })
    };
    ([around(-1.0), around(1.0)], rows.map(|row| row.map(|x| x as f32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_turned_back_and_its_box_holds_it() {
        let m = [[0.0, -2.0, 0.0, 10.0], [0.5, 0.0, 0.0, -3.0], [0.0, 0.0, 3.0, 1.0]];
        let (back, least) = turned_back(&m).unwrap();
        assert!((least - 1.0 / 3.0).abs() < 1e-6);
        // the world's x is minus twice the form's y
        assert_eq!(back[1], [-0.5, 0.0, 0.0]);
        assert!(turned_back(&[[1.0, 0.0, 0.0, 0.0], [2.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]).is_none());
        // it stands nowhere: left out, like a flat one, before it spoils the boxes of the others
        assert!(turned_back(&[[1.0, 0.0, 0.0, f64::NAN], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]).is_none());
        let ([low, high], _) = box_of(&m, [0.0; 3], [-1.0, -1.0, 0.0], [1.0, 2.0, 1.0]);
        for (got, wants) in low
            .iter()
            .zip([6.0, -3.5, 1.0])
            .chain(high.iter().zip([12.0, -2.5, 4.0]))
        {
            assert!((got - wants).abs() < 0.01, "{low:?} {high:?}");
        }
    }
}
