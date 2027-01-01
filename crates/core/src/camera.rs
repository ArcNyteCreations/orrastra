// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a view looks from, and how a hand moves it. Whatever turns, slides or zooms keeps a point of the scene in its
//! place on screen: the one under the hand.

use std::f64::consts::{FRAC_PI_2, TAU};

use orrastra_scene::{Map, Value};

type V3 = [f64; 3];

/// Turns about a point, as Blender's view does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: V3,
    pub distance: f64,
    /// Around the vertical, up from the ground, and about the line of sight, in radians.
    pub turn: f64,
    pub tilt: f64,
    pub roll: f64,
    pub flat: bool, // no perspective
    /// It is flat only because it looks straight from a side: turning it brings the perspective back.
    pub side: bool,
    /// Half the height of the picture at distance 1.
    pub spread: f64,
}

/// The sides to look from: name, turn and tilt in degrees. The second three are opposite the first.
pub const SIDES: [(&str, f64, f64); 6] = [
    ("Right", 0.0, 0.0),
    ("Back", 90.0, 0.0),
    ("Top", -90.0, 90.0),
    ("Left", 180.0, 0.0),
    ("Front", -90.0, 0.0),
    ("Bottom", -90.0, -90.0),
];

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn mix(all: [V3; 3], by: V3) -> V3 {
    std::array::from_fn(|i| (0..3).map(|k| all[k][i] * by[k]).sum())
}

/// The same angle, at most half a turn from `near`.
fn close(angle: f64, near: f64) -> f64 {
    angle - ((angle - near) / TAU).round() * TAU
}

impl Camera {
    pub const FIRST: Camera = Camera {
        target: [0.0, 0.0, 0.5],
        distance: 6.0,
        turn: -0.9,
        tilt: 0.45,
        roll: 0.0,
        flat: false,
        side: false,
        spread: 0.36, // Blender's 50 mm view
    };
    /// The nearest to a surface a zoom stops, in meters. The next one goes through it.
    pub const NEAR: f64 = 2e-5;

    /// Unit vectors to the right, up and toward the camera.
    pub fn axes(&self) -> [V3; 3] {
        let ((st, ct), (se, ce)) = (self.turn.sin_cos(), self.tilt.sin_cos());
        let (right, up) = ([-st, ct, 0.0], [-ct * se, -st * se, ce]);
        let (sr, cr) = self.roll.sin_cos();
        [
            std::array::from_fn(|i| right[i] * cr + up[i] * sr),
            std::array::from_fn(|i| up[i] * cr - right[i] * sr),
            [ct * ce, st * ce, se],
        ]
    }

    /// Turned so that these are its axes. Everything else stays.
    pub fn look(&mut self, [right, _, back]: [V3; 3]) {
        let tilt = back[2].clamp(-1.0, 1.0).asin();
        // straight up or down any turn would do: the one it has
        let turn = if tilt.cos() < 1e-6 {
            self.turn
        } else {
            back[1].atan2(back[0])
        };
        let level = Camera {
            turn,
            tilt,
            roll: 0.0,
            ..*self
        }
        .axes();
        let roll = dot(right, level[1]).atan2(dot(right, level[0]));
        (self.tilt, self.turn, self.roll) = (tilt, close(turn, self.turn), roll);
    }

    pub fn eye(&self) -> V3 {
        let [_, _, back] = self.axes();
        std::array::from_fn(|i| self.target[i] + back[i] * self.distance)
    }

    /// Half the height of what is seen at the target.
    pub fn half(&self) -> f64 {
        self.distance * self.spread
    }

    /// Half the height of what is seen where this point is.
    pub fn half_at(&self, at: V3) -> f64 {
        if self.flat {
            self.half()
        } else {
            self.place(at)[2].max(Camera::NEAR) * self.spread
        }
    }

    /// How far something at `at` goes when the hand that holds it goes from here to there, as [`Camera::place`] has them, as deep
    /// in the view as before.
    pub fn moved(&self, at: V3, from: [f64; 2], to: [f64; 2]) -> V3 {
        let [right, up, _] = self.axes();
        let hand = [0, 1].map(|i| (to[i] - from[i]) * self.half_at(at));
        std::array::from_fn(|i| right[i] * hand[0] + up[i] * hand[1])
    }

    /// The ray the hand would hold it by after that, so that it stays under the hand, and what is ahead of the eye.
    fn held_by(&self, there: V3) -> (V3, impl Fn(V3) -> bool + use<>) {
        let [_, _, back] = self.axes();
        let (eye, flat) = (self.eye(), self.flat);
        let ray = if flat {
            back.map(|b| -b)
        } else {
            let ray: V3 = std::array::from_fn(|i| there[i] - eye[i]);
            let long = dot(ray, ray).sqrt().max(1e-12);
            ray.map(|x| x / long)
        };
        (ray, move |p: V3| {
            flat || dot(std::array::from_fn(|i| p[i] - eye[i]), ray) > 0.0
        })
    }

    /// The same when it can only go along an axis of length 1: so many meters. Seen from its end, up is farther along.
    pub fn moved_along(&self, at: V3, axis: V3, from: [f64; 2], to: [f64; 2]) -> f64 {
        let free = self.moved(at, from, to);
        let end_on = dot(axis, self.held_by(at).0);
        if 1.0 - end_on * end_on < 0.01 {
            return dot(free, self.axes()[1]);
        }
        let (ray, ahead) = self.held_by(std::array::from_fn(|i| at[i] + free[i]));
        let slant = dot(axis, ray);
        let across = 1.0 - slant * slant;
        let far = (dot(free, axis) - dot(free, ray) * slant) / across;
        // over the horizon: as it lies in the view
        if across > 0.01 && ahead(std::array::from_fn(|i| at[i] + axis[i] * far)) {
            far
        } else {
            dot(free, axis)
        }
    }

    /// The same for what is pulled out along an axis. It stays under the hand while that is easy to aim. The more the axis points to
    /// the person, the more it would race ahead of the hand, so there it goes at most twice as far as the hand does. Nearly seen from
    /// its end, up is out: which way it points in the picture then changes with the least turn of the view.
    pub fn pulled_along(&self, at: V3, axis: V3, from: [f64; 2], to: [f64; 2]) -> f64 {
        const MOST: f64 = 2.0;
        const END_ON: f64 = 0.3; // 17 degrees
        let free = self.moved(at, from, to);
        let (ray, _) = self.held_by(at);
        let slant = dot(axis, ray);
        let long = (1.0 - slant * slant).max(0.0).sqrt();
        if long < END_ON {
            return dot(free, self.axes()[1]);
        }
        let far = self.moved_along(at, axis, from, to);
        let goes = (dot(free, axis) - dot(free, ray) * slant) / long;
        // from one to one up to there
        let most = (1.0 + (MOST - 1.0) * (long - END_ON) / (1.0 / MOST - END_ON)).min(MOST);
        if far * goes >= 0.0 && far.abs() <= most * goes.abs() {
            far
        } else {
            most * goes
        }
    }

    /// The same when it can only go in the plane across an axis of length 1.
    pub fn moved_across(&self, at: V3, axis: V3, from: [f64; 2], to: [f64; 2]) -> V3 {
        let free = self.moved(at, from, to);
        let there: V3 = std::array::from_fn(|i| at[i] + free[i]);
        let (ray, ahead) = self.held_by(there);
        let slant = dot(axis, ray);
        let met = std::array::from_fn(|i| there[i] - ray[i] * dot(free, axis) / slant);
        if slant.abs() > 0.05 && ahead(met) {
            std::array::from_fn(|i| met[i] - at[i])
        } else {
            std::array::from_fn(|i| free[i] - axis[i] * dot(free, axis))
        }
    }

    /// The round step for lengths where this point is: a hundredth of what is seen there, or a little more, as the grid does.
    pub fn round_step(&self, at: V3) -> f64 {
        let tall = 2.0 * self.half_at(at);
        10f64.powf((tall.log10() - 1e-9).ceil().clamp(-5.0, 6.0) - 2.0)
    }

    /// No more digits than the view can show there, at most a tenth of a millimeter.
    pub fn least_step(&self, at: V3) -> f64 {
        10f64.powf((self.half_at(at).log10() - 4.0).floor().clamp(-9.0, -4.0))
    }

    /// How wide this part of half the picture's height is along a [`Camera::ray`]: where it starts, and so much more for each
    /// meter.
    pub fn wide(&self, part: f64) -> [f64; 2] {
        if self.flat {
            [part * self.half(), 0.0]
        } else {
            [0.0, part * self.spread]
        }
    }

    /// Looks from this side, in degrees, without perspective.
    pub fn from(&mut self, turn: f64, tilt: f64) {
        (self.turn, self.tilt, self.roll) = (turn.to_radians(), tilt.to_radians(), 0.0);
        (self.flat, self.side) = (true, self.side || !self.flat);
    }

    /// The side it looks from exactly.
    pub fn is_from(&self) -> Option<&'static str> {
        let near = |a: f64, b: f64| close(a - b.to_radians(), 0.0).abs() < 1e-6;
        let straight = |s: &&(&str, f64, f64)| {
            near(self.tilt, s.2) && near(self.roll, 0.0) && (s.2 != 0.0 || near(self.turn, s.1))
        };
        SIDES.iter().find(straight).map(|s| s.0)
    }

    pub fn perspective(&mut self, on: bool) {
        (self.flat, self.side) = (!on, false);
    }

    /// Does `with`, then moves so that `about` is where it was in the view.
    fn about(&mut self, about: V3, with: impl FnOnce(&mut Camera)) {
        let axes = self.axes();
        let off: V3 = std::array::from_fn(|i| self.target[i] - about[i]);
        let off = axes.map(|a| dot(a, off));
        with(self);
        let off = mix(self.axes(), off);
        self.target = std::array::from_fn(|i| about[i] + off[i]);
        if self.side {
            self.perspective(true);
        }
    }

    /// Turns about a point, in radians to the side and up. The horizon stays level, over the top as well: there the
    /// view is upside down, and a hand that goes on goes on the same way.
    pub fn orbit(&mut self, about: V3, [side, up]: [f64; 2]) {
        self.about(about, |c| {
            c.turn = close(c.turn - side, 0.0);
            c.tilt = close(c.tilt + up, 0.0);
        });
    }

    /// The same without a horizon: as a ball that rolls under the hand.
    pub fn roll_ball(&mut self, about: V3, [side, up]: [f64; 2]) {
        self.about(about, |c| {
            let [right, high, back] = c.axes();
            let ((ss, cs), (su, cu)) = (side.sin_cos(), up.sin_cos());
            let to_side: V3 = std::array::from_fn(|i| back[i] * cs - right[i] * ss);
            let right = std::array::from_fn(|i| right[i] * cs + back[i] * ss);
            let new = std::array::from_fn(|i| to_side[i] * cu + high[i] * su);
            let high = std::array::from_fn(|i| high[i] * cu - to_side[i] * su);
            c.look([right, high, new]);
        });
    }

    /// About the line of sight, in radians.
    pub fn roll(&mut self, by: f64) {
        self.roll = close(self.roll + by, 0.0);
    }

    /// Slides by a drag, in halves of the view's height, so that what was at `held` stays under the hand.
    pub fn pan(&mut self, held: V3, by: [f64; 2]) {
        let ([right, up, _], all) = (self.axes(), self.half_at(held));
        for i in 0..3 {
            self.target[i] -= (right[i] * by[0] + up[i] * by[1]) * all;
        }
    }

    /// Goes nearer by a share of the way to `held`, 0.87 for each step, and further with steps below zero. That point keeps its
    /// place in the view.
    pub fn zoom(&mut self, held: V3, steps: f64) {
        let was = self.distance;
        self.come(0.87f64.powf(steps));
        self.target = std::array::from_fn(|i| held[i] + (self.target[i] - held[i]) * self.distance / was);
    }

    /// Has its target so many times as far away, as near and as far as a view can look.
    pub fn come(&mut self, times: f64) {
        self.distance = (self.distance * times).clamp(1e-5, 1e8);
    }

    /// Goes ahead without turning, the point it turns about too, in meters along this way.
    pub fn go(&mut self, by: V3) {
        self.target = std::array::from_fn(|i| self.target[i] + by[i]);
    }

    /// Stands where it does and looks at the same, but has its target `distance` ahead.
    pub fn aim(&mut self, distance: f64) {
        if self.flat {
            return; // there the distance says how much is seen
        }
        let (eye, [_, _, back]) = (self.eye(), self.axes());
        self.distance = distance.clamp(1e-5, 1e8);
        self.target = std::array::from_fn(|i| eye[i] - back[i] * self.distance);
    }

    /// The line into the scene through this place in the view (as [`Camera::place`] gives it): a start and a direction.
    pub fn ray(&self, [x, y]: [f64; 2]) -> [V3; 2] {
        let ([right, up, back], eye) = (self.axes(), self.eye());
        let side = |s: f64| std::array::from_fn(|i| (right[i] * x + up[i] * y) * s);
        if self.flat {
            let off: V3 = side(self.half());
            // without perspective, what is behind the eye is seen as well
            return [
                std::array::from_fn(|i| eye[i] + off[i] + back[i] * self.before()),
                back.map(|b| -b),
            ];
        }
        let off: V3 = side(self.spread);
        let to: V3 = std::array::from_fn(|i| off[i] - back[i]);
        let long = dot(to, to).sqrt();
        [eye, to.map(|x| x / long)]
    }

    /// Without perspective: how far behind the eye what is seen begins, in meters.
    pub fn before(&self) -> f64 {
        (self.distance * 20.0).max(100.0)
    }

    /// The point `far` ahead of the eye that is seen at this place in the view.
    pub fn point(&self, [x, y]: [f64; 2], far: f64) -> V3 {
        let half = if self.flat { self.half() } else { far * self.spread };
        let (eye, off) = (self.eye(), mix(self.axes(), [x * half, y * half, -far]));
        std::array::from_fn(|i| eye[i] + off[i])
    }

    /// Puts a box in the middle of `room`, a part of the view: its middle and its half sizes, as [`Camera::place`] counts.
    pub fn frame(&mut self, low: V3, high: V3, room: [[f64; 2]; 2]) {
        self.target = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
        let size = (0..3).map(|i| (high[i] - low[i]).powi(2)).sum::<f64>().sqrt();
        let [middle, half] = room;
        let least = half[0].min(half[1]).clamp(0.05, 1.0);
        // nothing has no size to go by: then as near as one looks at a hand
        let size = if size > 1e-7 { size } else { 0.5 };
        let ball = size / 2.0 * 1.05;
        self.distance = if self.flat {
            ball / least / self.spread
        } else {
            // so that a ball of that size touches the edge, not the plane through its middle
            let angle = (least * self.spread).atan();
            ball / angle.sin()
        };
        let off = mix(self.axes(), [middle[0], middle[1], 0.0]);
        self.target = std::array::from_fn(|i| self.target[i] - off[i] * self.half());
    }

    /// Where a point lies in the view: from -1 to 1 up, and as much times the width's share across. The last is how far.
    pub fn place(&self, at: V3) -> V3 {
        let (axes, eye) = (self.axes(), self.eye());
        let to: V3 = std::array::from_fn(|i| at[i] - eye[i]);
        let far = -dot(axes[2], to);
        let scale = if self.flat {
            self.half()
        } else {
            far.max(1e-9) * self.spread
        };
        [dot(axes[0], to) / scale, dot(axes[1], to) / scale, far]
    }

    /// Between this one and another, for a view that glides there. At 1 it is the other.
    pub fn toward(&self, to: &Camera, part: f64) -> Camera {
        let between = |a: f64, b: f64| a + (b - a) * part;
        let angle = |a: f64, b: f64| between(a, close(b, a));
        if part >= 1.0 {
            return *to;
        }
        Camera {
            target: std::array::from_fn(|i| between(self.target[i], to.target[i])),
            distance: self.distance * (to.distance / self.distance).powf(part),
            turn: angle(self.turn, to.turn),
            tilt: angle(self.tilt, to.tilt),
            roll: angle(self.roll, to.roll),
            spread: between(self.spread, to.spread),
            ..*to
        }
    }

    /// As a scene file keeps it: the old app's saved views, and what that one didn't have.
    pub fn write(&self) -> Map {
        let number = |x: f64| Value::from(x);
        let mut all = Map::default();
        all.set("target", self.target.into());
        all.set("distance", number(self.distance));
        all.set("yaw", number(self.turn + std::f64::consts::PI)); // that one counts from the eye
        all.set("pitch", number(self.tilt));
        all.set("fov", number(2.0 * self.spread.atan()));
        all.set("ortho", self.flat.into());
        all.set("roll", number(self.roll));
        all.set("side", self.side.into());
        all
    }

    /// None when it says nothing a view can stand on.
    pub fn read(all: &Map) -> Option<Camera> {
        let number = |name| all.get(name).and_then(Value::number).filter(|x: &f64| x.is_finite());
        let is = |name| all.get(name) == Some(&Value::Bool(true));
        let target = all.get("target")?.numbers()?;
        let distance = number("distance").filter(|d| (1e-5..=1e8).contains(d))?;
        Some(Camera {
            target: target.iter().all(|x| x.abs() < 1e9).then_some(target)?,
            distance,
            turn: close(number("yaw")? - std::f64::consts::PI, 0.0),
            tilt: close(number("pitch")?, 0.0),
            roll: number("roll").unwrap_or(0.0),
            flat: is("ortho"),
            side: is("side"),
            spread: number("fov").map_or(Camera::FIRST.spread, |f| (f.clamp(0.01, 3.1) / 2.0).tan()),
        })
    }

    /// Whether the picture stands on its head, as after going over the top.
    pub fn upside_down(&self) -> bool {
        self.tilt.abs() > FRAC_PI_2 + 1e-9
    }
}

#[test]
fn what_is_under_the_hand_stays_there() {
    let mut camera = Camera {
        roll: 0.3,
        ..Camera::FIRST
    };
    let held = [0.7, -0.4, 0.9];
    let near = |c: &Camera, at: V3| {
        let is = c.place(held);
        assert!((0..2).all(|i| (is[i] - at[i]).abs() < 1e-9), "{is:?} {at:?}");
    };
    for flat in [false, true] {
        camera.perspective(!flat);
        let at = camera.place(held);
        for by in [[0.4, 0.1], [0.0, 3.0], [-9.0, 1.3]] {
            camera.orbit(held, by);
            near(&camera, at);
            camera.roll_ball(held, by);
            near(&camera, at);
        }
        for steps in [1.0, -7.5, 60.0] {
            camera.zoom(held, steps);
            near(&camera, at);
        }
        camera.pan(held, [0.25, -0.5]);
        near(&camera, [at[0] + 0.25, at[1] - 0.5, 0.0]);
        let back = Camera::read(&camera.write()).unwrap();
        assert!((0..3).all(|i| (back.eye()[i] - camera.eye()[i]).abs() < 1e-9));
        near(&back, camera.place(held));
    }
}
