// SPDX-License-Identifier: GPL-3.0-or-later
//! What a brush for sculpting does to an object.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_core::{Desk, Job, chance, onto_now, projected_by, sculpted_by};
use orrastra_field::{Change, Gauge, Shape, ShapeKind};
use orrastra_scene::{Name, Turn, Value, new_id};
use orrastra_sculpt::{Below, Clay, Onto, Sculpting, Strokes, projects};
use orrastra_strokes::{Brush, Stroke};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::brushing::{Drawn, End, Hand, Lays, MOMENT, Reached, lock};
use crate::grab::part_of;

/// A job takes at most so long for dabs when it is behind.
const LONGEST: Duration = Duration::from_millis(100);
/// So many points at once, between two looks at the clock.
const PORTION: usize = 2;

/// The shape that no stroke lies on yet, and what its object does to it. Strokes know the same one again.
pub(crate) type Fresh = Mutex<Option<(Arc<Shape>, Turn, Arc<Below>)>>;

/// A stroke that goes into a Sculpt step.
struct Sculpt {
    node: Name,
    id: Name,
    /// What the brush goes over, the object's sculpt so far.
    on: Arc<Shape>,
    strokes: Value,
    tiles: Value,
    opacity: f64,
    /// What strokes of Project go onto, and the objects which that is for this one.
    onto: Onto,
    targets: Value,
    fresh: Arc<Fresh>,
    laid: Option<Laid>,
}

/// What is laid so far.
struct Laid {
    hand: Hand,
    surface: Gauge,
    below: Arc<Below>,
    before: Clay,
    sculpting: Option<Sculpting>,
    /// So many points of it.
    points: usize,
    /// What it took the last time to make tiles of them and tell the scene.
    showing: Duration,
}

/// The shape that the strokes of an object lie on, or will lie on. None while the view shows another one.
pub(crate) fn below(part: &Part, node: &Name, goes_on: bool) -> Option<Arc<Shape>> {
    let shape = part.shape.shape()?;
    if part.node != *node {
        return None;
    }
    match &shape.kind {
        ShapeKind::Changed {
            of,
            change: Change::Tiles { .. },
        } if goes_on => Some(of.clone()),
        _ => Some(shape.clone()),
    }
}

impl Lays for Sculpt {
    fn go_on(&mut self, drawn: &Drawn, job: &Arc<Job>, desk: &Desk) -> Result<Reached> {
        let began = Instant::now();
        let mut now = match self.laid.take() {
            Some(now) => now,
            None => self.begin(&drawn.begins, job)?,
        };
        let changed = now.hand.follow(drawn, &now.surface)?;
        let (ready, stroke) = (now.hand.ready(), &now.hand.stroke);
        let mut new = changed && ready == 0;
        // behind the hand, no less time goes into dabs than into showing them
        let moment = MOMENT.max(now.showing.min(LONGEST));
        while now.points < ready {
            let to = ready.min(now.points + PORTION);
            let sculpting = match &mut now.sculpting {
                Some(sculpting) => sculpting,
                none => none.insert(Sculpting::new(job, &now.below, &now.before, stroke)?),
            };
            sculpting.lay(stroke, now.points..to)?;
            (now.points, new) = (to, true);
            if began.elapsed() > moment {
                break;
            }
        }
        let shows = Instant::now();
        if new && !stroke.points.is_empty() {
            if ready == 0 {
                // all of it can still change, so it is laid anew
                let clay = orrastra_sculpt::play(job, &now.below, &now.before, stroke)?;
                self.tell(drawn, desk, &now, stroke, &clay)?;
            } else {
                let stroke = Stroke {
                    points: stroke.points[..now.points].to_vec(),
                    ..stroke.clone()
                };
                let clay = now.sculpting.as_mut().context("nothing is laid")?.clay()?;
                self.tell(drawn, desk, &now, &stroke, &clay)?;
            }
            now.showing = shows.elapsed();
        }
        let reached = if now.points < ready {
            Reached::More
        } else {
            now.hand.reached(drawn)
        };
        self.laid = Some(now);
        Ok(reached)
    }

    fn end(&self) -> Option<End> {
        let (node, id) = (self.node.clone(), self.id.clone());
        let at = self.laid.as_ref()?.hand.stroke.points.last()?.at;
        Some(End { node, id, at })
    }

    fn look_ahead(&mut self, drawn: &Drawn, job: &Arc<Job>) -> Result<()> {
        let mut now = self.begin(&drawn.begins, job)?;
        now.hand.follow(drawn, &now.surface)?;
        let stroke = &now.hand.stroke;
        if stroke.points.is_empty() {
            return Ok(());
        }
        Sculpting::new(job, &now.below, &now.before, stroke)?.look_ahead(stroke)
    }
}

impl Sculpt {
    fn begin(&self, begins: &Stroke, job: &Arc<Job>) -> Result<Laid> {
        let strokes = Strokes::read(&self.strokes)?;
        let (below, before) = if strokes.is_empty() {
            let below = self.fresh(&begins.world).with(&self.onto);
            let none = Clay::on(&below);
            (below, none)
        } else {
            orrastra_sculpt::clay(job, &self.node, &self.on, &self.onto, &strokes, &self.tiles)?
        };
        let surface = if before.is_empty() {
            Gauge::new(&self.on)
        } else {
            let change = before.faded(self.opacity).change(&below);
            let of = self.on.clone();
            Gauge::new(&Shape::new(ShapeKind::Changed { of, change }, &"".into()))
        };
        Ok(Laid {
            hand: Hand::new(begins),
            surface,
            below,
            before,
            sculpting: None,
            points: 0,
            showing: Duration::ZERO,
        })
    }

    fn fresh(&self, world: &Turn) -> Arc<Below> {
        let mut fresh = lock(&self.fresh);
        match &*fresh {
            Some((of, seen, below)) if Arc::ptr_eq(of, &self.on) && seen == world => below.clone(),
            _ => {
                let below = Arc::new(Below::new(&self.on, world));
                *fresh = Some((self.on.clone(), *world, below.clone()));
                below
            }
        }
    }

    /// Gives the scene the stroke so far, and the node what it left: so nothing is played again.
    fn tell(&self, drawn: &Drawn, desk: &Desk, now: &Laid, stroke: &Stroke, clay: &Clay) -> Result<()> {
        let text = Value::Map(stroke.write()).write_short();
        let mut all = self.strokes.map().cloned().unwrap_or_default();
        all.set(&self.id, text.as_str().into());
        orrastra_sculpt::keep(&self.node, &now.below, &Strokes::read(&Value::Map(all))?, clay);
        let args = [
            ("stroke", text.as_str().into()),
            ("id", Value::Text(self.id.clone())),
            ("onto", self.targets.clone()),
            ("new", Value::Text(self.node.clone())),
        ];
        let made = || (&self.node, clay.shape(&now.below, self.opacity, &self.node));
        drawn.ask(desk, "sculpt_stroke", args, (!clay.is_empty()).then(made));
        Ok(())
    }
}

impl Inside {
    /// A stroke that goes into the object's last step when that is a Sculpt, or into a new one. None while the view shows another shape.
    pub(crate) fn sculpts(&self, parts: &Parts, part: &Part, brush: &Brush) -> Result<Option<Box<dyn Lays>>> {
        let object = &part.object;
        let scene = &self.now.scene;
        let Some(node) = scene.objects().get(object).and_then(|o| o.node()) else {
            return Ok(None);
        };
        let turn = &part.place.turn;
        let targets = match projects(brush) {
            true => onto_now(&self.now, object),
            false => vec![],
        };
        let goes_on = match projects(brush) {
            true => {
                let label = scene.label(object);
                ensure!(
                    !targets.is_empty(),
                    "Project has nothing to go onto. Pick the objects whose surface {label} is to take on, and {label} last"
                );
                projected_by(scene, object, turn, &targets)
            }
            false => sculpted_by(scene, object, turn),
        };
        let Some(on) = below(part, node, goes_on.is_some()) else {
            return Ok(None);
        };
        let setting = |id: &str| {
            let node = scene.nodes().get(goes_on.as_ref()?)?;
            node.setting(id).cloned()
        };
        let strokes = setting("strokes").unwrap_or(Value::Null);
        let onto = match &goes_on {
            _ if projects(brush) => self.onto(parts, part, goes_on.as_ref(), &targets)?,
            Some(node) => self.onto_before(parts, part, node, &strokes)?,
            None => Onto::default(),
        };
        Ok(Some(Box::new(Sculpt {
            on,
            strokes,
            onto,
            targets: Value::List(targets.into_iter().map(Value::Text).collect()),
            tiles: setting("tiles").unwrap_or(Value::Null),
            opacity: setting("opacity").as_ref().and_then(Value::number).unwrap_or(1.0),
            node: goes_on.unwrap_or_else(|| new_id(chance())),
            id: new_id(chance()),
            fresh: self.brushing.fresh.clone(),
            laid: None,
        })))
    }

    /// What the strokes that a Sculpt step has already went onto.
    pub(crate) fn onto_before(&self, parts: &Parts, part: &Part, node: &Name, strokes: &Value) -> Result<Onto> {
        if !Strokes::read(strokes)?.project() {
            return Ok(Onto::default());
        }
        if orrastra_core::onto_what_is_gone(&self.now.scene, node) {
            // one was deleted, and only the step has the shape that it left
            return orrastra_sculpt::went_onto(node)
                .ok_or_else(|| anyhow!("What was sculpted here is still being worked out. Try again in a moment"));
        }
        let targets = orrastra_core::went_onto(&self.now.scene, node);
        self.onto(parts, part, Some(node), &targets)
    }

    /// The shapes of these objects as they stand for the one that is sculpted. One that isn't shown is taken as `node` had it last.
    fn onto(&self, parts: &Parts, part: &Part, node: Option<&Name>, targets: &[Name]) -> Result<Onto> {
        let mut onto = Onto::default();
        for id in targets {
            let other = part_of(parts, id);
            let Some((other, shape)) = other.and_then(|other| Some((other, other.shape.shape()?))) else {
                let same = node.filter(|node| orrastra_core::went_onto(&self.now.scene, node) == targets);
                return same.and_then(orrastra_sculpt::went_onto).ok_or_else(|| {
                    let label = self.now.scene.label(id);
                    anyhow!("{label} isn't shown as a solid, so nothing can go onto it. Show it first")
                });
            };
            onto.add(part.back.of(&other.place), shape);
        }
        Ok(onto)
    }
}
