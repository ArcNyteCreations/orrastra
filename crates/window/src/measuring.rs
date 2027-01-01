// SPDX-License-Identifier: GPL-3.0-or-later
//! Rulers in the 3D view: drawing one from place to place, putting an end elsewhere, bending it into an angle, and what each says.
//! What they say is worked out in a job from what the view shows, so it goes along in a drag.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::{Context, Result};
use orrastra_core::{
    Ask, Body, Camera, Job, MEASURE, Nets, Reading, ReadingKind, Ruler, Sizes, Standpoint, Stood, Target, Targets, Tip,
    TipSpot, command, rulers,
};
use orrastra_field::{HandleKind, Twin};
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, V3, Value, minus, unit};
use orrastra_tools::Landing;
use orrastra_ui::{
    Button, Color, Cursor, Entry, Face, Id, Rect, TextField, Touch, Typed, Ui, Unit, reckon, rect, theme as t,
};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::grab::{Twins, part_of};
use crate::overlays::{line_on_screen, on_screen};
use crate::picking::Spot;
use crate::side::{counted, shown_unit};
use crate::snapping::{Among, Seeks, WAITS, landing_mark, name_of, on_nothing};

/// A ruler is meant from this far, in points.
const NEAR: f32 = 6.0;
/// The hand draws once it went farther than this with the button down.
const DRAWS: f32 = 4.0;
/// How high what a ruler says is written.
const HIGH: f32 = 20.0;

/// A ruler that says something, or why it says nothing.
type Worked = Result<Ruler, String>;

/// What the Measure tool has under way, and what the rulers say.
#[derive(Default)]
pub(crate) struct Measuring {
    drawing: Option<Drawing>,
    picked: Option<Name>,
    /// What a click would take: this ruler, or else this place.
    over: Option<Name>,
    shown: Option<Landing>,
    /// The ruler that a click would make, or that is being drawn.
    draft: Option<Draft>,
    said: Option<(Asked, Arc<Said>)>,
    finds: Option<(Asked, Receiver<Said>)>,
    /// A ruler that has to be worked out before it can stay, and which one of the scene it changes.
    makes: Option<(Option<Name>, Receiver<Worked>)>,
    /// How much there is of what is picked.
    sizes: Option<(Picked, Sizes)>,
    sums: Option<(Picked, Receiver<Sizes>)>,
}

/// Which parts of which shapes.
#[derive(Clone)]
struct Picked {
    picks: Arc<[Anchor]>,
    parts: Parts,
}

impl Picked {
    fn same(&self, o: &Picked) -> bool {
        Arc::ptr_eq(&self.picks, &o.picks) && Arc::ptr_eq(&self.parts.all, &o.parts.all)
    }

    fn sizes(&self, nets: &Nets, job: &Arc<Job>) -> Result<Sizes> {
        let mut bodies: Vec<Body> = vec![];
        for object in self.picks.iter().filter_map(|p| p.object.as_ref()) {
            let part = self
                .parts
                .places
                .get(object)
                .and_then(|i| self.parts.all.get(*i as usize));
            let Some((part, shape)) = part.and_then(|p| Some((p, p.shape.shape()?))) else {
                continue;
            };
            if bodies.iter().all(|b| b.object != *object) {
                bodies.push(Body {
                    object: object.clone(),
                    label: object.clone(),
                    known: nets.of(shape, job)?,
                    place: part.place,
                    sorts: HashMap::new(),
                });
            }
        }
        Ok(orrastra_core::Among::new(bodies, &self.picks, &[]).sizes())
    }
}

struct Drawing {
    what: Drawn,
    /// Where the button went down, in the window and when.
    down: [f32; 2],
    since: f64,
    moved: bool,
    /// It was let go of where it went down: the next click ends it.
    clicked: bool,
    /// Where the ruler ends, and since when that is so.
    last: Option<(Spot, f64)>,
}

enum Drawn {
    /// A new one. Until it is known what lay under the press, there is no start.
    New { first: Box<Spot>, start: Option<Box<Tip>> },
    /// One place of a ruler that is there: "start", "end" or "corner".
    Other(Name, Box<Ruler>, &'static str),
}

/// A ruler as it is to be worked out.
#[derive(Clone, PartialEq)]
enum Draft {
    Ruler(Box<Ruler>),
    /// How thick it is there.
    Through(Box<Tip>),
}

/// Which question an answer belongs to.
#[derive(Clone)]
struct Asked {
    rulers: Vec<(Name, Ruler)>,
    draft: Option<Draft>,
    /// One picked part, or two to measure between.
    picks: Option<Arc<[Anchor]>>,
    parts: Parts,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        Arc::ptr_eq(&self.parts.all, &o.parts.all)
            && Arc::ptr_eq(&self.parts.empties, &o.parts.empties)
            && self.draft == o.draft
            && self.picks.as_ref().map(Arc::as_ptr) == o.picks.as_ref().map(Arc::as_ptr)
            && self.rulers == o.rulers
    }
}

#[derive(Default)]
struct Said {
    rulers: Vec<(Name, Vec<Name>, Shown)>,
    draft: Option<Shown>,
    picks: Option<Shown>,
}

enum Shown {
    Reads(Reading),
    /// Why it says nothing, and where its ends were.
    Lost(String, [V3; 2]),
}

/// Where a tip is in what the view shows.
fn stands(tip: &Tip, parts: &Parts, twins: &Twins) -> Result<Stood> {
    let Some(id) = &tip.object else { return tip.stands(None) };
    with(id, parts, twins, |on| tip.stands(on))
}

fn with<T>(id: &Name, parts: &Parts, twins: &Twins, what: impl FnOnce(Option<&Standpoint>) -> T) -> T {
    let Some(part) = parts.places.get(id).and_then(|i| parts.all.get(*i as usize)) else {
        let empty = parts.empties.iter().find(|e| e.object == *id);
        let on = empty.map(|e| Standpoint {
            twin: None,
            place: e.frame,
            origin: e.frame.at,
        });
        return what(on.as_ref());
    };
    match part.shape.shape() {
        Some(shape) => twins.with(shape, |twin| what(Some(&stand_on(part, Some(twin))))),
        None => what(Some(&stand_on(part, None))),
    }
}

fn stand_on<'a>(part: &Part, twin: Option<&'a Twin>) -> Standpoint<'a> {
    Standpoint {
        twin,
        place: part.place,
        origin: part.origin,
    }
}

impl Draft {
    fn ruler(&self, parts: &Parts, twins: &Twins) -> Result<Ruler> {
        match self {
            Draft::Ruler(ruler) => (**ruler).clone().between_places(|tip| stands(tip, parts, twins)),
            Draft::Through(tip) => {
                let object = tip.object.as_ref().context("Only a shape has a thickness")?;
                with(object, parts, twins, |on| {
                    Ruler::through(tip, on.context("Its object is gone")?)
                })
            }
        }
    }
}

impl Asked {
    fn answer(&self, twins: &Twins) -> Said {
        let is_there =
            |id: &Name| self.parts.places.contains_key(id) || self.parts.empties.iter().any(|e| e.object == *id);
        let says = |ruler: &Ruler| {
            ruler
                .says(|tip| stands(tip, &self.parts, twins))
                .map_or_else(|why| self.lost(ruler, &why), Shown::Reads)
        };
        let mut said = Said::default();
        for (id, ruler) in &self.rulers {
            let on: Vec<Name> = ruler.tips().filter_map(|(_, tip)| tip.object.clone()).collect();
            // hidden, or not here yet
            if on.iter().all(is_there) {
                said.rulers.push((id.clone(), on, says(ruler)));
            }
        }
        // it can't be had yet: then nothing is drawn of it
        let draft = self.draft.as_ref().and_then(|d| d.ruler(&self.parts, twins).ok());
        let tip = |p: &Anchor| Tip {
            part: Some(p.clone()),
            ..p.object.as_ref().map_or(Tip::free(p.at), |id| Tip::on(id, p.at))
        };
        let picks = self.picks.as_ref().map(|picks| Ruler {
            end: picks.get(1).map(tip),
            ..alone(tip(&picks[0]))
        });
        // a flat face has no size of its own that a line could show
        said.picks = picks.map(|ruler| says(&ruler)).filter(|s| matches!(s, Shown::Reads(_)));
        if let (Some([one]), Some(Shown::Reads(reading))) = (self.picks.as_deref(), &mut said.picks)
            && one.handle.kind == HandleKind::Edge
            && reading.kind == ReadingKind::Length
            && let Some(part) = one.object.as_ref().and_then(|id| part_of(&self.parts, id))
            && let Some(shape) = part.shape.shape()
        {
            // its length stands at the edge as it is drawn, also on a bevel
            reading.ends = twins.with(shape, |twin| {
                let mut sight = twin.sight();
                let [a, b] = reading.ends.map(|p| part.back.point(p));
                // just beside the ends, where the next wall doesn't count
                [0.01, 0.99].map(|share| {
                    let p = std::array::from_fn(|i| a[i] + share * (b[i] - a[i]));
                    part.place.point(sight.drawn(p, minus(b, a)).unwrap_or(p))
                })
            });
        }
        said.draft = draft.map(|ruler| says(&ruler)).filter(|s| matches!(s, Shown::Reads(_)));
        said
    }

    fn lost(&self, ruler: &Ruler, why: &anyhow::Error) -> Shown {
        let was = |tip: &Tip| {
            let part = tip.object.as_ref().and_then(|id| self.parts.places.get(id));
            let part = part.and_then(|i| self.parts.all.get(*i as usize));
            part.map_or(tip.at, |part| part.place.point(tip.at))
        };
        let start = was(&ruler.start);
        Shown::Lost(why.to_string(), [start, ruler.end.as_ref().map_or(start, was)])
    }
}

fn is_exact(landing: &Landing) -> bool {
    !matches!(landing.target, Target::Edge | Target::Face)
}

impl Inside {
    /// The mouse and the keys of the Measure tool. True when the mouse is its own.
    pub(crate) fn measures(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        (self.measuring.over, self.measuring.shown, self.measuring.draft) = (None, None, None);
        self.keep_made();
        let free = !ui.something_open() && self.form.is_none() && self.dropper.is_none() && !self.is_picking();
        let others = ui.input.shift && ui.pressed(Button::Right) || self.look.aim.is_some();
        if self.look.tool != Some(MEASURE) {
            (self.measuring.drawing, self.measuring.picked) = (None, None);
            return false;
        }
        if !free || others {
            return false;
        }
        if ui.away {
            self.measuring.drawing = None;
        }
        let there = |id: &Name| rulers(&self.now.scene).iter().any(|(r, _)| r == id);
        if self.measuring.picked.as_ref().is_some_and(|id| !there(id)) {
            self.measuring.picked = None;
        }
        let gives_up = self.measuring.drawing.is_some() && ui.pressed(Button::Right);
        if gives_up || ui.key("Escape") {
            if self.measuring.drawing.take().is_none() && self.measuring.picked.take().is_none() {
                self.look.tool = None;
            }
            ui.again(0.0);
            return true;
        }
        let takes_away = command("delete").map_or(vec![], |c| self.chosen.keys(c).to_vec());
        if self.measuring.drawing.is_none() && takes_away.iter().any(|k| ui.key(k)) {
            match self.measuring.picked.take() {
                Some(id) => {
                    let ids = Value::List([Value::Text(id)].into());
                    self.ask_ruler("remove_rulers", [("rulers", ids)]);
                }
                // whoever means a ruler must not lose an object
                None => self.desk.note("Click a ruler first: then this takes it out"),
            }
            return true;
        }
        match self.measuring.drawing.take() {
            Some(drawing) => {
                self.measuring.drawing = self.draw_on(ui, view, touch, parts, drawing);
                true
            }
            None => self.may_measure(ui, view, touch, parts),
        }
    }

    /// Nothing is being drawn yet: what a press would begin.
    fn may_measure(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        if ui.pressed(Button::Right) {
            return false; // the menu
        }
        let Some(mouse) = ui.mouse().filter(|_| touch.hover) else {
            return false;
        };
        let spot = self.spot(ui, view, mouse, parts);
        let (landing, fresh) = self.seek_place(&spot);
        ui.asks.cursor = Cursor::Cross;
        let over = self.ruler_under(ui, view, &spot.camera, mouse);
        // its line lies on what it measures: a corner there counts for more
        let over = over.filter(|(_, _, by_name)| *by_name || !landing.as_ref().is_some_and(is_exact));
        let begins = touch.pressed && ui.pressed(Button::Left);
        let begun = |what| Drawing {
            what,
            down: mouse,
            since: ui.input.time,
            moved: false,
            clicked: false,
            last: None,
        };
        if let Some((id, which, _)) = over {
            ui.asks.cursor = Cursor::Hand;
            if begins && let Some((_, ruler)) = rulers(&self.now.scene).into_iter().find(|(r, _)| *r == id) {
                self.measuring.drawing = Some(begun(Drawn::Other(id.clone(), Box::new(ruler), which)));
            }
            self.measuring.over = Some(id);
            return true;
        }
        let tip = landing.as_ref().map(|l| self.tip_of(l, parts));
        self.measuring.shown = landing;
        let through = tip.filter(|_| ui.input.shift).map(|tip| Draft::Through(Box::new(tip)));
        if begins && ui.input.shift {
            match through.filter(|_| fresh) {
                Some(through) => self.make(through, None, parts),
                None => self.desk.note("Point at a face for a moment, then click"),
            }
        } else if begins {
            self.measuring.drawing = Some(begun(Drawn::New {
                first: Box::new(spot),
                start: None,
            }));
            ui.again(0.0);
        } else {
            self.measuring.draft = through;
        }
        true
    }

    /// Goes on with a ruler until it has both ends. None once it is done.
    fn draw_on(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts, mut d: Drawing) -> Option<Drawing> {
        let now = ui.input.time;
        ui.asks.cursor = Cursor::Cross;
        let mouse = ui.mouse();
        let here = mouse.map(|m| self.spot(ui, view, m, parts));
        d.moved |= mouse.is_some_and(|m| (m[0] - d.down[0]).hypot(m[1] - d.down[1]) > DRAWS);
        let mut ends = false;
        if d.last.is_none() {
            if d.clicked {
                ends = touch.pressed && ui.pressed(Button::Left);
            } else if !ui.held(Button::Left) {
                ends = d.moved;
                d.clicked = !d.moved;
            }
        }
        if let Some(here) = here.clone().filter(|_| ends) {
            d.last = Some((here, now));
        }
        if let Drawn::New { first, start } = &mut d.what
            && start.is_none()
        {
            let (landing, fresh) = self.seek_place(first);
            if !fresh && now - d.since < WAITS {
                ui.again(0.02);
                return Some(d);
            }
            *start = Some(Box::new(match &landing {
                Some(landing) => self.tip_of(landing, parts),
                None => Tip::free(on_nothing(
                    &self.now.scene,
                    &first.camera,
                    first.at,
                    first.camera.target,
                )),
            }));
            ui.again(0.0);
        }
        if let Drawn::Other(id, ..) = &d.what {
            if d.clicked {
                self.measuring.picked = Some(id.clone());
                ui.again(0.0);
                return None;
            }
            self.measuring.over = Some(id.clone());
            if !d.moved {
                return Some(d);
            }
        }
        let start = match &d.what {
            Drawn::New { start, .. } => *start.clone().expect("it was found above"),
            Drawn::Other(_, ruler, _) => ruler.start.clone(),
        };
        if d.clicked && ui.key("Return") {
            self.make(Draft::Ruler(Box::new(alone(of_its_own(start)))), None, parts);
            return None;
        }
        let Some(spot) = d.last.as_ref().map(|(spot, _)| spot.clone()).or(here) else {
            return Some(d);
        };
        let (landing, fresh) = self.seek_place(&spot);
        let tip = match &landing {
            Some(landing) => self.tip_of(landing, parts),
            None => {
                let was = stood_before(&start, parts);
                Tip::free(on_nothing(&self.now.scene, &spot.camera, spot.at, was))
            }
        };
        self.measuring.shown = landing;
        let ruler = match &d.what {
            Drawn::New { .. } => Ruler {
                end: Some(tip.clone()),
                ..alone(start.clone())
            },
            Drawn::Other(_, ruler, which) => {
                let mut ruler = ruler.clone();
                match *which {
                    "start" => ruler.start = tip.clone(),
                    "end" => ruler.end = Some(tip.clone()),
                    _ => ruler.corner = Some(tip.clone()),
                }
                ruler.straight = false; // found anew, for where it is now
                *ruler
            }
        };
        if (d.moved || d.clicked) && ruler.end.as_ref() != Some(&ruler.start) {
            self.measuring.draft = Some(Draft::Ruler(Box::new(ruler)));
        }
        let Some((_, since)) = &d.last else {
            return Some(d);
        };
        if !fresh && now - since < WAITS {
            ui.again(0.02);
            return Some(d);
        }
        match (d.what, self.measuring.draft.clone()) {
            (Drawn::New { .. }, _) if tip == start => self.desk.note("Both ends are in one place"),
            (_, None) => {}
            (Drawn::New { .. }, Some(draft)) => self.make(draft, None, parts),
            (Drawn::Other(id, ..), Some(draft)) => self.make(draft, Some(id), parts),
        }
        ui.again(0.0);
        None
    }

    fn seek_place(&mut self, spot: &Spot) -> (Option<Landing>, bool) {
        let exact = |t: &(Target, &str)| !matches!(t.0, Target::Square | Target::Volume);
        let to: Vec<Target> = Target::ALL.iter().filter(|t| exact(t)).map(|t| t.0).collect();
        let seeks = Seeks {
            to: Targets::of(&to),
            from: None,
            held: Arc::default(),
            among: Among::Others,
        };
        self.seek(spot.clone(), seeks)
    }

    /// How a ruler holds on to a place.
    fn tip_of(&self, landing: &Landing, parts: &Parts) -> Tip {
        let Some(object) = &landing.object else {
            return Tip::free(landing.at);
        };
        if let Some(tip) = &landing.tip {
            return (**tip).clone();
        }
        if landing.target == Target::Origin {
            return Tip {
                spot: TipSpot::Origin,
                ..Tip::on(object, [0.0; 3])
            };
        }
        let part = parts.places.get(object).and_then(|i| parts.all.get(*i as usize));
        part.map_or_else(
            || Tip::free(landing.at),
            |part| Tip::on(object, part.back.point(landing.at)),
        )
    }

    fn ask_ruler<const N: usize>(&self, id: &str, args: [(&str, Value); N]) {
        self.desk.ask(Ask {
            id: id.into(),
            args: args.into_iter().map(|(n, v)| (n.into(), v)).collect(),
            drag: None,
        });
    }

    /// Works one out that says nothing yet, or maybe never: only one that does is kept.
    fn make(&mut self, draft: Draft, changes: Option<Name>, parts: &Parts) {
        let (parts, twins) = (parts.clone(), self.grab.twins.clone());
        let makes = self.work_out(move |_| {
            let ruler = draft.ruler(&parts, &twins);
            let ruler = ruler.and_then(|r| r.says(|tip| stands(tip, &parts, &twins)).map(|_| r));
            Ok(ruler.map_err(|why| why.to_string()))
        });
        self.measuring.makes = Some((changes, makes));
    }

    fn keep_made(&mut self) {
        let Some((changes, makes)) = &self.measuring.makes else {
            return;
        };
        match makes.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {}
            Ok(Err(why)) => self.desk.note(&why),
            Ok(Ok(ruler)) => {
                let all = ruler.write(Map::default());
                let args = all.map().into_iter().flat_map(Map::iter);
                let mut args: Vec<(Name, Value)> = args.map(|(n, v)| (n.clone(), v.clone())).collect();
                let id = match changes {
                    None => "add_ruler",
                    Some(id) => {
                        args.retain(|(n, _)| &**n != "straight");
                        args.extend([
                            ("ruler".into(), Value::Text(id.clone())),
                            ("straight".into(), ruler.straight.into()),
                        ]);
                        "change_ruler"
                    }
                };
                self.desk.ask(Ask {
                    id: id.into(),
                    args: args.into_iter().collect(),
                    drag: None,
                });
            }
        }
        self.measuring.makes = None;
    }

    /// Has worked out what all rulers say of what is shown now.
    pub(crate) fn read_rulers(&mut self, ui: &mut Ui, parts: &Parts) {
        self.sum_sizes(parts);
        let has_sizes = self.look.view().sizes && self.look.view().overlays;
        let picks = self.now.parts.clone();
        let asked = Asked {
            picks: (has_sizes && (1..=2).contains(&picks.len())).then_some(picks),
            rulers: rulers(&self.now.scene),
            draft: self.measuring.draft.clone(),
            parts: parts.clone(),
        };
        if let Some((of, answer)) = self.measuring.finds.take() {
            match answer.try_recv() {
                Ok(said) => {
                    self.measuring.said = Some((of, Arc::new(said)));
                    if self.measuring.picked.is_some() {
                        ui.again(0.0); // its field was drawn already, with the number from before
                    }
                }
                Err(TryRecvError::Empty) => self.measuring.finds = Some((of, answer)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        if asked.rulers.is_empty() && asked.draft.is_none() && asked.picks.is_none() {
            self.measuring.said = None;
            return;
        }
        let known = self.measuring.said.as_ref().is_some_and(|(of, _)| of.same(&asked));
        if !known && self.measuring.finds.is_none() {
            let (of, twins) = (asked.clone(), self.grab.twins.clone());
            let answer = self.work_out(move |_| Ok(of.answer(&twins)));
            self.measuring.finds = Some((asked, answer));
        }
    }

    /// The number of the picked ruler, to type another one. Before the mouse in the view: a click on it is its own.
    pub(crate) fn ruler_field(&mut self, ui: &mut Ui, view: Rect) {
        let m = &self.measuring;
        let Some(id) = m
            .picked
            .clone()
            .filter(|_| m.drawing.is_none() && self.look.tool == Some(MEASURE))
        else {
            return;
        };
        let Some((_, said)) = m.said.clone() else { return };
        let Some(which) = said.rulers.iter().position(|(r, ..)| *r == id) else {
            return;
        };
        let Shown::Reads(reading) = &said.rulers[which].2 else {
            return;
        };
        let camera = self.look.view().camera;
        let Some(r) = self.labels(ui, self.look.at, view, &camera, &said)[which] else {
            return;
        };
        let number = self.ruler_number(reading.kind, reading.value);
        let how = TextField {
            label: "What the ruler says",
            face: Face::Strong,
            lines: false,
            framed: true,
        };
        let r = rect(
            r.middle()[0] - r.w.max(84.0) / 2.0,
            r.y - 2.0,
            r.w.max(84.0),
            HIGH + 4.0,
        );
        let field = Id::of(("ruler", &*id));
        let (Some(Typed::Enter(typed)) | Some(Typed::Done(typed))) = ui.text_field(field, r, &number, how) else {
            return;
        };
        if typed == number {
            return;
        }
        let unit = shown_unit(&self.units, if reading.kind == ReadingKind::Angle { "°" } else { "m" });
        // a number alone is in the unit that stood there
        let unit = if number.ends_with(" mm") {
            Unit { shown: "mm", ..unit }
        } else {
            unit
        };
        match reckon(&typed, &unit) {
            Ok(entry) => {
                let to = match entry {
                    Entry::To(x) => x,
                    Entry::Add(x) => reading.value + x,
                    Entry::Times(x) => reading.value * x,
                };
                self.ask_ruler("set_ruler", [("ruler", Value::Text(id)), ("value", to.into())]);
            }
            Err(why) => self.desk.note(&why),
        }
    }

    /// Has worked out how much there is of what is picked. Not while it is dragged: each new shape has to be gone through.
    fn sum_sizes(&mut self, parts: &Parts) {
        if let Some((of, answer)) = self.measuring.sums.take() {
            match answer.try_recv() {
                Ok(sizes) => self.measuring.sizes = Some((of, sizes)),
                Err(TryRecvError::Empty) => self.measuring.sums = Some((of, answer)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let picked = Picked {
            picks: self.now.parts.clone(),
            parts: parts.clone(),
        };
        if self.measuring.sizes.as_ref().is_some_and(|(of, _)| !of.same(&picked)) {
            self.measuring.sizes = None;
        }
        let rests = self.drag.is_none() && self.desk.dragged().is_none();
        let wanted = self.look.view().sizes && self.look.view().overlays && !picked.picks.is_empty();
        if wanted && rests && self.measuring.sizes.is_none() && self.measuring.sums.is_none() {
            let (of, nets) = (picked.clone(), self.desk.nets().clone());
            let answer = self.work_out(move |job| of.sizes(&nets, job));
            self.measuring.sums = Some((picked, answer));
        }
    }

    /// How much there is of what is picked, in words. None when that is nothing or not known yet.
    pub(crate) fn sizes_say(&self) -> Option<String> {
        let (_, sizes) = self.measuring.sizes.as_ref()?;
        let mut all = vec![];
        if sizes.edges > 0 {
            let long = self.ruler_number(ReadingKind::Length, sizes.length);
            all.push(format!("{}: {long}", counted(sizes.edges, "edge")));
        }
        if sizes.faces > 0 {
            let unit = shown_unit(&self.units, "m");
            let area = sizes.area.map_or("area not known".into(), |area| {
                let side = unit.back(1.0);
                let (area, name) = match (area / side / side, unit.shown) {
                    (x, "m") if x < 0.001 => (1e6 * x, "mm"),
                    (x, name) => (x, name),
                };
                let area = if area < 1.0 {
                    few(area)
                } else {
                    short(&format!("{area:.4}")).to_owned()
                };
                format!("{area} {name}\u{b2}")
            });
            all.push(format!("{}: {area}", counted(sizes.faces, "face")));
        }
        (!all.is_empty()).then(|| all.join("   "))
    }

    /// The ruler under the pointer, which place of it a drag moves, and whether that is by what it says.
    fn ruler_under(
        &self,
        ui: &mut Ui,
        view: Rect,
        camera: &Camera,
        mouse: [f32; 2],
    ) -> Option<(Name, &'static str, bool)> {
        let (_, said) = self.measuring.said.as_ref()?;
        let hidden = self.drawn_in(self.look.at, &Parts::default()).1;
        let far = |p: [f32; 2]| (p[0] - mouse[0]).hypot(p[1] - mouse[1]);
        let mut near: Option<(f32, (Name, &'static str, bool))> = None;
        let labels = self.labels(ui, self.look.at, view, camera, said);
        for ((id, on, shown), label) in said.rulers.iter().zip(labels) {
            if on.iter().any(|o| hidden.contains(o)) {
                continue;
            }
            let mut take = |off: f32, which, by_name| {
                if off <= NEAR && near.as_ref().is_none_or(|(least, _)| off < *least) {
                    near = Some((off, (id.clone(), which, by_name)));
                }
            };
            if label.is_some_and(|r| r.has(mouse)) {
                take(-1.0, "corner", true);
            }
            let ends = shown.held().map(|p| on_screen(camera, view, p));
            for (which, end) in ["start", "end"].iter().zip(ends) {
                // an end is where the next ruler begins too: only a picked one gives it to the hand
                if let Some(end) = end.filter(|_| self.measuring.picked.as_ref() == Some(id)) {
                    take(far(end) - NEAR, which, true);
                }
            }
            for line in shown.lines() {
                if let Some([a, b]) = line_on_screen(camera, view, line) {
                    let (way, to) = ([b[0] - a[0], b[1] - a[1]], [mouse[0] - a[0], mouse[1] - a[1]]);
                    let share = (way[0] * to[0] + way[1] * to[1]) / (way[0].powi(2) + way[1].powi(2)).max(1e-6);
                    let share = share.clamp(0.0, 1.0);
                    take(far([a[0] + way[0] * share, a[1] + way[1] * share]), "corner", false);
                }
            }
        }
        near.map(|(_, found)| found)
    }

    /// All rulers, and the one that is being drawn.
    pub(crate) fn ruler_marks(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera) {
        if !self.look.views[i].overlays {
            return;
        }
        let hidden = self.drawn_in(i, &Parts::default()).1;
        let moved = match &self.measuring.drawing {
            Some(Drawing {
                what: Drawn::Other(id, ..),
                moved: true,
                ..
            }) => Some(id),
            _ => None,
        };
        let has_tool = self.look.tool == Some(MEASURE);
        if let Some((_, said)) = &self.measuring.said {
            let labels = self.labels(ui, i, view, camera, said);
            let words = |which: usize, more, has_field| Words {
                labels: &labels,
                which,
                more,
                has_field,
            };
            for (k, (id, on, shown)) in said.rulers.iter().enumerate() {
                if on.iter().any(|o| hidden.contains(o)) || moved == Some(id) {
                    continue;
                }
                let is_picked = self.measuring.picked.as_ref() == Some(id);
                let is_field = is_picked && has_tool && i == self.look.at && self.measuring.drawing.is_none();
                let is_field = is_field && matches!(shown, Shown::Reads(_));
                let color = match shown {
                    _ if is_picked => t::AMBER,
                    _ if self.measuring.over.as_ref() == Some(id) => t::VALUE,
                    Shown::Lost(..) => t::TEXT_FAINT,
                    Shown::Reads(_) if has_tool => t::TEXT,
                    Shown::Reads(_) => t::TEXT_SOFT,
                };
                self.ruler_mark(ui, view, camera, shown, color, words(k, is_picked, is_field));
            }
            if let Some(shown) = said
                .picks
                .as_ref()
                .filter(|_| i == self.look.at && self.look.view().sizes)
            {
                let is_edge = matches!(&*self.now.parts, [one] if one.handle.kind == HandleKind::Edge);
                match shown {
                    // its line is the edge itself, and would show what the shape hides of it
                    Shown::Reads(reading) if is_edge && reading.kind == ReadingKind::Length => {
                        self.ruler_words(ui, shown, t::AMBER, words(said.rulers.len(), false, false));
                    }
                    _ => self.ruler_mark(
                        ui,
                        view,
                        camera,
                        shown,
                        t::AMBER,
                        words(said.rulers.len(), false, false),
                    ),
                }
            }
            if let Some(shown) = said.draft.as_ref().filter(|_| i == self.look.at) {
                self.ruler_mark(
                    ui,
                    view,
                    camera,
                    shown,
                    t::CYAN,
                    words(said.rulers.len() + 1, true, false),
                );
            }
        }
        if let Some(landing) = self.measuring.shown.as_ref().filter(|_| i == self.look.at) {
            landing_mark(ui, view, camera, landing);
        }
    }

    /// Where the words of each ruler are, then those of what is picked and of the ruler that is being drawn. None lies over
    /// one before it, as long as there is room.
    fn labels(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera, said: &Said) -> Vec<Option<Rect>> {
        let hidden = self.drawn_in(i, &Parts::default()).1;
        let rulers = said.rulers.iter();
        let rulers = rulers.map(|(_, on, shown)| (!on.iter().any(|o| hidden.contains(o))).then_some(shown));
        let here = i == self.look.at;
        let picks = said.picks.as_ref().filter(|_| here && self.look.view().sizes);
        let all = rulers.chain([picks, said.draft.as_ref().filter(|_| here)]);
        let mut labels: Vec<Option<Rect>> = vec![];
        for shown in all {
            let own = shown.and_then(|shown| label_at(ui, view, camera, shown, &self.ruler_text(shown)));
            labels.push(own.map(|r| beside(r, &labels)));
        }
        labels
    }

    fn ruler_mark(&self, ui: &mut Ui, view: Rect, camera: &Camera, shown: &Shown, color: Color, words: Words) {
        let lines = shown.lines();
        // dark below, so that it shows on anything
        for (wide, color) in [(4.0, t::APP.thin(0.6)), (1.75, color)] {
            for line in &lines {
                if let Some([a, b]) = line_on_screen(camera, view, *line) {
                    ui.line(a, b, wide, color);
                }
            }
        }
        if let Shown::Reads(reading) = shown {
            // from what the hand holds to where the measure ends
            for i in 0..2 {
                if let Some([a, b]) = line_on_screen(camera, view, [reading.held[i], reading.ends[i]]) {
                    dashes(ui, a, b, color.thin(0.7));
                }
            }
        }
        for end in shown.held().iter().filter_map(|p| on_screen(camera, view, *p)) {
            ui.fill(rect(end[0] - 4.0, end[1] - 4.0, 8.0, 8.0), t::APP.thin(0.8), 4.0);
            ui.fill(rect(end[0] - 2.5, end[1] - 2.5, 5.0, 5.0), color, 2.5);
        }
        self.ruler_words(ui, shown, color, words);
    }

    fn ruler_words(&self, ui: &mut Ui, shown: &Shown, color: Color, words: Words) {
        let Some(r) = words.labels[words.which] else {
            return;
        };
        if !words.has_field {
            let text = self.ruler_text(shown);
            ui.framed(r, t::APP.thin(0.88), color.thin(0.6), 4.0);
            ui.centered(r, &text, Face::Strong, t::SMALL, color);
        }
        if let Shown::Reads(reading) = shown
            && words.more
            && reading.kind == ReadingKind::Length
        {
            let parts = reading.parts().map(|x| self.ruler_number(ReadingKind::Length, x));
            let axes = [crate::overlays::X, crate::overlays::Y, crate::overlays::Z];
            let texts: [String; 3] = std::array::from_fn(|i| format!("{} {}", ["X", "Y", "Z"][i], parts[i]));
            let wide = texts.iter().map(|text| ui.width(text, Face::Plain, t::SMALL) + 12.0);
            let wide = wide.sum::<f32>() + 4.0;
            let row = |y: f32| rect(r.middle()[0] - wide / 2.0, y, wide, HIGH);
            let (below, above) = (row(r.bottom() + 3.0), row(r.y - 3.0 - HIGH));
            let r = if is_free(below, words.labels) || !is_free(above, words.labels) {
                below
            } else {
                above
            };
            ui.framed(r, t::APP.thin(0.88), Color::NONE, 4.0);
            let mut x = r.x + 8.0;
            for (text, color) in texts.iter().zip(axes) {
                x += ui.label(rect(x, r.y, wide, HIGH), text, Face::Plain, t::SMALL, color) + 12.0;
            }
        }
    }

    fn ruler_number(&self, kind: ReadingKind, value: f64) -> String {
        // less than an atom is what reckoning leaves
        let value = if value.abs() < 1e-10 { 0.0 } else { value };
        // where four places would leave next to nothing of it
        let meters = shown_unit(&self.units, "m");
        if kind != ReadingKind::Angle && meters.shown == "m" && (1e-9..0.01).contains(&meters.out(value)) {
            return small(value, &meters);
        }
        let (unit, places) = match kind {
            ReadingKind::Angle => ("°", 2),
            _ => ("m", 4),
        };
        let shown = shown_unit(&self.units, unit).write(value, places);
        // 1.2000 m is 1.2 m
        match shown.split_once(' ') {
            Some((number, unit)) if number.contains('.') && !unit.contains(' ') => {
                format!("{} {unit}", short(number))
            }
            _ => shown,
        }
    }

    fn ruler_text(&self, shown: &Shown) -> String {
        let reading = match shown {
            Shown::Reads(reading) => reading,
            Shown::Lost(why, _) => return why.clone(),
        };
        let mut text = self.ruler_number(reading.kind, reading.value);
        if reading.kind == ReadingKind::Radius {
            text = format!("Radius {text}");
        }
        if reading.about {
            text = format!("About {text}");
        }
        if let Some(turned) = reading.turned {
            text += &format!(", {} apart", self.ruler_number(ReadingKind::Angle, turned));
        }
        if reading.covered {
            text += " (covered)";
        }
        text
    }

    /// What the bar below says while this tool is in the hand.
    pub(crate) fn measures_says(&self) -> Option<[String; 2]> {
        if self.look.tool != Some(MEASURE) {
            return None;
        }
        let m = &self.measuring;
        let on = m.shown.as_ref().map_or(String::new(), name_of);
        let said = m.said.as_ref().and_then(|(_, said)| said.draft.as_ref());
        let said = said
            .filter(|_| m.draft.is_some())
            .map(|s| self.ruler_text(s))
            .unwrap_or_default();
        let keys = match (&m.drawing, &m.over, &m.picked) {
            (Some(d), ..) if d.clicked => "Click: end it there   Enter: the size of the edge itself   Escape: leave it",
            (Some(_), ..) => "Let go: put it there   Escape: leave it",
            (None, Some(_), _) => "Click: pick this ruler   Drag: bend it into an angle",
            (None, None, Some(_)) => {
                "Click its number: type another one   Drag an end: put it elsewhere   Delete: take it out   Escape: let go of it"
            }
            _ => "Click two places or drag: measure   Shift+click a face: how thick   Escape: done",
        };
        Some([format!("Measure   {said}   {on}").trim_end().to_owned(), keys.into()])
    }
}

fn alone(start: Tip) -> Ruler {
    Ruler {
        start,
        end: None,
        corner: None,
        straight: false,
    }
}

/// An edge has a size of its own wherever it was taken, also in its middle or its center.
fn of_its_own(mut tip: Tip) -> Tip {
    if let Some(part) = tip.part.as_ref().filter(|p| p.handle.kind == HandleKind::Edge) {
        (tip.spot, tip.at) = (TipSpot::Here, part.at);
    }
    tip
}

fn stood_before(tip: &Tip, parts: &Parts) -> V3 {
    let part = tip.object.as_ref().and_then(|id| parts.places.get(id));
    let part = part.and_then(|i| parts.all.get(*i as usize));
    part.map_or(tip.at, |part| part.place.point(tip.at))
}

impl Shown {
    fn held(&self) -> [V3; 2] {
        match self {
            Shown::Reads(reading) => reading.held,
            Shown::Lost(_, ends) => *ends,
        }
    }

    /// In the world: the ruler itself, or both sides of an angle and the arc between them.
    fn lines(&self) -> Vec<[V3; 2]> {
        let Shown::Reads(reading) = self else {
            return vec![self.held()];
        };
        let Some(corner) = reading.corner else {
            return vec![reading.ends];
        };
        let arc = self.arc();
        let sides = reading.held.map(|end| [corner, end]);
        sides.into_iter().chain(arc.windows(2).map(|w| [w[0], w[1]])).collect()
    }

    fn arc(&self) -> Vec<V3> {
        const STEPS: usize = 24;
        let Shown::Reads(Reading {
            corner: Some(corner),
            held,
            ..
        }) = self
        else {
            return vec![];
        };
        let ways = held.map(|end| minus(end, *corner));
        let long = |v: V3| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let r = 0.4 * ways.map(long).into_iter().fold(f64::INFINITY, f64::min);
        let [Some(a), Some(b)] = ways.map(unit) else {
            return vec![];
        };
        let cos: f64 = (0..3).map(|i| a[i] * b[i]).sum();
        // in the plane of both, square to the first
        let Some(up) = unit(std::array::from_fn(|i| b[i] - a[i] * cos)) else {
            return vec![];
        };
        let full = cos.clamp(-1.0, 1.0).acos();
        let at = |k: usize| {
            let (s, c) = (full * k as f64 / STEPS as f64).sin_cos();
            std::array::from_fn(|i| corner[i] + r * (a[i] * c + up[i] * s))
        };
        (0..=STEPS).map(at).collect()
    }

    /// What it says is written halfway along this.
    fn span(&self) -> [V3; 2] {
        let arc = self.arc();
        match self {
            Shown::Reads(reading) if arc.is_empty() => reading.ends,
            _ if arc.is_empty() => self.held(),
            _ => [arc[arc.len() / 2 - 1], arc[arc.len() / 2 + 1]],
        }
    }
}

fn label_at(ui: &mut Ui, view: Rect, camera: &Camera, shown: &Shown, text: &str) -> Option<Rect> {
    let [a, b] = shown.span();
    let [x, y] = on_screen(camera, view, std::array::from_fn(|i| 0.5 * (a[i] + b[i])))?;
    let w = ui.width(text, Face::Strong, t::SMALL) + 14.0;
    // a short line would be gone under it
    let ends = line_on_screen(camera, view, shown.span());
    let is_short = ends.is_some_and(|[a, b]| (a[0] - b[0]).hypot(a[1] - b[1]) < w + 30.0);
    let y = if is_short {
        y.min(ends?[0][1]).min(ends?[1][1]) - HIGH
    } else {
        y
    };
    let r = rect(x - w / 2.0, y - HIGH / 2.0, w, HIGH);
    (r.right() > view.x && r.x < view.right() && r.bottom() > view.y && r.y < view.bottom()).then_some(r)
}

/// What is to be written at a ruler.
struct Words<'a> {
    /// Of all of them, and which one is its own.
    labels: &'a [Option<Rect>],
    which: usize,
    /// With its parts along the axes.
    more: bool,
    /// A field lies where its words would be.
    has_field: bool,
}

fn is_free(r: Rect, others: &[Option<Rect>]) -> bool {
    let meets = |o: &Rect| r.x < o.right() && o.x < r.right() && r.y < o.bottom() && o.y < r.bottom();
    !others.iter().flatten().any(meets)
}

/// The nearest place above or below where a label lies over none of the others. Its own one when they are all around.
fn beside(r: Rect, others: &[Option<Rect>]) -> Rect {
    let rows = (0..13).map(|k: i32| if k % 2 == 0 { k / 2 } else { -(k / 2 + 1) });
    let mut places = rows.map(|row| rect(r.x, r.y + row as f32 * (HIGH + 3.0), r.w, r.h));
    places.find(|p| is_free(*p, others)).unwrap_or(r)
}

/// Three digits that count.
pub(crate) fn few(x: f64) -> String {
    let more = (2.0 - x.abs().max(1e-12).log10().floor()).clamp(0.0, 12.0) as usize;
    short(&format!("{x:.more$}")).to_owned()
}

/// A length that can be very small, with three digits that count. In millimeters where meters would begin with zeros.
pub(crate) fn small(size: f64, unit: &Unit) -> String {
    let (x, name) = match (unit.out(size), unit.shown) {
        (x, "m") if x < 0.1 => (1000.0 * x, "mm"),
        (x, name) => (x, name),
    };
    format!("{} {name}", few(x))
}

/// 1.2000 is 1.2
pub(crate) fn short(number: &str) -> &str {
    match number.contains('.') {
        true => number.trim_end_matches('0').trim_end_matches('.'),
        false => number,
    }
}

fn dashes(ui: &mut Ui, a: [f32; 2], b: [f32; 2], color: Color) {
    const MOST: f32 = 200.0;
    let long = (b[0] - a[0]).hypot(b[1] - a[1]);
    let many = (long / 7.0).clamp(0.0, MOST);
    let at = |k: f32| [a[0] + (b[0] - a[0]) * k / many, a[1] + (b[1] - a[1]) * k / many];
    for k in 0..many as usize {
        ui.line(at(k as f32), at(k as f32 + 0.5), 1.25, color);
    }
}
