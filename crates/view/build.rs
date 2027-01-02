// SPDX-License-Identifier: GPL-3.0-or-later
pub fn main() {
    // two tests make the picture engine's programs: crates/render/build.rs says why
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-tests=/STACK:67108864");
    }
    orrastra_slang::compile(
        &["shaders/view.slang"],
        &["../gpu/shaders", "../field/shaders", "../render/shaders"],
    );
}
