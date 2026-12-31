// SPDX-License-Identifier: GPL-3.0-or-later
//! White balance.

/// The color of what glows, in the diagram of 1960 (u, v), each [`STEP`] mired from 25 (40,000 K) to 1,000 (1,000 K): Planck's law seen
/// by the CIE's observer of 1931, as the old app worked it out.
#[rustfmt::skip]
const GLOWS: [[f64; 2]; 41] = [
    [0.181691, 0.269798], [0.183821, 0.276896], [0.186581, 0.284633], [0.190025, 0.292647],
    [0.194162, 0.300608], [0.198962, 0.308259], [0.204368, 0.315423], [0.210308, 0.322002],
    [0.216708, 0.327947], [0.223495, 0.333251], [0.230604, 0.337932], [0.237975, 0.342022],
    [0.245553, 0.345561], [0.253293, 0.348595], [0.261152, 0.351170], [0.269096, 0.353332],
    [0.277091, 0.355126], [0.285112, 0.356592], [0.293135, 0.357769], [0.301139, 0.358694],
    [0.309107, 0.359397], [0.317024, 0.359907], [0.324878, 0.360251], [0.332656, 0.360452],
    [0.340350, 0.360529], [0.347951, 0.360502], [0.355453, 0.360384], [0.362850, 0.360192],
    [0.370136, 0.359936], [0.377307, 0.359626], [0.384360, 0.359273], [0.391291, 0.358884],
    [0.398099, 0.358466], [0.404780, 0.358024], [0.411334, 0.357564], [0.417759, 0.357091],
    [0.424054, 0.356607], [0.430218, 0.356117], [0.436251, 0.355623], [0.442154, 0.355127],
    [0.447925, 0.354632],
];
const STEP: f64 = 24.375;

/// From linear Rec.709 to XYZ, and from there to what the eye's three receptors get (Bradford).
const XYZ: M = [
    [0.412_390_799_3, 0.357_584_339_4, 0.180_480_788_4],
    [0.212_639_005_9, 0.715_168_678_8, 0.072_192_315_4],
    [0.019_330_818_7, 0.119_194_779_8, 0.950_532_152_2],
];
const EYE: M = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

type M = [[f64; 3]; 3];

/// What makes light of this temperature look white, for linear Rec.709. `tint` takes out green above 0 and magenta below: 3,000 of it are 1
/// in that diagram.
pub fn balance(kelvin: f32, tint: f32) -> [[f32; 3]; 3] {
    let at = ((1e6 / f64::from(kelvin.clamp(1000.0, 40_000.0)) - 25.0) / STEP).clamp(0.0, 40.0);
    let i = (at as usize).clamp(1, 38);
    let t = at - i as f64;
    // a smooth curve through the four around it, and which way it goes there
    let around: [[f64; 2]; 4] = std::array::from_fn(|k| GLOWS[i - 1 + k]);
    let of = |by: [f64; 4]| [0, 1].map(|c| (0..4).map(|k| around[k][c] * by[k]).sum::<f64>());
    let on = of([
        -t * (t - 1.0) * (t - 2.0) / 6.0,
        (t + 1.0) * (t - 1.0) * (t - 2.0) / 2.0,
        -(t + 1.0) * t * (t - 2.0) / 2.0,
        (t + 1.0) * t * (t - 1.0) / 6.0,
    ]);
    let along = of([
        -(3.0 * t * t - 6.0 * t + 2.0) / 6.0,
        (3.0 * t * t - 4.0 * t - 1.0) / 2.0,
        -(3.0 * t * t - 2.0 * t - 2.0) / 2.0,
        (3.0 * t * t - 1.0) / 6.0,
    ]);
    // square to it, toward green
    let long = along[0].hypot(along[1]);
    let mut green = [-along[1] / long, along[0] / long];
    if green[1] < 0.0 {
        green = green.map(|g| -g);
    }
    let [u, v] = [0, 1].map(|c| on[c] + green[c] * f64::from(tint) / 3000.0);
    let whole = 2.0 * u - 8.0 * v + 4.0;
    let (x, y) = (3.0 * u / whole, 2.0 * v / whole);
    let white = [x / y, 1.0, (1.0 - x - y) / y];
    let day = XYZ.map(|row| row.iter().sum::<f64>());
    let (from, to) = (apply(&EYE, white), apply(&EYE, day));
    let to_eye = product(&EYE, &XYZ);
    let scaled: M = std::array::from_fn(|r| to_eye[r].map(|x| x * to[r] / from[r]));
    product(&inverse(&to_eye), &scaled).map(|row| row.map(|x| x as f32))
}

fn apply(m: &M, v: [f64; 3]) -> [f64; 3] {
    m.map(|row| (0..3).map(|k| row[k] * v[k]).sum())
}

fn product(a: &M, b: &M) -> M {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn inverse(m: &M) -> M {
    let part = |r: usize, c: usize| {
        let at = |i: usize, j: usize| m[(r + i) % 3][(c + j) % 3];
        at(1, 1) * at(2, 2) - at(1, 2) * at(2, 1)
    };
    let whole: f64 = (0..3).map(|c| m[0][c] * part(0, c)).sum();
    std::array::from_fn(|r| std::array::from_fn(|c| part(c, r) / whole))
}
