// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke and fire: one node with all settings, shown by an object that says where it stands. It is a shape that gets thicker inward, out of
//! which noise takes its billows. Fire is smoke that is hot enough to glow, so hot soot is what shines and cold soot is what is left of it.

use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::{Brick, CELLS, CORNERS, IN_BRICK, Smoke as Bricks, noise::noise};
use orrastra_scene::{Name, Object, Scene, Time, V3, kind};

use crate::channels::setting_at;
use crate::key::{KeyMaker, Known};
use crate::values::colors::glowing;
use crate::values::quick;
use crate::{Call, Data, NodeCode, Reads, Sort};

/// The type of node that an object shows when it is smoke.
pub const SMOKE: &str = "smoke";

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
    version: 2,
    sort: Sort::Rows,
    reads: &[Reads::TimeUnless0("rise"), Reads::TimeUnless0("change")],
    ..quick(SMOKE, |call| Ok(vec![Data::Smoke(Arc::new(smoke(call)?))]))
}];

/// What a smoke node gives. It lies around the origin of its object, as large as [`size_of`] says.
#[derive(Clone, Debug)]
pub struct Smoke {
    pub bricks: Arc<Bricks>,
    /// How much of the light a meter of it meets, where it is thickest.
    pub density: f64,
    /// How much of that goes on.
    pub color: V3,
    /// Where it goes: 1 is ahead, -1 back.
    pub anisotropy: f64,
    /// What its bricks' glow is multiplied by. 0: it is no fire.
    pub bright: f64,
}

/// How much light something black gives off that is so hot, for each square meter and unit of angle: known by melting platinum, which was what
/// light was once measured by, and from there by Wien's law at the wavelength that eyes see best.
fn radiance(kelvin: f64) -> f64 {
    const PLATINUM: f64 = 2045.0;
    const CANDELA: f64 = 600_000.0;
    (CANDELA / 683.0) * (0.014_388 / 555e-9 * (1.0 / PLATINUM - 1.0 / kelvin.max(1.0))).exp()
}

/// How it glows from the coldest of its flames to the hottest, which is 1 bright.
fn glows(hottest: f64) -> [[f32; 3]; HEATS] {
    std::array::from_fn(|i| {
        let kelvin = hottest * (COLDEST + (1.0 - COLDEST) * i as f64 / (HEATS - 1) as f64);
        let color = glowing(&kelvin.into()).everywhere().unwrap_or_default();
        let share = (radiance(kelvin) / radiance(hottest)) as f32;
        std::array::from_fn(|k| color.get(k).copied().unwrap_or_default() * share)
    })
}

/// Of the heat of a flame, this much is left at its edge.
const COLDEST: f64 = 0.7;
const HEATS: usize = 64;

static KNOWN: Known<Bricks> = Known::new();

fn smoke(call: &Call) -> Result<Smoke> {
    let number = |id| call.number(id);
    let size = call.numbers::<3>("size").map(|s| s.max(0.0));
    let longest = size.iter().fold(0.0, |m: f64, s| m.max(*s));
    let cells = number("cells").clamp(CELLS as f64, 1024.0);
    let bricks = size.map(|s| match longest > 0.0 {
        true => ((s / longest * cells / CELLS as f64).round() as usize).max(1),
        false => 1,
    });
    let seconds = call.seconds();
    let fire = call.on("fire");
    let billows = number("billows").clamp(0.0, 1.0);
    let of = Puff {
        shape: call.word("shape").into(),
        size,
        corners: bricks.map(|n| (n * CELLS) as f64),
        softness: number("softness") as f32,
        billows: billows as f32,
        billow_size: number("billow_size").max(1e-4),
        detail: number("detail") as f32,
        seed: number("seed") as f32,
        up: number("rise") * seconds,
        time: (number("change") * seconds) as f32,
        hottest: fire.then(|| number("temperature")),
    };
    let mut key = KeyMaker::new("bricks of smoke");
    key.text(&format!("{of:?}"));
    let made = KNOWN.once(key.done(), || {
        let [x, y, z] = bricks;
        let bench = call.bench;
        let corner = if of.hottest.is_some() { 6 } else { 2 }; // how it glows takes 4 bytes more
        bench.needs((x * y * z * IN_BRICK * corner) as u64)?;
        let glow = of.hottest.map(glows);
        let row = move |i: usize| {
            let brick = |b| {
                let at = [b, i % y, i / y];
                let thick = of.brick(at);
                let glow = glow.as_ref().map(|glow| of.glow(at, &thick, glow));
                Brick::of(&thick, glow.as_ref())
            };
            Ok((0..x).map(brick).collect::<Vec<_>>())
        };
        let all = bench.job.share(y * z, row)?;
        Ok(Bricks::new(bricks, all.into_iter().flatten()))
    })?;
    let density = number("density").max(0.0);
    let bright = density * number("fire_strength").max(0.0) * radiance(number("temperature"));
    Ok(Smoke {
        bricks: made,
        density,
        bright: if fire { bright } else { 0.0 },
        color: call.numbers("color"),
        anisotropy: number("anisotropy"),
    })
}

/// All that says how thick it is from place to place, 1 where it is thickest.
#[derive(Debug)]
struct Puff {
    shape: String,
    size: V3,
    /// How many cells it is long.
    corners: V3,
    softness: f32,
    billows: f32,
    billow_size: f64,
    detail: f32,
    seed: f32,
    /// How far its billows have risen.
    up: f64,
    time: f32,
    /// In kelvin, of a fire.
    hottest: Option<f64>,
}

const SIDE: usize = 16;

/// Where a corner of a brick is in it.
fn corner(i: usize) -> [usize; 3] {
    [i % CORNERS, i / CORNERS % CORNERS, i / (CORNERS * CORNERS)]
}

impl Puff {
    /// From -1 to 1 along each of its sides.
    fn place(&self, brick: [usize; 3], i: usize) -> V3 {
        let c = corner(i);
        std::array::from_fn(|k| 2.0 * (brick[k] * CELLS + c[k]) as f64 / self.corners[k] - 1.0)
    }

    /// How it glows: as what is as hot as it is there, and the more the thicker it is.
    fn glow(&self, at: [usize; 3], thick: &[f32; IN_BRICK], glows: &[[f32; 3]; HEATS]) -> [[f32; 3]; IN_BRICK] {
        std::array::from_fn(|i| {
            if thick[i] <= 0.0 {
                return [0.0; 3];
            }
            // it is hottest inside and low
            let high = (self.place(at, i)[2] + 1.0) / 2.0;
            let heat = f64::from(thick[i]).sqrt() * (1.0 - 0.75 * high);
            let heat = heat.clamp(0.0, 1.0) * (HEATS - 1) as f64;
            let (one, share) = ((heat as usize).min(HEATS - 2), heat.fract() as f32);
            std::array::from_fn(|k| thick[i] * (glows[one][k] + (glows[one + 1][k] - glows[one][k]) * share))
        })
    }

    fn brick(&self, at: [usize; 3]) -> [f32; IN_BRICK] {
        let place = |i: usize| self.place(at, i);
        let sway = self.shape == "flame" && self.billows > 0.0;
        let mut all = [0.0; IN_BRICK];
        for (start, all) in (0..).step_by(SIDE).zip(all.chunks_mut(SIDE)) {
            // flames bend aside, the more the higher they are
            let [x, y] = match sway {
                true => noise::<SIDE, 2>(
                    self.in_billows(at, start, 2.0),
                    [self.time; SIDE],
                    [2.0; SIDE],
                    [[self.seed + 500.0; SIDE], [self.seed + 900.0; SIDE]],
                ),
                false => [[0.0; SIDE]; 2],
            };
            for (i, thick) in all.iter_mut().enumerate() {
                let q = place(start + i);
                let bend = 0.4 * f64::from(self.billows) * (q[2] + 1.0) / 2.0;
                let bent = [q[0] + bend * f64::from(x[i]), q[1] + bend * f64::from(y[i]), q[2]];
                // bent or not, it ends at the sides of its box
                let fades = 8.0 * (1.0 - q[0].abs().max(q[1].abs()));
                *thick = self.inside(bent) * if sway { fades.clamp(0.0, 1.0) as f32 } else { 1.0 };
            }
        }
        if self.billows <= 0.0 {
            return all;
        }
        for (start, all) in (0..).step_by(SIDE).zip(all.chunks_mut(SIDE)) {
            if all.iter().all(|x| *x <= 0.0) {
                continue;
            }
            let p = self.in_billows(at, start, 1.0);
            let [torn] = noise::<SIDE, 1>(p, [self.time; SIDE], [self.detail; SIDE], [[self.seed; SIDE]]);
            for (i, (thick, torn)) in all.iter_mut().zip(torn).enumerate() {
                // flames are whole at their foot and end in tongues
                let high = (place(start + i)[2] + 1.0) as f32 / 2.0;
                let tears = self.billows * if sway { 0.4 + 1.6 * high } else { 1.0 };
                // it takes most at the edge, where there is little. What it leaves is thick soon, or billows would have no sides to see
                let torn = (tears * (0.5 - torn)).clamp(0.0, 1.0);
                let left = (*thick - torn).max(0.0) / (1.0 - torn).max(1e-3);
                *thick = (left * (1.0 + 4.0 * self.billows)).min(1.0) * (1.0 - 0.6 * torn);
            }
        }
        all
    }

    /// Where corners from `start` on are for the noise, with billows `larger` times as large.
    fn in_billows(&self, brick: [usize; 3], start: usize, larger: f64) -> [[f32; SIDE]; 3] {
        std::array::from_fn(|k| {
            let up = if k == 2 { self.up } else { 0.0 };
            let at = |i: usize| self.place(brick, start + i)[k] * self.size[k] / 2.0 - up;
            std::array::from_fn(|i| (at(i) / (self.billow_size * larger)) as f32)
        })
    }

    /// How thick it is before the noise. Each side of it is at 1 and -1.
    fn inside(&self, [x, y, z]: V3) -> f32 {
        let from_edge = match &*self.shape {
            "box" => 1.0 - x.abs().max(y.abs()).max(z.abs()),
            "plume" => {
                let wide = 0.25 + 0.75 * ((z + 1.0) / 2.0).clamp(0.0, 1.0).powf(0.7);
                (wide - x.hypot(y)).min(1.0 - z)
            }
            "flame" => {
                let high = ((z + 1.0) / 2.0).clamp(0.0, 1.0);
                0.95 * (0.6 + 2.5 * high).min(1.0) * (1.0 - high).powf(0.6) - x.hypot(y)
            }
            _ => 1.0 - (x * x + y * y + z * z).sqrt(),
        } as f32;
        // the corners of a block lie right on its edge
        if from_edge < -1e-6 {
            return 0.0;
        }
        if self.softness <= 0.0 {
            return 1.0;
        }
        let t = (from_edge / self.softness).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

/// The node of the smoke that an object is.
pub fn smoke_of<'a>(scene: &'a Scene, object: &'a Object) -> Option<&'a Name> {
    let node = object.node()?;
    (*scene.nodes().get(node)?.kind == *SMOKE).then_some(node)
}

/// All objects that are smoke, found without looking at the others.
pub fn smokes(scene: &Scene) -> impl Iterator<Item = &Name> {
    scene.nodes_typed(SMOKE).flat_map(|node| scene.objects_of(node))
}

/// How large the smoke is that an object shows at a moment, before the object sizes it. None for all that is no smoke.
pub fn size_of(scene: &Scene, object: &Object, time: Time) -> Option<V3> {
    let id = smoke_of(scene, object)?;
    let setting = kind(SMOKE).and_then(|k| k.setting("size")).expect("a setting of smoke");
    setting_at(scene, id, scene.nodes().get(id)?, setting, time, None).numbers()
}
