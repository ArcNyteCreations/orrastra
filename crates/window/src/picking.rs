// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking by hand in the 3D view: a click, again for what lies behind, a list of all under the pointer, a box and a lasso. What
//! is there is worked out in jobs, one after the other, and picked once it is known: the window never waits for it.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use anyhow::Result;
use orrastra_core::{Camera, Job, Nets, Outline, PickParts, SHAPE, Urgency, command};
use orrastra_field::Kinds;
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, Value};
use orrastra_tools::TRANSFORM;
use orrastra_ui::{Button, Face, Id, Item, Rect, Touch, Ui, rect, theme as t};
use orrastra_view::{Empty, Part, Parts, Region};

use crate::Inside;
use crate::cameras::camera_of;
use crate::grab::{Found, Twins};
use crate::many::{FromHere, Swept};
use crate::navigate::BoxFor;
use crate::overlays::{lines_of, shows_empty};
use crate::view::{eye_of, pointer};

/// The lines of an empty, and shapes that look very small, are picked from this far, in points.
const NEAR: f32 = 6.0;
/// A shape no wider than this is very small.
const SMALL: f64 = 14.0;
/// So many lines the list of what is under the pointer has.
const LINES: usize = 22;
const LIST: &str = "under the pointer";
const LOCKED: &str = "What is picked is locked. Select > Lock What Is Picked frees it";

/// What picking has under way.
#[derive(Default)]
pub(crate) struct Picking {
    /// Where the button went down: the start of a click, a box or a lasso.
    pub start: Option<[f32; 2]>,
    /// The way of the mouse since then.
    line: Vec<[f32; 2]>,
    /// It began with Ctrl, which made it a lasso. Until it is let go of it means nothing more.
    by_ctrl: bool,
    /// What was asked, in this order. The first is worked out, or about to be.
    asked: VecDeque<Asked>,
    /// A click that is still being told apart from what is picked. Nothing more is done before it.
    pub telling: Option<Receiver<()>>,
    /// What is under the pointer, as it was found last, and what is being found.
    pub under: Option<(Spot, Arc<[Found]>)>,
    finds: Option<(Spot, Receiver<Vec<Found>>)>,
    /// Where the button went down with nothing else held. A drag from there takes along what it is on, if that is picked or lights up.
    pub pressed: Option<Spot>,
    /// The last plain click, and how many things it went behind the first.
    pub deep: Option<(Spot, usize)>,
    /// What the list under the pointer shows.
    list: Arc<[Found]>,
    /// What the menu of an object was opened on, when it has copies, and the copy that is being found there.
    copies: Option<(Spot, Name)>,
    copy: Option<(Name, Receiver<Option<Vec<i64>>>)>,
    /// What a click would pick now.
    pub hover: Option<Found>,
}

impl Picking {
    /// The object a click would pick as a whole.
    pub fn lit(&self) -> Option<&Name> {
        let found = self.hover.as_ref().filter(|f| f.grip.is_none());
        found.map(|f| &f.object)
    }
}

struct Asked {
    what: What,
    /// The window it was asked in. What opens then opens there.
    window: u32,
    spot: Spot,
    how: &'static str,
    answer: Option<Receiver<Vec<Found>>>,
}

pub(crate) enum What {
    Click,
    /// All that is there, to choose from.
    List,
    /// The menu of what is there.
    Menu,
    /// What a rule finds from there on.
    Rule(FromHere),
    /// What is in a part of the view. The other counts only what is in it as a whole.
    Region(Option<Region>, bool),
}

/// A view and all that decides what can be picked in it, at one moment, with the pointer in it.
#[derive(Clone)]
pub(crate) struct Spot {
    pub parts: Parts,
    hidden: Arc<HashSet<Name>>,
    shapes: bool,
    empties: bool,
    /// With the Shape tool also these of its points, edges and faces.
    pub kinds: Option<Kinds>,
    /// Then only on these objects, where there are any.
    on: Option<Arc<[Name]>>,
    away: Arc<[Anchor]>,
    pub nets: Arc<Nets>,
    pub twins: Arc<Twins>,
    pub camera: Camera,
    /// The pointer as [`Camera::place`] counts, and how long a point is by that measure.
    pub at: [f64; 2],
    pub point: f64,
}

impl Spot {
    /// The same place, for these kinds of parts of one object.
    pub fn only_on(&self, object: &Name, kinds: Kinds) -> Spot {
        Spot {
            kinds: Some(kinds),
            on: Some([object.clone()].into()),
            away: Arc::default(),
            ..self.clone()
        }
    }

    /// The same place, for these kinds of parts, whatever is picked.
    pub fn of_all(self, kinds: Kinds) -> Spot {
        Spot {
            kinds: Some(kinds),
            on: None,
            ..self
        }
    }

    pub fn same_place(&self, o: &Spot) -> bool {
        (self.at, self.camera, self.point) == (o.at, o.camera, o.point)
    }

    /// Whether a click here, after one there, goes on to what lies behind.
    pub fn goes_on(&self, o: &Spot) -> bool {
        self.same_place(o) && self.kinds == o.kinds
    }

    pub fn same(&self, o: &Spot) -> bool {
        self.same_place(o)
            && Arc::ptr_eq(&self.parts.all, &o.parts.all)
            && Arc::ptr_eq(&self.parts.empties, &o.parts.empties)
            && Arc::ptr_eq(&self.hidden, &o.hidden)
            && (self.shapes, self.empties, self.kinds) == (o.shapes, o.empties, o.kinds)
            && self.on.as_ref().map(Arc::as_ptr) == o.on.as_ref().map(Arc::as_ptr)
            && Arc::ptr_eq(&self.away, &o.away)
    }

    /// Whether points, edges and faces of it light up.
    pub fn lights(&self, part: &Part) -> bool {
        self.on.as_ref().is_none_or(|on| on.contains(&part.object))
    }

    /// What of an object was put out of the way.
    pub fn away_on(&self, object: &Name) -> Vec<Anchor> {
        let on = self.away.iter().filter(|a| a.object.as_ref() == Some(object));
        on.cloned().collect()
    }

    pub fn is_shown(&self, part: &Part) -> bool {
        self.shapes && !self.hidden.contains(&part.object)
    }

    pub fn is_hidden(&self, object: &Name) -> bool {
        self.hidden.contains(object)
    }

    pub fn counts(&self, part: &Part) -> bool {
        self.shapes && part.selectable && !self.hidden.contains(&part.object)
    }

    fn counts_empty(&self, empty: &Empty) -> bool {
        let kinds = orrastra_core::Kinds {
            shapes: self.shapes,
            empties: self.empties,
        };
        shows_empty(kinds, empty) && empty.selectable && !self.hidden.contains(&empty.object)
    }

    /// All that a click could mean, the likeliest first: the lines of empties, which lie over everything, then shapes from the
    /// nearest to the farthest. Something very small in front needn't be met exactly.
    fn under(&self) -> Vec<Found> {
        let handles = self.kinds.map_or(vec![], |kinds| self.handles(kinds));
        let objects = self.objects();
        let whole = |all: Vec<Name>| all.into_iter().map(Found::whole);
        let Some(on) = &self.on else {
            return handles.into_iter().chain(whole(objects)).collect();
        };
        // the objects the hand is at come first, where the pointer is on them or at an edge of theirs
        if !handles.is_empty() || objects.first().is_none_or(|first| on.contains(first)) {
            let theirs = objects.into_iter().filter(|o| on.contains(o)).collect();
            return handles.into_iter().chain(whole(theirs)).collect();
        }
        let free = Spot {
            on: None,
            ..self.clone()
        };
        let handles = self.kinds.map_or(vec![], |kinds| free.handles(kinds));
        handles.into_iter().chain(whole(objects)).collect()
    }

    fn objects(&self) -> Vec<Name> {
        let eye = eye_of(&self.camera);
        let near = f64::from(NEAR) * self.point;
        let empties = self
            .parts
            .empties
            .iter()
            .enumerate()
            .filter(|(_, e)| self.counts_empty(e));
        let empties = empties.filter_map(|(i, e)| {
            let far = lines_of(e).filter_map(|ends| eye.line(ends));
            let far = far.map(|[a, b]| beside(self.at, a, b)).fold(f64::MAX, f64::min);
            (far < near).then_some((far, i, &e.object))
        });
        let mut empties: Vec<_> = empties.collect();
        // of two in one place, the one that is drawn over the other
        empties.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));

        let [from, way] = self.camera.ray(self.at);
        let hits = self.parts.hits(from, way, self.camera.wide(near), |p| self.counts(p));
        let mut shapes: Vec<(f64, &Name)> = hits.iter().map(|(far, p)| (*far, &p.object)).collect();
        let is_small = |part: &Part| {
            let [low, high] = eye.bounds(part)?;
            let size = (high[0] - low[0]).max(high[1] - low[1]);
            let off = [0, 1].map(|i| (low[i] - self.at[i]).max(self.at[i] - high[i]).max(0.0));
            (size < SMALL * self.point && off[0].hypot(off[1]) < near).then_some(())
        };
        if !hits.first().is_some_and(|(_, p)| is_small(p).is_some()) {
            let met: HashSet<&Name> = hits.iter().map(|(_, p)| &p.object).collect();
            let missed = self
                .parts
                .all
                .iter()
                .filter(|p| self.counts(p) && !met.contains(&p.object));
            for part in missed.filter(|p| is_small(p).is_some()) {
                let to: [f64; 3] = std::array::from_fn(|i| part.place.at[i] - from[i]);
                shapes.push(((0..3).map(|i| to[i] * way[i]).sum(), &part.object));
            }
            shapes.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        let all = empties.into_iter().map(|e| e.2).chain(shapes.into_iter().map(|s| s.1));
        all.cloned().collect()
    }

    /// All in a part of the view, in the order of the scene's shapes, then its empties.
    fn within(self, region: Region, wholly: bool, job: &Arc<Job>) -> Result<Vec<Found>> {
        // many small pieces, because some shapes take much longer than others
        const MANY: usize = 500;
        let eye = eye_of(&self.camera);
        let shapes = self.parts.all.len().div_ceil(MANY);
        let pieces = shapes + self.parts.empties.len().div_ceil(MANY);
        let found = job.share(pieces, move |i| {
            if i < shapes {
                let parts = self.parts.all.iter().skip(i * MANY).take(MANY);
                let parts = parts.filter(|p| self.counts(p) && region.takes(&eye, p, wholly, self.point));
                return Ok(parts.map(|p| p.object.clone()).collect::<Vec<_>>());
            }
            let empties = self.parts.empties.iter().skip((i - shapes) * MANY).take(MANY);
            let empties = empties.filter(|e| self.counts_empty(e) && region.takes_lines(&eye, lines_of(e), wholly));
            Ok(empties.map(|e| e.object.clone()).collect())
        })?;
        Ok(found.into_iter().flatten().map(Found::whole).collect())
    }
}

/// How far a point is from a line between two others.
fn beside(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (way, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = (way[0] * way[0] + way[1] * way[1]).max(1e-12);
    let on = ((way[0] * to[0] + way[1] * to[1]) / long).clamp(0.0, 1.0);
    (to[0] - way[0] * on).hypot(to[1] - way[1] * on)
}

impl Inside {
    pub(crate) fn spot(&self, ui: &Ui, view: Rect, mouse: [f32; 2], parts: &Parts) -> Spot {
        let look = self.look.view();
        Spot {
            parts: parts.clone(),
            hidden: self.drawn_in(self.look.at, parts).1,
            shapes: look.picks.shapes && look.shows.shapes,
            empties: look.picks.empties && look.shows.empties,
            camera: look.camera,
            at: pointer(ui, view, mouse).at,
            kinds: self.grabs(),
            on: self.grabs().and_then(|_| self.lit_objects(parts)),
            away: self.grab.away.1.clone(),
            nets: self.desk.nets().clone(),
            twins: self.grab.twins.clone(),
            point: 2.0 / f64::from(view.h.max(1.0)),
        }
    }

    /// Only this view's objects, for rules that pick. None when it shows all, and all can be picked.
    pub(crate) fn among(&self) -> Option<Vec<Name>> {
        let look = self.look.view();
        let (shapes, empties) = (
            look.picks.shapes && look.shows.shapes,
            look.picks.empties && look.shows.empties,
        );
        if shapes && empties && look.alone.is_none() {
            return None;
        }
        let shows = self.shows(self.look.at);
        let all = self.now.scene.objects().iter();
        let shape = |id: &Name| camera_of(&self.now.scene, id).is_none();
        let all = all.filter(|(id, o)| {
            shows(id)
                && if o.node().is_some() && shape(id) {
                    shapes
                } else {
                    empties
                }
        });
        Some(all.map(|(id, _)| id.clone()).collect())
    }

    /// Whether the hand is at a box, a lasso or a click.
    pub(crate) fn is_picking(&self) -> bool {
        self.picking.start.is_some()
    }

    pub(crate) fn work_out<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
    ) -> Receiver<T> {
        let (to, from) = channel();
        let desk = self.desk.clone();
        let after = move |found: Result<T>| {
            let _ = found.map(|f| to.send(f)); // the window may have closed
            desk.wake();
        };
        let name = "Finding what to pick";
        self.desk
            .jobs()
            .start("", name, Urgency::Hand, move |job| work(job), after);
        from
    }

    /// Asks for the list of all that is under the pointer.
    pub(crate) fn list_under(&mut self, ui: &Ui, view: Rect, parts: &Parts) {
        if let Some(mouse) = ui.mouse() {
            let spot = self.spot(ui, view, mouse, parts);
            self.ask_pick(What::List, spot, "new");
        }
    }

    /// Asks for the menu of what is under the pointer.
    pub(crate) fn menu_under(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        if let Some(mouse) = ui.mouse() {
            let spot = self.spot(ui, view, mouse, parts);
            self.ask_pick(What::Menu, spot, "new");
            self.settle_picks(ui);
        }
    }

    /// Does a rule that begins at what is under the pointer.
    pub(crate) fn ask_rule(&mut self, ui: &mut Ui, view: Rect, rule: FromHere, how: &'static str, parts: &Parts) {
        let Some(mouse) = ui.mouse() else { return };
        if self.look.locked_pick {
            return self.desk.note(LOCKED);
        }
        let mut spot = self.spot(ui, view, mouse, parts);
        if rule == FromHere::Loop || rule == FromHere::Ring {
            spot.kinds = Some(Kinds {
                points: false,
                edges: true,
                faces: true,
            });
        }
        self.ask_pick(What::Rule(rule), spot, how);
        self.settle_picks(ui);
    }

    /// Whether the menu of an object was opened on one with copies.
    pub(crate) fn is_on_copies(&self) -> bool {
        self.picking.copies.is_some()
    }

    /// Lets the copy that the menu was opened on have settings of its own, once it is known which that is.
    pub(crate) fn change_copy_here(&mut self) {
        let Some((spot, object)) = self.picking.copies.take() else {
            return;
        };
        let (engine, of) = (self.desk.engine().clone(), object.clone());
        let answer = self.work_out(move |job| {
            let [from, way] = spot.camera.ray(spot.at);
            spot.parts
                .copy_at(&of, from, way, spot.camera.wide(0.0), &engine.bench(job))
        });
        self.picking.copy = Some((object, answer));
    }

    pub(crate) fn ask_pick(&mut self, what: What, spot: Spot, how: &'static str) {
        self.picking.asked.push_back(Asked {
            what,
            window: self.window,
            spot,
            how,
            answer: None,
        });
    }

    /// Takes in what jobs have found, and does what was asked, in the order it was asked.
    pub(crate) fn settle_picks(&mut self, ui: &mut Ui) {
        if let Some((spot, answer)) = self.picking.finds.take() {
            match answer.try_recv() {
                Ok(found) => self.picking.under = Some((spot, found.into())),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.picking.finds = Some((spot, answer)),
                Err(_) => {}
            }
        }
        if let Some((object, answer)) = self.picking.copy.take() {
            match answer.try_recv() {
                Ok(None) => self.desk.tell("There is no copy under the mouse", false),
                Ok(Some(way)) => {
                    let way: Vec<String> = way.iter().map(i64::to_string).collect();
                    let args = [("object", Value::Text(object)), ("copy", (*way.join("/")).into())];
                    self.desk.run("change_copy", args);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.picking.copy = Some((object, answer)),
                Err(_) => {}
            }
        }
        while let Some(asked) = self.picking.asked.front() {
            if asked.window != self.window && self.layout.room(asked.window).is_some() {
                return;
            }
            let telling = self.picking.telling.take();
            if let Some(answer) = telling.filter(|a| a.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty)) {
                self.picking.telling = Some(answer);
                return;
            }
            let known = self.picking.under.as_ref().filter(|u| u.0.same(&asked.spot));
            let known = known.filter(|_| !matches!(asked.what, What::Region(..)));
            let found = match (known, &asked.answer) {
                (Some(known), _) => Some(known.1.clone()),
                (None, Some(answer)) => match answer.try_recv() {
                    Ok(found) => Some(found.into()),
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(_) => None, // it failed, and the job has said so
                },
                (None, None) => {
                    let (spot, asked_how) = (asked.spot.clone(), asked.how);
                    let region = match &mut self.picking.asked[0].what {
                        What::Region(region, wholly) => region.take().map(|r| (r, *wholly)),
                        _ => None,
                    };
                    if region.is_some() && spot.kinds.is_some() {
                        if self.look.locked_pick {
                            self.picking.asked.pop_front();
                            self.desk.note(LOCKED);
                            continue;
                        }
                        self.used_grab();
                    }
                    let (desk, how, stay) = (self.desk.clone(), asked_how, self.objects_stay());
                    let from = self.now.clone();
                    let through = self.look.see_through || self.look.view().xray;
                    let answer = match (region, spot.kinds) {
                        (Some((region, wholly)), Some(kinds)) => self.work_out(move |job| {
                            let nets = spot.nets.clone();
                            let Swept { parts, on, partly } =
                                spot.parts_within(&region, wholly, through, kinds, &nets, job)?;
                            // there can be very many, so they don't pass through the window
                            if !parts.is_empty() || how == "new" || partly.is_some() {
                                let more = partly.map(|object| {
                                    let name = from.scene.label(&object);
                                    format!(
                                        "{name} has too many solids to go through all its parts, so some can be missing"
                                    )
                                });
                                let mut what = PickParts::new(parts.into(), how, stay, from);
                                (what.on, what.note) = (on, more);
                                desk.pick(what);
                            }
                            Ok(vec![])
                        }),
                        (Some((region, wholly)), None) => self.work_out(move |job| spot.within(region, wholly, job)),
                        (None, _) => self.work_out(move |_| Ok(spot.under())),
                    };
                    self.picking.asked[0].answer = Some(answer);
                    return;
                }
            };
            let (Some(asked), Some(found)) = (self.picking.asked.pop_front(), found) else {
                continue;
            };
            match asked.what {
                What::Rule(rule) => self.pick_from_here(rule, &found, asked.how),
                What::Region(..) if asked.spot.kinds.is_some() => {} // the job has picked them
                What::Region(..) => self.pick_all(&found, asked.how),
                What::Click => self.click(asked.spot, found, asked.how),
                // what is not picked yet is picked first; with nothing there, nothing stays picked
                What::Menu => {
                    if !found.first().is_some_and(|f| self.is_picked.contains(&f.object)) {
                        self.pick_all(found.get(..1).unwrap_or_default(), "new");
                    }
                    let object = found.first().map(|f| &f.object);
                    let object = object.filter(|object| asked.spot.parts.has_copies(object));
                    self.picking.copies = object.map(|object| (asked.spot.clone(), object.clone()));
                    self.front = self.window; // it is shown there
                    ui.ids_of(0, |ui| ui.open_at_mouse(Id::of("object menu")));
                }
                What::List if found.is_empty() => self.desk.note("There is nothing under the mouse to pick"),
                What::List => {
                    self.picking.list = found;
                    let [x, y] = ui.mouse().unwrap_or_default();
                    ui.ids_of(0, |ui| ui.open(Id::of(LIST), rect(x, y, 0.0, 0.0)));
                }
            }
        }
    }

    pub(crate) fn pick_all(&mut self, found: &[Found], how: &'static str) {
        if self.look.locked_pick {
            return self.desk.note(LOCKED);
        }
        // nothing in a box adds nothing, takes nothing away, and picks nothing when nothing was
        let nothing = found.is_empty() && how != "both" && (how != "new" || self.now.picked.is_empty());
        if !nothing {
            self.pick_found(found, how);
        }
    }

    fn click(&mut self, spot: Spot, found: Arc<[Found]>, how: &'static str) {
        let mut at = 0;
        if how == "new" {
            let deep = self.picking.deep.as_ref().filter(|d| d.0.goes_on(&spot));
            at = deep.map_or(0, |d| d.1 + 1) % found.len().max(1);
            self.picking.deep = Some((spot.clone(), at));
        } else {
            self.picking.deep = None; // the next plain click begins in front again
        }
        if let Some(found) = found.get(at).filter(|f| how == "new" && f.grip.is_none()) {
            self.find_step(&spot, &found.object);
        }
        self.picking.under = Some((spot, found.clone()));
        // beside the shape: first the parts are let go, then the objects
        if found.is_empty() && self.grabs().is_some() && !self.now.parts.is_empty() && !self.look.locked_pick {
            if how == "new" {
                self.pick_parts(vec![], "new");
            }
            return;
        }
        // the object is picked already, and what the hand looks for is not right here
        if let Some(one) = found.get(at).filter(|f| f.grip.is_none() && how == "new")
            && self.grabs().is_some()
            && let Some(only) = self.only_word()
            && *self.now.picked == [one.object.clone()]
            && self.now.parts.is_empty()
        {
            return self.desk.note(&format!(
                "Only {only} can be picked now, and there are none under the mouse. 1, 2 and 3 change that"
            ));
        }
        self.pick_all(found.get(at).map(std::slice::from_ref).unwrap_or_default(), how);
    }

    /// Keeps [`Picking::hover`] at what a click would pick.
    fn hover(&mut self, ui: &Ui, view: Rect, touch: &Touch, parts: &Parts) {
        let still = !ui.held(Button::Left) && !ui.held(Button::Middle) && !ui.held(Button::Right);
        let mouse = ui
            .mouse()
            .filter(|_| touch.hover && still && self.look.outline.is_none());
        let Some(mouse) = mouse else {
            self.picking.hover = None;
            return;
        };
        if self.walks_handles(mouse) {
            return;
        }
        let spot = self.spot(ui, view, mouse, parts);
        match &self.picking.under {
            Some((known, found)) if known.same(&spot) => {
                let deep = self.picking.deep.as_ref().filter(|d| d.0.goes_on(&spot));
                let deep = deep.filter(|_| !ui.input.shift && !ui.input.ctrl);
                let at = deep.map_or(0, |d| d.1 + 1) % found.len().max(1);
                self.picking.hover = found.get(at).cloned();
            }
            // until it is known, what was there a moment ago stays
            _ if self.picking.finds.is_none() => {
                let asked = spot.clone();
                let answer = self.work_out(move |_| Ok(spot.under()));
                self.picking.finds = Some((asked, answer));
            }
            _ => {}
        }
    }

    /// How a click or a box goes together with what is picked.
    fn how(&self, ui: &Ui, boxed: bool) -> &'static str {
        let ctrl = ui.input.ctrl && !(boxed && self.picking.by_ctrl);
        if self.has_brush() {
            return if ctrl { "less" } else { "more" };
        }
        match (ui.input.shift, ctrl, boxed) {
            (true, true, true) => "both",
            (true, _, true) => "more",
            (_, true, true) => "less",
            (true, _, false) => "click",
            (_, true, false) => "toggle",
            _ => "new",
        }
    }

    /// The tool that a drag in the view begins. Without one in the hand, a drag on what is picked moves it.
    fn dragged_by(&self) -> Option<&'static str> {
        match self.look.tool {
            Some(TRANSFORM) => Some("move"),
            Some(tool) => Some(tool).filter(|t| *t != SHAPE),
            None => {
                // until it is known what was there it is a box
                let pressed = self.picking.pressed.as_ref()?;
                let (_, found) = self.picking.under.as_ref().filter(|(spot, _)| spot.same(pressed))?;
                self.is_picked.contains(&found.first()?.object).then_some("move")
            }
        }
    }

    /// What the mouse picks in the view, when no tool runs and nothing moves the view.
    pub(crate) fn pick(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) {
        if ui.ids_of(0, |ui| self.list(ui)) {
            return;
        }
        let free = (self.picking.start.is_some() || ui.over(view))
            && ui.focus.is_none()
            && !ui.something_open()
            && self.form.is_none();
        let ends = self.picking.start.is_some() && (ui.pressed(Button::Right) || ui.away);
        let busy = self.look.tool.is_some() || self.look.outline.is_some() || self.hand.boxes.is_some();
        if ends || free && (busy || self.picking.start.is_some()) && ui.key("Escape") {
            let nothing = self.picking.start.is_none() && self.look.outline.is_none() && self.hand.boxes.is_none();
            if nothing {
                self.look.tool = None;
            }
            (self.look.outline, self.hand.boxes) = (None, None);
            self.picking.start = None;
            ui.again(0.0);
            return;
        }
        let Some(mouse) = ui.mouse() else { return };
        if free && touch.hover && self.picking.start.is_none() {
            self.walk_handles(ui, view, mouse, parts);
            if self.grabs().is_some() && ui.key("L") {
                self.ask_rule(ui, view, FromHere::Linked, "more", parts);
            }
            if self.grabs().is_some() && ui.key("Alt+Q") {
                let mut spot = self.spot(ui, view, mouse, parts);
                (spot.kinds, spot.on) = (None, None);
                self.ask_pick(What::Click, spot, "new");
            }
        }
        if touch.pressed && ui.held(Button::Left) {
            self.grab.under_hand = self.picking.hover.clone();
            self.picking.start = Some(mouse);
            let alone = !ui.input.ctrl && !ui.input.shift && self.look.tool.is_none_or(|t| t == SHAPE);
            self.picking.pressed = alone.then(|| self.spot(ui, view, mouse, parts));
            if let Some(spot) = self.picking.pressed.clone()
                && !self.picking.under.as_ref().is_some_and(|(known, _)| known.same(&spot))
            {
                let asked = spot.clone();
                let answer = self.work_out(move |_| Ok(spot.under()));
                self.picking.finds = Some((asked, answer));
            }
            self.picking.line = vec![mouse];
            self.picking.by_ctrl = ui.input.ctrl && self.look.outline.is_none();
        }
        let Some(start) = self.picking.start else {
            if self.has_brush() && touch.hover {
                self.draw_brush(ui, mouse, &[]);
            }
            let lit = self.picking.hover.clone();
            self.hover(ui, view, touch, parts);
            // the bar and the marks of this picture were made before it was known
            let same = match (&self.picking.hover, &lit) {
                (Some(now), Some(lit)) => now.same(lit),
                (now, lit) => now.is_none() && lit.is_none(),
            };
            if !same {
                ui.again(0.0);
            }
            return;
        };
        self.picking.hover = None;
        let line = &mut self.picking.line;
        if line.last() != Some(&mouse) {
            line.push(mouse);
        }
        let far = |p: &[f32; 2]| (p[0] - start[0]).abs().max((p[1] - start[1]).abs()) > self.look.navigation.drags;
        let went = self.look.outline == Some(Outline::Brush) || line.iter().any(far);
        let lasso = match self.look.outline {
            Some(outline) => outline == Outline::Lasso,
            None => self.picking.by_ctrl && self.hand.boxes.is_none(),
        };
        if went
            && self.look.outline.is_none()
            && self.hand.boxes.is_none()
            && let Some(held) = self.part_under_hand(parts)
            && self.pulls(ui, &held, Some(start))
        {
            self.picking.start = None;
            return;
        }
        if went
            && self.hand.boxes.is_none()
            && self.look.outline.is_none()
            && let Some(tool) = self.dragged_by()
        {
            self.picking.start = None;
            // what isn't seen stays where it is
            let objects = command(tool).map(|c| self.not_hidden(c));
            let Some(Ok(objects)) = objects else { return };
            self.on = objects;
            return self.begin_tool(ui, tool, Some(start));
        }
        if went && self.look.tool == Some(SHAPE) && self.look.outline.is_none() && self.hand.boxes.is_none() {
            self.says_why_a_box(parts);
        }
        self.picking.by_ctrl &= ui.input.ctrl;
        let low = [start[0].min(mouse[0]), start[1].min(mouse[1])];
        let area = rect(low[0], low[1], (start[0] - mouse[0]).abs(), (start[1] - mouse[1]).abs());
        if self.has_brush() {
            self.draw_brush(ui, mouse, &self.picking.line);
        } else if went && lasso {
            let line = &self.picking.line;
            for (a, b) in line.iter().zip(line.iter().skip(1).chain([&start])) {
                ui.line(*a, *b, 1.5, t::TEXT);
            }
        } else if went {
            ui.framed(area, t::TEXT.thin(0.08), t::TEXT.thin(0.7), 0.0);
        }
        let how = self.how(ui, went);
        if went && self.hand.boxes.is_none() {
            let sign = match how {
                "more" => "+",
                "less" => "-",
                "both" => "x",
                _ => "",
            };
            ui.write(mouse[0] + 14.0, mouse[1] + 5.0, sign, Face::Strong, 18.0, t::APP);
            ui.write(mouse[0] + 13.0, mouse[1] + 4.0, sign, Face::Strong, 18.0, t::VALUE);
        }
        if ui.held(Button::Left) {
            return;
        }
        self.picking.start = None;
        if let Some(what) = self.hand.boxes.take() {
            match what {
                _ if !went => {}
                BoxFor::Zoom => self.zoom_to(ui, view, area, parts),
                BoxFor::Region => self.render_region(view, area),
            }
            return;
        }
        let spot = self.spot(ui, view, mouse, parts);
        let what = if went {
            let brush = self.has_brush();
            if !brush {
                self.look.outline = None;
            }
            let place = |p: [f32; 2]| pointer(ui, view, p).at;
            let region = if brush {
                let line: Vec<_> = self.picking.line.iter().map(|p| place(*p)).collect();
                Region::brushed(&line, f64::from(self.look.brush) * spot.point)
            } else if lasso {
                let line: Vec<_> = self.picking.line.iter().map(|p| place(*p)).collect();
                Region::around(&line)
            } else {
                Region::square(place(start), place(mouse))
            };
            What::Region(Some(region), self.look.wholly && !brush)
        } else if let Some((rule, by)) = self.rule_of_click(ui) {
            return self.ask_rule(ui, view, rule, by, parts);
        } else {
            What::Click
        };
        self.ask_pick(what, spot, how);
        self.settle_picks(ui);
    }

    /// The list of all that is under the pointer. True when it is open. The line the mouse is on lights up in the view.
    fn list(&mut self, ui: &mut Ui) -> bool {
        let id = Id::of(LIST);
        if !ui.is_open(id) {
            return false;
        }
        let list = self.picking.list.clone();
        let scene = self.now.scene.clone();
        let more = format!("{} more", list.len().saturating_sub(LINES));
        let names: Vec<String> = list.iter().take(LINES).map(|f| self.words_of(f)).collect();
        let lines = list.iter().zip(&names).map(|(found, text)| Item {
            text,
            icon: Some(match scene.objects().get(&found.object).and_then(|o| o.node()) {
                _ if let Some(grip) = &found.grip => grip.icon(),
                Some(_) if camera_of(&scene, &found.object).is_some() => "view_camera",
                Some(_) => "outliner_ob_mesh",
                None => "outliner_ob_empty",
            }),
            ..Item::default()
        });
        let mut items: Vec<Item> = lines.collect();
        if list.len() > LINES {
            items.push(Item {
                text: &more,
                off: Some("Move a little, or hide what is in front"),
                ..Item::default()
            });
        }
        let how = if ui.input.shift { "click" } else { "new" };
        let chosen = ui.menu(id, &items);
        self.picking.hover = ui.lit_line().and_then(|i| list.get(i)).cloned();
        if let Some(found) = chosen.and_then(|i| list.get(i)) {
            self.pick_found(std::slice::from_ref(found), how);
        }
        true
    }

    /// What the bar below says while a box or a lasso is drawn, or about to be.
    pub(crate) fn picking_says(&self) -> Option<&'static str> {
        let went = self.picking.line.len() > 1 && self.picking.start.is_some();
        if self.hand.boxes.is_some() || !(went || self.look.outline.is_some()) {
            return None;
        }
        Some(match went {
            true => {
                "Let go: pick   Shift: add   Ctrl: take away   Shift and Ctrl: only what was picked   Escape: leave it"
            }
            false => "Drag around what to pick   Shift: add   Ctrl: take away   Escape: leave it",
        })
    }
}
