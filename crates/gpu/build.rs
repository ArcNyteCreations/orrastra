// SPDX-License-Identifier: GPL-3.0-or-later
pub fn main() {
    orrastra_slang::compile(&["shaders/bright.slang", "tests/drawing.slang"], &["shaders"]);
}
