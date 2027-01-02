// SPDX-License-Identifier: GPL-3.0-or-later
//! Balls in the light of a studio, for plain views: a surface gets the color its ball has where it faces the same way, seen from the eye.
//! They are worked out from a few numbers, so there are no pictures with a licence of their own.

use orrastra_field::V3;

/// Each way of the picture a view gets of one.
pub(crate) const SIDE: usize = 256;

#[derive(Debug)]
pub struct MatCap {
    pub name: &'static str,
    /// Red, green and blue, linear.
    base: V3,
    /// How far light goes round it, as in wax and skin, and the color it gets on the way.
    wraps: f32,
    through: V3,
    /// Of the soft light from the lower right.
    fill: f32,
    everywhere: f32,
    shine: f32,
    /// How small its highlight is.
    gloss: f32,
    rim: f32,
    /// How much of the studio is mirrored in it.
    mirrors: f32,
    /// Steps of light from dark to bright. 0: smooth.
    steps: f32,
}

const CLAY: MatCap = MatCap {
    name: "clay",
    base: [0.5, 0.42, 0.35],
    wraps: 0.15,
    through: [0.0; 3],
    fill: 0.12,
    everywhere: 0.05,
    shine: 0.08,
    gloss: 12.0,
    rim: 0.1,
    mirrors: 0.0,
    steps: 0.0,
};

/// The colors of this one say which way a surface faces.
const WAYS: &str = "normals";

/// All there are, the usual one first.
pub static MATCAPS: [MatCap; 9] = [
    CLAY,
    MatCap {
        name: "studio gray",
        base: [0.5, 0.51, 0.54],
        wraps: 0.05,
        shine: 0.22,
        gloss: 32.0,
        rim: 0.14,
        ..CLAY
    },
    MatCap {
        name: "red wax",
        base: [0.45, 0.03, 0.02],
        wraps: 0.3,
        fill: 0.3,
        everywhere: 0.14,
        through: [0.9, 0.18, 0.08],
        shine: 0.55,
        gloss: 90.0,
        rim: 0.06,
        ..CLAY
    },
    MatCap {
        name: "chrome",
        base: [0.55, 0.56, 0.58],
        wraps: 0.0,
        fill: 0.0,
        everywhere: 0.0,
        shine: 0.9,
        gloss: 200.0,
        rim: 0.0,
        mirrors: 1.0,
        ..CLAY
    },
    MatCap {
        name: "jade",
        base: [0.08, 0.3, 0.18],
        wraps: 0.45,
        through: [0.35, 0.75, 0.45],
        shine: 0.45,
        gloss: 70.0,
        rim: 0.18,
        ..CLAY
    },
    MatCap {
        name: "ceramic",
        base: [0.72, 0.71, 0.68],
        wraps: 0.1,
        shine: 0.65,
        gloss: 120.0,
        rim: 0.08,
        mirrors: 0.18,
        ..CLAY
    },
    MatCap {
        name: "skin",
        base: [0.62, 0.36, 0.27],
        wraps: 0.4,
        through: [0.8, 0.25, 0.15],
        shine: 0.18,
        gloss: 20.0,
        ..CLAY
    },
    MatCap {
        name: "toon",
        base: [0.45, 0.47, 0.52],
        wraps: 0.0,
        fill: 0.0,
        everywhere: 0.18,
        shine: 0.6,
        gloss: 160.0,
        rim: 0.0,
        steps: 3.0,
        ..CLAY
    },
    MatCap { name: WAYS, ..CLAY },
];

fn dot(a: V3, b: V3) -> f32 {
    (0..3).map(|k| a[k] * b[k]).sum()
}

fn unit(a: V3) -> V3 {
    a.map(|x| x / dot(a, a).sqrt())
}

/// What a mirror sees: a floor, a soft sky, a bright line between them and two lamps. All of it is brighter at the left, so that two sides of
/// a box differ.
fn studio([x, y, _]: V3) -> f32 {
    let sky = if y > 0.0 { 0.55 + 0.4 * y } else { 0.36 + 0.12 * y } - 0.2 * x;
    let spot = |a: f32, b: f32| (-(a * a + b * b)).exp();
    let lamps = 2.2 * spot((x + 0.55) / 0.22, (y - 0.55) / 0.3) + 0.9 * spot((x - 0.7) / 0.12, (y - 0.1) / 0.45);
    sky + 0.35 * spot(y / 0.06, 0.0) + lamps
}

/// From 0 to 1 around a border. It takes some dots of the picture to do so: on a large flat side one sees each of them, and a sudden border as
/// a stair.
fn goes_over(border: f32, x: f32) -> f32 {
    let part = ((x - border) / 0.16 + 0.5).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

impl MatCap {
    pub fn named(name: &str) -> Option<&'static MatCap> {
        MATCAPS.iter().find(|m| m.name == name)
    }

    /// Its color on a screen where it faces so far to the right and up, from -1 to 1. Beside the ball, that of its nearest edge.
    pub fn at(&self, [x, y]: [f32; 2]) -> V3 {
        let far = x.hypot(y).max(0.999) / 0.999;
        let [x, y] = [x / far, y / far];
        let way = [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()];
        if self.name == WAYS {
            return way.map(|c| c * 0.5 + 0.5);
        }
        let (key, fill) = (unit([-0.5, 0.55, 0.67]), unit([0.6, -0.35, 0.72]));
        let z = way[2];
        let straight = dot(way, key);
        // without a kink where the light ends, which would look like one of the surface
        let soft_end = |x: f32| if x < 0.1 { (x + 0.1).max(0.0).powi(2) / 0.4 } else { x };
        let wrapped = soft_end((straight + self.wraps) / (1.0 + self.wraps)).min(1.0);
        let stepped = |x: f32| {
            let next = (x * self.steps).floor() + 0.5;
            (next - 0.5 + goes_over(next, x * self.steps)) / self.steps
        };
        let bright = if self.steps > 0.0 { stepped(wrapped) } else { wrapped };
        let soft = soft_end(dot(way, fill)) * self.fill + z * z * 0.22 * (1.0 - self.mirrors);
        let light = (bright + soft + self.everywhere) * (0.725 + 0.275 * y); // its lower side is in its own shadow
        let round = (wrapped - soft_end(straight)).max(0.0) * 0.35;
        let half = unit([key[0], key[1], key[2] + 1.0]);
        let mut shine = dot(way, half).max(0.0).powf(self.gloss);
        if self.steps > 0.0 {
            shine = goes_over(0.25, shine);
        }
        let white = shine * self.shine + (1.0 - z).powi(3) * self.rim * (0.5 + y).clamp(0.0, 1.0);
        let back = [2.0 * z * x, 2.0 * z * y, 2.0 * z * z - 1.0];
        let mirrored = self.mirrors * studio(back) * (0.6 + 0.4 * (1.0 - z).powi(5));
        std::array::from_fn(|k| {
            let own = self.base[k] * light + self.through[k] * round + white;
            let all = own * (1.0 - self.mirrors) + self.base[k] * mirrored;
            let all = (all / (1.0 + 0.15 * all)).clamp(0.0, 1.0); // bright spots end softly
            if all <= 0.003_130_8 {
                12.92 * all
            } else {
                1.055 * all.powf(1.0 / 2.4) - 0.055
            }
        })
    }

    /// Row by row from the top, a byte for each of red, green and blue.
    pub(crate) fn picture(&self) -> Vec<u32> {
        let side = |i: usize| (i as f32 + 0.5) / SIDE as f32 * 2.0 - 1.0;
        let all = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| [side(x), -side(y)]));
        all.map(|at| {
            let [r, g, b] = self.at(at).map(|c| (c * 255.0 + 0.5) as u32);
            r | g << 8 | b << 16
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat side close to the eye has few dots of a ball all over it.
    #[test]
    fn no_ball_has_a_border_that_shows_its_dots() {
        for ball in &MATCAPS {
            let all = ball.picture();
            let mut most = 0;
            for (i, dot) in all.iter().enumerate() {
                let beside = [(i % SIDE + 1 < SIDE).then(|| i + 1), Some(i + SIDE)];
                for other in beside.into_iter().flatten().filter_map(|k| all.get(k)) {
                    let apart = |k: usize| dot.to_le_bytes()[k].abs_diff(other.to_le_bytes()[k]);
                    most = most.max((0..3).map(apart).max().unwrap_or(0));
                }
            }
            println!("{}: {most}", ball.name);
            assert!(
                most <= 48,
                "{} has dots beside each other that differ by {most}",
                ball.name
            );
        }
    }
}
