// SPDX-License-Identifier: GPL-3.0-or-later
//! The Shape tool: points, edges and faces of a shape light up under the pointer, and a click picks them. What is under it and how
//! it is drawn are worked out in jobs; the window shows what is known.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use orrastra_core::{Camera, Editor, Job, SHAPE, command, hidden_as_written, read_hidden};
use orrastra_field::{Eye, HandleKind, Kinds, Reached, Shape, Standing, Twin};
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, Turn, V3, Value, flipped, unit, way};
use orrastra_tools::{Held, Let, eye_in};
use orrastra_ui::{Color, Rect, Ui, rect, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::many_marks::{BEHIND, ManyMarks, PIECE, PIECES, seen_and_behind};
use crate::overlays::{HOVER, line_on_screen, on_screen};
use crate::picking::Spot;
use crate::pulling::is_face;
use crate::side::shown_unit;
use crate::view::pointer;

/// A point or an edge lights up from this far, in points.
const REACH: f64 = 8.0;
/// Of so many objects at most in one place, the nearest.
const OBJECTS: usize = 4;
/// So many picked parts are drawn one by one. Of more, all but the active one are drawn together.
const MARKS: usize = 200;
/// Marks that take longer than this stay as they are while the hand changes the shape: working them out at each move holds up the picture.
const QUICK: Duration = Duration::from_millis(20);
/// Between the stripes of a face, in points. More where it fills the view.
const APART: f64 = 9.0;
const STRIPED: f64 = 5000.0; // looks

/// What a click can pick.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub object: Name,
    /// The part of it. None: all of it.
    pub grip: Option<Arc<Grip>>,
}

/// A point, an edge or a face that can be picked.
#[derive(Debug)]
pub(crate) struct Grip {
    pub anchor: Anchor,
    /// Which way its sides face, in the shape's space.
    pub outs: Vec<V3>,
    /// Which of these belong to the solid that made it. It lies on the others.
    pub own: Vec<bool>,
    /// It is picked, so it stays where it is: of an edge that was cut apart this half.
    is_picked: bool,
    /// Of a round wall, in meters.
    radius: Option<f64>,
    /// Of a face: it is a plane.
    pub flat: bool,
}

impl Found {
    pub fn whole(object: Name) -> Found {
        Found { object, grip: None }
    }

    /// The same thing, wherever on it.
    pub fn same(&self, o: &Found) -> bool {
        let same = |a: &Arc<Grip>, b: &Arc<Grip>| {
            let place = !(a.is_picked && b.is_picked) || a.anchor.rest == b.anchor.rest;
            a.anchor.handle == b.anchor.handle && place
        };
        self.object == o.object
            && match (&self.grip, &o.grip) {
                (Some(a), Some(b)) => same(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}

impl Grip {
    pub fn icon(&self) -> &'static str {
        match self.anchor.handle.kind {
            HandleKind::Point => "vertexsel",
            HandleKind::Edge => "edgesel",
            HandleKind::Face => "facesel",
        }
    }
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shapes that were asked last, made ready to find their handles.
#[derive(Default)]
pub(crate) struct Twins(Mutex<VecDeque<Ready>>);

/// A second who asks waits for the first, in place of doing it twice.
type Ready = (Arc<Shape>, Arc<OnceLock<Twin>>);

impl Twins {
    const KEPT: usize = 16;

    /// Not on the window's thread: getting a big shape ready takes a while.
    pub fn with<T>(&self, shape: &Arc<Shape>, what: impl FnOnce(&Twin) -> T) -> T {
        let twin = {
            let mut all = lock(&self.0);
            let at = all.iter().position(|(s, _)| Arc::ptr_eq(s, shape));
            let one = at.and_then(|i| all.remove(i));
            let one = one.unwrap_or_else(|| (shape.clone(), Arc::default()));
            all.push_front(one.clone());
            all.truncate(Self::KEPT);
            one.1
        };
        what(twin.get_or_init(|| Twin::new(shape)))
    }
}

/// What the Shape tool knows.
#[derive(Default)]
pub(crate) struct Grab {
    pub twins: Arc<Twins>,
    /// Its key is down, where on the keyboard that is, and the tool from before.
    key: Option<(Held, String, Option<&'static str>)>,
    /// The same for the key of Only Origins.
    origins: Option<(Held, String)>,
    /// What lit up when the button went down.
    pub under_hand: Option<Found>,
    /// What the person has put out of the way, at which version of the scene.
    pub away: (Arc<[Value]>, Arc<[Anchor]>),
    /// What the arrow keys have gone to, as long as the mouse stays there. And what they are about to find.
    walked: Option<([f32; 2], Found)>,
    walks: Option<Receiver<Option<Found>>>,
    /// What is lit or picked, ready to be drawn.
    marks: Vec<Mark>,
    coming: Vec<(Asked, Receiver<Mark>)>,
    /// How long the last one took.
    took: Duration,
    pub many: ManyMarks,
    /// From where the view looked in the last picture, and how big it was.
    seen: Option<(Camera, [f32; 2])>,
}

/// What has to be drawn: a handle of a shape, a face as it is seen from here.
#[derive(Clone)]
struct Asked {
    found: Found,
    shape: Arc<Shape>,
    /// For an edge or a face. A point is the same from everywhere.
    seen: Option<(Camera, [f32; 2])>,
}

/// How it is drawn, in the space of the shape.
struct Mark {
    of: Asked,
    /// The part as it was found on this shape. None when it isn't there.
    now: Option<Arc<Grip>>,
    at: V3,
    stands: Stands,
    lines: Vec<Vec<V3>>,
    /// Those that the shape itself hides.
    behind: Vec<Vec<V3>>,
    /// Out of it, and one that lies in it.
    ways: Option<[V3; 2]>,
    /// How long that was.
    took: Duration,
}

#[derive(Clone, Copy, PartialEq)]
enum Stands {
    Here,
    /// Something was cut away or joined on there.
    Covered,
    Gone,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.found.same(&o.found) && Arc::ptr_eq(&self.shape, &o.shape) && self.seen == o.seen
    }

    /// Works out how it is drawn. `eye` is where it is seen from now.
    fn work_out(self, twins: &Arc<Twins>, eye: Eye, job: &Arc<Job>) -> anyhow::Result<Mark> {
        let began = Instant::now();
        let grip = self.found.grip.clone();
        let anchor = &grip.as_ref().expect("only parts are asked for").anchor;
        let reached = twins.with(&self.shape, |twin| twin.shows(&anchor.handle, anchor.on, anchor.rest));
        let mark = |at, stands, lines| Mark {
            of: self.clone(),
            now: None,
            at,
            stands,
            lines,
            behind: vec![],
            ways: None,
            took: began.elapsed(),
        };
        let reached = match reached {
            Standing::Here(reached) => *reached,
            Standing::Several(mut all) => all.swap_remove(0),
            Standing::Covered(at) => return Ok(mark(at, Stands::Covered, vec![])),
            Standing::Gone(_) => return Ok(mark(anchor.at, Stands::Gone, vec![])),
        };
        let [lines, behind] = match self.seen {
            _ if anchor.handle.kind == HandleKind::Edge => {
                let fine = 0.3 * eye.pixel(reached.at);
                twins.with(&self.shape, |twin| {
                    seen_and_behind(twin, &eye, &twin.line(&reached, fine), PIECE, PIECES)
                })
            }
            Some((_, size)) => [stripes(&self.shape, twins, eye, size, &reached, job)?, vec![]],
            None => [vec![], vec![]],
        };
        let out = |sum: V3, n: &V3| std::array::from_fn(|i| sum[i] + n[i]);
        let out = unit(reached.out.iter().fold([0.0; 3], out));
        let cross =
            |a: V3, b: V3| std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3]);
        let along = match reached.out[..] {
            [a, b] => cross(a, b),
            _ => reached.axes[0],
        };
        let at = reached.at;
        Ok(Mark {
            ways: out.map(|out| [out, along]),
            behind,
            now: Some(Arc::new(grip_of(&self.found.object, reached))),
            ..mark(at, Stands::Here, lines)
        })
    }
}

/// Slanted lines over a face where it is seen.
fn stripes(
    shape: &Arc<Shape>,
    twins: &Arc<Twins>,
    eye: Eye,
    [w, h]: [f32; 2],
    face: &Reached,
    job: &Arc<Job>,
) -> anyhow::Result<Vec<Vec<V3>>> {
    // what the view shows of the box around the shape
    let [low, high] = twins.with(shape, |twin| twin.gauge().size());
    let (mut least, mut most) = ([f64::MAX; 2], [f64::MIN; 2]);
    let half = [f64::from(w) / 2.0, f64::from(h) / 2.0];
    for corner in 0..8 {
        let p: V3 = std::array::from_fn(|i| if corner >> i & 1 == 0 { low[i] } else { high[i] });
        let ahead: f64 = (0..3).map(|i| (p[i] - eye.from[i]) * eye.ahead[i]).sum();
        let seen = eye.sees(p);
        for i in 0..2 {
            // a corner behind the person can be seen anywhere
            let [a, b] = match eye.flat || ahead > 1e-6 {
                true => [seen[i]; 2],
                false => [-half[i], half[i]],
            };
            (least[i], most[i]) = (least[i].min(a), most[i].max(b));
        }
    }
    let (least, most) = (
        [0, 1].map(|i| least[i].max(-half[i])),
        [0, 1].map(|i| most[i].min(half[i])),
    );
    let size = [0, 1].map(|i| most[i] - least[i]);
    if size.iter().any(|s| *s <= 0.0) {
        return Ok(vec![]);
    }
    let apart = APART.max((size[0] * size[1] / STRIPED).sqrt());
    // each goes up to the right, and begins at the left or the lower side
    let step = apart * std::f64::consts::SQRT_2;
    let many = ((size[0] + size[1]) / step).ceil() as usize;
    let name = face.handle.of[0].clone();
    let plane = twins.with(shape, |twin| twin.plane(face));
    let (shape, twins) = (shape.clone(), twins.clone());
    let all = job.share(many, move |i| {
        let from = (i as f64 + 0.5) * step - size[1]; // along the lower side, or before it
        let a = [from.max(0.0), (-from).max(0.0)];
        let long = (size[0] - a[0]).min(size[1] - a[1]);
        if long <= 0.0 {
            return Ok(vec![]);
        }
        let a = [least[0] + a[0], least[1] + a[1]];
        let ends = [a, [a[0] + long, a[1] + long]];
        Ok(twins.with(&shape, |twin| twin.stripe(&eye, ends, apart, &name, plane)))
    })?;
    Ok(all.into_iter().flatten().collect())
}

impl Spot {
    /// In points from the middle of the view.
    fn pixel(&self, at: [f64; 2]) -> [f64; 2] {
        at.map(|x| x / self.point)
    }

    /// The objects the pointer meets or passes closely, the nearest first, and not all where there are many.
    pub fn near(&self, slack: [f64; 2], counts: impl Fn(&Part) -> bool) -> Vec<&Arc<Part>> {
        let [from, to] = self.camera.ray(self.at);
        let hits = self.parts.hits(from, to, slack, &counts);
        let mut near: Vec<&Arc<Part>> = hits.iter().map(|(_, part)| *part).take(OBJECTS).collect();
        // an edge against what lies behind is also met from just beside the shape
        for part in self.parts.near(from, to, slack, counts) {
            if near.len() < 2 * OBJECTS && !near.iter().any(|n| Arc::ptr_eq(n, part)) {
                near.push(part);
            }
        }
        near
    }

    /// Whether an object lies before a place, as it is seen from here.
    pub fn is_before(&self, part: &Arc<Part>, at: V3) -> bool {
        let [x, y, _] = self.camera.place(at);
        let [from, way] = self.camera.ray([x, y]);
        let far: f64 = (0..3).map(|i| (at[i] - from[i]) * way[i]).sum();
        let least = far - 2.0 * self.point * self.camera.half_at(at);
        part.hit(from, way, [0.0; 2]).is_some_and(|hit| hit < least)
    }

    /// The points, edges and faces under the pointer, the likeliest first.
    pub fn handles(&self, kinds: Kinds) -> Vec<Found> {
        self.handles_within(kinds, REACH)
    }

    /// The same from so many points around it.
    pub fn handles_within(&self, kinds: Kinds, reach: f64) -> Vec<Found> {
        let near = self.near(self.camera.wide(reach * self.point), |p| self.counts(p));
        let mut all: Vec<(HandleKind, f64, Found)> = vec![];
        for part in &near {
            let Some(shape) = part.shape.shape().filter(|_| self.lights(part)) else {
                continue;
            };
            let eye = eye_in(&self.camera, [&part.place, &part.back], 2.0 / self.point);
            let away = self.away_on(&part.object);
            let found = self
                .twins
                .with(shape, |twin| twin.under(&eye, self.pixel(self.at), reach, kinds));
            let is_away = |one: &Reached| {
                let mut same = away.iter().filter(|a| a.handle == one.handle).peekable();
                // the other half of an edge that was cut apart has the same name
                same.peek().is_some() && {
                    let known = self.nets.now(shape, || false).ok();
                    let which = |p| known.as_ref().map(|known| known.which(&one.handle, p));
                    same.any(|a| which(a.at) == which(one.at))
                }
            };
            let found = found.into_iter().filter(|one| !is_away(one));
            for one in found {
                let at = part.place.point(one.at);
                let [x, y, _] = self.camera.place(at);
                let hidden = near
                    .iter()
                    .any(|other| !Arc::ptr_eq(other, part) && self.is_before(other, at));
                if !hidden {
                    let off = (x - self.at[0]).hypot(y - self.at[1]);
                    all.push((one.handle.kind, off, found_of(part, one)));
                }
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        all.into_iter().map(|(.., found)| found).collect()
    }

    /// The next handle from a place in the view one way: the nearest that lies more that way than aside.
    fn next(mut self, kinds: Kinds, now: Option<&Found>, [side, up]: [f64; 2]) -> Option<Found> {
        const STEP: f64 = 12.0;
        let from = self.at;
        for i in 1..=80 {
            let far = f64::from(i) * STEP;
            let mut best: Option<(f64, Found)> = None;
            let wide = i.min(5);
            for k in -wide..=wide {
                let aside = far * 0.8 * f64::from(k) / f64::from(wide);
                let by = [side * far + up * aside, up * far + side * aside];
                self.at = [0, 1].map(|k| from[k] + by[k] * self.point);
                if self.at[1].abs() > 1.0 {
                    continue;
                }
                let found = self.handles(kinds).into_iter();
                let mut other = found.filter(|f| now.is_none_or(|now| !f.same(now)));
                if let Some(found) = other.next()
                    && best.as_ref().is_none_or(|(b, _)| aside.abs() < *b)
                {
                    best = Some((aside.abs(), found));
                }
            }
            if let Some((_, found)) = best {
                return Some(found);
            }
        }
        None
    }
}

pub(crate) fn part_of<'a>(parts: &'a Parts, object: &Name) -> Option<&'a Arc<Part>> {
    parts.all.get(*parts.places.get(object)? as usize)
}

pub(crate) fn found_of(part: &Part, one: Reached) -> Found {
    Found {
        object: part.object.clone(),
        grip: Some(Arc::new(grip_of(&part.object, one))),
    }
}

fn grip_of(object: &Name, one: Reached) -> Grip {
    Grip {
        outs: one.out.clone(),
        own: one.own(),
        radius: one.radius,
        flat: one.flat,
        is_picked: false,
        anchor: anchor_on(object, one),
    }
}

pub(crate) fn anchor_of(part: &Part, one: Reached) -> Anchor {
    anchor_on(&part.object, one)
}

fn anchor_on(object: &Name, one: Reached) -> Anchor {
    Anchor {
        object: Some(object.clone()),
        handle: one.handle,
        on: one.on,
        rest: one.rest,
        at: one.at,
        axes: Some(one.axes),
        out: (one.out.len() == 1).then(|| one.out[0]),
    }
}

impl Inside {
    /// Which kinds light up now. None when another tool is in the hand, or a field waits for an object.
    pub(crate) fn grabs(&self) -> Option<Kinds> {
        let only = self.look.only;
        let is = |kind| only.is_none_or(|only| only == kind);
        let on = self.look.tool == Some(SHAPE) && self.dropper.is_none();
        on.then(|| Kinds {
            points: is(HandleKind::Point),
            edges: is(HandleKind::Edge),
            faces: is(HandleKind::Face),
        })
    }

    /// The key of the Shape tool. Tapped it switches there or back, held it lends the tool until it is let go of.
    pub(crate) fn shape_key(&mut self, ui: &mut Ui, view: bool) {
        if let Some((held, key, before)) = self.grab.key.take() {
            if ui.input.down.contains(&key) && !ui.away {
                self.grab.key = Some((held, key, before));
            } else if held.let_go(ui.input.time) == Let::Lent && self.look.tool == Some(SHAPE) {
                self.look.tool = before;
                ui.again(0.0);
            }
        }
        self.kind_keys(ui);
        if !view || ui.focus.is_some() {
            return;
        }
        let Some(command) = command("tool_shape") else { return };
        let chosen = self.chosen.clone();
        if chosen.keys(command).iter().any(|k| !k.is_empty() && ui.key(k)) {
            let before = self.look.tool;
            if before == Some(SHAPE) {
                self.look.tool = None;
            } else {
                self.go(ui, command.id);
                // The newest that is down, whatever letter it types. None is when it was let go of before this picture: a tap, however
                // long the next picture takes.
                let key = ui.input.down.last().cloned();
                self.grab.key = key.map(|key| (Held::down(ui.input.time), key, before));
            }
            ui.again(0.0);
        }
        if self.look.tool == Some(SHAPE) {
            let written = hidden_as_written(&self.now.scene);
            // two empty lists are the same, too
            if !Arc::ptr_eq(&self.grab.away.0, &written) && self.grab.away.0.len() + written.len() > 0 {
                let read = read_hidden(&written).into();
                self.grab.away = (written, read);
            }
            self.part_keys(ui);
            self.bevel_waits(ui);
        }
        self.brush_keys(ui);
        self.stroke_keys(ui);
    }

    /// 1, 2 and 3 as the bar below promises them for as long as the Shape tool is on, also with the mouse still on its button. Only the
    /// node editor and a field that is written in have them for themselves.
    fn kind_keys(&mut self, ui: &mut Ui) {
        let elsewhere = ui.is_typing() || self.drag.is_some() || matches!(self.here(ui), Some((_, Editor::Nodes)));
        if self.look.tool != Some(SHAPE) || elsewhere {
            return;
        }
        for (key, id) in [("1", "shape_points"), ("2", "shape_edges"), ("3", "shape_faces")] {
            if ui.key(key) {
                self.go(ui, id);
                self.turn_parts();
                ui.again(0.0);
            }
        }
    }

    /// The key of Only Origins: a tap switches it, held down it lends it. Escape leaves it.
    pub(crate) fn origins_key(&mut self, ui: &mut Ui, view: bool) {
        if let Some((mut held, key)) = self.grab.origins.take() {
            if self.drag.is_some() {
                held.used();
            }
            if ui.input.down.contains(&key) && !ui.away {
                self.grab.origins = Some((held, key));
            } else if held.let_go(ui.input.time) == Let::Lent {
                self.look.only_origins = false;
                ui.again(0.0);
            }
        }
        let Some(command) = command("toggle_only_origins").filter(|_| view && ui.focus.is_none()) else {
            return;
        };
        let chosen = self.chosen.clone();
        if chosen.keys(command).iter().any(|k| !k.is_empty() && ui.key(k)) {
            self.go(ui, command.id);
            if self.look.only_origins {
                // none is when it was let go of before this picture: a tap, however long the next one takes
                let key = ui.input.down.last().cloned();
                self.grab.origins = key.map(|key| (Held::down(ui.input.time), key));
            }
        }
        if self.look.only_origins && self.look.aim.is_none() && !self.is_placing() && ui.key("Escape") {
            self.look.only_origins = false;
            ui.again(0.0);
        }
    }

    /// The key that is held down for the handles did something, so letting it go ends them.
    pub(crate) fn used_grab(&mut self) {
        if let Some((held, ..)) = &mut self.grab.key {
            held.used();
        }
    }

    /// Picks what a click has found: a part, or objects as a whole.
    pub(crate) fn pick_found(&mut self, found: &[Found], how: &'static str) {
        self.used_grab();
        let parts: Vec<Anchor> = found
            .iter()
            .filter_map(|f| Some(f.grip.as_ref()?.anchor.clone()))
            .collect();
        if parts.is_empty() {
            let objects: Vec<Name> = found.iter().map(|f| f.object.clone()).collect();
            return self.select(&objects, how);
        }
        self.pick_parts(parts, how);
    }

    /// Takes the part a drag began on, if it is one of what the hand is at. With anything else behind, a box begins there.
    pub(crate) fn part_under_hand(&mut self, parts: &Parts) -> Option<Found> {
        let on = self.lit_objects(parts);
        let counts = |f: &Found| f.grip.is_some() && on.as_ref().is_none_or(|on| on.contains(&f.object));
        let found = self.clicked_here().or_else(|| self.pressed_on()).filter(counts)?;
        self.grab.under_hand = None;
        Some(found)
    }

    /// Why a drag on a part that lit up draws a box all the same: the hand is at other objects. Said once.
    pub(crate) fn says_why_a_box(&mut self, parts: &Parts) {
        let Some(on) = self.lit_objects(parts) else { return };
        let Some(found) = self
            .pressed_on()
            .filter(|f| f.grip.is_some() && !on.contains(&f.object))
        else {
            return;
        };
        (self.grab.under_hand, self.picking.pressed) = (None, None);
        let label = |id| self.now.scene.label(id);
        let picked = match &on[..] {
            [one] => format!("{} is picked", label(one)),
            _ => "Other objects are picked".into(),
        };
        let here = label(&found.object);
        self.desk.note(&format!(
            "{picked}, so this drag draws a box to pick with. To pull {here}, click it first"
        ));
    }

    /// What lay under the pointer when the button went down.
    pub(crate) fn pressed_on(&self) -> Option<Found> {
        let known = || {
            let pressed = self.picking.pressed.as_ref()?;
            let (_, found) = self.picking.under.as_ref().filter(|(spot, _)| spot.same(pressed))?;
            found.first().cloned()
        };
        self.grab.under_hand.clone().or_else(known)
    }

    /// The part that the click before this one picked, when the button went down in the same place again: there lights up what lies
    /// behind it, but the hand holds what it has just picked.
    fn clicked_here(&self) -> Option<Found> {
        let pressed = self.picking.pressed.as_ref()?;
        let (_, deep) = self.picking.deep.as_ref().filter(|d| d.0.goes_on(pressed))?;
        let (_, found) = self
            .picking
            .under
            .as_ref()
            .filter(|(spot, _)| spot.same_place(pressed))?;
        let is_picked = |f: &&Found| {
            let name = f.grip.as_ref().map(|g| g.anchor.name());
            self.now.parts.iter().any(|p| Some(p.name()) == name)
        };
        let picked = found.iter().find(is_picked).or_else(|| found.get(*deep))?;
        picked.grip.is_some().then(|| picked.clone())
    }

    /// A picked part as it is on the shape that is shown now: the shape may have changed since it was picked.
    pub(crate) fn stands_of(&self, picked: &Anchor) -> Option<Found> {
        // two halves of an edge that was cut apart have one name
        let is = |m: &&Mark| {
            let of = m.of.found.grip.as_ref().map(|g| (&g.anchor.handle, g.anchor.rest));
            Some(&m.of.found.object) == picked.object.as_ref() && of == Some((&picked.handle, picked.rest))
        };
        let now = self.grab.marks.iter().find(is)?.now.as_ref()?;
        Some(Found {
            object: picked.object.clone()?,
            grip: Some(now.clone()),
        })
    }

    /// Whether the keys chose what is lit, and the mouse is still where it was then.
    pub(crate) fn walks_handles(&mut self, mouse: [f32; 2]) -> bool {
        let walked = self.grab.walked.take();
        self.grab.walked = walked.filter(|(at, _)| *at == mouse && self.look.tool == Some(SHAPE));
        if let Some((_, found)) = &self.grab.walked {
            self.picking.hover = Some(found.clone());
        }
        self.grab.walked.is_some()
    }

    /// The arrows go from one part to the next, and Enter picks it.
    pub(crate) fn walk_handles(&mut self, ui: &mut Ui, view: Rect, mouse: [f32; 2], parts: &Parts) {
        let Some(kinds) = self.grabs() else {
            self.grab.walks = None;
            return;
        };
        if let Some(coming) = &self.grab.walks {
            match coming.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(found) => {
                    self.grab.walks = None;
                    match found {
                        Some(found) => self.grab.walked = Some((mouse, found)),
                        None => self.desk.note("There is nothing more to go to that way"),
                    }
                    ui.again(0.0);
                }
                Err(TryRecvError::Disconnected) => self.grab.walks = None,
            }
        }
        for (key, to) in [
            ("Right", [1.0, 0.0]),
            ("Left", [-1.0, 0.0]),
            ("Up", [0.0, 1.0]),
            ("Down", [0.0, -1.0]),
        ] {
            if ui.key(key) && self.grab.walks.is_none() {
                let mut spot = self.spot(ui, view, mouse, parts);
                let now = self.picking.hover.clone().filter(|f| f.grip.is_some());
                let place = now.as_ref().and_then(|f| self.place_of(f, parts));
                spot.at = match place {
                    Some(at) => std::array::from_fn(|i| spot.camera.place(at)[i]),
                    None => pointer(ui, view, mouse).at,
                };
                let walks = self.work_out(move |_| Ok(spot.next(kinds, now.as_ref(), to)));
                self.grab.walks = Some(walks);
            }
        }
        for (key, how) in [("Return", "new"), ("Shift+Return", "click")] {
            let lit = self.grab.walked.as_ref().map(|(_, found)| found.clone());
            if let Some(found) = lit.filter(|_| ui.key(key)) {
                self.pick_all(std::slice::from_ref(&found), how);
            }
        }
    }

    /// Where a picked part is now, in the space of its shape. None until that is known.
    pub(crate) fn part_at(&self, picked: &Anchor) -> Option<V3> {
        let handle = |m: &&Mark| {
            let of = m.of.found.grip.as_ref().map(|g| &g.anchor.handle);
            Some(&m.of.found.object) == picked.object.as_ref() && of == Some(&picked.handle)
        };
        Some(self.grab.marks.iter().find(handle)?.at)
    }

    /// Where a part is in the world, as it was found.
    fn place_of(&self, found: &Found, parts: &Parts) -> Option<V3> {
        let part = part_of(parts, &found.object)?;
        Some(part.place.point(found.grip.as_ref()?.anchor.at))
    }

    /// The axes of the part that was picked last, Z out of it.
    pub(crate) fn normal_of(&self, parts: &Parts) -> Option<Turn> {
        let picked = self.now.parts.last()?;
        let handle = |m: &&Mark| {
            let of = m.of.found.grip.as_ref().map(|g| &g.anchor.handle);
            Some(&m.of.found.object) == picked.object.as_ref() && of == Some(&picked.handle)
        };
        let mark = self.grab.marks.iter().find(handle)?;
        let part = part_of(parts, &mark.of.found.object)?;
        let [out, along] = mark.ways?;
        let square = flipped(&part.back.turn);
        orrastra_scene::standing(way(&square, out), Some(part.place.way(along)))
    }

    /// Draws what is lit, and the points, edges and faces that are picked.
    pub(crate) fn handles(&mut self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera, parts: &Parts) {
        let hover = self.picking.hover.clone();
        let hover = hover.filter(|f| f.grip.is_some() && i == self.look.at);
        let picked = self.now.parts.clone();
        if hover.is_none() && picked.is_empty() {
            if i == self.look.at {
                self.grab.marks.clear();
                self.grab.many = ManyMarks::default();
            }
            return;
        }
        let mut coming = std::mem::take(&mut self.grab.coming);
        coming.retain(|(_, mark)| match mark.try_recv() {
            Ok(mark) => {
                // in place of what it was before
                self.grab.marks.retain(|m| !m.of.found.same(&mark.of.found));
                self.grab.took = mark.took;
                self.grab.marks.push(mark);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        self.grab.coming = coming;
        let of = |anchor: &Anchor| Found {
            object: anchor.object.clone().unwrap_or_default(),
            grip: Some(Arc::new(Grip {
                anchor: anchor.clone(),
                outs: vec![],
                own: vec![],
                is_picked: true,
                radius: None,
                flat: false,
            })),
        };
        let shows = self.shows(i);
        let many = picked.len() > MARKS;
        let picked = picked.iter().rev().take(if many { 1 } else { MARKS }).map(of);
        let picked: Vec<Found> = picked.filter(|f| shows(&f.object)).collect();
        let mut wanted: Vec<(Found, Color, f32)> = vec![];
        for (n, found) in picked.into_iter().enumerate() {
            let last = n == 0; // the active one, as with objects
            wanted.push((found, if last { t::VALUE } else { t::AMBER }, 2.5));
        }
        if let Some(found) = hover {
            wanted.push((found, HOVER, 2.0));
        }
        if i == self.look.at {
            let needed = |m: &Mark| wanted.iter().any(|(found, ..)| found.same(&m.of.found));
            self.grab.marks.retain(needed);
        }
        // while the view turns the stripes stay on the face as they were
        let here = (*camera, [view.w, view.h]);
        let turns = i == self.look.at && self.grab.seen.replace(here) != Some(here);
        if many {
            self.many_marks(ui, i, view, camera, parts, turns);
        } else if i == self.look.at {
            self.grab.many = ManyMarks::default();
        }
        let works = self.hand_works(ui);
        for (found, color, wide) in wanted.iter().rev() {
            let Some(part) = part_of(parts, &found.object) else {
                continue;
            };
            let Some(shape) = part.shape.shape() else { continue };
            let eye = eye_in(camera, [&part.place, &part.back], f64::from(view.h));
            let is_point = |g: &Arc<Grip>| g.anchor.handle.kind == HandleKind::Point;
            let differs = !found.grip.as_ref().is_some_and(is_point); // from elsewhere it is seen another way
            let asked = Asked {
                found: found.clone(),
                shape: shape.clone(),
                seen: (differs && i == self.look.at).then_some((*camera, [view.w, view.h])),
            };
            // what is lit there can be another place of the same face, and keys go by the place that was picked
            let picked = |f: &Found| f.grip.as_ref().is_some_and(|g| g.is_picked);
            let serves = |m: &Mark| m.of.same(&asked) && (picked(&m.of.found) || !picked(found));
            let known = self.grab.marks.iter().any(serves);
            let on_its_way = self.grab.coming.iter().any(|(a, _)| a.found.same(found));
            let stays = turns && differs && self.grab.marks.iter().any(|m| m.of.found.same(found));
            let waits = stays || works && self.grab.took > QUICK;
            if waits && !known {
                ui.again(0.05);
            }
            if !known && !waits && !on_its_way && self.grab.coming.len() < 4 && i == self.look.at {
                let (asks, twins) = (asked.clone(), self.grab.twins.clone());
                let mark = self.work_out(move |job| asks.work_out(&twins, eye, job));
                self.grab.coming.push((asked, mark));
            }
            let mark = self.grab.marks.iter().find(|m| m.of.found.same(found));
            draw(ui, view, camera, part, found, mark, *color, *wide);
        }
    }

    /// What a part is in words: what kind, on which object, and which steps made its sides.
    pub(crate) fn words_of(&self, found: &Found) -> String {
        let scene = &self.now.scene;
        let label = scene.label(&found.object);
        let Some(grip) = &found.grip else {
            return label.to_string();
        };
        // a plane is called a wall too, as it goes round to no other side
        let is_flat = |by: &Name| {
            let step = scene.nodes().get(by);
            grip.flat && is_face(&grip.anchor) || step.is_some_and(|n| &*n.kind == "move_faces")
        };
        let sides = grip.anchor.handle.of.iter().map(|face| {
            let side = match face.side.as_str() {
                "wall" if is_flat(&face.by) => "side".to_owned(),
                "wall" => "round side".to_owned(),
                axis if axis.starts_with(['+', '-']) => format!("{} side", axis.to_uppercase()),
                point if point.starts_with('p') => "corner".into(),
                _ => "side".into(),
            };
            format!("{side} of {}", scene.title(&face.by))
        });
        let mut sides: Vec<String> = sides.collect();
        sides.sort(); // their own order goes by ids that nobody sees
        let kind = match grip.anchor.handle.kind {
            HandleKind::Point => "Point",
            HandleKind::Edge => "Edge",
            HandleKind::Face => "Face",
        };
        let round = grip.radius.map_or_else(String::new, |r| {
            let unit = shown_unit(&self.units, "m");
            let shown = format!("{:.4}", unit.out(r));
            let shown = shown.trim_end_matches('0').trim_end_matches('.');
            format!(", radius {shown} {}", unit.shown)
        });
        format!("{kind} on {label}: {}{round}", sides.join(", "))
    }

    /// The one kind that lights up.
    pub(crate) fn only_word(&self) -> Option<&'static str> {
        self.look.only.map(|only| match only {
            HandleKind::Point => "points",
            HandleKind::Edge => "edges",
            HandleKind::Face => "faces",
        })
    }

    /// What the bar below says with the Shape tool in the hand.
    pub(crate) fn grab_says(&self) -> Option<[String; 2]> {
        self.grabs()?;
        let lit = self.picking.hover.as_ref().map(|f| self.words_of(f));
        let gone = self.grab.marks.iter().filter(|m| m.stands != Stands::Here).count();
        // on the object, but on none of the kind that is asked for
        let whole = self.picking.lit().is_some();
        let only = self
            .only_word()
            .filter(|_| whole)
            .map(|only| format!("Shape: only {only}"));
        let sizes = self.sizes_say();
        let value = match (lit, self.look.only) {
            (Some(lit), _) => only.map_or(lit.clone(), |only| format!("{only}. {lit}")),
            (None, _) if gone > 0 => format!("{gone} of what is picked is no longer there"),
            (None, _) if sizes.is_some() => sizes.unwrap_or_default(),
            (None, _) => self
                .only_word()
                .map_or("Shape".into(), |only| format!("Shape: only {only}")),
        };
        let key = command("tool_shape").map_or("", |c| self.chosen.key(c));
        let keys = format!(
            "Drag: pull   Click: pick, again: what lies behind   Shift: add   Alt+Click: loop   B, C: box, brush   Arrows, Enter: by keys   1 2 3: only points, \
             edges, faces   {key}: done"
        );
        Some([value, keys])
    }
}

/// Draws one: its lines when they are known, and until then where it is.
#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &mut Ui,
    view: Rect,
    camera: &Camera,
    part: &Part,
    found: &Found,
    mark: Option<&Mark>,
    color: Color,
    wide: f32,
) {
    let Some(grip) = &found.grip else { return };
    let here = mark.is_none_or(|m| m.stands == Stands::Here);
    let color = if here { color } else { t::TEXT_FAINT };
    let is_face = grip.anchor.handle.kind == HandleKind::Face;
    let (wide, line) = if is_face { (1.5, color.thin(0.7)) } else { (wide, color) };
    let behind = mark.iter().flat_map(|m| &m.behind).map(|l| (l, line.thin(BEHIND)));
    for (piece, color) in behind.chain(mark.iter().flat_map(|m| &m.lines).map(|l| (l, line))) {
        for ends in piece.windows(2) {
            let ends = [ends[0], ends[1]].map(|p| part.place.point(p));
            if let Some([a, b]) = line_on_screen(camera, view, ends) {
                ui.line(a, b, wide, color);
            }
        }
    }
    let has_lines = mark.is_some_and(|m| !m.lines.is_empty() || !m.behind.is_empty());
    let at = part.place.point(mark.map_or(grip.anchor.at, |m| m.at));
    if !has_lines && let Some([x, y]) = on_screen(camera, view, at) {
        let r = rect(x - 5.0, y - 5.0, 10.0, 10.0);
        let (fill, edge) = if here { (color, t::APP) } else { (Color::NONE, color) };
        ui.framed(r, fill, edge, 5.0);
    }
}
