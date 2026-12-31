// SPDX-License-Identifier: GPL-3.0-or-later
//! What rays meet in the made-up subjects, worked out another way: every solid there is a block or a round hole, and a ray is inside of
//! one along a single stretch.

use orrastra_field::Packed;
use orrastra_render::{Given, Kind, Projection, Subject, View};

type P = [f64; 3];

struct Solid {
    /// To its own space, where it is one of two simple things around the middle.
    axes: [P; 3],
    at: P,
    round: bool,
    half: [f64; 2],
    ends: [f64; 2],
    cut: bool,
}

pub struct Exact {
    /// By form.
    solids: Vec<Vec<Solid>>,
    things: Vec<(usize, [P; 3], P, u32)>,
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Exact {
    pub fn of(subject: &Subject) -> Exact {
        let solids = subject.forms.iter().map(|form| {
            let Kind::Recipe { steps, many, .. } = &form.kind else {
                panic!("only recipes")
            };
            let steps = &steps[..*many as usize];
            let one = |s: &Packed| {
                let bits = s[0][3].to_bits();
                let v = |r: usize| [s[r][0], s[r][1], s[r][2]].map(f64::from);
                assert!(bits & 0xff < 2, "only blocks and round holes");
                Solid {
                    at: v(0),
                    axes: [v(1), v(2), v(3)],
                    round: bits & 0xff == 1,
                    half: [s[1][3], s[2][3]].map(f64::from),
                    ends: [s[4][0], s[4][1]].map(f64::from),
                    cut: bits & 0x100 != 0,
                }
            };
            steps.iter().map(one).collect()
        });
        let things = subject.things.iter().map(|t| {
            let turn = t.place.map(|r| [r[0], r[1], r[2]]);
            (t.form as usize, turn, t.place.map(|r| r[3]), t.id)
        });
        Exact {
            solids: solids.collect(),
            things: things.collect(),
        }
    }

    /// Every stretch of this ray that is inside of a thing, and which.
    fn meet(&self, from: P, way: P) -> Vec<([f64; 2], u32)> {
        let mut all = vec![];
        for (form, turn, at, id) in &self.things {
            // they are only turned and sized alike each way, so the way back is the turned rows, sized back twice
            let size = dot(
                [turn[0][0], turn[1][0], turn[2][0]],
                [turn[0][0], turn[1][0], turn[2][0]],
            );
            let back = |v: P| -> P { std::array::from_fn(|c| (0..3).map(|r| turn[r][c] * v[r]).sum::<f64>() / size) };
            let (from, way) = (back(std::array::from_fn(|k| from[k] - at[k])), back(way));
            let mut inside: Vec<[f64; 2]> = vec![];
            for solid in &self.solids[*form] {
                let Some([a, b]) = solid.stretch(from, way) else {
                    if inside.is_empty() { break } else { continue } // the first is the block that all others cut
                };
                if solid.cut {
                    inside = inside
                        .iter()
                        .flat_map(|&[s, e]| [[s, e.min(a)], [s.max(b), e]])
                        .filter(|[s, e]| s < e)
                        .collect();
                } else {
                    // solids that overlap are one, with no way out between them
                    let (over, mut apart): (Vec<[f64; 2]>, Vec<_>) =
                        inside.iter().copied().partition(|s| s[0] <= b && a <= s[1]);
                    apart.push(over.iter().fold([a, b], |o, s| [o[0].min(s[0]), o[1].max(s[1])]));
                    inside = apart;
                }
            }
            all.extend(
                inside
                    .into_iter()
                    .filter(|s| s[1] > 0.0)
                    .map(|[s, e]| ([s.max(0.0), e], *id)),
            );
        }
        all
    }

    /// The pixels whose first sample is not what is there. A hit is right to a tenth of a pixel or a thousandth of a form's unit, so what
    /// a ray a little beside this one meets is right too, and all between two of them.
    pub fn wrong(&self, view: &View, size: [u32; 2], given: &[Given]) -> Vec<String> {
        let mut wrong = vec![];
        for (i, given) in given.iter().enumerate() {
            let pixel = [i as u32 % size[0], i as u32 / size[0]];
            let first_place = first_place(pixel);
            let ray = |dx: f64, dy: f64| {
                let place = std::array::from_fn(|k| first_place[k] + [dx, dy][k]);
                let Some(ray) = view.ray(size, place) else {
                    return vec![]; // the picture shows nothing here
                };
                // so long that how far is how deep
                let long = match view.kind {
                    Projection::Eye { .. } | Projection::Flat { .. } => -1.0 / dot(ray.way, view.axes[2]),
                    _ => 1.0,
                };
                let (near, far) = (ray.near / long, ray.far / long);
                let before = match view.kind {
                    Projection::Flat { before, .. } => before,
                    _ => 0.0,
                };
                let all = self.meet(ray.from, ray.way.map(|x| x * long)).into_iter();
                // where it is met, where it ends and where the ray starts; one that the ray starts inside of is met where it ends
                all.filter(|(s, _)| s[1] > near && s[0] < far)
                    .map(|([a, b], id)| ([if a <= near { b } else { a }, b, near].map(|x| x - before), id))
                    .collect::<Vec<_>>()
            };
            let first = |stretches: &[([f64; 3], u32)]| {
                let near = stretches.iter().min_by(|a, b| a.0[0].total_cmp(&b.0[0]));
                near.map_or((f64::INFINITY, u32::MAX), |s| (s.0[0], s.1))
            };
            let depth = if given.thing == u32::MAX {
                f64::INFINITY
            } else {
                given.depth.into()
            };
            let slack = 1e-3 + 2e-3 * given.depth.abs() as f64;
            let there = first(&ray(0.0, 0.0));
            if there.1 == given.thing && (there.0 == depth || (there.0 - depth).abs() < slack) {
                continue;
            }
            // Beside it: something of this thing has to be right there, and nothing that all of these rays meet may lie before it.
            let (mut touches, mut farthest) = (false, there.0);
            // some of these rays start inside of it and some do not, so its surface is where they start
            let (mut starts_in, mut starts_out) = (None, false);
            for far in [0.04, 0.08, 0.12, 0.2] {
                for k in 0..8 {
                    let (s, c) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
                    let these = ray(far * c, far * s);
                    farthest = farthest.max(first(&these).0);
                    let begins = these.iter().find(|(s, id)| *id == given.thing && s[0] == s[1]);
                    starts_in = starts_in.or(begins.map(|(s, _)| s[2]));
                    starts_out |= begins.is_none();
                    touches |= match given.thing {
                        u32::MAX => these.is_empty(),
                        thing => these
                            .iter()
                            .any(|([a, b, _], id)| *id == thing && a - slack <= depth && depth <= b + slack),
                    };
                }
            }
            touches |= starts_out && starts_in.is_some_and(|start| (start - depth).abs() < slack);
            if !touches || depth > farthest + slack {
                wrong.push(format!(
                    "{pixel:?} has {} at {}, there is {there:?}",
                    given.thing as i32, given.depth
                ));
            }
        }
        wrong
    }
}

impl Solid {
    fn stretch(&self, from: P, way: P) -> Option<[f64; 2]> {
        let d: P = std::array::from_fn(|k| from[k] - self.at[k]);
        let (p, w) = (self.axes.map(|a| dot(a, d)), self.axes.map(|a| dot(a, way)));
        let slab = |k: usize, low: f64, high: f64| {
            if w[k] == 0.0 {
                return if low < p[k] && p[k] < high {
                    [f64::MIN, f64::MAX]
                } else {
                    [1.0, 0.0]
                };
            }
            let (a, b) = ((low - p[k]) / w[k], (high - p[k]) / w[k]);
            [a.min(b), a.max(b)]
        };
        let sides = if self.round {
            let (a, b) = (w[0] * w[0] + w[1] * w[1], p[0] * w[0] + p[1] * w[1]);
            let c = p[0] * p[0] + p[1] * p[1] - self.half[0] * self.half[0];
            let root = b * b - a * c;
            match (a > 0.0, root > 0.0) {
                (true, true) => [(-b - root.sqrt()) / a, (-b + root.sqrt()) / a],
                (false, _) if c < 0.0 => [f64::MIN, f64::MAX],
                _ => return None,
            }
        } else {
            let (x, y) = (
                slab(0, -self.half[0], self.half[0]),
                slab(1, -self.half[1], self.half[1]),
            );
            [x[0].max(y[0]), x[1].min(y[1])]
        };
        let ends = slab(2, self.ends[0], self.ends[1]);
        let both = [sides[0].max(ends[0]), sides[1].min(ends[1])];
        (both[0] < both[1]).then_some(both)
    }
}

/// Where on the picture the first sample of this pixel lies, with seed 0: shaders/random.slang once more.
pub fn first_place(pixel: [u32; 2]) -> [f64; 2] {
    let mix = |mut x: u32| {
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb_352d);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846c_a68b);
        x ^ x >> 16
    };
    let mix2 = |a: u32, b: u32| mix(a ^ b.wrapping_mul(0x9e37_79b9).wrapping_add(0x7f4a_7c15));
    let scramble = |x: u32, seed: u32| {
        let mut x = x.reverse_bits();
        x ^= x.wrapping_mul(0x3d20_adea);
        x = x.wrapping_add(seed);
        x = x.wrapping_mul((seed >> 16) | 1);
        x ^= x.wrapping_mul(0x0552_6c56);
        x ^= x.wrapping_mul(0x53a2_2864);
        x.reverse_bits()
    };
    let purpose = mix2(0, 0);
    let mut curve = 0;
    for bit in 0..16 {
        curve |= (pixel[0] >> bit & 1) << (2 * bit) | (pixel[1] >> bit & 1) << (2 * bit + 1);
    }
    let i = scramble(curve, purpose);
    // the second row of Sobol's numbers, one bit after the other
    let (mut y, mut column) = (0u32, 1u32 << 31);
    for bit in 0..32 {
        if i >> bit & 1 != 0 {
            y ^= column;
        }
        column ^= column >> 1;
    }
    let inside = [
        scramble(i.reverse_bits(), mix2(purpose, 1)),
        scramble(y, mix2(purpose, 2)),
    ];
    std::array::from_fn(|k| f64::from(pixel[k]) + f64::from(inside[k]) / 4_294_967_296.0)
}
