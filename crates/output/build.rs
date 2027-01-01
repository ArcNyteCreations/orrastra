// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // for the picture engine without a card, as in crates/render/build.rs
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-tests=/STACK:67108864");
    }
    println!("cargo::rerun-if-changed=build.rs");
}
