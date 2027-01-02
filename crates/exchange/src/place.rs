// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things stand: three rows of a matrix, its last column the place.

pub type V3 = [f64; 3];
pub type Place = [[f64; 4]; 3];

pub(crate) const NONE: Place = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// From a file whose Y points up to ours.
pub(crate) const UPRIGHT: Place = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.0]];

/// Within another one.
pub(crate) fn within(outer: &Place, own: &Place) -> Place {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            let sum: f64 = (0..3).map(|k| outer[r][k] * own[k][c]).sum();
            if c == 3 { sum + outer[r][3] } else { sum }
        })
    })
}

pub(crate) fn stands(place: &Place, p: V3) -> V3 {
    place.map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3])
}

/// The way back. None when something is made flat.
pub(crate) fn back(place: &Place) -> Option<Place> {
    let [a, b, c] = place.map(|[x, y, z, _]| [x, y, z]);
    let all = volume(place);
    let columns = [cross(b, c), cross(c, a), cross(a, b)];
    let turn: [V3; 3] = std::array::from_fn(|r| columns.map(|column| column[r] / all));
    let at = turned(&turn, place.map(|row| 0.0 - row[3]));
    let back: Place = std::array::from_fn(|r| [turn[r][0], turn[r][1], turn[r][2], at[r]]);
    back.as_flattened().iter().all(|x| x.is_finite()).then_some(back)
}

/// How much larger what stands there is, as a power of e.
pub(crate) fn larger(place: &Place) -> f64 {
    volume(place).abs().max(1e-300).ln() / 3.0
}

/// Whether it turns nothing.
pub(crate) fn is_straight(place: &Place) -> bool {
    let long = (0..3)
        .map(|r| (0..3).map(|c| place[r][c].powi(2)).sum::<f64>())
        .sum::<f64>()
        .sqrt();
    (0..3).all(|r| {
        (0..3).all(|c| {
            if r == c {
                place[r][c] > 0.0
            } else {
                place[r][c].abs() < 1e-5 * long
            }
        })
    })
}

/// For ways a surface faces: what a stretched one needs so that they stay upright on it, whatever their length.
pub(crate) fn for_normals(place: &Place) -> [V3; 3] {
    let [a, b, c] = place.map(|[x, y, z, _]| [x, y, z]);
    let mirrored = volume(place) < 0.0;
    [cross(b, c), cross(c, a), cross(a, b)].map(|row| row.map(|x| if mirrored { -x } else { x }))
}

pub(crate) fn turned(rows: &[V3; 3], v: V3) -> V3 {
    rows.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// Below 0 when it mirrors.
pub(crate) fn volume(place: &Place) -> f64 {
    let [a, b, c] = place.map(|[x, y, z, _]| [x, y, z]);
    let up = cross(b, c);
    a[0] * up[0] + a[1] * up[1] + a[2] * up[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// As long as 1, or nothing when it has no length.
pub(crate) fn unit(v: V3) -> [f32; 3] {
    let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    v.map(|x| if long > 0.0 { (x / long) as f32 } else { 0.0 })
}

/// Moved, turned by a quaternion and sized.
pub(crate) fn placed(at: V3, turn: [f64; 4], size: V3) -> Place {
    let long = turn.iter().map(|x| x * x).sum::<f64>().sqrt();
    let [x, y, z, w] = match long > 0.0 {
        true => turn.map(|q| q / long),
        false => [0.0, 0.0, 0.0, 1.0],
    };
    let rows = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    std::array::from_fn(|r| {
        let [a, b, c] = rows[r];
        [a * size[0], b * size[1], c * size[2], at[r]]
    })
}
