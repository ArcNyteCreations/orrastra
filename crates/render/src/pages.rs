// SPDX-License-Identifier: GPL-3.0-or-later
//! Things in pages on the card, and crowds, whose pages stay there as they are wherever the crowd stands.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use orrastra_field::V3;
use orrastra_gpu::{BoxTree, Buffer, Card, Placed, PlacedTree, TriangleTree, Turns};

use crate::paths::{FormOnCard, Page, ThingOnCard};
use crate::placed::{box_of, box_of_all, counted_from, longest, rows_of, sent, turned_back};
use crate::plain::PlainThere;
use crate::recipes::RecipeThere;
use crate::subject::{Crowd, CrowdPlaced, Form, Kind, Rows, Thing};
use crate::tree::{NONE, Node, Tree};

/// The tree of a page with fewer things waits on the card for what comes next, and goes with it.
const FEW: usize = 1 << 12;

/// The kinds of form as shaders/shapes.slang numbers them.
const RECIPE: u32 = 0;
const TRIANGLES: u32 = 1;
const LINES: u32 = 2;
const DOTS: u32 = 3;
const BALLS: u32 = 4;
const STRANDS: u32 = 5;

/// The number of a thing among all has that of its page above so many bits: see shaders/shapes.slang.
pub(crate) const IN_PAGE: u32 = 22;

/// Where a form is on the card.
#[derive(Clone)]
pub(crate) struct FormThere {
    /// Of its record.
    at: u64,
    /// Of one that is triangles, for the ray hardware.
    tree: Option<Arc<TriangleTree>>,
    pub low: V3,
    pub high: V3,
    /// Never thinner than some pixels, so how thick it is depends on where the eye is.
    pub is_thickened: bool,
}

/// Forms on the card.
pub(crate) struct FormsThere {
    pub all: Vec<FormThere>,
    records: Buffer,
    _plain: Vec<Option<PlainThere>>,
    _recipes: Vec<RecipeThere>,
}

impl FormsThere {
    /// `plain` has one for each form, and `recipes` one for each that is a recipe.
    pub fn new(
        card: &Arc<Card>,
        turns: &mut Turns,
        forms: &[Arc<Form>],
        plain: Vec<Option<PlainThere>>,
        recipes: Vec<RecipeThere>,
    ) -> Result<FormsThere> {
        let mut next = recipes.iter();
        let record = |(form, plain): (&Arc<Form>, &Option<PlainThere>)| {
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
        let records: Vec<FormOnCard> = forms.iter().zip(&plain).map(record).collect();
        let records = sent(card, turns, bytemuck::cast_slice(&records))?;
        let there = |(i, (form, plain)): (usize, (&Arc<Form>, &Option<PlainThere>))| FormThere {
            at: records.address() + (i * size_of::<FormOnCard>()) as u64,
            tree: plain.as_ref().and_then(|p| p.tree.clone()),
            low: form.low,
            high: form.high,
            is_thickened: form.kind.is_thickened(),
        };
        Ok(FormsThere {
            all: forms.iter().zip(&plain).enumerate().map(there).collect(),
            records,
            _plain: plain,
            _recipes: recipes,
        })
    }

    /// The forms, and apart from them what they share. Whoever lets go of a form then gives back its tree, which is the larger part of it.
    pub fn apart(mut self) -> (Vec<FormThere>, FormsThere) {
        self._plain.iter_mut().flatten().for_each(|plain| plain.tree = None);
        (std::mem::take(&mut self.all), self)
    }

    pub fn bytes(&self) -> u64 {
        self.records.bytes()
    }
}

/// What [`Standing::add`] gets for a thing that doesn't move.
pub(crate) const STILL: (u32, &[Rows]) = (0, &[]);

/// Things as the card has them, counted from `middle`, before they are in pages.
pub(crate) struct Standing<'a> {
    pub things: Vec<ThingOnCard>,
    forms: &'a [FormThere],
    middle: [f64; 3],
    /// How thick lines and dots get at most in a box.
    thick: &'a dyn Fn([V3; 2]) -> f32,
    boxes: Vec<[V3; 2]>,
    /// For the ray hardware: the rows that bring the box from 0 to 1 around it, or triangles to where they are.
    rows: Vec<[[f32; 4]; 3]>,
    trees: Vec<Option<&'a TriangleTree>>,
}

impl<'a> Standing<'a> {
    pub fn new(forms: &'a [FormThere], middle: [f64; 3], thick: &'a dyn Fn([V3; 2]) -> f32) -> Standing<'a> {
        Standing {
            things: vec![],
            forms,
            middle,
            thick,
            boxes: vec![],
            rows: vec![],
            trees: vec![],
        }
    }

    /// `moves`: where its places lie in the list of all ways while the shutter is open, and those places.
    /// `throws`: it makes bright patterns of light.
    pub fn add(&mut self, thing: &Thing, (moves, moments): (u32, &[Rows]), throws: bool) -> Result<()> {
        let form = self.forms.get(thing.form as usize).context("a thing without a form")?;
        let Some((back, mut least)) = turned_back(&thing.place) else {
            return Ok(()); // it is flat or not there at all: nothing to see
        };
        for place in moments {
            least = least.min((1.0 / longest(place)) as f32);
        }
        let middle = self.middle;
        self.things.push(ThingOnCard {
            back,
            at: std::array::from_fn(|k| (thing.place[k][3] - middle[k]) as f32),
            least,
            form: form.at,
            material: thing.material,
            id: thing.id,
            object: thing.object,
            moves,
            throws: throws.into(),
        });
        if moves != 0 {
            // the hardware knows one place for each: what moves is a box that our own code looks into
            let around = box_of_all(moments, middle, form, self.thick);
            self.boxes.push(around);
            self.rows.push(rows_of(around));
            self.trees.push(None);
            return Ok(());
        }
        let (mut around, mut rows) = box_of(&thing.place, middle, form.low, form.high);
        if form.is_thickened {
            let thick = (self.thick)(around);
            let wider = back.map(|row| thick * row.iter().map(|x| x * x).sum::<f32>().sqrt());
            let (low, high) = (0..3).fold((form.low, form.high), |(mut low, mut high), k| {
                (low[k], high[k]) = (low[k] - wider[k], high[k] + wider[k]);
                (low, high)
            });
            (around, rows) = box_of(&thing.place, middle, low, high);
        }
        if form.tree.is_some() {
            rows = counted_from(&thing.place, middle);
        }
        self.boxes.push(around);
        self.rows.push(rows);
        self.trees.push(form.tree.as_deref());
        Ok(())
    }

    /// The boxes of all that makes bright patterns.
    pub fn thrown(&self) -> Vec<[V3; 2]> {
        let all = self.things.iter().zip(&self.boxes);
        all.filter(|(thing, _)| thing.throws != 0)
            .map(|(_, around)| *around)
            .collect()
    }
}

/// Pages on the card.
pub(crate) struct PagesThere {
    /// Counted from where their things are.
    pub all: Vec<Page>,
    /// The boxes of what is clear, those of one page after the other, with things by their numbers among all: `clear_nodes` in shapes.slang.
    pub clear: Vec<Node>,
    /// For each object the first and the last node that has a thing of it: see `Object` in records.slang.
    pub reach: HashMap<u32, [u32; 2]>,
    held: [Buffer; 2],
    trees: Vec<PlacedTree>,
    _box: Option<BoxTree>,
}

impl PagesThere {
    /// Of no more than `most` things each. `is_solid`: whether nothing gets through what is made of this material, and `is_clear`:
    /// whether a path can be inside of it.
    pub fn new(
        card: &Arc<Card>,
        turns: &mut Turns,
        standing: Standing,
        most: usize,
        is_solid: &dyn Fn(u32) -> bool,
        is_clear: &dyn Fn(u32) -> bool,
    ) -> Result<PagesThere> {
        let tree = Tree::new(&standing.boxes, most);
        let order = || tree.order.iter().map(|i| *i as usize);
        let things: Vec<_> = order().map(|i| standing.things[i]).collect();
        let held = [
            sent(card, turns, bytemuck::cast_slice(&things))?,
            sent(card, turns, bytemuck::cast_slice(&tree.nodes))?,
        ];
        let mut reach = HashMap::new();
        for (page, run) in (0..).zip(&tree.pages) {
            let nodes = (page << IN_PAGE..).zip(&tree.nodes[run.nodes.clone()]);
            for (at, node) in nodes.filter(|(_, node)| node.thing != NONE) {
                let object = things[run.things.start + node.thing as usize].object;
                reach.entry(object).or_insert([at, at])[1] = at;
            }
        }
        let mut clear = vec![];
        if things.iter().any(|thing| is_clear(thing.material)) {
            for (page, run) in (0..).zip(&tree.pages) {
                let those = &things[run.things.clone()];
                let of = Tree::pruned(&tree.nodes[run.nodes.clone()], |i| is_clear(those[i as usize].material));
                let first = clear.len() as u32;
                clear.extend(of.into_iter().map(|node| Node {
                    past: node.past + first,
                    thing: if node.thing == NONE {
                        NONE
                    } else {
                        node.thing | page << IN_PAGE
                    },
                    ..node
                }));
            }
        }
        let mut all: Vec<Page> = tree
            .pages
            .iter()
            .map(|run| Page {
                low: run.around[0],
                high: run.around[1],
                nodes_many: run.nodes.len() as u32,
                things: held[0].address() + (run.things.start * size_of::<ThingOnCard>()) as u64,
                nodes: held[1].address() + (run.nodes.start * size_of::<Node>()) as u64,
                least: 1.0,
                ..Page::default()
            })
            .collect();
        let (mut trees, mut one_box) = (vec![], None);
        if card.asks_rays() && !things.is_empty() {
            let mut work = turns
                .begin(Duration::MAX)?
                .context("the graphics card did not finish")?;
            let one = BoxTree::new(card, &mut work)?;
            work.keep()?;
            for (page, run) in all.iter_mut().zip(&tree.pages) {
                let those = tree.order[run.things.clone()].iter().map(|i| *i as usize);
                let placed = (0..).zip(those).map(|(number, i)| {
                    let (rows, solid) = (standing.rows[i], is_solid(standing.things[i].material));
                    match standing.trees[i] {
                        Some(triangles) => Placed::triangles(rows, number, 0xff, solid, triangles),
                        None => Placed::new(rows, number, 0xff, &one),
                    }
                });
                let many = run.things.len();
                let from = sent(card, turns, bytemuck::cast_slice(&placed.collect::<Vec<_>>()))?;
                let made = PlacedTree::new(card, many as u32)?;
                let mut work = turns
                    .begin(Duration::MAX)?
                    .context("the graphics card did not finish")?;
                made.build(&mut work, &from, many as u32)?;
                if many < FEW {
                    work.keep()?;
                } else {
                    work.send()?;
                }
                page.tree = made.address();
                trees.push(made);
            }
            one_box = Some(one);
        }
        Ok(PagesThere {
            all,
            clear,
            reach,
            held,
            trees,
            _box: one_box,
        })
    }

    pub fn bytes(&self) -> u64 {
        self.held.iter().map(Buffer::bytes).sum::<u64>() + self.trees.iter().map(PlacedTree::bytes).sum::<u64>()
    }
}

/// A crowd on the card.
pub(crate) struct CrowdThere {
    /// In the crowd's space they count from here.
    pub middle: [f64; 3],
    pub pages: PagesThere,
    /// Several crowds may share some.
    pub forms: Vec<Arc<FormsThere>>,
    /// Of forms that are [`FormsThere::apart`].
    pub _trees: Vec<FormThere>,
}

impl CrowdThere {
    /// Its pages where it stands, counted from `middle`. `made_of` is where the numbers of its materials are, and `id` and `object` come on
    /// top of what its things say. None of one that is flat.
    pub fn in_place(&self, place: &Rows, [id, object]: [u32; 2], middle: [f64; 3], made_of: u64) -> Vec<Page> {
        let Some((back, least)) = turned_back(place) else {
            return vec![];
        };
        let rows = place.map(|[x, y, z, _]| [x, y, z].map(|x| x as f32));
        let at: V3 = std::array::from_fn(|r| {
            let own = (0..3).map(|k| place[r][k] * self.middle[k]).sum::<f64>();
            (own + place[r][3] - middle[r]) as f32
        });
        let one = |page: &Page| {
            let (low, high) = (page.low, page.high);
            let end = |side: f32| -> V3 {
                std::array::from_fn(|r| {
                    let middle = (0..3).map(|k| rows[r][k] * 0.5 * (low[k] + high[k])).sum::<f32>();
                    let reach = (0..3).map(|k| rows[r][k].abs() * 0.5 * (high[k] - low[k])).sum::<f32>();
                    // a hair more, as all of this is rounded
                    let hair = 1e-6 * (at[r].abs() + middle.abs() + reach);
                    at[r] + middle + side * (reach + hair)
                })
            };
            Page {
                low: end(-1.0),
                high: end(1.0),
                turned: 1,
                made_of,
                back,
                at,
                rows,
                least,
                id,
                object,
                ..*page
            }
        };
        self.pages.all.iter().map(one).collect()
    }

    fn bytes(&self) -> u64 {
        self.pages.bytes() + self.forms.iter().map(|forms| forms.bytes()).sum::<u64>()
    }
}

/// By where each is kept, and which of its materials are solid.
type Key = (usize, Vec<bool>);

fn key(of: &CrowdPlaced, is_solid: &dyn Fn(u32) -> bool) -> Key {
    let solid = of.materials.iter().map(|m| is_solid(*m)).collect();
    (Arc::as_ptr(&of.crowd).addr(), solid)
}

/// The crowds that are on the card.
#[derive(Default)]
pub(crate) struct Crowds {
    /// No other can lie in the place of one that is held.
    known: HashMap<Key, (Arc<Crowd>, Arc<CrowdThere>)>,
}

impl Crowds {
    /// Puts these on the card, those that are not there yet, and lets go of all others that nobody uses. `plain` and `recipes` are there for
    /// the forms of all of them, one crowd after the other, as for [`FormsThere::new`].
    #[allow(clippy::too_many_arguments)]
    pub fn ready(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        crowds: &[CrowdPlaced],
        plain: &[Option<PlainThere>],
        recipes: &[RecipeThere],
        most: usize,
        is_solid: &dyn Fn(u32) -> bool,
    ) -> Result<Vec<Arc<CrowdThere>>> {
        let keys: Vec<Key> = crowds.iter().map(|of| key(of, is_solid)).collect();
        self.known
            .retain(|key, (_, there)| keys.contains(key) || Arc::strong_count(there) > 1);
        let (mut plain, mut recipes) = (plain, recipes);
        let mut all = vec![];
        for (of, key) in crowds.iter().zip(keys) {
            let crowd = &of.crowd;
            let many = crowd.forms.iter().filter(|f| matches!(f.kind, Kind::Recipe(_))).count();
            let (own_plain, own_recipes);
            (own_plain, plain) = plain.split_at(crowd.forms.len());
            (own_recipes, recipes) = recipes.split_at(many);
            if !self.known.contains_key(&key) {
                let forms = FormsThere::new(card, turns, &crowd.forms, own_plain.to_vec(), own_recipes.to_vec())?;
                let there = crowd_there(card, turns, crowd, forms, most, &|m| key.1[m as usize])?;
                self.known.insert(key.clone(), (crowd.clone(), Arc::new(there)));
            }
            all.push(self.known[&key].1.clone());
        }
        Ok(all)
    }

    pub fn bytes(&self) -> u64 {
        self.known.values().map(|(_, there)| there.bytes()).sum()
    }
}

fn crowd_there(
    card: &Arc<Card>,
    turns: &mut Turns,
    crowd: &Crowd,
    forms: FormsThere,
    most: usize,
    is_solid: &dyn Fn(u32) -> bool,
) -> Result<CrowdThere> {
    ensure!(
        !crowd.forms.iter().any(|f| f.kind.is_thickened()),
        "how thick lines and strands are depends on where the eye is, so there are none in a crowd"
    );
    let ends = |k: usize| {
        let places = crowd.things.iter().map(|t| t.place[k][3]).filter(|x| x.is_finite());
        places.fold([f64::MAX, f64::MIN], |[low, high], x| [low.min(x), high.max(x)])
    };
    let middle = std::array::from_fn(|k| match ends(k) {
        [low, high] if low <= high => 0.5 * (low + high),
        _ => 0.0,
    });
    let mut standing = Standing::new(&forms.all, middle, &|_| 0.0);
    let mut things = crowd.things.iter();
    things.try_for_each(|thing| standing.add(thing, STILL, false))?;
    let pages = PagesThere::new(card, turns, standing, most, is_solid, &|_| false)?;
    Ok(CrowdThere {
        middle,
        pages,
        forms: vec![Arc::new(forms)],
        _trees: vec![],
    })
}
