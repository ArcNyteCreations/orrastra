// SPDX-License-Identifier: GPL-3.0-or-later
use std::fs;

use super::*;
use crate::{Clocks, Folders, Script, Start};

fn second(workers: f32, processor: f32, no_room: usize, disk: u64) -> Second {
    Second {
        at: Instant::now(),
        clock: [2026, 12, 31, 18, 4, 5],
        since: 1.0,
        long: 1.0,
        load: Load {
            processor,
            processor_ours: processor,
            read: disk,
            ..Load::default()
        },
        window: WindowSecond::default(),
        rendered: Rendered::default(),
        worked: Worked {
            kinds: vec![("Boolean", Duration::from_secs_f32(workers))],
            waiting: 0,
            no_room,
        },
        threads: 31,
        ran: BTreeMap::new(),
        script: false,
        simulates: false,
        cost: Duration::ZERO,
    }
}

/// The old app rendered with a tenth of the processor and nobody could see why.
#[test]
fn an_idle_processor_beside_work_is_explained() {
    assert_eq!(second(31.0, 97.0, 0, 0).why_idle(), "");
    assert_eq!(second(0.7, 4.0, 0, 0).why_idle(), "", "a number is dragged");
    let mut drawing = second(3.0, 10.0, 0, 0);
    drawing.load.card = Some(86.0);
    assert_eq!(drawing.why_idle(), "");
    let why = second(3.0, 10.0, 0, 0).why_idle();
    assert_eq!(why, "only 3.0 of 31 workers have something to do");
    assert!(
        second(30.0, 10.0, 0, 0)
            .why_idle()
            .contains("waits: for the disk or the card")
    );
    assert!(second(30.0, 10.0, 0, 1 << 30).why_idle().contains("waits for the disk"));
    assert!(second(3.0, 10.0, 2, 0).why_idle().contains("waits for memory"));
    // a render that has the card for a tenth of a second, and one that has it nearly all the time
    let mut render = second(0.0, 3.0, 0, 0);
    (render.rendered.works, render.rendered.took) = (30, 100.0);
    assert!(
        render
            .why_idle()
            .contains("10 % of the time: it gave the card too little")
    );
    render.rendered.took = 950.0;
    assert_eq!(render.why_idle(), "");
}

/// A simulation is made beside the window, where none of its work is seen.
#[test]
fn a_simulation_is_told_and_written_each_second() {
    let mut rests = second(0.0, 0.0, 0, 0);
    assert!(!rests.busy());
    rests.simulates = true;
    assert!(rests.busy() && rests.line().contains("simulating"));
}

/// Files, objects and scripts carry names of films. The log is something people pass on.
#[test]
fn the_file_tells_what_was_done_and_no_names() {
    let home = tempfile::tempdir().unwrap();
    let folders = Folders {
        person: home.path().join("person"),
        local: home.path().join("local"),
    };
    let desk = Desk::open_in(Some(folders.clone()), Start::default(), || {});
    let clocks = Clocks::start(|| {});
    desk.log_performance(Some(clocks.meter().clone()));
    let ms = Duration::from_millis;
    for took in [ms(3), ms(5)] {
        clocks.meter().window_took(&[("Node Editor", took)]);
    }
    let scene = home.path().join("secret-film.orrastra");
    let path = scene.to_string_lossy().into_owned();
    desk.run("add_cube", []);
    desk.run("rename", [("label", "Secret Hero".into())]);
    desk.run("save_scene", [("path", path.as_str().into())]);
    while !scene.exists() || desk.now().changed() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let script = Script {
        name: "secret script.py".into(),
        code: "app.add_sphere()\napp.rename(label='Secret Two')".into(),
        ..Script::default()
    };
    assert!(desk.python().wait(&desk, script));
    assert_eq!(desk.now().scene.objects().len(), 2);
    desk.run("load_scene", [("path", path.as_str().into())]);
    desk.close();
    let folder = folders.local.join("performance");
    let read = || {
        let files = fs::read_dir(&folder).into_iter().flatten();
        files
            .map(|f| fs::read_to_string(f.unwrap().path()).unwrap())
            .collect::<String>()
    };
    let text = read(); // to its last moment
    for ran in [
        "add_cube x1",
        "add_sphere x1",
        "load_scene x1",
        "window: Node Editor 4.0 ms each (at most 5.0)",
    ] {
        assert!(text.contains(ran), "{ran}: {text}");
    }
    let text = text + &desk.performance().text();
    assert!(!text.to_lowercase().contains("secret"), "{text}");
    let columns = HEAD.split(',').count();
    let mut lines = read()
        .lines()
        .map(String::from)
        .filter(|l| !l.starts_with('#'))
        .collect::<Vec<_>>()
        .into_iter();
    assert!(lines.all(|l| l.split(',').count() == columns), "{text}");
}
