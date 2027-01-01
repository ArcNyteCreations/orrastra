// SPDX-License-Identifier: GPL-3.0-or-later
//! What brush strokes left on the shapes they were painted on, kept from one picture to the next: one more stroke is laid on what there
//! was, and one that is taken back is soon gone.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Gauge, changed};
use orrastra_geometry::{Bench, Coat, near::Triangles};
use orrastra_paint::{Gathered, Ground, Look, Strokes};
use orrastra_scene::V3;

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
    gathered: Gathered,
    /// None where nobody uses it now.
    coat: Option<Arc<Coat>>,
}

impl Coats {
    /// What these strokes leave on a shape. `old` is what there was before.
    pub fn find(&mut self, old: &Coats, on: &Source, strokes: &Strokes, bench: &Bench) -> Result<Arc<Coat>> {
        let all_known = || self.all.iter().chain(&old.all);
        let known = || all_known().filter(|one| one.on.key() == on.key());
        let same = known().find(|one| one.strokes.is(strokes)).cloned();
        let mut laid = match same {
            Some(laid) => laid,
            None => {
                let ground = known().next().map(|one| one.ground.clone());
                let ground = ground.map_or_else(|| Surface::new(on, bench).map(Arc::new), Ok)?;
                let (job, all) = (&bench.job, strokes.all());
                let shared = |one: &&Laid| {
                    let both = one.strokes.all().iter().zip(all);
                    both.filter(|(a, b)| Arc::ptr_eq(a, b)).count()
                };
                let nearest = known().max_by_key(shared).filter(|one| shared(one) > 0);
                let gathered = match (nearest, on) {
                    (Some(one), _) => one.gathered.with(job, &ground, all, None)?,
                    (None, Source::Shape(new)) => {
                        // the same strokes on the shape as it was before a cut was made or dragged
                        let before = all_known().filter(|one| shared(one) > 0).filter_map(|one| {
                            let Source::Shape(old) = &one.on else { return None };
                            let moved = changed(old, new);
                            Some((one, moved, moved.map_or(0.0, long)))
                        });
                        match before.min_by(|a, b| a.2.total_cmp(&b.2)) {
                            Some((one, moved, _)) => one.gathered.with(job, &ground, all, moved)?,
                            None => Gathered::new(job, &ground, all)?,
                        }
                    }
                    (None, Source::Geometry(_)) => Gathered::new(job, &ground, all)?,
                };
                Laid {
                    on: on.clone(),
                    ground,
                    strokes: strokes.clone(),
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
        Ok(coat)
    }

    /// Takes over what may be wanted again: the last few on each shape that still has paint.
    pub fn remember(&mut self, old: &Coats) {
        for one in &old.all {
            let here = self.all.iter().filter(|now| now.on.key() == one.on.key());
            let (many, known) = here.fold((0, false), |(n, k), now| (n + 1, k || now.strokes.is(&one.strokes)));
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
