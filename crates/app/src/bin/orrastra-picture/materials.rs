// SPDX-License-Identifier: GPL-3.0-or-later
//! What materials cost on this PC's card: a room that no light leaves, full of blocks, first all of chalk and then of what is asked.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use orrastra_gpu::Card;
use orrastra_render::trials::{closed_room, looks};
use orrastra_render::{Material, Quality, Tracer};

use crate::measure::{HEAD, run};
use crate::{Asked, watch};

const BLOCKS: u32 = 500;

pub fn measure(asked: &Asked, to: &PathBuf) -> Result<()> {
    let mut report = String::new();
    let mut say = |text: &str| {
        print!("{text}");
        report.push_str(text);
        std::fs::write(to, &report).with_context(|| format!("{} can't be written", to.display()))
    };
    let (warm, long, size) = match asked.quick {
        true => (Duration::from_millis(300), Duration::from_millis(1500), [480, 270]),
        false => (Duration::from_millis(700), Duration::from_secs(3), [3840, 2160]),
    };
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    watch(&card, asked);
    say(&format!("{}, {}\n", card.name(), card.driver()))?;
    let all = looks::many(200);
    let kind = |k: usize| all.iter().skip(k).step_by(5).cloned().collect::<Vec<Material>>();
    let rooms = [
        ("chalk", kind(0)),
        ("plastic, half of it coated", kind(1)),
        ("metal, half of it brushed", kind(2)),
        ("wood", kind(3)),
        ("rust", kind(4)),
        ("200 materials mixed", all.clone()),
        ("the heaviest there can be", vec![looks::heaviest()]),
    ];
    let quality = Quality {
        samples: (1 << 18) - 1,
        ..asked.quality
    };
    let mut tracer = Tracer::new(&card, asked.limits)?;
    let began = std::time::Instant::now();
    tracer.ready()?;
    say(&format!(
        "its programs were ready after {:.1} s\n",
        began.elapsed().as_secs_f32()
    ))?;
    say(HEAD)?;
    // awake first, and then each once in turn and once the other way round
    let order = [0, 0, 1, 2, 3, 4, 5, 5, 4, 3, 2, 1, 0, 6];
    for (i, room) in order.into_iter().enumerate() {
        let (name, materials) = &rooms[room];
        let (subject, view) = closed_room(materials.clone(), BLOCKS)?;
        tracer.begin(&subject, false, &view, size, quality, None)?;
        let row = run(&mut tracer, warm, long)?;
        if i > 0 {
            say(&row.text(name))?;
        }
    }
    say(&format!("mistakes: {}\n", card.mistakes()))
}
