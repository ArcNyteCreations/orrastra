// SPDX-License-Identifier: GPL-3.0-or-later
//! What the nodes can know of the scene round them.

use anyhow::Result;
use orrastra_geometry::vector::{Vector, cross, less, long, times, unit};
use orrastra_geometry::{Formula, ValueKind};
use orrastra_scene::Map;

use super::{quick, quick_reads, values};
use crate::{Call, Data, Matrix, NodeCode, Reads};

pub(super) const CODES: &[NodeCode] = &[
    quick_reads("scene_camera", &[Reads::Camera], camera),
    // a final picture is made with other nodes than the ones on the screen; nothing makes one yet
    quick("scene_final", |_| values([Formula::yes(false)])),
];

/// How high the picture is behind the lens, in mm: that of a full frame camera.
const SENSOR: f64 = 24.0;

fn vector(camera: &Map, name: &str, without: Vector) -> Vector {
    let numbers = camera.get(name).and_then(|value| value.list());
    let numbers = numbers.filter(|all| all.len() == 3);
    numbers.map_or(without, |all| std::array::from_fn(|k| all[k].number().unwrap_or(0.0)))
}

fn fixed(rows: [[f64; 4]; 4]) -> Data {
    let matrix: Matrix = rows.map(|row| row.map(Formula::number));
    Data::Matrix(matrix.into())
}

fn camera(call: &Call) -> Result<Vec<Data>> {
    let camera = &*call.camera()?;
    let number = |name: &str, without: f64| camera.get(name).and_then(|v| v.number()).unwrap_or(without);
    let (eye, up) = (vector(camera, "eye", [0.0; 3]), vector(camera, "up", [0.0, 0.0, 1.0]));
    let to = less(vector(camera, "target", [0.0; 3]), eye);
    let (away, ahead) = (long(to), unit(to, [0.0, 1.0, 0.0]));
    let mut right = cross(ahead, up);
    if long(right) < 1e-9 {
        right = cross(ahead, [0.0, 1.0, 0.0]); // straight up or down
    }
    let right = unit(right, [1.0, 0.0, 0.0]);
    let (up, back) = (cross(right, ahead), times(ahead, -1.0));
    let row = |k: usize| [right[k], up[k], back[k], eye[k]];
    let place = [row(0), row(1), row(2), [0.0, 0.0, 0.0, 1.0]];

    let angle = number("fov", 45.0).to_radians();
    let aspect = number("width", 16.0) / number("height", 9.0).max(1.0);
    let half = (0.5 * angle).tan();
    let near = call.number("near");
    let far = call.number("far").max(near * 1.001);
    let deep = far - near;
    let view = [
        [1.0 / (half * aspect), 0.0, 0.0, 0.0],
        [0.0, 1.0 / half, 0.0, 0.0],
        [0.0, 0.0, -(far + near) / deep, -2.0 * far * near / deep],
        [0.0, 0.0, -1.0, 0.0],
    ];
    let mut all = vec![fixed(place)];
    let rest = [
        Formula::vector(eye),
        Formula::vector(ahead),
        (0.5 * SENSOR / half).into(),
        angle.into(),
        Formula::fixed(&[SENSOR * aspect, SENSOR, 0.0], ValueKind::Vector),
        aspect.into(),
        away.into(),
    ];
    all.extend(rest.map(Data::Value));
    all.push(fixed(view));
    Ok(all)
}
