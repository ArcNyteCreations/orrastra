// SPDX-License-Identifier: GPL-3.0-or-later
//! Time: which frame is shown, playing, the bar under the view, and the marks that say what has keys. The full key editor comes
//! with stage 5.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Instant;

use orrastra_core::{Go, STEPS, command};
use orrastra_nodes::{Time, at};
use orrastra_scene::{
    Action, Channel, DIMENSIONS, Kind, Name, Node, Object, PARTS, SAME_FRAME, Setting, Value, setting_of,
};
use orrastra_ui::accesskit::{Action as Does, Role};
use orrastra_ui::{Button, Face, Id, Numeric, Rect, Ui, Unit, What, rect, theme as t};

use orrastra_view::HOLD;

use crate::Inside;
use crate::form::after;
use crate::side::{Of, axis};

/// What the window keeps about time.
pub(crate) struct Clock {
    /// Since when it plays, in the window's seconds, and from which frame.
    plays: Option<(f64, f64)>,
    /// The first and last frame and the frames in a second that it plays with.
    pace: ([f64; 2], f64),
    /// When the view came to show another frame, in the last second, and which one it shows.
    shown: Vec<f64>,
    shows: f64,
    /// When the view was asked for a frame.
    pub asked: Instant,
    /// The frames of what is picked that have keys, and which scene and picks they are of.
    marks: Vec<f64>,
    of: Option<Picks>,
    /// Where a drag of the frame's number began.
    /// The opened scene the frame belongs to.
    opened: u64,
    /// The first version of it that was here.
    pub since: u64,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock {
            plays: None,
            pace: ([0.0; 2], 0.0),
            shown: vec![],
            shows: 0.0,
            asked: Instant::now(),
            marks: vec![],
            of: None,
            opened: 0,
            since: 0,
        }
    }
}

/// A version of the scene, and the objects and nodes that are picked.
type Picks = (u64, Arc<[Name]>, Arc<[Name]>);

/// Keys of more objects than these are not looked for: that many marks say nothing.
const MOST: usize = 2000;
const SIDE: f32 = 10.0;

/// How a setting stands with its keys.
pub(crate) struct Keys {
    /// What commands call whoever has the setting: "object" or "node".
    owner: &'static str,
    id: Name,
    param: Name,
    /// It has keys, and one at this frame.
    pub keyed: bool,
    pub here: bool,
}

impl Inside {
    /// The moment that is shown.
    pub(crate) fn time(&self) -> Time {
        let first = Time::first(&self.now.scene);
        Time {
            frame: self.look.time.unwrap_or(first.frame),
            ..first
        }
    }

    /// The moment the view is asked for. While it plays the next frame waits until the last one is seen, or a scene whose frames
    /// take longer than they last would show none of them whole.
    pub(crate) fn time_asked(&self) -> Time {
        let asked = self.wanted.time;
        let waits = self.look.plays
            && self.wanted.version == Some(self.now.version)
            && !self.parts.get().shows(self.shown_version(), asked)
            && self.clock.asked.elapsed() < 2 * HOLD;
        if waits { asked } else { self.time() }
    }

    pub(crate) fn object_now(&self, id: &Name, object: &Arc<Object>) -> Arc<Object> {
        let time = self.time();
        match (at(time).object)(&self.now.scene, id, object, time) {
            Cow::Borrowed(_) => object.clone(),
            Cow::Owned(now) => Arc::new(now),
        }
    }

    pub(crate) fn node_now(&self, id: &Name, node: &Arc<Node>) -> Arc<Node> {
        let time = self.time();
        match (at(time).node)(&self.now.scene, id, node, time) {
            Cow::Borrowed(_) => node.clone(),
            Cow::Owned(now) => Arc::new(now),
        }
    }

    /// Goes to the frame this picture is to show. While it plays, that is the one the clock is at: when pictures take longer, some
    /// frames are left out, and it stays as fast as it is.
    pub(crate) fn keep_time(&mut self, ui: &mut Ui) {
        if self.clock.opened != self.now.opened {
            self.clock = Clock {
                opened: self.now.opened,
                since: self.now.version,
                ..Clock::default()
            };
            let look = self.desk.kept(&self.now, "look");
            let frame = look
                .and_then(|l| l.map()?.get("frame")?.number())
                .filter(|f| f.abs() < 1e6);
            (self.look.time, self.look.plays) = (frame.filter(|_| self.chosen.is("scene_views")), false);
        }
        let scene = &self.now.scene;
        let ([first, last], fps) = (scene.frames(), scene.fps().max(1e-3));
        let was = self.time().frame;
        if let Some(go) = self.look.go.take() {
            self.keep_marks();
            let marks = &self.clock.marks;
            let to = match go {
                Go::First => first,
                Go::Last => last,
                // from between two frames to the next whole one
                Go::By(by) if by < 0.0 => (was + by).ceil(),
                Go::By(by) => (was + by).floor(),
                Go::Key(true) => marks.iter().copied().find(|f| *f > was + SAME_FRAME).unwrap_or(was),
                Go::Key(false) => marks
                    .iter()
                    .rev()
                    .copied()
                    .find(|f| *f < was - SAME_FRAME)
                    .unwrap_or(was),
            };
            if to == was && matches!(go, Go::Key(_)) {
                self.desk.note("What is picked has no key further that way");
            }
            self.show_frame(to);
        }
        // with another pace it goes on from where it is, or it would jump to where it had been with that from the start
        if std::mem::replace(&mut self.clock.pace, ([first, last], fps)) != ([first, last], fps) {
            self.clock.plays = None;
        }
        match (self.look.plays, self.clock.plays) {
            (true, None) => {
                // from the start when it is at the end, or outside
                let from = if was >= last || was < first { first } else { was.floor() };
                self.clock.plays = Some((ui.input.time, from));
                self.clock.shown.clear();
                self.look.time = Some(from);
            }
            (true, Some((since, from))) => {
                let gone = ((ui.input.time - since) * fps + 1e-6).floor();
                let all = last.floor() - first + 1.0;
                let next = first + (from - first + gone).rem_euclid(all.max(1.0));
                let mut to = if self.knows_simulations() {
                    self.as_far_as_simulated(next)
                } else {
                    was
                };
                // after a long picture it can be past the end, but it begins again only once all is simulated
                if to < was && next < was {
                    let on = self.as_far_as_simulated(last.floor() + 1.0);
                    to = if on <= last.floor() { on } else { to };
                }
                if to != next {
                    self.clock.plays = Some((ui.input.time, to));
                }
                if to != was {
                    self.look.time = Some(to);
                }
            }
            (false, _) => self.clock.plays = None,
        }
        if let Some((since, _)) = self.clock.plays {
            let next = ((ui.input.time - since) * fps + 1e-6).floor() + 1.0;
            ui.again((since + next / fps - ui.input.time).max(0.0));
            let now = ui.input.time;
            let shows = self.parts.get().of.1.frame;
            if std::mem::replace(&mut self.clock.shows, shows) != shows {
                self.clock.shown.push(now);
            }
            self.clock.shown.retain(|t| now - t <= 1.0);
        }
        let frame = self.time().frame;
        self.desk.go_to(frame);
        if !self.look.plays && self.look.time.is_some() {
            self.desk.keep(self.now.opened, "frame", frame.into());
        }
    }

    /// Shows a frame. When it plays it goes on from there, at the next picture.
    fn show_frame(&mut self, frame: f64) {
        self.keeper.changes += u64::from(self.look.time != Some(frame)); // the other windows show it too
        self.look.time = Some(frame);
        self.clock.plays = None;
    }

    /// Looks for the keys of what is picked, when that or the scene is another.
    fn keep_marks(&mut self) {
        let now = (self.now.version, self.now.picked.clone(), self.now.nodes.clone());
        let same = |of: &Picks| of.0 == now.0 && Arc::ptr_eq(&of.1, &now.1) && Arc::ptr_eq(&of.2, &now.2);
        if self.clock.of.as_ref().is_some_and(same) {
            return;
        }
        let scene = &self.now.scene;
        let objects = self
            .now
            .picked
            .iter()
            .take(MOST)
            .filter_map(|id| scene.objects().get(id));
        let mut actions: Vec<&Name> = objects.filter_map(|o| o.action()).collect();
        let shown = self.now.nodes.last().map_or(vec![], |n| scene.steps(n, STEPS));
        let nodes = self.now.nodes.iter().take(MOST).chain(&shown);
        actions.extend(nodes.filter_map(|id| scene.nodes().get(id)?.action()));
        actions.sort_unstable();
        actions.dedup();
        let channels = actions
            .iter()
            .filter_map(|a| scene.actions().get(a))
            .flat_map(|a| a.every_channel());
        let mut marks: Vec<f64> = channels
            .flat_map(|(_, c)| Channel::read(c).keys().map(|k| k.frame))
            .collect();
        marks.sort_by(f64::total_cmp);
        marks.dedup_by(|a, b| (*a - *b).abs() < SAME_FRAME);
        (self.clock.marks, self.clock.of) = (marks, Some(now));
    }

    pub(crate) fn time_bar(&mut self, ui: &mut Ui, bar: Rect) {
        ui.fill(bar, t::HEADER, t::PANEL_RADIUS);
        let mut left = bar.shrink(6.0, 0.0);
        self.menus(ui, &mut left, &["Animation"]);
        left.left(4.0);
        let play = if self.look.plays { "pause" } else { "play" };
        for (id, icon) in [
            ("first_frame", "rew"),
            ("previous_key", "prev_keyframe"),
            ("play", play),
            ("next_key", "next_keyframe"),
            ("last_frame", "ff"),
        ] {
            let r = left.left(34.0).center(30.0, 30.0);
            self.tool_button(ui, r, id, icon);
        }
        left.left(8.0);

        let time = self.time();
        let [first, last] = self.now.scene.frames();
        let how = |decimals, whole| Numeric {
            low: -1e6,
            high: 1e6,
            usual: None,
            step: 1.0,
            decimals,
            whole,
            unit: Unit::plain(""),
            stops: true,
            zero: "",
            mixed: false,
            off: None,
            edge: None,
            says: None,
            name: None,
            along: &[],
            group: None,
            rungs: &[],
        };
        if let Some(change) = ui.number(
            Id::of("frame"),
            left.left(84.0).center(84.0, 26.0),
            "Frame",
            time.frame,
            &how(if time.frame.fract() == 0.0 { 0 } else { 2 }, false),
        ) {
            self.show_frame(after(time.frame, first, change));
        }
        left.left(10.0);
        // from the right: how fast, and the range
        let fps = self.now.scene.fps();
        let said = match self.clock.plays {
            Some((since, _)) if ui.input.time - since > 1.0 => {
                let reached = self.clock.shown.len() as f64;
                (
                    format!("{reached:.0} of {fps} fps"),
                    if reached < fps * 0.95 {
                        t::WARNING
                    } else {
                        t::TEXT_FAINT
                    },
                )
            }
            _ => (format!("{fps} fps"), t::TEXT_FAINT),
        };
        ui.label(left.cut_right(92.0), &said.0, Face::Mono, t::SMALL, said.1);
        for (name, label, value) in [
            ("end", "Last Frame of the Scene", last),
            ("start", "First Frame of the Scene", first),
        ] {
            let r = left.cut_right(66.0).center(62.0, 26.0);
            if let Some(change) = ui.number(Id::of(("range", name)), r, label, value, &how(0, true)) {
                let drag = change.drag;
                if matches!(change.what, What::Back(_)) {
                    drag.into_iter().for_each(|d| self.desk.take_back(d));
                    continue;
                }
                let usual = if name == "end" { 240.0 } else { 0.0 };
                let frame = after(value, usual, change).round() as i64;
                self.desk.ask(orrastra_core::Ask {
                    id: "set_frames".into(),
                    args: [(name.into(), Value::Int(frame))].into_iter().collect(),
                    drag,
                });
            }
        }
        left.cut_right(10.0);
        if left.w > 40.0 {
            self.track(ui, left.shrink(0.0, 4.0), time.frame, [first, last]);
        }
    }

    /// The frames in a row: the scene's own, a few around them, and the one that is shown wherever that is.
    fn track(&mut self, ui: &mut Ui, r: Rect, now: f64, [first, last]: [f64; 2]) {
        self.keep_marks();
        ui.fill(r, t::INPUT, t::RADIUS);
        let more = ((last - first) * 0.02).max(1.0);
        let (from, to) = (first - more, last + more);
        let wide = f64::from(r.w - 2.0 * SIDE).max(1.0);
        let x = |frame: f64| r.x + SIDE + ((frame - from) / (to - from) * wide) as f32;
        let at = |x: f32| from + f64::from(x - r.x - SIDE) / wide * (to - from);
        ui.fill(rect(x(first), r.y, x(last) - x(first), r.h), t::CARD, 0.0);

        let id = Id::of("track");
        let touch = ui.press(id, r);
        if touch.down
            && ui.held(Button::Left)
            && let Some([mouse, _]) = ui.mouse()
        {
            let frame = at(mouse);
            // Shift: between the frames too
            let frame = if ui.input.shift {
                (frame * 100.0).round() / 100.0
            } else {
                frame.round()
            };
            if frame != now {
                self.show_frame(frame);
                self.desk.go_to(frame);
                ui.again(0.0);
            }
        }
        ui.within(r, |ui| {
            // a number about every 70 points, at round frames
            let most = 70.0 * (to - from) / wide;
            let step = [1.0, 2.0, 5.0]
                .into_iter()
                .flat_map(|s| (0..7).map(move |p| s * 10f64.powi(p)));
            let step = step.filter(|s| *s >= most).fold(1e7, f64::min);
            for i in (from / step).ceil() as i64..=(to / step).floor() as i64 {
                let frame = i as f64 * step;
                ui.fill(rect(x(frame), r.y, 1.0, r.h), t::EDGE, 0.0);
                ui.write(
                    x(frame) + 3.0,
                    r.y + 11.0,
                    &format!("{frame:.0}"),
                    Face::Mono,
                    10.0,
                    t::TEXT_FAINT,
                );
            }
            self.simulated_frames(ui, r, x);
            // marks that would lie on each other are one
            let mut before = f32::MIN;
            for frame in &self.clock.marks {
                let x = x(*frame);
                if x - before < 2.0 || x < r.x || x > r.right() {
                    continue;
                }
                before = x;
                let color = if (frame - now).abs() < SAME_FRAME {
                    t::VALUE
                } else {
                    t::AMBER
                };
                ui.icon(
                    rect(x - 6.0, r.bottom() - 14.0, 12.0, 12.0),
                    "keyframe_hlt",
                    12.0,
                    color,
                );
            }
            let x = x(now).clamp(r.x + 1.0, r.right() - 1.0);
            ui.fill(rect(x - 1.0, r.y, 2.0, r.h), t::AMBER, 0.0);
        });
        ui.say(id, Role::Slider, "Time", r, |n| {
            n.set_numeric_value(now);
            n.set_min_numeric_value(first);
            n.set_max_numeric_value(last);
            n.add_action(Does::Click);
        });
        let over = touch.hover && !touch.down;
        ui.tip(
            id,
            r,
            over,
            "Time\nDrag to go through time. Shift: between the frames too. Diamonds are the keys of what is picked",
        );
    }

    /// The mark beside a setting: whether it has keys, and one at this frame. A click sets that or takes it away, as I and Alt+I do
    /// while the mouse is over the setting.
    pub(crate) fn key_mark(&mut self, ui: &mut Ui, row: Rect, r: Rect, of: Of, s: &Setting, n: Option<usize>) {
        let Some(Keys { keyed, here, .. }) = self.keys_of(of, s, n) else {
            return;
        };
        let path = of.path(&n.map_or(s.id.clone(), |n| s.channel(n)));
        // in old scenes an object has the same name as its node
        let me = Id::of(("key", std::mem::discriminant(&of), &**of.id(), &*path));
        let touch = ui.touch(me, r);
        let over = ui.over(row);
        let color = match () {
            () if here => t::AMBER,
            () if touch.hover => t::VALUE,
            () if keyed => t::TEXT_SOFT,
            () => t::TEXT_OFF,
        };
        let icon = match (here, keyed) {
            (true, _) => "keyframe_hlt",
            (_, true) => "keyframe",
            _ => "decorate_animate",
        };
        ui.icon(r, icon, 14.0, color);
        let what = if here { "Delete the key of" } else { "Key" };
        let axis = n.map_or(String::new(), |n| format!(" {}", axis(s, n)));
        let label = format!("{what} {}{axis}", s.name);
        let chosen = self.chosen.clone();
        let keys = |id| command(id).filter(|_| over).map_or(&[][..], |c| chosen.keys(c));
        let (sets, takes) = (keys("insert_key"), keys("delete_key"));
        let named = |all: &[Name]| all.iter().find(|k| !k.is_empty()).cloned();
        if touch.hover {
            let mut tip = label.clone();
            for (key, does) in [(named(sets), "sets a key"), (named(takes), "takes it away")] {
                if let Some(key) = key {
                    tip += &format!("\n{key} {does} while the mouse is over the setting");
                }
            }
            ui.tip(me, r, true, &tip);
        }
        ui.say(me, Role::Button, &label, r, |n| n.add_action(Does::Click));
        let keys = over && !ui.is_typing();
        let mut hit = |all: &[Name]| all.iter().any(|k| !k.is_empty() && ui.key(k));
        let (set, unset) = (keys && hit(sets), keys && hit(takes));
        match () {
            () if touch.clicked && here || unset => self.key(of, s, n, false),
            () if touch.clicked || set => self.key(of, s, n, true),
            () => {}
        }
    }

    /// Sets a key on a setting at this frame, or takes it away.
    pub(crate) fn key(&self, of: Of, s: &Setting, n: Option<usize>, on: bool) {
        let Some(Keys { owner, id, param, .. }) = self.keys_of(of, s, n) else {
            return;
        };
        let does = if on { "set_key" } else { "delete_setting_key" };
        self.desk
            .run(does, [(owner, Value::Text(id)), ("param", Value::Text(param))]);
    }

    /// The keys of a setting, or of one number of it. None where a key makes no sense.
    pub(crate) fn keys_of(&self, of: Of, s: &Setting, n: Option<usize>) -> Option<Keys> {
        let (owner, id, all) = self.keyable(of, s)?;
        let (part, path) = (n.and_then(|n| PARTS.get(n)), of.path(&s.id));
        // as the keys have it, and as scripts say it
        let channel = part.map_or(path.to_string(), |part| format!("{path}.{part}"));
        let param = n.map_or(path.clone(), |n| of.path(&s.channel(n)));
        let action = all
            .and_then(|a| self.now.scene.actions().get(&a))
            .map(|a| Action::clone(a));
        let frame = self.time().frame;
        let channels = action.iter().flat_map(|a| a.every_channel());
        let own = channels.filter(|(p, _)| [&*channel, &*path].contains(&&***p) || setting_of(p) == channel);
        let (mut keyed, mut here) = (false, false);
        for (_, channel) in own {
            keyed = true;
            here |= Channel::read(channel)
                .keys()
                .any(|k| (k.frame - frame).abs() < SAME_FRAME);
        }
        Some(Keys {
            owner,
            id,
            param,
            keyed,
            here,
        })
    }

    /// What a setting belongs to, and the action in use. None where a key makes no sense.
    fn keyable(&self, of: Of, s: &Setting) -> Option<(&'static str, Name, Option<Name>)> {
        let fixed = ["parent_takes", "rotation_mode", &DIMENSIONS.id].contains(&&*s.id);
        if fixed
            || matches!(
                s.kind,
                Kind::Text
                    | Kind::Drawn(_)
                    | Kind::Switches
                    | Kind::Object
                    | Kind::Collection
                    | Kind::Parts
                    | Kind::Strokes
                    | Kind::Materials
                    | Kind::Cage
                    | Kind::Made
            )
        {
            return None;
        }
        match of {
            Of::Node(id, node, _) => Some(("node", id.clone(), node.action().cloned())),
            Of::Object(id, object) | Of::Rule(id, object, _) => Some(("object", id.clone(), object.action().cloned())),
            Of::Scene(_) | Of::Viewing(_) | Of::Custom(..) | Of::Addon(_) | Of::Material(..) => None,
        }
    }
}
