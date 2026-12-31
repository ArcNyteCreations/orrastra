// SPDX-License-Identifier: GPL-3.0-or-later
//! Where rays meet geometry. It is asked of the geometry itself, not of what is drawn for it, so patches are read from the disk
//! where they have to be: for jobs only.

use orrastra_levels::{Held, Levels, MeshKind, Patch, Spot};
use orrastra_scene::{Matrix, V3, across, minus, volume};

use crate::choose::stretch;
use crate::parts::{MM, enter};
use crate::ray::{Ray, Wide};

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// From the space of a thing to that of the patch that lists a copy of it.
pub(crate) fn copy_place(patch: &Patch, spot: &Spot, thing: &Levels) -> Matrix {
    let spot = spot.map(|row| row.map(f64::from));
    let turn = spot.map(|[x, y, z, _]| [x, y, z]);
    // a spot says where the middle of the thing's first patch stands
    let at = std::array::from_fn(|r| patch.middle[r] + spot[r][3] / MM - dot(turn[r], thing.patches[0].middle));
    Matrix { turn, at }
}

/// The box around a patch, in meters.
fn bounds(patch: &Patch) -> [V3; 2] {
    [patch.low, patch.high].map(|end| std::array::from_fn(|k| patch.middle[k] + f64::from(end[k])))
}

/// The places of one triangle, line or dot, from the patch's middle. The last one stands for those it doesn't have.
fn corners(held: &Held, with: &mut dyn FnMut(MeshKind, [[f32; 3]; 3])) {
    for mesh in held.patch.meshes() {
        let (points, many) = (held.points(&mesh), mesh.kind as usize);
        for one in held.surface(&mesh).chunks_exact(many) {
            with(
                mesh.kind,
                std::array::from_fn(|k| points[one[k.min(many - 1)] as usize].at),
            );
        }
    }
}

/// Where a ray meets something.
pub(crate) struct Met {
    /// How far along the ray.
    pub far: f64,
    /// The copies it is in, from the outside in: of which thing, and where that stands in what holds it.
    pub copies: Vec<(usize, Matrix)>,
}

/// Where a ray meets something first, whose way is 1 long. `slack` is how far beside it a line or a dot is still met: so
/// far where it starts, and so much more for each length along it.
pub(crate) fn hit(levels: &Levels, from: V3, way: V3, slack: [f64; 2]) -> Option<Met> {
    let (mut best, mut copies) = (f64::INFINITY, vec![]);
    let first = enter(from, way, slack, bounds(levels.patches.first()?))?;
    let mut next = vec![(first, 0)];
    while let Some((far, i)) = next.pop() {
        if far >= best {
            continue;
        }
        let patch = &levels.patches[i];
        let (finer, begin) = (patch.finer(), next.len());
        if !finer.is_empty() {
            next.extend(finer.filter_map(|i| Some((enter(from, way, slack, bounds(&levels.patches[i]))?, i))));
            next[begin..].sort_by(|a, b| b.0.total_cmp(&a.0)); // the nearest is looked at first
            continue;
        }
        let Ok(held) = levels.read(i) else { continue };
        if patch.copies == 0 {
            // from close by, where numbers are finer, but not on it: what lies in its sides would be behind the ray
            let long = dot(patch.high.map(f64::from), patch.high.map(f64::from)).sqrt();
            let start = (far * (1.0 - 1e-6) - 1e-3 * long).max(0.0);
            let ray = Ray {
                from: std::array::from_fn(|k| (from[k] + way[k] * start - patch.middle[k]) as f32),
                way: way.map(|x| x as f32),
                near: (slack[0] + slack[1] * start) as f32,
                grow: slack[1] as f32,
            };
            corners(&held, &mut |kind, [a, b, c]| {
                let far = match kind {
                    MeshKind::Triangles => ray.through(a, b, c),
                    _ => ray.passes(a, b),
                };
                if let Some(far) = far.map(|far| start + f64::from(far)).filter(|far| *far < best) {
                    best = far;
                    copies.clear();
                }
            });
            continue;
        }
        let mut near = vec![];
        for group in held.groups() {
            let of = group.thing as usize;
            let thing = &*levels.things[of];
            let Some(whole) = thing.bounds() else { continue };
            for spot in &held.spots()[group.first as usize..][..group.many as usize] {
                let place = copy_place(patch, spot, thing);
                let Some(back) = place.back() else { continue };
                let (own, own_way) = (back.point(from), back.way(way));
                let long = dot(own_way, own_way).sqrt();
                let own_way = own_way.map(|x| x / long);
                let slack = [slack[0] * long, slack[1]];
                if let Some(far) = enter(own, own_way, slack, whole) {
                    near.push((far / long, (of, place), own, own_way, slack, long));
                }
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (far, copy, own, own_way, slack, long) in near {
            if far >= best {
                break;
            }
            let met = hit(&levels.things[copy.0], own, own_way, slack);
            if let Some(met) = met.filter(|met| met.far / long < best) {
                best = met.far / long;
                copies = [copy].into_iter().chain(met.copies).collect();
            }
        }
    }
    best.is_finite().then_some(Met { far: best, copies })
}

/// A triangle, a line or a dot of geometry. The last point stands for those it doesn't have.
#[derive(Clone, Copy, Debug)]
pub struct Facet {
    pub ends: [V3; 3],
    pub kind: MeshKind,
}

/// So many facets near one ray are enough: more are smaller than anyone can see.
const MOST_FACETS: usize = 4000;

/// What lies around a ray, as [`hit`] has it. `out` is the way from this space to where the facets are wanted.
pub(crate) fn facets(levels: &Levels, out: &Matrix, from: V3, way: V3, slack: [f64; 2], all: &mut Vec<Facet>) {
    let mut next: Vec<usize> = (0..levels.patches.len().min(1)).collect();
    while let Some(i) = next.pop() {
        let patch = &levels.patches[i];
        if all.len() >= MOST_FACETS || enter(from, way, slack, bounds(patch)).is_none() {
            continue;
        }
        if !patch.finer().is_empty() {
            next.extend(patch.finer());
            continue;
        }
        let Ok(held) = levels.read(i) else { continue };
        if patch.copies == 0 {
            let ray = Ray {
                from: std::array::from_fn(|k| (from[k] - patch.middle[k]) as f32),
                way: way.map(|x| x as f32),
                near: slack[0] as f32,
                grow: slack[1] as f32,
            };
            corners(&held, &mut |kind, ends| {
                let [a, b, c] = ends;
                let near = match kind {
                    MeshKind::Triangles => {
                        ray.through(a, b, c).is_some()
                            || [[a, b], [b, c], [c, a]]
                                .iter()
                                .any(|[a, b]| ray.passes(*a, *b).is_some())
                    }
                    _ => ray.passes(a, b).is_some(),
                };
                if near && all.len() < MOST_FACETS {
                    let place = |p: [f32; 3]| out.point(std::array::from_fn(|k| patch.middle[k] + f64::from(p[k])));
                    let ends = ends.map(place);
                    all.push(Facet { ends, kind });
                }
            });
            continue;
        }
        for group in held.groups() {
            let thing = &*levels.things[group.thing as usize];
            let Some(whole) = thing.bounds() else { continue };
            for spot in &held.spots()[group.first as usize..][..group.many as usize] {
                let there = copy_place(patch, spot, thing);
                let Some(back) = there.back() else { continue };
                let (own, own_way) = (back.point(from), back.way(way));
                let long = dot(own_way, own_way).sqrt();
                let own_way = own_way.map(|x| x / long);
                let slack = [slack[0] * long, slack[1]];
                if enter(own, own_way, slack, whole).is_some() {
                    facets(thing, &out.of(&there), own, own_way, slack, all);
                }
            }
        }
    }
}

/// Whether some of it is in a wide ray from `from`, when it stands at `place`.
pub(crate) fn is_near(levels: &Levels, place: &Matrix, from: V3, ray: &Wide) -> bool {
    let much = stretch(&place.turn);
    // by the ball around it
    let may = |[low, high]: [V3; 2]| {
        let middle = place.point(std::array::from_fn(|k| (low[k] + high[k]) / 2.0));
        let half: V3 = std::array::from_fn(|k| (high[k] - low[k]) / 2.0);
        let to: V3 = std::array::from_fn(|k| middle[k] - from[k]);
        let round = dot(half, half).sqrt() * much * 1.0001;
        let slack = 1e-6 * (1.0 + dot(to, to).sqrt()) + round * (1.0 + f64::from(ray.wide[1]));
        f64::from(ray.outside(to.map(|x| x as f32))) <= slack
    };
    let mut next: Vec<usize> = (0..levels.patches.len().min(1)).collect();
    while let Some(i) = next.pop() {
        let patch = &levels.patches[i];
        if !may(bounds(patch)) {
            continue;
        }
        if !patch.finer().is_empty() {
            next.extend(patch.finer());
            continue;
        }
        let Ok(held) = levels.read(i) else { continue };
        let mut found = false;
        let middle: V3 = std::array::from_fn(|k| place.point(patch.middle)[k] - from[k]);
        let there = |p: [f32; 3]| -> [f32; 3] {
            let p = place.way(p.map(f64::from));
            std::array::from_fn(|k| (middle[k] + p[k]) as f32)
        };
        let thin = Ray {
            from: [0.0; 3],
            way: ray.way,
            near: 0.0,
            grow: 0.0,
        };
        corners(&held, &mut |kind, ends| {
            // the mesh of a patch with copies only stands for them
            if found || patch.copies > 0 {
                return;
            }
            let [a, b, c] = ends.map(there);
            let is_solid = kind == MeshKind::Triangles;
            let sides = [[a, b], [b, c], [c, a]];
            found = is_solid && thin.through(a, b, c).is_some()
                || sides
                    .into_iter()
                    .take(if is_solid { 3 } else { 1 })
                    .any(|ends| ray.reaches(ends));
        });
        for group in held.groups() {
            let thing = &*levels.things[group.thing as usize];
            let mut spots = held.spots()[group.first as usize..][..group.many as usize].iter();
            found = found
                || spots.any(|spot| {
                    let inner = place.of(&copy_place(patch, spot, thing));
                    // one that is flat is not there
                    inner.back().is_some() && is_near(thing, &inner, from, ray)
                });
        }
        if found {
            return true;
        }
    }
    false
}

/// The spot of geometry that comes first along Z, see [`least`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Least {
    pub at: V3,
    /// Which way its triangle faces, not of length 1. None for lines and dots.
    pub faces: Option<V3>,
}

/// What of a triangle, a line or a dot is in a square of X and Y and from `start` on along Z: the first of it. `ends` are its points.
fn first_of(ends: &[V3], square: &[[f64; 2]; 2], start: f64) -> Option<V3> {
    let mut left: Vec<V3> = ends.to_vec();
    let sides = [
        (0, 1.0, square[0][0]),
        (0, -1.0, square[1][0]),
        (1, 1.0, square[0][1]),
        (1, -1.0, square[1][1]),
        (2, 1.0, start),
    ];
    for (axis, sign, limit) in sides {
        let over = |p: &V3| (p[axis] - limit) * sign;
        if left.iter().all(|p| over(p) >= 0.0) {
            continue;
        }
        let mut cut = Vec::with_capacity(left.len() + 1);
        for (i, b) in left.iter().enumerate() {
            let a = &left[(i + left.len() - 1) % left.len()];
            let (from, to) = (over(a), over(b));
            if (from < 0.0) != (to < 0.0) {
                let part = from / (from - to);
                let mut on: V3 = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * part);
                on[axis] = limit;
                cut.push(on);
            }
            if to >= 0.0 {
                cut.push(*b);
            }
        }
        left = cut;
    }
    left.into_iter().min_by(|a, b| a[2].total_cmp(&b[2]))
}

/// What of geometry comes first along Z over a square of X and Y, to the last digit. `place` is the way from its space to that of the
/// square. What faces the one who comes counts from the first of `starts` on, all else from the second.
pub(crate) fn least(
    levels: &Levels,
    place: &Matrix,
    square: &[[f64; 2]; 2],
    starts: [f64; 2],
    best: &mut Option<Least>,
) {
    let flips = volume(&place.turn) < 0.0;
    let past = |z: f64, best: &Option<Least>| best.is_some_and(|b| z >= b.at[2]);
    // where a box begins, if some of it may be over the square
    let begins = |[low, high]: [V3; 2], place: &Matrix| {
        let middle = place.point(std::array::from_fn(|k| (low[k] + high[k]) / 2.0));
        let half: V3 = std::array::from_fn(|r| {
            let turn = place.turn[r];
            let sum: f64 = (0..3).map(|k| (turn[k] * (high[k] - low[k])).abs()).sum();
            sum / 2.0 * (1.0 + 1e-9) + 1e-9
        });
        let over = (0..2).all(|k| middle[k] + half[k] >= square[0][k] && middle[k] - half[k] <= square[1][k]);
        (over && middle[2] + half[2] >= starts[0]).then(|| middle[2] - half[2])
    };
    let Some(first) = levels.patches.first().and_then(|p| begins(bounds(p), place)) else {
        return;
    };
    let mut next = vec![(first, 0)];
    while let Some((z, i)) = next.pop() {
        if past(z, best) {
            continue;
        }
        let patch = &levels.patches[i];
        let (finer, begin) = (patch.finer(), next.len());
        if !finer.is_empty() {
            next.extend(finer.filter_map(|i| Some((begins(bounds(&levels.patches[i]), place)?, i))));
            next[begin..].sort_by(|a, b| b.0.total_cmp(&a.0)); // the first is looked at first
            continue;
        }
        let Ok(held) = levels.read(i) else { continue };
        if patch.copies == 0 {
            corners(&held, &mut |kind, ends| {
                let ends = ends.map(|p| place.point(std::array::from_fn(|k| patch.middle[k] + f64::from(p[k]))));
                let [a, b, c] = ends;
                let faces = (kind == MeshKind::Triangles).then(|| {
                    let faces = across(minus(b, a), minus(c, a));
                    if flips { faces.map(|x| -x) } else { faces }
                });
                let start = starts[usize::from(faces.is_none_or(|n| n[2] >= 0.0))];
                if let Some(at) = first_of(&ends[..kind as usize], square, start).filter(|at| !past(at[2], best)) {
                    *best = Some(Least { at, faces });
                }
            });
            continue;
        }
        let mut near = vec![];
        for group in held.groups() {
            let thing = &*levels.things[group.thing as usize];
            let Some(whole) = thing.bounds() else { continue };
            for spot in &held.spots()[group.first as usize..][..group.many as usize] {
                let there = place.of(&copy_place(patch, spot, thing));
                near.extend(begins(whole, &there).map(|z| (z, thing, there)));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (z, thing, there) in near {
            if past(z, best) {
                break;
            }
            least(thing, &there, square, starts, best);
        }
    }
}
