// SPDX-License-Identifier: GPL-3.0-or-later
//! Landing on what is near the pointer: for every tool that runs, for the 3D cursor, for the work plane and for the point tools
//! turn about. What is there is worked out in a job from the shapes themselves; the window shows the last answer, and a click waits
//! for the one of its own place.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Aim, Args, Ask, CURSOR, Camera, Target, Targets};
use orrastra_field::{Shape, Standing};
use orrastra_nodes::{Anchor, places};
use orrastra_scene::{
    Matrix, Name, Rotation, Scene, Turn, V3, Value, across, dot, flipped, minus, neat, plus, standing, turned, unit,
    way,
};
use orrastra_tools::plane::{Side, by_parts};
use orrastra_tools::{Found, Landing, Plane, Search};
use orrastra_ui::{Button, Color, Cursor, Face, Quad, Rect, Touch, Ui, rect, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::dragging::dots;
use crate::grab::Twins;
use crate::overlays::{X, Y, Z, line_on_screen, on_screen};
use crate::picking::Spot;

/// From so many points off a place is landed on.
const REACH: f64 = 12.0;
/// So many middles and centers that the pointer has shown stay where they can be landed on.
const KNOWN: usize = 24;
/// A click waits so long for what is under it, then it goes by what is known. In seconds.
pub(crate) const WAITS: f64 = 1.0;

/// What is looked for.
#[derive(Clone)]
pub(crate) struct Seeks {
    pub to: Targets,
    /// Where the tool began.
    pub from: Option<V3>,
    /// What a tool moves, with what hangs on it.
    pub held: Arc<HashSet<Name>>,
    pub among: Among,
}

/// Which objects count.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Among {
    /// All but the held ones: while those move, all else stands still.
    Others,
    /// Only the held ones, also those that nothing else snaps to.
    Held,
    All,
    /// All, but not the origins of the held ones: those move while their shapes stay.
    Shapes,
}

impl Among {
    /// Nothing that counts moves while a tool runs.
    fn stays(self) -> bool {
        matches!(self, Among::Others | Among::Shapes)
    }
}

/// What is known of the places near the pointer.
#[derive(Default)]
pub(crate) struct Snaps {
    finds: Option<(Asked, Receiver<Answer>)>,
    have: Option<(Asked, Option<Landing>)>,
    /// Middles and centers of what the pointer went over, for as long as the view stays: from elsewhere the thing itself can hide them.
    known: Vec<Landing>,
    seen: Option<Camera>,
    /// The work plane that edges were looked for on.
    crossed: Option<(V3, V3)>,
    /// What the next click would land on, when no tool runs.
    shown: Option<Landing>,
    /// A press that places something, until the button is let go of and what is under it is known.
    placing: Option<Placing>,
    /// The work plane by what is picked, once that is worked out, and whether the view then looks onto it.
    laying: Option<(bool, Receiver<Laid>)>,
    /// The side that is to be laid on the next one that is clicked, and how its object stood then.
    side: Option<(Landing, Matrix)>,
    /// What is to throw a shadow, which the next click lays.
    pub(crate) caster: Option<V3>,
    /// The light that was placed last, while it is not yet told what stands in its way.
    pub(crate) lit: Option<crate::lamps::Placed>,
}

impl Snaps {
    pub(crate) fn placing_something(&self) -> bool {
        self.placing.is_some()
    }
}

/// A side that was clicked, after its object went from one place to another. None when it was made flat.
fn carried(side: Landing, from: &Matrix, to: &Matrix) -> Option<Landing> {
    if from.same(to, 1.0) {
        return Some(side);
    }
    let on = to.of(&from.back()?);
    let back = flipped(&on.back()?.turn);
    Some(Landing {
        at: on.point(side.at),
        out: side.out.and_then(|out| unit(way(&back, out))),
        along: side.along.map(|along| on.way(along)),
        ..side
    })
}

/// A work plane, or why there is none.
type Laid = Result<(V3, Turn), String>;

struct Placing {
    what: Placed,
    button: Button,
    /// All of it is one step to undo.
    drag: u64,
    /// Where the pointer was last with the button down. The hand goes on, and maybe out of the view, before it is known what is there.
    spot: Spot,
    /// When the button was let go of.
    since: Option<f64>,
    /// With nothing picked, the object that was clicked: its origin goes along with the hand from then on.
    clicked: Option<Name>,
    /// Of a light that is being placed: how many times as far off the wheel made it.
    times: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Placed {
    Cursor,
    Pivot,
    Plane,
    Origin,
    Towards,
    Follow,
    Side,
    OtherSide,
    New(&'static str),
    PlaneFacing,
    /// The picked lights, by what their light is to do there.
    Light(By),
    /// What is to throw a shadow, which the next click lays.
    Caster,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum By {
    Shine,
    Face,
    Shadow,
}

impl By {
    pub(crate) fn word(self) -> &'static str {
        match self {
            By::Shine => "shine",
            By::Face => "face",
            By::Shadow => "shadow",
        }
    }
}

pub(crate) struct Answer {
    pub landing: Option<Landing>,
    known: Vec<Landing>,
}

/// Which question an answer belongs to.
struct Asked {
    spot: Spot,
    to: Targets,
    from: Option<V3>,
    among: Among,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        (self.to, self.from, self.among) == (o.to, o.from, o.among)
            && self.spot.same_place(&o.spot)
            && (self.among.stays() || Arc::ptr_eq(&self.spot.parts.all, &o.spot.parts.all))
    }
}

impl Spot {
    /// What the pointer could land on, the likeliest first, and the places to remember.
    pub fn lands(&self, scene: &Scene, seeks: &Seeks, known: Vec<Landing>) -> Answer {
        let search = Search {
            camera: &self.camera,
            at: self.at,
            point: self.point,
            reach: REACH,
            to: seeks.to,
            from: seeks.from,
            planes: &[],
        };
        let work_plane = scene
            .plane()
            .map(|(at, degrees)| (at, turned(degrees).map(|row| row[2])));
        let crosses = seeks.to.has(Target::Crossing);
        // where edges can go through something: the mirrors of the shape itself, and the work plane
        let planes_of = |part: &Part| -> Vec<Plane> {
            let label = scene.label(&part.object);
            let square = flipped(&part.back.turn);
            let mirrors = part.shape.shape().map(|shape| shape.mirrors()).unwrap_or_default();
            let mirrors = mirrors.into_iter().filter_map(|[at, out]| {
                Some(Plane {
                    at: part.place.point(at),
                    out: unit(way(&square, out))?,
                    says: format!("Edge of {label} at its mirror").into(),
                })
            });
            let work = work_plane.map(|(at, out)| Plane {
                at,
                out,
                says: format!("Edge of {label} at the work plane").into(),
            });
            mirrors.chain(work).filter(|_| crosses).collect()
        };
        let counts = |id: &Name| {
            let held = !seeks.held.is_empty() && scene.line(id).iter().any(|(n, _)| seeks.held.contains(*n));
            let lets = || scene.objects().get(id).is_none_or(|o| o.is("snaps"));
            let counts = match seeks.among {
                Among::Others => !held && lets(),
                Among::Held => held,
                Among::All | Among::Shapes => held || lets(),
            };
            counts && !self.is_hidden(id)
        };
        let ray = self.camera.ray(self.at);
        let slack = self.camera.wide(REACH * self.point);
        let near = self.near(slack, |part| counts(&part.object));
        let mut all = vec![];
        for part in &near {
            let planes = planes_of(part);
            let search = Search {
                planes: &planes,
                ..search
            };
            let Found {
                near: here,
                known: more,
            } = match part.shape.shape() {
                Some(shape) => self.of_shape(&search, part, shape),
                None => {
                    let facets = part.facets(ray[0], ray[1], slack);
                    let facets: Vec<_> = facets.iter().map(|f| (f.ends, f.kind as usize)).collect();
                    search.of_facets(&facets, &part.object)
                }
            };
            all.extend(here);
            all.extend(more);
        }
        let hits = |part: &Arc<Part>| part.hit(ray[0], ray[1], [0.0; 2]);
        if seeks.to.has(Target::Volume)
            && let Some((first, part)) = near
                .iter()
                .filter_map(|p| Some((hits(p)?, p)))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            // from the other side to where the ray leaves it
            let around = Parts::bounds(std::iter::once(*part)).unwrap_or_default();
            let past = first + 2.0 * (0..3).map(|i| around.1[i] - around.0[i]).sum::<f64>() + 1.0;
            let behind = std::array::from_fn(|i| ray[0][i] + ray[1][i] * past);
            if let Some(last) = part.hit(behind, ray[1].map(|x| -x), [0.0; 2]) {
                let far = 0.5 * (first + past - last);
                let at = std::array::from_fn(|i| ray[0][i] + ray[1][i] * far);
                all.push(Landing {
                    object: Some(part.object.clone()),
                    ..Landing::new(Target::Volume, at)
                });
            }
        }
        if seeks.to.has(Target::Origin) {
            let shapes = self.parts.all.iter().map(|p| (&p.object, p.origin));
            let empties = self.parts.empties.iter().map(|e| (&e.object, e.frame.at));
            let near = shapes
                .chain(empties)
                .filter(|(_, at)| search.off(*at).is_some_and(|off| off <= REACH));
            let stays = |id: &Name| counts(id) && !(seeks.among == Among::Shapes && seeks.held.contains(id));
            all.extend(near.filter(|(id, _)| stays(id)).map(|(id, at)| Landing {
                object: Some(id.clone()),
                ..Landing::new(Target::Origin, at)
            }));
        }
        let shown: Vec<Landing> = all
            .iter()
            .filter(|l| {
                matches!(
                    l.target,
                    Target::Middle | Target::Center | Target::FaceMiddle | Target::Crossing
                )
            })
            .cloned()
            .collect();
        all.extend(known.into_iter().filter(|k| k.object.as_ref().is_none_or(&counts)));
        let sorted = search.sorted(all);
        // what others hide is not there. An origin and what is inside show through
        let landing = sorted
            .into_iter()
            .find(|l| matches!(l.target, Target::Origin | Target::Volume) || !self.hides(&near, l));
        Answer { landing, known: shown }
    }

    fn of_shape(&self, search: &Search, part: &Part, shape: &Arc<Shape>) -> Found {
        self.twins
            .with(shape, |twin| search.of_shape(twin, &part.place, &part.object))
    }

    /// Whether another object, or geometry's own front, lies before a place.
    fn hides(&self, near: &[&Arc<Part>], landing: &Landing) -> bool {
        near.iter().any(|part| {
            let own = landing.object.as_ref() == Some(&part.object);
            // a shape has been asked whether it hides its own points and edges
            !(own && part.shape.shape().is_some()) && self.is_before(part, landing.at)
        })
    }
}

impl Inside {
    /// What is near the pointer, and whether that is the answer for this very place. Until it is, the one from a moment ago stays.
    pub(crate) fn seek(&mut self, spot: Spot, seeks: Seeks) -> (Option<Landing>, bool) {
        let asked = Asked {
            spot,
            to: seeks.to,
            from: seeks.from,
            among: seeks.among,
        };
        // what was shown a while ago can stand elsewhere now. While a tool runs only what it holds does
        let stands = |of: &Asked| Arc::ptr_eq(&of.spot.parts.all, &asked.spot.parts.all);
        let still = seeks.among.stays() && !seeks.held.is_empty();
        if !still && self.snaps.have.as_ref().is_some_and(|(of, _)| !stands(of)) {
            (self.snaps.have, self.snaps.finds) = (None, None);
            self.snaps.known.clear();
        }
        let plane = self.now.scene.plane();
        if std::mem::replace(&mut self.snaps.crossed, plane) != plane {
            (self.snaps.have, self.snaps.finds) = (None, None);
            self.snaps.known.retain(|k| k.target != Target::Crossing);
        }
        let camera = asked.spot.camera;
        if self.snaps.seen.replace(camera) != Some(camera) {
            self.snaps.known.clear();
        }
        if let Some((of, answer)) = self.snaps.finds.take() {
            match answer.try_recv() {
                Ok(answer) => {
                    for one in answer.known.into_iter().filter(|_| of.spot.camera == camera) {
                        let same = |k: &Landing| k.target == one.target && k.at == one.at;
                        self.snaps.known.retain(|k| !same(k));
                        self.snaps.known.push(one);
                    }
                    let more = self.snaps.known.len().saturating_sub(KNOWN);
                    self.snaps.known.drain(..more);
                    self.snaps.have = Some((of, answer.landing));
                }
                Err(TryRecvError::Empty) => self.snaps.finds = Some((of, answer)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let have = self.snaps.have.as_ref();
        let fresh = have.is_some_and(|(of, _)| of.same(&asked)) && (seeks.among.stays() || !self.desk.behind());
        if !fresh && self.snaps.finds.is_none() {
            let (spot, known) = (asked.spot.clone(), self.snaps.known.clone());
            let scene = self.now.scene.clone();
            let answer = self.work_out(move |_| Ok(spot.lands(&scene, &seeks, known)));
            self.snaps.finds = Some((asked, answer));
        }
        let landing = self.snaps.have.as_ref().and_then(|(_, l)| l.clone());
        (landing, fresh)
    }

    /// A press gives something its place.
    pub(crate) fn is_placing(&self) -> bool {
        self.snaps.placing.is_some()
    }

    /// What was found where it lies in the work plane, when places are to land there.
    pub(crate) fn onto_work_plane(&self, landing: Landing) -> Landing {
        match self.now.scene.plane().filter(|_| self.look.handling.snapping.laid) {
            Some((at, degrees)) => landing.laid(at, turned(degrees).map(|row| row[2])),
            None => landing,
        }
    }

    /// For another use: what was found for the last one says nothing. What a person has clicked stays: a tool can run between two clicks.
    pub(crate) fn forget_snaps(&mut self) {
        let old = std::mem::take(&mut self.snaps);
        self.snaps = Snaps {
            caster: old.caster,
            lit: old.lit,
            placing: old.placing,
            laying: old.laying,
            side: old.side,
            ..Snaps::default()
        };
    }

    /// Clicks that give the 3D cursor, the work plane or the pivot a place. True when the mouse is theirs.
    pub(crate) fn places(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        self.snaps.shown = None;
        self.tell_what_blocks(ui);
        let free = !ui.something_open() && self.form.is_none() && self.dropper.is_none() && !self.is_picking();
        let by_key = ui.input.shift && ui.pressed(Button::Right) && touch.pressed;
        let what = match (&self.snaps.placing, self.look.aim) {
            (Some(placing), _) => Some(placing.what),
            _ if !free => None,
            _ if by_key => Some(Placed::Cursor),
            (_, Some(Aim::Pivot)) => Some(Placed::Pivot),
            (_, Some(Aim::Plane)) => Some(Placed::Plane),
            (_, Some(Aim::Origin)) => Some(Placed::Origin),
            (_, Some(Aim::Towards)) => Some(Placed::Towards),
            (_, Some(Aim::Follow)) => Some(Placed::Follow),
            (_, Some(Aim::Side)) => Some(Placed::Side),
            (_, Some(Aim::OtherSide)) => Some(Placed::OtherSide),
            (_, Some(Aim::New(id))) => Some(Placed::New(id)),
            (_, Some(Aim::PlaneFacing)) => Some(Placed::PlaneFacing),
            (_, Some(Aim::Shine)) => Some(Placed::Light(By::Shine)),
            (_, Some(Aim::LightFace)) => Some(Placed::Light(By::Face)),
            (_, Some(Aim::ShadowCaster)) => Some(Placed::Caster),
            (_, Some(Aim::Shadow)) => Some(Placed::Light(By::Shadow)),
            _ if self.look.tool == Some(CURSOR) => Some(Placed::Cursor),
            _ => None,
        };
        let Some(what) = what else { return false };
        // given up in the middle of it, it is where it was
        if self.snaps.placing.is_some() && (ui.key("Escape") || ui.away) {
            if let Some(placing) = self.snaps.placing.take()
                && placing.what != Placed::Pivot
            {
                self.desk.take_back(placing.drag);
            }
            self.look.aim = None;
            ui.again(0.0);
            return true;
        }
        if self.snaps.placing.is_none() && self.look.aim.is_some() && (ui.key("Escape") || ui.pressed(Button::Right)) {
            self.look.aim = None;
            ui.again(0.0);
            return true;
        }
        if self.snaps.placing.is_none() && self.look.aim.is_none() && !by_key {
            if ui.key("Escape") {
                self.look.tool = None;
                ui.again(0.0);
                return true;
            }
            if ui.pressed(Button::Right) {
                return false; // the menu
            }
        }
        let placing = self.snaps.placing.as_ref();
        let spot = match (placing, ui.mouse()) {
            (Some(placing), _) if placing.since.is_some() => placing.spot.clone(),
            (placing, Some(mouse)) if touch.hover || placing.is_some() => self.spot(ui, view, mouse, parts),
            (Some(placing), _) => placing.spot.clone(),
            _ => return false,
        };
        if touch.pressed && self.snaps.placing.is_none() && (by_key || ui.pressed(Button::Left)) {
            let drag = (1 << 62) + ui.drag;
            ui.drag += 1;
            self.snaps.placing = Some(Placing {
                what,
                button: if by_key { Button::Right } else { Button::Left },
                drag,
                spot: spot.clone(),
                since: None,
                clicked: None,
                times: 1.0,
            });
        }
        // a plane that follows the hand can't go by where edges cross it
        let lays = matches!(what, Placed::Plane | Placed::PlaneFacing);
        let exact = |t: &(Target, &str)| match t.0 {
            Target::Square | Target::Volume => false,
            Target::Crossing => !lays,
            _ => true,
        };
        let light = matches!(what, Placed::Light(_) | Placed::Caster);
        let to: Vec<Target> = match light {
            true => vec![Target::Face],
            false => Target::ALL.iter().filter(|t| exact(t)).map(|t| t.0).collect(),
        };
        // an origin that is being put comes under the pointer itself, and can't be what it is put on
        let puts = self.snaps.placing.as_ref().filter(|_| what == Placed::Origin);
        let put: HashSet<Name> = match puts {
            // a light that is being placed is never what it is placed by
            None if light => self.now.picked.iter().cloned().collect(),
            None => HashSet::new(),
            Some(placing) if self.now.picked.is_empty() => placing.clicked.iter().cloned().collect(),
            Some(_) => self.now.picked.iter().cloned().collect(),
        };
        let seeks = Seeks {
            to: Targets::of(&to),
            from: None,
            held: Arc::new(put),
            among: if puts.is_some() { Among::Shapes } else { Among::Others },
        };
        let (mut landing, fresh) = self.seek(spot.clone(), seeks);
        if what == Placed::Cursor {
            landing = landing.map(|landing| self.onto_work_plane(landing));
        }
        self.snaps.shown = landing.clone();
        ui.asks.cursor = Cursor::Hand;
        let Some(mut placing) = self.snaps.placing.take() else {
            return true;
        };
        placing.spot = spot.clone();
        if matches!(what, Placed::Light(_)) {
            // a notch toward the person brings the light nearer
            let notches = f64::from(ui.wheel_over(view)[1]);
            if notches != 0.0 {
                placing.times = (placing.times * 1.1f64.powf(notches)).clamp(0.01, 100.0);
                ui.again(0.0);
            }
        }
        let holds = ui.held(placing.button);
        if !holds {
            let since = *placing.since.get_or_insert(ui.input.time);
            if !fresh && ui.input.time - since < WAITS {
                ui.again(0.02);
                self.snaps.placing = Some(placing);
                return true;
            }
        }
        // what stands there after that would be under the pointer itself
        let waits = matches!(
            what,
            Placed::OtherSide | Placed::New(_) | Placed::Follow | Placed::Caster
        );
        if fresh && !waits || !holds {
            if self.now.picked.is_empty() && placing.clicked.is_none() {
                placing.clicked = landing.as_ref().and_then(|l| l.object.clone());
            }
            self.put(&placing, landing, &spot);
        }
        if holds {
            ui.again(0.0);
            self.snaps.placing = Some(placing);
        } else {
            // a click beside a side asks for it again
            self.look.aim = match (placing.what, &self.snaps.side) {
                (Placed::Caster, _) if self.snaps.caster.is_some() => Some(Aim::Shadow),
                (Placed::Caster, _) => Some(Aim::ShadowCaster),
                (Placed::Side | Placed::OtherSide, Some(_)) => Some(Aim::OtherSide),
                (Placed::Side, None) => Some(Aim::Side),
                _ => None,
            };
        }
        true
    }

    /// Gives it its place.
    fn put(&mut self, placing: &Placing, landing: Option<Landing>, spot: &Spot) {
        let (camera, at) = (spot.camera, spot.at);
        let scene = &self.now.scene;
        let (id, was) = match placing.what {
            Placed::Pivot => {
                let Some(landing) = landing else {
                    return self.desk.note("There is nothing here to turn about");
                };
                self.look.pivot_at = Some(landing.at);
                return;
            }
            Placed::Origin => return self.put_origin(placing, landing),
            Placed::Side => {
                self.snaps.side = landing.filter(|l| l.out.is_some()).and_then(|l| {
                    let parts = &spot.parts;
                    let part = parts.all.get(*parts.places.get(l.object.as_ref()?)? as usize)?;
                    Some((l, part.place))
                });
                // with nothing picked it is the one that moves, and that tools take afterwards
                if let Some((mine, _)) = &self.snaps.side
                    && placing.since.is_some()
                    && self.now.picked.is_empty()
                {
                    let object = Value::List([Value::Text(mine.object.clone().unwrap_or_default())].into());
                    self.desk.run("select", [("objects", object)]);
                }
                if self.snaps.side.is_none() && placing.since.is_some() {
                    self.desk
                        .note("Click a face or an edge: that side is laid on the next one you click");
                }
                return;
            }
            Placed::OtherSide => return self.lay_on(placing, landing),
            Placed::Follow => return self.follow(landing),
            Placed::Light(by) => return self.aim_light(placing.drag, by, placing.times, landing, spot),
            Placed::Caster => {
                self.snaps.caster = landing.map(|l| l.at);
                return;
            }
            Placed::Towards => {
                let Some(landing) = landing else {
                    return self.desk.note("There is nothing here to turn towards");
                };
                return self.desk.ask(Ask {
                    id: "turn_towards".into(),
                    args: [("at".into(), landing.at.map(neat).into())].into_iter().collect(),
                    drag: Some(placing.drag),
                });
            }
            Placed::Plane | Placed::PlaneFacing => ("set_work_plane", scene.plane()),
            Placed::Cursor => ("set_cursor", scene.cursor()),
            Placed::New(id) => (id, scene.cursor()),
        };
        let was = was.unwrap_or_default();
        let (location, rotation) = match landing {
            Some(landing) => {
                let turn = match placing.what {
                    Placed::PlaneFacing => Some(flipped(&camera.axes())),
                    _ => axes_of(&landing),
                };
                (landing.at, turn.map_or(was.1, |turn| degrees_of(&turn)))
            }
            None if matches!(placing.what, Placed::Plane | Placed::PlaneFacing) => {
                return self
                    .desk
                    .note("Click a face, an edge or a point: the work plane lies there then");
            }
            None => (
                on_nothing(scene, &camera, at, was.0),
                scene.plane().unwrap_or_default().1,
            ),
        };
        let args = [("location", location.map(neat)), ("rotation", rotation)];
        self.desk.ask(Ask {
            id: id.into(),
            args: args.into_iter().map(|(n, v)| (n.into(), v.into())).collect(),
            drag: Some(placing.drag),
        });
    }

    /// The origins of what is picked go there, or that of what was clicked when nothing is picked.
    fn put_origin(&mut self, placing: &Placing, landing: Option<Landing>) {
        let Some(landing) = landing else {
            return self
                .desk
                .note("Click a point, an edge, a face or a hole: the origin goes there");
        };
        let mut args = Args::default();
        if self.now.picked.is_empty() {
            let Some(object) = placing.clicked.clone() else { return };
            args.0.set("objects", Value::List([Value::Text(object)].into()));
        }
        args.0.set("at", landing.at.map(neat).into());
        // a corner has no side of its own, so the axes stay
        let turn = axes_of(&landing).filter(|_| landing.target != Target::Point);
        if let Some(turn) = turn {
            args.0.set("rotation", Rotation::of(&turn).into());
        }
        // what the origin can follow, when the person wants that
        if let Some(part) = landing.tip.as_ref().and_then(|tip| tip.part.as_ref()) {
            args.0.set("parts", Value::List([part.write()].into()));
        }
        self.desk.ask(Ask {
            id: "set_origin".into(),
            args,
            drag: Some(placing.drag),
        });
    }

    /// What is picked goes along with what was clicked from now on.
    fn follow(&mut self, landing: Option<Landing>) {
        let part = landing.and_then(|l| Some(l.tip?.part?.write()));
        let Some(part) = part else {
            return self
                .desk
                .note("Click a face, an edge, a point or a hole of a solid: what is picked goes along with it");
        };
        if self.now.picked.is_empty() {
            return self
                .desk
                .note("Pick what is to go along first, then click what it follows");
        }
        self.desk.run("follow_part", [("parts", Value::List([part].into()))]);
    }

    /// Lays the side that was clicked first on this one.
    fn lay_on(&mut self, placing: &Placing, landing: Option<Landing>) {
        let Some((mine, stood)) = self.snaps.side.clone() else {
            return;
        };
        let Some(its) = landing.filter(|l| l.out.is_some()) else {
            return self.desk.note("Click a face or an edge of what it is to be laid on");
        };
        let side = |l: &Landing| -> Value {
            let all = [l.at, l.out.unwrap_or_default(), l.along.unwrap_or_default()].concat();
            Value::List(all.into_iter().map(Value::from).collect())
        };
        let mut args = Args::default();
        let first = mine.object.clone().unwrap_or_default();
        // it may stand elsewhere by now: moved, undone, or at another frame
        let now = places(&self.now.scene, self.time()).world(&first);
        let Some(mine) = now.and_then(|now| carried(mine, &stood, &now)) else {
            self.snaps.side = None;
            return self
                .desk
                .note("What you clicked first is gone, so nothing was laid on this");
        };
        // one of what is picked takes the others along
        if !self.is_picked.contains(&first) {
            args.0.set("objects", Value::List([Value::Text(first.clone())].into()));
        }
        let goes = match self.is_picked.contains(&first) {
            true => self.now.picked.to_vec(),
            false => vec![first],
        };
        if let Some(id) = &its.object {
            if goes.contains(id) {
                return self
                    .desk
                    .note("That is the thing that moves. Click a face of something else");
            }
            if self.is_below(id, &goes) {
                return self
                    .desk
                    .note("That goes along with the thing that moves. Click a face of something else");
            }
        }
        let is_edge = |l: &Landing| [Target::Edge, Target::Middle].contains(&l.target);
        args.0.set("my_side", side(&mine));
        args.0.set("its_side", side(&its));
        args.0.set("edges", (is_edge(&mine) && is_edge(&its)).into());
        self.snaps.side = None;
        self.desk.ask(Ask {
            id: "lay_on".into(),
            args,
            drag: Some(placing.drag),
        });
    }

    /// Works out where the work plane lies by the points, edges and faces that are picked.
    pub(crate) fn lay_by_picks(&mut self, looks: bool, parts: &Parts) {
        let picked = self.now.parts.clone();
        let of = |one: &Anchor| {
            let part = one.object.as_ref().and_then(|id| parts.places.get(id));
            part.map(|at| (one.clone(), parts.all[*at as usize].clone()))
        };
        let all: Vec<_> = picked.iter().filter_map(of).collect();
        let twins = self.grab.twins.clone();
        let laid = self.work_out(move |_| {
            let stands = all.iter().filter_map(|(one, part)| stands(one, part, &twins));
            Ok(by_parts(&stands.collect::<Vec<_>>()).map_err(str::to_owned))
        });
        self.snaps.laying = Some((looks, laid));
    }

    /// Lays the work plane once that is known.
    pub(crate) fn lay_plane(&mut self, ui: &mut Ui, view: usize) {
        let Some((looks, laid)) = self.snaps.laying.take() else {
            return;
        };
        match laid.try_recv() {
            Ok(Ok((at, turn))) => {
                let at = at.map(neat);
                let args = [("location", at.into()), ("rotation", degrees_of(&turn).into())];
                self.desk.run("set_work_plane", args);
                if looks {
                    self.look.views[view].onto_plane(at, &turn);
                }
                ui.again(0.0);
            }
            Ok(Err(why)) => self.desk.tell(&why, true),
            Err(TryRecvError::Empty) => self.snaps.laying = Some((looks, laid)),
            Err(TryRecvError::Disconnected) => {}
        }
    }

    /// What the next click lands on, and the lines of the work plane.
    pub(crate) fn snap_marks(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera, grid: f64) {
        let look = &self.look.views[i];
        if let Some((at, degrees)) = self.now.scene.plane().filter(|_| look.grid && look.overlays) {
            plane_lines(ui, view, camera, at, &turned(degrees), grid);
        }
        if i != self.look.at {
            return;
        }
        if let Some([x, y]) = self.look.pivot_at.and_then(|at| on_screen(camera, view, at)) {
            let ring = Quad::plain(ui.px(rect(x - 6.0, y - 6.0, 12.0, 12.0)), t::APP.thin(0.4)).round(ui.at(6.0));
            ui.quad(ring.border(t::CYAN, ui.at(2.0)));
            ui.fill(rect(x - 1.5, y - 1.5, 3.0, 3.0), t::CYAN, 1.5);
        }
        if let Some(landing) = &self.snaps.shown {
            let turn = match self.look.aim {
                Some(Aim::Plane | Aim::Origin | Aim::Follow | Aim::New(_) | Aim::Side | Aim::OtherSide) => {
                    axes_of(landing)
                }
                Some(Aim::PlaneFacing) => Some(flipped(&camera.axes())),
                _ => None,
            };
            if let Some(turn) = turn {
                let size = 40.0 * 2.0 / f64::from(view.h.max(1.0)) * camera.half_at(landing.at);
                square_at(ui, view, camera, landing.at, &turn, size);
            }
            landing_mark(ui, view, camera, landing);
        }
    }

    /// What the bar below says while a click is to give something a place.
    pub(crate) fn places_says(&self) -> Option<[String; 2]> {
        let what = match self.look.aim {
            Some(Aim::Pivot) => "Pivot",
            Some(Aim::Plane | Aim::PlaneFacing) => "Work plane",
            Some(Aim::Origin) => "Origin",
            Some(Aim::Towards) => "Turn towards",
            Some(Aim::Follow) => "Follow",
            Some(Aim::Shine) => "Light: where its shine is seen",
            Some(Aim::LightFace) => "Light: what it faces",
            Some(Aim::ShadowCaster) => "Light by a shadow: what throws it",
            Some(Aim::Shadow) => "Light by a shadow: where it falls",
            Some(Aim::Side) => "Face to face: the side that moves",
            Some(Aim::OtherSide) => "Face to face: the side it is laid on",
            Some(Aim::New(id)) => orrastra_core::command(id).map_or(id, |c| c.name),
            None if self.look.tool == Some(CURSOR) => "3D cursor",
            None => return None,
        };
        let on = self.snaps.shown.as_ref().map(name_of).unwrap_or_default();
        let keys = match self.look.aim {
            Some(Aim::Follow) => "Click: it goes along with that   Escape: leave it",
            Some(Aim::ShadowCaster) => "Click: that throws the shadow   Escape: leave it",
            Some(Aim::Shine | Aim::LightFace | Aim::Shadow) => {
                "Click or drag   Wheel while held: nearer, farther   Escape: leave it"
            }
            Some(_) => "Click: put it there   Escape: leave it",
            None => "Click or drag: put it there   Escape: done",
        };
        Some([format!("{what}   {on}").trim_end().to_owned(), keys.into()])
    }
}

/// Where a click on nothing lands: on the work plane, and where that is not ahead as deep as `was`.
pub(crate) fn on_nothing(scene: &Scene, camera: &Camera, at: [f64; 2], was: V3) -> V3 {
    let (zero, degrees) = scene.plane().unwrap_or_default();
    let out = turned(degrees).map(|row| row[2]);
    let [from, along] = camera.ray(at);
    let dot = |a: V3, b: V3| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    let far = dot(minus(zero, from), out) / dot(along, out);
    let seen = far > 0.0 && far < 1e3 * camera.distance;
    let there = match seen {
        true => std::array::from_fn(|i| from[i] + along[i] * far),
        false => camera.point(at, camera.place(was)[2].max(Camera::NEAR)),
    };
    // no more digits than the view can show
    let step = camera.least_step(there);
    there.map(|x| orrastra_core::round_to(x, step))
}

/// The axes of a place that lies on something, by columns: Z out of it, X along its edge or side. None in the air.
pub(crate) fn axes_of(landing: &Landing) -> Option<Turn> {
    standing(landing.out?, landing.along)
}

fn degrees_of(turn: &Turn) -> V3 {
    Rotation::of(turn).map(|x| (x * 1e9).round() / 1e9 + 0.0)
}

/// Where a picked point, edge or face is in the world. None when it is gone.
fn stands(one: &Anchor, part: &Part, twins: &Twins) -> Option<Side> {
    let shape = part.shape.shape()?;
    let reached = match twins.with(shape, |twin| twin.stands(&one.handle, one.on, one.rest)) {
        Standing::Here(reached) => *reached,
        Standing::Several(mut all) => all.swap_remove(0),
        Standing::Covered(_) | Standing::Gone(_) => return None,
    };
    let square = flipped(&part.back.turn);
    let sum = reached.out.iter().fold([0.0; 3], |sum, n| plus(sum, *n));
    let along = match reached.out[..] {
        [a, b] => Some(across(a, b)),
        [n] => reached
            .axes
            .into_iter()
            .find(|v| dot(*v, n).abs() < 0.5 * dot(*v, *v).sqrt()),
        _ => None,
    };
    Some(Side {
        kind: one.handle.kind,
        at: part.place.point(reached.at),
        out: unit(way(&square, sum)),
        along: along.and_then(|v| unit(part.place.way(v))),
    })
}

pub(crate) fn name_of(landing: &Landing) -> String {
    if let Some(says) = &landing.says {
        return says.to_string();
    }
    let name = match landing.target {
        Target::Point => "Point",
        Target::Middle => "Middle of the edge",
        Target::Center => "Center",
        Target::FaceMiddle => "Middle of the face",
        Target::Crossing => "Crossing",
        Target::Origin => "Origin",
        Target::Square => "Square to the edge",
        Target::Edge => "On the edge",
        Target::Volume => "Halfway through",
        Target::Face => "On the face",
    };
    name.into()
}

/// Another sign for each kind of place, and what it is in words.
pub(crate) fn landing_mark(ui: &mut Ui, view: Rect, camera: &Camera, landing: &Landing) {
    let Some([x, y]) = on_screen(camera, view, landing.at).filter(|p| view.has(*p)) else {
        return;
    };
    let ring = |ui: &mut Ui, r: f32, color: Color| {
        let one = Quad::plain(ui.px(rect(x - r, y - r, 2.0 * r, 2.0 * r)), Color::NONE).round(ui.at(r));
        ui.quad(one.border(color, ui.at(2.0)));
    };
    // from the target to where that lies in the work plane
    if let Some(ends) = landing.beside.map(|from| [from, landing.at])
        && let Some([a, b]) = line_on_screen(camera, view, ends)
    {
        dots(ui, a, b, t::CYAN);
        ui.fill(rect(a[0] - 2.5, a[1] - 2.5, 5.0, 5.0), t::CYAN, 2.5);
    }
    // dark below, so that it shows on anything
    for (wide, color) in [(4.5, t::APP.thin(0.7)), (2.0, t::CYAN)] {
        let lines = |ui: &mut Ui, points: &[[f32; 2]], closed: bool| {
            let next = points.iter().skip(1).chain(points.first().filter(|_| closed));
            for (a, b) in points.iter().zip(next) {
                ui.line([x + a[0], y + a[1]], [x + b[0], y + b[1]], wide, color);
            }
        };
        match landing.target {
            Target::Point => lines(ui, &[[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0]], true),
            Target::Middle => lines(ui, &[[0.0, -7.0], [7.0, 5.0], [-7.0, 5.0]], true),
            Target::Origin | Target::FaceMiddle => {
                lines(ui, &[[0.0, -7.0], [7.0, 0.0], [0.0, 7.0], [-7.0, 0.0]], true);
            }
            Target::Crossing => {
                lines(ui, &[[-7.0, 0.0], [7.0, 0.0]], false);
                lines(ui, &[[-4.0, -7.0], [-4.0, 7.0]], false);
                lines(ui, &[[4.0, -7.0], [4.0, 7.0]], false);
            }
            Target::Edge => lines(ui, &[[-6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [6.0, -6.0]], true),
            Target::Square => {
                lines(ui, &[[-6.0, -7.0], [-6.0, 6.0], [7.0, 6.0]], false);
                lines(ui, &[[-6.0, 0.0], [0.0, 0.0], [0.0, 6.0]], false);
            }
            Target::Center | Target::Face | Target::Volume => {}
        }
    }
    match landing.target {
        Target::Center => ring(ui, 7.0, t::CYAN),
        Target::Volume => {
            ring(ui, 7.0, t::CYAN);
            ring(ui, 3.5, t::CYAN);
        }
        _ => {}
    }
    ui.fill(rect(x - 2.5, y - 2.5, 5.0, 5.0), t::APP, 2.5);
    ui.fill(rect(x - 1.75, y - 1.75, 3.5, 3.5), t::CYAN, 1.75);
    let mut name = name_of(landing);
    if landing.beside.is_some() {
        name += ", in the work plane";
    }
    let name = name.as_str();
    let w = ui.width(name, Face::Plain, t::SMALL);
    let at = [(x + 12.0).min(view.right() - w - 4.0), (y - 24.0).max(view.y + 2.0)];
    ui.write(at[0] + 1.0, at[1] + 1.0, name, Face::Plain, t::SMALL, t::APP.thin(0.9));
    ui.write(at[0], at[1], name, Face::Plain, t::SMALL, t::CYAN);
}

/// What of a long line is not beside the person or behind: from there on it is thousands of times as wide as the view.
fn ahead(camera: &Camera, [a, b]: [V3; 2]) -> Option<[V3; 2]> {
    let least = 0.05 * camera.distance;
    let [near, far] = [a, b].map(|p| camera.place(p)[2]);
    if camera.flat || near.min(far) >= least {
        return Some([a, b]);
    }
    if near.max(far) < least {
        return None;
    }
    let part = (least - near) / (far - near);
    let cut = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part);
    Some(if near < far { [cut, b] } else { [a, cut] })
}

/// The grid on the work plane, and its X and Y.
fn plane_lines(ui: &mut Ui, view: Rect, camera: &Camera, at: V3, turn: &Turn, step: f64) {
    const LINES: i32 = 20;
    // around what is looked at, on whole steps from its zero point
    let own = way(&flipped(turn), minus(camera.target, at));
    let far = f64::from(LINES) * step;
    let near = |x: f64| ((x / step).round() * step).clamp(-1e6 * step, 1e6 * step);
    let middle = [near(own[0]), near(own[1])];
    let place = |p: [f64; 2]| -> V3 {
        let to = way(turn, [p[0], p[1], 0.0]);
        std::array::from_fn(|i| at[i] + to[i])
    };
    for i in -LINES..=LINES {
        let off = f64::from(i) * step;
        let faint = 0.32 * (1.0 - (i.abs() as f32 / LINES as f32).powi(2)) + 0.04;
        for k in 0..2 {
            let mut ends = [middle; 2];
            (ends[0][k], ends[1][k]) = (middle[k] - far, middle[k] + far);
            ends.iter_mut().for_each(|e| e[1 - k] += off);
            let is_zero = ends[0][1 - k].abs() < 0.5 * step;
            let color = match (is_zero, k) {
                (true, 0) => X.thin(0.8),
                (true, _) => Y.thin(0.8),
                _ => t::CYAN.thin(faint),
            };
            let Some(ends) = ahead(camera, ends.map(place)) else {
                continue;
            };
            if let Some([a, b]) = line_on_screen(camera, view, ends) {
                ui.line(a, b, 1.0, color);
            }
        }
    }
}

/// A square where the work plane would lie, and the way out of it.
pub(crate) fn square_at(ui: &mut Ui, view: Rect, camera: &Camera, at: V3, turn: &Turn, size: f64) {
    let place = |p: V3| -> V3 {
        let to = way(turn, p.map(|x| x * size));
        std::array::from_fn(|i| at[i] + to[i])
    };
    let corners = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
    let sides = (0..4).map(|i| ([corners[i], corners[(i + 1) % 4]], t::CYAN));
    let axes = [([1.0, 0.0, 0.0], X), ([0.0, 1.0, 0.0], Y), ([0.0, 0.0, 1.0], Z)];
    for (ends, color) in sides.chain(axes.map(|(end, color)| ([[0.0; 3], end], color))) {
        if let Some([a, b]) = line_on_screen(camera, view, ends.map(place)) {
            ui.line(a, b, 2.0, color);
        }
    }
}
