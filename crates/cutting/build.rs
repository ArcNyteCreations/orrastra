// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    orrastra_slang::compile(
        &["shaders/view.slang", "shaders/marks.slang"],
        &["../gpu/shaders", "../field/shaders"],
    );
}
