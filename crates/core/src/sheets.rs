// SPDX-License-Identifier: GPL-3.0-or-later
//! Numbers that differ from place to place, worked out into pictures on a flat square.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use orrastra_geometry::{Bench, Column, Cuts, Domain, Formula, Geometry};

/// So many dots across are enough to tell how bright it gets.
const LOOK: usize = 256;

/// As many dots as fit into the memory of one step.
const AT_ONCE: usize = 1 << 20;

/// Works formulas out on a flat square of one meter, whose UV map goes from 0 to 1, as so many dots across and down. `row` gets the numbers of
/// each, row by row from the top.
pub(crate) fn lay(
    bench: &Bench,
    [wide, high]: [usize; 2],
    all: &[Formula],
    mut rows: impl FnMut(usize, &[Vec<f32>]) -> Result<()>,
) -> Result<()> {
    let way = |v: [f64; 3]| Formula::vector(v);
    let given: HashMap<Arc<str>, Formula> = [
        ("sh_step", (1.0 / wide.max(high) as f64).into()),
        ("sh_tangent", way([1.0, 0.0, 0.0])),
        ("sh_uv_u", way([1.0, 0.0, 0.0])),
        ("sh_uv_v", way([0.0, 1.0, 0.0])),
        ("obj_size", way([1.0; 3])),
    ]
    .into_iter()
    .map(|(name, f): (&str, Formula)| (name.into(), f))
    .collect();
    let all = Formula::filled(all, &given);
    let band = (AT_ONCE / wide).max(1);
    for first in (0..high).step_by(band) {
        bench.job.check()?;
        let many = band.min(high - first);
        let at = |i: usize, of: usize| (i as f32 + 0.5) / of as f32;
        let places: Vec<f32> = (first..first + many)
            .flat_map(|y| (0..wide).flat_map(move |x| [at(x, wide), 1.0 - at(y, high), 0.0]))
            .collect();
        let cuts = Cuts::even((many * wide) as u64);
        let place = Column::from_vec(bench, &cuts, 3, places)?;
        let mut flat = Geometry::points(place.clone(), cuts);
        flat.points.set("uv", place);
        let mut made: Vec<Vec<f32>> = vec![vec![]; all.len()];
        for block in flat.worked_out(bench, Domain::Point, &all, |_, made| Ok(made))? {
            made.iter_mut().zip(block).for_each(|(all, block)| all.extend(block));
        }
        rows(many, &made)?;
    }
    Ok(())
}

/// A picture: which of the formulas gives each of its three or four channels, which of its numbers, and what of it is white. None is 1
/// everywhere. `screen`: its colors are as screens have them.
pub(crate) struct Sheet {
    pub screen: bool,
    pub of: Vec<Option<(usize, usize, f32)>>,
}

/// The largest number of each, and the middle of its first.
pub(crate) fn range(bench: &Bench, size: [usize; 2], all: &[Formula]) -> Result<Vec<(f32, f32)>> {
    let mut found = vec![(0.0f32, 0.0f64, 0usize); all.len()];
    if !all.is_empty() {
        lay(bench, size.map(|x| x.min(LOOK)), all, |_, made| {
            for (found, (f, made)) in found.iter_mut().zip(all.iter().zip(made)) {
                let fine = made.iter().filter(|x| x.is_finite());
                found.0 = fine.fold(found.0, |high, x| high.max(*x));
                let first = made.iter().step_by(f.size()).filter(|x| x.is_finite());
                first.for_each(|x| (found.1, found.2) = (found.1 + f64::from(*x), found.2 + 1));
            }
            Ok(())
        })?;
    }
    Ok(found
        .iter()
        .map(|(high, sum, many)| (*high, (sum / (*many).max(1) as f64) as f32))
        .collect())
}

/// The files of these pictures as PNG, and of each whether its fourth channel has anything between none and all.
pub(crate) fn pictures(
    bench: &Bench,
    size: [usize; 2],
    all: &[Formula],
    sheets: &[Sheet],
) -> Result<Vec<(Vec<u8>, bool)>> {
    if sheets.is_empty() {
        return Ok(vec![]);
    }
    let files: Vec<Grows> = sheets.iter().map(|_| Grows::default()).collect();
    let mut mixed = vec![false; sheets.len()];
    let mut writers = vec![];
    for (sheet, file) in sheets.iter().zip(&files) {
        let mut encoder = png::Encoder::new(file.clone(), size[0] as u32, size[1] as u32);
        encoder.set_color(match sheet.of.len() {
            1 => png::ColorType::Grayscale,
            4 => png::ColorType::Rgba,
            _ => png::ColorType::Rgb,
        });
        encoder.set_depth(png::BitDepth::Eight);
        if sheet.screen {
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        }
        writers.push(encoder.write_header()?.into_stream_writer()?);
    }
    lay(bench, size, all, |many, made| {
        for ((sheet, writer), mixed) in sheets.iter().zip(&mut writers).zip(&mut mixed) {
            let wide = sheet.of.len();
            let mut bytes = vec![255u8; wide * many * size[0]];
            for (k, of) in sheet.of.iter().enumerate() {
                let Some((at, which, white)) = *of else { continue };
                let each = all[at].size();
                let screen = sheet.screen && k < 3;
                for (to, from) in bytes[k..].iter_mut().step_by(wide).zip(made[at].chunks_exact(each)) {
                    let x = (from[which % each] / white).clamp(0.0, 1.0); // none is 0
                    let x = if screen { on_screen(x) } else { x };
                    *to = (x * 255.0 + 0.5) as u8;
                }
            }
            if wide == 4 {
                *mixed |= bytes.as_chunks::<4>().0.iter().any(|dot| dot[3] != 0 && dot[3] != 255);
            }
            writer.write_all(&bytes)?;
        }
        Ok(())
    })?;
    writers.into_iter().try_for_each(|w| w.finish())?;
    Ok(files.iter().map(Grows::take).zip(mixed).collect())
}

/// Bytes that are written in one place and taken in another.
#[derive(Clone, Default)]
struct Grows(Arc<Mutex<Vec<u8>>>);

impl Grows {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Write for Grows {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// How screens have light from 0 to 1.
fn on_screen(x: f32) -> f32 {
    if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}
