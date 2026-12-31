// SPDX-License-Identifier: GPL-3.0-or-later
//! `orrastra-picture --reference hall.exr`: a render so long that others are held to it.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, ensure};
use orrastra_gpu::Card;
use orrastra_render::trials::look;
use orrastra_render::{Quality, Tracer, reference};

use crate::{Asked, subject_of, watch};

/// Of each pixel in each half, unless `--samples` says otherwise. It ends long before in most scenes.
const MOST: u32 = 1 << 16;
/// Keeps its grain apart from that of a plain picture with the same --seed. If they shared some, the two would look more alike than they are.
const OWN_GRAIN: u32 = 0x5EED_0000;

pub fn render(asked: &Asked, to: &Path) -> Result<()> {
    ensure!(
        to.extension().is_some_and(|e| e == "exr"),
        "A reference holds light, so its name has to end with .exr"
    );
    let (subject, _) = subject_of(asked.scene.as_ref())?;
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    watch(&card, asked);
    println!("{} things on {}", subject.things.len(), card.name());
    println!("It is rendered twice with different grain, and is good enough once the two look alike.");
    let began = Instant::now();
    let mut tracer = Tracer::new(&card, asked.limits)?;
    let quality = Quality {
        samples: asked.samples.unwrap_or(MOST),
        seed: asked.quality.seed ^ OWN_GRAIN,
        ..asked.quality
    };
    let view = look(asked.from, asked.to, 0.45);
    let done = reference(&mut tracer, &subject, &view, asked.size, quality, |now| {
        now.picture.write(to)?;
        let s = &now.score;
        println!(
            "{:5.0} s, 2 x {} samples: the halves differ by {:.4} (mean), {:.4} (99th of 100), {:.4} (worst tile), brightness {:.5}",
            began.elapsed().as_secs_f32(),
            now.samples,
            s.mean,
            s.p99,
            s.worst_tile,
            now.brightness
        );
        Ok(!now.is_sure())
    })?;
    let bad = done.bad;
    ensure!(
        bad == 0,
        "{bad} times light was no number, so the picture is wrong somewhere"
    );
    println!("{}", to.display());
    ensure!(
        done.is_sure(),
        "Its grain is still too strong to judge a shortcut by. Take more than --samples {}",
        done.samples
    );
    Ok(())
}
