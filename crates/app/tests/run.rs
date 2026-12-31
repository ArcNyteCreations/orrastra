// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts without a window, as a batch file or a build machine uses them.

use std::process::{Command, Output};

#[test]
fn a_script_works_on_a_scene_without_a_window() {
    let home = std::env::temp_dir().join(format!("orrastra-run-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let scene = home.join("scene.orrastra");
    let run = |words: &[&str]| -> Output {
        let mut run = Command::new(env!("CARGO_BIN_EXE_orrastra-run"));
        run.env("ORRASTRA_HOME", &home).args(words).output().unwrap()
    };
    let said = |o: &Output| String::from_utf8_lossy(&o.stdout).trim().to_owned();
    let path = scene.to_string_lossy();

    let job = home.join("job.py");
    let code = "import sys\napp.add_cube()\napp.save_scene(path=sys.argv[1])\nprint('saved')";
    std::fs::write(&job, code).unwrap();
    let did = run(&["--python", &job.to_string_lossy(), "--", &path]);
    assert!(did.status.success(), "{did:?}");
    assert_eq!(said(&did), "saved");
    assert!(run(&[&path, "--code", "app.add_sphere()", "--save"]).status.success());
    let did = run(&[&path, "--code", "print(len(app.get_objects()))"]);
    assert_eq!(said(&did), "2");

    // whoever started it can see that it went wrong, and nothing was saved
    let did = run(&[&path, "--code", "app.add_cube()\nmissing", "--save"]);
    assert_eq!(did.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&did.stderr).contains("NameError"));
    let did = run(&[&path, "--code", "print(len(app.get_objects()))"]);
    assert_eq!(said(&did), "2");
    std::fs::remove_dir_all(&home).unwrap();
}
