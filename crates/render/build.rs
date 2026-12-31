// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // The automatic build has the software driver make the engine's programs without improving them, and those need more than the 1 MB of
    // stack that Windows gives the driver's threads. Linux gives 8.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-tests=/STACK:8388608");
    }
    orrastra_slang::compile(
        &["queues", "by_rays", "by_own", "slow", "screen", "surfaces"]
            .map(|name| format!("shaders/{name}.slang"))
            .each_ref()
            .map(String::as_str),
        &["shaders", "../field/shaders", "../gpu/shaders"],
    );
}
