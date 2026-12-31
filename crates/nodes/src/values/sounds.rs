// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud a sound is between two pitches.

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail, ensure};
use orrastra_geometry::{Bench, Formula, Here, ValueKind};

use super::near::over;
use super::pictures::{chosen, file};
use super::values;
use crate::{Call, Data, NodeCode, Reads};

pub(super) const CODES: &[NodeCode] = &[file("value_sound", &[Reads::Time, Reads::File("file")], loudness)];

/// How a sample is written.
#[derive(Clone, Copy)]
enum Sample {
    /// Whole numbers of so many bytes, 2 to 4.
    Whole(usize),
    Real,
}

/// A WAV file that is open. Only the part of it that is asked for is read, however long it is.
struct Sound {
    file: Mutex<File>,
    /// Where the samples begin in the file, and how many each channel has.
    start: u64,
    many: u64,
    channels: usize,
    rate: f64,
    sample: Sample,
}

impl Sound {
    fn open(bench: &Bench, path: &Path) -> Result<Sound> {
        let mut file = File::open(path)?;
        let mut head = [0; 12];
        let is_wav = file.read_exact(&mut head).is_ok() && head.starts_with(b"RIFF") && head.ends_with(b"WAVE");
        ensure!(is_wav, "{} is no WAV file, and only those can be read", path.display());
        let mut told: Option<Vec<u8>> = None;
        loop {
            bench.job.check()?;
            let mut part = [0; 8];
            file.read_exact(&mut part)
                .with_context(|| format!("{} has no sound in it", path.display()))?;
            let long = u64::from(u32::from_le_bytes([part[4], part[5], part[6], part[7]]));
            let at = file.stream_position()?;
            if part.starts_with(b"fmt ") {
                let mut about = vec![0; long.min(64) as usize];
                file.read_exact(&mut about)?;
                told = Some(about);
            } else if part.starts_with(b"data") {
                let about = told.context("This WAV file is broken: it doesn't say how its sound is written")?;
                let long = long.min(file.metadata()?.len() - at);
                return Sound::told(file, &about, at, long);
            }
            file.seek(SeekFrom::Start(at + long + long % 2))?;
        }
    }

    fn told(file: File, about: &[u8], start: u64, long: u64) -> Result<Sound> {
        let two = |i: usize| about.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        // the longer way to write it has the kind further on
        let kind = if two(0) == 0xfffe { two(24) } else { two(0) };
        let (channels, bits) = (usize::from(two(2)), usize::from(two(14)));
        let rate = u32::from(two(4)) | u32::from(two(6)) << 16;
        let sample = match (kind, bits) {
            (3, 32) => Sample::Real,
            (1, 16 | 24 | 32) => Sample::Whole(bits / 8),
            _ => bail!("A WAV file with {bits} bits of kind {kind} can't be read; 16, 24 and 32 bits can"),
        };
        ensure!(channels > 0 && rate > 0, "This WAV file is broken: it has no channels");
        Ok(Sound {
            file: file.into(),
            start,
            many: long / (channels * bits / 8) as u64,
            channels,
            rate: f64::from(rate),
            sample,
        })
    }

    /// So many samples from there on, silence behind the end. `channel`: from 1, or all of them together.
    fn read(&self, from: u64, many: usize, channel: Option<usize>) -> Result<Vec<f64>> {
        let there = self.many.saturating_sub(from).min(many as u64) as usize;
        let wide = match self.sample {
            Sample::Whole(bytes) => bytes,
            Sample::Real => 4,
        };
        let mut bytes = vec![0; there * self.channels * wide];
        if there > 0 {
            let mut file = self.file.lock().unwrap_or_else(|broke| broke.into_inner());
            file.seek(SeekFrom::Start(self.start + from * (self.channels * wide) as u64))?;
            file.read_exact(&mut bytes)?;
        }
        let one = |b: &[u8]| match self.sample {
            Sample::Real => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            Sample::Whole(bytes) => {
                // the lowest bytes stay empty, so the sign is right
                let mut all = [0; 4];
                all[4 - bytes..].copy_from_slice(b);
                let whole = i32::from_le_bytes(all) >> (32 - 8 * bytes);
                f64::from(whole) / ((1u64 << (8 * bytes - 1)) - 1) as f64
            }
        };
        let row = |row: &[u8]| match channel {
            Some(channel) => one(&row[(channel - 1) * wide..][..wide]),
            None => row.chunks(wide).map(one).sum::<f64>() / self.channels as f64,
        };
        let mut all: Vec<f64> = bytes.chunks(self.channels * wide).map(row).collect();
        all.resize(many, 0.0);
        Ok(all)
    }
}

/// How the part that is listened to fades in and out.
fn window(kind: &str, many: usize) -> Vec<f64> {
    let one = |i: usize| {
        let c = (TAU * i as f64 / (many - 1) as f64).cos();
        match kind {
            "hamming" => 0.54 - 0.46 * c,
            "blackman" => 0.42 - 0.5 * c + 0.08 * (2.0 * c * c - 1.0),
            "rectangular" => 1.0,
            _ => 0.5 - 0.5 * c,
        }
    };
    (0..many).map(one).collect()
}

/// How strong each pitch is in `all`, whose length is a power of two: from 0 to half the rate, one more than half as many
/// (Cooley and Tukey's Fourier transform).
fn pitches(all: &[f64]) -> Vec<f64> {
    let many = all.len();
    let bits = many.trailing_zeros();
    let place = |i: usize| i.reverse_bits() >> (usize::BITS - bits);
    let mut now: Vec<[f64; 2]> = (0..many).map(|i| [all[place(i)], 0.0]).collect();
    let turns: Vec<[f64; 2]> = (0..many / 2)
        .map(|i| {
            let (sin, cos) = (-TAU * i as f64 / many as f64).sin_cos();
            [cos, sin]
        })
        .collect();
    let mut half = 1;
    while half < many {
        for part in now.chunks_mut(2 * half) {
            let (low, high) = part.split_at_mut(half);
            for (i, (a, b)) in low.iter_mut().zip(high).enumerate() {
                let [cos, sin] = turns[i * (many / 2 / half)];
                let turned = [b[0] * cos - b[1] * sin, b[0] * sin + b[1] * cos];
                *b = [a[0] - turned[0], a[1] - turned[1]];
                *a = [a[0] + turned[0], a[1] + turned[1]];
            }
        }
        half *= 2;
    }
    now[..=many / 2].iter().map(|[a, b]| a.hypot(*b)).collect()
}

/// How a sound is listened to.
struct Listener {
    sound: Sound,
    channel: Option<usize>,
    window: Vec<f64>,
}

impl Listener {
    /// The strength of all pitches up to each, round this second.
    fn sums(&self, second: f64) -> Result<Vec<f64>> {
        let many = self.window.len();
        let from = match second.is_finite() && second >= 0.0 {
            true => ((second * self.sound.rate).round_ties_even() as u64).saturating_sub(many as u64 / 2),
            false => self.sound.many,
        };
        let heard = self.sound.read(from, many, self.channel)?;
        let heard: Vec<f64> = heard.iter().zip(&self.window).map(|(x, w)| x * w).collect();
        let (mut sums, all) = (vec![0.0], self.window.iter().sum::<f64>());
        let mut sum = 0.0;
        for much in pitches(&heard) {
            sum += much;
            sums.push(sum / all);
        }
        Ok(sums)
    }

    fn between(&self, sums: &[f64], low: f64, high: f64) -> f64 {
        let at = |pitch: f64| {
            let x = (pitch * self.window.len() as f64 / self.sound.rate).clamp(0.0, (sums.len() - 1) as f64);
            let i = (x as usize).min(sums.len() - 2);
            sums[i] + (sums[i + 1] - sums[i]) * (x - i as f64)
        };
        (at(high) - at(low)).max(0.0)
    }
}

fn loudness(call: &Call) -> Result<Vec<Data>> {
    let Some(path) = chosen(call, "file")? else {
        return values([0.0.into()]);
    };
    let size: usize = call.word("size").parse().unwrap_or(0);
    ensure!(
        (512..=32768).contains(&size) && size.is_power_of_two(),
        "FFT Size is 512, 1024 and so on up to 32768"
    );
    let sound = Sound::open(call.bench, &path)?;
    let (channel, channels) = (call.number("channel") as usize, sound.channels);
    ensure!(
        channel <= channels,
        "The sound has {channels} channel{}, not {channel}",
        if channels > 1 { "s" } else { "" }
    );
    let listener = Arc::new(Listener {
        channel: (channel > 0).then_some(channel),
        window: window(call.word("window"), size),
        sound,
    });
    let seconds = call.wired("seconds", ValueKind::Number);
    let now = call.time().seconds() - call.number("start");
    let seconds = seconds.unwrap_or_else(|| Formula::number(now));
    let asks = vec![seconds, call.value("low"), call.value("high")];
    asks.iter().try_for_each(Formula::check)?;
    // one number for everything can be used by any node
    if let [Some(at), Some(low), Some(high)] = [0, 1, 2].map(|i| asks[i].everywhere()) {
        let [at, low, high] = [at, low, high].map(|x| f64::from(x[0]));
        return values([listener.between(&listener.sums(at)?, low, high).into()]);
    }
    let look = move |here: &Here, asks: &[Formula]| {
        let (at, low, high) = (here.read(&asks[0])?, here.read(&asks[1])?, here.read(&asks[2])?);
        // most rows ask for the same moment
        let mut moments: BTreeMap<u32, usize> = at.iter().map(|at| (at.to_bits(), 0)).collect();
        moments.values_mut().enumerate().for_each(|(i, place)| *place = i);
        here.bench
            .needs(8 * (moments.len() * (listener.window.len() / 2 + 2)) as u64)?;
        let all: Vec<f64> = moments.keys().map(|at| f64::from(f32::from_bits(*at))).collect();
        let l = listener.clone();
        let sums = over(here.bench, all.len(), move |i| l.sums(all[i]))?;
        let sums = sums.into_iter().collect::<Result<Vec<_>>>()?;
        let one = |i: usize| {
            let (low, high) = (f64::from(low[i]), f64::from(high[i]));
            listener.between(&sums[moments[&at[i].to_bits()]], low, high) as f32
        };
        Ok(vec![here.column((0..at.len()).map(one).collect(), 1)?])
    };
    values(Formula::look(look, asks, [ValueKind::Number]))
}
