// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the closures of Cycles (kernel/closure: bsdf_microfacet.h, bsdf_util.h, bsdf_sheen.h, bsdf_oren_nayar.h; svm: the Principled
// node, noise.h). SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender Foundation. Licences of those
// files: BSD-3-Clause (bsdf_microfacet.h, bsdf_util.h, noise.h), Apache-2.0.
//! What light does at a surface, worked out on the processor: the same as shaders/material.slang does on the card, and a test holds the two to
//! each other. The tables both read come from here too ([`crate::tables`]), and whoever needs a color without a card can ask it.
//!
//! The layers, from the top: holes, sheen, coat, glow, then metal, glass and the shine of the rest side by side, and what is scattered below.
//! Each layer takes from the light what the ones above give back. The formulas are those of Blender's Cycles, so that
//! a scene looks the same, and of OpenPBR 1.1 where a material says so. Hair is only on the card: shaders/hair.slang, held to Blender's pictures.

use orrastra_field::V3;
use orrastra_geometry::{Formula, Numbers};

use crate::material::{
    KNOWN, LOOK_SLOTS, MIXED_BEND, MIXED_GLOW, MIXED_OPEN, Material, Packed, Relief, Slot, at_a_surface, flags,
};
use crate::tables::{Tables, tables};

const PI: f64 = std::f64::consts::PI;

/// A color or a way.
pub type P = [f64; 3];

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn each(a: P, f: impl Fn(f64) -> f64) -> P {
    a.map(f)
}
fn both(a: P, b: P, f: impl Fn(f64, f64) -> f64) -> P {
    std::array::from_fn(|k| f(a[k], b[k]))
}
fn times(a: P, b: P) -> P {
    both(a, b, |a, b| a * b)
}
fn scaled(a: P, s: f64) -> P {
    each(a, |a| a * s)
}
fn plus(a: P, b: P) -> P {
    both(a, b, |a, b| a + b)
}
fn unit(a: P) -> P {
    scaled(a, 1.0 / dot(a, a).sqrt())
}
fn mean(a: P) -> f64 {
    (a[0] + a[1] + a[2]) / 3.0
}
fn largest(a: P) -> f64 {
    a[0].max(a[1]).max(a[2])
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn mixed(a: P, b: P, t: f64) -> P {
    both(a, b, |a, b| mix(a, b, t))
}

/// The place on a surface that is asked, in a space where the form's own axes are the world's.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// In meters along the form's own axes.
    pub place: P,
    /// Off the surface, on the side of the eye.
    pub up: P,
    /// The way to the eye.
    pub eye: P,
    /// How much of the surface the eye sees as one, across its line of sight, in meters.
    pub wide: f64,
    /// The eye looks at it from inside the thing.
    pub inside: bool,
    /// It is the camera that looks, and not light on its way.
    pub seen: bool,
    /// Which part of a mixture answers, 0 to 1.
    pub pick: f64,
    /// The IOR of what is around it there: 1 is air.
    pub outside: f64,
}

/// Shine by the small facets of a surface (GGX, Smith), in a frame of its own.
#[derive(Clone, Copy, Debug, Default)]
struct Facets {
    x: P,
    y: P,
    z: P,
    alpha: [f64; 2],
}

/// Below this no lamp can be found by chance: it is a mirror.
pub(crate) const SHARP: f64 = 3.0e-4;
/// The chance of a way that no lamp could have asked for.
pub const ONLY_WAY: f64 = 1.0e30;

impl Facets {
    fn new(z: P, tangent: P, alpha: [f64; 2]) -> Facets {
        let x = plus(tangent, scaled(z, -dot(tangent, z)));
        let x = if dot(x, x) > 1.0e-12 { unit(x) } else { beside(z) };
        Facets {
            x,
            y: cross(z, x),
            z,
            alpha,
        }
    }
    fn sharp(&self) -> bool {
        self.alpha[0].max(self.alpha[1]) < SHARP
    }
    fn inward(&self, v: P) -> P {
        [dot(self.x, v), dot(self.y, v), dot(self.z, v)]
    }
    fn outward(&self, v: P) -> P {
        plus(plus(scaled(self.x, v[0]), scaled(self.y, v[1])), scaled(self.z, v[2]))
    }
}

/// Any way at a right angle to this one.
fn beside(z: P) -> P {
    let turn = if z[2] >= 0.0 { 1.0 } else { -1.0 };
    let k = -1.0 / (turn + z[2]);
    [1.0 + turn * z[0] * z[0] * k, turn * z[0] * z[1] * k, -turn * z[0]]
}

/// How much of the facets hides others: Smith's, for a way in the frame of the facets.
fn hides(alpha: [f64; 2], w: P) -> f64 {
    let t = ((alpha[0] * w[0]).powi(2) + (alpha[1] * w[1]).powi(2)) / (w[2] * w[2]);
    0.5 * ((1.0 + t).sqrt() - 1.0)
}

/// How many facets face this way.
fn facing(alpha: [f64; 2], h: P) -> f64 {
    let d = (h[0] / alpha[0]).powi(2) + (h[1] / alpha[1]).powi(2) + h[2] * h[2];
    1.0 / (PI * alpha[0] * alpha[1] * d * d)
}

/// A facet, as often as the eye sees it (Dupuy and Benyoub, Sampling Visible GGX Normals with Spherical Caps, 2023).
pub(crate) fn facet(alpha: [f64; 2], eye: P, u: [f64; 2]) -> P {
    let o = unit([eye[0] * alpha[0], eye[1] * alpha[1], eye[2]]);
    let around = 2.0 * PI * u[0];
    let z = (1.0 - u[1]) * (1.0 + o[2]) - o[2];
    let s = (1.0 - z * z).max(0.0).sqrt();
    let h = [s * around.cos() + o[0], s * around.sin() + o[1], z + o[2]];
    unit([h[0] * alpha[0], h[1] * alpha[1], h[2].max(1.0e-9)])
}

/// Off a facet, by the ways in the frame of the facets: how much light, for each part of it that the facet gives back, and the chance of the way.
pub(crate) fn off_facets(alpha: [f64; 2], eye: P, to: P) -> (f64, f64) {
    let h = unit(plus(eye, to));
    let d = facing(alpha, h) / (4.0 * eye[2]);
    let (a, b) = (hides(alpha, eye), hides(alpha, to));
    (d / (1.0 + a + b), d / (1.0 + a))
}

/// The same through one. `ior` is that below against that above.
pub(crate) fn through_facets(alpha: [f64; 2], eye: P, to: P, ior: f64) -> Option<(f64, f64, f64)> {
    let h = plus(eye, scaled(to, ior));
    let h = unit(scaled(h, if h[2] < 0.0 { 1.0 } else { -1.0 }));
    // the facet that bends light this way has its back to the longer of the two
    let h = if dot(h, eye) < 0.0 { scaled(h, -1.0) } else { h };
    let (o, i) = (dot(h, eye), dot(h, to));
    if h[2] <= 0.0 || o <= 0.0 || i >= 0.0 {
        return None;
    }
    let much = facing(alpha, h) * o * -i * ior * ior / ((o + ior * i).powi(2) * eye[2]);
    let (a, b) = (hides(alpha, eye), hides(alpha, to));
    Some((much / (1.0 + a + b), much / (1.0 + a), o))
}

/// How much a clear thing reflects, seen so far aslant, and the cosine of the way below, 0 when nothing gets through.
pub(crate) fn dielectric(cos: f64, ior: f64) -> (f64, f64) {
    let below = ior * ior - (1.0 - cos * cos);
    if below <= 0.0 {
        return (1.0, 0.0);
    }
    let t = below.sqrt() / ior;
    let s = (cos - ior * t) / (cos + ior * t);
    let p = (ior * cos - t) / (ior * cos + t);
    (0.5 * (s * s + p * p), t)
}

pub(crate) fn f0_of(ior: f64) -> f64 {
    ((ior - 1.0) / (ior + 1.0)).powi(2)
}
fn ior_of(f0: f64) -> f64 {
    let s = f0.clamp(0.0, 0.99).sqrt();
    (1.0 + s) / (1.0 - s)
}

/// The mean of [`dielectric`] over all ways: a fit by Kulla and Conty (Revisiting Physically Based Shading at Imageworks, 2017).
fn dielectric_mean(ior: f64) -> f64 {
    if ior < 1.0 {
        0.997118 + ior * (0.1014 - ior * (0.965241 + ior * 0.130607))
    } else {
        (ior - 1.0) / (4.08567 + 1.00071 * ior)
    }
}

const SIX_SEVENTHS_5: f64 = 7776.0 / 16807.0;

/// What a metal gives back: its color, and its color near the edge (F82: Kutz and others, Novel aspects of the Adobe Standard Material, 2023).
fn metal(cos: f64, f0: f64, bend: f64) -> f64 {
    let s = (1.0 - cos).clamp(0.0, 1.0);
    let s5 = s.powi(5);
    (mix(f0, 1.0, s5) - bend * cos * s5 * s).clamp(0.0, 1.0)
}
fn metal_bend(f0: f64, edge: f64) -> f64 {
    mix(f0, 1.0, SIX_SEVENTHS_5) * 7.0 / (SIX_SEVENTHS_5 * 6.0 / 7.0) * (1.0 - edge)
}

#[derive(Clone, Copy, Debug, Default)]
struct Film {
    weight: f64,
    /// In nanometers.
    thick: f64,
    ior: f64,
}

/// The parts of light that swing along and across, off a clear thing, and whether each turns over there.
fn split(cos: f64, ior: f64) -> ([f64; 2], [f64; 2], f64) {
    let below = ior * ior - (1.0 - cos * cos);
    if below <= 0.0 {
        return ([1.0; 2], [1.0; 2], 0.0);
    }
    let t = below.sqrt() / ior;
    let s = (cos - ior * t) / (cos + ior * t);
    let p = (ior * cos - t) / (ior * cos + t);
    let turn = |r: f64| if r >= 0.0 { 1.0 } else { -1.0 };
    ([s * s, p * p], [turn(s), turn(p)], t)
}

/// Light that goes back and forth in a film meets itself: what comes back, for one color (Belcour and Barla, A Practical Extension to
/// Microfacet Theory for the Modeling of Varying Iridescence, 2017).
fn there_and_back(t: &Tables, color: usize, top: f64, bottom: f64, far: f64, turn: [f64; 2]) -> f64 {
    let all = top * bottom;
    let rs = (1.0 - top).powi(2) * bottom / (1.0 - all).max(1.0e-6);
    let (mut sum, mut c, mut phase) = (rs + top, rs - (1.0 - top), turn);
    for m in 1..4 {
        c *= all.sqrt();
        let s = t.film(color, f64::from(m) * far);
        sum += c * 2.0 * (phase[0] * s[0] + phase[1] * s[1]);
        phase = [
            phase[0] * turn[0] - phase[1] * turn[1],
            phase[0] * turn[1] + phase[1] * turn[0],
        ];
    }
    sum
}

impl Film {
    fn is_there(&self) -> bool {
        self.weight > 0.0 && self.thick > 0.1
    }

    /// The film as light meets it, which fades out below one nanometer.
    fn thin(&self) -> f64 {
        let s = self.thick.clamp(0.0, 1.0);
        mix(1.0, self.ior, s * s * (3.0 - 2.0 * s))
    }

    fn on_clear(&self, t: &Tables, color: usize, cos: f64, ior: f64) -> f64 {
        let film = self.thin();
        let (top, turn, down) = split(cos, film);
        if down == 0.0 {
            return 1.0;
        }
        let (bottom, back, below) = split(down, ior / film);
        if below == 0.0 {
            return 1.0;
        }
        let far = 2.0 * film * self.thick * down;
        let one = |k: usize| there_and_back(t, color, top[k], bottom[k], far, [-back[k] * turn[k], 0.0]);
        (0.5 * (one(0) + one(1))).clamp(0.0, 1.0)
    }

    fn on_metal(&self, t: &Tables, color: usize, cos: f64, f0: f64, bend: f64) -> f64 {
        // n and k from the two colors (Gulbrandsen, Artist Friendly Metallic Fresnel, 2014)
        let r = f0.min(0.999);
        let g = metal(1.0 / 7.0, f0, bend);
        let n = mix((1.0 + r.sqrt()) / (1.0 - r.sqrt()), (1.0 - r) / (1.0 + r), g);
        let k2 = ((r * (n + 1.0).powi(2) - (n - 1.0).powi(2)) / (1.0 - r)).max(0.0);
        let k = k2.sqrt();
        let film = self.thin();
        let (top, turn, down) = split(cos, film);
        if down == 0.0 {
            return 1.0;
        }
        // off the metal under the film
        let (e, e2, n2) = (film, film * film, n * n);
        let t1 = n2 - k2 - e2 * (1.0 - down * down);
        let t2 = (t1 * t1 + 4.0 * n2 * k2).sqrt();
        let (u2, v2) = ((0.5 * (t2 + t1)).max(0.0), (0.5 * (t2 - t1)).max(0.0));
        let (u, v) = (u2.sqrt(), v2.sqrt());
        let under = f0_with((n / e, k2 / e2));
        let bottom = metal(
            down,
            under,
            (mix(under, 1.0, SIX_SEVENTHS_5) - g) * 7.0 / (SIX_SEVENTHS_5 * 6.0 / 7.0),
        );
        let phase = |re: f64, im: f64| {
            let long = re.hypot(im);
            if long == 0.0 {
                [1.0, 0.0]
            } else {
                [re / long, im / long]
            }
        };
        let s = phase((e * down).powi(2) - u2 - v2, -2.0 * e * down * v);
        let p = phase(
            ((n2 + k2) * down).powi(2) - e2 * (u2 + v2),
            2.0 * e * down * (2.0 * n * k * u - (n2 - k2) * v),
        );
        let far = 2.0 * film * self.thick * down;
        let one =
            |k: usize, w: [f64; 2]| there_and_back(t, color, top[k], bottom, far, [-w[0] * turn[k], -w[1] * turn[k]]);
        (0.5 * (one(0, s) + one(1, p))).clamp(0.0, 1.0)
    }
}

fn f0_with((n, k2): (f64, f64)) -> f64 {
    ((n - 1.0).powi(2) + k2) / ((n + 1.0).powi(2) + k2)
}

/// What a clear thing gives back. `f0` is what it does seen straight on, by color: as typed, not only as the IOR has it.
fn clear(t: &Tables, film: &Film, cos: f64, ior: f64, f0: P) -> P {
    let real = f0_of(ior);
    let f = dielectric(cos, ior).0;
    let s = ((f - real) / (1.0 - real).max(1.0e-6)).clamp(0.0, 1.0);
    let bare = each(f0, |f0| mix(f0, 1.0, s));
    if !film.is_there() {
        return bare;
    }
    let with = std::array::from_fn(|k| {
        let f = film.on_clear(t, k, cos, ior);
        // seen through a coat a thing can shine more than its own numbers say (f0 over real), but nothing gives more than it gets
        let more = if real > 1.0e-5 {
            mix(1.0, f0[k] / real, ((1.0 - f) / (1.0 - real)).clamp(0.0, 1.0))
        } else {
            1.0
        };
        (f * more).min(1.0)
    });
    mixed(bare, with, film.weight)
}

fn metals(t: &Tables, film: &Film, cos: f64, f0: P, bend: P) -> P {
    std::array::from_fn(|k| {
        let bare = metal(cos, f0[k], bend[k]);
        if film.is_there() {
            mix(bare, film.on_metal(t, k, cos, f0[k], bend[k]), film.weight)
        } else {
            bare
        }
    })
}

/// Velvet and dust: light bent around by fibers (Zeltner and others, Practical Multiple-Scattering Sheen Using Linearly Transformed Cosines,
/// 2022, with the fits of MaterialX). What it gives back of all light, and the two numbers of its lobe.
fn sheen(cos: f64, rough: f64) -> [f64; 3] {
    let (x, y) = (cos, rough);
    let s = y * (0.0206607 + 1.58491 * y) / (0.0379424 + y * (1.32227 + y));
    let m = y * (-0.193854 + y * (-1.14885 + y * (1.7932 - 0.95943 * y * y))) / (0.046391 + y);
    let o = y * (0.000654023 + (-0.0207818 + 0.119681 * y) * y) / (1.26264 + y * (-1.92021 + y));
    let all = (-0.5 * ((x - m) / s).powi(2)).exp() / (s * (2.0 * PI).sqrt()) + o;
    let a = (2.58126 * x + 0.813703 * y) * y / (1.0 + 0.310327 * x * x + 2.60994 * x * y);
    let b = (1.0 - x).max(0.0).sqrt() * (y - 1.0) * y * y * y
        / (0.0000254053 + 1.71228 * x - 1.71506 * x * y + 1.34174 * y * y);
    [all.clamp(0.0, 1.0), a, b]
}

/// Chalk and clay: Fujii's form of Oren and Nayar's, with the light between its grains given back (OpenPBR 1.1).
#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    a: f64,
    b: f64,
    more: P,
}

fn grain_g(cos: f64) -> f64 {
    if cos < 1.0e-6 {
        return PI / 2.0 - 2.0 / 3.0 - cos;
    }
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    sin * (cos.min(1.0).acos() - 2.0 / 3.0 - sin * cos) + 2.0 / 3.0 * (sin / cos) * (1.0 - sin * sin * sin)
}

impl Grain {
    fn new(rough: f64, color: P, cos: f64) -> Grain {
        let a = 1.0 / (PI + rough * (PI / 2.0 - 2.0 / 3.0));
        let b = rough * a;
        let all = a * PI + (2.0 * PI - 5.6) / 3.0 * b;
        let eye = a * PI + b * grain_g(cos.max(0.0));
        let more = each(color, |c| {
            let c = c.min(1.0);
            c * (all / (1.0 - all).max(1.0e-6)) / (1.0 - c * (1.0 - all)) / PI * (1.0 - eye)
        });
        Grain {
            a,
            b,
            more: if rough > 0.0 { more } else { [0.0; 3] },
        }
    }

    /// Light from one way, slant included.
    fn gives(&self, n: P, eye: P, to: P) -> P {
        let (l, v) = (dot(n, to).max(0.0), dot(n, eye).max(0.0));
        let mut t = dot(to, eye) - l * v;
        if t > 0.0 {
            t /= l.max(v).max(1.0e-9);
        }
        let from = 1.0 - (self.a * PI + self.b * grain_g(l));
        each(self.more, |more| l * (self.a + self.b * t + more * from))
    }
}

/// The surface at a place, with all that does not depend on where light comes from.
#[derive(Clone, Debug, Default)]
pub struct Surface {
    up: P,
    eye: P,
    n: P,
    /// Straight on through it, as if it was not there: holes, and flat thin glass.
    pub open: P,
    /// What is added to the way of that.
    bend: P,
    /// Its own light.
    pub glow: P,
    sheen: P,
    sheen_frame: Facets,
    sheen_bend: [f64; 2],
    coat: P,
    coat_facets: Facets,
    coat_ior: f64,
    facets: Facets,
    film: Film,
    metal: P,
    metal_f0: P,
    metal_bend: P,
    glass_off: P,
    glass_through: P,
    glass_f0: P,
    glass_ior: f64,
    glass_film: Film,
    shine: P,
    shine_f0: P,
    shine_ior: f64,
    /// Off both sides of thin glass.
    pane: P,
    /// Rough thin glass, seen through.
    behind: P,
    behind_alpha: f64,
    flat: P,
    flat_behind: P,
    grain: Grain,
    steps: Option<Steps>,
    /// Glass that reflects nothing.
    whole: bool,
    /// Its light comes up on bumps as it is.
    as_they_are: bool,
    /// How often a path takes each part.
    parts: [f64; PARTS],
}

const SHEEN: usize = 0;
const COAT: usize = 1;
const SHINE: usize = 2;
const GLASS: usize = 3;
const PANE: usize = 4;
const FLAT: usize = 5;
const FLAT_BEHIND: usize = 6;
const OPEN: usize = 7;
const PARTS: usize = 8;

/// A way for a path to go on.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub to: P,
    /// Of the light from there, what goes on to the eye, divided by the chance of the way.
    pub share: P,
    /// [`ONLY_WAY`] when no lamp could have found it.
    pub chance: f64,
    /// It is not a new way: the path goes on as if nothing was there.
    pub straight: bool,
}

/// A number that somebody typed or a formula gave: what can't be meant becomes the nearest that can.
fn sane(x: f64, low: f64, high: f64) -> f64 {
    if x.is_nan() { low } else { x.clamp(low, high) }
}

const MOST_LIGHT: f64 = 1.0e12;

impl Material {
    /// The surface of this material at a place.
    pub fn at(&self, spot: &Spot) -> Surface {
        let packed = self.packed();
        let v = |of: &Material, p: &Packed| worked_out(&of.given, &of.reliefs, &p.values, spot);
        let hidden = packed.flags & flags::HIDDEN_BACK != 0;
        let Some(mixture) = &self.mixture else {
            let alone = Mixed {
                much: [1.0; 3],
                glow: [0.0; 3],
                open: [0.0; 3],
                bend: [0.0; 3],
                hidden,
            };
            return Surface::new(&packed, &v(self, &packed), spot, &alone);
        };
        let own = worked_out(&mixture.given(), &[], &packed.values, spot);
        let color = |slot: Slot| -> P { std::array::from_fn(|k| sane(own[slot.0 as usize + k], 0.0, MOST_LIGHT)) };
        let shares: Vec<P> = (0..mixture.parts.len()).map(|k| color(Slot(3 * k as u8))).collect();
        let sum: f64 = shares.iter().map(|s| mean(*s)).sum();
        let mut mixed = Mixed {
            much: [0.0; 3],
            glow: color(MIXED_GLOW),
            open: color(MIXED_OPEN),
            bend: std::array::from_fn(|k| sane(own[MIXED_BEND.0 as usize + k], -1.0e3, 1.0e3)),
            hidden,
        };
        let (mut part, mut left) = (0, spot.pick * sum);
        for (k, share) in shares.iter().enumerate().filter(|(_, s)| mean(**s) > 0.0) {
            (part, mixed.much) = (k, scaled(*share, sum / mean(*share)));
            if left < mean(*share) {
                break;
            }
            left -= mean(*share);
        }
        match mixture.parts.get(part) {
            Some(p) => Surface::new(&packed.parts[part], &v(&p.of, &packed.parts[part]), spot, &mixed),
            None => Surface::new(&packed, &own, spot, &mixed),
        }
    }
}

/// What a mixture does beside the part that answers.
struct Mixed {
    /// What all the part does is multiplied by this.
    much: P,
    glow: P,
    open: P,
    bend: P,
    hidden: bool,
}

/// Light in steps: Blender's Toon.
#[derive(Clone, Copy, Debug)]
struct Steps {
    /// The angle up to which all light comes, and how much further some does.
    whole: f64,
    soft: f64,
    around: P,
}

impl Steps {
    fn widest(&self) -> f64 {
        (self.whole + self.soft).min(PI / 2.0)
    }

    fn chance(&self) -> f64 {
        1.0 / (2.0 * PI * (1.0 - self.widest().cos()).max(1.0e-6))
    }

    fn gives(&self, to: P) -> f64 {
        let angle = dot(self.around, to).clamp(-1.0, 1.0).acos();
        match angle {
            a if a <= self.whole => 1.0,
            a if a < self.widest() => 1.0 - (a - self.whole) / self.soft,
            _ => 0.0,
        }
    }

    fn way(&self, beside: P, u: [f64; 2]) -> P {
        let z = 1.0 - u[0] * (1.0 - self.widest().cos());
        let (r, (sin, cos)) = ((1.0 - z * z).max(0.0).sqrt(), (2.0 * PI * u[1]).sin_cos());
        Facets::new(self.around, beside, [1.0; 2]).outward([r * cos, r * sin, z])
    }
}

/// Light that the surface itself has just begun to see can't yet be all there on a bump that faces it: see shaders/material.slang.
fn grazes(up: P, n: P, to: P) -> f64 {
    let (d, c) = (dot(up, n).abs(), dot(up, to).abs());
    if d >= 0.999999 || c >= 1.0 {
        return 1.0;
    }
    if c < 1.0e-6 {
        return 0.0;
    }
    let a2 = (0.125 * (1.0 / (d * d) - 1.0)).clamp(0.0, 1.0);
    2.0 / (1.0 + (1.0 + a2 * (1.0 / (c * c) - 1.0)).sqrt())
}

impl Surface {
    /// How much of the light from there is on its bumps already.
    fn comes_up(&self, to: P) -> f64 {
        if self.as_they_are {
            1.0
        } else {
            grazes(self.up, self.n, to)
        }
    }

    fn new(m: &Packed, v: &[f64; LOOK_SLOTS], spot: &Spot, mixed_in: &Mixed) -> Surface {
        let t = tables();
        let open_pbr = m.flags & flags::OPEN_PBR != 0;
        let thin = m.flags & flags::THIN != 0;
        let one = |s: Slot, low: f64, high: f64| sane(v[s.0 as usize], low, high);
        let share = |s: Slot| one(s, 0.0, 1.0);
        let three = |s: Slot, high: f64| -> P { std::array::from_fn(|k| one(Slot(s.0 + k as u8), 0.0, high)) };
        let way = |s: Slot| -> P { std::array::from_fn(|k| one(Slot(s.0 + k as u8), -1.0e3, 1.0e3)) };
        let mut o = Surface {
            up: spot.up,
            eye: spot.eye,
            as_they_are: m.flags & flags::BUMPS_AS_THEY_ARE != 0,
            ..Default::default()
        };

        // which way it faces with its bumps
        let bumped = |given: P, slope: P| {
            let n = if dot(given, given) > 1.0e-12 {
                unit(given)
            } else {
                spot.up
            };
            let slope = scaled(slope, if spot.inside { -1.0 } else { 1.0 });
            let along = plus(slope, scaled(spot.up, -dot(slope, spot.up)));
            lifted(spot.up, spot.eye, unit(plus(n, scaled(along, -1.0))))
        };
        o.n = bumped(way(Slot::NORMAL), way(Slot::SLOPE));
        let coat_n = bumped(way(Slot::COAT_NORMAL), way(Slot::COAT_SLOPE));
        let place = spot.place;
        let brushed = way(Slot::TANGENT);
        let tangent = if dot(brushed, brushed) > 0.0 {
            brushed
        } else {
            [-place[1], place[0], 0.0]
        };
        let tangent = plus(tangent, scaled(o.n, -dot(tangent, o.n)));
        let tangent = if dot(tangent, tangent) > 1.0e-18 {
            unit(tangent)
        } else {
            beside(o.n)
        };
        let (sin, cos) = (2.0 * PI * one(Slot::ANISOTROPIC_ROTATION, -1.0e3, 1.0e3)).sin_cos();
        let tangent = plus(scaled(tangent, cos), scaled(cross(o.n, tangent), sin));

        // the top layers. `left` is the light that gets below them
        let holes = share(Slot::ALPHA);
        let hidden = mixed_in.hidden && spot.inside && spot.seen;
        let mut left = [0.0; 3];
        o.open = [1.0; 3];
        o.bend = mixed_in.bend;
        if !hidden {
            left = scaled(mixed_in.much, holes);
            o.open = plus(scaled(mixed_in.much, 1.0 - holes), mixed_in.open);
        }

        let coat = share(Slot::COAT);
        let fuzz = share(Slot::SHEEN);
        if fuzz > 0.0 {
            let n = unit(mixed(o.n, coat_n, coat));
            let cos = dot(n, spot.eye).clamp(1.0e-4, 1.0);
            let [all, a, b] = sheen(cos, one(Slot::SHEEN_ROUGHNESS, 0.01, 1.0));
            o.sheen = scaled(times(three(Slot::SHEEN_TINT, 1.0), left), fuzz * all);
            let eye = plus(spot.eye, scaled(n, -cos));
            o.sheen_frame = Facets::new(n, eye, [1.0; 2]);
            o.sheen_bend = [a, b];
            left = scaled(left, 1.0 - fuzz * all);
        }
        let coat_rough = share(Slot::COAT_ROUGHNESS);
        let coat_ior = one(Slot::COAT_IOR, 1.0, 100.0);
        if coat > 0.0 {
            let cos = dot(coat_n, spot.eye).clamp(1.0e-4, 1.0);
            let alpha = brushed_alpha(coat_rough, share(Slot::COAT_ANISOTROPIC), true);
            o.coat_facets = Facets::new(coat_n, tangent, alpha);
            o.coat_ior = coat_ior;
            let (lobe, all) = t.shine(
                alpha,
                cos,
                coat_ior,
                [f0_of(coat_ior); 3],
                [dielectric_mean(coat_ior); 3],
            );
            o.coat = times(scaled(lobe, coat), left);
            // its color is what light loses on the way through it, longer the more aslant
            let deep = coat_ior / (coat_ior * coat_ior - (1.0 - cos * cos)).max(1.0e-6).sqrt();
            let color = each(three(Slot::COAT_TINT, 1.0), |c| c.powf(deep));
            left = both(left, times(color, each(all, |a| 1.0 - a)), |l, c| l * mix(1.0, c, coat));
        }
        o.glow = times(three(Slot::EMISSION, MOST_LIGHT), left);
        if !hidden {
            o.glow = plus(o.glow, mixed_in.glow);
        }

        // what all of the rest shares
        let base = scaled(three(Slot::BASE_COLOR, MOST_LIGHT), share(Slot::BASE_WEIGHT));
        let base = if open_pbr { each(base, |c| c.min(1.0)) } else { base };
        let color = each(base, |c| c.min(1.0));
        let metallic = share(Slot::METALLIC);
        let through = share(Slot::TRANSMISSION);
        let under = share(Slot::SUBSURFACE);
        let under_color = if open_pbr {
            three(Slot::SUBSURFACE_COLOR, 1.0)
        } else {
            color
        };
        let clear_color = match open_pbr {
            _ if m.flags & flags::DEEP_COLOR != 0 => [1.0; 3],
            true => three(Slot::TRANSMISSION_COLOR, 1.0),
            false => color,
        };
        let tint = three(Slot::SPECULAR_TINT, MOST_LIGHT);
        let edge = each(tint, |c| c.min(1.0));
        let told = one(Slot::IOR, 1.0e-3, 100.0);
        // what nothing gets through shines less in water. In something denser than itself it has no shine, and never turns all light back
        let ior = (told / spot.outside).max(told.min(1.0));
        let level = one(Slot::SPECULAR, 0.0, 1.0e3);
        let mut rough = share(Slot::ROUGHNESS);
        let (glass_ior, shine_ior, shine_f0) = if open_pbr {
            let mut ior = ior;
            if coat > 0.0 {
                // what light meets below a coat is the step from one to the other
                ior = mix(ior, (coat_ior / told).max(told / coat_ior), coat);
                rough = mix(
                    rough,
                    (rough.powi(4) + 2.0 * coat_rough.powi(4)).powf(0.25).min(1.0),
                    coat,
                );
            }
            let shine = scaled_ior(ior, level);
            // what goes through both bends as if there was no coat
            (scaled_ior(told, level) / spot.outside, shine, [f0_of(shine); 3])
        } else {
            let f0 = f0_of(ior) * 2.0 * level;
            let shine = if level == 0.5 {
                ior
            } else {
                scaled_ior(ior, 2.0 * level)
            };
            (told / spot.outside, shine, each(tint, |c| (c * f0).min(1.0)))
        };
        // OpenPBR's color of the shine is that of all of it, Principled's only of what comes back straight on
        let off = if open_pbr { edge } else { [1.0; 3] };
        if open_pbr && coat > 0.0 {
            let f0 = f0_of(shine_ior);
            let glossy = scaled(edge, f0);
            let solid = both(glossy, color, |g, c| g + (1.0 - g) * c);
            let solid = mixed(solid, under_color, under);
            let clear = both(glossy, clear_color, |g, c| g + (1.0 - f0) * c);
            let all = mixed(mixed(solid, clear, through), color, metallic);
            let back = 1.0 - (1.0 - coat_mean(coat_ior)) / (coat_ior * coat_ior);
            let straight = dielectric(dot(coat_n, spot.eye).clamp(1.0e-4, 1.0), coat_ior).0;
            let r = one(Slot::ROUGHNESS, 0.0, 1.0);
            let k = mix(straight, back, mix(mix(1.0, r, f0), r, metallic));
            let dark = coat * share(Slot::COAT_DARKENING);
            left = both(left, all, |l, e| {
                l * mix(1.0, (1.0 - k) / (1.0 - e * k).max(1.0e-6), dark)
            });
        }
        let lost = three(Slot::LOST, 1.0);
        let more = |way: P| 2.0 * (0..3).map(|k| lost[k] * way[k] * way[k]).sum::<f64>();
        let mut alpha = brushed_alpha(rough, share(Slot::ANISOTROPIC), open_pbr);
        for (alpha, way) in alpha.iter_mut().zip([tangent, cross(o.n, tangent)]) {
            *alpha = (*alpha * *alpha + more(way)).sqrt().min(1.0);
        }
        o.facets = Facets::new(o.n, tangent, alpha);
        let cos = dot(o.n, spot.eye).clamp(1.0e-4, 1.0);
        o.film = Film {
            weight: share(Slot::THIN_FILM),
            thick: one(Slot::THIN_FILM_THICKNESS, 0.0, 1.0e5),
            ior: one(Slot::THIN_FILM_IOR, 1.0e-3, 100.0) / spot.outside,
        };

        if metallic > 0.0 {
            o.metal_f0 = color;
            o.metal_bend = both(color, edge, metal_bend);
            let gives = both(o.metal_f0, o.metal_bend, |f, b| {
                (mix(f, 1.0, 1.0 / 21.0) - b / 126.0).clamp(0.0, 1.0)
            });
            let more = t.metal(alpha, cos, gives);
            let much = if open_pbr { level.min(1.0) } else { 1.0 };
            o.metal = scaled(times(more, left), metallic * much);
            left = scaled(left, 1.0 - metallic);
        }
        if through > 0.0 {
            let much = scaled(left, through);
            let tints = clear_color;
            let f0 = match open_pbr {
                true if coat > 0.0 => shine_f0,
                true => [f0_of(glass_ior); 3],
                false => each(tint, |c| (c * f0_of(glass_ior)).min(1.0)),
            };
            if thin {
                let [back, on] = pane(t, &o.film, cos, glass_ior, f0, off, tints);
                o.pane = times(times(back, much), t.metal(alpha, cos, edge));
                let e = glass_ior.max(1.0 / glass_ior);
                let less = 3.4 * (e - 1.0) * (e - 0.5).powi(2) / (e * e * e);
                o.behind_alpha = ((alpha[0] * alpha[1]).sqrt() * less).min(1.0);
                if o.behind_alpha < SHARP {
                    o.open = plus(o.open, times(on, much));
                } else {
                    o.behind = times(times(on, much), t.metal([o.behind_alpha; 2], cos, [1.0; 3]));
                }
            } else {
                let tints = if open_pbr { tints } else { each(tints, f64::sqrt) };
                o.glass_ior = if spot.inside { 1.0 / glass_ior } else { glass_ior };
                o.glass_f0 = f0;
                o.glass_film = o.film;
                if spot.inside {
                    o.glass_film.ior *= o.glass_ior;
                }
                // what goes straight on loses nothing between the facets
                let more = if o.glass_sharp() {
                    much
                } else {
                    scaled(much, t.glass(alpha, cos, o.glass_ior))
                };
                o.whole = m.flags & flags::NO_REFLECTION != 0;
                o.glass_off = match (o.whole, spot.inside) {
                    (true, _) => [0.0; 3],
                    (_, true) => more,
                    _ => times(more, off),
                };
                o.glass_through = times(more, tints);
            }
            left = scaled(left, 1.0 - through);
        }
        if (shine_ior - 1.0).abs() > 1.0e-6 || o.film.is_there() {
            let real = f0_of(shine_ior);
            let s = ((dielectric_mean(shine_ior) - real) / (1.0 - real).max(1.0e-6)).clamp(0.0, 1.0);
            let gives = times(off, each(shine_f0, |f| mix(f, 1.0, s)));
            let (lobe, mut all) = t.shine(alpha, cos, shine_ior, shine_f0, gives);
            if o.film.is_there() {
                let more = both(lobe, [1.0; 3], |l, _| l * t.kept(alpha, cos));
                all = times(more, clear(t, &o.film, cos, shine_ior, shine_f0));
            }
            o.shine = times(times(lobe, off), left);
            o.shine_ior = shine_ior;
            o.shine_f0 = shine_f0;
            left = scaled(left, 1.0 - largest(times(all, off)).min(1.0));
        }
        // what is scattered below, if it comes out where it went in. Paths that go on under it are only on the card: shaders/under.slang
        let grain = share(Slot::DIFFUSE_ROUGHNESS);
        let scattered = scaled(times(under_color, left), under);
        let mut flat = scaled(times(base, left), 1.0 - under);
        if thin {
            let on = 0.5 * (1.0 + one(Slot::SUBSURFACE_ANISOTROPY, -1.0, 1.0));
            flat = plus(flat, scaled(scattered, 1.0 - on));
            o.flat_behind = scaled(scattered, on);
        } else {
            flat = plus(flat, scattered);
        }
        o.flat = flat;
        if m.flags & (flags::TOON | flags::TOON_SHINE) != 0 {
            let mirrored = plus(scaled(o.n, 2.0 * dot(o.n, spot.eye)), scaled(spot.eye, -1.0));
            o.steps = Some(Steps {
                whole: (share(Slot::ROUGHNESS) * PI / 2.0).max(1.0e-3),
                soft: coat_rough * PI / 2.0,
                around: if m.flags & flags::TOON != 0 { o.n } else { mirrored },
            });
        }
        o.grain = Grain::new(grain, mixed(color, under_color, under), cos);

        // how often a path goes each way: by how much light it is likely to bring
        let not_none = |x: f64| if o.facets.sharp() { x } else { x.clamp(0.1, 0.9) };
        let f = o.off_glass(t, cos);
        let off = mean(times(o.metal, metals(t, &o.film, cos, o.metal_f0, o.metal_bend)))
            + mean(times(o.shine, clear(t, &o.film, cos, or_one(o.shine_ior), o.shine_f0)))
            + mean(times(o.glass_off, each(f, not_none)))
            + mean(o.pane);
        o.parts = [
            mean(o.sheen),
            mean(o.coat) * dielectric(dot(coat_n, spot.eye).clamp(1.0e-4, 1.0), or_one(o.coat_ior)).0,
            off,
            mean(times(o.glass_through, each(f, |f| not_none(1.0 - f)))),
            mean(o.behind),
            mean(o.flat),
            mean(o.flat_behind),
            mean(o.open),
        ];
        let sum: f64 = o.parts.iter().sum();
        if sum > 0.0 {
            o.parts = o.parts.map(|p| p / sum);
        }
        o
    }

    /// Of the light on glass, for light that meets its facets so far aslant.
    fn off_glass(&self, t: &Tables, cos: f64) -> P {
        match self.whole {
            true => [0.0; 3],
            false => clear(t, &self.glass_film, cos, or_one(self.glass_ior), self.glass_f0),
        }
    }

    /// What goes off the facets, for light that meets them so far aslant.
    fn off(&self, t: &Tables, cos: f64) -> P {
        let mut sum = self.pane;
        if largest(self.metal) > 0.0 {
            sum = plus(
                sum,
                times(self.metal, metals(t, &self.film, cos, self.metal_f0, self.metal_bend)),
            );
        }
        if largest(self.shine) > 0.0 {
            sum = plus(
                sum,
                times(self.shine, clear(t, &self.film, cos, self.shine_ior, self.shine_f0)),
            );
        }
        if largest(self.glass_off) > 0.0 {
            sum = plus(
                sum,
                times(
                    self.glass_off,
                    clear(t, &self.glass_film, cos, self.glass_ior, self.glass_f0),
                ),
            );
        }
        sum
    }

    /// How much of the light from `to` goes on to the eye, for a light that covers one unit of angle, slant included; and how likely
    /// [`Surface::goes_on`] takes this way, for each unit of angle. Mirrors are not in it: no lamp finds the way by chance.
    pub fn gives(&self, to: P) -> (P, f64) {
        let (light, chances) = self.lobes(to);
        (light, chances.iter().sum())
    }

    /// The same with the chance of each part.
    fn lobes(&self, to: P) -> (P, [f64; PARTS]) {
        let t = tables();
        let (mut sum, mut chances) = ([0.0; 3], [0.0; PARTS]);
        let above = dot(self.up, to) > 0.0;
        let mut add = |part: usize, light: P, much: f64| {
            sum = plus(sum, light);
            chances[part] = much * self.parts[part];
        };
        if above {
            if self.parts[SHEEN] > 0.0 {
                let (w, [a, b]) = (self.sheen_frame.inward(to), self.sheen_bend);
                if w[2] > 0.0 {
                    let long = (a * w[0] + b * w[2]).powi(2) + (a * w[1]).powi(2) + w[2] * w[2];
                    let f = w[2] / PI * (a / long).powi(2);
                    add(SHEEN, scaled(self.sheen, f), f);
                }
            }
            let off = |facets: &Facets| {
                let (eye, w) = (facets.inward(self.eye), facets.inward(to));
                let there = !facets.sharp() && eye[2] > 0.0 && w[2] > 0.0;
                there.then(|| (off_facets(facets.alpha, eye, w), dot(unit(plus(eye, w)), eye)))
            };
            if self.parts[COAT] > 0.0
                && let Some(((f, p), cos)) = off(&self.coat_facets)
            {
                let f = f * dielectric(cos, self.coat_ior).0;
                add(COAT, scaled(self.coat, f), p);
            }
            if self.parts[SHINE] > 0.0
                && let Some(((f, p), cos)) = off(&self.facets)
            {
                add(SHINE, scaled(self.off(t, cos), f), p);
            }
            let slant = dot(self.n, to);
            if slant > 0.0 {
                match &self.steps {
                    Some(steps) if steps.gives(to) > 0.0 => {
                        add(
                            FLAT,
                            scaled(self.flat, steps.chance() * steps.gives(to)),
                            steps.chance(),
                        );
                    }
                    Some(_) => {}
                    None => {
                        let f = times(self.flat, self.grain.gives(self.n, self.eye, to));
                        add(FLAT, scaled(f, self.comes_up(to)), slant / PI);
                    }
                }
            }
        } else {
            let w = self.facets.inward(to);
            let eye = self.facets.inward(self.eye);
            if self.parts[GLASS] > 0.0
                && !self.glass_sharp()
                && w[2] < 0.0
                && eye[2] > 0.0
                && let Some((f, p, cos)) = through_facets(self.facets.alpha, eye, w, self.glass_ior)
            {
                let on = each(self.off_glass(t, cos), |f| 1.0 - f);
                add(GLASS, scaled(times(self.glass_through, on), f), p);
            }
            let mirrored = plus(to, scaled(self.n, -2.0 * dot(self.n, to)));
            let slant = dot(self.n, mirrored);
            if slant > 0.0 {
                if self.parts[PANE] > 0.0 && eye[2] > 0.0 {
                    let (f, p) = off_facets([self.behind_alpha; 2], eye, self.facets.inward(mirrored));
                    add(PANE, scaled(self.behind, f), p);
                }
                let f = times(self.flat_behind, self.grain.gives(self.n, self.eye, mirrored));
                add(FLAT_BEHIND, scaled(f, self.comes_up(to)), slant / PI);
            }
        }
        (sum, chances)
    }

    fn glass_sharp(&self) -> bool {
        self.facets.sharp() || (self.glass_ior - 1.0).abs() < 1.0e-3
    }

    /// A way for the path to go on, or none. `which` chooses among the parts.
    pub fn goes_on(&self, u: [f64; 2], which: f64) -> Option<Way> {
        let t = tables();
        let mut part = 0;
        let mut left = which;
        for (k, p) in self.parts.iter().enumerate() {
            if *p > 0.0 {
                part = k;
                if left < *p {
                    break;
                }
                left -= p;
            }
        }
        let p = self.parts[part];
        if p <= 0.0 {
            return None;
        }
        let sure = |to: P, share: P| {
            Some(Way {
                to,
                share: scaled(share, 1.0 / p),
                chance: ONLY_WAY,
                straight: false,
            })
        };
        let evenly = || {
            let (r, around) = (u[0].sqrt(), 2.0 * PI * u[1]);
            [r * around.cos(), r * around.sin(), (1.0 - u[0]).max(1.0e-7).sqrt()]
        };
        let off = |facets: &Facets| {
            let eye = facets.inward(self.eye);
            let h = if facets.sharp() {
                [0.0, 0.0, 1.0]
            } else {
                facet(facets.alpha, eye, u)
            };
            let cos = dot(h, eye);
            (facets.outward(plus(scaled(h, 2.0 * cos), scaled(eye, -1.0))), h, cos)
        };
        let to = match part {
            OPEN => {
                let on = unit(plus(self.bend, scaled(self.eye, -1.0)));
                if self.bend != [0.0; 3] && dot(self.up, on) < 0.0 {
                    return sure(on, self.open);
                }
                return Some(Way {
                    straight: true,
                    ..sure(scaled(self.eye, -1.0), self.open)?
                });
            }
            SHEEN => {
                let (w, [a, b]) = (evenly(), self.sheen_bend);
                self.sheen_frame.outward(unit([w[0] - w[2] * b, w[1], w[2] * a]))
            }
            COAT => {
                let (to, _, cos) = off(&self.coat_facets);
                if self.coat_facets.sharp() {
                    return (dot(self.up, to) > 0.0)
                        .then(|| sure(to, scaled(self.coat, dielectric(cos, self.coat_ior).0)))?;
                }
                to
            }
            SHINE => {
                let (to, _, cos) = off(&self.facets);
                if self.facets.sharp() {
                    return (dot(self.up, to) > 0.0).then(|| sure(to, self.off(t, cos)))?;
                }
                to
            }
            GLASS => {
                let (_, h, cos) = off(&self.facets);
                let (_, below) = dielectric(cos, self.glass_ior);
                if below == 0.0 {
                    return None;
                }
                let eye = self.facets.inward(self.eye);
                let to = plus(
                    scaled(h, cos / self.glass_ior - below),
                    scaled(eye, -1.0 / self.glass_ior),
                );
                let to = unit(self.facets.outward(to));
                if self.glass_sharp() {
                    let on = each(self.off_glass(t, cos), |f| 1.0 - f);
                    return (dot(self.up, to) < 0.0).then(|| sure(to, times(self.glass_through, on)))?;
                }
                to
            }
            PANE => {
                let (to, _, _) = off(&Facets {
                    alpha: [self.behind_alpha; 2],
                    ..self.facets
                });
                plus(to, scaled(self.n, -2.0 * dot(self.n, to)))
            }
            _ => {
                let to = match &self.steps {
                    Some(steps) if part == FLAT => steps.way(self.facets.x, u),
                    _ => Facets::new(self.n, self.facets.x, [1.0; 2]).outward(evenly()),
                };
                if part == FLAT {
                    to
                } else {
                    plus(to, scaled(self.n, -2.0 * dot(self.n, to)))
                }
            }
        };
        // A facet can send light to the wrong side, or below the side its own part stands on. Another part may answer for that way, but by its
        // own chance alone, and the light would be too much.
        let behind = matches!(part, GLASS | PANE | FLAT_BEHIND);
        let (light, chances) = self.lobes(to);
        let chance: f64 = chances.iter().sum();
        (chances[part] > 0.0 && behind == (dot(self.up, to) < 0.0)).then(|| Way {
            to,
            share: scaled(light, 1.0 / chance),
            chance,
            straight: false,
        })
    }
}

fn or_one(ior: f64) -> f64 {
    if ior > 0.0 { ior } else { 1.0 }
}

/// Roughness as people type it, along and across the way it is brushed.
fn brushed_alpha(rough: f64, much: f64, open_pbr: bool) -> [f64; 2] {
    let a = rough * rough;
    if much <= 0.0 || a < SHARP {
        [a; 2]
    } else if open_pbr {
        let along = a * (2.0 / (1.0 + (1.0 - much).powi(2))).sqrt();
        [along.min(1.0), ((1.0 - much) * along).max(SHARP)]
    } else {
        let longer = (1.0 - 0.9 * much).sqrt();
        [(a / longer).min(1.0), a * longer]
    }
}

/// The IOR of a thing that reflects so many times as much, seen straight on.
pub(crate) fn scaled_ior(ior: f64, much: f64) -> f64 {
    let new = ior_of(f0_of(ior) * much);
    if ior < 1.0 { 1.0 / new } else { new }
}

/// The mean of all light that comes off a coat from outside (d'Eon, A Hitchhiker's Guide to Multiple Scattering, 11.15).
fn coat_mean(ior: f64) -> f64 {
    ((10893.0 * ior - 1438.2) / (-774.4 * ior * ior + 10212.0 * ior + 1.0).max(1.0))
        .ln()
        .clamp(0.0, 1.0)
}

/// A pane of glass that is too thin to bend anything: what comes back of light, and what gets through, after all it does between its
/// two sides.
fn pane(t: &Tables, film: &Film, cos: f64, ior: f64, f0: P, off: P, tint: P) -> [P; 2] {
    let front = clear(t, film, cos, ior, f0);
    let below = dielectric(cos, ior).1;
    if below == 0.0 {
        return [times(front, off), [0.0; 3]];
    }
    let color = each(tint, |c| c.powf(1.0 / below));
    let back = if film.is_there() {
        let film = Film {
            ior: film.ior / ior,
            ..*film
        };
        clear(t, &film, below, 1.0 / ior, f0)
    } else {
        front
    };
    let on = std::array::from_fn(|k| {
        color[k] * (1.0 - front[k]) * (1.0 - back[k]) / (1.0 - (back[k] * color[k]).powi(2)).max(1.0e-6)
    });
    let again = |k: usize| front[k] * off[k] + on[k] * back[k] * color[k];
    [std::array::from_fn(again), on]
}

/// A bump can face so far away that a mirror there would show the inside of the thing. Then it is turned back just enough.
fn lifted(up: P, eye: P, n: P) -> P {
    let iz = dot(eye, up);
    let least = (0.9 * iz).min(0.01);
    let back = 2.0 * dot(n, eye) * dot(n, up) - iz;
    if back >= least {
        return n;
    }
    let x = plus(n, scaled(up, -dot(n, up)));
    let long = dot(x, x).sqrt();
    if long < 1.0e-6 {
        return up;
    }
    let x = scaled(x, 1.0 / long);
    let ix = dot(eye, x);
    let a = ix * ix + iz * iz;
    let b = 2.0 * (a + iz * least);
    let c = (least + iz).powi(2);
    let root = (b * b - 4.0 * a * c).max(0.0).sqrt();
    let z2 = (0.25 * (if ix < 0.0 { b + root } else { b - root }) / a.max(1.0e-12)).clamp(0.0, 1.0);
    unit(plus(scaled(x, (1.0 - z2).sqrt()), scaled(up, z2.sqrt())))
}

/// What formulas read here. The space is that of the form's axes, so the object is as large and turned as the form. The path has not
/// come off anything before.
fn known(name: &str, spot: &Spot) -> Vec<f32> {
    let yes = |yes: bool| vec![f64::from(u8::from(yes))];
    let all = match name {
        "P" | "sh_own" | "obj_own" => spot.place.to_vec(),
        "N" | "sh_ng" => spot.up.to_vec(),
        "sh_view" => spot.eye.to_vec(),
        "sh_step" => vec![spot.wide],
        "sh_back" => yes(spot.inside),
        "sh_camera" => yes(spot.seen),
        _ => vec![0.0; KNOWN.iter().find(|k| k.0 == name).map_or(3, |k| k.2.size())],
    };
    all.into_iter().map(|x| x as f32).collect()
}

/// All numbers of a look at a place, those that formulas give as `geometry` works them out.
fn worked_out(given: &[(Slot, Formula)], reliefs: &[Relief], look: &[f32], spot: &Spot) -> [f64; LOOK_SLOTS] {
    let mut v: [f64; LOOK_SLOTS] = std::array::from_fn(|k| f64::from(look[k]));
    let numbers: Vec<Formula> = given.iter().map(|(_, f)| f.clone()).collect();
    let places = reliefs.iter().map(|r| r.place.sized(3));
    let all: Vec<Formula> = numbers.into_iter().chain(places).collect();
    let ready = at_a_surface(&all);
    let reads: Vec<Vec<f32>> = (0..ready.attributes())
        .map(|which| known(ready.attribute(which).unwrap_or_default(), spot))
        .collect();
    let reads: Vec<Numbers> = reads
        .iter()
        .map(|x| Numbers {
            numbers: x,
            size: x.len(),
        })
        .collect();
    let made = ready.run(0, 1, 1, &reads);
    let (numbers, places) = made.split_at(given.len());
    for ((slot, _), x) in given.iter().zip(numbers) {
        v[slot.0 as usize] = f64::from(x[0]);
    }
    for (relief, place) in reliefs.iter().zip(places) {
        let single = |x: V3| x.map(f64::from);
        let (slope, lost) = relief_at(
            relief,
            std::array::from_fn(|k| f64::from(place[k])),
            single(relief.scale),
            spot,
        );
        for k in 0..3 {
            v[Slot::SLOPE.0 as usize + k] += slope[k];
            v[Slot::LOST.0 as usize + k] += lost[k];
        }
    }
    v
}

/// How much the slope of the noise differs along one axis, squared, where a wave is 1 long.
pub(crate) const NOISE_SLOPE: f64 = 0.48;

/// The slopes of a relief, and those of its octaves that are too fine to see.
fn relief_at(relief: &Relief, place: P, scale: P, spot: &Spot) -> (P, P) {
    let at = plus(times(place, scale), relief.offset.map(f64::from));
    // what the eye sees as one is an ellipse on the surface, longer the more aslant it looks
    let slant = dot(spot.eye, spot.up).max(0.05);
    let along = plus(spot.eye, scaled(spot.up, -dot(spot.eye, spot.up)));
    let along = scaled(along, 1.0 / (slant * dot(along, along).max(1.0e-12).sqrt()));
    let along = if slant > 0.99999 { [0.0; 3] } else { along };
    let long = |w: P| dot(times(w, scale), times(w, scale));
    let across = beside(spot.up);
    let other = cross(spot.up, across);
    let wide = spot.wide * (long(along) + long(across).max(long(other))).sqrt();
    let (mut slope, mut lost) = ([0.0; 3], [0.0; 3]);
    let (mut much, mut fine) = (f64::from(relief.high), 1.0);
    for _ in 0..relief.octaves.min(8) {
        let s = sane((wide * fine - 0.25) / 0.75, 0.0, 1.0);
        let seen = 1.0 - s * s * (3.0 - 2.0 * s);
        if seen > 0.0 {
            let (_, d) = noise(scaled(at, fine));
            slope = plus(slope, scaled(times(d, scale), much * fine * seen));
        }
        lost = plus(
            lost,
            each(scale, |s| NOISE_SLOPE * (s * much * fine).powi(2) * (1.0 - seen * seen)),
        );
        much *= f64::from(relief.roughness);
        fine *= 2.0;
    }
    (slope, lost)
}

/// Perlin's noise as Blender has it, and its slopes.
pub(crate) fn noise(p: P) -> (f64, P) {
    // so far out there is no noise left in the numbers
    let p = each(p, |x| if x.abs() < 1.0e6 { x } else { 0.0 });
    let cell = each(p, f64::floor);
    let f = both(p, cell, |p, c| p - c);
    let fade = each(f, |t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
    let steep = each(f, |t| 30.0 * t * t * (t * (t - 2.0) + 1.0));
    let (mut sum, mut slope) = (0.0, [0.0; 3]);
    for corner in 0..8 {
        let on: [usize; 3] = [corner & 1, corner >> 1 & 1, corner >> 2];
        let h = hash(std::array::from_fn(|k| {
            (cell[k] as i32).wrapping_add(on[k] as i32) as u32
        }));
        let way = pushes(h);
        let d: P = std::array::from_fn(|k| f[k] - on[k] as f64);
        let value = dot(way, d);
        let w: P = std::array::from_fn(|k| if on[k] == 1 { fade[k] } else { 1.0 - fade[k] });
        let s: P = std::array::from_fn(|k| if on[k] == 1 { steep[k] } else { -steep[k] });
        let all = w[0] * w[1] * w[2];
        sum += all * value;
        let turns = [s[0] * w[1] * w[2], w[0] * s[1] * w[2], w[0] * w[1] * s[2]];
        slope = plus(slope, plus(scaled(way, all), scaled(turns, value)));
    }
    (0.982 * sum, scaled(slope, 0.982))
}

/// Which way a corner of the noise pushes.
fn pushes(h: u32) -> P {
    let h = h & 15;
    let mut way = [0.0; 3];
    let u = usize::from(h >= 8);
    let v = if h < 4 {
        1
    } else if h == 12 || h == 14 {
        0
    } else {
        2
    };
    way[u] += if h & 1 != 0 { -1.0 } else { 1.0 };
    way[v] += if h & 2 != 0 { -1.0 } else { 1.0 };
    way
}

/// Bob Jenkins' last mix, as Blender uses it.
fn hash([kx, ky, kz]: [u32; 3]) -> u32 {
    let start = 0xdead_beef_u32.wrapping_add((3 << 2) + 13);
    let (mut a, mut b, mut c) = (start.wrapping_add(kx), start.wrapping_add(ky), start.wrapping_add(kz));
    let step = |x: &mut u32, y: u32, r: u32| *x = (*x ^ y).wrapping_sub(y.rotate_left(r));
    step(&mut c, b, 14);
    step(&mut a, c, 11);
    step(&mut b, a, 25);
    step(&mut c, b, 16);
    step(&mut a, c, 4);
    step(&mut b, a, 14);
    step(&mut c, b, 24);
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{Lobe, Look, Mixed, Mixture, OpenPbr, Principled};
    use crate::placed::{SubjectThere, sent};
    use crate::subject::{Form, Rows, Subject, Thing};
    use orrastra_geometry::{Coat, Fractal, Math, MathTwo, RowMath, ValueKind};
    use orrastra_gpu::{Buffer, Card, Compute, Memory, Turns};

    /// White things in a white room can't be told from the room: no layer makes light, and none loses more than is said here. Brushed metal
    /// keeps less, as the tables know only one roughness.
    #[test]
    fn no_light_is_made_or_lost() {
        let principled = |change: &dyn Fn(&mut Principled)| {
            let mut p = Principled {
                base_color: [1.0; 3],
                ..Default::default()
            };
            change(&mut p);
            Material::new(Look::Principled(p))
        };
        let open_pbr = |change: &dyn Fn(&mut OpenPbr)| {
            let mut p = OpenPbr {
                base_color: [1.0; 3],
                subsurface_color: [1.0; 3],
                ..Default::default()
            };
            change(&mut p);
            Material::new(Look::OpenPbr(p))
        };
        let all = [
            ("chalk", 0.01, Material::plain([1.0; 3])),
            (
                "clay",
                0.01,
                principled(&|p| {
                    p.diffuse_roughness = 1.0;
                    p.specular_ior_level = 0.0;
                }),
            ),
            ("plastic", 0.01, principled(&|_| ())),
            (
                "mirror",
                0.01,
                principled(&|p| {
                    p.metallic = 1.0;
                    p.roughness = 0.0;
                }),
            ),
            (
                "metal",
                0.01,
                principled(&|p| {
                    p.metallic = 1.0;
                }),
            ),
            (
                "rough metal",
                0.01,
                principled(&|p| {
                    p.metallic = 1.0;
                    p.roughness = 1.0;
                }),
            ),
            (
                "brushed metal",
                0.05,
                principled(&|p| {
                    p.metallic = 1.0;
                    p.roughness = 0.4;
                    p.anisotropic = 0.8;
                }),
            ),
            (
                "glass",
                0.01,
                principled(&|p| {
                    p.transmission_weight = 1.0;
                    p.roughness = 0.0;
                }),
            ),
            (
                "rough glass",
                0.01,
                principled(&|p| {
                    p.transmission_weight = 1.0;
                }),
            ),
            (
                "pane",
                0.01,
                principled(&|p| {
                    p.transmission_weight = 1.0;
                    p.roughness = 0.0;
                    p.thin_wall = true;
                }),
            ),
            (
                "frosted pane",
                0.01,
                principled(&|p| {
                    p.transmission_weight = 1.0;
                    p.thin_wall = true;
                }),
            ),
            (
                "leaf",
                0.01,
                principled(&|p| {
                    p.subsurface_weight = 1.0;
                    p.thin_wall = true;
                    p.subsurface_anisotropy = 0.3;
                }),
            ),
            (
                "coat",
                0.01,
                principled(&|p| {
                    p.coat_weight = 1.0;
                    p.coat_roughness = 0.3;
                }),
            ),
            (
                "velvet",
                0.01,
                principled(&|p| {
                    p.sheen_weight = 1.0;
                }),
            ),
            (
                "film",
                0.01,
                principled(&|p| {
                    p.metallic = 1.0;
                    p.thin_film_thickness = 400.0;
                }),
            ),
            (
                "holes",
                0.01,
                principled(&|p| {
                    p.alpha = 0.5;
                }),
            ),
            (
                "all at once",
                0.05,
                principled(&|p| {
                    p.coat_weight = 0.5;
                    p.sheen_weight = 0.5;
                    p.metallic = 0.5;
                    p.transmission_weight = 0.5;
                    p.thin_film_thickness = 300.0;
                }),
            ),
            ("OpenPBR", 0.01, open_pbr(&|_| ())),
            (
                "its coat",
                0.01,
                open_pbr(&|p| {
                    p.coat_weight = 1.0;
                    p.coat_roughness = 0.2;
                }),
            ),
            (
                "its glass",
                0.01,
                open_pbr(&|p| {
                    p.transmission_weight = 1.0;
                }),
            ),
            (
                "rough glass that bends nothing",
                0.01,
                principled(&|p| {
                    p.transmission_weight = 1.0;
                    p.roughness = 1.0;
                    p.ior = 1.0;
                }),
            ),
            (
                "its film on a pane below a coat",
                0.01,
                open_pbr(&|p| {
                    p.transmission_weight = 1.0;
                    p.specular_ior = 1.1;
                    p.geometry_thin_walled = true;
                    p.thin_film_weight = 1.0;
                    p.coat_weight = 1.0;
                }),
            ),
            (
                "its dust",
                0.01,
                open_pbr(&|p| {
                    p.fuzz_weight = 1.0;
                }),
            ),
        ];
        for (name, lost, m) in &all {
            for (inside, cos) in [(false, 1.0), (false, 0.5), (false, 0.1), (true, 0.9), (true, 0.5)] {
                let spot = Spot {
                    place: [0.3, 0.2, 0.0],
                    up: [0.0, 0.0, 1.0],
                    eye: [f64::sqrt(1.0 - cos * cos), 0.0, cos],
                    wide: 0.0,
                    inside,
                    seen: true,
                    pick: 0.0,
                    outside: 1.0,
                };
                let (surface, mut dice, many) = (m.at(&spot), Dice(3), 60000);
                let light = (0..many)
                    .filter_map(|_| surface.goes_on([dice.number(), dice.number()], dice.number()))
                    .map(|way| mean(way.share) / f64::from(many))
                    .sum::<f64>();
                assert!(
                    light < 1.01 && light > 0.99 - lost,
                    "{name} from {cos}, inside {inside}: {light}"
                );
            }
        }
    }

    crate::paths::shared!(Question {
        own: [f32; 3],
        up: [f32; 3],
        eye: [f32; 3],
        to: [f32; 3],
        wide: f32,
        material: u32,
        inside: u32,
        u: [f32; 2],
        which: f32,
        pick: f32,
        outside: f32,
    });

    crate::paths::shared!(Answer {
        light: [f32; 3],
        chance: f32,
        way: [f32; 3],
        way_chance: f32,
        share: [f32; 3],
        straight: u32,
        open: [f32; 3],
        glow: [f32; 3],
    });

    crate::paths::shared!(Asks {
        subject: u64,
        questions: u64,
        answers: u64,
        many: u32,
        spare: u32,
    });

    /// Numbers by chance, the same each time.
    struct Dice(u64);

    impl Dice {
        fn number(&mut self) -> f64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
        }
        /// Often one of the two ends, where things go wrong.
        fn share(&mut self) -> f32 {
            match self.number() {
                x if x < 0.35 => 0.0,
                x if x > 0.85 => 1.0,
                _ => self.number() as f32,
            }
        }
        fn color(&mut self) -> V3 {
            std::array::from_fn(|_| self.share())
        }
        fn between(&mut self, low: f64, high: f64) -> f32 {
            (low + (high - low) * self.number()) as f32
        }
        fn way(&mut self) -> P {
            loop {
                let v: P = std::array::from_fn(|_| 2.0 * self.number() - 1.0);
                if (0.01..1.0).contains(&dot(v, v)) {
                    return unit(v);
                }
            }
        }
        fn look(&mut self) -> Look {
            if self.number() < 0.5 {
                return Look::Principled(Principled {
                    base_color: self.color(),
                    metallic: self.share(),
                    roughness: self.share(),
                    ior: self.between(0.6, 3.0),
                    alpha: 1.0 - self.share() * 0.5,
                    thin_wall: self.number() < 0.3,
                    diffuse_roughness: self.share(),
                    subsurface_weight: self.share(),
                    subsurface_radius: self.color(),
                    subsurface_scale: self.share(),
                    subsurface_anisotropy: self.between(-1.0, 1.0),
                    specular_ior_level: self.share(),
                    specular_tint: self.color(),
                    anisotropic: self.share(),
                    anisotropic_rotation: self.share(),
                    transmission_weight: self.share(),
                    transmission_depth: f32::from(self.number() < 0.3),
                    transmission_scatter: [0.0; 3],
                    transmission_scatter_anisotropy: 0.0,
                    transmission_dispersion_scale: 0.0,
                    transmission_dispersion_abbe_number: 20.0,
                    coat_weight: self.share(),
                    coat_roughness: self.share(),
                    coat_ior: self.between(1.0, 2.5),
                    coat_tint: self.color(),
                    sheen_weight: self.share(),
                    sheen_roughness: self.share(),
                    sheen_tint: self.color(),
                    emission_color: self.color(),
                    emission_strength: self.share(),
                    thin_film_thickness: self.share() * self.between(0.0, 2000.0),
                    thin_film_ior: self.between(1.0, 2.5),
                });
            }
            Look::OpenPbr(OpenPbr {
                base_weight: self.share(),
                base_color: self.color(),
                base_metalness: self.share(),
                base_diffuse_roughness: self.share(),
                specular_weight: self.share(),
                specular_color: self.color(),
                specular_roughness: self.share(),
                specular_roughness_anisotropy: self.share(),
                specular_ior: self.between(1.0, 3.0),
                transmission_weight: self.share(),
                transmission_depth: f32::from(self.number() < 0.3),
                transmission_scatter: [0.0; 3],
                transmission_scatter_anisotropy: 0.0,
                transmission_dispersion_scale: 0.0,
                transmission_dispersion_abbe_number: 20.0,
                transmission_color: self.color(),
                subsurface_weight: self.share(),
                subsurface_color: self.color(),
                subsurface_radius: self.share(),
                subsurface_radius_scale: self.color(),
                subsurface_scatter_anisotropy: self.between(-1.0, 1.0),
                coat_weight: self.share(),
                coat_color: self.color(),
                coat_roughness: self.share(),
                coat_roughness_anisotropy: self.share(),
                coat_ior: self.between(1.0, 2.5),
                coat_darkening: self.share(),
                fuzz_weight: self.share(),
                fuzz_color: self.color(),
                fuzz_roughness: self.share(),
                thin_film_weight: self.share(),
                thin_film_thickness: self.between(0.0, 2.0),
                thin_film_ior: self.between(1.0, 2.5),
                emission_luminance: self.between(0.0, 2000.0),
                emission_color: self.color(),
                geometry_opacity: 1.0 - self.share() * 0.5,
                geometry_thin_walled: self.number() < 0.3,
            })
        }
        fn material(&mut self) -> Material {
            if self.number() < 0.7 {
                return self.one_material();
            }
            let parts = (0..=(self.number() * 4.0) as u32).map(|_| Mixed {
                much: match self.number() {
                    x if x < 0.2 => 0.0.into(),
                    x if x < 0.6 => Formula::number(x),
                    x => Formula::fixed(&[x, 0.2, 0.7], ValueKind::Color),
                },
                of: self.one_material(),
            });
            let parts = parts.collect();
            let color = || Formula::fixed(&[0.5, 0.3, 0.1], ValueKind::Color);
            let mixture = Mixture {
                parts,
                open: Some(color()),
                glow: Some(color()),
                bend: Some(Formula::vector([0.2, -0.1, 0.05])),
            };
            Material {
                mixture: Some(mixture),
                hidden_back: self.number() < 0.1,
                bumps_as_they_are: self.number() < 0.3,
                ..Material::new(Look::Principled(Principled::default()))
            }
        }
        fn one_material(&mut self) -> Material {
            let mut m = Material::new(self.look());
            m.hidden_back = self.number() < 0.1;
            m.lobe = match (self.number() * 10.0) as u32 {
                0 => Lobe::Refraction,
                1 => Lobe::Toon,
                2 => Lobe::ToonShine,
                _ => Lobe::All,
            };
            if self.number() < 0.3 {
                let way = |name| Formula::attribute(name, ValueKind::Vector, [0.0; 3]);
                m.set(Slot::NORMAL, way("sh_ng") + way("sh_view") * self.number());
                m.set(Slot::COAT_NORMAL, way("sh_ng") - way("sh_view") * 0.5);
            }
            if self.number() < 0.5 {
                let place = Formula::attribute("sh_own", ValueKind::Vector, [0.0; 3]);
                let scale: V3 = std::array::from_fn(|_| self.between(1.0, 60.0));
                let offset = std::array::from_fn(|_| self.between(0.0, 9.0));
                let (octaves, roughness) = (self.between(1.0, 9.0) as u32, self.between(0.2, 0.8));
                m.reliefs.push(Relief {
                    place: place.clone(),
                    scale,
                    offset,
                    octaves,
                    roughness,
                    high: self.between(0.0, 0.01),
                });
                let far = |v: V3| Formula::vector(v.map(f64::from));
                let at = &place * far(scale.map(|s| s * 0.1)) + far(offset);
                let layers = [f64::from(octaves), f64::from(roughness), 2.0, 0.0, 0.0, 0.0].map(Formula::number);
                let from: Vec<&Formula> = layers.iter().chain([&at]).collect();
                let n = Formula::rows(RowMath::Noise(Fractal::Fbm, false), &from, ValueKind::Number);
                let a = ((&n + 0.3) / 0.6).max(0.0).min(1.0);
                let c = n.math(Math::Exponent) * 0.7;
                let d = (&a + &n).max(&a).min(0.7);
                m.set(
                    Slot::BASE_COLOR,
                    Formula::join([c.clone(), d, a.with(MathTwo::Power, 0.7)]),
                );
                m.set(Slot::ALPHA, &a + (c - &a) * 0.7);
                m.set(Slot::ROUGHNESS, a);
            }
            m
        }
    }

    fn ask(card: &std::sync::Arc<Card>, materials: Vec<Material>, place: Rows, questions: &[Question]) -> Vec<Answer> {
        let mut turns = Turns::new(card).unwrap();
        let first = crate::programs::First::new(card).unwrap();
        let program = Compute::new(card, orrastra_gpu::code!("surfaces_formulas_glass"), "ask").unwrap();
        let forms = Form::all_of(&crate::trials::block([1.0; 3]));
        let subject = Subject {
            forms: forms.into_iter().map(|(form, _)| form).collect(),
            things: vec![Thing {
                form: 0,
                place,
                material: 0,
                id: 0,
                object: 0,
            }],
            materials,
            ..Default::default()
        };
        let mut recipes = crate::recipes::Recipes::new(first.sorting);
        let mut plains = crate::plain::Plains::default();
        let wires = Default::default();
        let mut pictures = Default::default();
        let there = SubjectThere::new(
            card,
            &mut turns,
            &mut recipes,
            &mut plains,
            &mut pictures,
            &mut Default::default(),
            &subject,
            [0.0; 3],
            64,
            wires,
        )
        .unwrap();
        let told = sent(card, &mut turns, bytemuck::bytes_of(&there.told)).unwrap();
        let asked = sent(card, &mut turns, bytemuck::cast_slice(questions)).unwrap();
        let bytes = size_of_val(questions) / size_of::<Question>() * size_of::<Answer>();
        let answers = Buffer::new(card, bytes as u64, Memory::Read).unwrap();
        let mut work = turns.begin(std::time::Duration::MAX).unwrap().unwrap();
        let many = questions.len() as u32;
        let asks = Asks {
            subject: told.address(),
            questions: asked.address(),
            answers: answers.address(),
            many,
            spare: 0,
        };
        work.compute(&program, &asks, [many.div_ceil(64), 1, 1]);
        work.send().unwrap();
        drop(turns.begin(std::time::Duration::MAX).unwrap());
        turns.finish().unwrap();
        answers.read()
    }

    /// White things of all kinds, mixed by chance: none gives more than it gets. (Of many more, about one in 5000 does, by up to a fifth and
    /// near grazing, as the tables are for one lobe at a time.)
    #[test]
    fn no_mixture_makes_light() {
        let mut dice = Dice(21);
        for _ in 0..3000 {
            let mut look = dice.look();
            match &mut look {
                Look::Principled(p) => {
                    p.base_color = [1.0; 3];
                    (p.specular_tint, p.coat_tint, p.sheen_tint) = ([1.0; 3], [1.0; 3], [1.0; 3]);
                    p.ior = if dice.number() < 0.2 {
                        1.0
                    } else {
                        dice.between(1.0, 3.0)
                    };
                }
                Look::OpenPbr(p) => {
                    (p.base_weight, p.base_color, p.specular_color) = (1.0, [1.0; 3], [1.0; 3]);
                    (p.transmission_color, p.subsurface_color) = ([1.0; 3], [1.0; 3]);
                    (p.coat_color, p.fuzz_color) = ([1.0; 3], [1.0; 3]);
                }
            }
            let cos = [1.0, 0.7, 0.4, 0.15, 0.04][(dice.number() * 5.0) as usize];
            let spot = Spot {
                place: [0.3, 0.2, 0.0],
                up: [0.0, 0.0, 1.0],
                eye: [f64::sqrt(1.0 - cos * cos), 0.0, cos],
                wide: 0.0,
                inside: dice.number() < 0.4,
                seen: true,
                pick: 0.0,
                outside: 1.0,
            };
            let m = Material::new(look);
            let (surface, many) = (m.at(&spot), 2000.0);
            let (mut light, mut squares) = (0.0, 0.0);
            for _ in 0..many as u32 {
                let way = surface.goes_on([dice.number(), dice.number()], dice.number());
                let share = way.map_or(0.0, |w| mean(w.share));
                assert!(share >= 0.0, "{m:?} from {cos}: {share}");
                light += share / many;
                squares += share * share;
            }
            let grain = squares.sqrt() / many;
            assert!(light < 1.05 + 4.0 * grain, "{m:?} from {cos}: {light}");
        }
    }

    /// However many parts answer in turn, all together they give what each gives by itself, as often as there is of it.
    #[test]
    fn a_mixture_is_the_sum_of_its_parts() {
        let mut dice = Dice(5);
        for _ in 0..40 {
            let parts: Vec<(P, Material)> = (0..3)
                .map(|_| ([dice.number(), dice.number(), dice.number()], dice.one_material()))
                .collect();
            let part = |(much, of): &(P, Material)| Mixed {
                much: Formula::fixed(much, ValueKind::Color),
                of: of.clone(),
            };
            let all = Material {
                mixture: Some(Mixture {
                    parts: parts.iter().map(part).collect(),
                    open: Some(0.25.into()),
                    glow: Some(0.5.into()),
                    ..Default::default()
                }),
                ..Material::plain([0.0; 3])
            };
            let mut spot = Spot {
                place: [0.3, 0.2, 0.0],
                up: [0.0, 0.0, 1.0],
                eye: unit([0.4, 0.1, 0.5]),
                wide: 0.0,
                inside: false,
                seen: true,
                pick: 0.0,
                outside: 1.0,
            };
            let to = unit([dice.number() - 0.5, dice.number() - 0.5, dice.number() - 0.3]);
            let told = |s: &Surface| [s.gives(to).0, s.glow, s.open];
            let mut wants = [[0.0; 3], [0.5; 3], [0.25; 3]];
            for (much, of) in &parts {
                let of = Material {
                    hidden_back: false,
                    ..of.clone()
                };
                let own = told(&of.at(&spot));
                wants = std::array::from_fn(|i| plus(wants[i], times(*much, own[i])));
            }
            let (mut sum, many) = ([[0.0; 3]; 3], 2000);
            for i in 0..many {
                spot.pick = (f64::from(i) + 0.5) / f64::from(many);
                let own = told(&all.at(&spot));
                sum = std::array::from_fn(|k| plus(sum[k], scaled(own[k], 1.0 / f64::from(many))));
            }
            for (sum, wants) in sum.iter().flatten().zip(wants.iter().flatten()) {
                assert!((sum - wants).abs() < 0.01 * (1.0 + wants), "{sum} for {wants}");
            }
        }
    }

    /// Parts that stand on different sides, as a shine on a relief and a coat above it, must not answer for each other's ways.
    #[test]
    fn ways_are_taken_as_often_as_it_is_said() {
        const HEIGHTS: usize = 10;
        let (mut tried, mut off) = (0, 0);
        for i in 0..300 {
            let mut dice = Dice(1000 * i as u64);
            let m = dice.material();
            let cos = [0.25_f64, 0.6, 0.95][i % 3];
            let spot = Spot {
                place: [0.3, 0.2, 0.0],
                up: [0.0, 0.0, 1.0],
                eye: [(1.0 - cos * cos).sqrt(), 0.0, cos],
                wide: 0.0,
                inside: dice.number() < 0.4,
                seen: true,
                pick: dice.number(),
                outside: 1.0,
            };
            let surface = m.at(&spot);
            let narrow = |parts: &[usize], alpha: [f64; 2]| {
                parts.iter().any(|p| surface.parts[*p] > 0.0) && alpha[0].min(alpha[1]) < 0.15
            };
            if narrow(&[COAT], surface.coat_facets.alpha)
                || narrow(&[SHINE, GLASS], surface.facets.alpha)
                || narrow(&[PANE], [surface.behind_alpha; 2])
                || narrow(&[GLASS], [(surface.glass_ior - 1.0).abs(); 2])
            {
                continue; // than the sum below can see
            }
            tried += 1;
            // summed over all directions, evenly
            let (high, around) = (200, 200);
            let each = 4.0 * PI / f64::from(high * around);
            let (mut said, mut light) = ([0.0; HEIGHTS], [0.0; HEIGHTS]);
            for a in 0..high {
                let z = 2.0 * (f64::from(a) + 0.5) / f64::from(high) - 1.0;
                for b in 0..around {
                    let turn = 2.0 * PI * (f64::from(b) + 0.5) / f64::from(around);
                    let r = (1.0 - z * z).sqrt();
                    let (l, chance) = surface.gives([r * turn.cos(), r * turn.sin(), z]);
                    let at = a as usize * HEIGHTS / high as usize;
                    said[at] += chance * each;
                    light[at] += mean(l) * each;
                }
            }
            let many = 20_000;
            let (mut taken, mut brought) = ([0.0; HEIGHTS], [0.0; HEIGHTS]);
            for _ in 0..many {
                let (u, which) = ([dice.number(), dice.number()], dice.number());
                let Some(way) = surface.goes_on(u, which).filter(|w| w.chance < ONLY_WAY) else {
                    continue;
                };
                let at = ((way.to[2] + 1.0) * 0.5 * HEIGHTS as f64) as usize;
                taken[at.min(HEIGHTS - 1)] += 1.0 / f64::from(many);
                brought[at.min(HEIGHTS - 1)] += mean(way.share) / f64::from(many);
            }
            for k in 0..HEIGHTS {
                if (taken[k] - said[k]).abs() > 0.02 || (brought[k] - light[k]).abs() > 0.02 {
                    off += 1;
                    println!(
                        "{i} height {k}: {} for {}, light {} for {}",
                        taken[k], said[k], brought[k], light[k]
                    );
                }
            }
        }
        println!("{tried} tried");
        assert!(tried > 50 && off == 0);
    }

    /// The card's answers are those of this file, for materials nobody would make, on a thing that is turned and small.
    #[test]
    fn the_card_answers_the_same() {
        let card = std::sync::Arc::new(Card::open(None).unwrap());
        let mut some = Dice(7);
        let materials: Vec<_> = (0..400).map(|_| some.material()).collect();
        let x = some.way();
        let y = beside(x);
        let axes = [x, y, cross(x, y)];
        let sizes = [0.001, 0.002, 0.0005];
        let place: Rows =
            std::array::from_fn(|r| std::array::from_fn(|c| if c < 3 { axes[c][r] * sizes[c] } else { 0.5 }));
        let (mut spots, mut questions) = (vec![], vec![]);
        let world = |v: P| (0..3).fold([0.0; 3], |sum, k| plus(sum, scaled(axes[k], v[k])));
        for i in 0..materials.len() * 40 {
            let (up, mut eye, to) = (some.way(), some.way(), some.way());
            if dot(up, eye) < 0.0 {
                eye = scaled(eye, -1.0);
            }
            let place: P = std::array::from_fn(|_| some.number() - 0.5);
            let spot = Spot {
                place,
                up,
                eye,
                wide: 0.03 * some.number().powi(3),
                inside: some.number() < 0.4,
                seen: true,
                pick: some.number(),
                // most things stand in air, others in a drink or in glass
                outside: [1.0, 1.0, 1.33, 1.8][(some.number() * 4.0) as usize],
            };
            let single = |v: P| v.map(|x| x as f32);
            let question = Question {
                own: std::array::from_fn(|k| (place[k] / sizes[k]) as f32),
                up: single(world(up)),
                eye: single(world(eye)),
                to: single(world(to)),
                wide: spot.wide as f32,
                material: (i / 40) as u32,
                inside: spot.inside.into(),
                u: [some.number() as f32, some.number() as f32],
                which: some.number() as f32,
                pick: spot.pick as f32,
                outside: spot.outside as f32,
            };
            spots.push((spot, to));
            questions.push(question);
        }
        let answers = ask(&card, materials.clone(), place, &questions);
        let mut off = [0; 5];
        for ((q, a), (spot, to)) in questions.iter().zip(&answers).zip(&spots) {
            let m = &materials[q.material as usize];
            let surface = m.at(spot);
            let (light, chance) = surface.gives(*to);
            let near = |a: P, b: [f32; 3], fine: f64| {
                (0..3).all(|k| (a[k] - f64::from(b[k])).abs() <= fine * (1.0 + a[k].abs().max(largest(a))))
            };
            let mut wrong = |k: usize, fine: bool, what: String| {
                if !fine {
                    off[k] += 1;
                    if off[k] < 4 {
                        println!("{k}: {what} {q:?} {m:?}\n");
                    }
                }
            };
            wrong(0, near(light, a.light, 0.01), format!("{light:?} {:?}", a.light));
            wrong(
                1,
                near([chance; 3], [a.chance; 3], 0.01),
                format!("{chance} {}", a.chance),
            );
            // what a shadow ray is told
            let flags = m.packed().flags;
            let open = if m.hidden_back_shadows && spot.inside {
                [1.0; 3]
            } else if flags & flags::OPEN_SHADOWS == 0 {
                [0.0; 3]
            } else {
                // a shadow ray is told of all parts at once, unless one is clear
                let unseen = Spot { seen: false, ..*spot };
                match m.mixture.as_ref().filter(|_| flags & flags::THIN == 0) {
                    Some(all) => all.parts.iter().fold([0.5, 0.3, 0.1], |sum, part| {
                        let only = Material {
                            mixture: Some(Mixture {
                                parts: vec![part.clone()],
                                ..Default::default()
                            }),
                            ..m.clone()
                        };
                        plus(sum, only.at(&unseen).open)
                    }),
                    None => m.at(&unseen).open,
                }
            };
            wrong(2, near(open, a.open, 0.001), format!("{open:?} {:?}", a.open));
            wrong(
                3,
                near(surface.glow, a.glow, 0.001),
                format!("{:?} {:?}", surface.glow, a.glow),
            );
            let way = surface.goes_on(q.u.map(f64::from), f64::from(q.which));
            let share = way.map_or([0.0; 3], |w| w.share);
            wrong(4, near(share, a.share, 0.02), format!("{way:?} {a:?}"));
        }
        println!("{off:?} of {}", questions.len());
        assert!(off.iter().all(|o| *o * 1000 < questions.len()));
    }

    /// Everything a formula can do comes out on the card as `geometry` works it out, whose answers are held to Blender's. In the glow, which
    /// is never below 0: so each number goes there twice, once turned round.
    #[test]
    fn formulas_are_worked_out_on_the_card() {
        use orrastra_geometry::{BitMath, Compare, Dots, Feature, Metric, Picture, SpotPart, Tiles, VoronoiPart, Wrap};
        let place = Formula::attribute("sh_own", ValueKind::Vector, [0.0; 3]);
        let [x, y, z] = place.picks();
        let mut all: Vec<(String, Formula)> = vec![];
        let far = &x * 7.0;
        use Math::*;
        for how in [
            Negate, Absolute, Sign, Floor, Ceil, Round, Fraction, Root, Exponent, Logarithm, Sine, Cosine, Tangent,
            Arcsine, Arccosine, Arctangent,
        ] {
            all.push((format!("{how:?}"), far.math(how)));
        }
        use MathTwo as Two;
        let two = [
            Two::Add,
            Two::Subtract,
            Two::Multiply,
            Two::Divide,
            Two::Minimum,
            Two::Maximum,
            Two::Power,
            Two::Modulo,
            Two::Arctangent,
        ];
        for how in two {
            all.push((format!("{how:?}"), far.with(how, (&y * 2.0).abs())));
        }
        use Compare as Is;
        let (a, b) = (far.math(Round), (&y * 7.0).math(Round));
        for how in [
            Is::Less,
            Is::LessEqual,
            Is::Greater,
            Is::GreaterEqual,
            Is::Equal,
            Is::NotEqual,
            Is::And,
            Is::Or,
        ] {
            all.push((format!("{how:?}"), a.is(how, &b).choose(&x, &y)));
        }
        let whole = |f: &Formula| (f * 40.0).math(Round);
        use BitMath as Bits;
        let bits = [
            Bits::And,
            Bits::Or,
            Bits::ExclusiveOr,
            Bits::Not,
            Bits::Shift,
            Bits::Rotate,
            Bits::GreatestDivisor,
            Bits::LeastMultiple,
        ];
        for how in bits {
            all.push((
                format!("{how:?}"),
                Formula::rows(RowMath::Bits(how), &[&whole(&x), &whole(&y)], ValueKind::Whole),
            ));
        }
        let power = Formula::rows(RowMath::Bits(Bits::Power), &[&a, &b], ValueKind::Whole);
        all.push(("whole power".into(), power));
        let mut row = |name: String, how: RowMath, from: &[&Formula], kind: ValueKind| {
            all.push((name, Formula::rows(how, from, kind)));
        };
        row("Random".into(), RowMath::Random, &[&whole(&x)], ValueKind::Number);
        let number = |x: f64| Formula::number(x);
        // each texture in all its dimensions; in one, Blender reads W
        for many in 1..=4 {
            let at = Formula::together(&[&x * 9.0, &y * 9.0, &z * 9.0, &x * 5.0 + 3.0][..many]);
            row(format!("White {many}"), RowMath::White, &[&at], ValueKind::Number);
            row(
                format!("White color {many}"),
                RowMath::WhiteColor,
                &[&at],
                ValueKind::Color,
            );
            for kind in [
                Fractal::Fbm,
                Fractal::Multifractal,
                Fractal::Hybrid,
                Fractal::Ridged,
                Fractal::Hetero,
            ] {
                for (detail, much, normalize) in [(2.6, 0.0, true), (3.0, 0.7, false)] {
                    let layers = [detail, 0.6, 2.1, 0.8, 1.2, much].map(number);
                    let from: Vec<&Formula> = layers.iter().chain([&at]).collect();
                    let name = format!("{kind:?} {many} {much}");
                    row(name.clone(), RowMath::Noise(kind, normalize), &from, ValueKind::Number);
                    row(
                        name + " color",
                        RowMath::NoiseColor(kind, normalize),
                        &from,
                        ValueKind::Color,
                    );
                }
            }
            for feature in [Feature::F1, Feature::F2, Feature::SmoothF1] {
                for metric in [
                    Metric::Euclidean,
                    Metric::Manhattan,
                    Metric::Chebychev,
                    Metric::Minkowski,
                ] {
                    for (part, size) in [
                        (VoronoiPart::Distance, 1),
                        (VoronoiPart::Color, 3),
                        (VoronoiPart::Place, 4),
                    ] {
                        let detail = if part == VoronoiPart::Color { 0.0 } else { 1.4 };
                        let set = [2.0, detail, 0.6, 2.1, 0.7, 1.5, 0.9].map(number);
                        let from: Vec<&Formula> = set.iter().chain([&at]).collect();
                        let kind = if size == 1 {
                            ValueKind::Number
                        } else {
                            ValueKind::Several(size)
                        };
                        let how = RowMath::Voronoi(feature, metric, part, size == 1);
                        row(format!("{feature:?} {metric:?} {part:?} {many}"), how, &from, kind);
                    }
                }
            }
            for (detail, normalize) in [(0.0, true), (1.4, false)] {
                let set = [detail, 0.6, 2.1, 0.9].map(number);
                let from: Vec<&Formula> = set.iter().chain([&at]).collect();
                row(
                    format!("Edge {many} {detail}"),
                    RowMath::VoronoiEdge(normalize),
                    &from,
                    ValueKind::Number,
                );
            }
            row(
                format!("Radius {many}"),
                RowMath::VoronoiRadius,
                &[&number(0.9), &at],
                ValueKind::Number,
            );
            if many == 2 || many == 3 {
                let set = [2.0, 0.6, 0.4, 0.3, -0.5, 0.8].map(number);
                let from: Vec<&Formula> = set.iter().chain([&at]).collect();
                row(format!("Gabor {many}"), RowMath::Gabor, &from, ValueKind::Vector);
            }
        }
        let at = Formula::together(&[&x * 3.0, &y * 3.0]);
        let wall = [0.05, 0.5, 0.1, 0.5, 0.25, 0.5, 0.7].map(number);
        let from: Vec<&Formula> = wall.iter().chain([&at]).collect();
        let how = RowMath::Brick {
            offset_every: 2,
            squash_every: 3,
        };
        row("Brick".into(), how, &from, ValueKind::Several(2));
        for sides in [2.0, 5.0, 5.4] {
            for much in [0.0, 0.4, 1.0] {
                for normalize in [false, true] {
                    let from = [&number(sides), &number(much), &at];
                    let name = format!("Radial {sides} {much} {normalize}");
                    row(name, RowMath::Radial(normalize), &from, ValueKind::Several(4));
                }
            }
        }
        for seed in [0, 7, u32::MAX - 3] {
            let at = &place * 5.0;
            row(format!("Grain {seed}"), RowMath::Grain(seed), &[&at], ValueKind::Number);
            for part in [SpotPart::Middle, SpotPart::Border, SpotPart::Shade] {
                let from = [&number(0.8), &at];
                row(
                    format!("{part:?} {seed}"),
                    RowMath::Spots(part, seed),
                    &from,
                    ValueKind::Number,
                );
            }
            let runs = [0.7, 0.5, 0.6, 0.05].map(number);
            let wall = [0.6, 0.8].map(number);
            let from: Vec<&Formula> = runs.iter().chain([&place]).chain(&wall).collect();
            for from_edges in [false, true] {
                let name = format!("Drips {from_edges} {seed}");
                row(name, RowMath::Drips(from_edges, seed), &from, ValueKind::Number);
            }
        }
        row(
            "Heat".into(),
            RowMath::Heat,
            &[&(&x * 9000.0 + 5000.0)],
            ValueKind::Color,
        );
        let table = RowMath::table((0..40).map(|i| ((i * 7) % 11) as f32).collect());
        row("Table".into(), table, &[&(&x + 0.5)], ValueKind::Number);
        let bytes: Vec<_> = (0..15).map(|i: u8| [i * 17, 255 - i * 9, i * 3, 200 + i]).collect();
        let picture = |dots| std::sync::Arc::new(Picture::new(5, dots));
        let dots = [
            picture(Dots::Bytes {
                all: bytes.into(),
                screen: true,
            }),
            picture(Dots::Reals(
                (0..15).map(|i| [i as f32, -0.5, 7.0 / (i + 1) as f32, 1.0]).collect(),
            )),
        ];
        for (i, one) in dots.iter().enumerate() {
            for wrap in [Wrap::Repeat, Wrap::Extend, Wrap::Clip, Wrap::Mirror] {
                for smooth in [false, true] {
                    let how = RowMath::picture(one.clone(), wrap, smooth);
                    row(
                        format!("Picture {i} {wrap:?} {smooth}"),
                        how,
                        &[&at],
                        ValueKind::Several(4),
                    );
                }
            }
        }
        let tiles = [(1001, dots[0].clone()), (1012, dots[1].clone())];
        let how = RowMath::tiles(std::sync::Arc::new(Tiles::new(tiles)), Wrap::Extend, true);
        let near = Formula::join([&x * 1.5 + 0.7, &x * 0.9 + 0.9, 0.0.into()]);
        row("Tiles".into(), how, &[&near], ValueKind::Several(4));

        let coat = std::sync::Arc::new(some_coat(&mut Dice(12)));
        let faces = Formula::join([&z + 0.1, &x - 0.05, &y * 1.1]);
        for channel in 0..3 {
            let how = RowMath::coat(coat.clone(), channel);
            row(format!("Coat {channel}"), how, &[&place, &faces], ValueKind::Several(4));
        }

        let mut materials = vec![];
        let mut names = vec![];
        for (name, f) in &all {
            for k in 0..f.size() {
                let one = f.pick(k);
                let mut m = Material::plain([0.0; 3]);
                m.set(Slot::EMISSION, Formula::join([one.clone(), -one, 0.0.into()]));
                assert_eq!(m.wrong(), None, "{name}");
                materials.push(m);
                names.push(format!("{name}, number {k}"));
            }
        }
        const PLACES: usize = 30;
        let mut dice = Dice(4);
        let spots: Vec<P> = (0..PLACES)
            .map(|_| std::array::from_fn(|_| dice.number() - 0.5))
            .collect();
        let up = [0.0, 0.0, 1.0];
        let question = |i: usize| Question {
            own: spots[i % PLACES].map(|x| x as f32),
            up,
            eye: up,
            to: up,
            material: (i / PLACES) as u32,
            ..Default::default()
        };
        let questions: Vec<_> = (0..materials.len() * PLACES).map(question).collect();
        let place = std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 }));
        let card = std::sync::Arc::new(Card::open(None).unwrap());
        let answers = ask(&card, materials.clone(), place, &questions);
        let mut off = std::collections::BTreeMap::new();
        for ((q, a), i) in questions.iter().zip(&answers).zip(0..) {
            let which = i / PLACES;
            let spot = Spot {
                place: q.own.map(f64::from),
                up: [0.0, 0.0, 1.0],
                eye: [0.0, 0.0, 1.0],
                wide: 0.0,
                inside: false,
                seen: true,
                pick: 0.0,
                outside: 1.0,
            };
            let m = &materials[which];
            let wants = worked_out(&m.given, &m.reliefs, &m.packed().values, &spot)[Slot::EMISSION.0 as usize];
            let got = f64::from(a.glow[0]) - f64::from(a.glow[1]);
            if (got - wants).abs() > 0.002 * (1.0 + wants.abs()) {
                off.entry(which).or_insert_with(Vec::new).push((q.own, wants, got));
            }
        }
        // where a texture jumps, one place in many may lie on the other side
        let off: Vec<_> = off.iter().filter(|(_, all)| all.len() > 1).collect();
        for (which, all) in &off {
            println!("{}: {} places, {:?}", names[**which], all.len(), all[0]);
        }
        assert!(off.is_empty(), "{} of {} differ", off.len(), names.len());
        assert_eq!(card.mistakes(), 0);
    }

    /// Paint in the cube from -0.5 to 0.5, by dice: channels 0 and 2 with one number each, 1 with three. One eighth has nothing, and
    /// two sides, some corners and some channels of the others are missing.
    fn some_coat(dice: &mut Dice) -> Coat {
        let low = (-0.5f32).to_bits();
        let mut words = vec![low, low, low, 1f32.to_bits(), 0b10, 6];
        words.extend([0; 8]);
        for part in 1..8 {
            let at = words.len();
            words[6 + part] = at as u32 | Coat::TILES;
            words.extend([0; 6]);
            let mut before = 0;
            for _ in 0..Coat::MASKS {
                let there = (dice.number() * 65536.0) as u32 | 0x0f0f;
                words.push(there | before << 16);
                before += there.count_ones();
            }
            for side in 0..4 {
                words[at + side] = words.len() as u32;
                let has = [0b111, 0b110, 0b011, 0b101][(side + part) % 4];
                words.push(has);
                let halves = before
                    * [2, 4, 2]
                        .iter()
                        .enumerate()
                        .map(|(c, n)| n * (has >> c & 1))
                        .sum::<u32>();
                // 0.5 to 2, whatever the last digits are
                let mut half = || 0x3800 + (dice.number() * 2048.0) as u32;
                words.extend((0..halves / 2).map(|_| half() | half() << 16));
            }
        }
        let (head, rest) = words.split_first_chunk().unwrap();
        let mut all = orrastra_geometry::Words::default();
        all.push(rest);
        Coat::new(*head, all)
    }

    /// The part of a relief that is too fine to see becomes roughness by how steep the noise is.
    #[test]
    fn the_noise_is_as_steep_as_it_is_said_to_be() {
        let (mut dice, many) = (Dice(5), 200_000);
        let mut sum = [0.0; 3];
        for _ in 0..many {
            let (_, slope) = noise(std::array::from_fn(|_| 1000.0 * dice.number()));
            sum = plus(sum, each(slope, |s| s * s / f64::from(many)));
        }
        assert!(sum.iter().all(|s| (s / NOISE_SLOPE - 1.0).abs() < 0.08), "{sum:?}");
    }

    /// Numbers nobody can mean, in every place a look has, typed or worked out: there is always an answer, and it is a number.
    #[test]
    fn a_broken_material_gives_numbers() {
        let card = std::sync::Arc::new(Card::open(None).unwrap());
        let mut dice = Dice(9);
        let mut materials = vec![];
        for slot in 0..crate::material::LOOK_SLOTS as u8 {
            for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -1.0, 0.0, 1.0e-40] {
                let mut m = dice.material();
                (m.given, m.reliefs) = (vec![], vec![]);
                // something that is worked out there, or it would be a constant
                m.set(
                    Slot(slot),
                    Formula::attribute("sh_camera", ValueKind::Number, [0.0; 3]) * f64::from(x),
                );
                materials.push(m);
            }
        }
        // the noise of nothing and of too much
        for x in [f32::NAN, f32::INFINITY, 1.0e30] {
            let mut m = dice.material();
            m.reliefs.push(Relief {
                place: Formula::vector([f64::from(x); 3]),
                scale: [x; 3],
                offset: [x; 3],
                octaves: u32::MAX,
                roughness: x,
                high: x,
            });
            materials.push(m);
        }
        let questions: Vec<_> = (0..materials.len() * 16)
            .map(|i| {
                let [up, eye, to] = [0; 3].map(|_| dice.way());
                let eye = scaled(eye, dot(up, eye).signum());
                Question {
                    own: dice.way().map(|x| x as f32),
                    up: up.map(|x| x as f32),
                    eye: eye.map(|x| x as f32),
                    to: to.map(|x| x as f32),
                    wide: 0.001,
                    material: (i / 16) as u32,
                    inside: u32::from(dice.number() < 0.5),
                    u: [dice.number() as f32, dice.number() as f32],
                    pick: 0.0,
                    outside: 1.0,
                    which: dice.number() as f32,
                }
            })
            .collect();
        let place = std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 }));
        let answers = ask(&card, materials.clone(), place, &questions);
        for (q, a) in questions.iter().zip(&answers) {
            let numbers: &[f32] = bytemuck::cast_slice(std::slice::from_ref(a));
            let straight = std::mem::offset_of!(Answer, straight) / 4;
            let fine = (numbers.iter().enumerate()).all(|(k, x)| k == straight || x.is_finite());
            let long = a.way.iter().map(|x| x * x).sum::<f32>();
            assert!(
                fine && (0.99..1.01).contains(&long),
                "{a:?} of {q:?} and {:?}",
                materials[q.material as usize]
            );
        }
    }
}
