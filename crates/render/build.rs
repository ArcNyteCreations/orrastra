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
            "shaders/queues.slang",
            "shaders/by_rays.slang",
            "shaders/by_own.slang",
            "shaders/slow.slang",
            "shaders/sort.slang",
            "shaders/screen.slang",
            "tests/meet.slang",
            "tests/there_and_back.slang",
        ],
        &beside,
    );
    // what asks materials, once more for pictures whose materials have formulas
    orrastra_slang::compile_with(
        "FORMULAS",
        &[
            "shaders/by_rays.slang",
            "shaders/by_own.slang",
            "shaders/slow.slang",
            "shaders/surfaces.slang",
        ],
        &beside,
    );
    // and the bounce once more for those whose materials send rays themselves
    orrastra_slang::compile_with("PROBES", &["shaders/by_rays.slang", "shaders/by_own.slang"], &beside);
}
