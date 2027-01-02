// SPDX-License-Identifier: GPL-3.0-or-later
//! A [`Subject`] on the card.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use bytemuck::Zeroable;
use orrastra_field::V3;
use orrastra_geometry::{Dots, LightPicture};
use orrastra_gpu::{BoxTree, Buffer, Card, Memory, Placed, PlacedTree, TriangleTree, Turns};

use crate::lights::{Lamps, aims};
use crate::material::{Beside, GlassShadow, Material, Packed, flags};
use crate::paths::{
    ClearOnCard, FormOnCard, LightPictureOnCard, LightsOnCard, MaterialOnCard, MaterialsOnCard, ObjectOnCard, Page,
    PictureOnCard, ShapesOnCard, SubjectOnCard, ThingOnCard,
};
use crate::plain::{PlainThere, Plains, Wires};
use crate::programs::{Asks, Has};
use crate::recipes::{RecipeThere, Recipes};
use crate::subject::{Form, Kind, Object, Rows, Subject, Thing};
use crate::tables::tables;
use crate::tree::{NONE, Node, Tree};

/// So many bytes at most go to the card in one work.
const BYTES: usize = 32 << 20;
/// Less than this waits there for what comes next, and goes with it.
const LITTLE: usize = 1 << 20;
/// The same for the tree of a page with fewer things.
const FEW: u32 = 1 << 12;

/// The kinds of form as shaders/shapes.slang numbers them.
const RECIPE: u32 = 0;
const TRIANGLES: u32 = 1;
const LINES: u32 = 2;
const DOTS: u32 = 3;
const BALLS: u32 = 4;
const STRANDS: u32 = 5;

/// Everything of a subject the programs look at. Lengths on the card are counted from `middle`.
pub(crate) struct SubjectThere {
    pub told: SubjectOnCard,
    pub middle: [f64; 3],
    pub bytes: u64,
    pub has: Has,
    /// Whether it needs the program for all kinds of lamp, and not only the one for a lone sun.
    pub lamps: bool,
    /// Where chosen lamps send their light: the address, and how many.
    pub aims: (u64, u32),
    /// What is clear among triangles and balls, and whether it can be around the eye.
    clear: Vec<(Thing, Arc<Form>, u32)>,
    /// How thick lines and dots may get before their boxes are too small. None without any.
    wires: Option<Wires>,
    _plain: Vec<Option<PlainThere>>,
    _held: Vec<Buffer>,
    _recipes: Vec<RecipeThere>,
    _trees: Vec<PlacedTree>,
    /// A subject that is put there later may have no use for them.
    _pictures: Vec<Arc<Buffer>>,
    _box: Option<BoxTree>,
}

impl SubjectThere {
    /// Whether it is good for lines this thick.
    pub fn holds(&self, wires: &Wires) -> bool {
        self.wires.is_none_or(|w| w.holds(wires))
    }

    /// What the eye is in, of what a path can't ask by itself: see shaders/inside.slang.
    pub fn around(&self, eye: [f64; 3]) -> [u32; 2] {
        let holds = |(thing, form, _): &&(Thing, Arc<Form>, u32)| {
            let back = undone(&thing.place);
            let p = back.map(|row| (0..3).map(|k| row[k] * (eye[k] - thing.place[k][3])).sum::<f64>() as f32);
            let near = (0..3).all(|k| form.low[k] <= p[k] && p[k] <= form.high[k]);
            near && match &form.kind {
                Kind::Triangles(plain) => plain.holds(p, false),
                Kind::Balls(plain) => plain.holds(p, true),
                _ => false,
            }
        };
        let mut ranks: Vec<u32> = self.clear.iter().filter(holds).map(|(_, _, rank)| *rank).collect();
        ranks.sort_by(|a, b| b.cmp(a));
        ranks.resize(4, 0);
        [ranks[0] | ranks[1] << 16, ranks[2] | ranks[3] << 16]
    }

    /// `recipes`, `plains` and `pictures` have what is already on the card. `most` is how many things a page holds, and `wires` how thick lines may get.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        card: &Arc<Card>,
        turns: &mut Turns,
        recipes: &mut Recipes,
        plains: &mut Plains,
        pictures: &mut Pictures,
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

        let plain = plains.ready(card, turns, &subject.forms)?;
        let written = |form: &Arc<Form>| match &form.kind {
            Kind::Recipe(written) => Some(written.clone()),
            _ => None,
        };
        let written: Vec<_> = subject.forms.iter().filter_map(written).collect();
        let there = recipes.ready(card, turns, &written)?;
        let mut next = there.iter();
        let place = |(form, plain): (&Arc<Form>, &Option<PlainThere>)| {
            let plain = plain.as_ref().map_or(0, |p| p.at);
            let (kind, data) = match &form.kind {
                Kind::Recipe(_) => (RECIPE, next.next().expect("one for each").address),
                Kind::Triangles(_) => (TRIANGLES, plain),
                Kind::Lines(_) => (LINES, plain),
                Kind::Dots(_) => (DOTS, plain),
                Kind::Balls(_) => (BALLS, plain),
                Kind::Strands(_) => (STRANDS, plain),
            };
            FormOnCard {
                low: form.low,
                kind,
                high: form.high,
                hollow: u32::from(!form.kind.is_closed()),
                data,
            }
        };
        let forms: Vec<FormOnCard> = subject.forms.iter().zip(&plain).map(place).collect();
        let trees_of: Vec<Option<Arc<TriangleTree>>> =
            plain.iter().map(|p| p.as_ref().and_then(|p| p.tree.clone())).collect();
        let forms_at = send(turns, bytemuck::cast_slice(&forms))?;

        let ways = Ways::of(subject, middle);
        // what throws bright patterns: not where the shadow of a glass was chosen to be another
        let throws = |thing: &Thing| {
            let material = &subject.materials[thing.material as usize];
            subject.objects.get(thing.object as usize).is_some_and(|o| o.throws)
                && (material.glass_shadow == GlassShadow::Caustic || material.clear().is_none())
        };
        let (mut things, mut boxes, mut placed) = (vec![], vec![], vec![]);
        for (number, thing) in (0..).zip(&subject.things) {
            let form = subject
                .forms
                .get(thing.form as usize)
                .context("a thing without a form")?;
            ensure!(
                (thing.material as usize) < subject.materials.len(),
                "a thing without a material"
            );
            let Some((back, mut least)) = turned_back(&thing.place) else {
                continue; // it is flat or not there at all: nothing to see
            };
            let at = std::array::from_fn(|k| (thing.place[k][3] - middle[k]) as f32);
            let (moves, moments) = ways.thing(number).unwrap_or((0, &[]));
            for place in moments {
                least = least.min((1.0 / longest(place)) as f32);
            }
            things.push(ThingOnCard {
                back,
                at,
                least,
                form: thing.form,
                material: thing.material,
                id: thing.id,
                object: thing.object,
                moves,
                throws: throws(thing).into(),
            });
            if moves != 0 {
                let around = box_of_all(moments, middle, form, &wires);
                boxes.push(around);
                placed.push(rows_of(around));
                continue;
            }
            let (mut around, mut rows) = box_of(&thing.place, middle, form.low, form.high);
            if form.kind.is_thickened() {
                let thick = wires.most(around);
                let wider = back.map(|row| thick * row.iter().map(|x| x * x).sum::<f32>().sqrt());
                let (low, high) = (0..3).fold((form.low, form.high), |(mut low, mut high), k| {
                    (low[k], high[k]) = (low[k] - wider[k], high[k] + wider[k]);
                    (low, high)
                });
                (around, rows) = box_of(&thing.place, middle, low, high);
            }
            if trees_of[thing.form as usize].is_some() {
                rows = counted_from(&thing.place, middle);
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
        // the numbers and formulas of all materials one after the other
        let packed: Vec<_> = subject.materials.iter().map(Material::packed).collect();
        let marched = |t: &&Thing| matches!(subject.forms[t.form as usize].kind, Kind::Recipe(_));
        let by_list = subject.things.iter().filter(|t| !marched(t)).map(|t| t.material);
        let (ranks, clear) = ranks(&subject.materials, &by_list.collect());
        let mut clear_nodes = Tree::pruned(&nodes, |thing| ranks[things[thing as usize].material as usize] > 0);
        let clear_many = clear_nodes.len() as u32;
        clear_nodes.push(nothing);
        let clear_nodes_at = send(turns, bytemuck::cast_slice(&clear_nodes))?;
        let (mut data, mut materials) = (vec![], Vec::with_capacity(packed.len()));
        let all = packed.iter().chain(packed.iter().flat_map(|m| &m.parts));
        pictures.ready(card, turns, all.flat_map(|m| &m.beside))?;
        // the parts of mixed ones come after all that things can name
        let mut next = packed.len() as u32;
        for (i, m) in packed.iter().chain(packed.iter().flat_map(|m| &m.parts)).enumerate() {
            let mut put = |bytes: &[u8]| {
                data.resize(data.len().next_multiple_of(8), 0);
                let at = data.len() as u64;
                data.extend_from_slice(bytes);
                at
            };
            let own: Vec<_> = m.beside.iter().map(|one| pictures.known[&one.key()].told).collect();
            materials.push(MaterialOnCard {
                values: put(bytemuck::cast_slice(&m.values)),
                words: put(bytemuck::cast_slice(&m.words)),
                open: put(bytemuck::cast_slice(&m.open)),
                pictures: put(bytemuck::cast_slice(&own)),
                words_many: m.words.len() as u32,
                open_many: m.open.len() as u32,
                flags: m.flags,
                first: next,
                group: m.group,
                rank: ranks.get(i).copied().unwrap_or(0),
            });
            next += m.parts.len() as u32;
        }
        let data = send(turns, &data)?;
        for m in &mut materials {
            m.values += data;
            m.words += data;
            m.open += data;
            m.pictures += data;
        }
        // whatever object a thing names, there is one
        let many = things
            .iter()
            .map(|t: &ThingOnCard| t.object as usize + 1)
            .max()
            .unwrap_or(1);
        ensure!(
            many <= subject.objects.len().max(1),
            "a thing of an object that isn't there"
        );
        let all = subject.objects.iter().copied().chain([Object::default()]);
        let object = |(number, o): (u32, Object)| object_on_card(&o, middle, ways.object(number));
        let objects: Vec<_> = (0..).zip(all).map(object).collect();
        let all = MaterialsOnCard {
            all: send(turns, bytemuck::cast_slice(&materials))?,
            tables: send(turns, bytemuck::cast_slice(tables().numbers()))?,
            objects: send(turns, bytemuck::cast_slice(&objects))?,
            clear: send(turns, bytemuck::cast_slice(&clear))?,
            straight: packed.iter().any(|m| m.flags & flags::STRAIGHT_SHADOWS != 0).into(),
        };
        let materials_at = send(turns, bytemuck::bytes_of(&all))?;
        // Lists that a program goes through to their end have one more that counts for nothing: Mesa's driver for no card reads the next
        // one before it sees that no ray is left to ask for it.
        let skies = pictures.skies(card, turns, &subject.light_pictures)?;
        let mut lamps = Lamps::new(&subject.lamps, &subject.moves.lamps, middle, &skies);
        if !lamps.fronts.is_empty() {
            lamps.hang(send(turns, bytemuck::cast_slice(&lamps.fronts))?);
        }
        let thrown = things.iter().zip(&tree.order).filter(|(thing, _)| thing.throws != 0);
        let mut aims = aims(&lamps.all, thrown.map(|(_, &i)| boxes[i as usize]).collect());
        let aims_many = aims.len() as u32;
        aims.push(Zeroable::zeroed());
        let aims_at = send(turns, bytemuck::cast_slice(&aims))?;
        let lamps_all = lamps.all.iter().copied().chain([Zeroable::zeroed()]);
        let lamps_all: Vec<_> = lamps_all.chain(lamps.moments.iter().copied()).collect();
        let sun = lamps.strongest_sun();
        let lights = LightsOnCard {
            sun: sun.map_or([0.0, 0.0, 1.0], |s| s.at),
            sun_wide: sun.map_or(1.0, |s| s.half_x),
            sunlight: sun.map_or([0.0; 3], |s| subject.lamps[s.number as usize].light.map(|x| x.max(0.0))),
            lamps_many: lamps.all.len() as u32,
            sky: subject.sky,
            suns_many: lamps.suns,
            lamps: send(turns, bytemuck::cast_slice(&lamps_all))?,
            tree: send(turns, bytemuck::cast_slice(&lamps.tree))?,
            sun_number: sun.map_or(0, |s| s.number),
            seen: lamps.seen(),
            around: lamps.around,
            skies_many: lamps.skies,
        };
        let lights_at = send(turns, bytemuck::bytes_of(&lights))?;

        // the ray hardware's trees, one a page
        let (mut trees, mut pages, mut one_box) = (vec![], vec![], None);
        if card.asks_rays() && !things.is_empty() {
            let mut work = turns
                .begin(Duration::MAX)?
                .context("the graphics card did not finish")?;
            let one = BoxTree::new(card, &mut work)?;
            work.keep()?;
            // as `is_solid` in shaders/material.slang
            let open = flags::OPEN_SHADOWS | flags::HIDDEN_BACK_SHADOWS | flags::STRAIGHT_SHADOWS;
            let solid = |thing: &ThingOnCard| materials[thing.material as usize].flags & open == 0;
            let all: Vec<Placed> = tree
                .pages
                .iter()
                .flat_map(|(run, _)| run.clone().zip(run.clone().map(|i| i - run.start)))
                .map(|(i, number)| {
                    let rows = placed[tree.order[i as usize] as usize];
                    match &trees_of[things[i as usize].form as usize] {
                        // the hardware knows one place for each: what moves is a box that our own code looks into
                        _ if things[i as usize].moves != 0 => Placed::new(rows, number, 0xff, &one),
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
                if run.end - run.start < FEW {
                    work.keep()?;
                } else {
                    work.send()?;
                }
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
        let ways_at = send(turns, bytemuck::cast_slice(&ways.all))?;
        let pages_many = pages.len() as u32;
        pages.push(Page::zeroed());
        let pages_at = send(turns, bytemuck::cast_slice(&pages))?;

        Ok(SubjectThere {
            told: SubjectOnCard {
                shapes: ShapesOnCard {
                    forms: forms_at,
                    things: things_at,
                    nodes: nodes_at,
                    clear_nodes: clear_nodes_at,
                    clear_many,
                    spare: 0,
                    pages: pages_at,
                    pages_many,
                    nodes_many: nodes.len() as u32,
                    ways: ways_at,
                    strands: subject.strands.on_card(),
                    ..Default::default()
                },
                materials: materials_at,
                lights: lights_at,
            },
            middle,
            lamps: !lamps.are_plain() || aims_many > 0,
            aims: (aims_at, aims_many),
            has: Has {
                asks: packed.iter().map(asks).max().unwrap_or_default(),
                pieces: subject.has_pieces(),
                hair: subject.has_strands(),
                glass: clear.len() > 1 || aims_many > 0,
                straight: packed.iter().any(|m| m.flags & flags::STRAIGHT_SHADOWS != 0),
                moves: !subject.moves.is_empty(),
            },
            clear: {
                let all = subject.things.iter().map(|t| {
                    let form = &subject.forms[t.form as usize];
                    (*t, form.clone(), ranks[t.material as usize])
                });
                all.filter(|(_, form, rank)| {
                    *rank > 0 && form.kind.is_closed() && !matches!(form.kind, Kind::Recipe(_))
                })
                .collect()
            },
            bytes: held.iter().map(Buffer::bytes).sum::<u64>() + trees.iter().map(PlacedTree::bytes).sum::<u64>(),
            wires: subject.forms.iter().any(|f| f.kind.is_thickened()).then_some(wires),
            _plain: plain,
            _held: held,
            _recipes: there,
            _trees: trees,
            // of this subject alone: what is held here stays on the card
            _pictures: packed
                .iter()
                .chain(packed.iter().flat_map(|m| &m.parts))
                .flat_map(|m| &m.beside)
                .map(|one| &pictures.known[&one.key()].dots)
                .chain(
                    subject
                        .light_pictures
                        .iter()
                        .flat_map(|sky| &pictures.skies[&place_of(sky)].all),
                )
                .cloned()
                .collect(),
            _box: one_box,
        })
    }
}

/// The rank of each material where clear things reach into each other, 0 for one that is not clear, and what is known of those, by rank.
fn ranks(all: &[Material], by_list: &HashSet<u32>) -> (Vec<u32>, Vec<ClearOnCard>) {
    let clear = all.iter().enumerate();
    let mut clear: Vec<_> = clear.filter_map(|(i, m)| Some((m.priority, m.clear()?, i))).collect();
    clear.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.ior.total_cmp(&b.1.ior)).then(a.2.cmp(&b.2)));
    let mut ranks = vec![0; all.len()];
    let air = ClearOnCard {
        ior: 1.0,
        tint: [1.0; 3],
        ..Default::default()
    };
    let mut known = vec![air];
    // a path keeps 16 bits of each
    let least = clear.len().saturating_sub(0xffff);
    for (_, of, i) in clear.into_iter().skip(least) {
        ranks[i] = known.len() as u32;
        known.push(ClearOnCard {
            material: i as u32,
            ior: of.ior,
            tint: of.tint,
            by_list: by_list.contains(&(i as u32)).into(),
            lost: of.lost,
            leans: of.leans,
            scattered: of.scattered,
            shadow: of.shadow as u32,
            much: of.much,
            splits: of.splits,
        });
    }
    (ranks, known)
}

/// Where all that moves is while the shutter is open, as the card reads it: `placing_at` in shaders/shapes.slang.
struct Ways<'a> {
    all: Vec<[f32; 4]>,
    things: HashMap<u32, (u32, &'a [Rows])>,
    objects: HashMap<u32, (u32, &'a [Rows])>,
}

impl<'a> Ways<'a> {
    fn of(subject: &'a Subject, middle: [f64; 3]) -> Ways<'a> {
        let moves = &subject.moves;
        let mut all = vec![[0.0; 4]]; // at 0 is nothing
        let mut those = |of: &'a [(u32, Vec<Rows>)]| {
            let some = of.iter().filter(|(_, places)| places.len() > 1 && goes_through(places));
            some.map(|(number, places)| {
                let at = all.len() as u32;
                all.push([f32::from_bits(places.len() as u32), 0.0, 1.0, 0.0]);
                all.extend(places.iter().flat_map(|place| counted_from(place, middle)));
                (*number, (at, &places[..]))
            })
            .collect()
        };
        let (mut things, objects): (HashMap<_, _>, _) = (those(&moves.things), those(&moves.objects));
        for (number, [from, to]) in &moves.whiles {
            let Some(thing) = subject.things.get(*number as usize) else {
                continue;
            };
            let (at, _) = *things.entry(*number).or_insert_with(|| {
                let at = all.len() as u32;
                all.push([f32::from_bits(2), 0.0, 0.0, 0.0]);
                all.extend([0, 1].iter().flat_map(|_| counted_from(&thing.place, middle)));
                (at, std::slice::from_ref(&thing.place))
            });
            (all[at as usize][1], all[at as usize][2]) = (*from, *to);
        }
        Ways { all, things, objects }
    }

    fn thing(&self, number: u32) -> Option<(u32, &'a [Rows])> {
        self.things.get(&number).copied()
    }

    fn object(&self, number: u32) -> u32 {
        self.objects.get(&number).map_or(0, |(at, _)| *at)
    }
}

/// Whether it is never flat on its way, nor turned inside out.
fn goes_through(places: &[Rows]) -> bool {
    let much = |m: &Rows| (0..3).map(|k| m[0][k] * across(m, 1, 2)[k]).sum::<f64>();
    places.iter().all(|place| turned_back(place).is_some())
        && places.windows(2).all(|two| {
            let half = std::array::from_fn(|r| std::array::from_fn(|c| 0.5 * (two[0][r][c] + two[1][r][c])));
            let [a, b, c] = [&two[0], &half, &two[1]].map(much);
            // it may shrink, but half a turn in one go comes through nothing
            let least = 1e-6 * a.abs().min(c.abs());
            [b, c].iter().all(|x| x * a.signum() > least)
        })
}

fn counted_from(place: &Rows, middle: [f64; 3]) -> [[f32; 4]; 3] {
    std::array::from_fn(|r| {
        let [x, y, z, at] = place[r];
        [x, y, z, at - middle[r]].map(|x| x as f32)
    })
}

/// The box around a thing at all of these places.
fn box_of_all(places: &[Rows], middle: [f64; 3], form: &Form, wires: &Wires) -> [V3; 2] {
    let boxes = places.iter().map(|place| {
        let (around, _) = box_of(place, middle, form.low, form.high);
        let thick = if form.kind.is_thickened() {
            wires.most(around)
        } else {
            0.0
        };
        [around[0].map(|x| x - thick), around[1].map(|x| x + thick)]
    });
    let both = |a: [V3; 2], b: [V3; 2]| {
        [
            std::array::from_fn(|k| a[0][k].min(b[0][k])),
            std::array::from_fn(|k| a[1][k].max(b[1][k])),
        ]
    };
    boxes.reduce(both).expect("two places at least")
}

/// What brings the box from 0 to 1 to this one.
fn rows_of([low, high]: [V3; 2]) -> [[f32; 4]; 3] {
    std::array::from_fn(|r| {
        let mut row = [0.0, 0.0, 0.0, low[r]];
        row[r] = high[r] - low[r];
        row
    })
}

fn asks(m: &Packed) -> Asks {
    if m.sends {
        Asks::Probes
    } else if !m.words.is_empty() || m.flags & flags::MIXED != 0 {
        Asks::Formulas
    } else {
        Asks::Numbers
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
    put_all(card, turns, all, &to, 0)?;
    Ok(to)
}

/// Into a buffer that is there, from its beginning on.
pub(crate) fn put(card: &Arc<Card>, turns: &mut Turns, what: &[u8], to: &Buffer) -> Result<()> {
    put_all(card, turns, &[what], to, 0)
}

fn put_all(card: &Arc<Card>, turns: &mut Turns, all: &[&[u8]], to: &Buffer, first: u64) -> Result<()> {
    let bytes = all.iter().map(|what| what.len()).sum::<usize>();
    if bytes < LITTLE {
        let mut work = turns
            .begin(Duration::MAX)?
            .context("the graphics card did not finish")?;
        let mut at = first;
        for what in all {
            work.write(what, to, at)?;
            at += what.len() as u64;
        }
        return work.keep();
    }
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
        work.copy(&from, 0, to, first + at as u64, full as u64);
        work.send()?;
        at += full;
    }
    Ok(())
}

/// The pictures of a subject on the card, and the paint that lies on shapes, each once. They stay there for the next subject that has them too.
#[derive(Default)]
pub(crate) struct Pictures {
    /// By where each is kept.
    known: HashMap<usize, PictureThere>,
    /// By [`place_of`].
    skies: HashMap<usize, LightPictureThere>,
}

/// Where a sky's picture is kept.
fn place_of(sky: &Arc<LightPicture>) -> usize {
    Arc::as_ptr(sky).addr()
}

struct LightPictureThere {
    /// Its dots, its chances and what is told of them.
    all: [Arc<Buffer>; 3],
    /// No other can lie in its place as long as it is held.
    _of: Arc<LightPicture>,
}

struct PictureThere {
    told: PictureOnCard,
    dots: Arc<Buffer>,
    /// No other can lie in its place as long as it is held.
    of: Beside,
}

impl Pictures {
    fn ready<'a>(&mut self, card: &Arc<Card>, turns: &mut Turns, all: impl Iterator<Item = &'a Beside>) -> Result<()> {
        let wanted: HashMap<_, _> = all.map(|one| (one.key(), one)).collect();
        let (known, gone): (HashMap<_, _>, HashMap<_, _>) =
            self.known.drain().partition(|(at, _)| wanted.contains_key(at));
        self.known = known;
        // of a coat that only changed somewhat just that is sent
        let mut gone: Vec<PictureThere> = gone.into_values().collect();
        let is_used = |old: &PictureThere| Arc::strong_count(&old.dots) > 1;
        gone.retain(|old| is_used(old) || wanted.values().any(|one| old.can_become(one)));
        for (at, one) in wanted {
            if let Entry::Vacant(new) = self.known.entry(at) {
                let old = gone.iter().position(|old| old.can_become(one));
                new.insert(match old {
                    Some(i) => gone.swap_remove(i).become_this(card, turns, one)?,
                    None => PictureThere::new(card, turns, one)?,
                });
            }
        }
        // what is picked comes alone, and the others of its scene are still shown
        let others = gone.into_iter().filter(is_used);
        self.known.extend(others.map(|old| (old.of.key(), old)));
        Ok(())
    }

    fn skies(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        wanted: &[Arc<LightPicture>],
    ) -> Result<Vec<(Arc<LightPicture>, u64)>> {
        // as in `ready`, what is still shown elsewhere stays
        let is_used = |old: &LightPictureThere| Arc::strong_count(&old.all[2]) > 1;
        self.skies
            .retain(|at, old| is_used(old) || wanted.iter().any(|sky| place_of(sky) == *at));
        let mut all = vec![];
        for sky in wanted {
            if let Entry::Vacant(new) = self.skies.entry(place_of(sky)) {
                let mut send = |what: &[u8]| Ok::<_, anyhow::Error>(Arc::new(sent(card, turns, what)?));
                let dots = send(bytemuck::cast_slice(sky.dots()))?;
                let chances = send(bytemuck::cast_slice(sky.chances()))?;
                let told = LightPictureOnCard {
                    dots: dots.address(),
                    chances: chances.address(),
                    size: sky.size().map(|n| n as u32),
                    cells: sky.cells().map(|n| n as u32),
                    fine: sky.is_fine().into(),
                    spare: 0,
                };
                let told = send(bytemuck::bytes_of(&told))?;
                new.insert(LightPictureThere {
                    all: [dots, chances, told],
                    _of: sky.clone(),
                });
            }
            all.push((sky.clone(), self.skies[&place_of(sky)].all[2].address()));
        }
        Ok(all)
    }

    fn buffers(&self) -> impl Iterator<Item = &Arc<Buffer>> {
        let skies = self.skies.values().flat_map(|sky| &sky.all);
        self.known.values().map(|p| &p.dots).chain(skies)
    }

    pub fn bytes(&self) -> u64 {
        self.buffers().map(|b| b.bytes()).sum()
    }
}

impl PictureThere {
    fn new(card: &Arc<Card>, turns: &mut Turns, one: &Beside) -> Result<PictureThere> {
        let ([wide, high], kind, bytes) = match one {
            Beside::Picture(picture) => {
                let (kind, bytes) = match picture.dots() {
                    Dots::Bytes { all, screen } => (u32::from(*screen), all.as_flattened()),
                    Dots::Reals(all) => (2, bytemuck::cast_slice(all)),
                };
                (picture.size().map(|n| n as u32), kind, bytes)
            }
            Beside::Coat(coat) => {
                // with room for some more strokes
                let bytes = 4 * (coat.many() + coat.many() / 4) as u64;
                let dots = Arc::new(Buffer::new(card, bytes, Memory::Card)?);
                let there = PictureThere {
                    told: PictureOnCard {
                        dots: dots.address(),
                        wide: 0,
                        high: 0,
                        kind: 0,
                        spare: 0,
                    },
                    dots,
                    of: one.clone(),
                };
                there.write(card, turns, &coat.unlike(None))?;
                return Ok(there);
            }
        };
        let dots = sent(card, turns, bytes)?;
        let told = PictureOnCard {
            dots: dots.address(),
            wide,
            high,
            kind,
            spare: 0,
        };
        Ok(PictureThere {
            told,
            dots: Arc::new(dots),
            of: one.clone(),
        })
    }

    /// Whether it is an earlier state of this, with room for what came since.
    fn can_become(&self, one: &Beside) -> bool {
        match (&self.of, one) {
            (Beside::Coat(old), Beside::Coat(new)) => new.goes_on(old) && 4 * new.many() as u64 <= self.dots.bytes(),
            _ => false,
        }
    }

    fn become_this(mut self, card: &Arc<Card>, turns: &mut Turns, one: &Beside) -> Result<PictureThere> {
        if let (Beside::Coat(old), Beside::Coat(new)) = (&self.of, one) {
            self.write(card, turns, &new.unlike(Some(old)))?;
        }
        self.of = one.clone();
        Ok(self)
    }

    /// Each run of words in its place.
    fn write(&self, card: &Arc<Card>, turns: &mut Turns, all: &[(usize, &[u32])]) -> Result<()> {
        // what follows each other goes in one
        for near in all.chunk_by(|(at, words), (next, _)| at + words.len() == *next) {
            let words: Vec<&[u8]> = near.iter().map(|(_, words)| bytemuck::cast_slice(words)).collect();
            put_all(card, turns, &words, &self.dots, 4 * near[0].0 as u64)?;
        }
        Ok(())
    }
}

fn object_on_card(o: &Object, middle: [f64; 3], moves: u32) -> ObjectOnCard {
    // one that is flat has no way back: there every place of the world is at its origin
    let back = undone(&o.place).map(|row| {
        let at = (0..3).map(|k| row[k] * (middle[k] - o.place[k][3])).sum::<f64>();
        [row[0], row[1], row[2], at].map(|x| if x.is_finite() { x as f32 } else { 0.0 })
    });
    ObjectOnCard {
        back,
        rows: o.place.map(|row| row.map(|x| x as f32)),
        low: o.low,
        index: o.index,
        size: std::array::from_fn(|k| o.high[k] - o.low[k]),
        random: o.random,
        color: o.color,
        moves,
        middle: middle.map(|x| x as f32),
    }
}

/// What stands upright on two of its rows.
fn across(m: &Rows, a: usize, b: usize) -> [f64; 3] {
    let (a, b) = (&m[a], &m[b]);
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The turn and stretch back, by rows. Not of numbers for something flat.
pub(crate) fn undone(m: &Rows) -> [[f64; 3]; 3] {
    let columns = [across(m, 1, 2), across(m, 2, 0), across(m, 0, 1)];
    let whole: f64 = (0..3).map(|k| m[0][k] * columns[0][k]).sum();
    std::array::from_fn(|r| std::array::from_fn(|c| columns[c][r] / whole))
}

/// From the world to the form's own space, by rows, and the smallest part of a length that is left on the way.
fn turned_back(m: &Rows) -> Option<([V3; 3], f32)> {
    let back = undone(m);
    let longest = longest(m);
    let holds = |m: &[f64]| m.iter().all(|x| (*x as f32).is_finite());
    let fits = holds(back.as_flattened()) && holds(m.as_flattened()) && longest.is_finite() && longest > 0.0;
    // numbers that differ by more than a card's can hold: too flat to see
    fits.then(|| (back.map(|row| row.map(|x| x as f32)), (1.0 / longest) as f32))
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
