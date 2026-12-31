// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{Folders, Script, Start};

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
        worked: Worked {
            kinds: vec![("Boolean", Duration::from_secs_f32(workers))],
            waiting: 0,
            no_room,
        },
        threads: 31,
        ran: BTreeMap::new(),
        script: false,
        cost: Duration::ZERO,
    }
}

/// The old app rendered with a tenth of the processor and nobody could see why.
#[test]
fn an_idle_processor_beside_work_is_explained() {
    assert_eq!(second(31.0, 97.0, 0, 0).why_idle(), "");
    assert_eq!(second(0.0, 1.0, 0, 0).why_idle(), "");
    let why = second(3.0, 10.0, 0, 0).why_idle();
    assert_eq!(why, "only 3.0 of 31 workers have something to do");
    assert!(
        second(30.0, 10.0, 0, 0)
            .why_idle()
            .contains("waits: for the disk or the card")
    );
    assert!(second(30.0, 10.0, 0, 1 << 30).why_idle().contains("waits for the disk"));
    assert!(second(3.0, 10.0, 2, 0).why_idle().contains("waits for memory"));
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
    desk.log_performance(None);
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
        code: "app.add_cube()\napp.rename(label='Secret Two')".into(),
        ..Script::default()
    };
    assert!(desk.python().wait(&desk, script));
    assert_eq!(desk.now().scene.objects().len(), 2);
    desk.run("load_scene", [("path", path.as_str().into())]);
    std::thread::sleep(Duration::from_millis(1200));
    desk.close();
    let folder = folders.local.join("performance");
    let read = || {
        files(&folder)
            .iter()
            .map(|f| fs::read_to_string(f).unwrap())
            .collect::<String>()
    };
    let end = Instant::now() + Duration::from_secs(10);
    while !read().contains("load_scene x1") && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = read() + &desk.performance().text();
    assert!(text.contains("add_cube x1") && text.contains("load_scene x1"), "{text}");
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

#[test]
fn old_files_make_room() {
    let home = tempfile::tempdir().unwrap();
    for day in 1..=9 {
        let file = File::create(home.path().join(format!("2026-12-{day:02} 10-00-00 1.csv"))).unwrap();
        file.set_len(FILE).unwrap();
    }
    forget_old(home.path()).unwrap();
    let left = files(home.path());
    assert_eq!(left.len() as u64, (FILES - FILE) / FILE);
    assert!(left[0].ends_with("2026-12-09 10-00-00 1.csv"));
}
