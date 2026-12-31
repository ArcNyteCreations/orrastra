// SPDX-License-Identifier: GPL-3.0-or-later
//! A view that the picture engine draws. In a file of its own: a software driver takes long to make the engine's programs.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_render::{Limits, Quality, Tracer};
use orrastra_ui::{Button, Event, Rect};
use orrastra_view::Shown;
use stage::{Camera, PATIENCE, Stage};

fn view(s: &Stage) -> Rect {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    orrastra_ui::rect(r.x0 as f32, r.y0 as f32, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32)
}

/// The mean colors of blocks of 8 pixels in the middle of the view, where nothing lies over it.
fn blocks(pixels: &[u8], wide: usize, [x, y]: [usize; 2]) -> Vec<[f64; 3]> {
    const BLOCK: usize = 8;
    const MANY: usize = 20;
    let from = [x - MANY * BLOCK / 2, y - MANY * BLOCK / 2];
    let mean = |i: usize| {
        let at = [from[0] + i % MANY * BLOCK, from[1] + i / MANY * BLOCK];
        std::array::from_fn(|c| {
            let all = (0..BLOCK * BLOCK).map(|k| ((at[1] + k / BLOCK) * wide + at[0] + k % BLOCK) * 4 + c);
            all.map(|i| f64::from(pixels[i])).sum::<f64>() / (BLOCK * BLOCK) as f64
        })
    };
    (0..MANY * MANY).map(mean).collect()
}

/// How far two pictures are apart: on average, and where it is the most.
fn apart(a: &[[f64; 3]], b: &[[f64; 3]]) -> [f64; 2] {
    let far = |(a, b): (&[f64; 3], &[f64; 3])| (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max);
    let all: Vec<f64> = a.iter().zip(b).map(far).collect();
    [
        all.iter().sum::<f64>() / all.len() as f64,
        all.iter().copied().fold(0.0, f64::max),
    ]
}

/// What a render of the same is.
fn render(shown: &Shown, size: [u32; 2]) -> Vec<u8> {
    let rendering = shown.rendering.as_ref().unwrap();
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.ready().unwrap();
    let quality = Quality {
        samples: 48,
        seed: 7,
        ..Default::default()
    };
    tracer
        .begin(&rendering.subject, false, &shown.eye.view(), size, quality, None)
        .unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    tracer.show().unwrap();
    let image = Image::new(&card, size, Format::Color).unwrap();
    tracer.to_screen(&image, &rendering.colors).unwrap();
    image.read(&mut Turns::new(&card).unwrap()).unwrap()
}

/// It follows the eye with fewer pixels and never falls back to the plain drawing, comes to what a render of the same is, and a line around
/// something changes no light. A lost card costs nothing but the time to begin anew.
#[test]
fn a_rendered_view_is_what_a_render_is() {
    let mut s = Stage::new();
    s.size = [900.0, 560.0];
    s.window.desk().run("add_cube", []);
    s.window.desk().run("add_torus", []);
    s.window.desk().run("move", [("by", [1.1, 0.0, 0.0].into())]);
    s.until(|n| n.scene.objects().len() == 2);
    // nothing lies over the shapes
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    s.go([300.0, 200.0]);
    s.key("Shift+Alt+Z");
    let mut camera = Camera::new(&s);
    let area = view(&s);
    let (wide, middle) = (s.size[0] as usize, area.middle().map(|x| x as usize));
    camera.save(&mut s, "solid");
    let plain = blocks(&camera.take(&mut s), wide, middle);
    s.click_on("Rendered");
    s.go([5.0, 5.0]);

    // the sky of a render is brighter than the gray behind the plain drawing
    let sky = plain[0][1] + 20.0;
    let came = |camera: &mut Camera, s: &mut Stage| {
        let began = Instant::now();
        while blocks(&camera.take(s), wide, middle)[0][1] < sky {
            assert!(began.elapsed() < PATIENCE, "no rendered picture comes");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    came(&mut camera, &mut s);
    s.go(area.middle());
    s.step(vec![Event::Press(Button::Middle, 1)]);
    for i in 1..=12 {
        s.go([area.middle()[0] + i as f32 * 12.0, area.middle()[1]]);
        assert!(
            blocks(&camera.take(&mut s), wide, middle)[0][1] > sky,
            "step {i} is not rendered"
        );
    }
    camera.save(&mut s, "moving");
    s.step(vec![Event::Release(Button::Middle)]);
    s.go([5.0, 5.0]);

    let picture = s.step(vec![]);
    let shown = picture.shown().unwrap();
    let size = [area.w as u32, area.h as u32];
    let wants = render(shown, size);
    let inside = [middle[0] - area.x as usize, middle[1] - area.y as usize];
    let wants = blocks(&wants, size[0] as usize, inside);
    let gets = |camera: &mut Camera, s: &mut Stage| {
        let began = Instant::now();
        loop {
            let now = apart(&blocks(&camera.take(s), wide, middle), &wants);
            if now[0] < 0.8 && now[1] < 6.0 {
                return now;
            }
            assert!(began.elapsed() < PATIENCE, "it stays {now:?} away from a render");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    println!("at rest {:?}", gets(&mut camera, &mut s));
    camera.save(&mut s, "rendered");
    // what the mouse is on gets its line at once, over the same light
    s.go(area.middle());
    s.until(|_| true);
    camera.save(&mut s, "pointed");
    s.go([5.0, 5.0]);
    let after = apart(&blocks(&camera.take(&mut s), wide, middle), &wants);
    assert!(after[0] < 1.0, "{after:?}: it began anew");

    camera.lose(&s, &picture, s.size);
    came(&mut camera, &mut s);
}
