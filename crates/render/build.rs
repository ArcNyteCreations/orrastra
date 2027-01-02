// SPDX-License-Identifier: GPL-3.0-or-later
pub fn main() {
    // The automatic build has the software driver make the engine's programs without improving them, and those need more than the 1 MB of
    // stack that Windows gives the driver's threads: 5 MB on Linux in December 2026, over 8 on Windows. Only what is used takes memory.
    // Not only for `tests`: the tests in `src` make some of them too.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg=/STACK:67108864");
    }
    let beside = ["shaders", "../field/shaders", "../gpu/shaders"];
    // What follows rays and asks materials: src/programs.rs says when which is taken. Only bounces send rays for a material, so the slow
    // ones come without that. The longest come first, so none of them is left alone at the end.
    let paths = ["shaders/by_rays.slang", "shaders/by_own.slang", "shaders/slow.slang"];
    orrastra_slang::compile_all(
        &[
            // Light in its parts, for a compositor: one for all such pictures, whatever else is in them. -O1 takes a fifth of the time, and the
            // card's driver goes over them again either way.
            (
                &[
                    "FORMULAS", "GLASS", "HAIR", "MOVES", "PIECES", "PROBES", "SMOKES", "KINDS", "-O1",
                ],
                &paths[..2],
            ),
            (
                &["FORMULAS", "GLASS", "HAIR", "MOVES", "PIECES", "KINDS", "-O1"],
                &paths[2..],
            ),
            (
                &["FORMULAS", "GLASS", "HAIR", "MOVES", "PIECES", "PROBES", "SMOKES"],
                &paths[..2],
            ),
            (&["FORMULAS", "GLASS", "HAIR", "MOVES", "PIECES", "PROBES"], &paths[..2]),
            (&["FORMULAS", "GLASS", "HAIR", "MOVES", "PIECES"], &paths),
            (&["FORMULAS", "HAIR", "PIECES"], &paths),
            (&["FORMULAS", "GLASS"], &paths[..2]),
            (&["FORMULAS", "PIECES", "PROBES"], &paths[..2]),
            (&["FORMULAS", "PROBES"], &paths[..2]),
            (&["FORMULAS", "PIECES"], &paths),
            (&["FORMULAS"], &paths),
            (&["PIECES"], &paths),
            (&[], &paths),
            (&["FORMULAS", "GLASS"], &["shaders/surfaces.slang"]),
            (&["HAIR"], &["tests/strand_rays.slang"]),
            (&["HAIR", "PIECES"], &["shaders/solid.slang"]),
            (
                &["PIECES"],
                &["shaders/solid.slang", "shaders/sort.slang", "tests/meet.slang"],
            ),
            (&["HAIR", "PIECES", "TURNED"], &["shaders/solid.slang"]),
            (&["PIECES", "TURNED"], &["shaders/solid.slang"]),
            (&["TURNED"], &["shaders/wires.slang"]),
            (
                &[],
                &[
                    "shaders/calm.slang",
                    "shaders/look.slang",
                    "shaders/moved.slang",
                    "shaders/queues.slang",
                    "shaders/screen.slang",
                    "shaders/solid.slang",
                    "shaders/sort.slang",
                    "tests/there_and_back.slang",
                ],
            ),
        ],
        &beside,
    );
}
