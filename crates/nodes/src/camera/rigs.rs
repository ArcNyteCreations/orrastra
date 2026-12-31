// SPDX-License-Identifier: GPL-3.0-or-later
//! How a camera moves on its rig, in its operator's hands and near a blow. Everything here takes a whole shot, one entry a frame,
//! and a frame hangs on those before it and never on later ones, so a longer shot leaves its start as it was.

use std::f64::consts::{PI, TAU};

use orrastra_geometry::random::Random;
use orrastra_geometry::vector::{Vector, cross, dot, less, long, plus, times};

/// Steps of a spring in one frame.
const STEPS: usize = 8;

/// Right, up and back, as the camera is turned in the world.
pub type Axes = [Vector; 3];

pub fn unit(v: Vector) -> Vector {
    times(v, 1.0 / long(v).max(1e-12))
}

pub fn eased(share: f64, how: &str) -> f64 {
    let x = share.clamp(0.0, 1.0);
    match how {
        "linear" => x,
        "ease in" => x * x,
        "ease out" => 1.0 - (1.0 - x) * (1.0 - x),
        _ => x * x * (3.0 - 2.0 * x),
    }
}

/// A damped spring's exact step over `h` seconds: how far it is from where it rests, and how fast it goes, become
/// `a e + b u` and `c e + d u`.
fn spring_step(pace: f64, damping: f64, h: f64) -> [f64; 4] {
    if damping > 0.9999 {
        let q = (-pace * h).exp();
        return [q * (1.0 + pace * h), q * h, -q * pace * pace * h, q * (1.0 - pace * h)];
    }
    let swing = pace * (1.0 - damping * damping).sqrt();
    let (q, c, s) = ((-damping * pace * h).exp(), (swing * h).cos(), (swing * h).sin());
    let k = damping * pace / swing;
    [
        q * (c + k * s),
        q * s / swing,
        -q * pace * pace / swing * s,
        q * (c - k * s),
    ]
}

/// Goes after `goal` like a weight on a spring that takes about `seconds` to catch up. With a damping of 1 it arrives without passing,
/// with less it swings past. Each step is the exact answer for a goal that moves evenly, so no setting makes it fly off.
pub fn sprung<const N: usize>(goal: &[[f64; N]], seconds: &[f64], damping: &[f64], fps: f64) -> Vec<[f64; N]> {
    let (mut at, mut speed) = (goal[0], [0.0; N]);
    let mut all = vec![at];
    for i in 1..goal.len() {
        let (from, to) = (goal[i - 1], goal[i]);
        let rate: [f64; N] = std::array::from_fn(|k| (to[k] - from[k]) * fps);
        if seconds[i] <= 1e-6 {
            (at, speed) = (to, rate);
            all.push(at);
            continue;
        }
        let (pace, damping) = (4.0 / seconds[i], damping[i].clamp(0.05, 1.0));
        let [a, b, c, d] = spring_step(pace, damping, 1.0 / (fps * STEPS as f64));
        for k in 0..N {
            let lag = 2.0 * damping / pace * rate[k]; // behind a goal that moves evenly by so much, in the long run
            let goal = |step: usize| from[k] + (to[k] - from[k]) * (step as f64 / STEPS as f64) - lag;
            for step in 1..=STEPS {
                let (e, u) = (at[k] - goal(step - 1), speed[k] - rate[k]);
                at[k] = goal(step) + a * e + b * u;
                speed[k] = rate[k] + c * e + d * u;
            }
        }
        all.push(at);
    }
    all
}

/// The same as it was some seconds ago, or at the start before that.
pub fn later<const N: usize>(all: &[[f64; N]], seconds: &[f64], fps: f64) -> Vec<[f64; N]> {
    let one = |(i, seconds): (usize, &f64)| {
        let at = (i as f64 - seconds * fps).max(0.0);
        let (a, t) = (at.floor() as usize, at.fract());
        let b = (a + 1).min(all.len() - 1);
        std::array::from_fn(|k| (1.0 - t) * all[a][k] + t * all[b][k])
    };
    seconds.iter().enumerate().map(one).collect()
}

/// How a camera at `eye` is turned that looks at `target`, level and then rolled by so many radians. Straight up or down it keeps the
/// side it had.
pub fn looking(eye: &[Vector], target: &[Vector], roll: &[f64]) -> Vec<Axes> {
    let mut side = [1.0, 0.0, 0.0];
    let mut one = |i: usize| {
        let back = unit(less(eye[i], target[i]));
        let right = cross([0.0, 0.0, 1.0], back);
        if long(right) >= 1e-5 {
            side = unit(right);
        }
        let (right, up) = (side, cross(back, side));
        let (s, c) = roll[i].sin_cos();
        [plus(times(right, c), up, s), plus(times(up, c), right, -s), back]
    };
    (0..eye.len()).map(&mut one).collect()
}

/// Turned further by these angles about its own axes, in radians: X first.
pub fn turned_by(axes: &Axes, [x, y, z]: Vector) -> Axes {
    let ([sx, cx], [sy, cy], [sz, cz]) = ([x.sin(), x.cos()], [y.sin(), y.cos()], [z.sin(), z.cos()]);
    let columns = [
        [cy * cz, cy * sz, -sy],
        [sx * sy * cz - cx * sz, sx * sy * sz + cx * cz, sx * cy],
        [cx * sy * cz + sx * sz, cx * sy * sz - sx * cz, cx * cy],
    ];
    columns.map(|by| from_own(axes, by))
}

/// A way along the camera's own axes, in the world.
pub fn from_own(axes: &Axes, by: Vector) -> Vector {
    std::array::from_fn(|k| axes[0][k] * by[0] + axes[1][k] * by[1] + axes[2][k] * by[2])
}

pub fn about_z(v: Vector, angle: f64) -> Vector {
    let (s, c) = angle.sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]]
}

/// Without jumps of a whole turn from one angle to the next.
pub fn unwrapped(angles: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut all: Vec<f64> = vec![];
    let mut before = 0.0;
    for angle in angles {
        let next = all.last().map_or(angle, |last| {
            let step: f64 = angle - before;
            let short = (step + PI).rem_euclid(TAU) - PI;
            last + if short == -PI && step > 0.0 { PI } else { short }
        });
        all.push(next);
        before = angle;
    }
    all
}

/// A person behind the camera, by frame.
pub struct Operator {
    /// Seconds until a move is seen.
    pub delay: Vec<f64>,
    /// Seconds to catch up.
    pub speed: Vec<f64>,
    pub overshoot: Vec<f64>,
    /// Where in the picture it is kept: -1 to 1, right and up.
    pub at: Vec<[f64; 2]>,
    /// How far it may wander before the operator moves, as a share of half the picture.
    pub dead: Vec<f64>,
    /// Seconds of room in front of what moves.
    pub lead: Vec<f64>,
    pub amount: Vec<f64>,
}

impl Operator {
    /// Where the camera looks when this operator keeps `seen` in the picture. `aim` is where it would look without one, `angle` how
    /// much it sees from bottom to top, in radians.
    pub fn follow(
        &self,
        eye: &[Vector],
        aim: &[Vector],
        seen: &[Vector],
        angle: &[f64],
        aspect: f64,
        fps: f64,
    ) -> Vec<Vector> {
        let many = eye.len();
        let each = |one: &dyn Fn(usize) -> Vector| (0..many).map(one).collect::<Vec<_>>();
        let pace = each(&|i| match i {
            0 => [0.0; 3],
            _ => times(less(seen[i], seen[i - 1]), fps),
        });
        let pace = sprung(&pace, &vec![0.4; many], &vec![1.0; many], fps);
        let before = later(seen, &self.delay, fps);
        let want = each(&|i| plus(before[i], pace[i], self.lead[i]));
        let way = each(&|i| unit(less(want[i], eye[i])));
        let there = each(&|i| plus(eye[i], way[i], 1.0));
        let axes = looking(eye, &there, &vec![0.0; many]);
        let half: Vec<f64> = angle.iter().map(|a| (0.5 * a).tan()).collect();
        // turned away from it, so that it sits where it is wanted
        let goal = each(&|i| {
            let [x, y] = self.at[i];
            let way = plus(way[i], axes[i][0], -x * half[i] * aspect);
            unit(plus(way, axes[i][1], -y * half[i]))
        });
        let mut held = goal[0];
        let held = each_from(&goal, |i, goal| {
            let far = dot(held, goal).clamp(-1.0, 1.0).acos();
            let dead = self.dead[i] * half[i].atan();
            held = if i == 0 || dead <= 0.0 || far < 1e-9 {
                goal
            } else {
                unit(plus(held, less(goal, held), (1.0 - dead / far).max(0.0)))
            };
            held
        });
        // the spring turns and tilts, so that a pan stays level and one past the back goes on
        let turn = unwrapped(held.iter().map(|v| v[1].atan2(v[0])));
        let angles = turn
            .iter()
            .zip(&held)
            .map(|(turn, v)| [*turn, v[2].clamp(-1.0, 1.0).asin()]);
        let damping: Vec<f64> = self.overshoot.iter().map(|o| 1.0 - 0.8 * o).collect();
        let angles = sprung(&angles.collect::<Vec<_>>(), &self.speed, &damping, fps);
        each(&|i| {
            let [turn, tilt] = [angles[i][0], angles[i][1].clamp(-1.57, 1.57)];
            let look = [turn.cos() * tilt.cos(), turn.sin() * tilt.cos(), tilt.sin()];
            let first = unit(less(aim[i], eye[i]));
            let look = unit(plus(first, less(look, first), self.amount[i]));
            plus(eye[i], look, long(less(want[i], eye[i])))
        })
    }
}

fn each_from(all: &[Vector], mut how: impl FnMut(usize, Vector) -> Vector) -> Vec<Vector> {
    all.iter().enumerate().map(|(i, v)| how(i, *v)).collect()
}

/// By what a person picks: which recording, where it starts among all of them, and how many rows it has.
const SHAKES: [(&str, usize, usize); 9] = [
    ("car", 126, 160),
    ("handheld_gentle", 1424, 161),
    ("handheld_restless", 1585, 400),
    ("handheld_still", 286, 438),
    ("rough_road", 0, 126),
    ("running", 1095, 64),
    ("searching", 724, 371),
    ("spaceship", 1159, 143),
    ("walking", 1302, 122),
];

static RECORDED: &[u8] = include_bytes!("../../../../assets/shakes/shakes.bin");
const ROWS_A_SECOND: f64 = 24.0;

/// Meters along the camera's X, Y and Z, then radians about them.
pub type Jolt = [f64; 6];

fn recorded(row: usize) -> Jolt {
    std::array::from_fn(|k| {
        let at = (row * 6 + k) * 4;
        let four: [u8; 4] = RECORDED[at..at + 4].try_into().expect("four bytes");
        f64::from(f32::from_le_bytes(four))
    })
}

/// A recorded shake after so many seconds of its own time. Past its end it goes on from another place in it, mixed over a second, so a
/// long shot never repeats itself.
pub fn shake(kind: &str, seconds: f64, seed: u64) -> Jolt {
    let found = SHAKES.iter().find(|(name, ..)| *name == kind);
    let (_, first, rows) = found.expect("one of the kinds of Camera Shake");
    // a smooth line through the rows, which go round
    let at = |time: f64| -> Jolt {
        let (i, t) = (time.floor() as i64, time - time.floor());
        let row = |k: i64| recorded(first + (i + k).rem_euclid(*rows as i64) as usize);
        let [a, b, c, d] = [row(-1), row(0), row(1), row(2)];
        std::array::from_fn(|k| {
            let (a, b, c, d) = (a[k], b[k], c[k], d[k]);
            b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        })
    };
    let rows = *rows as f64;
    let begins = |turn: i64| match (turn, seed) {
        (0, 0) => 0.0,
        _ => rows * Random::new(&[seed, (turn + 1_000_000) as u64]).number(),
    };
    let (time, mix) = (seconds * ROWS_A_SECOND, ROWS_A_SECOND);
    let once = rows - mix;
    let turn = (time / once).floor();
    let into = time - turn * once;
    let now = at(begins(turn as i64) + into);
    if turn < 1.0 || into >= mix {
        return now;
    }
    let old = at(begins(turn as i64 - 1) + into + once);
    let share = eased(into / mix, "smooth");
    std::array::from_fn(|k| old[k] + (now[k] - old[k]) * share)
}

/// How a camera answers a blow of size 1: a jolt that rings down. Three tones for each way it can move, so no two blows look alike.
pub struct Thump {
    tones: [([f64; 6], [f64; 6], f64); 3],
}

impl Thump {
    pub fn new(seed: &[u64]) -> Thump {
        let mut random = Random::new(seed);
        let tones = [(4.0, 0.6, 0.35), (9.0, 0.3, 0.2), (17.0, 0.15, 0.1)].map(|(pitch, share, fades)| {
            let pitch = random.numbers::<6>().map(|x| pitch * (0.85 + (1.15 - 0.85) * x));
            let ways: [f64; 6] = std::array::from_fn(|_| [-1.0, 1.0][random.whole(2) as usize]);
            let strong = random.numbers::<6>();
            let strong = std::array::from_fn(|k| share * ways[k] * (0.5 + 0.5 * strong[k]));
            (pitch, strong, fades)
        });
        Thump { tones }
    }

    /// So many seconds after the blow.
    pub fn at(&self, seconds: f64) -> Jolt {
        const FAR: Jolt = [0.01, 0.015, 0.008, 0.012, 0.009, 0.006];
        std::array::from_fn(|k| {
            let tones = self.tones.iter();
            let all = tones
                .map(|(pitch, strong, fades)| strong[k] * (TAU * pitch[k] * seconds).sin() * (-seconds / fades).exp());
            FAR[k] * all.sum::<f64>()
        })
    }
}
