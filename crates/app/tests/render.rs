// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders from a command line, as a farm asks for them: by the exit code and the lines that come out.

use std::process::{Command, Output};

use orrastra_core::{Desk, Folders, Start};

#[test]
fn a_farm_gets_its_files_and_an_exit_code() {
    let home = tempfile::tempdir().unwrap();
    let place = home.path().join("shot.orrastra");
    let path = place.to_str().unwrap();
    let render = |more: &[&str]| -> Output {
        let mut run = Command::new(env!("CARGO_BIN_EXE_orrastra-render"));
        run.env("ORRASTRA_HOME", home.path().join("home"));
        run.env("GALLIVM_PERF", "nopt"); // without a card the driver takes up to a minute to improve the engine's programs
        run.args([path, "--set", "width=32", "--set", "height=18", "--set", "spp=1"]);
        run.args(["--output", "out/a_##.png"]).args(more).output().unwrap()
    };
    let made = |command: &str, name: &str| {
        let folders = Folders {
            person: home.path().join("person"),
            local: home.path().join("local"),
        };
        let desk = Desk::open_in(Some(folders), Start::default(), || {});
        if place.exists() {
            desk.open_now(&place).unwrap();
        }
        desk.run(command, [("name", name.into())]);
        desk.run("save_scene", [("path", path.into())]);
        desk.close();
    };
    made("add_cube", "Block");
    let did = render(&[]);
    assert_eq!(did.status.code(), Some(2), "{did:?}");
    assert!(String::from_utf8_lossy(&did.stderr).contains("needs a camera"));

    made("create_camera", "Wide");
    let did = render(&["--frames", "3,5", "--camera", "Wide"]);
    assert_eq!(did.status.code(), Some(0), "{did:?}");
    let said = String::from_utf8_lossy(&did.stdout).into_owned();
    let files: Vec<&std::path::Path> = said.lines().map(std::path::Path::new).collect();
    assert_eq!(files.len(), 2, "{did:?}");
    assert!(
        files[1].ends_with("out/a_05.png") && files.iter().all(|f| f.exists()),
        "{said}"
    );
}
