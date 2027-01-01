// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes the programs for the card of every crate and leaves them in `target/shaders`, where the build finds them. The automatic build does
//! this once for all its machines: `cargo run -p orrastra-slang --example all`.

use std::process::Command;

/// The build script of each crate that has some. One that is missing here still works: every machine then makes its programs itself.
macro_rules! scripts {
    ($($name:ident)*) => {
        $(mod $name {
            include!(concat!("../../", stringify!($name), "/build.rs"));
        })*
        const ALL: &[(&str, fn())] = &[$((stringify!($name), $name::main)),*];
    };
}
scripts!(cutting field gpu render ui view);

fn main() {
    if let Some(name) = std::env::args().nth(1) {
        let (_, script) = ALL.iter().find(|(n, _)| *n == name).expect("one of them");
        return script();
    }
    // each as Cargo would run it
    let me = std::env::current_exe().expect("it runs");
    for (name, _) in ALL {
        let out = me.with_file_name("made").join(name);
        std::fs::create_dir_all(&out).expect("the target folder can be written");
        let done = Command::new(&me)
            .arg(name)
            .current_dir(format!("{}/../{name}", env!("CARGO_MANIFEST_DIR")))
            .env("CARGO_PKG_NAME", format!("orrastra-{name}"))
            .env("OUT_DIR", out)
            .status();
        assert!(done.expect("it starts").success(), "{name}");
    }
}
