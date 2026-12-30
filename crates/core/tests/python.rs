// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts, in the real Python. Set `ORRASTRA_PYTHON` where `python3` (Windows: `python`) is not in the path.

use std::time::{Duration, Instant};

use orrastra_core::{Desk, Who};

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
        "ids = [app.add_cube() for i in range(3)]\n\
         app.move(objects=ids, by=[0, 0, 1])\n\
         all = app.get_objects(names=ids)\n\
         print([all[i]['label'] for i in ids], all[ids[0]]['location'], all[ids[0]]['world'][11])",
    );
    assert_eq!(said, "['Cube', 'Cube.001', 'Cube.002'] [0.0, 0.0, 1.5] 1.5");
    assert_eq!(*desk.history().done, [("Script".into(), Who::Script)]);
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

/// The person goes on working while a script runs. Nothing of theirs may be taken for something of the script's.
#[test]
fn a_script_never_changes_what_the_person_added_meanwhile() {
    let desk = Desk::open(|| {});
    let meanwhile = |code: &str| {
        let (nodes, lines) = (desk.now().scene.nodes().len(), desk.python().lines());
        desk.run("run_script", [("code", code.into())]);
        while desk.python().lines() == lines {}
        desk.run("add_sphere", []);
        while desk.now().scene.nodes().len() == nodes {}
        while desk.python().running() {}
    };
    let radius = |name: &str| {
        let now = desk.now();
        let object = now.scene.objects().get(now.scene.called(name).next().unwrap()).unwrap();
        let node = now.scene.nodes().get(object.node().unwrap()).cloned().unwrap();
        node.setting("radius").and_then(orrastra_scene::Value::number).unwrap()
    };
    meanwhile(
        "import time\nn = app.add_sphere()\nprint(n)\ntime.sleep(.2)\n\
         app.set_node_param(node=n, param='radius', value=7.0)\napp.move(by=[1, 0, 0])",
    );
    assert_eq!(desk.now().scene.nodes().len(), 2);
    assert_eq!((radius("Sphere"), radius("Sphere.001")), (0.5, 7.0));
    // What it read is no longer true, so it does nothing, and says so.
    meanwhile("import time\nall = list(app.list_objects())\nprint(1)\ntime.sleep(.2)\napp.delete(objects=all)");
    assert_eq!(desk.now().scene.nodes().len(), 3);
    assert!(desk.notice().unwrap().text.contains("Run it again"));
    desk.close();
}

/// Scripts call other programs all the time.
#[test]
fn other_programs_and_odd_values_do_no_harm() {
    let desk = Desk::open(|| {});
    desk.run("stop_script", []); // nothing runs: nothing happens
    assert_eq!(run(&desk, "print('\\ud800', repr(input) != '')"), "? True");
    desk.run("stop_script", []);
    let said = run(
        &desk,
        "import os, sys, subprocess, time\nos.system('echo one')\n\
         subprocess.run([sys.executable, '-c', 'print(\"two\")'])\ntime.sleep(.2)\napp.add_cube()",
    );
    assert_eq!(said, "one\ntwo");
    for bad in ["float('nan')", "10**400"] {
        let said = run(&desk, &format!("app.move(by=[{bad}, 0, 0])"));
        assert!(said.contains("Error") && !said.contains("ended by itself"), "{said}");
    }
    assert_eq!(desk.now().scene.nodes().len(), 1);
    // One that won't be told, with a program of its own that would outlive it.
    let code = "import subprocess, sys\n\
                p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])\nprint(p.pid)\n\
                while True:\n  try:\n    while True: pass\n  except BaseException: pass";
    let lines = desk.python().lines();
    desk.run("run_script", [("code", code.into())]);
    while desk.python().lines() == lines {}
    desk.run("stop_script", []);
    let began = Instant::now();
    while desk.python().running() {
        assert!(began.elapsed() < Duration::from_secs(4), "it runs on");
    }
    assert_eq!(run(&desk, "print('still here')"), "still here");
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
