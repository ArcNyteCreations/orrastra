// SPDX-License-Identifier: GPL-3.0-or-later

use orrastra_scene::{Turn, V3};

pub(crate) fn along(at: V3, way: V3, far: f64) -> V3 {
    std::array::from_fn(|i| at[i] + way[i] * far)
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

pub(crate) fn long(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// The way across two others.
pub(crate) fn across(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

pub(crate) fn column(axes: &Turn, i: usize) -> V3 {
    std::array::from_fn(|r| axes[r][i])
}
