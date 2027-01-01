// SPDX-License-Identifier: GPL-3.0-or-later
//! A camera of the scene, as the picture engine takes it.

use anyhow::Result;
use orrastra_geometry::vector::{cross, less, long};
use orrastra_nodes::camera::{Shot, fisheye_polynomial};
use orrastra_render::{Bend, Iris, Projection, View};

/// The measured fisheye of a camera that names none of its own, which is Cycles'.
const MEASURED: [f64; 5] = [
    -1.1735143712967577e-05,
    -0.019988736953434998,
    -3.3525322965709175e-06,
    3.099275275886036e-06,
    -2.6064646454854524e-08,
];

/// Through this camera, a picture of this size. `pixel` is the width of its pixels over their height.
pub fn through(shot: &Shot, size: [u32; 2], pixel: f64) -> Result<View> {
    let unit = |v: [f64; 3]| v.map(|x| x / long(v));
    let back = unit(less(shot.eye, shot.target));
    let right = unit(cross(shot.up, back));
    let lens = &shot.lens;
    let of = |id: &str| lens.number(id);
    let angles = |ids: [&str; 2]| ids.map(|id| of(id).to_radians());
    let sees = of("fisheye_fov").to_radians();
    let sensor = lens.sensor()[0] / 2.0; // half its width in mm
    let half = (0.5 * shot.angle).to_radians().tan();
    let kind = match lens.word("kind") {
        "orthographic" => Projection::Flat {
            half: 0.5 * of("ortho_scale") * f64::from(size[1]) / (f64::from(size[0]) * pixel),
            before: 0.0,
        },
        "equirectangular" => Projection::Globe {
            up: angles(["latitude_min", "latitude_max"]),
            round: angles(["longitude_min", "longitude_max"]),
        },
        "cube_face" => Projection::CubeFace,
        "mirror_ball" => Projection::MirrorBall,
        "fisheye" => Projection::Fisheye { sees },
        "fisheye_equisolid" => Projection::FisheyeLens {
            sees,
            long: of("fisheye_mm") / sensor,
        },
        "fisheye_polynomial" => {
            let numbers = fisheye_polynomial(lens.word("fisheye_poly"))?.unwrap_or(MEASURED);
            Projection::FisheyeMeasured {
                sees,
                numbers: std::array::from_fn(|i| -numbers[i] * sensor.powi(i as i32)),
            }
        }
        "cylindrical" => Projection::Cylinder {
            round: angles(["longitude_min", "longitude_max"]),
            heights: ["cylinder_min", "cylinder_max"].map(of),
        },
        _ => Projection::Eye { half },
    };
    let far = Some(of("far")).filter(|far| *far > 0.0);
    Ok(View {
        kind,
        pixel,
        shift: ["shift_x", "shift_y"].map(of),
        clip: [of("near"), far.unwrap_or(f64::INFINITY)],
        bend: Bend {
            round: ["k1", "k2", "k3"].map(of),
            decentre: ["decentre_x", "decentre_y"].map(of),
            uneven: ["uneven_x", "uneven_y"].map(of),
        },
        falloff: of("natural_dark"),
        iris: (of("fstop") > 0.0).then(|| {
            let long = match lens.word("kind") {
                "orthographic" => 1000.0, // it has no length: as Blender
                "fisheye_equisolid" => of("fisheye_mm"),
                _ => lens.focal(f64::from(size[0]) * pixel / f64::from(size[1])),
            };
            let (tilt, roll) = (
                of("tilt").clamp(-89.0, 89.0).to_radians().tan(),
                of("tilt_roll").to_radians(),
            );
            Iris {
                radius: long / 2000.0 / of("fstop"),
                tall: of("blur_ratio") * of("squeeze"),
                focus: of("focus").max(1e-3),
                lean: [roll.sin() * tilt, roll.cos() * tilt],
                blades: of("blades") as u32,
                turn: of("blade_rotation").to_radians(),
                curved: of("blade_curvature"),
            }
        }),
        ..View::plain(shot.eye, [right, cross(back, right), back], half)
    })
}
