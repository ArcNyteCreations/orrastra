// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // The automatic build has the software driver make the engine's programs without improving them, and those need more than the 1 MB of
    // stack that Windows gives the driver's threads: 5 MB on Linux in December 2026, over 8 on Windows. Only what is used takes memory.
    // Not only for `tests`: the tests in `src` make some of them too.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg=/STACK:67108864");
    }
    let beside = ["shaders", "../field/shaders", "../gpu/shaders"];
    orrastra_slang::compile(
        &[
            "shaders/look.slang",
            "shaders/queues.slang",
            "shaders/screen.slang",
            "tests/there_and_back.slang",
        ],
        &beside,
    );
    // What follows rays and asks materials: src/programs.rs says when which is taken. Only bounces send rays for a material, so the slow
    // ones come without that. Side by side, as they take minutes one after the other; the compiler is there by now.
    let paths: &[&str] = &["shaders/by_rays.slang", "shaders/by_own.slang", "shaders/slow.slang"];
    let shapes: &[&str] = &["shaders/sort.slang", "shaders/solid.slang"];
    let all: [(&[&str], &[&str]); 10] = [
        (&[], paths),
        (&["FORMULAS"], paths),
        (&["PIECES"], paths),
        (&["FORMULAS", "PIECES"], paths),
        (&["FORMULAS", "PROBES"], &paths[..2]),
        (&["FORMULAS", "PIECES", "PROBES"], &paths[..2]),
        (&["FORMULAS"], &["shaders/surfaces.slang"]),
        (&[], shapes),
        (&["PIECES"], shapes),
        (&["PIECES"], &["tests/meet.slang"]),
    ];
    std::thread::scope(|s| {
        for (names, files) in all {
            s.spawn(move || orrastra_slang::compile_with(names, files, &beside));
        }
    });
}
