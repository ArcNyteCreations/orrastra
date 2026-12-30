// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the texture code of Cycles (kernel/svm: noise.h, fractal_noise.h, noisetex.h, voronoi.h, gabor.h, brick.h,
// white_noise.h; util/hash.h). SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender
// Foundation; 2013 Inigo Quilez. Licences of those files: BSD-3-Clause (noise.h), MIT (parts of voronoi.h), Apache-2.0.
//! Textures that look the same as Blender's. In one dimension Blender reads W; whoever asks puts that first.

use std::f32::consts::PI;

/// How the layers of noise go together. Blender's names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fractal {
    Fbm,
    Multifractal,
    Hybrid,
    Ridged,
    Hetero,
}

/// What a Voronoi texture measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    F1,
    F2,
    SmoothF1,
}

/// How far two places are from each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    Euclidean,
    Manhattan,
    Chebychev,
    Minkowski,
}

/// The settings of the layers of noise.
#[derive(Clone, Copy)]
pub(crate) struct Layers {
    pub detail: f32,
    pub roughness: f32,
    pub lacunarity: f32,
    pub offset: f32,
    pub gain: f32,
}

fn turned(x: u32, y: u32, by: u32) -> u32 {
    (x ^ y).wrapping_sub(y.rotate_left(by))
}

/// Bob Jenkins' lookup3 of 1 to 4 whole numbers.
fn jenkins(k: &[u32]) -> u32 {
    let start = 0xdead_beef_u32.wrapping_add((k.len() as u32) << 2).wrapping_add(13);
    let of = |i: usize| start.wrapping_add(k.get(i).copied().unwrap_or(0));
    let (mut a, mut b, mut c) = (of(0), of(1), of(2));
    if let [.., last] = k
        && k.len() == 4
    {
        let stir = |x: &mut u32, y: &mut u32, z: u32, by| {
            *x = x.wrapping_sub(*y) ^ y.rotate_left(by);
            *y = y.wrapping_add(z);
        };
        stir(&mut a, &mut c, b, 4);
        stir(&mut b, &mut a, c, 6);
        stir(&mut c, &mut b, a, 8);
        stir(&mut a, &mut c, b, 16);
        stir(&mut b, &mut a, c, 19);
        stir(&mut c, &mut b, a, 4);
        a = a.wrapping_add(*last);
    }
    settled(a, b, c)
}

/// The end of lookup3.
fn settled(mut a: u32, mut b: u32, mut c: u32) -> u32 {
    c = turned(c, b, 14);
    a = turned(a, c, 11);
    b = turned(b, a, 25);
    c = turned(c, b, 16);
    a = turned(a, c, 4);
    b = turned(b, a, 14);
    turned(c, b, 24)
}

/// 0 to 1 from the bits of a number, with `more` stirred in.
pub(crate) fn chance_of(bits: u32, more: u32) -> f32 {
    let start = 0xdead_beef_u32.wrapping_add(4 + 13);
    settled(start.wrapping_add(bits), start.wrapping_add(more), start) as f32 * (1.0 / u32::MAX as f32)
}

/// 0 to 1 from 1 to 4 numbers, by their bits.
pub(crate) fn chance<const N: usize>(x: [f32; N]) -> f32 {
    jenkins(&x.map(f32::to_bits)) as f32 * (1.0 / u32::MAX as f32)
}

pub(crate) fn white(x: &[f32]) -> f32 {
    match *x {
        [a] => chance([a]),
        [a, b] => chance([a, b]),
        [a, b, c] => chance([a, b, c]),
        [a, b, c, d, ..] => chance([a, b, c, d]),
        [] => 0.0,
    }
}

pub(crate) fn white_color(x: &[f32]) -> [f32; 3] {
    match *x {
        [a] => [chance([a]), chance([a, 1.0]), chance([a, 2.0])],
        [a, b] => [chance([a, b]), chance([a, b, 1.0]), chance([a, b, 2.0])],
        [a, b, c] => [chance([a, b, c]), chance([a, b, c, 1.0]), chance([a, b, c, 2.0])],
        [a, b, c, d, ..] => [chance([a, b, c, d]), chance([c, a, d, b]), chance([d, c, b, a])],
        [] => [0.0; 3],
    }
}

/// PCG of whole numbers, as 0 to 1.
fn pcg<const D: usize>(v: [i32; D]) -> [f32; D] {
    let mut x = v.map(|c| c.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    let stir = |x: &mut [i32; D]| {
        let mut add = |to: usize, a: usize, b: i32| x[to] = x[to].wrapping_add(x[a].wrapping_mul(b));
        match D {
            2 => {
                add(0, 1, 1_664_525);
                add(1, 0, 1_664_525);
            }
            3 => {
                for (to, a, b) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
                    x[to] = x[to].wrapping_add(x[a].wrapping_mul(x[b]));
                }
            }
            _ => {
                for (to, a, b) in [(0, 1, 3), (1, 2, 0), (2, 0, 1), (3, 1, 2)] {
                    x[to] = x[to].wrapping_add(x[a].wrapping_mul(x[b]));
                }
            }
        }
    };
    stir(&mut x);
    x = x.map(|c| c ^ (c >> 16));
    stir(&mut x);
    x.map(|c| (c & 0x7fff_ffff) as f32 * (1.0 / 0x7fff_ffff as f32))
}

fn minus(v: f32, on: u32) -> f32 {
    if on != 0 { -v } else { v }
}

fn slope<const D: usize>(h: u32, x: [f32; D]) -> f32 {
    match D {
        1 => minus((1 + (h & 7)) as f32, h & 8) * x[0],
        2 => {
            let h = h & 7;
            let (a, b) = if h < 4 { (x[0], x[1]) } else { (x[1], x[0]) };
            minus(a, h & 1) + minus(2.0 * b, h & 2)
        }
        3 => {
            let h = h & 15;
            let last = if h == 12 || h == 14 { x[0] } else { x[2] };
            let a = if h < 8 { x[0] } else { x[1] };
            let b = if h < 4 { x[1] } else { last };
            minus(a, h & 1) + minus(b, h & 2)
        }
        _ => {
            let h = h & 31;
            let a = if h < 24 { x[0] } else { x[1] };
            let b = if h < 16 { x[1] } else { x[2] };
            let c = if h < 8 { x[2] } else { x[3] };
            minus(a, h & 1) + minus(b, h & 2) + minus(c, h & 4)
        }
    }
}

/// Smooth noise, about -1 to 1.
fn smooth<const D: usize>(p: [f32; D]) -> f32 {
    let p = p.map(|x| x % 100_000.0 + if x.abs() >= 1_000_000.0 { 0.5 } else { 0.0 });
    let low = p.map(f32::floor);
    let cell = low.map(|x| x as i32 as u32);
    let inside: [f32; D] = std::array::from_fn(|d| p[d] - low[d]);
    let mut v = [0f32; 16];
    let mut many = 1 << D;
    for (k, v) in v[..many].iter_mut().enumerate() {
        let hash = jenkins(&std::array::from_fn::<u32, D, _>(|d| {
            cell[d].wrapping_add((k >> d & 1) as u32)
        }));
        *v = slope(
            hash,
            std::array::from_fn::<f32, D, _>(|d| inside[d] - (k >> d & 1) as f32),
        );
    }
    for f in inside {
        let t = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        many /= 2;
        for k in 0..many {
            v[k] = mix(v[2 * k], v[2 * k + 1], t);
        }
    }
    v[0] * [0.25, 0.6616, 0.9820, 0.8344][D - 1] // brings it to -1 to 1
}

fn times<const D: usize>(p: [f32; D], by: f32) -> [f32; D] {
    p.map(|x| x * by)
}

fn fractal<const D: usize>(mut p: [f32; D], kind: Fractal, normalize: bool, by: Layers) -> f32 {
    let Layers {
        roughness,
        lacunarity,
        offset,
        gain,
        ..
    } = by;
    let whole = by.detail.floor();
    let rest = by.detail - whole;
    let last = whole as usize;
    // the layer that counts in part, 0 when there is none
    let part = |p: [f32; D]| if rest != 0.0 { smooth(p) } else { 0.0 };
    match kind {
        Fractal::Fbm => {
            let (mut scale, mut strong, mut most, mut sum) = (1.0, 1.0, 0.0, 0.0);
            for _ in 0..=last {
                sum += smooth(times(p, scale)) * strong;
                most += strong;
                strong *= roughness;
                scale *= lacunarity;
            }
            let shown = |sum: f32, most: f32| if normalize { 0.5 * sum / most + 0.5 } else { sum };
            let full = shown(sum, most);
            if rest == 0.0 {
                return full;
            }
            let more = shown(sum + smooth(times(p, scale)) * strong, most + strong);
            mix(full, more, rest)
        }
        Fractal::Multifractal => {
            let (mut value, mut strong) = (1.0, 1.0);
            for _ in 0..=last {
                value *= strong * smooth(p) + 1.0;
                strong *= roughness;
                p = times(p, lacunarity);
            }
            value * (rest * strong * part(p) + 1.0)
        }
        Fractal::Hetero => {
            let (mut strong, mut value) = (roughness, offset + smooth(p));
            p = times(p, lacunarity);
            for _ in 1..=last {
                value += (smooth(p) + offset) * strong * value;
                strong *= roughness;
                p = times(p, lacunarity);
            }
            value + rest * (part(p) + offset) * strong * value
        }
        Fractal::Hybrid => {
            let (mut strong, mut value, mut weight) = (1.0, 0.0, 1.0f32);
            for _ in 0..=last {
                if weight <= 0.001 {
                    break;
                }
                weight = weight.min(1.0);
                let here = (smooth(p) + offset) * strong;
                value += weight * here;
                weight *= gain * here;
                strong *= roughness;
                p = times(p, lacunarity);
            }
            if rest != 0.0 && weight > 0.001 {
                value += rest * weight.min(1.0) * (smooth(p) + offset) * strong;
            }
            value
        }
        Fractal::Ridged => {
            let ridge = |p| {
                let x = offset - f32::abs(smooth(p));
                x * x
            };
            let mut here = ridge(p);
            let (mut value, mut strong) = (here, roughness);
            for _ in 1..=last {
                p = times(p, lacunarity);
                here = ridge(p) * (here * gain).clamp(0.0, 1.0);
                value += here * strong;
                strong *= roughness;
            }
            value
        }
    }
}

fn moved<const D: usize>(p: [f32; D], seed: usize) -> [f32; D] {
    let seed = seed as f32;
    std::array::from_fn(|k| {
        let by = if D == 1 {
            chance([seed])
        } else {
            chance([seed, k as f32])
        };
        p[k] + (100.0 + by * 100.0) // in this order, for the digits
    })
}

/// Blender's Noise Texture. The red of its color is its value.
pub(crate) fn noise<const D: usize, const N: usize>(
    p: [f32; D],
    kind: Fractal,
    normalize: bool,
    mut by: Layers,
    distortion: f32,
) -> [f32; N] {
    by.detail = by.detail.clamp(0.0, 15.0);
    by.roughness = by.roughness.max(0.0);
    let p = match distortion {
        0.0 => p,
        much => std::array::from_fn(|k| p[k] + smooth(moved(p, k)) * much),
    };
    std::array::from_fn(|i| {
        let p = if i == 0 { p } else { moved(p, D + i - 1) };
        fractal(p, kind, normalize, by)
    })
}

/// Where in its cell the point of a cell is, 0 to 1.
fn point_of<const D: usize>(cell: [i32; D]) -> [f32; D] {
    match D {
        1 => cell.map(|c| chance([c as f32])),
        _ => pcg(cell),
    }
}

fn color_of<const D: usize>(cell: [i32; D]) -> [f32; 3] {
    match D {
        1 => white_color(&[cell[0] as f32]),
        2 => pcg([cell[0], cell[1], 0]),
        3 => pcg([cell[0], cell[1], cell[2]]),
        _ => {
            let [a, b, c, _] = pcg([cell[0], cell[1], cell[2], cell[3]]);
            [a, b, c]
        }
    }
}

fn far<const D: usize>(a: [f32; D], metric: Metric, exponent: f32) -> f32 {
    let a = a.map(f32::abs);
    match metric {
        _ if D == 1 => (a[0] * a[0]).sqrt(),
        Metric::Euclidean => square(a).sqrt(),
        Metric::Manhattan => a.iter().sum(),
        Metric::Chebychev => a.into_iter().fold(0.0, f32::max),
        Metric::Minkowski => {
            let sum: f32 = a.iter().map(|x| libm::powf(*x, exponent)).sum();
            libm::powf(sum, 1.0 / exponent)
        }
    }
}

fn square<const D: usize>(a: [f32; D]) -> f32 {
    a.iter().map(|x| x * x).sum()
}

/// The cells round one, up to `r` away, the first direction fastest.
fn around<const D: usize>(r: i32) -> impl Iterator<Item = [i32; D]> {
    let wide = 2 * r + 1;
    (0..wide.pow(D as u32)).map(move |i| std::array::from_fn(|d| i / wide.pow(d as u32) % wide - r))
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// A place as the cell it is in, and where it is in there.
fn cell_of<const D: usize>(x: [f32; D]) -> ([i32; D], [f32; D], [f32; D]) {
    let low = x.map(f32::floor);
    (low.map(|x| x as i32), low, std::array::from_fn(|d| x[d] - low[d]))
}

/// The point of the cell `o` away from `cell`, from the low corner of `cell`.
fn point_at<const D: usize>(cell: [i32; D], o: [i32; D], random: f32) -> [f32; D] {
    let point = point_of(plus(cell, o));
    std::array::from_fn(|d| o[d] as f32 + point[d] * random)
}

fn plus<const D: usize>(a: [i32; D], b: [i32; D]) -> [i32; D] {
    std::array::from_fn(|d| a[d].wrapping_add(b[d]))
}

fn from<const D: usize>(a: [f32; D], b: [f32; D]) -> [f32; D] {
    std::array::from_fn(|d| a[d] - b[d])
}

/// The settings of a Voronoi texture.
#[derive(Clone, Copy)]
pub(crate) struct Cells {
    pub feature: Feature,
    pub metric: Metric,
    pub smooth: f32,
    pub exponent: f32,
    pub random: f32,
}

/// One layer: distance, color, place.
fn cells<const D: usize>(x: [f32; D], by: Cells) -> (f32, [f32; 3], [f32; D]) {
    let (cell, low, at) = cell_of(x);
    let far_from = |point| far(from(point, at), by.metric, by.exponent);
    if by.feature == Feature::SmoothF1 && by.smooth != 0.0 {
        let smooth = by.smooth;
        let (mut dist, mut color, mut place) = (0.0, [0.0; 3], [0.0; D]);
        for (k, o) in around::<D>(2).enumerate() {
            let point = point_at(cell, o, by.random);
            let d = far_from(point);
            let t = (0.5 + 0.5 * (dist - d) / smooth).clamp(0.0, 1.0);
            let h = if k == 0 { 1.0 } else { (3.0 - 2.0 * t) * (t * t) };
            let fix = smooth * h * (1.0 - h);
            dist = mix(dist, d, h) - fix;
            let fix = fix / (1.0 + 3.0 * smooth);
            let new = color_of(plus(cell, o));
            color = std::array::from_fn(|i| mix(color[i], new[i], h) - fix);
            place = std::array::from_fn(|i| mix(place[i], point[i], h) - fix);
        }
        return (dist, color, std::array::from_fn(|d| place[d] + low[d]));
    }
    let nothing = (f32::MAX, [0; D], [0.0; D]);
    let (mut first, mut second) = (nothing, nothing);
    for o in around::<D>(1) {
        let point = point_at(cell, o, by.random);
        let d = far_from(point);
        if d < first.0 {
            second = first;
            first = (d, o, point);
        } else if d < second.0 {
            second = (d, o, point);
        }
    }
    let (d, o, point) = if by.feature == Feature::F2 { second } else { first };
    (d, color_of(plus(cell, o)), std::array::from_fn(|k| point[k] + low[k]))
}

/// How far the nearest side between two cells is.
fn edge<const D: usize>(x: [f32; D], random: f32) -> f32 {
    let (cell, _, at) = cell_of(x);
    if D == 1 {
        let [mid, left, right] = [0, -1, 1].map(|o| point_at(cell, [o; D], random)[0]);
        return ((mid + left) / 2.0 - at[0])
            .abs()
            .min(((mid + right) / 2.0 - at[0]).abs());
    }
    let (mut best, mut close) = (f32::MAX, [0.0; D]);
    for o in around::<D>(1) {
        let v = from(point_at(cell, o, random), at);
        if square(v) < best {
            (best, close) = (square(v), v);
        }
    }
    best = f32::MAX;
    for o in around::<D>(1) {
        let v = from(point_at(cell, o, random), at);
        let e = from(v, close);
        let long = square(e);
        if long > 0.0001 {
            let size = long.sqrt();
            let d: f32 = (0..D).map(|k| (close[k] + v[k]) / 2.0 * (e[k] / size)).sum();
            best = best.min(d);
        }
    }
    best
}

/// The biggest ball round the nearest point that touches no other one's.
pub(crate) fn voronoi_radius<const D: usize>(x: [f32; D], random: f32) -> f32 {
    let (cell, _, at) = cell_of(x);
    let random = random.clamp(0.0, 1.0);
    let (mut best, mut close, mut home) = (f32::MAX, [0.0; D], [0; D]);
    for o in around::<D>(1) {
        let point = point_at(cell, o, random);
        let d = square(from(point, at));
        if d < best {
            (best, close, home) = (d, point, o);
        }
    }
    best = f32::MAX;
    for o in around::<D>(1).filter(|o| *o != [0; D]) {
        best = best.min(square(from(close, point_at(cell, plus(o, home), random))));
    }
    best.sqrt() / 2.0
}

/// How far the layers of a Voronoi texture go, and how much each of them counts: the whole ones 1, the last one in part.
fn layers(detail: f32, roughness: f32) -> (bool, impl Iterator<Item = Option<f32>>) {
    let single = detail == 0.0 || roughness == 0.0;
    let rest = detail - detail.floor();
    let last = if single { 0 } else { detail.ceil() as usize };
    let all = (0..=last).map(move |i| (!single && i as f32 > detail).then_some(rest));
    (single, all)
}

/// Blender's Voronoi Texture at `p`, which was multiplied by `scale` already: distance, color, place.
pub(crate) fn voronoi<const D: usize>(
    p: [f32; D],
    normalize: bool,
    scale: f32,
    [detail, roughness, lacunarity]: [f32; 3],
    mut by: Cells,
) -> (f32, [f32; 3], [f32; D]) {
    let (detail, roughness) = (detail.clamp(0.0, 15.0), roughness.clamp(0.0, 1.0));
    by.random = by.random.clamp(0.0, 1.0);
    by.smooth = (by.smooth / 2.0).clamp(0.0, 0.5);
    let half = 0.5 + 0.5 * by.random;
    let reach = if D == 1 {
        half
    } else {
        far([half; D], by.metric, by.exponent)
    };
    let reach = reach * if by.feature == Feature::F2 { 2.0 } else { 1.0 };
    let (mut strong, mut size, mut most) = (1.0, 1.0, 0.0);
    let (mut dist, mut color, mut place) = (0.0, [0.0; 3], [0.0; D]);
    let (single, all) = layers(detail, roughness);
    for part in all {
        let (d, c, q) = cells(times(p, size), by);
        if single {
            (dist, color, place, most) = (d, c, q, 1.0);
            break;
        }
        let much = part.unwrap_or(1.0);
        dist += d * strong * much;
        color = std::array::from_fn(|i| color[i] + c[i] * (strong * much));
        place = std::array::from_fn(|i| mix(place[i], mix(place[i], q[i] / size, strong), much));
        most += strong * much;
        size *= lacunarity;
        strong *= roughness;
    }
    if normalize {
        dist /= most * reach;
        color = color.map(|x| x / most);
    }
    let place = place.map(|x| if scale != 0.0 { x / scale } else { 0.0 });
    (dist, color, place)
}

/// The same, measuring how far the nearest side between two cells is.
pub(crate) fn voronoi_edge<const D: usize>(
    p: [f32; D],
    normalize: bool,
    [detail, roughness, lacunarity]: [f32; 3],
    random: f32,
) -> f32 {
    let (detail, roughness) = (detail.clamp(0.0, 15.0), roughness.clamp(0.0, 1.0));
    let random = random.clamp(0.0, 1.0);
    let reach = 0.5 + 0.5 * random;
    let (mut strong, mut size, mut most, mut dist) = (1.0, 1.0, reach, 8.0f32);
    let (single, all) = layers(detail, roughness);
    for part in all {
        let d = edge(times(p, size), random);
        if single {
            dist = d;
            break;
        }
        let near = mix(dist, dist.min(d / size), strong);
        let high = mix(most, reach / size, strong);
        (dist, most) = match part {
            None => (near, high),
            Some(rest) => (mix(dist, dist.min(near), rest), mix(most, high, rest)),
        };
        size *= lacunarity;
        strong *= roughness;
    }
    if normalize { dist / most } else { dist }
}

/// Blender's Gabor Texture in 2 or 3 dimensions, at a place that was multiplied by its scale already: value, phase and
/// intensity.
pub(crate) fn gabor<const D: usize>(
    p: [f32; D],
    frequency: f32,
    anisotropy: f32,
    turn: f32,
    axis: [f32; 3],
) -> [f32; 3] {
    let frequency = frequency.max(0.001);
    let loose = 1.0 - anisotropy.clamp(0.0, 1.0);
    let (_, low, at) = cell_of(p);
    let long = square(axis).sqrt();
    let axis = axis.map(|x| if long == 0.0 { x } else { x / long });
    let flat = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt();
    let up = libm::acosf(axis[2].clamp(-1.0, 1.0));
    let side = libm::acosf((axis[0] / if flat == 0.0 { 1.0 } else { flat }).clamp(-1.0, 1.0));
    let side = if axis[1] < 0.0 { -side } else { side };
    let (mut re, mut im) = (0.0, 0.0);
    for o in around::<D>(1) {
        let c: [f32; D] = std::array::from_fn(|d| low[d] + o[d] as f32);
        let q: [f32; D] = std::array::from_fn(|d| at[d] - o[d] as f32);
        for i in 0..8 {
            let (seed, next, last) = ((i * 3) as f32, (i * 3 + 1) as f32, (i * 3 + 2) as f32);
            let of = |s: f32| match D {
                2 => chance([c[0], c[1], s]),
                _ => chance([c[0], c[1], c[2], s]),
            };
            let middle: [f32; 3] = match D {
                2 => [of(next), chance([next, c[0], c[1]]), 0.0],
                _ => [
                    of(next),
                    chance([c[2], c[0], next, c[1]]),
                    chance([next, c[2], c[1], c[0]]),
                ],
            };
            let d: [f32; D] = std::array::from_fn(|k| q[k] - middle[k]);
            let near = square(d);
            if near >= 1.0 {
                continue;
            }
            let along = if D == 2 {
                let a = turn + (of(seed) - 0.5) * PI * loose;
                d[0] * libm::cosf(a) + d[1] * libm::sinf(a)
            } else {
                let a = up + of(seed) * PI * loose;
                let b = side + chance([c[2], c[0], seed, c[1]]) * PI * loose;
                let way = [
                    libm::sinf(a) * libm::cosf(b),
                    libm::sinf(a) * libm::sinf(b),
                    libm::cosf(a),
                ];
                let way = if loose == 0.0 { axis } else { way };
                (0..D).map(|k| d[k] * way[k]).sum()
            };
            let sign = if of(last) < 0.5 { -1.0 } else { 1.0 };
            let e = libm::expf(-PI * near) * (0.5 + 0.5 * libm::cosf(PI * near)) * sign;
            let t = 2.0 * PI * along * frequency;
            re += e * libm::cosf(t);
            im += e * libm::sinf(t);
        }
    }
    let share = if D == 2 { 0.25 } else { 1.0 / (4.0 * 2f64.sqrt()) };
    let most = (6.0 * (8.0 * 0.5 * share).sqrt()) as f32;
    [
        im / most * 0.5 + 0.5,
        (libm::atan2f(im, re) + PI) / (2.0 * PI),
        (re * re + im * im).sqrt() / most,
    ]
}

/// The settings of a brick wall.
pub(crate) struct Wall {
    pub offset_every: u32,
    pub squash_every: u32,
    pub mortar: f32,
    pub smooth: f32,
    pub bias: f32,
    pub width: f32,
    pub height: f32,
    pub offset: f32,
    pub squash: f32,
}

/// Blender's Brick Texture at a place that was multiplied by its scale already: how far a brick is towards the second color, and
/// how much is mortar.
pub(crate) fn brick(p: [f32; 2], wall: Wall) -> [f32; 2] {
    let row = (p[1] / wall.height).floor() as i32;
    let (mut width, mut shift) = (wall.width, 0.0);
    if wall.offset_every != 0 && wall.squash_every != 0 {
        if row % wall.squash_every as i32 == 0 {
            width *= wall.squash;
        }
        if row % wall.offset_every as i32 == 0 {
            shift = width * wall.offset;
        }
    }
    let number = ((p[0] + shift) / width).floor() as i32;
    let x = p[0] + shift - width * number as f32;
    let y = p[1] - wall.height * row as f32;
    let seed = ((row << 16) as u32).wrapping_add((number & 0xffff) as u32);
    let tint = (brick_chance(seed) + wall.bias).clamp(0.0, 1.0);
    let near = x.min(y).min((width - x).min(wall.height - y));
    let mortar = if near >= wall.mortar {
        0.0
    } else if wall.smooth == 0.0 {
        1.0
    } else {
        let t = ((1.0 - near / if wall.mortar == 0.0 { 1.0 } else { wall.mortar }) / wall.smooth).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    [tint, mortar]
}

fn brick_chance(n: u32) -> f32 {
    let n = n.wrapping_add(1013) & 0x7fff_ffff;
    let n = (n >> 13) ^ n;
    let square = n.wrapping_mul(n).wrapping_mul(60493).wrapping_add(19_990_303);
    let n = n.wrapping_mul(square).wrapping_add(1_376_312_589) & 0x7fff_ffff;
    0.5 * (n as f32 / 1_073_741_824.0)
}
