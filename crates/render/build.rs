// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // The automatic build has the software driver make the engine's programs without improving them, and those need more than the 1 MB of
    // stack that Windows gives the driver's threads. Linux gives 8. Not only for `tests`: the tests in `src` make some of them too.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg=/STACK:8388608");
    }
    orrastra_slang::compile(
        &[
            "shaders/queues.slang",
            "shaders/by_rays.slang",
            "shaders/by_own.slang",
            "shaders/slow.slang",
            "shaders/sort.slang",
            "shaders/screen.slang",
            "shaders/surfaces.slang",
            "tests/meet.slang",
            "tests/there_and_back.slang",
        ],
        &["shaders", "../field/shaders", "../gpu/shaders"],
    );
}
