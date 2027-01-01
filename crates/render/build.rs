// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // The automatic build has the software driver make the engine's programs without improving them, and those need more than the 1 MB of
    // stack that Windows gives the driver's threads. Linux gives 8. Not only for `tests`: the tests in `src` make some of them too.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg=/STACK:8388608");
    }
    let beside = ["shaders", "../field/shaders", "../gpu/shaders"];
    orrastra_slang::compile(
        &[
            "shaders/queues.slang",
            "shaders/sort.slang",
            "shaders/screen.slang",
            "tests/meet.slang",
            "tests/there_and_back.slang",
        ],
        &beside,
    );
    // what follows rays, for pictures that have neither materials with formulas nor shapes with bevels
    orrastra_slang::compile_with(
        "PLAIN",
        &["shaders/by_rays.slang", "shaders/by_own.slang", "shaders/slow.slang"],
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
}
