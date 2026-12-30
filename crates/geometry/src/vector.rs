// SPDX-License-Identifier: GPL-3.0-or-later
//! Places and directions of 64-bit numbers.

pub type Vector = [f64; 3];

pub fn less(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|k| a[k] - b[k])
}

/// `a` and `times` b.
pub fn plus(a: Vector, b: Vector, times: f64) -> Vector {
    std::array::from_fn(|k| a[k] + b[k] * times)
}

pub fn times(a: Vector, by: f64) -> Vector {
    a.map(|x| x * by)
}

pub fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn long(a: Vector) -> f64 {
    dot(a, a).sqrt()
}

/// The same direction, as long as 1; `other` when it is no direction.
pub fn unit(a: Vector, other: Vector) -> Vector {
    match long(a) {
        size if size > 1e-30 => a.map(|x| x / size),
        _ => other,
    }
}
