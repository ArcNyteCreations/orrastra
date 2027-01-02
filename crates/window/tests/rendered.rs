// SPDX-License-Identifier: GPL-3.0-or-later
//! A view that the picture engine draws. In a file of its own: a software driver takes long to make the engine's programs.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_render::{Limits, Look, Quality, Subject, Tracer};
use orrastra_scene::Value;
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
fn render(card: &Arc<Card>, tracer: &mut Tracer, shown: &Shown, size: [u32; 2], samples: u32) -> Vec<u8> {
    let rendering = shown.rendering.as_ref().unwrap();
    assert_eq!(
        (rendering.quality.clamp_indirect, rendering.quality.filter_glossy),
        (0.05, 0.5),
        "what the scene says"
    );
    let quality = Quality {
        samples,
        seed: 7,
        ..rendering.quality
    };
    tracer
        .begin(&rendering.subject, false, &shown.view(), size, quality, None)
        .unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    tracer.show().unwrap();
    let image = Image::new(card, size, Format::Color).unwrap();
    tracer.to_screen(&image, rendering.colors.as_ref().unwrap()).unwrap();
    image.read(&mut Turns::new(card).unwrap()).unwrap()
}

/// It follows the eye with fewer pixels and never falls back to the plain drawing, comes to what a render of the same is, and a line around
/// something changes no light. A lost card costs nothing but the time to begin anew.
#[test]
fn a_rendered_view_is_what_a_render_is() {
    let mut s = Stage::new();
    s.size = [900.0, 560.0];
    // so low that light is missed where it isn't kept to
    let soft = [("clamp_indirect", 0.05.into()), ("filter_glossy", 0.5.into())];
    s.window.desk().run("set_render_settings", soft);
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
    // until then it says that one has to wait, and for what
    let says = |s: &mut Stage| {
        s.step(vec![]);
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let mut said = nodes.iter().filter_map(|n| n.1.value());
        said.any(|v| v.starts_with("Rendered gets ready") || v.starts_with("The rendered picture is on"))
    };
    std::thread::sleep(Duration::from_millis(600));
    camera.take(&mut s);
    camera.save(&mut s, "waits");
    assert!(says(&mut s), "nothing says that it gets ready");
    came(&mut camera, &mut s);
    assert!(!says(&mut s), "it still says so with the picture there");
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
    // one for all renders, as making its programs is most of the work
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.ready().unwrap();
    let wants = render(&card, &mut tracer, shown, size, 48);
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

    // through a camera it has the blur of the camera's lens, or none while that is switched off
    s.window.desk().run("create_camera", []);
    s.until(|n| n.scene.objects().len() == 3);
    let focus = [("on", 1.0.into()), ("fstop", 0.1.into())];
    s.window.desk().run("focus_camera", focus);
    s.until(|_| true);
    does(&mut s, area.middle(), "look through object");
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    let mut lens = |s: &mut Stage, name: &str| {
        s.go([5.0, 5.0]);
        let began = Instant::now();
        let picture = loop {
            let picture = s.step(vec![]);
            if picture.shown().unwrap().lens.is_some() == (name == "blurred") {
                break picture;
            }
            assert!(began.elapsed() < PATIENCE, "the view has another lens than {name}");
        };
        // without its grain the blur would have the sharp patterns in it
        let clean = picture.shown().unwrap().rendering.as_ref().unwrap().denoise;
        assert_eq!(clean, name == "sharp");
        let wants = render(&card, &mut tracer, picture.shown().unwrap(), size, 16);
        let wants = blocks(&wants, size[0] as usize, inside);
        // the render took its time from the view
        let began = Instant::now();
        loop {
            let now = apart(&blocks(&camera.take(s), wide, middle), &wants);
            if now[0] <= 1.2 {
                break;
            }
            assert!(
                began.elapsed() < PATIENCE,
                "{name}: it stays {now:?} away from a render"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        camera.save(s, name);
        wants
    };
    let blurred = lens(&mut s, "blurred");
    does(&mut s, area.middle(), "depth of field in view");
    let sharp = lens(&mut s, "sharp");
    let far = apart(&blurred, &sharp);
    assert!(far[1] > 15.0, "{far:?}: the lens blurs nothing");
}

/// Runs something in the view whose middle this is.
fn does(s: &mut Stage, middle: [f32; 2], command: &str) {
    s.go([middle[0], middle[1] + 100.0]);
    s.key("F3");
    s.write(command);
    s.key("Return");
    s.go([5.0, 5.0]);
    s.until(|_| true);
}

/// Several views share one engine: each follows what changes before any of them gets cleaner. A view that is rendered once more never shows
/// what it had before, and an engine that nobody needs keeps nobody awake.
#[test]
fn rendered_views_share_the_engine() {
    let mut s = Stage::new();
    s.size = [1100.0, 560.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go([5.0, 5.0]);
    let mut camera = Camera::new(&s);
    let wide = s.size[0] as usize;
    let middle = view(&s).middle();
    // how far the middle of a view is from the sky beside it
    let there = |pixels: &[u8], [x, y]: [f32; 2]| {
        let all = blocks(pixels, wide, [x as usize, y as usize]);
        (all[0][1] - all[210][1]).abs()
    };
    let sky = blocks(&camera.take(&mut s), wide, middle.map(|x| x as usize))[0][1] + 20.0;
    let rendered = |pixels: &[u8]| blocks(pixels, wide, middle.map(|x| x as usize))[0][1] > sky;

    // needed and at once not any more, while its programs are made: that is waited for without drawing all the time
    does(&mut s, middle, "shade rendered");
    s.until(|_| true);
    camera.take(&mut s);
    does(&mut s, middle, "shade solid");
    let picture = s.step(vec![]);
    let (began, mut at_once, mut drawn) = (Instant::now(), 0, false);
    while let Some(wait) = camera.once(&picture, s.size) {
        assert!(began.elapsed() < PATIENCE, "it never lets go");
        drawn |= wait >= Duration::from_secs(1); // the plain drawing is whole and smooth
        at_once += usize::from(drawn && wait.is_zero());
        assert!(at_once < 5, "it is drawn again and again");
        std::thread::sleep(wait);
    }

    does(&mut s, middle, "shade rendered");
    let began = Instant::now();
    loop {
        let now = camera.take(&mut s);
        if rendered(&now) && there(&now, middle) > 25.0 {
            break;
        }
        assert!(began.elapsed() < PATIENCE, "no rendered picture comes");
        std::thread::sleep(Duration::from_millis(20));
    }
    does(&mut s, middle, "shade solid");
    s.window.desk().run("move", [("by", [900.0, 0.0, 0.0].into())]);
    s.until(|_| true);
    let picture = s.step(vec![]);
    camera.whole(&picture, s.size);
    does(&mut s, middle, "shade rendered");
    let began = Instant::now();
    loop {
        let now = camera.take(&mut s);
        let far = there(&now, middle);
        // the plain drawing before it may be coarse when the machine is busy: its axes are thick then, but a thing is far brighter
        let most = if rendered(&now) { 15.0 } else { 50.0 };
        assert!(far < most, "{far}: it shows what was there before");
        if rendered(&now) {
            break;
        }
        assert!(began.elapsed() < PATIENCE, "no rendered picture comes");
    }

    does(&mut s, middle, "split side by side");
    let area = view(&s);
    let both = [area.middle(), [2.0 * middle[0] - area.middle()[0], middle[1]]];
    camera.save(&mut s, "two-before");
    for i in 0..12 {
        let by = if i < 11 { 0.01 } else { -900.11 };
        s.window.desk().run("move", [("by", [by, 0.0, 0.0].into())]);
        s.until(|_| true);
        camera.take(&mut s);
    }
    let began = Instant::now();
    loop {
        let far = both.map(|m| there(&camera.take(&mut s), m));
        if far.iter().all(|f| *f > 20.0) {
            break;
        }
        // all samples of one view take minutes
        assert!(began.elapsed() < Duration::from_secs(20), "{far:?}: one stays behind");
        std::thread::sleep(Duration::from_millis(10));
    }
    camera.save(&mut s, "two-after");
}

/// What nodes say of a material, and the paint on it, is worked out for a rendered view and follows them. Nothing asks for it in Solid.
#[test]
fn a_rendered_view_has_what_nodes_say_of_a_material() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.window.desk().run("new_material", [("stuff", "gold".into())]);
    s.until(|n| n.scene.materials().len() == 1);
    let gold = s.now().scene.materials().iter().next().unwrap().0.clone();
    let nodes = s.now().scene.nodes().len();
    s.window
        .desk()
        .run("use_material_nodes", [("material", Value::Text(gold))]);
    s.until(|n| n.scene.nodes().len() == nodes + 1);
    let shows = |s: &mut Stage, metallic: f32| {
        let began = Instant::now();
        loop {
            let picture = s.step(vec![]);
            let looks = picture
                .shown()
                .unwrap()
                .rendering
                .as_ref()
                .map(|r| r.subject.materials[0].look);
            if let Some(Look::Principled(look)) = looks
                && look.metallic == metallic
            {
                return;
            }
            assert!(began.elapsed() < PATIENCE, "it shows {looks:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    s.click_on("Rendered");
    shows(&mut s, 1.0);
    let now = s.now();
    let mut nodes = now.scene.nodes().iter();
    let node = nodes.find(|(_, n)| *n.kind == *"look_surface").unwrap().0.clone();
    let args = [
        ("node", Value::Text(node)),
        ("param", "metallic".into()),
        ("value", 0.25.into()),
    ];
    s.window.desk().run("set_node_param", args);
    shows(&mut s, 0.25);

    // and so is a layer of paint, over that
    s.window.desk().run("select_all", []);
    s.window.desk().run("add_paint_layer", []);
    s.until(|n| n.scene.has_paint());
    let layer = s.now().nodes.last().unwrap().clone();
    for (param, value) in [("set_metal", true.into()), ("metal", 0.5.into())] {
        let args = [
            ("node", Value::Text(layer.clone())),
            ("param", param.into()),
            ("value", value),
        ];
        s.window.desk().run("set_node_param", args);
    }
    shows(&mut s, 0.5);
    s.window.desk().run("remove_paint", []);
    shows(&mut s, 0.25);
}

/// What nodes say of a sky is worked out for it, though no material asks a node.
#[test]
fn a_rendered_view_has_its_sky() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.window.desk().run("add_sky", [("kind", "color".into())]);
    s.until(|n| n.scene.objects().len() == 2);
    let node = Value::Text(s.now().scene.nodes_typed("sky").next().unwrap().clone());
    let red = [
        ("node", node),
        ("param", "color".into()),
        ("value", [1.0, 0.0, 0.0].into()),
    ];
    s.window.desk().run("set_node_param", red);
    s.click_on("Rendered");
    let began = Instant::now();
    loop {
        let picture = s.step(vec![]);
        let sky = picture.shown().unwrap().rendering.as_ref().map(|r| r.subject.sky);
        if sky.is_some_and(|[red, green, blue]| red > 0.1 && green == 0.0 && blue == 0.0) {
            return;
        }
        assert!(began.elapsed() < PATIENCE, "the sky is {sky:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Smoke from the menu stands on the ground, and is worked out for a rendered view though no material asks a node.
#[test]
fn a_rendered_view_has_its_smoke() {
    let mut s = Stage::new();
    drop(s.step(vec![]));
    s.click_on("Add");
    s.click_on("Smoke");
    s.until(|n| n.scene.objects().len() == 1);
    let place = s.now().scene.objects().iter().next().unwrap().1.transform().location;
    assert_eq!(place, [0.0, 0.0, 1.0]);
    s.click_on("Rendered");
    let began = Instant::now();
    loop {
        let picture = s.step(vec![]);
        let smokes = picture
            .shown()
            .unwrap()
            .rendering
            .as_ref()
            .map(|r| r.subject.smokes.len());
        if smokes == Some(1) {
            return;
        }
        assert!(began.elapsed() < PATIENCE, "{smokes:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A smooth surface gets its tiles beside the window, and then the engine draws it in Solid too. Whoever changes it waits for nothing.
#[test]
fn a_smooth_surface_comes_to_the_engine() {
    let mut s = Stage::new();
    s.window
        .desk()
        .run("add_object", [("type", "field_nurbs_surface".into())]);
    s.until(|n| n.scene.objects().len() == 1);
    let node = s.now().scene.nodes().iter().next().unwrap().0.clone();
    let args = [
        ("node", Value::Text(node.clone())),
        ("param", "shape".into()),
        ("value", "torus".into()),
    ];
    s.window.desk().run("set_node_param", args);
    let mut last: Option<Arc<Subject>> = None;
    for minor in [0.02, 0.04] {
        let args = [
            ("node", Value::Text(node.clone())),
            ("param", "minor".into()),
            ("value", minor.into()),
        ];
        s.window.desk().run("set_node_param", args);
        let began = Instant::now();
        last = loop {
            let picture = s.step(vec![]);
            let subject = picture.shown().unwrap().rendering.as_ref().map(|r| r.subject.clone());
            let is_new = |a: &Arc<Subject>| last.as_ref().is_none_or(|b| !Arc::ptr_eq(a, b));
            if subject.as_ref().is_some_and(|a| a.things.len() == 1 && is_new(a)) {
                break subject;
            }
            assert!(began.elapsed() < PATIENCE, "it stays with its mesh");
            std::thread::sleep(Duration::from_millis(5));
        };
    }
}

/// Two views that leave out as much, each by itself: the second one once stayed without a picture.
#[test]
fn each_of_two_views_is_rendered() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    for command in ["shade rendered", "split side by side", "only selected"] {
        let middle = view(&s).middle();
        does(&mut s, middle, command);
    }
    let began = Instant::now();
    loop {
        let picture = s.step(vec![]);
        let is_lit = |shown: &Shown| shown.rendering.as_ref().is_some_and(|r| r.colors.is_some());
        let all: Vec<bool> = picture.all_shown().map(is_lit).collect();
        if all == [true, true] {
            break;
        }
        assert!(began.elapsed() < PATIENCE, "rendered: {all:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
