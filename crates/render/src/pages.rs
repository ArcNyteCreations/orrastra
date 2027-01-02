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
use crate::recount::{Counted, Origin, Recount, box_from, nodes_from};
use crate::subject::{Crowd, CrowdPlaced, Form, Kind, Rows, Thing};
use crate::tree::{NONE, Node, Tree};

/// The tree of a page with fewer things waits on the card for what comes next, and goes with it.
const FEW: usize = 1 << 12;
/// So many things are counted from elsewhere by the card itself.
pub(crate) const MANY: usize = 1 << 12;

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
    /// Of what is in the boxes, in the world: see [`Tree::new`].
    middles: Vec<V3>,
    /// As the ray hardware gets them, counted from where each thing stands: see [`Counted::was`].
    from_there: Vec<[[f32; 4]; 3]>,
    /// For the ray hardware: the rows that bring the box from 0 to 1 around it, or triangles to where they are.
    rows: Vec<[[f32; 4]; 3]>,
    trees: Vec<Option<&'a TriangleTree>>,
    stands: Vec<Origin>,
    /// Nothing in it depends on where it is counted from but where it stands.
    can_go: bool,
}

impl<'a> Standing<'a> {
    pub fn new(forms: &'a [FormThere], middle: [f64; 3], thick: &'a dyn Fn([V3; 2]) -> f32) -> Standing<'a> {
        Standing {
            things: vec![],
            forms,
            middle,
            thick,
            boxes: vec![],
            middles: vec![],
            from_there: vec![],
            rows: vec![],
            trees: vec![],
            stands: vec![],
            can_go: true,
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
        let stand = Origin::new(thing.place.map(|row| row[3]), form.tree.is_none());
        let at = stand.off(middle);
        self.stands.push(stand);
        self.can_go &= moves == 0 && !throws && !form.is_thickened;
        self.things.push(ThingOnCard {
            back,
            at,
            least,
            form: form.at,
            material: thing.material,
            id: thing.id,
            object: thing.object,
            moves,
            throws: throws.into(),
        });
        self.middles.push(thing.place.map(|[x, y, z, at]| {
            let own = [x, y, z].into_iter().zip(form.low.iter().zip(&form.high));
            let own = own.map(|(x, (low, high))| x * 0.5 * (f64::from(*low) + f64::from(*high)));
            (own.sum::<f64>() + at) as f32
        }));
        if moves != 0 {
            // the hardware knows one place for each: what moves is a box that our own code looks into
            let around = box_of_all(moments, middle, form, self.thick);
            self.boxes.push(around);
            self.rows.push(rows_of(around));
            self.from_there.push(rows_of(around));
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
            (0..3).for_each(|k| rows[k][3] = at[k]);
        }
        self.from_there.push(match form.tree {
            Some(_) => rows,
            None => box_of(&thing.place, thing.place.map(|row| row[3]), form.low, form.high).1,
        });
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
    held: [Buffer; 2],
    trees: Vec<PlacedTree>,
    again: Option<Again>,
    _box: Option<BoxTree>,
}

/// What it takes to count pages from elsewhere.
struct Again {
    stands: Buffer,
    /// See [`Counted::was`], for each page.
    placed: Vec<Buffer>,
    /// Of the things and nodes of each page.
    runs: Vec<[u32; 2]>,
}

impl PagesThere {
    /// Counts all of it from `to` instead of `from`. False: it can't, and nothing happened.
    pub fn go(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        recount: &Recount,
        [from, to]: [[f64; 3]; 2],
    ) -> Result<bool> {
        let Some(again) = &self.again else { return Ok(false) };
        let went = std::array::from_fn(|k| (to[k] - from[k]) as f32);
        let mut stands = again.stands.address();
        for (i, page) in self.all.iter_mut().enumerate() {
            let [many, nodes_many] = again.runs[i];
            let of = Counted {
                things: page.things,
                many,
                stands,
                was: &again.placed[i],
                nodes: page.nodes,
                nodes_many,
            };
            stands += u64::from(many) * size_of::<Origin>() as u64;
            let mut work = turns
                .begin(Duration::MAX)?
                .context("the graphics card did not finish")?;
            let placed = recount.count(card, &mut work, &of, from, to)?;
            self.trees[i].build(&mut work, &placed, many)?;
            work.send()?;
            [page.low, page.high] = box_from([page.low, page.high], went);
        }
        nodes_from(&mut self.clear, went);
        Ok(true)
    }

    /// Of no more than `most` things each. `is_solid`: whether nothing gets through what is made of this material, and `is_clear`:
    /// whether a path can be inside of it. With `recount` it can be counted
    /// from elsewhere later, which takes more of the card's memory.
    pub fn new(
        card: &Arc<Card>,
        turns: &mut Turns,
        standing: Standing,
        most: usize,
        is_solid: &dyn Fn(u32) -> bool,
        is_clear: &dyn Fn(u32) -> bool,
        recount: Option<&Recount>,
    ) -> Result<PagesThere> {
        let tree = Tree::new(&standing.boxes, &standing.middles, most);
        let order = || tree.order.iter().map(|i| *i as usize);
        let things: Vec<_> = order().map(|i| standing.things[i]).collect();
        let held = [
            sent(card, turns, bytemuck::cast_slice(&things))?,
            sent(card, turns, bytemuck::cast_slice(&tree.nodes))?,
        ];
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
        let recount = recount.filter(|_| standing.can_go && things.len() >= MANY);
        let (mut trees, mut one_box, mut again) = (vec![], None, None);
        if card.asks_rays() && !things.is_empty() {
            let mut work = turns
                .begin(Duration::MAX)?
                .context("the graphics card did not finish")?;
            let one = BoxTree::new(card, &mut work)?;
            work.keep()?;
            if recount.is_some() {
                let stands: Vec<_> = order().map(|i| standing.stands[i]).collect();
                again = Some(Again {
                    stands: sent(card, turns, bytemuck::cast_slice(&stands))?,
                    placed: vec![],
                    runs: vec![],
                });
            }
            for (page, run) in all.iter_mut().zip(&tree.pages) {
                let those = tree.order[run.things.clone()].iter().map(|i| *i as usize);
                let placed = (0..).zip(those).map(|(number, i)| {
                    let rows = if recount.is_some() {
                        &standing.from_there
                    } else {
                        &standing.rows
                    };
                    let (rows, solid) = (rows[i], is_solid(standing.things[i].material));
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
                let stands = again.as_ref().map(|a: &Again| a.stands.address());
                let begins = (run.things.start * size_of::<Origin>()) as u64;
                match recount.zip(stands) {
                    // by the same way as later, so that it is the same to the last bit
                    Some((recount, stands)) => {
                        let of = Counted {
                            things: page.things,
                            many: many as u32,
                            stands: stands + begins,
                            was: &from,
                            nodes: page.nodes,
                            nodes_many: page.nodes_many,
                        };
                        let middle = standing.middle;
                        let placed = recount.count(card, &mut work, &of, middle, middle)?;
                        made.build(&mut work, &placed, many as u32)?;
                    }
                    None => made.build(&mut work, &from, many as u32)?,
                }
                if many < FEW {
                    work.keep()?;
                } else {
                    work.send()?;
                }
                page.tree = made.address();
                trees.push(made);
                if let Some(again) = &mut again {
                    again.placed.push(from);
                    again.runs.push([many as u32, run.nodes.len() as u32]);
                }
            }
            one_box = Some(one);
        }
        Ok(PagesThere {
            all,
            clear,
            held,
            trees,
            again,
            _box: one_box,
        })
    }

    pub fn bytes(&self) -> u64 {
        let again = self.again.iter().flat_map(|a| a.placed.iter().chain([&a.stands]));
        let held = self.held.iter().chain(again).map(Buffer::bytes).sum::<u64>();
        held + self.trees.iter().map(PlacedTree::bytes).sum::<u64>()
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
    let pages = PagesThere::new(card, turns, standing, most, is_solid, &|_| false, None)?;
    Ok(CrowdThere {
        middle,
        pages,
        forms: vec![Arc::new(forms)],
        _trees: vec![],
    })
}
