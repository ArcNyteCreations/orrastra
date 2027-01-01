// SPDX-License-Identifier: GPL-3.0-or-later
//! How light gets in while the shutter is open: the other half of `Shutter` in shaders/camera.slang. What moves meanwhile is in
//! [`crate::Moves`].

use crate::camera::View;

/// How a picture is exposed. Times go from 0 as the shutter opens to 1 as it closes.
#[derive(Clone, Debug, PartialEq)]
pub struct Exposure {
    /// The camera at moments that are evenly apart, two at least, the first at 0 and the last at 1. Empty when it stands still. They are of
    /// one kind and size.
    pub views: Vec<View>,
    /// The moment that the picture is of: what is told of its pixels beside their light is as it is then.
    pub frame: f32,
    /// Times from 0 to 1, each with how open it is then. Empty: open alike all the time.
    pub curve: Vec<[f64; 2]>,
    pub rolling: Option<Rolling>,
}

impl Default for Exposure {
    fn default() -> Exposure {
        Exposure {
            views: vec![],
            frame: 0.5,
            curve: vec![],
            rolling: None,
        }
    }
}

/// A sensor that is read line by line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rolling {
    pub from: Lines,
    /// How long each line is open, of all the time.
    pub line: f32,
}

/// Where the first line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    Top = 1,
    Bottom,
    Left,
    Right,
}

/// `OPENS` in shaders/camera.slang.
const OPENS: usize = 256;

impl Exposure {
    /// By when which part of all light is in, as even parts of it have it. Empty when it comes in evenly.
    pub(crate) fn opens(&self) -> Vec<f32> {
        // fine steps of the curve, each with the light that is in by its end
        const FINE: usize = 4096;
        let open = |t: f64| {
            let after = self.curve.partition_point(|[at, _]| *at <= t);
            match (after.checked_sub(1).map(|i| self.curve[i]), self.curve.get(after)) {
                (Some([a, x]), Some(&[b, y])) => x + (y - x) * (t - a) / (b - a),
                (Some([_, x]), None) | (None, Some(&[_, x])) => x,
                (None, None) => 1.0,
            }
            .max(0.0)
        };
        let mut sum = 0.0;
        let steps = (0..FINE).map(|i| {
            sum += open((i as f64 + 0.5) / FINE as f64);
            sum
        });
        let by: Vec<f64> = steps.collect();
        if self.curve.is_empty() || sum <= 0.0 || !sum.is_finite() {
            return vec![];
        }
        let when = |i: usize| {
            let light = sum * i as f64 / OPENS as f64;
            let k = by.partition_point(|x| *x < light).min(FINE - 1);
            let before = if k == 0 { 0.0 } else { by[k - 1] };
            let part = ((light - before) / (by[k] - before).max(1e-300)).clamp(0.0, 1.0);
            ((k as f64 + part) / FINE as f64) as f32
        };
        (0..=OPENS).map(when).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_lets_light_in_as_it_says() {
        let of = |curve: &[[f64; 2]]| Exposure {
            curve: curve.to_vec(),
            ..Exposure::default()
        };
        assert!(of(&[]).opens().is_empty());
        // open alike for the first half, and shut after that
        let half = of(&[[0.0, 1.0], [0.5, 1.0], [0.5, 0.0], [1.0, 0.0]]).opens();
        assert!(
            half.iter()
                .enumerate()
                .all(|(i, t)| (t - i as f32 / 512.0).abs() < 1e-3)
        );
        // opens and shuts evenly: a quarter of its area is in after half the way to the top's root
        let peak = of(&[[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]]).opens();
        assert!((peak[64] - 0.125f32.sqrt()).abs() < 1e-3 && (peak[128] - 0.5).abs() < 1e-3);
    }
}
