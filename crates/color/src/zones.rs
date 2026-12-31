// SPDX-License-Identifier: GPL-3.0-or-later
//! Light as false colors, to see at a glance how bright each place is.

use crate::luminance;

pub struct Zone {
    /// In stops from middle gray: it begins here and ends where the next one does.
    pub from: f32,
    /// As the screen takes it.
    pub color: [f32; 3],
    pub name: &'static str,
}

const fn zone(from: f32, color: u32, name: &'static str) -> Zone {
    let [_, r, g, b] = color.to_be_bytes();
    let color = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
    Zone { from, color, name }
}

/// From dark to bright.
pub const ZONES: [Zone; 11] = [
    zone(f32::NEG_INFINITY, 0x101014, "Black"),
    zone(-8.0, 0x3a1a5c, "Nearly black"),
    zone(-6.0, 0x1f3fa8, "Very dark"),
    zone(-4.0, 0x1f86c9, "Dark"),
    zone(-2.0, 0x2fa79a, "Shade"),
    zone(-0.5, 0x8c8c8c, "Middle gray"),
    zone(0.5, 0x57a83a, "Light skin"),
    zone(1.5, 0xc9c02f, "Bright"),
    zone(2.5, 0xe88a1a, "White paper in the sun"),
    zone(4.0, 0xd8341f, "Lamps"),
    zone(6.0, 0xffffff, "Far too bright"),
];

/// How far light is from middle gray, in stops.
pub fn stops(light: [f32; 3]) -> f32 {
    (luminance(light).max(0.0) / 0.18).log2()
}
