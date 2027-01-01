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
    // what follows rays and asks materials: src/programs.rs says when which is taken
    let paths = ["shaders/by_rays.slang", "shaders/by_own.slang", "shaders/slow.slang"];
    orrastra_slang::compile(&paths, &beside);
    orrastra_slang::compile_with(&["FORMULAS"], &paths, &beside);
    orrastra_slang::compile_with(&["PIECES"], &paths, &beside);
    orrastra_slang::compile_with(&["FORMULAS", "PIECES"], &paths, &beside);
    orrastra_slang::compile_with(&["FORMULAS"], &["shaders/surfaces.slang"], &beside);
    let shapes = ["shaders/sort.slang", "shaders/solid.slang"];
    orrastra_slang::compile(&shapes, &beside);
    orrastra_slang::compile_with(&["PIECES"], &shapes, &beside);
    orrastra_slang::compile_with(&["PIECES"], &["tests/meet.slang"], &beside);
}
