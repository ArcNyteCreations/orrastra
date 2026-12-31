// SPDX-License-Identifier: GPL-3.0-or-later
//! A dragged number: the view shows the new shape before the scene has it, and it is the same shape.

mod stage;

use std::time::{Duration, Instant};

use orrastra_scene::Value;
use orrastra_window::Picture;
use stage::{Camera, Stage};

/// A cube with a hole through it, and the settings of the cylinder that made the hole.
fn plate() -> Stage {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cylinder", []);
    desk.run("scale", [("by", [0.5, 0.5, 3.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    s.until(|n| n.scene.objects().len() == 1);
    let node = cylinder(&s);
    desk.run("select_none", []);
    desk.run("select_nodes", [("nodes", node.as_str().into())]);
    s.until(|n| n.nodes.len() == 1);
    s
}

fn cylinder(s: &Stage) -> String {
    let now = s.now();
    let mut all = now.scene.nodes().iter();
    all.find(|(_, n)| &*n.kind == "field_cylinder").unwrap().0.to_string()
}

/// None as long as nobody changed it.
fn radius(s: &Stage) -> Option<Value> {
    let now = s.now();
    let node = now.scene.nodes().get(cylinder(s).as_str()).unwrap().clone();
    node.all().map("params")?.get("radius").cloned()
}

/// The hole and what is around it.
fn hole(camera: &mut Camera, picture: &Picture, s: &Stage) -> Vec<u8> {
    let all = camera.whole(picture, s.size);
    let wide = s.size[0] as usize;
    let rows = (200..420).map(|y| (y * wide + 380) * 4..(y * wide + 800) * 4);
    rows.flat_map(|row| all[row].to_vec()).collect()
}

/// Moves the hand until the view is ahead of the scene and has the newest move in it.
fn ahead(s: &mut Stage, from: [f32; 2], to: f32) -> Picture {
    let began = Instant::now();
    let mut by = to;
    loop {
        // back and forth, as the first moves go the long way
        by = if by == to { to - 1.0 } else { to };
        s.go([from[0] + by, from[1]]);
        for _ in 0..8 {
            let picture = s.step(vec![]);
            let newest = Some(s.window.desk().asked());
            let has = Some(s.window.answers().has);
            let parts = &picture.shown().unwrap().parts;
            if parts.ahead == newest {
                assert!(has >= newest, "the clock ends here");
            } else if !parts.is_settled() {
                assert!(has < newest, "the clock goes on");
            }
            if by == to && parts.ahead == newest {
                return picture;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(began.elapsed().as_secs() < 10, "the view never was ahead");
    }
}

#[test]
fn a_dragged_number_is_seen_sooner_and_as_it_will_be() {
    let mut s = plate();
    let mut camera = Camera::new(&s);
    let first = s.step(vec![]);
    let before = hole(&mut camera, &first, &s);
    let was = radius(&s);
    let from = s.find("Radius").unwrap().1.middle();
    s.go(from);
    s.press();
    let sooner = ahead(&mut s, from, 30.0);
    let sooner = hole(&mut camera, &sooner, &s);
    assert!(sooner != before, "the hole did not change");
    s.release();
    s.until(|_| true);
    let after = s.step(vec![]);
    assert!(after.shown().unwrap().parts.is_settled() && after.shown().unwrap().parts.ahead.is_none());
    assert!(radius(&s) != was);
    let after = hole(&mut camera, &after, &s);
    let off = after.iter().zip(&sooner).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    assert!(off == 0, "{off} of {} are not the same", after.len());

    // given up, all is as before the drag
    let is = radius(&s);
    s.press();
    ahead(&mut s, from, -20.0);
    s.key("Escape");
    s.release();
    s.until(|_| true);
    let back = s.step(vec![]);
    assert_eq!(radius(&s), is);
    assert!(hole(&mut camera, &back, &s) == after);

    // something else changes the scene under the hand: the drag is over, and nothing is shown that is not there
    s.go(from);
    s.press();
    ahead(&mut s, from, 40.0);
    s.window.desk().run("add_sphere", []);
    s.until(|n| n.scene.objects().len() == 2);
    let is = radius(&s);
    for by in 41..50 {
        s.go([from[0] + by as f32, from[1]]);
    }
    s.until(|_| true);
    let parts = s.step(vec![]).shown().unwrap().parts.clone();
    assert!(parts.ahead.is_none() && parts.is_settled() && parts.all.len() == 2);
    assert_eq!(radius(&s), is);
}
