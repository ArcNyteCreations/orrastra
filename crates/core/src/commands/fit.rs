// SPDX-License-Identifier: GPL-3.0-or-later
//! Typing what a ruler says: another object moves along it, or a setting of the shape changes until the ruler agrees. What that takes
//! is found in a job, and then an ordinary command does it, so undo and the journal know nothing new.

use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::Twin;
use orrastra_geometry::Bench;
use orrastra_nodes::{Ahead, Data, Time, Want, places};
use orrastra_scene::{Kind, Map, Matrix, Name, Node, Scene, Setting, V3, Value, neat};

use super::Args;
use crate::rulers::{Reading, ReadingKind, Ruler, Standpoint, Tip, rulers};
use crate::{Ask, Desk, State, Urgency};

/// The ruler agrees when it is no farther off than this part of what it says.
const CLOSE: f64 = 1e-10;
/// A setting that moves the ruler less than this for each meter, or degree, is not what a person means.
const LEAST: f64 = 0.02;
/// When the setting that does the most can't make it so, this many are tried in all.
const MOST_TRIED: usize = 4;

/// What does it: the id of a command and its inputs.
type Found = (&'static str, Vec<(Name, Value)>);

pub(super) fn set_ruler(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let id = args.text("ruler");
    let all = rulers(&state.scene);
    let ruler = all.into_iter().find(|(r, _)| **r == *id).map(|(_, ruler)| ruler);
    let ruler = ruler.with_context(|| format!("There is no ruler {id}. app.get_rulers() gives their ids"))?;
    let (to, starts) = (args.number("value"), args.text("moves") == "START");
    let fit = Fit::new(desk, &state.scene, ruler, to, starts)?;
    let (told, engine) = (desk.clone(), desk.engine().clone());
    desk.jobs().start(
        "ruler",
        "Fitting to a Ruler",
        Urgency::Hand,
        move |job| {
            fit.find(
                |held, shown, fit| engine.ahead(&fit.scene, fit.time, held, shown),
                &engine.bench(job),
            )
        },
        move |found| match found {
            Ok(Some((id, args))) => told.ask(Ask {
                id: id.into(),
                args: args.into_iter().collect(),
                drag: None,
            }),
            Ok(None) => told.note("The ruler says that already"),
            Err(why) => told.tell(&format!("{why:#}"), true),
        },
    );
    Ok(())
}

/// An object that the ruler holds on to.
struct Held {
    id: Name,
    node: Option<Name>,
    shape: Option<Arc<orrastra_field::Shape>>,
    place: Matrix,
    origin: V3,
}

struct Fit {
    scene: Scene,
    time: Time,
    ruler: Ruler,
    to: f64,
    /// The start moves, or changes, rather than the end.
    starts: bool,
    held: Vec<Held>,
}

impl Fit {
    fn new(desk: &Desk, scene: &Scene, ruler: Ruler, to: f64, starts: bool) -> Result<Fit> {
        ensure!(to.is_finite() && to >= 0.0, "A ruler says 0 or more");
        let time = desk.time(scene);
        let results = desk.engine().results("view");
        let mut places = places(scene, time);
        let mut held: Vec<Held> = vec![];
        for id in ruler.tips().filter_map(|(_, tip)| tip.object.clone()) {
            if held.iter().any(|h| h.id == id) {
                continue;
            }
            let object = scene.objects().get(&id).context("Its object is gone")?;
            let node = object.node().cloned();
            let shape = node.as_ref().and_then(|node| {
                let want = Want {
                    node: node.clone(),
                    facts: false,
                };
                let known = results.all.get(&want).filter(|known| !known.old)?;
                match known.data.clone()?.first()? {
                    Data::Field(shape) => Some(shape.clone()),
                    _ => None,
                }
            });
            held.push(Held {
                place: places.world(&id).context("Its object has no place")?,
                origin: places.frame(&id).context("Its object has no place")?.at,
                id,
                node,
                shape,
            });
        }
        Ok(Fit {
            scene: scene.clone(),
            time,
            ruler,
            to,
            starts,
            held,
        })
    }

    /// What the ruler says when one object has another shape.
    fn says(&self, twins: &[Option<Twin>], other: Option<(usize, &Twin)>) -> Result<Reading> {
        self.ruler.says(|tip| {
            let i = tip
                .object
                .as_ref()
                .and_then(|id| self.held.iter().position(|h| h.id == *id));
            let on = i.map(|i| Standpoint {
                twin: match other {
                    Some((k, twin)) if k == i => Some(twin),
                    _ => twins[i].as_ref(),
                },
                place: self.held[i].place,
                origin: self.held[i].origin,
            });
            tip.stands(on.as_ref())
        })
    }

    /// The end that moves, then the other one.
    fn ends(&self) -> [Option<&Tip>; 2] {
        let ends = [self.ruler.end.as_ref(), Some(&self.ruler.start)];
        if self.starts { [ends[1], ends[0]] } else { ends }
    }

    fn find(&self, ahead: impl Fn(&Name, &Name, &Fit) -> Option<Ahead>, bench: &Bench) -> Result<Option<Found>> {
        let twins: Vec<Option<Twin>> = self.held.iter().map(|h| h.shape.as_ref().map(Twin::new)).collect();
        let now = self.says(&twins, None)?;
        if (now.value - self.to).abs() <= CLOSE * self.to.max(now.value) {
            return Ok(None);
        }
        let on = |tip: Option<&Tip>| tip.and_then(|t| t.object.clone());
        let [moves, stays] = self.ends().map(on);
        match self.held.len() {
            0 => bail!("This ruler lies between two places, so there is nothing to change"),
            1 if moves.is_some() && stays.is_some() || self.ruler.end.is_none() => {
                self.reshape(&twins, now, ahead, bench).map(Some)
            }
            _ => {
                ensure!(
                    now.kind != ReadingKind::Angle,
                    "Only lengths can be typed between two objects, no angles"
                );
                // of a place and an object only the object can move
                let (moves, is_other) = match (moves, stays.clone()) {
                    (Some(moves), _) => (moves, false),
                    (None, Some(stays)) => (stays, true),
                    _ => bail!("Only its corner is on an object"),
                };
                self.carry(moves, stays.filter(|_| !is_other), is_other, &now).map(Some)
            }
        }
    }

    /// One object goes along the ruler, away from the other end or toward it.
    fn carry(&self, moves: Name, stays: Option<Name>, is_other: bool, now: &Reading) -> Result<Found> {
        let label = |id: &Name| self.scene.label(id).clone();
        if let Some(stays) = &stays
            && self.scene.line(stays).iter().any(|(id, _)| **id == moves)
        {
            bail!(
                "{} goes along with {}, so moving that changes nothing",
                label(stays),
                label(&moves)
            );
        }
        ensure!(
            now.value > 0.0,
            "Both ends touch, so there is no way to go: move one of them a little first"
        );
        let is_start = self.starts != is_other;
        let share = (self.to - now.value) / now.value * if is_start { -1.0 } else { 1.0 };
        let by: V3 = std::array::from_fn(|i| neat((now.ends[1][i] - now.ends[0][i]) * share));
        let objects = Value::List([Value::Text(moves)].into());
        Ok(("move", vec![("objects".into(), objects), ("by".into(), by.into())]))
    }

    /// One setting of one of the solids that the ends lie on.
    fn reshape(
        &self,
        twins: &[Option<Twin>],
        now: Reading,
        ahead: impl Fn(&Name, &Name, &Fit) -> Option<Ahead>,
        bench: &Bench,
    ) -> Result<Found> {
        let shown = self.held[0].node.as_ref().context("Its object has no shape")?;
        ensure!(
            twins[0].is_some(),
            "The shape isn't worked out yet. Show it, and try again in a moment"
        );
        let mut nodes: Vec<Name> = vec![];
        for tip in self.ends().into_iter().flatten() {
            for face in tip.part.iter().flat_map(|part| &part.handle.of) {
                let id: Name = (&*face.by).into();
                if !nodes.contains(&id) {
                    nodes.push(id);
                }
            }
        }
        let mut all: Vec<(f64, Try)> = vec![];
        let mut keyed = None;
        for (n, id) in nodes.iter().enumerate() {
            let Some(node) = self.scene.nodes().get(id) else {
                continue;
            };
            let Some(ahead) = ahead(id, shown, self).map(Arc::new) else {
                continue;
            };
            let kind = self.scene.kind(node).context("Its node is of an unknown type")?;
            let unit = if now.kind == ReadingKind::Angle { "°" } else { "m" };
            let driven = self.scene.driven(node.all());
            for setting in kind.settings.iter().filter(|s| *s.unit == *unit) {
                if driven.iter().any(|d| **d == *setting.id) {
                    keyed.get_or_insert_with(|| format!("{} of {}", setting.name, self.scene.title(id)));
                    continue;
                }
                let Some(one) = Try::new(id, node, setting, ahead.clone()) else {
                    continue;
                };
                let Some(slope) = self.slope(twins, &one, &one.is, now.value, bench) else {
                    continue;
                };
                // what the moving end lies on comes first when both do as much
                let worth = long(&slope) * if n == 0 { 1.0 } else { 0.9 };
                if worth > LEAST {
                    all.push((worth, one));
                }
            }
        }
        ensure!(!all.is_empty(), "{}", nothing(keyed));
        // what does the most goes first; where two do as much, the earlier one
        all.sort_by_key(|(worth, _)| -(worth * 1e5).round() as i64);
        let mut first = None;
        let found = all.iter().take(MOST_TRIED).find_map(|(_, one)| {
            let at = self.reach(twins, one, now.value, bench);
            at.map_err(|why| first.get_or_insert(why)).ok().map(|at| (one, at))
        });
        let Some((one, at)) = found else {
            return Err(first.expect("one was tried"));
        };
        let args = [
            ("node", Value::Text(one.node.clone())),
            ("param", Value::Text(one.setting.id.clone())),
            ("value", one.value(&at)),
        ];
        Ok(("set_node_param", args.map(|(n, v)| (n.into(), v)).into()))
    }

    /// How the setting has to be.
    fn reach(&self, twins: &[Option<Twin>], one: &Try, mut says: f64, bench: &Bench) -> Result<Vec<f64>> {
        let mut at = one.is.clone();
        for _ in 0..12 {
            if (says - self.to).abs() <= CLOSE * self.to.max(1e-6) {
                break;
            }
            let slope = self
                .slope(twins, one, &at, says, bench)
                .context("The ruler loses its hold on the way there")?;
            let much = slope.iter().map(|x| x * x).sum::<f64>();
            ensure!(much > 0.0, "It can't be made so");
            let next = at.iter().zip(&slope).map(|(x, s)| x + s / much * (self.to - says));
            at = next.map(neat).collect();
            if let Some(why) = one.setting.refuses(&one.value(&at)) {
                bail!("The ruler can't say that: {why}");
            }
            says = self.with(twins, one, &at, bench)?;
        }
        ensure!(
            (says - self.to).abs() <= 1e-7 * self.to.max(1e-3),
            "The shape can't be made so with one setting"
        );
        Ok(at)
    }

    /// What the ruler says when a setting is so.
    fn with(&self, twins: &[Option<Twin>], one: &Try, at: &[f64], bench: &Bench) -> Result<f64> {
        let mut change = Map::default();
        change.set(&one.setting.id, one.value(at));
        let data = one
            .ahead
            .shown(&change, bench)
            .context("The shape can't be worked out so")?;
        let Some(Data::Field(shape)) = data.first() else {
            bail!("There is no shape left then");
        };
        Ok(self.says(twins, Some((0, &Twin::new(shape))))?.value)
    }

    /// How much the ruler changes with each number of a setting.
    fn slope(&self, twins: &[Option<Twin>], one: &Try, at: &[f64], says: f64, bench: &Bench) -> Option<Vec<f64>> {
        // so little that no part goes away, so much that digits are left
        let step = if *one.setting.unit == *"°" {
            1e-3
        } else {
            1e-4 * says.max(1e-3)
        };
        let mut slope = vec![];
        for i in 0..at.len() {
            let mut next = at.to_vec();
            next[i] += step;
            slope.push((self.with(twins, one, &next, bench).ok()? - says) / step);
        }
        // digits that got lost look like a small change
        slope.iter_mut().filter(|s| s.abs() < 1e-6).for_each(|s| *s = 0.0);
        Some(slope)
    }
}

/// A setting that may do it.
struct Try {
    node: Name,
    setting: Setting,
    is: Vec<f64>,
    ahead: Arc<Ahead>,
}

impl Try {
    fn new(id: &Name, node: &Node, setting: &Setting, ahead: Arc<Ahead>) -> Option<Try> {
        let value = node.setting(&setting.id).unwrap_or(&setting.default);
        let is = match &setting.kind {
            Kind::Number(range) if !range.whole => vec![value.number()?],
            Kind::Numbers(range) if !range.whole => {
                value.list()?.iter().map(Value::number).collect::<Option<Vec<f64>>>()?
            }
            _ => return None,
        };
        Some(Try {
            node: id.clone(),
            setting: setting.clone(),
            is,
            ahead,
        })
    }

    fn value(&self, at: &[f64]) -> Value {
        match &self.setting.kind {
            Kind::Number(_) => at[0].into(),
            _ => Value::List(at.iter().map(|x| (*x).into()).collect()),
        }
    }
}

/// Why no setting will do.
fn nothing(keyed: Option<String>) -> String {
    match keyed {
        Some(keyed) => format!(
            "{keyed} has keys or an expression, and no other setting of this shape changes only this. Take them away first, or change them"
        ),
        None => {
            "No setting of this shape changes only this. Change the step that made it, or put the ruler on another part"
                .into()
        }
    }
}

fn long(all: &[f64]) -> f64 {
    all.iter().map(|x| x * x).sum::<f64>().sqrt()
}
