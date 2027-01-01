// SPDX-License-Identifier: GPL-3.0-or-later
//! What the last strokes left, so that one more is played alone and undo plays none.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use orrastra_field::{Gauge, Shape};
use orrastra_jobs::Job;
use orrastra_scene::{Name, Value};
use orrastra_store::Sum;
use orrastra_strokes::Stroke;

use crate::clay::Clay;
use crate::{old, play, saved};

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

    /// Those up to the first so many.
    fn first(&self, many: usize) -> Strokes {
        Strokes {
            each: self.each[..many].to_vec(),
            old: self.old.clone(),
        }
    }

    /// Whether they begin with all of these.
    fn begin_with(&self, less: &Strokes) -> bool {
        self.old == less.old && self.each.starts_with(&less.each)
    }
}

/// So many states are kept, of all sculpts together: those of the last strokes, which share all tiles that a stroke left alone.
/// The last one of each sculpt stays besides.
const KEPT: usize = 48;

struct Kept {
    /// The node it is of.
    node: Name,
    on: Arc<Shape>,
    gauge: Arc<Gauge>,
    strokes: Strokes,
    clay: Clay,
    /// As it was last written into a file.
    saved: Option<Value>,
}

static ALL: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());

fn all() -> std::sync::MutexGuard<'static, VecDeque<Kept>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lets go of the oldest states, but not of the last one of a sculpt that is still there.
fn let_go(all: &mut VecDeque<Kept>, is_there: impl Fn(&Name) -> bool) {
    let mut i = 0;
    while all.len() > KEPT && i < all.len() {
        let node = &all[i].node;
        let last = !all.iter().skip(i + 1).any(|later| later.node == *node);
        if last && is_there(node) {
            i += 1;
        } else {
            all.remove(i);
        }
    }
}

/// Says what these strokes of a node left on this shape, for who laid the last of them by hand.
pub fn keep(node: &Name, on: &Arc<Shape>, gauge: &Arc<Gauge>, strokes: &Strokes, clay: &Clay) {
    let mut all = all();
    all.retain(|kept| !(kept.node == *node && Arc::ptr_eq(&kept.on, on) && kept.strokes == *strokes));
    all.push_back(Kept {
        node: node.clone(),
        on: on.clone(),
        gauge: gauge.clone(),
        strokes: strokes.clone(),
        clay: clay.clone(),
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
    let (on, gauge, clay) = {
        let all = all();
        let fits = || all.iter().rev().filter(|kept| kept.strokes == *strokes);
        // Nodes with the same strokes on the same shape are worked out once, as one of them. When there are several shapes, this
        // one's isn't known.
        let only = || {
            let kept = fits().next()?;
            fits().all(|other| Arc::ptr_eq(&other.on, &kept.on)).then_some(kept)
        };
        let kept = fits().find(|kept| kept.node == *node).or_else(only)?;
        if kept.saved.is_some() {
            return kept.saved.clone();
        }
        (kept.on.clone(), kept.gauge.clone(), kept.clay.clone())
    };
    let saved = saved::write(&on, &gauge, strokes, &clay).ok()?;
    let mut all = all();
    let same = all
        .iter_mut()
        .filter(|kept| Arc::ptr_eq(&kept.on, &on) && kept.strokes == *strokes);
    same.for_each(|kept| kept.saved = Some(saved.clone()));
    Some(saved)
}

/// What these strokes of a node leave on a shape. Plays only those that were not played on it lately, and are not in the tiles that came
/// with the file.
pub fn clay(
    job: &Arc<Job>,
    node: &Name,
    on: &Arc<Shape>,
    strokes: &Strokes,
    tiles: &Value,
) -> Result<(Arc<Gauge>, Clay)> {
    let best = {
        let all = all();
        let here = all.iter().filter(|kept| Arc::ptr_eq(&kept.on, on));
        let fits = here.filter(|kept| strokes.begin_with(&kept.strokes));
        fits.max_by_key(|kept| kept.strokes.each.len())
            .map(|kept| (kept.gauge.clone(), kept.clay.clone(), kept.strokes.each.len()))
    };
    let (gauge, mut clay, played) = match best {
        Some(best) => best,
        None => {
            let gauge = Arc::new(Gauge::new(on));
            if let Some((clay, many)) = saved::read(job, tiles, on, &gauge, strokes)? {
                keep(node, on, &gauge, &strokes.first(many), &clay);
                (gauge, clay, many)
            } else {
                let mut clay = Clay::default();
                if !strokes.old.is_empty() {
                    for stroke in old::strokes(&strokes.old, &gauge)? {
                        clay = play(job, &gauge, &clay, &stroke)?;
                    }
                }
                (gauge, clay, 0)
            }
        }
    };
    let many = strokes.each.len();
    for (i, (id, text)) in strokes.each.iter().enumerate().skip(played) {
        let stroke = Value::read(text).ok();
        let stroke = stroke
            .as_ref()
            .and_then(Value::map)
            .with_context(|| format!("The stroke {id} is damaged"))?;
        let stroke = Stroke::read(stroke).with_context(|| format!("The stroke {id} is damaged"))?;
        clay = play(job, &gauge, &clay, &stroke)?;
        job.is_at((i + 1 - played) as f32 / (many - played) as f32)?;
        // a long sculpt that is stopped goes on from here
        if (i + 1) % 32 == 0 && i + 1 < many {
            keep(node, on, &gauge, &strokes.first(i + 1), &clay);
        }
    }
    if played < many || many == 0 {
        keep(node, on, &gauge, strokes, &clay);
    }
    Ok((gauge, clay))
}
