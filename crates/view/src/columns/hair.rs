// SPDX-License-Identifier: GPL-3.0-or-later
//! What a strand says of itself to a material, corner by corner: where along it a place is, how long it is, and which way it goes.

use orrastra_geometry::vector::{Vector as V3, cross, dot, less, plus, unit};
use orrastra_geometry::{Held, mixed_id};

/// 1 on a strand.
const STRAND: &str = "sh_strand";
/// From 0 at its root to 1 at its tip.
const INTERCEPT: &str = "sh_strand_intercept";
/// In meters.
const LENGTH: &str = "sh_strand_length";
/// From skin to skin, in meters.
const THICKNESS: &str = "sh_strand_thickness";
/// A number from 0 to 1 for each of them.
const RANDOM: &str = "sh_strand_random";
const TANGENT: &str = "sh_strand_tangent";
/// Square to it, and turned as little as can be from one point to the next.
const NORMAL: &str = "sh_strand_normal";

pub(super) const ALL: [&str; 7] = [STRAND, INTERCEPT, LENGTH, THICKNESS, RANDOM, TANGENT, NORMAL];
/// They turn with the thing.
pub(super) const WAYS: [&str; 2] = [TANGENT, NORMAL];

/// One of them for each corner, 0 where there is no strand. `wide`: the radius at a point, in meters.
pub(super) fn worked_out(name: &str, held: &Held, wide: impl Fn(usize) -> f32) -> Vec<[f32; 3]> {
    let mut all = vec![[0.0; 3]; held.point.len()];
    for i in (0..held.faces()).filter(|i| !held.closed[*i]) {
        let to = &mut all[held.face(i)];
        let points = held.points(i);
        let at: Vec<V3> = points.iter().map(|p| held.place[*p]).collect();
        let three = |x: V3| x.map(|x| x as f32);
        match name {
            STRAND => to.fill([1.0; 3]),
            RANDOM => to.fill([(mixed_id(i as i64, 11) as u64 >> 40) as f32 / (1u32 << 24) as f32; 3]),
            THICKNESS => to.iter_mut().zip(points).for_each(|(to, p)| *to = [2.0 * wide(*p); 3]),
            INTERCEPT | LENGTH => {
                let mut far = vec![0.0];
                for two in at.windows(2) {
                    let step = less(two[1], two[0]);
                    far.push(far[far.len() - 1] + dot(step, step).sqrt());
                }
                let long = far[far.len() - 1];
                let of = |far: f64| if name == LENGTH { long } else { far / long.max(1e-30) };
                to.iter_mut().zip(far).for_each(|(to, far)| *to = [of(far) as f32; 3]);
            }
            TANGENT => to.iter_mut().zip(tangents(&at)).for_each(|(to, t)| *to = three(t)),
            _ => to
                .iter_mut()
                .zip(normals(&tangents(&at)))
                .for_each(|(to, n)| *to = three(n)),
        }
    }
    all
}

fn tangents(at: &[V3]) -> Vec<V3> {
    let way = |k: usize| less(at[(k + 1).min(at.len() - 1)], at[k.saturating_sub(1)]);
    (0..at.len()).map(|k| unit(way(k), [0.0, 0.0, 1.0])).collect()
}

/// As Blender's curves have them while nobody turned them: Minimum Twist.
fn normals(tangents: &[V3]) -> Vec<V3> {
    let mut all: Vec<V3> = Vec::with_capacity(tangents.len());
    for (k, t) in tangents.iter().enumerate() {
        let start = || unit([t[1], -t[0], 0.0], [1.0, 0.0, 0.0]);
        let now = match k {
            0 => start(),
            _ => {
                // turned as the strand is from there to here
                let (from, n) = (tangents[k - 1], all[k - 1]);
                let axis = cross(from, *t);
                let cos = dot(from, *t);
                let turned = match cos > -0.999_999 {
                    true => plus(
                        plus(n.map(|x| x * cos), cross(axis, n), 1.0),
                        axis,
                        dot(axis, n) / (1.0 + cos),
                    ),
                    false => n,
                };
                // what the numbers lose on a long way must not add up
                unit(plus(turned, *t, -dot(turned, *t)), start())
            }
        };
        all.push(now);
    }
    all
}
