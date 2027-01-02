// SPDX-License-Identifier: GPL-3.0-or-later
//! Flies through a scene, as someone does in a view that follows light: how soon each picture comes, and what the card holds.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use orrastra_gpu::Card;
use orrastra_render::trials::look;
use orrastra_render::{Follows, Heard, Order, Renderer};

use crate::{Asked, subject_of, watch};

/// From `--from` to `--to` in ten seconds, however few pictures that gives.
const LONG: Duration = Duration::from_secs(10);

pub fn measure(asked: &Asked, to: &PathBuf) -> Result<()> {
    let (subject, _) = subject_of(asked.scene.as_ref())?;
    let subject = Arc::new(subject);
    let card = Arc::new(Card::open_named(None, &asked.card)?);
    watch(&card, asked);
    let (send, heard) = mpsc::channel();
    let renderer = Renderer::start(asked.limits, move |h| drop(send.send(h)))?; // fails only once this is over
    let _card = renderer.use_card(&card);
    let fly = |part: f64| -> Result<f32> {
        let on = |k: usize| asked.from[k] + part * (asked.to[k] - asked.from[k]);
        let eye = std::array::from_fn(on);
        let ahead = std::array::from_fn(|k| eye[k] + asked.to[k] - asked.from[k]);
        let began = Instant::now();
        let number = renderer.render(Order {
            subject: subject.clone(),
            view: look(eye, ahead, 0.45),
            size: asked.size,
            quality: asked.quality,
            follows: Follows::Moving,
        });
        while renderer.newest().is_none_or(|shown| shown.order != number) {
            match heard.recv_timeout(Duration::from_secs(600)) {
                Ok(Heard::Failed(_, why)) => return Err(why),
                Ok(_) => {}
                Err(_) => bail!("The engine gave no picture for ten minutes"),
            }
        }
        Ok(1e3 * began.elapsed().as_secs_f32())
    };
    let first = fly(0.0)?;
    let (began, mut all) = (Instant::now(), vec![]);
    while began.elapsed() < LONG {
        all.push(fly(began.elapsed().as_secs_f64() / LONG.as_secs_f64())?);
    }
    let many = all.len();
    all.sort_by(f32::total_cmp);
    let of = |part: f32| all[((many - 1) as f32 * part) as usize];
    let mut text = String::new();
    writeln!(text, "{}, {}", card.name(), card.driver())?;
    writeln!(
        text,
        "{} things, {} forms, {}x{}: first {first:.0} ms, then {many} pictures, half under {:.1} ms, 99 of 100 under {:.1}, longest {:.1}, \
         {} MB on the card",
        subject.things.len(),
        subject.forms.len(),
        asked.size[0],
        asked.size[1],
        of(0.5),
        of(0.99),
        of(1.0),
        renderer.memory() >> 20,
    )?;
    print!("{text}");
    std::fs::write(to, text).with_context(|| format!("{} can't be written", to.display()))
}
