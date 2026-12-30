// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view shows, and what a click picks, are the same thing at the same place.

use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Camera, hall};
use orrastra_gpu::{Card, Turns};
use orrastra_view::{Eye, Parts, Shown, Viewer};

#[test]
fn a_click_picks_what_is_seen() {
    let parts = Parts::of(&hall(), &Parts::default(), || Ok(())).unwrap();
    assert_eq!(parts.all.len(), 2406);
    assert!(parts.all.iter().all(|p| !p.partly));
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (Turns::new(&card).unwrap(), Viewer::new(&card).unwrap());
    let size = [480, 270];
    for (distance, flat) in [(26.0, false), (3.0, false), (26.0, true)] {
        let target = [-10.0, 0.0, 1.5];
        let camera = Camera {
            target,
            distance,
            flat,
            ..Camera::FIRST
        };
        let shown = Shown {
            parts: parts.clone(),
            picked: [].into(),
            eye: Eye {
                at: camera.eye(),
                axes: camera.axes(),
                half: if flat { camera.half() } else { Camera::spread() },
                flat,
            },
            colors: true,
            grid: false,
        };
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        let image = viewer.draw(&mut work, &shown, size).unwrap();
        work.send().unwrap();
        let pixels = image.read(&mut turns).unwrap();
        let (mut all, mut same) = (0, 0);
        for y in (3..size[1]).step_by(13) {
            for x in (3..size[0]).step_by(13) {
                let [w, h] = size.map(f64::from);
                let hit = |dx: f64, dy: f64| {
                    let [x, y] = [f64::from(x) + 0.5 + dx, f64::from(y) + 0.5 + dy];
                    let [from, way] = camera.ray([x / h * 2.0 - w / h, 1.0 - y / h * 2.0]);
                    parts.hit(from, way).map(|p| p.color)
                };
                let here = hit(0.0, 0.0);
                // edges are softened, so only places inside something count
                let around = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
                if around.iter().any(|(dx, dy)| hit(*dx, *dy) != here) {
                    continue;
                }
                let i = (y * size[0] + x) as usize * 4;
                let light = [0, 1, 2].map(|c| (f32::from(pixels[i + c]) / 255.0).powi(2));
                // light only makes an object's color brighter or darker; what is behind everything is gray
                let color = here.unwrap_or([1.0; 3]);
                let long = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
                let off = [0, 1, 2].map(|c| light[c] / long(light) - color[c] / long(color));
                all += 1;
                same += usize::from(long(off) < 0.03);
            }
        }
        println!("{same} of {all} places at {distance} m");
        assert!(all > 300 && same * 100 >= all * 99, "{same} of {all} places");
    }
    assert_eq!(card.mistakes(), 0);
}
