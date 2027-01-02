// SPDX-License-Identifier: GPL-3.0-or-later
//! What the last strokes left, so that one more is played alone and undo plays none.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use orrastra_field::Shape;
use orrastra_jobs::Job;
use orrastra_paint::MASK;
use orrastra_scene::{Name, STILL, Value};
use orrastra_store::Sum;
use orrastra_strokes::Stroke;

use crate::carry::{CARRIES, Went, carries};
use crate::clay::Clay;
use crate::mask::{Mask, masks};
use crate::onto::{Onto, PROJECTS, projects};
use crate::{Below, old, play, saved};

/// The strokes on a shape, as a node has them: a map of one text each, in the order they were laid. The old app had one text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strokes {
    each: Vec<(Name, Name)>,
    /// Those of the old app, before all others.
    old: Name,
}

impl Strokes {
    pub fn read(value: &Value) -> Result<Strokes> {
        let mut all = Strokes::default();
        match value {
            Value::Text(text) if !["", "[]"].contains(&&**text) => all.old = text.clone(),
            Value::Map(strokes) => {
                for (id, text) in strokes.iter() {
                    let Value::Text(text) = text else {
                        anyhow::bail!("The stroke {id} is damaged")
                    };
                    all.each.push((id.clone(), text.clone()));
                }
            }
            _ => {}
        }
        Ok(all)
    }

    pub fn is_empty(&self) -> bool {
        self.each.is_empty() && self.old.is_empty()
    }

    pub(crate) fn many(&self) -> usize {
        self.each.len()
    }

    /// Of the first so many, with those of the old app.
    pub(crate) fn sum(&self, many: usize) -> String {
        let each = self.each[..many].iter().map(|(_, text)| Sum::of(text.as_bytes()).0);
        let all: Vec<u8> = [Sum::of(self.old.as_bytes()).0]
            .into_iter()
            .chain(each)
            .flatten()
            .collect();
        Sum::of(&all).to_string()
    }

    /// What the first so many mask, where what they left of the shape is known.
    fn mask(&self, many: usize) -> Result<Mask> {
        // most mask nothing, and to read one takes longer than to see that
        let may = |(_, text): &&(Name, Name)| text.contains(MASK) || text.contains(CARRIES);
        let all = self.each[..many].iter().filter(may).map(stroke);
        all.filter(|stroke| {
            stroke
                .as_ref()
                .map_or(true, |s| masks(&s.brush) || s.brush.has("does", CARRIES))
        })
        .try_fold(Mask::default(), |mask, stroke| mask.with(&stroke?))
    }

    /// Those up to the first so many.
    fn first(&self, many: usize) -> Strokes {
        Strokes {
            each: self.each[..many].to_vec(),
            old: self.old.clone(),
        }
    }

    /// Whether these are the same strokes, but for what the last of them is now.
    fn grew_to(&self, now: &Strokes) -> bool {
        let (Some((was, others)), Some((is, same))) = (self.each.split_last(), now.each.split_last()) else {
            return self == now;
        };
        was.0 == is.0 && others == same && self.old == now.old
    }

    /// Whether any of them goes onto other shapes.
    pub fn project(&self) -> bool {
        self.each.iter().any(|one| {
            let may = one.1.contains(PROJECTS);
            may && stroke(one).is_ok_and(|stroke| projects(&stroke.brush))
        })
    }

    /// Whether they begin with all of these.
    fn begin_with(&self, less: &Strokes) -> bool {
        self.old == less.old && self.each.starts_with(&less.each)
    }
}

/// So many states are kept, of all sculpts together: those of the last strokes, which share all tiles that a stroke left alone.
/// The last one of each sculpt stays besides.
const KEPT: usize = 48;
/// And so many tiles, each counted where it came: some 500 MB. A single stroke of a fine brush can leave thousands.
const TILES: usize = 160_000;

struct Kept {
    /// The node it is of.
    node: Name,
    below: Arc<Below>,
    strokes: Strokes,
    clay: Clay,
    /// So many of its tiles are not in the state before.
    new: usize,
    /// As it was last written into a file.
    saved: Option<Value>,
}

impl Kept {
    /// Whether it is on the same shape, and its strokes went onto the same.
    fn lies_as(&self, below: &Below) -> bool {
        Arc::ptr_eq(&self.below.shape, &below.shape) && (self.below.goes_as(below) || !self.strokes.project())
    }
}

static ALL: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());

fn all() -> std::sync::MutexGuard<'static, VecDeque<Kept>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lets go of the oldest states, but not of the last one of a sculpt that is still there.
fn let_go(all: &mut VecDeque<Kept>, is_there: impl Fn(&Name) -> bool) {
    let mut tiles: usize = all.iter().map(|kept| kept.new).sum();
    let mut many = all.len();
    if many <= KEPT && tiles <= TILES {
        return;
    }
    let mut left: HashMap<Name, usize> = HashMap::new();
    for kept in all.iter() {
        *left.entry(kept.node.clone()).or_default() += 1;
    }
    all.retain(|kept| {
        let left = left.entry(kept.node.clone()).or_default();
        let stays = many <= KEPT && tiles <= TILES || *left == 1 && is_there(&kept.node);
        if !stays {
            (*left, many, tiles) = (*left - 1, many - 1, tiles - kept.new);
        }
        stays
    });
}

/// So many states of a stroke that is still being drawn are kept: the engine may be at work on one that came a little earlier.
const UNFINISHED: usize = 3;

/// Says what these strokes of a node left on this shape, for who lays the last of them by hand. It may have grown since the last
/// time.
pub fn keep(node: &Name, below: &Arc<Below>, strokes: &Strokes, clay: &Clay) {
    let mut all = all();
    let mut grown = 0;
    for i in (0..all.len()).rev() {
        let kept = &all[i];
        if kept.node == *node && kept.lies_as(below) && kept.strokes.grew_to(strokes) {
            grown += 1;
            if grown >= UNFINISHED || kept.strokes == *strokes {
                all.remove(i);
            }
        }
    }
    let before = all.iter().rev().find(|kept| kept.node == *node);
    let new = clay.apart(before.map(|kept| &kept.clay));
    all.push_back(Kept {
        node: node.clone(),
        below: below.clone(),
        strokes: strokes.clone(),
        clay: clay.clone(),
        new,
        saved: None,
    });
    let_go(&mut all, |_| true);
}

/// The tiles for the scene's file, for each of these nodes with their strokes and the tiles they have from a file. None for those
/// whose strokes will be played when it is opened: they were not worked out.
pub fn finished(nodes: &[(&Name, Strokes, &Value)]) -> Vec<Option<Value>> {
    let each = nodes.iter().map(|(node, strokes, tiles)| {
        one_finished(node, strokes).or_else(|| {
            let fits = !strokes.is_empty() && saved::are_of(tiles, strokes).is_some();
            fits.then(|| (*tiles).clone())
        })
    });
    let each = each.collect();
    let there: HashSet<&Name> = nodes.iter().map(|(node, ..)| *node).collect();
    let_go(&mut all(), |node| there.contains(node));
    each
}

fn one_finished(node: &Name, strokes: &Strokes) -> Option<Value> {
    if strokes.is_empty() {
        return None;
    }
    let (below, clay) = {
        let all = all();
        let fits = || all.iter().rev().filter(|kept| kept.strokes == *strokes);
        // Nodes with the same strokes on the same shape are worked out once, as one of them. When there are several shapes, this
        // one's isn't known.
        let only = || {
            let kept = fits().next()?;
            fits().all(|other| other.lies_as(&kept.below)).then_some(kept)
        };
        let kept = fits().find(|kept| kept.node == *node).or_else(only)?;
        if kept.saved.is_some() {
            return kept.saved.clone();
        }
        (kept.below.clone(), kept.clay.clone())
    };
    let saved = saved::write(&below, strokes, &clay).ok()?;
    let mut all = all();
    let same = all
        .iter_mut()
        .filter(|kept| kept.lies_as(&below) && kept.strokes == *strokes);
    same.for_each(|kept| kept.saved = Some(saved.clone()));
    Some(saved)
}

/// What the strokes of a node went onto the last time they were played. It may have moved since, or not be shown any more.
pub fn went_onto(node: &Name) -> Option<Onto> {
    let all = all();
    let mut here = all.iter().rev().filter(|kept| kept.node == *node);
    here.find_map(|kept| kept.below.given().cloned())
}

/// What these strokes of a node leave on a shape. Those of Project go `onto` others. Plays only those that were not played on it
/// lately, and are not in the tiles that came with the file.
pub fn clay(
    job: &Arc<Job>,
    node: &Name,
    on: &Arc<Shape>,
    onto: &Onto,
    strokes: &Strokes,
    tiles: &Value,
) -> Result<(Arc<Below>, Clay)> {
    let best = {
        let all = all();
        let here = all.iter().filter(|kept| Arc::ptr_eq(&kept.below.shape, on));
        // how the first stroke sees the shape isn't known before there is one
        let fits = here.filter(|kept| !kept.strokes.is_empty() && strokes.begin_with(&kept.strokes));
        let fits = fits.filter(|kept| kept.below.goes_onto(onto) || !kept.strokes.project());
        fits.max_by_key(|kept| kept.strokes.each.len())
            .map(|kept| (kept.below.with(onto), kept.clay.clone(), kept.strokes.each.len()))
    };
    let (below, mut clay, played) = match best {
        Some(best) => best,
        None => {
            let first = strokes.each.first().filter(|_| strokes.old.is_empty());
            let world = first.map_or(Ok(STILL), |first| Ok::<_, anyhow::Error>(stroke(first)?.world))?;
            let below = Arc::new(Below::new(on, &world)).with(onto);
            if let Some((mut clay, many)) = saved::read(job, tiles, &below, strokes)? {
                clay.mask = strokes.mask(many)?;
                keep(node, &below, &strokes.first(many), &clay);
                (below, clay, many)
            } else {
                let mut clay = Clay::on(&below);
                if !strokes.old.is_empty() {
                    for stroke in old::strokes(&strokes.old, &below)? {
                        clay = play(job, &below, &clay, &stroke)?;
                    }
                }
                (below, clay, 0)
            }
        }
    };
    let many = strokes.each.len();
    for (i, one) in strokes.each.iter().enumerate().skip(played) {
        let (one, next) = (stroke(one)?, strokes.each.get(i + 1));
        if carries(&one.brush)
            && let Some(next) = next
            && carries(&stroke(next)?.brush)
            && let Some(passed) = Went::passed(&clay, &one)?
        {
            clay = passed;
            continue;
        }
        clay = play(job, &below, &clay, &one)?;
        job.is_at((i + 1 - played) as f32 / (many - played) as f32)?;
        // a long sculpt that is stopped goes on from here
        if (i + 1) % 32 == 0 && i + 1 < many {
            keep(node, &below, &strokes.first(i + 1), &clay);
        }
    }
    if played < many || many == 0 {
        keep(node, &below, strokes, &clay);
    }
    Ok((below, clay))
}

fn stroke((id, text): &(Name, Name)) -> Result<Stroke> {
    let all = Value::read(text).ok();
    let all = all.as_ref().and_then(Value::map);
    let all = all.with_context(|| format!("The stroke {id} is damaged"))?;
    Stroke::read(all).with_context(|| format!("The stroke {id} is damaged"))
}
