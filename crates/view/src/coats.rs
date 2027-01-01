// SPDX-License-Identifier: GPL-3.0-or-later
//! What brush strokes left on the shapes they were painted on, kept from one picture to the next: one more stroke is laid on what there
//! was, and one that is taken back is soon gone.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Gauge, Stands, changed};
use orrastra_geometry::{Bench, Coat, near::Triangles};
use orrastra_nodes::{Anchor, hangs_on};
use orrastra_paint::{Gathered, Ground, Laid as Stroke, Look, Strokes, Went};
use orrastra_scene::{Matrix, V3, Value, back, flipped};

use crate::parts::Source;

/// So many earlier states of the paint on a shape are kept, for undo. They share all that is the same in them.
const KEPT: usize = 8;

#[derive(Clone, Default)]
pub(crate) struct Coats {
    /// The ones used last come first.
    all: Vec<Laid>,
}

#[derive(Clone)]
struct Laid {
    /// It is held so that no other can lie in its place.
    on: Source,
    ground: Arc<Surface>,
    strokes: Strokes,
    /// Those of them that hang on a face, by where they lie in memory.
    hung: AllHung,
    gathered: Gathered,
    /// None where nobody uses it now.
    coat: Option<Arc<Coat>>,
}

type AllHung = Arc<HashMap<usize, Hung>>;

/// A stroke that goes with the faces it was drawn on.
#[derive(Clone)]
struct Hung {
    /// As the layer has it.
    on: Value,
    /// From which of its points on it hangs on which.
    anchors: Arc<[(usize, Anchor)]>,
    went: Arc<[Went]>,
    /// The stroke as it lies there.
    now: Arc<Stroke>,
}

impl Hung {
    fn read(stroke: &Arc<Stroke>, on: &Value) -> Hung {
        Hung {
            on: on.clone(),
            anchors: hangs_on(on).into(),
            went: [].into(),
            now: stroke.clone(),
        }
    }

    /// The same on another shape.
    fn follow(&self, stroke: &Arc<Stroke>, stands: &mut Stands) -> Hung {
        let went: Arc<[Went]> = self
            .anchors
            .iter()
            .map(|(from, on)| (*from, went(on, stands)))
            .collect();
        let still: Vec<Went> = went.iter().map(|(from, _)| (*from, Matrix::NONE)).collect();
        // one that lies where it lay is the same stroke, so nothing of it is laid anew
        let (went, now) = if stroke.lies_alike(&went, &self.went) {
            (self.went.clone(), self.now.clone())
        } else if stroke.lies_alike(&went, &still) {
            (still.into(), stroke.clone())
        } else {
            let now = stroke.moved(&went).map_or_else(|| stroke.clone(), Arc::new);
            (went, now)
        };
        Hung {
            went,
            now,
            ..self.clone()
        }
    }
}

/// Where a face went since something was put on it. Nowhere when it is gone: then what was on it stays.
fn went(on: &Anchor, stands: &mut Stands) -> Matrix {
    let now = stands.find(&on.handle.of[on.on], on.rest, on.at);
    let (Ok(now), Some(then)) = (now, on.axes) else {
        return Matrix::NONE;
    };
    let turn = back(&flipped(&then)).map(|then| orrastra_scene::after(&flipped(&now.axes), &then));
    let Some(turn) = turn else { return Matrix::NONE };
    let was = orrastra_scene::way(&turn, on.at);
    Matrix {
        turn,
        at: std::array::from_fn(|k| now.at[k] - was[k]),
    }
}

/// The strokes as they lie on a shape now, and what those that hang on its faces hang on. `known` is from before.
fn lying(on: &Source, strokes: &Strokes, known: Option<&Laid>) -> (Arc<[Arc<Stroke>]>, AllHung) {
    let mut hung = HashMap::new();
    let Source::Shape(shape) = on else {
        return (strokes.all().into(), hung.into());
    };
    let mut stands = Stands::new(shape);
    let same = known.filter(|one| one.on.key() == on.key());
    let mut one = |(i, stroke): (usize, &Arc<Stroke>)| {
        let Some(hangs) = strokes.on(i) else {
            return stroke.clone();
        };
        let key = Arc::as_ptr(stroke).addr();
        let was = known.and_then(|one| one.hung.get(&key)).filter(|was| was.on == *hangs);
        let now = match was {
            Some(was) if same.is_some() => was.clone(),
            Some(was) => was.follow(stroke, &mut stands),
            None => Hung::read(stroke, hangs).follow(stroke, &mut stands),
        };
        let lies = now.now.clone();
        hung.insert(key, now);
        lies
    };
    let all = strokes.all().iter().enumerate().map(&mut one).collect();
    (all, hung.into())
}

impl Coats {
    /// What these strokes leave on a shape. `old` is what there was before.
    pub fn find(&mut self, old: &Coats, on: &Source, strokes: &Strokes, bench: &Bench) -> Result<Arc<Coat>> {
        let all_known = || self.all.iter().chain(&old.all);
        let known = || all_known().filter(|one| one.on.key() == on.key());
        let same = known().find(|one| one.strokes.is(strokes)).cloned();
        let mut begun = None;
        let mut laid = match same {
            Some(laid) => laid,
            None => {
                let ground = known().next().map(|one| one.ground.clone());
                let ground = ground.map_or_else(|| Surface::new(on, bench).map(Arc::new), Ok)?;
                let job = &bench.job;
                let shared = |one: &&Laid| one.strokes.shared(strokes);
                // what it has beyond those would have to go first
                let near = |one: &&Laid| (shared(one), Reverse(one.strokes.all().len()));
                let nearest = known().max_by_key(near).filter(|one| shared(one) > 0);
                // all pictures of a stroke that is being drawn are laid on the one before it
                if let Some(one) = nearest.filter(|one| shared(one) == one.strokes.all().len()) {
                    begun = Some(one.clone());
                }
                // or the same strokes on the shape as it was before a cut was made or dragged
                let nearest = nearest.map(|one| (one, None)).or_else(|| {
                    let Source::Shape(new) = on else { return None };
                    let before = all_known().filter(|one| shared(one) > 0).filter_map(|one| {
                        let Source::Shape(old) = &one.on else { return None };
                        Some((one, changed(old, new)))
                    });
                    before.min_by(|a, b| a.1.map_or(0.0, long).total_cmp(&b.1.map_or(0.0, long)))
                });
                let (all, hung) = lying(on, strokes, nearest.map(|(one, _)| one));
                // and what such a picture had of it stays too
                let last = known().find(|one| {
                    let many = one.strokes.all().len();
                    begun.is_some() && many == strokes.all().len() && shared(one) + 1 == many
                });
                let gathered = match (nearest, last) {
                    (Some((one, None)), Some(last)) => one.gathered.grown(job, &ground, &all, &last.gathered)?,
                    (Some((one, moved)), _) => one.gathered.with(job, &ground, &all, moved)?,
                    (None, _) => Gathered::new(job, &ground, &all)?,
                };
                Laid {
                    on: on.clone(),
                    ground,
                    strokes: strokes.clone(),
                    hung,
                    gathered,
                    coat: None,
                }
            }
        };
        let coat = laid.coat.take().unwrap_or_else(|| Arc::new(laid.gathered.coat()));
        laid.coat = Some(coat.clone());
        self.all
            .retain(|one| one.on.key() != on.key() || !one.strokes.is(strokes));
        self.all.insert(0, laid);
        if let Some(begun) = begun {
            self.all
                .retain(|one| one.on.key() != on.key() || !one.strokes.is(&begun.strokes));
            self.all.insert(1, begun);
        }
        Ok(coat)
    }

    /// Takes over what may be wanted again: the last few on each shape that still has paint.
    pub fn remember(&mut self, old: &Coats) {
        for one in &old.all {
            let here = self.all.iter().filter(|now| now.on.key() == one.on.key());
            let (many, known) = here.fold((0, false), |(n, k), now| {
                // or it was this one with a stroke, a path or a brush that is being changed
                let (all, was) = (now.strokes.all().len(), one.strokes.all().len());
                let grew = all == was && now.strokes.shared(&one.strokes) + 1 == all;
                (n + 1, k || grew || now.strokes.is(&one.strokes))
            });
            if (1..KEPT).contains(&many) && !known {
                self.all.push(Laid {
                    coat: None,
                    ..one.clone()
                });
            }
        }
    }
}

/// Where the surface is that paint lies on.
enum Surface {
    Shape(Box<Gauge>),
    Faces(Triangles, [V3; 2]),
}

impl Surface {
    fn new(on: &Source, bench: &Bench) -> Result<Surface> {
        match on {
            Source::Shape(shape) => {
                let gauge = Gauge::new(shape);
                ensure!(
                    !gauge.is_endless(),
                    "strokes can't lie on a shape without an end. Cut it to a size first"
                );
                Ok(Surface::Shape(Box::new(gauge)))
            }
            Source::Geometry(geometry) => {
                let held = geometry.held(bench)?;
                let mut all = held.place.iter();
                let first = *all.next().context("strokes need a surface, and there is nothing")?;
                let around = all.fold([first; 2], |[low, high], p| {
                    [
                        std::array::from_fn(|k| low[k].min(p[k])),
                        std::array::from_fn(|k| high[k].max(p[k])),
                    ]
                });
                Ok(Surface::Faces(Triangles::new(&held, &|| bench.job.check())?, around))
            }
        }
    }
}

impl Ground for Surface {
    fn bounds(&self) -> [V3; 2] {
        match self {
            Surface::Shape(gauge) => gauge.whole(),
            Surface::Faces(_, around) => *around,
        }
    }

    fn look(&self) -> Box<dyn Look + '_> {
        match self {
            Surface::Shape(gauge) => Box::new(AtShape {
                // far less than the finest brush, and far more than the last digit
                step: 1e-6 * long(gauge.size()).max(1e-3),
                probe: gauge.probe(),
            }),
            Surface::Faces(faces, _) => Box::new(AtFaces(faces)),
        }
    }
}

fn long([low, high]: [V3; 2]) -> f64 {
    (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max)
}

struct AtShape<'a> {
    probe: orrastra_field::Probe<'a>,
    step: f64,
}

impl Look for AtShape<'_> {
    fn is_near(&mut self, at: V3, far: f64) -> bool {
        let [low, high] = self.probe.look(at, far);
        low <= 0.0 && high >= 0.0
    }

    fn out(&mut self, at: V3) -> V3 {
        self.probe.normal(at, self.step)
    }
}

struct AtFaces<'a>(&'a Triangles);

impl Look for AtFaces<'_> {
    fn is_near(&mut self, at: V3, far: f64) -> bool {
        self.0.nearest(at).is_some_and(|on| on.far <= far * far)
    }

    fn out(&mut self, at: V3) -> V3 {
        self.0.nearest(at).map_or([0.0; 3], |on| self.0.normal(on.triangle))
    }
}
