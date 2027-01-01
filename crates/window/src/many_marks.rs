// SPDX-License-Identifier: GPL-3.0-or-later
//! How very many picked points, edges and faces are drawn: all at once, from the net of their shape. A few are drawn one by one, see
//! `grab.rs`.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::Result;
use orrastra_core::{Among, Body, Camera, Job, Nets};
use orrastra_field::{Eye, HandleKind, Shape, Twin};
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, V3, minus, plus};
use orrastra_tools::eye_in;
use orrastra_ui::{Color, Rect, Ui, rect, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::grab::part_of;
use crate::overlays::{line_on_screen, on_screen};

/// So many lines and dots are drawn at most in one picture. Of more, some are left out evenly, and the corner of the view says so.
const MOST: usize = 60_000;
/// How much of its color is left to what the shape hides.
pub(crate) const BEHIND: f32 = 0.22;
/// So long is a piece of a line that is seen or hidden as a whole, in pixels, and so many pieces has a line at most.
pub(crate) const PIECE: f64 = 6.0;
pub(crate) const PIECES: f64 = 200.0;
/// The same where there are very many.
const ROUGH: f64 = 40.0;
const FEW: f64 = 16.0;
/// Parts in one piece of the work.
const SHARE: usize = 500;

#[derive(Default)]
pub(crate) struct ManyMarks {
    made: Option<Made>,
    coming: Option<(Of, Receiver<Vec<Drawn>>)>,
}

/// What was picked, on which shapes, and from where it was seen.
#[derive(Clone)]
struct Of {
    parts: Arc<[Anchor]>,
    on: Vec<Arc<Part>>,
    seen: (Camera, [f32; 2]),
}

struct Made {
    of: Of,
    drawn: Vec<Drawn>,
}

/// Lines and dots of one object, in the space of its shape: first what is seen, then what the shape hides.
#[derive(Default)]
struct Drawn {
    object: Name,
    lines: [Vec<[V3; 2]>; 2],
    dots: [Vec<V3>; 2],
}

impl Drawn {
    fn many(&self) -> usize {
        self.lines.iter().map(Vec::len).sum::<usize>() + self.dots.iter().map(Vec::len).sum::<usize>()
    }

    fn take(&mut self, more: Drawn) {
        for (mine, more) in self.lines.iter_mut().zip(more.lines) {
            mine.extend(more);
        }
        for (mine, more) in self.dots.iter_mut().zip(more.dots) {
            mine.extend(more);
        }
    }
}

fn shape_of(part: &Part) -> Option<&Arc<Shape>> {
    part.shape.shape()
}

impl Of {
    /// The same parts of the same shapes, from wherever.
    fn same_parts(&self, o: &Of) -> bool {
        let same = |(a, b): (&Arc<Part>, &Arc<Part>)| {
            let shapes = shape_of(a).zip(shape_of(b));
            a.object == b.object && shapes.is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        };
        Arc::ptr_eq(&self.parts, &o.parts) && self.on.len() == o.on.len() && self.on.iter().zip(&o.on).all(same)
    }

    fn same(&self, o: &Of) -> bool {
        // a moved object is seen from elsewhere
        let place = |(a, b): (&Arc<Part>, &Arc<Part>)| a.place == b.place;
        self.seen == o.seen && self.same_parts(o) && self.on.iter().zip(&o.on).all(place)
    }

    fn work_out(self, nets: &Nets, job: &Arc<Job>) -> Result<Vec<Drawn>> {
        let mut bodies = vec![];
        for part in &self.on {
            let Some(shape) = shape_of(part) else { continue };
            bodies.push(Body {
                object: part.object.clone(),
                label: part.object.clone(),
                known: nets.of(shape, job)?,
                place: part.place,
                sorts: Default::default(),
            });
        }
        let among = Among::new(bodies, &self.parts, &[]);
        let mut all = vec![];
        for (body, b) in among.bodies.iter().enumerate() {
            let part = self
                .on
                .iter()
                .find(|p| p.object == b.object)
                .expect("it was made of it");
            let eye = eye_in(&self.seen.0, [&part.place, &part.back], f64::from(self.seen.1[1]));
            // of a face its edges are drawn, and a dot in it
            let (mut lines, mut dots) = (vec![], vec![]);
            let mut taken = HashSet::new();
            for item in among.picked.iter().filter(|i| i.body == body) {
                match item.kind {
                    HandleKind::Edge => lines.extend(taken.insert(item.i).then_some(item.i)),
                    HandleKind::Face => {
                        let edges = b.known.net.faces[item.i as usize].edges.iter().copied();
                        lines.extend(edges.filter(|e| taken.insert(*e)));
                        dots.push(among.is(*item).at);
                    }
                    HandleKind::Point => dots.push(among.is(*item).at),
                }
            }
            let known = b.known.clone();
            let from_dots = lines.len().div_ceil(SHARE);
            let pieces = job.share(from_dots + dots.len().div_ceil(SHARE), move |i| {
                let mut drawn = Drawn::default();
                if let Some(i) = i.checked_sub(from_dots) {
                    let mut sight = known.twin.sight();
                    for at in dots.iter().skip(i * SHARE).take(SHARE) {
                        drawn.dots[usize::from(!sight.sees(&eye, *at))].push(*at);
                    }
                    return Ok(drawn);
                }
                for edge in lines.iter().skip(i * SHARE).take(SHARE) {
                    let line = &known.net.edges[*edge as usize].line;
                    let [seen, behind] = seen_and_behind(&known.twin, &eye, line, ROUGH, FEW);
                    drawn.lines[0].extend(seen.iter().flat_map(|l| l.windows(2)).map(|w| [w[0], w[1]]));
                    drawn.lines[1].extend(behind.iter().flat_map(|l| l.windows(2)).map(|w| [w[0], w[1]]));
                }
                Ok(drawn)
            })?;
            let mut drawn = Drawn {
                object: b.object.clone(),
                ..Drawn::default()
            };
            pieces.into_iter().for_each(|piece| drawn.take(piece));
            all.push(drawn);
        }
        Ok(all)
    }
}

/// Cuts a line on a shape into what is seen of it and what the shape hides. `long` is how long a piece is that is either, in
/// pixels, and `most` how many there are at most. Where a bevel or a round took an edge away, the line lies on that.
pub(crate) fn seen_and_behind(twin: &Twin, eye: &Eye, line: &[V3], long: f64, most: f64) -> [Vec<Vec<V3>>; 2] {
    let mut all: [Vec<Vec<V3>>; 2] = Default::default();
    let mut sight = twin.sight();
    let pixels = |w: &[V3]| {
        let far = (0..3).map(|i| (w[1][i] - w[0][i]).powi(2)).sum::<f64>().sqrt();
        far / eye.pixel(w[0]).min(eye.pixel(w[1])).max(1e-300)
    };
    let whole: f64 = line.windows(2).map(pixels).sum();
    let long = long.max(whole / most);
    let pieces: Vec<([V3; 2], f64, usize)> = line
        .windows(2)
        .map(|w| ([w[0], w[1]], pixels(w)))
        .map(|(w, wide)| (w, wide, (wide / long).ceil().clamp(1.0, most) as usize))
        .collect();
    let place = |[a, b]: [V3; 2], part: f64| -> V3 { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part) };
    // how far off the sharp edge it is drawn, at both ends of each piece. Where that can't be told it is as beside it
    let mut off: Vec<Option<V3>> = vec![];
    for (w, _, many) in &pieces {
        for i in 0..=*many {
            let p = place(*w, i as f64 / *many as f64);
            off.push(sight.drawn(p, minus(w[1], w[0])).map(|on| minus(on, p)));
        }
    }
    for i in 1..off.len() {
        off[i] = off[i].or(off[i - 1]);
    }
    for i in (1..off.len()).rev() {
        off[i - 1] = off[i - 1].or(off[i]);
    }
    let mut off = off.into_iter().map(Option::unwrap_or_default);
    let mut last = None;
    // whether the newest bit lies where it did on the sharp shape
    let mut is_sharp = false;
    // short bits of a round line are asked together
    let (mut asked, mut since) = (0, f64::INFINITY);
    for (w, wide, many) in pieces {
        let wide = wide / many as f64;
        let at = |i: f64| place(w, i / many as f64);
        let mut before = off.next().unwrap_or_default();
        for i in 0..many {
            if since + 0.5 * wide >= 0.5 * long {
                asked = usize::from(!sight.sees(eye, at(i as f64 + 0.5)));
                since = 0.0;
            }
            since += wide;
            let now = off.next().unwrap_or_default();
            let was_sharp = std::mem::replace(&mut is_sharp, before == [0.0; 3] && now == [0.0; 3]);
            let (a, b) = (plus(at(i as f64), before), plus(at(i as f64 + 1.0), now));
            before = now;
            let lines = &mut all[asked];
            match lines.last_mut().filter(|_| last == Some(asked)) {
                Some(line) if i > 0 && is_sharp && was_sharp => *line.last_mut().expect("it has two ends") = b,
                Some(line) => line.push(b),
                None => lines.push(vec![a, b]),
            }
            last = Some(asked);
        }
    }
    all
}

impl Inside {
    /// Draws all these. What isn't worked out yet comes with a later picture.
    pub(crate) fn many_marks(
        &mut self,
        ui: &mut Ui,
        i: usize,
        view: Rect,
        camera: &Camera,
        parts: &Parts,
        turns: bool,
    ) {
        let picked = self.now.parts.clone();
        let works = self.hand_works(ui);
        let marks = &mut self.grab.many;
        if let Some((of, coming)) = marks.coming.take() {
            match coming.try_recv() {
                Ok(drawn) => marks.made = Some(Made { of, drawn }),
                Err(TryRecvError::Empty) => marks.coming = Some((of, coming)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let mut on: Vec<Name> = vec![];
        for part in picked.iter() {
            let object = part.object.as_ref();
            if let Some(object) = object.filter(|o| on.last() != Some(o) && !on.contains(o)) {
                on.push(object.clone());
            }
        }
        let of = Of {
            parts: picked,
            on: on.iter().filter_map(|o| part_of(parts, o)).cloned().collect(),
            seen: (*camera, [view.w, view.h]),
        };
        // what was drawn stays until the new is there, or the marks would go out with each click and each change of the shape
        let known = marks.made.as_ref().is_some_and(|m| m.of.same(&of));
        if i == self.look.at && !known {
            let of_these = |m: &Made| works || turns && m.of.same_parts(&of);
            if marks.made.as_ref().is_some_and(of_these) {
                ui.again(0.05); // while the view turns or the hand works it stays as it was
            } else if marks.coming.is_none() {
                let (asks, nets) = (of.clone(), self.desk.nets().clone());
                let coming = self.work_out(move |job| asks.work_out(&nets, job));
                self.grab.many.coming = Some((of, coming));
            }
        }
        let shows = self.shows(i);
        let Some(made) = &self.grab.many.made else { return };
        let every = made.drawn.iter().map(Drawn::many).sum::<usize>().div_ceil(MOST).max(1);
        let mut n = 0;
        let mut counts = || {
            n += 1;
            n % every == 0
        };
        for drawn in made.drawn.iter().filter(|d| shows(&d.object)) {
            let Some(part) = part_of(parts, &drawn.object) else {
                continue;
            };
            for behind in [1, 0] {
                let color = if behind == 1 { t::AMBER.thin(BEHIND) } else { t::AMBER };
                for ends in drawn.lines[behind].iter().filter(|_| counts()) {
                    let ends = ends.map(|p| part.place.point(p));
                    if let Some([a, b]) = line_on_screen(camera, view, ends) {
                        ui.line(a, b, 2.0, color);
                    }
                }
                for at in drawn.dots[behind].iter().filter(|_| counts()) {
                    if let Some([x, y]) = on_screen(camera, view, part.place.point(*at)) {
                        dot(ui, [x, y], color);
                    }
                }
            }
        }
    }

    /// What the corner of the view says when not all that is picked is drawn.
    pub(crate) fn left_out_marks(&self) -> Option<String> {
        let made = self.grab.many.made.as_ref()?;
        let every = made.drawn.iter().map(Drawn::many).sum::<usize>().div_ceil(MOST);
        let picked = self.now.parts.len();
        (every > 1).then(|| format!("Picked points, edges, faces: {picked}, 1 in {every} drawn"))
    }
}

fn dot(ui: &mut Ui, [x, y]: [f32; 2], color: Color) {
    ui.fill(rect(x - 2.5, y - 2.5, 5.0, 5.0), color, 2.5);
}
