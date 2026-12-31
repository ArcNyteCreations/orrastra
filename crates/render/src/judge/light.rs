// SPDX-License-Identifier: GPL-3.0-or-later
//! How far the light of a picture is from a reference: for noise, and for light that is lost or made up.

use anyhow::Result;

use super::Picture;

/// Keeps nearly black pixels from counting without end.
const DARK: f32 = 0.01;

pub struct LightError {
    /// The mean of the squared error over the squared light, without the worst pixels. Half of it is twice the samples.
    pub without_worst: f64,
    pub with_worst: f64,
    /// All light of the picture over all light of the reference: 1.02 is 2 in 100 too bright.
    pub brightness: f64,
    /// The 1 in 1,000 pixels with the largest errors, the worst first. A few of them can outweigh all others.
    pub worst: Vec<Stray>,
}

pub struct Stray {
    pub at: [usize; 2],
    pub reference: [f32; 3],
    pub test: [f32; 3],
    pub error: f32,
}

pub fn light_error(reference: &Picture, test: &Picture) -> Result<LightError> {
    reference.ensure_same_size(test)?;
    let pairs = || reference.pixels().iter().zip(test.pixels());
    let error = |(r, t): (&[f32; 3], &[f32; 3])| {
        (0..3)
            .map(|c| (t[c] - r[c]).powi(2) / (r[c] * r[c] + DARK))
            .sum::<f32>()
            / 3.0
    };
    let errors: Vec<f32> = pairs().map(error).collect();
    let mut order: Vec<usize> = (0..errors.len()).collect();
    let count = errors.len().div_ceil(1000);
    if count < order.len() {
        order.select_nth_unstable_by(count, |a, b| errors[*b].total_cmp(&errors[*a]));
    }
    let rest: f64 = order[count..].iter().map(|i| f64::from(errors[*i])).sum();
    order.truncate(count);
    order.sort_by(|a, b| errors[*b].total_cmp(&errors[*a]).then(a.cmp(b)));
    let worst: f64 = order.iter().map(|i| f64::from(errors[*i])).sum();
    let light = |p: &Picture| p.pixels().as_flattened().iter().map(|v| f64::from(*v)).sum::<f64>();
    let width = reference.size()[0];
    let stray = |i: usize| Stray {
        at: [i % width, i / width],
        reference: reference.pixels()[i],
        test: test.pixels()[i],
        error: errors[i],
    };
    Ok(LightError {
        without_worst: rest / (errors.len() - count).max(1) as f64,
        with_worst: (rest + worst) / errors.len() as f64,
        brightness: light(test) / light(reference),
        worst: order.into_iter().map(stray).collect(),
    })
}
