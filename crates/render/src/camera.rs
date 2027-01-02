// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a picture is taken from, and through what: the other half of shaders/camera.slang.

use std::f64::consts::PI;

use orrastra_field::V3;

use crate::paths::ViewOnCard;

/// Where a picture is taken from. Places on it: x from -1 to 1 over its width, and y as long as x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub at: [f64; 3],
    /// To the right, up and back, each of length 1.
    pub axes: [[f64; 3]; 3],
    pub kind: Projection,
    /// Of a pixel, its width over its height.
    pub pixel: f64,
    /// How far the lens moves the picture aside without turning, in widths of the picture. Only with straight lines and without perspective.
    pub shift: [f64; 2],
    /// What is nearer or farther is left out: in meters along the axis or, for a camera that looks around, along each ray.
    pub clip: [f64; 2],
    pub bend: Bend,
    /// How dark the corners get: 0 not at all, 1 as with a simple lens.
    pub falloff: f64,
    /// The opening of the lens. Without one, all is sharp.
    pub iris: Option<Iris>,
    /// Only a part of the picture is made, or more than all of it.
    pub part: Option<Part>,
}

/// A part of a picture, in pixels. Those that are made are the same as in the whole one, to the bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub whole: [u32; 2],
    /// Its upper left corner. Below 0 it begins outside.
    pub begin: [i32; 2],
}

/// How a camera lays what is around it on a flat picture. All angles are in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// As an eye: straight lines stay straight, far things are small. `half` is half the picture's height at distance 1.
    Eye { half: f64 },
    /// Without perspective. `half` is half the picture's height, and its rays start so far `before` the camera.
    Flat { half: f64, before: f64 },
    /// As a map of the world: from the lowest to the highest latitude, and from left to right.
    Globe { up: [f64; 2], round: [f64; 2] },
    /// A quarter of all around, with even angles.
    CubeFace,
    /// What a ball that is a mirror shows from far away.
    MirrorBall,
    /// The angle from the axis grows evenly with the distance from the middle, up to half of `sees`.
    Fisheye { sees: f64 },
    /// As real fisheyes draw. `long` is the lens in halves of the sensor's width.
    FisheyeLens { sees: f64, long: f64 },
    /// A lens that was measured: the angle from the distance to the middle in halves of the sensor's width, from its five numbers.
    FisheyeMeasured { sees: f64, numbers: [f64; 5] },
    /// Around from left to right, and up between two heights at distance 1.
    Cylinder { round: [f64; 2], heights: [f64; 2] },
}

/// How a lens bends straight lines, in Brown's numbers over half the picture's width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bend {
    /// Alike all around: more than 0 as a barrel, less as a cushion.
    pub round: [f64; 3],
    /// Of a lens that sits beside the middle.
    pub decentre: [f64; 2],
    /// More along x and along y.
    pub uneven: [f64; 2],
}

/// The opening of a lens. What is not where it is sharp is blurred in the shape of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iris {
    /// Half its height, in meters.
    pub radius: f64,
    /// Its height over its width.
    pub tall: f64,
    /// Where it is sharp, in meters: on a plane square to the axis or, for a camera that looks around, on a ball.
    pub focus: f64,
    /// How much farther ahead that plane is for each meter to the right and up.
    pub lean: [f64; 2],
    /// Under 3 it is round.
    pub blades: u32,
    /// Of the blades, in radians.
    pub turn: f64,
    /// 0: the blades are straight, 1: they make a circle.
    pub curved: f64,
}

/// What a place on a picture shows lies along this.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub from: [f64; 3],
    /// Of length 1.
    pub way: [f64; 3],
    pub near: f64,
    pub far: f64,
    /// Of the light that comes along it, what arrives.
    pub share: f64,
}

impl View {
    /// The eye is no farther from [`View::middle`].
    pub(crate) const OFF_MIDDLE: f32 = 56.0;

    /// A camera like an eye.
    pub fn plain(at: [f64; 3], axes: [[f64; 3]; 3], half: f64) -> View {
        View {
            at,
            axes,
            kind: Projection::Eye { half },
            pixel: 1.0,
            shift: [0.0; 2],
            clip: [0.0, f64::INFINITY],
            bend: Bend::default(),
            falloff: 0.0,
            iris: None,
            part: None,
        }
    }

    /// Whether the card can go on counting from this point, the [`View::middle`] of an earlier view: one that goes back and forth over
    /// the border between two would have everything counted anew each time.
    pub(crate) fn counts_from(&self, middle: [f64; 3]) -> bool {
        const HOLDS: f64 = 48.0;
        let away = (0..3).map(|k| (self.at[k] - middle[k]).powi(2)).sum::<f64>().sqrt();
        away <= HOLDS || middle == self.middle()
    }

    /// The size of the whole picture when this one has `size`, and where in it that begins.
    fn whole(&self, size: [u32; 2]) -> Part {
        self.part.unwrap_or(Part {
            whole: size,
            begin: [0; 2],
        })
    }

    /// The point the card counts from. It is near the eye, where its numbers have to be finest.
    pub(crate) fn middle(&self) -> [f64; 3] {
        self.at.map(|x| (x / 64.0).round() * 64.0)
    }

    /// The picture's height over its width, as seen.
    fn high(&self, size: [u32; 2]) -> f64 {
        f64::from(size[1]) / (f64::from(size[0]) * self.pixel)
    }

    /// What this place on a picture shows through the middle of the lens, in pixels from its upper left corner. `None` where it shows nothing.
    pub fn ray(&self, size: [u32; 2], place: [f64; 2]) -> Option<Ray> {
        let Part { whole: size, begin } = self.whole(size);
        let place = [0, 1].map(|k| place[k] + f64::from(begin[k]));
        let high = self.high(size);
        let [u, v] = [place[0] / f64::from(size[0]), 1.0 - place[1] / f64::from(size[1])];
        let p = self.bend.at([2.0 * u - 1.0, (2.0 * v - 1.0) * high]);
        let between = |[a, b]: [f64; 2], share: f64| a + (b - a) * share;
        let fisheye = |sees: f64, angle: f64| {
            let r = p[0].hypot(p[1]);
            let side = p.map(|x| if r > 0.0 { x / r } else { 0.0 });
            (angle.abs() <= sees / 2.0).then(|| [side[0] * angle.sin(), side[1] * angle.sin(), angle.cos()])
        };
        let aside = |half: f64| [0, 1].map(|k| (p[k] + 2.0 * self.shift[k]) * half / high);
        let (mut from, mut start, mut share) = ([0.0; 3], 0.0, 1.0);
        let way = match self.kind {
            Projection::Eye { half } => {
                let [x, y] = aside(half);
                share = 1.0 + self.falloff * ((1.0 + x * x + y * y).powi(-2) - 1.0);
                [x, y, 1.0]
            }
            Projection::Flat { half, before } => {
                let [x, y] = aside(half);
                (from, start) = ([x, y, -before], before);
                [0.0, 0.0, 1.0]
            }
            Projection::Globe { up, round } => {
                let (up, round) = (between(up, v), between(round, u));
                [up.cos() * round.sin(), up.sin(), up.cos() * round.cos()]
            }
            Projection::CubeFace => [(u - 0.5) * PI / 2.0, (v - 0.5) * PI / 2.0, PI / 4.0].map(f64::tan),
            Projection::MirrorBall => {
                let q = p.map(|x| x / high.min(1.0));
                let r = q[0] * q[0] + q[1] * q[1];
                let side = 2.0 * (r <= 1.0).then(|| (1.0 - r).sqrt())?;
                [side * q[0], side * q[1], 1.0 - 2.0 * r]
            }
            Projection::Fisheye { sees } => fisheye(sees, p[0].hypot(p[1]) / high.min(1.0) * sees / 2.0)?,
            Projection::FisheyeLens { sees, long } => {
                let sin = p[0].hypot(p[1]) / (2.0 * long);
                fisheye(sees, 2.0 * (sin < 1.0).then(|| sin.asin())?)?
            }
            Projection::FisheyeMeasured { sees, numbers } => fisheye(sees, measured(&numbers, p[0].hypot(p[1])))?,
            Projection::Cylinder { round, heights } => {
                let round = between(round, u);
                [round.sin(), between(heights, v), round.cos()]
            }
        };
        let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
        let way = way.map(|x| x / long);
        let along = if self.kind.looks_ahead() { way[2] } else { 1.0 };
        let [right, up, back] = self.axes;
        let turned = |v: [f64; 3]| std::array::from_fn(|k| right[k] * v[0] + up[k] * v[1] - back[k] * v[2]);
        let beside: [f64; 3] = turned(from);
        Some(Ray {
            from: std::array::from_fn(|k| self.at[k] + beside[k]),
            way: turned(way),
            near: start + self.clip[0] / along,
            far: start + self.clip[1] / along,
            share,
        })
    }

    /// Where a picture shows this point, in pixels from its upper left corner: the other way round of [`View::ray`]. `None` for one that isn't
    /// before the eye, and for a picture that bends straight lines.
    pub(crate) fn pixel(&self, size: [u32; 2], at: [f64; 3]) -> Option<[f64; 2]> {
        let Part { whole: size, begin } = self.whole(size);
        let [x, y, back] = self
            .axes
            .map(|a| (0..3).map(|k| a[k] * (at[k] - self.at[k])).sum::<f64>());
        let (half, [x, y]) = match self.kind {
            _ if self.bend != Bend::default() => return None,
            Projection::Eye { half } if back < -1e-6 => (half, [x / -back, y / -back]),
            Projection::Flat { half, .. } => (half, [x, y]),
            _ => return None,
        };
        let high = self.high(size);
        let p = [
            x * high / half - 2.0 * self.shift[0],
            y * high / half - 2.0 * self.shift[1],
        ];
        let place = [(p[0] + 1.0) / 2.0, (1.0 - p[1] / high) / 2.0];
        Some([0, 1].map(|k| place[k] * f64::from(size[k]) - f64::from(begin[k])))
    }

    /// How wide a pixel is at distance 1 or, without perspective, everywhere.
    pub(crate) fn pixel_wide(&self, size: [u32; 2]) -> f64 {
        self.on_card(self.middle(), size).grows.into()
    }

    pub(crate) fn on_card(&self, middle: [f64; 3], size: [u32; 2]) -> ViewOnCard {
        let Part { whole: size, begin } = self.whole(size);
        let small = |v: [f64; 2]| v.map(|x| x as f32);
        let [right, up, back] = self.axes.map(|a| a.map(|x| x as f32));
        let high = self.high(size);
        let [wide, tall] = size.map(f64::from);
        let least = high.min(1.0);
        let two = |[a, b]: [f64; 2], [c, d]: [f64; 2]| vec![a, b, c, d];
        let most = |across: [f64; 2], up: [f64; 2]| {
            ((across[1] - across[0]) / wide)
                .abs()
                .max(((up[1] - up[0]) / tall).abs())
        };
        // the numbers of its kind, and how much wider a pixel gets with each meter, its longer side in the middle of a lens that bends nothing
        let (kind, number, grows) = match self.kind {
            Projection::Eye { half } => (0, vec![half], 2.0 * half / tall * self.pixel.max(1.0)),
            Projection::Flat { half, before } => (1, vec![half, before], 2.0 * half / tall * self.pixel.max(1.0)),
            Projection::Globe { up, round } => (2, two(up, round), most(round, up)),
            Projection::CubeFace => (3, vec![], PI / 2.0 / wide.min(tall)),
            Projection::MirrorBall => (4, vec![], 4.0 / wide / least),
            Projection::Fisheye { sees } => (5, vec![sees / 2.0], sees / wide / least),
            Projection::FisheyeLens { sees, long } => (6, vec![sees / 2.0, long], 2.0 / wide / long),
            Projection::FisheyeMeasured { sees, numbers } => {
                let ends = ends(&numbers, sees / 2.0);
                let all = [&[sees / 2.0][..], &numbers, &[ends]].concat();
                (7, all, sees / 2.0 / ends * 2.0 / wide)
            }
            Projection::Cylinder { round, heights } => (8, two(round, heights), most(round, heights)),
        };
        let iris = self.iris.unwrap_or(Iris {
            radius: 0.0,
            tall: 1.0,
            focus: 1.0,
            lean: [0.0; 2],
            blades: 0,
            turn: 0.0,
            curved: 0.0,
        });
        ViewOnCard {
            iris: small([iris.radius / iris.tall, iris.radius]),
            focus: iris.focus as f32,
            sides: iris.blades,
            lean: small(iris.lean),
            turn: iris.turn as f32,
            curved: iris.curved as f32,
            at: std::array::from_fn::<f32, 3, _>(|k| (self.at[k] - middle[k]) as f32) as V3,
            kind,
            right,
            high: high as f32,
            up,
            near: self.clip[0] as f32,
            back,
            far: self.clip[1].min(ENDLESS) as f32,
            round: self.bend.round.map(|x| x as f32),
            falloff: self.falloff as f32,
            decentre: small(self.bend.decentre),
            uneven: small(self.bend.uneven),
            aside: small(self.shift.map(|x| 2.0 * x)),
            grows: grows as f32,
            bends: (self.bend != Bend::default()).into(),
            number: std::array::from_fn(|i| number.get(i).map_or(0.0, |x| *x as f32)),
            whole: size,
            begin,
            ..Default::default()
        }
    }
}

/// As in shaders/light.slang.
const ENDLESS: f64 = 1e30;

impl Projection {
    /// Whether it shows only what lies before it, on a flat plane.
    fn looks_ahead(&self) -> bool {
        matches!(self, Projection::Eye { .. } | Projection::Flat { .. })
    }
}

impl Bend {
    /// Where a lens that bends nothing shows what this one shows here.
    fn at(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let (r, [a, b, c], [d, e]) = (x * x + y * y, self.round, self.decentre);
        let round = 1.0 + r * (a + r * (b + r * c));
        [
            (x * round + 2.0 * d * x * y + e * (r + 2.0 * x * x)) * (1.0 + self.uneven[0] * x * x),
            (y * round + d * (r + 2.0 * y * y) + 2.0 * e * x * y) * (1.0 + self.uneven[1] * y * y),
        ]
    }
}

fn measured(numbers: &[f64; 5], r: f64) -> f64 {
    numbers.iter().rev().fold(0.0, |sum, k| sum * r + k)
}

/// How far from the middle a measured fisheye shows this angle, or, when it never does, its widest one.
fn ends(numbers: &[f64; 5], angle: f64) -> f64 {
    let mut steps = (0..4000).map(|i| f64::from(i) * 0.002);
    let ends = steps.find(|&r| measured(numbers, r + 0.002) <= measured(numbers, r) || measured(numbers, r) >= angle);
    ends.unwrap_or(8.0).max(0.002)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use bytemuck::{Pod, Zeroable};
    use orrastra_gpu::{Buffer, Card, Compute, Memory, Turns};

    use super::*;

    #[derive(Clone, Copy, Pod, Zeroable)]
    #[repr(C)]
    struct Asks {
        view: u64,
        found: u64,
        size: [u32; 2],
        away: f32,
        spare: u32,
    }

    /// Whatever a pixel shows is on that pixel, with every kind of camera.
    #[test]
    fn a_point_is_where_the_picture_shows_it() {
        let card = Arc::new(Card::open(None).unwrap());
        let mut turns = Turns::new(&card).unwrap();
        let program = Compute::new(&card, orrastra_gpu::code!("there_and_back"), "there_and_back").unwrap();
        let size = [64, 40];
        let axes = [[0.8, 0.6, 0.0], [0.0, 0.0, 1.0], [0.6, -0.8, 0.0]];
        let eye = View {
            shift: [0.2, -0.1],
            falloff: 1.0,
            pixel: 1.5,
            ..View::plain([3.0, -2.0, 1.0], axes, 0.6)
        };
        let bend = Bend {
            round: [0.08, -0.02, 0.01],
            decentre: [0.01, -0.02],
            uneven: [0.05, -0.03],
        };
        let numbers = [0.0, 0.9, 0.0, -0.05, 0.0];
        let of = |kind| View { kind, ..eye };
        let sees = 3.4;
        for view in [
            eye,
            View { bend, ..eye },
            View {
                part: Some(Part {
                    whole: [80, 60],
                    begin: [-4, 15],
                }),
                ..eye
            },
            of(Projection::Flat { half: 2.0, before: 5.0 }),
            of(Projection::Globe {
                up: [-1.2, 1.4],
                round: [-3.0, 2.0],
            }),
            of(Projection::CubeFace),
            of(Projection::MirrorBall),
            of(Projection::Fisheye { sees }),
            View {
                bend,
                ..of(Projection::FisheyeLens { sees, long: 0.6 })
            },
            of(Projection::FisheyeMeasured { sees, numbers }),
            of(Projection::Cylinder {
                round: [-2.0, 2.5],
                heights: [-1.0, 0.5],
            }),
        ] {
            let told = Buffer::of(&card, &[view.on_card([0.0; 3], size)]).unwrap();
            let bytes = u64::from(size[0] * size[1]) * 16;
            let found = Buffer::new(&card, bytes, Memory::Read).unwrap();
            let asks = Asks {
                view: told.address(),
                found: found.address(),
                size,
                away: 7.0,
                spare: 0,
            };
            let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
            work.compute(&program, &asks, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
            work.send().unwrap();
            turns.finish().unwrap();
            let mut shown = 0;
            for (i, [x, y, depth, share]) in found.read::<[f32; 4]>().into_iter().enumerate() {
                let at = [i as u32 % size[0], i as u32 / size[0]].map(f64::from);
                let ray = view.ray(size, [at[0] + 0.25, at[1] + 0.75]);
                let there = ray.map_or(0.0, |r| r.share);
                assert!(
                    (f64::from(share) - there).abs() < 1e-5,
                    "{view:?} {at:?}: {share}, not {there}"
                );
                if ray.is_none() {
                    continue;
                }
                shown += 1;
                let off = [f64::from(x) - at[0] - 0.25, f64::from(y) - at[1] - 0.75];
                assert!(
                    depth > 0.0 && off.iter().all(|d| d.abs() < 0.01),
                    "{view:?} {at:?}: {off:?} {depth}"
                );
            }
            assert!(shown > 800, "{view:?} shows only {shown}");
        }
        assert_eq!(card.mistakes(), 0);
    }
}
