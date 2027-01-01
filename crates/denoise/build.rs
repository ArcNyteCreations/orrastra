// SPDX-License-Identifier: GPL-3.0-or-later
pub fn main() {
    orrastra_slang::compile(
        &["shaders/denoise.slang", "shaders/steady.slang"],
        &["../render/shaders", "../gpu/shaders"],
    );
}
