// SPDX-License-Identifier: GPL-3.0-or-later
use orrastra_core::{commands, python_value};
use orrastra_scene::Name;

/// Scripts that people wrote go on working. `names.txt` has the tools with their inputs, the units, and what counts when an input
/// is left out. New ones are added at the end of each stage with `ORRASTRA_WRITE=1 cargo test -p orrastra-core --test names`.
///
/// When this fails, first think about whether the name has to go. Then have the old one lead to the new one where tools are
/// found (`command` in `commands/mod.rs`), and count `TOOLS` up in `commands/scripts.rs`.
#[test]
fn scripts_of_today_still_work_tomorrow() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/names.txt");
    let mut now: Vec<String> = vec![];
    for c in commands() {
        now.push(c.id.into());
        for i in c.inputs.iter().filter(|i| *i.id != *"new") {
            let unit = Some(&i.unit)
                .filter(|u| !u.is_empty())
                .map_or(Name::from("-"), Name::clone);
            now.push(format!("{}.{} {unit} {}", c.id, i.id, python_value(&i.default)));
        }
    }
    now.sort();
    if std::env::var_os("ORRASTRA_WRITE").is_some() {
        std::fs::write(path, now.join("\n") + "\n").unwrap();
    }
    let was = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let gone: Vec<&str> = was.lines().filter(|l| !now.iter().any(|n| n == l)).collect();
    assert!(gone.is_empty(), "gone or changed: {gone:#?}");
}
