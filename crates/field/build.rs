// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    orrastra_slang::compile(&["tests/card.slang"], &["shaders", "../gpu/shaders"]);
}
