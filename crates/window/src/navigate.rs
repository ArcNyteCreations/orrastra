// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the 3D views look from: the mouse and the wheel, the ball with the axes, walking, framing, and all that takes a
//! view somewhere else.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use orrastra_core::{
    Alone, Args, Ask, Camera, Only, Seen, Shading, Task, Through, Urgency, View, Ways, command, shown_mask,
};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, Name, V3, Value, turned};
use orrastra_tools::Input;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Face, Id, Item, Quad, Rect, Touch, Ui, rect, theme as t};
use orrastra_view::{Empty, Part, Parts};

use crate::Inside;
use crate::cameras::camera_of;
use crate::overlays::{X, Y, Z, lines_of, shows_empty};
use crate::view::pointer;

/// How long the window waits to hear what is under the mouse. In nearly every scene it takes a fraction of that; when it
/// takes longer, the view goes by where it turned last, and by the answer once it is there.
const PATIENCE: Duration = Duration::from_millis(4);
/// How long a view glides, in seconds.
const GLIDES: f64 = 0.2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoxFor {
    /// The view fills with it.
    Zoom,
    /// Renders make only that part of the camera's picture.
    Region,
}

/// What a hand is doing to the views.
#[derive(Default)]
pub(crate) struct Hand {
    grip: Option<Grip>,
    pub walk: Option<Walk>,
    /// What the next box is for, when it doesn't pick.
    pub boxes: Option<BoxFor>,
    /// What the wheel zooms to, while the mouse stays there: a point of the scene.
    wheel: Option<([f32; 2], V3)>,
    /// When a 3D mouse moved the view last.
    puck: Option<f64>,
    /// The point the view turned about last.
    pivot: Option<V3>,
    /// The number of the undo step that moves an object with the view, and when it went on last.
    step: (u64, f64),
    /// Which scene the views were set up for.
    opened: Option<u64>,
    /// The view that looks through this camera as soon as it stands where the view is.
    lands: Option<(usize, Name)>,
    nobody: Arc<HashSet<Name>>,
    nothing: Parts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Turn,
    Slide,
    Zoom,
    /// Goes ahead, the point it turns about too.
    Ahead,
}

/// A button that holds a view.
struct Grip {
    way: Way,
    button: Button,
    began: bool,
    /// What it holds: this point stays under the mouse, or is turned about.
    held: V3,
    late: Option<Receiver<Reach>>,
    /// The view stood on its head when it began, so to the side is the other way round.
    upside_down: bool,
    /// A click with it puts what is under the mouse in the middle.
    centers: bool,
}

pub(crate) struct Walk {
    before: View,
    /// Meters a second.
    speed: f64,
    at: f64,
    /// A jump to what this ray meets, for as long as nobody knows what that is.
    jump: Option<([V3; 2], Receiver<Reach>)>,
}

/// What a ray into the scene found.
#[derive(Clone, Copy, Debug, Default)]
struct Reach {
    /// How far the first surface is, in meters.
    far: Option<f64>,
    /// Asked right in front of a surface or inside a shape: how far it is through it.
    through: Option<f64>,
    /// About how big everything is, asked when nothing is hit.
    size: f64,
}

impl Reach {
    fn of(parts: &Parts, [from, way]: [V3; 2], slack: [f64; 2], counts: impl Fn(&Part) -> bool + Copy) -> Reach {
        const CLOSE: f64 = 0.01;
        let hit = |from, way, slack| parts.hit_of(from, way, slack, counts).map(|h| h.0);
        let far = hit(from, way, slack);
        let through = far.filter(|f| *f < CLOSE).and_then(|far| {
            // from ever farther ahead, back to where the shape ends
            (0..40).find_map(|i| {
                let ahead = far + 1e-4 * 2f64.powi(i);
                let back = hit(along(from, way, ahead), way.map(|w| -w), [0.0; 2])?;
                (back > 1e-6 && ahead - back > far).then_some(ahead - back)
            })
        });
        let bounds = if far.is_none() {
            Parts::bounds(parts.all.iter())
        } else {
            None
        };
        let size = bounds.map_or(0.0, |(low, high)| {
            (0..3).map(|i| (high[i] - low[i]).powi(2)).sum::<f64>().sqrt()
        });
        Reach { far, through, size }
    }
}

fn along(from: V3, way: V3, far: f64) -> V3 {
    std::array::from_fn(|i| from[i] + way[i] * far)
}

/// The mouse as [`Camera::place`] counts.
fn spot(ui: &Ui, view: Rect, at: [f32; 2]) -> [f64; 2] {
    pointer(ui, view, at).at
}

impl Inside {
    /// Whether this view shows the object, whatever kind it is.
    pub(crate) fn shows(&self, view: usize) -> impl Fn(&Name) -> bool + Copy + use<'_> {
        let alone = self.look.views[view].alone.as_ref();
        move |object| alone.is_none_or(|a| !a.others.contains(object))
    }

    /// What this view draws, and what it leaves out.
    pub(crate) fn drawn_in(&self, view: usize, parts: &Parts) -> (Parts, Arc<HashSet<Name>>) {
        let look = &self.look.views[view];
        let parts = if look.shows.shapes { parts } else { &self.hand.nothing };
        (parts.clone(), self.leaves_out(view).clone())
    }

    pub(crate) fn leaves_out(&self, view: usize) -> &Arc<HashSet<Name>> {
        let alone = self.look.views[view].alone.as_ref();
        alone.map_or(&self.hand.nobody, |a| &a.others)
    }

    /// Whether the mouse has hold of a view, so nothing else takes it.
    pub(crate) fn holds_view(&self) -> bool {
        self.hand.grip.is_some() || self.hand.walk.is_some()
    }

    /// The view the hand is busy in is not seen any more.
    pub(crate) fn let_go_of_view(&mut self) {
        (self.hand.grip, self.hand.walk, self.hand.boxes) = (None, None, None);
        self.picking.start = None;
    }

    fn ask_reach(&self, view: usize, parts: &Parts, ray: [V3; 2]) -> Receiver<Reach> {
        let (to, from) = channel();
        let (parts, hidden) = self.drawn_in(view, parts);
        // beside a line or a point counts too, as for a click
        let slack = self.look.views[view].camera.wide(0.012);
        let desk = self.desk.clone();
        self.desk.jobs().start(
            "reach",
            "Finding what is under the mouse",
            Urgency::Window,
            move |_| Ok(Reach::of(&parts, ray, slack, |p| !hidden.contains(&p.object))),
            move |reach| {
                let _ = reach.map(|r| to.send(r)); // the hand may have let go
                desk.wake();
            },
        );
        from
    }

    /// What is under a place of the view: at once, or later.
    fn reach_at(&self, view: usize, parts: &Parts, at: [f64; 2]) -> Result<Reach, Receiver<Reach>> {
        let asked = self.ask_reach(view, parts, self.look.views[view].camera.ray(at));
        asked.recv_timeout(PATIENCE).map_err(|_| asked)
    }

    /// The point the hand has hold of at a place in the view. Over nothing: as far off as the last one.
    fn held(&self, view: usize, at: [f64; 2], reach: Option<Reach>) -> V3 {
        let camera = &self.look.views[view].camera;
        let [from, way] = camera.ray(at);
        match reach {
            Some(Reach { far: Some(far), .. }) => along(from, way, far),
            _ => camera.point(at, camera.distance),
        }
    }

    /// The point to turn about.
    fn pivot(&self, view: usize, at: [f64; 2], reach: Option<Reach>, parts: &Parts) -> V3 {
        let camera = &self.look.views[view].camera;
        if let Some((_, Some(at))) = &self.look.views[view].follows {
            return *at;
        }
        if self.look.navigation.about_picked
            && let Some((low, high)) = self.bounds(parts, Some(Seen::Picked), view)
        {
            return std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
        }
        // ground far behind what one looks at doesn't count
        if let Some(far) = reach.and_then(|r| r.far) {
            let [from, way] = camera.ray(at);
            let point = along(from, way, far);
            if camera.flat || camera.place(point)[2] < 20.0 * camera.distance {
                return point;
            }
        }
        let seen = |p: &V3| {
            let [x, y, far] = camera.place(*p);
            x.abs() < 3.0 && y.abs() < 1.0 && (camera.flat || far > Camera::NEAR)
        };
        self.hand.pivot.filter(seen).unwrap_or(camera.target)
    }

    /// What all views do by themselves, before anything is drawn: they go with objects.
    pub(crate) fn views_go(&mut self) {
        if self.hand.opened != Some(self.now.opened) {
            if self.hand.opened.replace(self.now.opened).is_some() || self.now.file.is_some() {
                self.look.first();
            }
            (self.hand.pivot, self.hand.wheel, self.hand.walk, self.hand.grip) = (None, None, None, None);
            let look = self.desk.kept(&self.now, "look");
            let says = look.is_some_and(|look| self.chosen.is("scene_views") && self.look.read(&look));
            if says {
                self.views_find_panels();
            }
            self.frame_opened(!says && self.now.source().is_some());
        }
        // while the hand moves an object through its view, the object is a moment behind
        let rests = self.hand.grip.is_none() && !self.desk.behind();
        let (scene, time) = (self.now.scene.clone(), self.time());
        let through: Vec<_> = self.look.views.iter().map(|view| view.through.clone()).collect();
        for (i, through) in through.into_iter().enumerate() {
            let used = through
                .as_ref()
                .filter(|t| t.cuts)
                .and_then(|_| self.camera_in_use(time));
            let cuts_to = through.as_ref().and_then(|t| used.filter(|used| *used != t.object));
            if let Some((object, through)) = cuts_to.zip(self.look.views[i].through.as_mut()) {
                through.object = object;
            }
        }
        self.want_cameras();
        self.lands(time);
        let shots: Vec<Option<Matrix>> = (self.look.views.iter())
            .map(|view| Some(self.shot_of(&view.through.as_ref()?.object, time)?.frame()))
            .collect();
        for (view, shot) in self.look.views.iter_mut().zip(shots) {
            if let Some(through) = view.through.clone()
                && rests
            {
                let shown = scene.objects().get(&through.object);
                match shot.or_else(|| shown.and_then(|_| places(&scene, time).frame(&through.object))) {
                    Some(frame) => {
                        let side = |i: usize| -> V3 { std::array::from_fn(|r| frame.turn[r][i]) };
                        let long = |v: V3| v.map(|x| x / v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12));
                        let eye = view.camera.eye();
                        view.camera.look([side(0), side(1), side(2)].map(long));
                        view.camera.perspective(true);
                        let now = view.camera.eye();
                        if (0..3).any(|i| (frame.at[i] - eye[i]).abs() > 1e-9) || now != eye {
                            view.camera.go(std::array::from_fn(|i| frame.at[i] - now[i]));
                        }
                    }
                    None => {
                        (view.through, view.camera) = (None, through.before);
                        self.desk.note("The object this view looked through is gone");
                    }
                }
            }
            if let Some((object, was)) = view.follows.clone() {
                let was = was.filter(|_| view.through.is_none()); // it stands in the one it looks through
                let at = scene
                    .objects()
                    .get(&object)
                    .and_then(|_| places(&scene, time).frame(&object))
                    .map(|f| f.at);
                if let (Some(at), Some(was)) = (at, was)
                    && at != was
                {
                    view.camera.go(std::array::from_fn(|i| at[i] - was[i]));
                }
                view.follows = at.map(|at| (object, Some(at)));
                if at.is_none() {
                    self.desk.note("The object this view went along with is gone");
                }
            }
        }
    }

    /// Does what the view the person is in was asked to do.
    pub(crate) fn view_does(&mut self, ui: &mut Ui, area: Rect, parts: &Parts) {
        let at = self.look.at;
        if let Some(task) = self.look.task.take() {
            self.do_task(ui, task, at, area, parts);
        }
        self.lay_plane(ui, at);
        let opened = self.frames_opened();
        if opened {
            self.look.frame = Some(Seen::All);
        }
        if self.look.frame.is_some() && !self.frames_nodes(ui) {
            let which = self.look.frame.take();
            if self.look.view().through.is_some() {
                self.look.view_mut().through = None;
            }
            self.frame_view(ui, at, area, which, parts);
            if opened {
                self.look.views[at].glide = None; // nobody asked to go anywhere
            }
        }
        for i in 1..10 {
            let typing = ui.focus.is_some() || ui.something_open() || self.form.is_some();
            if !typing && ui.key(&format!("Alt+{i}")) {
                self.go_saved(i - 1);
            }
        }
    }

    /// The box around everything shown, or what is picked of it.
    fn bounds(&self, parts: &Parts, which: Option<Seen>, view: usize) -> Option<(V3, V3)> {
        let (look, shows) = (&self.look.views[view], self.shows(view));
        let picked = which == Some(Seen::Picked);
        let counts = |object: &Name| shows(object) && (!picked || self.is_picked.contains(object));
        let finite = |b: &(V3, V3)| b.0.iter().chain(&b.1).all(|x| x.is_finite());
        let all = parts.all.iter().filter(|p| look.shows.shapes && counts(&p.object));
        let all = all.filter(|p| Parts::bounds(std::iter::once(*p)).is_some_and(|b| finite(&b)));
        let empties = parts
            .empties
            .iter()
            .filter(|e| shows_empty(look.shows, e) && counts(&e.object));
        with_empties(Parts::bounds(all), empties)
    }

    /// What is so far from all the rest that nothing would be seen with it in the view, when there is little of it.
    fn strays(&self, parts: &Parts, view: usize) -> HashSet<Name> {
        /// So many times as far off as nearly all of the others are.
        const FAR: f64 = 20.0;
        let (look, shows) = (&self.look.views[view], self.shows(view));
        let all = parts.all.iter().filter(|p| look.shows.shapes && shows(&p.object));
        let all: Vec<_> = all
            .filter_map(|p| Some((&p.object, Parts::bounds(std::iter::once(p))?)))
            .filter(|(_, (low, high))| low.iter().chain(high).all(|x| x.is_finite()))
            .collect();
        if all.len() < 3 {
            return HashSet::new();
        }
        let ends = |b: &(V3, V3), i: usize| (b.0[i] + b.1[i]) / 2.0;
        let middle: V3 = std::array::from_fn(|i| {
            let mut at: Vec<f64> = all.iter().map(|(_, b)| ends(b, i)).collect();
            *at.select_nth_unstable_by(all.len() / 2, f64::total_cmp).1
        });
        let off = |b: &(V3, V3)| {
            let far = |i: usize| (b.0[i] - middle[i]).abs().max((b.1[i] - middle[i]).abs());
            far(0).hypot(far(1)).hypot(far(2))
        };
        let mut far: Vec<f64> = all.iter().map(|(_, b)| off(b)).collect();
        let most = (all.len() * 9 / 10).min(all.len() - 2);
        let usual = *far.select_nth_unstable_by(most, f64::total_cmp).1;
        let strays = all.iter().filter(|(_, b)| off(b) > usual * FAR);
        strays.map(|(object, _)| (*object).clone()).collect()
    }

    /// The box around the object of this name as it is seen here, or around all that is seen but strays.
    pub(crate) fn filmed(&self, name: Option<&Name>) -> Option<(V3, V3)> {
        let (view, parts) = (self.look.at, self.parts.get());
        let named = name.filter(|name| !name.trim().is_empty());
        let (shows, strays) = (self.shows(view), self.strays(&parts, view));
        let counts = |object: &Name| match named {
            Some(name) => object == name || self.now.scene.label(object) == name,
            None => shows(object) && !strays.contains(object),
        };
        let found = Parts::bounds(parts.all.iter().filter(|p| counts(&p.object)))?;
        found.0.iter().chain(&found.1).all(|x| x.is_finite()).then_some(found)
    }

    fn frame_view(&mut self, ui: &Ui, i: usize, view: Rect, which: Option<Seen>, parts: &Parts) {
        let mut found = (which == Some(Seen::Picked))
            .then(|| self.bounds(parts, which, i))
            .flatten();
        // what is picked may be no longer there, or have no shape yet
        if found.is_none() {
            let strays = self.strays(parts, i);
            if let Some(one) = strays.iter().next() {
                let name = self.now.scene.label(one);
                let text = match strays.len() {
                    1 => format!("{name} is so far away that it is left out. Pick it and frame it to see it"),
                    n => format!("{name} and {} more are so far away that they are left out", n - 1),
                };
                self.desk.note(&text);
                let mut near = parts.clone();
                near.all = near
                    .all
                    .iter()
                    .filter(|p| !strays.contains(&p.object))
                    .cloned()
                    .collect();
                found = self.bounds(&near, Some(Seen::All), i);
            } else {
                found = self.bounds(parts, Some(Seen::All), i);
            }
        }
        self.frame_box(ui, i, view, found);
    }

    /// Has a view go to where it shows this box. None: to where it began.
    pub(crate) fn frame_box(&mut self, ui: &Ui, i: usize, view: Rect, found: Option<(V3, V3)>) {
        let to = match found {
            Some(found) => self.framing(ui, i, view, found),
            None => Camera {
                target: Camera::FIRST.target,
                distance: Camera::FIRST.distance,
                ..self.look.views[i].camera
            },
        };
        self.look.views[i].jump(to);
        self.look.together();
    }

    /// From where a box is seen whole, looking the same way as now.
    pub(crate) fn framing(&self, ui: &Ui, i: usize, view: Rect, (low, high): (V3, V3)) -> Camera {
        // The part of the view that nothing lies over.
        let mut free = view;
        if view.w > 420.0 && view.h > 260.0 {
            free.top(46.0);
            free.cut_right(110.0);
            free.left(18.0);
            free.cut_bottom(18.0);
        }
        let half = f64::from(view.h / 2.0).max(1.0);
        let size = [free.w, free.h].map(|x| f64::from(x) / 2.0 / half);
        let room = [spot(ui, view, free.middle()), size];
        let mut to = self.look.views[i].camera;
        to.frame(low, high, room);
        to
    }

    fn do_task(&mut self, ui: &mut Ui, task: Task, i: usize, view: Rect, parts: &Parts) {
        let active = self.now.active.clone();
        match task {
            Task::Center => {
                let Some(mouse) = ui.mouse().filter(|m| view.has(*m)) else {
                    return;
                };
                self.center(i, spot(ui, view, mouse), parts);
            }
            Task::ZoomBox => self.hand.boxes = Some(BoxFor::Zoom),
            Task::RenderRegion if self.look.views[i].through.is_none() => self.desk.tell(
                "A region is a part of the camera's picture. Pick the camera and look through it first: View > Look Through Object",
                true,
            ),
            Task::RenderRegion => self.hand.boxes = Some(BoxFor::Region),
            Task::Walk if self.look.views[i].locked => self.desk.tell("Turning is locked in this view", true),
            Task::Walk => {
                let mut before = self.look.views[i].clone();
                before.glide = None;
                let look = &mut self.look.views[i];
                (look.through, look.follows, look.glide) = (None, None, None);
                if look.camera.flat {
                    look.camera.perspective(true);
                }
                look.camera.roll = 0.0;
                ui.focus = None;
                self.hand.walk = Some(Walk {
                    before,
                    speed: 2.0,
                    at: ui.input.time,
                    jump: None,
                });
            }
            Task::Alone => {
                if let Some(alone) = self.look.views[i].alone.take() {
                    self.look.views[i].go(alone.before);
                    return;
                }
                if self.now.picked.is_empty() {
                    self.desk.tell("Nothing is picked", true);
                    return;
                }
                let all = self.now.scene.objects().iter().map(|(id, _)| id);
                let others = all.filter(|id| !self.is_picked.contains(*id)).cloned().collect();
                let look = &mut self.look.views[i];
                look.alone = Some(Alone {
                    others: Arc::new(others),
                    before: look.camera,
                });
                self.frame_view(ui, i, view, Some(Seen::Picked), parts);
            }
            Task::Without => {
                let look = &mut self.look.views[i];
                let mut others = look
                    .alone
                    .as_ref()
                    .map_or(HashSet::new(), |a| HashSet::clone(&a.others));
                others.extend(self.now.picked.iter().cloned());
                if self.now.scene.objects().iter().all(|(id, _)| others.contains(id)) {
                    if let Some(alone) = look.alone.take() {
                        look.go(alone.before); // the last one: all are back
                    }
                    return;
                }
                let before = look.alone.as_ref().map_or(look.camera, |a| a.before);
                look.alone = Some(Alone {
                    others: Arc::new(others),
                    before,
                });
            }
            Task::Through => self.look_through(i, active),
            Task::CameraToView => self.camera_to_view(i),
            Task::OntoPlane => {
                let (at, degrees) = self.now.scene.plane().unwrap_or_default();
                self.look.views[i].onto_plane(at, &turned(degrees));
            }
            Task::PlaneToPicks { looks } => self.lay_by_picks(looks, parts),
            Task::Follow => {
                let time = self.time();
                let look = &mut self.look.views[i];
                if look.follows.take().is_some() {
                    return;
                }
                let Some(frame) = active.as_ref().and_then(|a| places(&self.now.scene, time).frame(a)) else {
                    self.desk.tell("Pick an object to go along with", true);
                    return;
                };
                look.follows = active.map(|a| (a, Some(frame.at)));
                let mut to = look.camera;
                to.target = frame.at;
                look.jump(to);
            }
        }
        ui.again(0.0);
    }

    fn center(&mut self, view: usize, at: [f64; 2], parts: &Parts) {
        let reach = self
            .reach_at(view, parts, at)
            .or_else(|late| late.recv_timeout(20 * PATIENCE));
        let look = &mut self.look.views[view];
        let Ok(Reach { far: Some(far), .. }) = reach else {
            self.desk.tell("There is nothing under the mouse", true);
            return;
        };
        let [from, way] = look.camera.ray(at);
        let point = along(from, way, far);
        look.through = None;
        let mut to = look.camera;
        to.aim(to.place(point)[2]);
        to.target = point;
        look.jump(to);
        self.hand.pivot = Some(point);
        self.look.together();
    }

    /// Fills the view with a box that was drawn in it.
    pub(crate) fn zoom_to(&mut self, ui: &Ui, view: Rect, area: Rect, parts: &Parts) {
        let (i, at) = (self.look.at, spot(ui, view, area.middle()));
        let reach = self.reach_at(i, parts, at).ok();
        let point = self.held(i, at, reach);
        let look = self.look.view_mut();
        look.through = None;
        let mut to = look.camera;
        to.aim(to.place(point)[2]);
        to.target = point;
        to.come(f64::from((area.h / view.h.max(1.0)).max(area.w / view.w.max(1.0))));
        look.jump(to);
        self.look.together();
    }

    /// Keeps where this view looks from, with the scene.
    pub(crate) fn save_view(&mut self) {
        let view = Value::Map(self.look.view().camera.write());
        self.desk.run("save_view", [("view", view)]);
    }

    /// Puts the active object where this view looks from.
    pub(crate) fn align_to_view(&mut self) {
        if let Some(active) = self.now.active.clone() {
            self.desk.ask(self.place_seen(&active, &self.look.view().camera, None));
        } else {
            self.desk.tell("Nothing is picked", true);
        }
    }

    fn saved_views(&self) -> Vec<(Name, Camera)> {
        let all = self.now.scene.top("views").and_then(Value::list).unwrap_or_default();
        let one = |v: &Value| match v {
            Value::Map(all) => Some((all.text("name")?.clone(), Camera::read(all)?)),
            _ => None,
        };
        all.iter().filter_map(one).collect()
    }

    fn go_saved(&mut self, i: usize) {
        let Some((_, camera)) = self.saved_views().get(i).cloned() else {
            self.desk.tell(&format!("There is no saved view {}", i + 1), true);
            return;
        };
        let look = self.look.view_mut();
        (look.through, look.follows) = (None, None);
        look.jump(camera);
    }

    /// The list of saved views, when it is open.
    fn saved_list(&mut self, ui: &mut Ui, id: Id) {
        if !ui.is_open(id) {
            return;
        }
        let saved = self.saved_views();
        let keys: Vec<String> = (1..=saved.len())
            .map(|i| if i < 10 { format!("Alt+{i}") } else { String::new() })
            .collect();
        let first = Item {
            text: "Save View",
            help: "Keep where this view looks from",
            ..Item::default()
        };
        let rest = saved.iter().zip(&keys).enumerate().map(|(i, ((name, _), keys))| Item {
            text: name,
            keys,
            help: "Look from there",
            line: i == 0,
            ..Item::default()
        });
        let items: Vec<Item> = std::iter::once(first).chain(rest).collect();
        match ui.menu(id, &items) {
            Some(0) => self.save_view(),
            Some(i) => self.go_saved(i - 1),
            None => {}
        }
    }

    /// The camera a view is drawn with: the same, but for the moment it glides to another place.
    pub(crate) fn drawn_from(&mut self, ui: &mut Ui, view: usize) -> Camera {
        let glides = self.look.navigation.glides && !self.look.still;
        let look = &mut self.look.views[view];
        let Some((from, since)) = &mut look.glide else {
            return look.camera;
        };
        let part = (ui.input.time - *since.get_or_insert(ui.input.time)) / GLIDES;
        if !glides || part >= 1.0 || look.through.is_some() {
            look.glide = None;
            return look.camera;
        }
        ui.again(0.0);
        let part = part.max(0.0);
        from.toward(&look.camera, part * part * (3.0 - 2.0 * part))
    }

    /// The ball with the axes: drag it to turn the view, click an end to look from there, again to look from the other side.
    fn ball(&mut self, ui: &mut Ui, view: usize, r: Rect) {
        let id = Id::of(("ball", view));
        let touch = ui.touch(id, r);
        let ([right, up, back], middle) = (self.look.views[view].camera.axes(), r.middle());
        if touch.hover || touch.down {
            ui.fill(r, t::TEXT.thin(0.12), 44.0);
        }
        let mut ends: Vec<_> = (0..6)
            .map(|i| {
                let (axis, sign) = (i % 3, if i < 3 { 1.0 } else { -1.0 });
                let at = [
                    middle[0] + (right[axis] * sign) as f32 * 33.0,
                    middle[1] - (up[axis] * sign) as f32 * 33.0,
                ];
                (back[axis] * sign, i, at)
            })
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mouse = ui.mouse().unwrap_or([-1e3; 2]);
        let over = ends
            .iter()
            .rposition(|e| (e.2[0] - mouse[0]).hypot(e.2[1] - mouse[1]) < 10.0);
        for (k, (_, end, at)) in ends.iter().enumerate() {
            let (axis, plus) = (end % 3, *end < 3);
            let color = [X, Y, Z][axis];
            let dot = rect(at[0] - 9.0, at[1] - 9.0, 18.0, 18.0);
            let lit = touch.hover && over == Some(k);
            if plus {
                ui.line(middle, *at, 2.0, color);
                ui.fill(dot, color, 9.0);
                ui.centered(
                    dot,
                    ["X", "Y", "Z"][axis],
                    Face::Strong,
                    11.0,
                    if lit { t::VALUE } else { t::APP },
                );
            } else {
                let q = Quad::plain(ui.px(dot.inside(1.0)), color.thin(0.35)).round(ui.at(8.0));
                ui.quad(q.border(if lit { t::VALUE } else { color }, ui.at(1.0)));
            }
        }
        let went = ui
            .mouse()
            .is_some_and(|m| (m[0] - ui.start[0]).hypot(m[1] - ui.start[1]) > self.look.navigation.drags);
        if touch.clicked
            && !went
            && let Some(k) = over
        {
            self.look.at = view;
            self.look.look_from(ends[k].1, true);
            self.look.together();
        } else if touch.down && went {
            let by = ui.moved().map(|m| f64::from(m) / 60.0);
            let about = self.look.views[view].camera.target;
            self.turn(view, about, by);
            ui.asks.endless = true;
        }
    }

    /// The ball and what is under it: buttons that are dragged to slide and to zoom, and the others.
    pub(crate) fn view_buttons(&mut self, ui: &mut Ui, view: usize, area: Rect, top: f32) {
        if area.w < 240.0 || area.h < top + 100.0 || !self.look.navigation.ball_shown {
            return;
        }
        self.ball(ui, view, rect(area.right() - 104.0, area.y + top, 88.0, 88.0));
        let mut column = rect(area.right() - 78.0, area.y + top + 96.0, 36.0, area.h - top - 104.0);
        let mut next = |ui: &mut Ui| {
            let r = (column.h >= 40.0).then(|| column.top(40.0).center(34.0, 34.0))?;
            ui.fill(r, t::APP.thin(0.7), 17.0);
            Some(r)
        };
        for (name, icon, zooms) in [
            ("Slide the view\nDrag this", "view_pan", false),
            ("Zoom\nDrag this", "viewzoom", true),
        ] {
            let Some(r) = next(ui) else { return };
            let id = Id::of((name, view));
            let touch = ui.press(id, r);
            ui.icon(r, icon, 18.0, if touch.hover { t::VALUE } else { t::TEXT });
            ui.tip(id, r, touch.hover, name);
            ui.say(id, Role::Button, name, r, |_| {});
            if touch.down && ui.moved() != [0.0; 2] {
                let by = ui.moved().map(|m| f64::from(m / area.h));
                let about = self.look.views[view].camera.target;
                if zooms {
                    let steps = self.zoom_steps(by);
                    self.zoom(view, about, steps);
                } else {
                    self.slide(view, about, by);
                }
                ui.asks.endless = true;
            }
        }
        let flat = self.look.views[view].camera.flat;
        for (command, icon) in [
            ("frame_picked", "view_zoom"),
            ("frame_all", "zoom_all"),
            ("view_flat", if flat { "view_ortho" } else { "view_perspective" }),
        ] {
            let Some(r) = next(ui) else { return };
            self.tool_button(ui, r, command, icon);
        }
        let Some(r) = next(ui) else { return };
        let on = self.look.views[view].through.is_some();
        let help = if on {
            "Leave the Camera\nBack to where you looked from before"
        } else {
            "Look Through the Camera\nThe one that is picked, or else the one in use"
        };
        if ui.tool(Id::of(("camera view", view)), r, "view_camera", help, on, None) {
            let picked = self.now.active.clone();
            let picked = picked.filter(|a| camera_of(&self.now.scene, a).is_some());
            self.look_through(view, picked);
            ui.again(0.0);
        }
        let Some(r) = next(ui) else { return };
        let list = Id::of(("saved views", view));
        let help = "Saved Views\nPlaces to look from that are kept with the scene";
        if ui.tool(list.and("button"), r, "pinned", help, ui.is_open(list), None) {
            ui.open(list, r);
        }
        self.saved_list(ui, list);
    }

    /// Goes to what an object sees, or without one the camera in use, and back.
    fn look_through(&mut self, view: usize, object: Option<Name>) {
        let used = self.camera_in_use(self.time());
        let look = &mut self.look.views[view];
        if let Some(through) = look.through.take() {
            look.go(through.before);
        } else if let Some(object) = object.or(used.clone()) {
            look.through = Some(Through {
                cuts: used.as_ref() == Some(&object),
                object,
                before: look.camera,
                moves: false,
            });
            look.glide = None;
        } else {
            self.desk.tell("Pick an object to look through, or add a camera", true);
        }
    }

    /// Puts the picked camera, or else the one in use, where a view looks from, and has the view look through it.
    fn camera_to_view(&mut self, view: usize) {
        let picked = self.now.active.clone();
        let picked = picked.filter(|a| camera_of(&self.now.scene, a).is_some());
        let Some(camera) = picked.or_else(|| self.camera_in_use(self.time())) else {
            self.desk.tell("There is no camera yet. Add > Camera makes one", true);
            return;
        };
        let look = &self.look.views[view];
        if look.through.as_ref().is_some_and(|t| t.object == camera) {
            self.desk.note("This view looks through that camera already");
            return;
        }
        self.desk.ask(self.place_seen(&camera, &look.camera, None));
        self.hand.lands = Some((view, camera));
    }

    /// Looks through the camera that was put where a view is, once it is there. Sooner, the view would jump to where it was.
    fn lands(&mut self, time: Time) {
        // the scene can arrive while this picture is made, which still has the one before
        let arrived = !self.desk.behind() && Arc::ptr_eq(&self.desk.now(), &self.now);
        let Some((view, camera)) = self.hand.lands.clone().filter(|_| arrived) else {
            return;
        };
        let results = self.desk.engine().results(crate::cameras::WHO);
        if !results.done || results.version != self.now.version {
            return;
        }
        self.hand.lands = None;
        let Some(shot) = self.shot_of(&camera, time) else {
            return;
        };
        let Some(look) = self.look.views.get_mut(view) else {
            return;
        };
        let (at, eye) = (shot.frame().at, look.camera.eye());
        // a place that is locked or has keys stays, and that is said already
        if (0..3).all(|k| (at[k] - eye[k]).abs() < 1e-3) {
            look.through = None;
            self.look_through(view, Some(camera));
        }
    }

    // What moves a view

    /// Turns by a drag, in parts of the view's height.
    fn turn(&mut self, view: usize, about: V3, by: [f64; 2]) {
        let ball = self.look.navigation.ball;
        let speed = 3.0 * self.look.navigation.turn_speed;
        let head = self.hand.grip.as_ref().is_some_and(|g| g.upside_down);
        if self.look.views[view].locked {
            return self.slide(view, about, by);
        }
        self.moved(view, |c| {
            let by = [if head && !ball { -by[0] } else { by[0] } * speed, by[1] * speed];
            if ball {
                c.roll_ball(about, by)
            } else {
                c.orbit(about, by)
            }
        });
    }

    fn slide(&mut self, view: usize, held: V3, by: [f64; 2]) {
        self.moved(view, |c| c.pan(held, [by[0] * 2.0, -by[1] * 2.0]));
    }

    /// How much a drag zooms.
    fn zoom_steps(&self, by: [f64; 2]) -> f64 {
        let how = &self.look.navigation;
        let nearer = if how.zoom_sideways { by[0] } else { -by[1] };
        nearer * if how.zoom_reversed { -20.0 } else { 20.0 }
    }

    fn zoom(&mut self, view: usize, held: V3, steps: f64) {
        self.moved(view, |c| c.zoom(held, steps));
    }

    /// Moves a view by hand: it stops gliding, and the object it looks through goes along or is left.
    fn moved(&mut self, view: usize, how: impl FnOnce(&mut Camera)) {
        self.desk.hand_moves();
        let look = &mut self.look.views[view];
        look.glide = None;
        how(&mut look.camera);
        let camera = look.camera;
        match look.through.clone() {
            Some(through) if through.moves => {
                let ask = self.place_seen(&through.object, &camera, Some(self.hand.step.0));
                self.desk.ask(ask);
            }
            Some(_) => look.through = None,
            None => {}
        }
        if view == self.look.at {
            self.look.together();
        }
    }

    /// What a button does to a view, by the ways that are chosen.
    fn way(&self, ui: &Ui, button: Button) -> Option<Way> {
        let (ctrl, shift, alt) = (ui.input.ctrl, ui.input.shift, ui.input.alt);
        let three = |button| match button {
            Button::Left => Way::Turn,
            Button::Middle => Way::Slide,
            Button::Right => Way::Zoom,
        };
        match (self.look.navigation.ways, button) {
            (Ways::Blender, Button::Right) => None,
            (Ways::Blender, Button::Left) if !alt => None,
            (Ways::Blender, _) => Some(match (ctrl, shift) {
                (true, true) => Way::Ahead,
                (true, _) => Way::Zoom,
                (_, true) => Way::Slide,
                _ => Way::Turn,
            }),
            (Ways::Max, Button::Middle) => Some(match (ctrl, alt) {
                (true, true) => Way::Zoom,
                (_, true) => Way::Turn,
                _ => Way::Slide,
            }),
            (Ways::Max, _) => None,
            (Ways::Maya, _) => alt.then_some(three(button)),
            (Ways::Houdini, _) => (alt || ui.down("Space")).then_some(three(button)),
        }
    }

    /// A 3D mouse moves what is in the middle of the view, as if it had it under its cap. It works beside the other mouse.
    pub(crate) fn puck(&mut self, ui: &mut Ui, i: usize, area: Rect, parts: &Parts) {
        let how = self.look.navigation.puck;
        let push = ui.input.push.map(f64::from);
        let push = push.map(|p| if p.abs() < how.rests { 0.0 } else { p });
        if push == [0.0; 6] {
            self.hand.puck = None;
            return;
        }
        ui.again(0.0);
        let before = self.hand.puck.replace(ui.input.time);
        if before.is_none()
            && let Ok(reach) = self.reach_at(i, parts, [0.0; 2])
        {
            let held = self.held(i, [0.0; 2], Some(reach));
            let c = &mut self.look.views[i].camera;
            c.aim(c.place(held)[2].max(Camera::NEAR));
            c.target = held;
        }
        let time = before.map_or(0.0, |b| (ui.input.time - b).clamp(0.0, 0.1));
        let way = |i: usize| how.speed * time * if how.reversed[i] { -1.0 } else { 1.0 };
        let [side, up, near, tilt, turn] = std::array::from_fn(|i| push[i] * way(i));
        self.for_the_tool(ui, i, area);
        let about = self.look.views[i].camera.target;
        self.slide(i, about, [side, -up]);
        self.zoom(i, about, near * 10.0);
        self.turn(i, about, [turn * 0.7, tilt * 0.7]);
    }

    /// The mouse and the wheel move the view. True when they are taken, and nothing else should have them.
    pub(crate) fn navigate(&mut self, ui: &mut Ui, i: usize, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        let tall = f64::from(view.h.max(1.0));
        let pressed = [Button::Left, Button::Middle, Button::Right]
            .into_iter()
            .find(|b| ui.pressed(*b));
        if touch.pressed
            && let Some(button) = pressed
            && let Some(way) = self.way(ui, button)
            // a click ends the drag of a tool
            && (self.drag.is_none() || button == Button::Middle)
        {
            ui.drag += 1;
            self.hand.step.0 = (1 << 62) + ui.drag;
            self.hand.wheel = None;
            let at = spot(ui, view, ui.start);
            let mut grip = Grip {
                way,
                button,
                began: button == Button::Middle && !ui.input.alt,
                held: [0.0; 3],
                late: None,
                upside_down: self.look.views[i].camera.upside_down(),
                centers: button == Button::Middle && ui.input.alt && self.look.navigation.ways == Ways::Blender,
            };
            self.look.views[i].glide = None;
            let reach = self.reach_at(i, parts, at).map_err(|late| grip.late = Some(late)).ok();
            self.take_hold(&mut grip, i, at, reach, parts);
            self.hand.grip = Some(grip);
        }
        if let Some(mut grip) = self.hand.grip.take() {
            let went = ui
                .mouse()
                .map_or([0.0; 2], |m| [m[0] - ui.start[0], m[1] - ui.start[1]]);
            let far = went[0].hypot(went[1]) > self.look.navigation.drags;
            // all since the button went down, and also what came before it went up
            let by = match grip.began {
                true if !ui.pressed(grip.button) => ui.moved(),
                began if began || far => went,
                _ => [0.0; 2],
            };
            grip.began |= far;
            if let Some(late) = grip.late.as_ref().and_then(|l| l.try_recv().ok())
                && let Some(mouse) = ui.mouse()
            {
                self.take_hold(&mut grip, i, spot(ui, view, mouse), Some(late), parts);
                grip.late = None;
            }
            let (way, held) = (grip.way, grip.held);
            let holds = ui.held(grip.button);
            if !holds && !grip.began && grip.button == Button::Left {
                match self.rule_of_click(ui) {
                    Some((rule, how)) => self.ask_rule(ui, view, rule, how, parts),
                    None => self.list_under(ui, view, parts),
                }
            }
            if !holds
                && !grip.began
                && grip.centers
                && let Some(mouse) = ui.mouse()
            {
                self.center(i, spot(ui, view, mouse), parts);
            }
            self.hand.grip = holds.then_some(grip);
            if by != [0.0; 2] {
                self.for_the_tool(ui, i, view);
                let by = by.map(|m| f64::from(m) / tall);
                match way {
                    Way::Turn => self.turn(i, held, by),
                    Way::Slide => self.slide(i, held, by),
                    Way::Zoom => {
                        let steps = self.zoom_steps(by);
                        self.zoom(i, held, steps);
                    }
                    Way::Ahead => self.moved(i, |c| {
                        let [_, _, back] = c.axes();
                        c.go(back.map(|b| b * by[1] * 4.0 * c.distance));
                    }),
                }
            }
            if holds {
                ui.asks.endless = true;
                ui.asks.cursor = orrastra_ui::Cursor::Grab;
            }
            return true;
        }
        let wheel = ui.wheel_over(view);
        if wheel != [0.0; 2]
            && let Some(mouse) = ui.mouse()
        {
            if self.has_brush() {
                self.size_brush(ui, wheel[1]);
                return true;
            }
            if ui.input.time - self.hand.step.1 > 0.5 {
                ui.drag += 1;
                self.hand.step.0 = (1 << 62) + ui.drag;
            }
            self.hand.step.1 = ui.input.time;
            if self.wheel_for_the_tool(ui, wheel[1]) {
                return false;
            }
            self.for_the_tool(ui, i, view);
            // two fingers bring steps of any size, 40 points each
            let by = wheel.map(|w| f64::from(w) * 40.0 / tall);
            if self.look.navigation.touchpad && !ui.input.ctrl {
                let (at, reach) = (spot(ui, view, mouse), None);
                if ui.input.shift {
                    let held = self.held(i, at, reach);
                    self.slide(i, held, by);
                } else {
                    let about = self.pivot(i, at, reach, parts);
                    self.turn(i, about, by);
                }
            } else if wheel[1] != 0.0 {
                self.zoom_at(i, mouse, spot(ui, view, mouse), f64::from(wheel[1]), parts);
            }
        }
        false
    }

    /// A tool that is being dragged goes on from where it is when the view moves under it.
    fn for_the_tool(&mut self, ui: &Ui, i: usize, view: Rect) {
        if let Some(run) = self.drag.as_mut().filter(|r| r.inside)
            && let Some(mouse) = ui.mouse()
        {
            let here = Input::Here(pointer(ui, view, mouse));
            run.drag.take(here, &self.look.views[i].camera);
        }
    }

    /// Finds what a grip holds, and makes it as far off as the view looks.
    /// The left button, which is down, turns the view from now on.
    pub(crate) fn turns_with_left(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let i = self.look.at;
        let mut grip = Grip {
            way: Way::Turn,
            button: Button::Left,
            began: true,
            held: [0.0; 3],
            late: None,
            upside_down: self.look.views[i].camera.upside_down(),
            centers: false,
        };
        self.look.views[i].glide = None;
        let at = spot(ui, view, ui.start);
        self.take_hold(&mut grip, i, at, None, parts);
        self.hand.grip = Some(grip);
    }

    fn take_hold(&mut self, grip: &mut Grip, i: usize, at: [f64; 2], reach: Option<Reach>, parts: &Parts) {
        grip.held = match grip.way {
            Way::Turn => self.pivot(i, at, reach, parts),
            Way::Zoom if !self.look.navigation.zoom_to_mouse => self.look.views[i].camera.target,
            _ => self.held(i, at, reach),
        };
        self.hand.pivot = Some(grip.held);
        let camera = &mut self.look.views[i].camera;
        let far = camera.place(grip.held)[2];
        if far > Camera::NEAR {
            camera.aim(far);
        }
    }

    /// Zooms to what is under the mouse, and through it when it is right before the eye.
    fn zoom_at(&mut self, i: usize, mouse: [f32; 2], at: [f64; 2], steps: f64, parts: &Parts) {
        let camera = self.look.views[i].camera;
        if !self.look.navigation.zoom_to_mouse {
            return self.zoom(i, camera.target, steps);
        }
        let known = self.hand.wheel.filter(|(m, _)| *m == mouse).map(|k| k.1);
        let known = known.filter(|k| camera.flat || camera.place(*k)[2] > Camera::NEAR);
        let mut reach = None;
        let held = known.unwrap_or_else(|| {
            reach = self.reach_at(i, parts, at).ok();
            self.held(i, at, reach)
        });
        if let Some(Reach { far: None, size, .. }) = reach
            && steps > 0.0
            && !camera.flat
        {
            // toward nothing at all it goes on, a little faster each time
            let far = camera.distance.max(size * 0.01);
            let on = far * (1.0 - 0.87f64.powf(steps));
            let [_, way] = camera.ray(at);
            self.moved(i, |c| {
                c.go(way.map(|w| w * on));
                c.aim((far * 1.1f64.powf(steps)).min(size.max(far)));
            });
            return;
        }
        let far = camera.place(held)[2];
        if camera.flat || steps < 0.0 || far * 0.87f64.powf(steps) > Camera::NEAR {
            self.hand.wheel = (reach.is_none_or(|r| r.far.is_some())).then_some((mouse, held));
            self.hand.pivot = Some(held);
            self.moved(i, |c| {
                c.aim(c.place(held)[2].max(Camera::NEAR));
                c.zoom(held, steps);
            });
            return;
        }
        let reach = reach.or_else(|| self.reach_at(i, parts, at).ok()).unwrap_or_default();
        self.hand.wheel = None;
        // through the wall, or on by a little
        let on = reach.through.or(reach.far).unwrap_or(0.0) + 2.0 * Camera::NEAR;
        let [_, way] = camera.ray(at);
        self.moved(i, |c| c.go(way.map(|w| w * on)));
    }

    /// Walks on: the mouse looks around, keys go. A click stays there, Escape goes back.
    pub(crate) fn walk_on(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let Some(mut walk) = self.hand.walk.take() else { return };
        let i = self.look.at;
        let time = (ui.input.time - std::mem::replace(&mut walk.at, ui.input.time)).clamp(0.0, 0.1);
        if ui.key("Escape") || ui.pressed(Button::Right) {
            self.look.views[i] = walk.before;
            return;
        }
        let wheel = ui.wheel_over(rect(0.0, 0.0, ui.input.size[0], ui.input.size[1]))[1];
        walk.speed = (walk.speed * 1.2f64.powf(f64::from(wheel))).clamp(1e-3, 1e4);
        let turned = ui.moved().map(|m| f64::from(m / view.h.max(1.0)) * 1.5);
        let key = |all: [&str; 2]| f64::from(u8::from(all.iter().any(|k| ui.down(k))));
        // a 3D mouse goes and looks where its cap is pushed and turned
        let push = ui.input.push.map(f64::from);
        let ahead = key(["W", "Up"]) - key(["S", "Down"]) - push[2];
        let side = key(["D", "Right"]) - key(["A", "Left"]) + push[0];
        let high = key(["E", "E"]) - key(["Q", "Q"]) + push[1];
        let turned = [turned[0] - push[4] * time, turned[1] - push[3] * time];
        let pace = match (ui.input.shift, ui.input.alt) {
            (true, _) => 5.0,
            (_, true) => 0.2,
            _ => 1.0,
        } * walk.speed
            * time;
        self.moved(i, |c| {
            let eye = c.eye();
            let up = (c.tilt + turned[1]).clamp(-1.55, 1.55) - c.tilt;
            c.orbit(eye, [turned[0], up]);
            let [right, _, back] = c.axes();
            let by: V3 = std::array::from_fn(|i| (right[i] * side - back[i] * ahead) * pace);
            c.go([by[0], by[1], by[2] + high * pace]);
        });
        let jumps = ui.key("Space") && walk.jump.is_none();
        if jumps {
            let ray = self.look.views[i].camera.ray([0.0; 2]);
            walk.jump = Some((ray, self.ask_reach(i, parts, ray)));
        }
        // in a large scene the answer comes some pictures later
        if let Some(([from, way], asked)) = walk.jump.take() {
            match asked.recv_timeout(if jumps { PATIENCE } else { Duration::ZERO }) {
                Ok(Reach { far: Some(far), .. }) => {
                    let c = &mut self.look.views[i].camera;
                    let (to, eye) = (along(from, way, far), c.eye());
                    c.go(std::array::from_fn(|i| to[i] - eye[i] + [0.0, 0.0, 1.6][i])); // as high as eyes are
                }
                Err(RecvTimeoutError::Timeout) => walk.jump = Some(([from, way], asked)),
                Ok(_) | Err(RecvTimeoutError::Disconnected) => {}
            }
        }
        ui.asks.endless = true;
        ui.again(0.0);
        let [x, y] = view.middle();
        ui.line([x - 8.0, y], [x + 8.0, y], 1.0, t::VALUE);
        ui.line([x, y - 8.0], [x, y + 8.0], 1.0, t::VALUE);
        if ui.pressed(Button::Left) || ui.key("Return") || ui.away {
            let look = &mut self.look.views[i];
            let there = look.camera;
            look.camera = walk.before.camera;
            look.jump(there);
            look.glide = None;
        } else {
            self.hand.walk = Some(walk);
        }
    }

    /// The point the view turns about, while it does.
    pub(crate) fn turns_about(&self) -> Option<V3> {
        let grip = self.hand.grip.as_ref()?;
        (grip.way == Way::Turn && grip.began).then_some(grip.held)
    }

    /// What this view does that a person could forget.
    pub(crate) fn view_signs(&self, i: usize) -> Vec<(String, Color)> {
        let look = &self.look.views[i];
        let name = |id: &Name| self.now.scene.label(id).clone();
        let mut all = vec![];
        if let Some(walk) = self.hand.walk.as_ref().filter(|_| i == self.look.at) {
            all.push(format!(
                "Walking, {:.3} meters a second. The wheel changes that",
                walk.speed
            ));
            all.push("W A S D: go, Q E: down and up, Shift: faster, Alt: slower, Space: jump to what is ahead".into());
            all.push("Click: stay here, Escape: go back".into());
        }
        if self.look.only_origins {
            let key = command("toggle_only_origins").map_or("", |c| self.chosen.key(c));
            all.push(format!(
                "Editing origins: shapes stay where they are. {key} or Escape ends it"
            ));
        }
        // it tells what is looked at and warns of nothing, so it is as easy to read as the lines above it
        let mut shown_alone = None;
        if let Some(only) = look.only {
            let lacks = only == Only::Mask && shown_mask(&self.now).is_none();
            let key = command("show_next_channel").map_or("", |c| self.chosen.key(c));
            shown_alone = Some(all.len());
            all.push(match lacks {
                true => "Mask: pick a layer that has one. Escape shows all".into(),
                false => format!("{} alone, without light. {key}: the next, Escape: all", only.named().1),
            });
        }
        if look.xray && look.shading != Shading::Rendered {
            all.push(format!("X-ray, {:.0} % clear", look.clear * 100.0));
        }
        all.extend(self.hand.boxes.map(|what| match what {
            BoxFor::Zoom => "Draw a box to fill the view with it. Escape: don't".into(),
            BoxFor::Region => {
                "Draw a box: renders make only this part. Outside the picture: all of it. Escape: don't".into()
            }
        }));
        if look.alone.is_some() {
            all.push("Not all objects are shown here. / shows them".into());
        }
        if let Some(through) = &look.through {
            let moves = if through.moves {
                ", which moves with the view"
            } else {
                ""
            };
            all.push(format!("Looking through {}{moves}", name(&through.object)));
            all.extend(self.lens_left_out(i).map(str::to_owned));
        }
        if let Some((object, _)) = &look.follows {
            all.push(format!("Goes along with {}", name(object)));
        }
        for (off, what) in [
            (!look.shows.shapes, "Shapes are not shown here"),
            (!look.shows.empties, "Empties are not shown here"),
            (!look.picks.shapes, "Shapes can't be picked here"),
            (!look.picks.empties, "Empties can't be picked here"),
            (look.locked, "Turning is locked"),
        ] {
            if off {
                all.push(what.into());
            }
        }
        let color = |i| if shown_alone == Some(i) { t::TEXT } else { t::AMBER };
        all.into_iter().enumerate().map(|(i, line)| (line, color(i))).collect()
    }
}

/// The command that puts an object there: X to its right, Y up, and it looks along -Z.
pub(crate) fn place_object(object: &Name, to: &Matrix, drag: Option<u64>) -> Ask {
    let side = |i: usize| -> V3 { std::array::from_fn(|r| to.turn[r][i]) };
    let ([right, up, back], eye) = ([side(0), side(1), side(2)], to.at);
    let all = [right, up, back, eye]
        .into_iter()
        .flatten()
        .map(Value::from)
        .collect::<Vec<_>>();
    let args: Args = [
        ("object".into(), Value::Text(object.clone())),
        ("view".into(), Value::List(all.into())),
    ]
    .into_iter()
    .collect();
    Ask {
        id: "align_to_view".into(),
        args,
        drag,
    }
}

/// A box that also holds these empties.
fn with_empties<'a>(all: Option<(V3, V3)>, empties: impl Iterator<Item = &'a Empty>) -> Option<(V3, V3)> {
    empties.flat_map(lines_of).flatten().fold(all, |all, p| {
        let (low, high) = all.unwrap_or((p, p));
        Some((
            std::array::from_fn(|i| low[i].min(p[i])),
            std::array::from_fn(|i| high[i].max(p[i])),
        ))
    })
}
