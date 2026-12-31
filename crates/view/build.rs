// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // for the test of the picture engine: see render/build.rs
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-tests=/STACK:8388608");
    }
    orrastra_slang::compile(&["shaders/view.slang"], &["../gpu/shaders", "../field/shaders"]);
}
