// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    orrastra_slang::compile(
        &[
            "shaders/queues.slang",
            "shaders/by_rays.slang",
            "shaders/by_own.slang",
            "shaders/slow.slang",
            "shaders/sort.slang",
            "tests/meet.slang",
        ],
        &["shaders", "../field/shaders", "../gpu/shaders"],
    );
}
