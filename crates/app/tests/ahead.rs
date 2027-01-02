// SPDX-License-Identifier: GPL-3.0-or-later
//! The program started once more, to make a program for the card ahead.
use std::process::Command;

#[test]
fn it_makes_a_program_and_ends() {
    let folder = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_orrastra"));
        command.arg(orrastra_render::MAKE).arg(folder.path()).args(["", name]);
        command.status().unwrap().success()
    };
    assert!(!make("no such thing"));
    assert!(make("look cavity"));
    let kept = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path());
    let kept: Vec<_> = kept.filter(|f| f.extension().is_some_and(|e| e == "bin")).collect();
    let [kept] = &kept[..] else { panic!("{kept:?}") };
    let text = std::fs::read(kept).unwrap();
    assert!(text.windows(11).any(|w| w == b"look cavity"), "it is not kept");
}
