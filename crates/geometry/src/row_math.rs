// SPDX-License-Identifier: GPL-3.0-or-later
//! Maths that takes all the numbers of a row at once: chance, textures, whole numbers bit by bit, tables and pictures.

use std::sync::{Arc, LazyLock};

use crate::coat::Coat;
use crate::formula::Shared;
use crate::grain::{self, Runs, SpotPart};
use crate::noise;
use crate::picture::{Picture, Tiles, Wrap};
use crate::radial::radial;
use crate::textures::{self, Cells, Feature, Fractal, Layers, Metric, Wall};

/// The most numbers a step gets.
pub(crate) const MOST: usize = 16;

/// What is done to a row. Where a place is asked for, it comes last and has 1 to 4 numbers: so many dimensions the texture has.
/// In one dimension Blender reads W, so that one is given then.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum RowMath {
    /// 0 to 1, by one whole number.
    Random,
    /// 0 to 1, by a place.
    White,
    WhiteColor,
    /// Of detail, roughness, lacunarity, offset, gain, distortion and a place.
    Noise(Fractal, bool),
    NoiseColor(Fractal, bool),
    /// Of scale, detail, roughness, lacunarity, smoothness, exponent, randomness and a place that was multiplied by the scale.
    /// The last says whether distances and colors go from 0 to 1.
    Voronoi(Feature, Metric, VoronoiPart, bool),
    /// Of detail, roughness, lacunarity, randomness and a place.
    VoronoiEdge(bool),
    /// Of randomness and a place.
    VoronoiRadius,
    /// Value, phase and intensity, of frequency, anisotropy, an angle, an axis and a place of 2 or 3 numbers.
    Gabor,
    /// How far to the second color and how much mortar, of mortar size, its smoothness, bias, width, height, offset, squash and
    /// a place of 2 numbers.
    Brick {
        offset_every: u32,
        squash_every: u32,
    },
    /// Of the number of sides, how round, and a place of 2 numbers: out, along, half the width, the angle.
    Radial(bool),
    /// Of two whole numbers.
    Bits(BitMath),
    /// Of the three rows of a matrix of 3 by 3: a part of it as a turn, a stretch and a turn.
    Stretch(Stretch),
    /// The noise of points, from here on: 0 to 1, of a seed and 1 to 4 numbers. The number tells several of one seed apart.
    PointRandom(u32),
    /// Of time, layers, seed and a place of 3: one number, or three whose seeds are some way apart.
    PointNoise,
    PointCurl,
    /// The chance of paint, each with its seed: smooth, 0 to 1, of a place.
    Grain(u32),
    /// Of how much is left to chance, and a place.
    Spots(SpotPart, u32),
    /// Of how many there are, how far they sway, length, width, a place that is across, across and down, and which way the wall
    /// faces across. Either down is how far it is below an edge where all of them start, or they start anywhere.
    Drips(bool, u32),
    /// The color that something glows in, by kelvin.
    Heat,
    /// Straight lines between numbers at even steps from 0 to 1.
    Table(Shared<[f32]>),
    /// The four numbers of a picture at u, v.
    Picture(Shared<Picture>, Wrap, bool),
    /// What lies of this channel in paint, and how much of it: of a place and which way the surface faces there, in its own space.
    Coat(Shared<Coat>, u32),
    Tiles(Shared<Tiles>, Wrap, bool),
    /// What only the picture engine knows, which has rays. Everywhere else it is as if nothing was around.
    Rays(Rays),
}

/// What rays from a surface say. Places and ways are in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rays {
    /// How much is open around, 0 to 1: of a normal and how far.
    Open { rays: u8, inside: bool, own: bool },
    /// The normal, as if edges were round: of the normal and a radius.
    Rounded { rays: u8 },
    /// Of where from, which way and how far: which way that faces what is met, and how far it is, or -1. Or 1 when it is the same object.
    Ahead { own: bool, asks_own: bool },
    /// Of which lamp (below 0: all), a normal, how rough and how soft: the light on a white surface, and how much of it is no shadow.
    Lit { shine: bool },
    /// 1 on a drawn line: of its width, how far a part has to stand in front of another, and the cosine of a sharp bend.
    Line { outline: bool, together: u8 },
}

impl Rays {
    fn alone(self, x: &[f32]) -> [f32; 4] {
        match self {
            Rays::Open { .. } => one(1.0),
            Rays::Rounded { .. } => three([x[0], x[1], x[2]]),
            Rays::Ahead { asks_own: true, .. } | Rays::Line { .. } => one(0.0),
            Rays::Ahead { .. } => [0.0, 0.0, 0.0, -1.0],
            Rays::Lit { .. } => [1.0; 4],
        }
    }
}

/// What a Voronoi texture gives. The place has x, y, z and w.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VoronoiPart {
    Distance,
    Color,
    Place,
}

/// Something done to whole numbers of 32 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BitMath {
    And,
    Or,
    ExclusiveOr,
    Not,
    Shift,
    Rotate,
    GreatestDivisor,
    LeastMultiple,
    Power,
}

/// A part of a matrix taken apart, and which row of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stretch {
    Before(usize),
    Sizes,
    After(usize),
}

impl RowMath {
    /// So many even steps with straight lines between them.
    pub fn table(numbers: Vec<f32>) -> RowMath {
        assert!(!numbers.is_empty(), "a table has a number");
        RowMath::Table(Shared(numbers.into()))
    }

    pub fn picture(picture: Arc<Picture>, wrap: Wrap, smooth: bool) -> RowMath {
        RowMath::Picture(Shared(picture), wrap, smooth)
    }

    pub fn coat(coat: Arc<Coat>, channel: u32) -> RowMath {
        RowMath::Coat(Shared(coat), channel)
    }

    pub fn tiles(tiles: Arc<Tiles>, wrap: Wrap, smooth: bool) -> RowMath {
        RowMath::Tiles(Shared(tiles), wrap, smooth)
    }

    /// What [`RowMath::Heat`] reads: red, green and blue one after the other, each at even steps of 1 / kelvin from 800 to 20,000.
    pub fn heat_steps() -> &'static [f32] {
        static ALL: LazyLock<Vec<f32>> =
            LazyLock::new(|| (0..3).flat_map(|k| HEAT.iter().map(move |c| c[k])).collect());
        &ALL
    }

    /// Those that a step doesn't give are 0.
    pub(crate) fn run(&self, x: &[f32]) -> [f32; 4] {
        match self {
            RowMath::Random => one(random(f64::from(x[0]) as i64)),
            RowMath::White => one(textures::white(x)),
            RowMath::WhiteColor => three(textures::white_color(x)),
            RowMath::Noise(kind, normalize) => one(noise_of::<1>(x, *kind, *normalize)[0]),
            RowMath::NoiseColor(kind, normalize) => three(noise_of(x, *kind, *normalize)),
            RowMath::Voronoi(feature, metric, part, normalize) => voronoi_of(x, (*feature, *metric), *part, *normalize),
            RowMath::VoronoiEdge(normalize) => {
                let (layers, random) = ([x[0], x[1], x[2]], x[3]);
                one(match x[4..] {
                    [a] => textures::voronoi_edge([a], *normalize, layers, random),
                    [a, b] => textures::voronoi_edge([a, b], *normalize, layers, random),
                    [a, b, c] => textures::voronoi_edge([a, b, c], *normalize, layers, random),
                    [a, b, c, d, ..] => textures::voronoi_edge([a, b, c, d], *normalize, layers, random),
                    [] => 0.0,
                })
            }
            RowMath::VoronoiRadius => one(match x[1..] {
                [a] => textures::voronoi_radius([a], x[0]),
                [a, b] => textures::voronoi_radius([a, b], x[0]),
                [a, b, c] => textures::voronoi_radius([a, b, c], x[0]),
                [a, b, c, d, ..] => textures::voronoi_radius([a, b, c, d], x[0]),
                [] => 0.0,
            }),
            RowMath::Gabor => {
                let axis = [x[3], x[4], x[5]];
                three(match x[6..] {
                    [a, b] => textures::gabor([a, b], x[0], x[1], x[2], axis),
                    [a, b, c, ..] => textures::gabor([a, b, c], x[0], x[1], x[2], axis),
                    _ => [0.0; 3],
                })
            }
            RowMath::Brick {
                offset_every,
                squash_every,
            } => {
                let wall = Wall {
                    offset_every: *offset_every,
                    squash_every: *squash_every,
                    mortar: x[0],
                    smooth: x[1],
                    bias: x[2],
                    width: x[3],
                    height: x[4],
                    offset: x[5],
                    squash: x[6],
                };
                let [tint, mortar] = textures::brick([x[7], x[8]], wall);
                [tint, mortar, 0.0, 0.0]
            }
            RowMath::Radial(normalize) => radial([x[2], x[3]], x[0], x[1], *normalize),
            RowMath::Bits(how) => one(bits(*how, x[0], x[1])),
            RowMath::Stretch(part) => three(stretch(*part, x)),
            RowMath::PointRandom(k) => one(noise::rand(&x[1..], x[0], *k)),
            RowMath::PointNoise => unreachable!("done for many rows at once"),
            RowMath::PointCurl => three(noise::curl([x[3], x[4], x[5]], x[0], x[1], x[2])),
            RowMath::Grain(seed) => one(grain::grain([x[0], x[1], x[2]], *seed)),
            RowMath::Spots(gives, seed) => one(grain::spots([x[1], x[2], x[3]], x[0], *seed, *gives)),
            RowMath::Drips(from_edges, seed) => {
                let runs = Runs {
                    amount: x[0],
                    wander: x[1],
                    length: x[2],
                    width: x[3],
                    from_edges: *from_edges,
                };
                one(grain::drips([x[4], x[5], x[6]], [x[7], x[8]], &runs, *seed))
            }
            RowMath::Heat => three(heat(x[0])),
            RowMath::Table(all) => one(between(&all.0, x[0])),
            RowMath::Picture(picture, wrap, smooth) => picture.0.at([x[0], x[1]], *wrap, *smooth),
            RowMath::Coat(coat, channel) => coat.0.at(*channel, [x[0], x[1], x[2]], [x[3], x[4], x[5]]),
            RowMath::Tiles(tiles, wrap, smooth) => tiles.0.at([x[0], x[1]], *wrap, *smooth),
            RowMath::Rays(rays) => rays.alone(x),
        }
    }
}

fn one(x: f32) -> [f32; 4] {
    [x, 0.0, 0.0, 0.0]
}

fn three([x, y, z]: [f32; 3]) -> [f32; 4] {
    [x, y, z, 0.0]
}

/// From 0 to 1 by a whole number: Bob Jenkins' lookup3 of its bits as a number with decimals, as Blender and the old app do it.
/// Those stop telling numbers apart at 16.7 million; from there on the rest of it is stirred in too.
pub(crate) fn random(id: i64) -> f32 {
    const EXACT: i64 = 1 << 24;
    let (low, high) = if (-EXACT..=EXACT).contains(&id) {
        ((id as f32).to_bits(), 0)
    } else {
        (id as u32, (id >> 32) as u32 ^ 0x9e37_79b9)
    };
    textures::chance_of(low, high)
}

fn noise_of<const N: usize>(x: &[f32], kind: Fractal, normalize: bool) -> [f32; N] {
    let layers = Layers {
        detail: x[0],
        roughness: x[1],
        lacunarity: x[2],
        offset: x[3],
        gain: x[4],
    };
    match x[6..] {
        [a] => textures::noise([a], kind, normalize, layers, x[5]),
        [a, b] => textures::noise([a, b], kind, normalize, layers, x[5]),
        [a, b, c] => textures::noise([a, b, c], kind, normalize, layers, x[5]),
        [a, b, c, d, ..] => textures::noise([a, b, c, d], kind, normalize, layers, x[5]),
        [] => [0.0; N],
    }
}

fn voronoi_of(x: &[f32], (feature, metric): (Feature, Metric), part: VoronoiPart, normalize: bool) -> [f32; 4] {
    let cells = Cells {
        feature,
        metric,
        smooth: x[4],
        exponent: x[5],
        random: x[6],
    };
    let (scale, layers) = (x[0], [x[1], x[2], x[3]]);
    let (distance, color, place) = match x[7..] {
        [a] => {
            let (distance, color, [w]) = textures::voronoi([a], normalize, scale, layers, cells);
            (distance, color, [0.0, 0.0, 0.0, w])
        }
        [a, b] => {
            let (distance, color, [x, y]) = textures::voronoi([a, b], normalize, scale, layers, cells);
            (distance, color, [x, y, 0.0, 0.0])
        }
        [a, b, c] => {
            let (distance, color, place) = textures::voronoi([a, b, c], normalize, scale, layers, cells);
            (distance, color, three(place))
        }
        [a, b, c, d, ..] => textures::voronoi([a, b, c, d], normalize, scale, layers, cells),
        [] => (0.0, [0.0; 3], [0.0; 4]),
    };
    match part {
        VoronoiPart::Distance => one(distance),
        VoronoiPart::Color => three(color),
        VoronoiPart::Place => place,
    }
}

fn bits(how: BitMath, a: f32, b: f32) -> f32 {
    let [a, b] = [a, b].map(|x| x as i32); // held at the ends
    let made = match how {
        BitMath::And => a & b,
        BitMath::Or => a | b,
        BitMath::ExclusiveOr => a ^ b,
        BitMath::Not => !a,
        BitMath::Shift if b >= 0 => (a as u32).checked_shl(b as u32).unwrap_or(0) as i32,
        BitMath::Shift => (a as u32).checked_shr(b.unsigned_abs()).unwrap_or(0) as i32,
        BitMath::Rotate => (a as u32).rotate_left(b.rem_euclid(32) as u32) as i32,
        BitMath::GreatestDivisor => return divisor(a, b) as f32,
        BitMath::LeastMultiple => match divisor(a, b) {
            0 => 0,
            by => (i64::from(a).div_euclid(i64::from(by)) as i32)
                .wrapping_mul(b)
                .wrapping_abs(),
        },
        BitMath::Power if b >= 0 => a.wrapping_pow(b as u32),
        BitMath::Power => match a {
            1 => 1,
            -1 if b & 1 == 1 => -1,
            -1 => 1,
            _ => 0,
        },
    };
    made as f32
}

fn divisor(a: i32, b: i32) -> u32 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The singular values of a matrix and its two turns, the biggest value first: turns pairs of columns until they stand square
/// (one-sided Jacobi).
fn stretch(part: Stretch, x: &[f32]) -> [f32; 3] {
    // by column
    let mut b: [[f32; 3]; 3] = std::array::from_fn(|c| std::array::from_fn(|r| x[3 * r + c]));
    let mut v: [[f32; 3]; 3] = std::array::from_fn(|c| std::array::from_fn(|r| f32::from(u8::from(r == c))));
    const PAIRS: [(usize, usize); 3] = [(0, 1), (0, 2), (1, 2)];
    for _ in 0..8 {
        for (p, q) in PAIRS {
            let g = dot(b[p], b[q]);
            if g == 0.0 {
                continue;
            }
            let far = (dot(b[q], b[q]) - dot(b[p], b[p])) / (2.0 * g);
            let t = if far < 0.0 { -1.0 } else { 1.0 } / (far.abs() + (1.0 + far * far).sqrt());
            let c = 1.0 / (1.0 + t * t).sqrt();
            let s = c * t;
            for m in [&mut b, &mut v] {
                let (a, z) = (m[p], m[q]);
                m[p] = std::array::from_fn(|k| c * a[k] - s * z[k]);
                m[q] = std::array::from_fn(|k| s * a[k] + c * z[k]);
            }
        }
    }
    let mut size = b.map(|c| dot(c, c).sqrt());
    for (p, q) in PAIRS {
        if size[q] > size[p] {
            b.swap(p, q);
            v.swap(p, q);
            size.swap(p, q);
        }
    }
    match part {
        Stretch::Sizes => size,
        Stretch::After(row) => std::array::from_fn(|c| v[c][row]),
        Stretch::Before(row) => {
            let least = size[0] * 1e-6;
            let along = |k: usize| b[k].map(|x| x / size[k].max(1e-30));
            let first = if size[0] > 0.0 { along(0) } else { [1.0, 0.0, 0.0] };
            let second = if size[1] > least {
                along(1)
            } else {
                let other = if first[0].abs() < 0.7 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                };
                let side = cross(first, other);
                let long = dot(side, side).sqrt();
                side.map(|x| x / long)
            };
            let third = if size[2] > least {
                along(2)
            } else {
                cross(first, second)
            };
            [first[row], second[row], third[row]]
        }
    }
}

/// A place `t`, 0 to 1, in numbers at even steps.
fn between(all: &[f32], t: f32) -> f32 {
    if all.len() < 2 {
        return all[0];
    }
    let x = t.clamp(0.0, 1.0) * (all.len() - 1) as f32;
    let i = (x as usize).min(all.len() - 2);
    all[i] + (all[i + 1] - all[i]) * (x - i as f32)
}

const COLDEST: f64 = 800.0;
const HOTTEST: f64 = 20_000.0;
const STEPS: usize = 48;

/// The color of a black body as linear sRGB, its biggest part 1, at even steps of 1 / kelvin: Planck's law through the fits of
/// the CIE 1931 curves by Wyman and others, 2013.
static HEAT: LazyLock<[[f32; 3]; STEPS]> = LazyLock::new(|| {
    let bell = |w: f64, middle: f64, below: f64, above: f64| {
        let wide = if w < middle { below } else { above };
        libm::exp(-0.5 * ((w - middle) / wide) * ((w - middle) / wide))
    };
    std::array::from_fn(|i| {
        let t = i as f64 / (STEPS - 1) as f64;
        let cold = 1.0 / COLDEST + (1.0 / HOTTEST - 1.0 / COLDEST) * t;
        let mut xyz = [0.0; 3];
        for w in (380..=780).step_by(5).map(f64::from) {
            let light = libm::pow(w, -5.0) / libm::expm1(1.4388e7 / w * cold);
            let seen = [
                1.056 * bell(w, 599.8, 37.9, 31.0) + 0.362 * bell(w, 442.0, 16.0, 26.7)
                    - 0.065 * bell(w, 501.1, 20.4, 26.2),
                0.821 * bell(w, 568.8, 46.9, 40.5) + 0.286 * bell(w, 530.9, 16.3, 31.1),
                1.217 * bell(w, 437.0, 11.8, 36.0) + 0.681 * bell(w, 459.0, 26.0, 13.8),
            ];
            (0..3).for_each(|k| xyz[k] += seen[k] * light);
        }
        const TO_RGB: [[f64; 3]; 3] = [
            [3.2406, -1.5372, -0.4986],
            [-0.9689, 1.8758, 0.0415],
            [0.0557, -0.2040, 1.0570],
        ];
        let rgb = TO_RGB.map(|row| row.iter().zip(xyz).map(|(a, b)| a * b).sum::<f64>().max(0.0));
        let most = rgb.into_iter().fold(0.0, f64::max);
        rgb.map(|x| (x / most) as f32)
    })
});

fn heat(kelvin: f32) -> [f32; 3] {
    let (from, wide) = ((1.0 / COLDEST) as f32, (1.0 / HOTTEST - 1.0 / COLDEST) as f32);
    let u = ((1.0 / kelvin.max(1.0) - from) / wide).clamp(0.0, 1.0) * (STEPS - 1) as f32;
    let i = (u as usize).min(STEPS - 2);
    let f = u - i as f32;
    std::array::from_fn(|k| HEAT[i][k] * (1.0 - f) + HEAT[i + 1][k] * f)
}
