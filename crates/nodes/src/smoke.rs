// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke: one node with all settings, shown by an object that says where it stands. It is a shape that gets thicker inward, out of which
//! noise takes its billows.

use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::{Brick, CELLS, CORNERS, IN_BRICK, Smoke as Bricks, noise::noise};
use orrastra_scene::{Name, Object, Scene, Time, V3, kind};

use crate::channels::setting_at;
use crate::key::{KeyMaker, Known};
use crate::values::quick;
use crate::{Call, Data, NodeCode, Reads, Sort};

/// The type of node that an object shows when it is smoke.
pub const SMOKE: &str = "smoke";

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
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
}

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
    };
    let mut key = KeyMaker::new("bricks of smoke");
    key.text(&format!("{of:?}"));
    let made = KNOWN.once(key.done(), || {
        let [x, y, z] = bricks;
        let bench = call.bench;
        bench.needs((x * y * z * IN_BRICK * 2) as u64)?;
        let row = move |i: usize| {
            let brick = |b| Brick::of(&of.brick([b, i % y, i / y]));
            Ok((0..x).map(brick).collect::<Vec<_>>())
        };
        let all = bench.job.share(y * z, row)?;
        Ok(Bricks::new(bricks, all.into_iter().flatten()))
    })?;
    Ok(Smoke {
        bricks: made,
        density: number("density").max(0.0),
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
}

impl Puff {
    fn brick(&self, at: [usize; 3]) -> [f32; IN_BRICK] {
        const SIDE: usize = 16;
        let place = |i: usize| -> V3 {
            let c = [i % CORNERS, i / CORNERS % CORNERS, i / (CORNERS * CORNERS)];
            std::array::from_fn(|k| 2.0 * (at[k] * CELLS + c[k]) as f64 / self.corners[k] - 1.0)
        };
        let mut all: [f32; IN_BRICK] = std::array::from_fn(|i| self.inside(place(i)));
        if self.billows <= 0.0 {
            return all;
        }
        for (start, all) in (0..).step_by(SIDE).zip(all.chunks_mut(SIDE)) {
            if all.iter().all(|x| *x <= 0.0) {
                continue;
            }
            let p = std::array::from_fn(|k| {
                let up = if k == 2 { self.up } else { 0.0 };
                let at = |i: usize| ((place(start + i)[k] * self.size[k] / 2.0 - up) / self.billow_size) as f32;
                std::array::from_fn(at)
            });
            let [torn] = noise::<SIDE, 1>(p, [self.time; SIDE], [self.detail; SIDE], [[self.seed; SIDE]]);
            for (thick, torn) in all.iter_mut().zip(torn) {
                // it takes most at the edge, where there is little. What it leaves is thick soon, or billows would have no sides to see
                let torn = self.billows * (0.5 - torn).clamp(0.0, 1.0);
                let left = (*thick - torn).max(0.0) / (1.0 - torn).max(1e-3);
                *thick = (left * (1.0 + 4.0 * self.billows)).min(1.0) * (1.0 - 0.6 * torn);
            }
        }
        all
    }

    /// How thick it is before the noise. Each side of it is at 1 and -1.
    fn inside(&self, [x, y, z]: V3) -> f32 {
        let from_edge = match &*self.shape {
            "box" => 1.0 - x.abs().max(y.abs()).max(z.abs()),
            "plume" => {
                let wide = 0.25 + 0.75 * ((z + 1.0) / 2.0).clamp(0.0, 1.0).powf(0.7);
                (wide - x.hypot(y)).min(1.0 - z)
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
