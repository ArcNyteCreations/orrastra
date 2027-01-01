// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    orrastra_slang::compile_with(&["PIECES"], &["tests/card.slang"], &["shaders", "../gpu/shaders"]);
}
