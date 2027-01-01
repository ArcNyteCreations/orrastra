// SPDX-License-Identifier: GPL-3.0-or-later

pub fn main() {
    orrastra_slang::compile_all(&[(&["PIECES"], &["tests/card.slang"])], &["shaders", "../gpu/shaders"]);
}
