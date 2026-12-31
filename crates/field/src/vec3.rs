// SPDX-License-Identifier: GPL-3.0-or-later
//! The little vector math shapes need, in 32 and 64 bits.

use std::ops::{Add, Div, Mul, Sub};

pub type V3 = [f32; 3];

/// A number of 32 or 64 bits.
pub trait Real:
    Copy + PartialOrd + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self>
{
    fn of(x: f64) -> Self;
    fn sqrt(self) -> Self;
    fn abs(self) -> Self;
    fn min(self, other: Self) -> Self;
    fn max(self, other: Self) -> Self;
    fn floor(self) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
    fn atan2(self, x: Self) -> Self;
}

macro_rules! real {
    ($t:ident, $sin:path, $cos:path, $atan2:path) => {
        impl Real for $t {
            fn of(x: f64) -> $t {
                x as $t
            }
            fn sqrt(self) -> $t {
                $t::sqrt(self)
            }
            fn abs(self) -> $t {
                $t::abs(self)
            }
            fn min(self, other: $t) -> $t {
                $t::min(self, other)
            }
            fn max(self, other: $t) -> $t {
                $t::max(self, other)
            }
            fn floor(self) -> $t {
                $t::floor(self)
            }
            fn sin(self) -> $t {
                $sin(self)
            }
            fn cos(self) -> $t {
                $cos(self)
            }
            fn atan2(self, x: $t) -> $t {
                $atan2(self, x)
            }
        }
    };
}

real!(f32, f32::sin, f32::cos, f32::atan2);
// to the bit the same on every PC
real!(f64, libm::sin, libm::cos, libm::atan2);

pub fn add<T: Real>(a: [T; 3], b: [T; 3]) -> [T; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub<T: Real>(a: [T; 3], b: [T; 3]) -> [T; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn scale<T: Real>(a: [T; 3], by: T) -> [T; 3] {
    a.map(|x| x * by)
}

pub fn dot<T: Real>(a: [T; 3], b: [T; 3]) -> T {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross<T: Real>(a: [T; 3], b: [T; 3]) -> [T; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn long<T: Real>(a: [T; 3]) -> T {
    dot(a, a).sqrt()
}

/// The same way with length 1. Nothing sensible for a zero vector.
pub fn unit<T: Real>(a: [T; 3]) -> [T; 3] {
    let long = long(a);
    a.map(|x| x / long)
}
