// SPDX-License-Identifier: GPL-3.0-or-later
//! Sums up the code that says what a shape is, for the mark of the build in saved tiles.
use std::hash::{DefaultHasher, Hash, Hasher};

fn main() {
    let mut sum = DefaultHasher::new();
    for folder in ["../field/src", "../nodes/src"] {
        println!("cargo:rerun-if-changed={folder}");
        code(folder.as_ref(), &mut sum);
    }
    println!("cargo:rustc-env=SHAPES_BUILD={:016x}", sum.finish());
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
