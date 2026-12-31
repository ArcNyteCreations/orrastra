// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    orrastra_slang::compile(&["shaders/bright.slang", "tests/drawing.slang"], &["shaders"]);
}
