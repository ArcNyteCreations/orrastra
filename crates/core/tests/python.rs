// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts, in the real Python. Set `ORRASTRA_PYTHON` where `python3` (Windows: `python`) is not in the path.

use std::time::{Duration, Instant};

use orrastra_core::Desk;

/// Runs a script to its end, and gives what it printed.
fn run(desk: &Desk, code: &str) -> String {
    let before = desk.python().lines() as usize;
    desk.run("run_script", [("code", code.into())]);
    let began = Instant::now();
    while !desk.python().running() && desk.python().lines() as usize == before && began.elapsed().as_millis() < 500 {}
    while desk.python().running() {
        assert!(began.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
    }
    let (log, lines) = desk.python().log();
    log[(log.len() + before).saturating_sub(lines as usize)..].join("\n")
}

#[test]
fn a_script_is_one_step_and_a_broken_one_none() {
    let desk = Desk::open(|| {});
    let said = run(
        &desk,
        "names = [app.add_cube() for i in range(3)]\n\
         app.move(nodes=names, by=[0, 0, 1])\n\
         print(names, app.get_nodes(names=names)[names[0]]['params']['center'])",
    );
    assert_eq!(said, "['field_box1', 'field_box2', 'field_box3'] [0.0, 0.0, 1.5]");
    assert_eq!(desk.now().scene.nodes().len(), 3);
    let said = run(&desk, "app.add_sphere()\napp.move(by='far')");
    assert!(said.contains("line 2") && said.contains("By takes 3 numbers"), "{said}");
    assert_eq!(
        desk.now().scene.nodes().len(),
        3,
        "a script that broke leaves nothing behind"
    );
    desk.run("undo", []);
    let began = Instant::now();
    while !desk.now().scene.nodes().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(5), "the whole script is one step");
    }
    desk.close();
}

#[test]
fn any_script_can_be_stopped_and_work_goes_on() {
    let desk = Desk::open(|| {});
    let endless = [
        "while True: pass",
        "while True:\n  try:\n    while True: pass\n  except BaseException: pass", // won't be told
        "while True: print('more')",
        "while True: app.add_cube()",
    ];
    for code in endless {
        desk.run("run_script", [("code", code.into())]);
        std::thread::sleep(Duration::from_millis(400));
        let log = desk.python().log().0;
        assert!(desk.python().running(), "{code} ended: {:?}", log.last());
        // The scene goes on meanwhile.
        let (nodes, began) = (desk.now().scene.nodes().len(), Instant::now());
        desk.run("add_torus", []);
        while desk.now().scene.nodes().len() == nodes {
            assert!(
                began.elapsed() < Duration::from_millis(500),
                "{code}: the scene waits for the script"
            );
        }
        let began = Instant::now();
        desk.run("stop_script", []);
        while desk.python().running() {
            assert!(began.elapsed() < Duration::from_secs(4), "{code} runs on");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            desk.now().scene.nodes().len(),
            nodes + 1,
            "{code}: nothing of it is left"
        );
    }
    assert_eq!(run(&desk, "print('still here')"), "still here");
    let began = Instant::now();
    run(&desk, "for i in range(10000): app.get_picked()");
    println!("one call of a script takes {:?}", began.elapsed() / 10_000);
    desk.close();
}
