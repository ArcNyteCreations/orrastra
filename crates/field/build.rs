// SPDX-License-Identifier: GPL-3.0-or-later
use std::hash::{DefaultHasher, Hash, Hasher};

pub fn main() {
    orrastra_slang::compile_all(&[(&["PIECES"], &["tests/card.slang"])], &["shaders", "../gpu/shaders"]);

    // for `orrastra_field::BUILD`
    println!("cargo:rerun-if-changed=src");
    let mut sum = DefaultHasher::new();
    code("src".as_ref(), &mut sum);
    println!("cargo:rustc-env=FIELD_BUILD={:016x}", sum.finish());
}

/// All files in a folder and in those inside, always in the same order.
fn code(folder: &std::path::Path, sum: &mut DefaultHasher) {
    let all = std::fs::read_dir(folder).expect("the code is beside this script");
    let mut all: Vec<_> = all.map(|file| file.expect("it can be read").path()).collect();
    all.sort();
    for file in all {
        if file.is_dir() {
            code(&file, sum);
        } else {
            std::fs::read(file).expect("it can be read").hash(sum);
        }
    }
}
