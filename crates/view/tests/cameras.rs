// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether points in space land on the pixels where the old app's cameras put them (`tests/old-app/cameras.py`).

use orrastra_geometry::vector::{dot, long};
use orrastra_nodes::camera::{Lens, Shot};
use orrastra_scene::{Map, Value};
use orrastra_view::through;

fn numbers<const N: usize>(all: &Map, name: &str) -> [f64; N] {
    all.get(name).unwrap().numbers().unwrap()
}

#[test]
fn points_land_on_the_pixels_of_the_old_app() {
    let text = std::fs::read_to_string("../../tests/old-app/answers/cameras.jsonl").unwrap();
    let (mut many, mut wrong) = (0, vec![]);
    for line in text.lines() {
        let line = Value::read(line).unwrap().map().unwrap().clone();
        let Some(name) = line.text("case") else { continue };
        // the camera of the last frame, which crates/nodes/tests/cameras.rs holds against ours
        let last = line.map("at").unwrap().map("130").unwrap();
        let shot = Shot {
            eye: numbers(last, "eye"),
            target: numbers(last, "target"),
            up: numbers(last, "up"),
            angle: last.get("fov").unwrap().number().unwrap(),
            lens: Lens::of(last.map("lens").cloned().unwrap_or_default().iter()),
            size: None,
        };
        let [wide, high, pixel] = numbers(&line, "picture");
        let size = last.get("size").map_or([wide, high], |s| s.numbers().unwrap());
        let view = through(&shot, size.map(|x| x as u32), pixel).unwrap();
        let list = |name| line.get(name).and_then(Value::list).unwrap();
        for (point, place) in list("points").iter().zip(list("pixels")) {
            let Some([x, y]) = place.numbers() else { continue };
            let point: [f64; 3] = point.numbers().unwrap();
            let on = |k: usize| (-1.0..=[size[0], size[1]][k] + 1.0).contains(&[x, y][k]);
            if !on(0) || !on(1) {
                continue;
            }
            let to = [0, 1, 2].map(|k| point[k] - shot.eye[k]);
            let ahead = [0, 1, 2].map(|k| shot.target[k] - shot.eye[k]);
            if &**name == "a fisheye by numbers" && dot(to, ahead) < 0.43f64.cos() * long(to) * long(ahead) {
                continue; // this lens sees no wider, and the old app puts what is beyond on its rim
            }
            many += 1;
            // the old app counts rows from the bottom
            let Some(ray) = view.ray(size.map(|x| x as u32), [x, size[1] - y]) else {
                wrong.push(format!("{name}: nothing is shown at {x}, {y}"));
                continue;
            };
            let to: [f64; 3] = std::array::from_fn(|k| point[k] - ray.from[k]);
            let far: f64 = (0..3).map(|k| to[k] * ray.way[k]).sum();
            let off = (0..3).map(|k| (to[k] - far * ray.way[k]).powi(2)).sum::<f64>().sqrt();
            if off > 1e-6 * far {
                wrong.push(format!("{name}: {point:?} is {off} m beside {x}, {y}"));
            }
        }
    }
    assert!(many > 500, "{many}");
    assert!(wrong.is_empty(), "{} of {many}:\n{}", wrong.len(), wrong.join("\n"));
}

/// Half of 50 mm by 2 is 12.5 mm, and a lens that squeezes makes an opening as much slimmer. Without an F-Stop all is sharp.
#[test]
fn a_lens_opens_as_its_f_stop_says() {
    let shot = |lens: &str| Shot {
        eye: [0.0; 3],
        target: [0.0, 1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        angle: 30.0,
        lens: Lens::of(Value::read(lens).unwrap().map().unwrap().iter()),
        size: None,
    };
    let iris = |lens: &str| through(&shot(lens), [1920, 1080], 1.0).unwrap().iris;
    let open = iris(r#"{"focal": 50, "fstop": 2, "focus": 4, "squeeze": 2, "tilt": 45, "blades": 7}"#).unwrap();
    assert!((open.radius - 0.0125).abs() < 1e-12 && open.tall == 2.0, "{open:?}");
    assert!(
        (open.lean[1] - 1.0).abs() < 1e-12 && open.lean[0].abs() < 1e-12,
        "{open:?}"
    );
    assert_eq!((open.focus, open.blades), (4.0, 7));
    assert_eq!(iris(r#"{"focal": 50, "focus": 4}"#), None);
}
