// SPDX-License-Identifier: GPL-3.0-or-later
//! For build scripts: turns Slang files into programs for the graphics card (SPIR-V), so none is compiled while a person
//! waits. The compiler is Slang's own release, downloaded once into `target` and checked.
//!
//! ```no_run
//! // build.rs; the crate then reads concat!(env!("OUT_DIR"), "/boxes.spv")
//! orrastra_slang::compile(&["shaders/boxes.slang"], &["../gpu/shaders"]);
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use sha2::{Digest, Sha256};

const VERSION: &str = "2026.24.2";

struct Release {
    file: &'static str,
    sha256: &'static str,
    wanted: &'static [&'static str], // the rest of the release is for things we don't use
    program: &'static str,
}

const LINUX: Release = Release {
    file: "linux-x86_64.tar.gz",
    sha256: "3f44ec49175057f46ec4391d632c0ee32088e44c84b621694f744684cf39bafc",
    wanted: &[
        "bin/slangc",
        "lib/libslang-compiler.so.0.2026.24.2",
        "lib/libslang-glslang-2026.24.2.so",
    ],
    program: "bin/slangc",
};
const WINDOWS: Release = Release {
    file: "windows-x86_64.zip",
    sha256: "fb138ece3d9d67ecd34006a19cd08e60e089e3bbe2fab6949f6ae7f09bada757",
    wanted: &[
        "bin/slangc.exe",
        "bin/slang.dll",
        "bin/slang-rt.dll",
        "bin/slang-compiler.dll",
        "bin/slang-glslang.dll",
    ],
    program: "bin/slangc.exe",
};

/// Compiles each file into `OUT_DIR/NAME.spv` with every entry point it marks. `beside` are folders of other crates whose
/// files these import.
pub fn compile(files: &[&str], beside: &[&str]) {
    all(files, beside, &[]);
}

/// The same files once more, with these names defined in all of them (`#ifdef`). The programs are called FILE_NAME, in small letters, with
/// each name.
pub fn compile_with(names: &[&str], files: &[&str], beside: &[&str]) {
    all(files, beside, names);
}

fn all(files: &[&str], beside: &[&str], names: &[&str]) {
    let compiler = compiler();
    let called = names
        .iter()
        .map(|name| format!("_{}", name.to_lowercase()))
        .collect::<String>();
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("run by a build script"));
    for folder in beside {
        println!("cargo::rerun-if-changed={folder}");
    }
    for file in files {
        let from = Path::new(file);
        println!("cargo::rerun-if-changed={}", from.parent().unwrap_or(from).display());
        let mut run = Command::new(&compiler);
        run.arg(from)
            .args(["-target", "spirv", "-profile", "spirv_1_5", "-ignore-capabilities"])
            // structs lie in memory as Rust's repr(C) lays them out
            .args(["-fvk-use-entrypoint-name", "-fvk-use-scalar-layout", "-O2"])
            .args(["-warnings-as-errors", "all", "-o"])
            .arg(out.join(format!(
                "{}{called}.spv",
                from.file_stem().expect("a file name").display()
            )));
        run.args(names.iter().map(|name| format!("-D{name}")));
        for folder in beside {
            run.args(["-I", folder]);
        }
        let done = run.output().expect("slangc starts");
        assert!(
            done.status.success(),
            "{file}:\n{}",
            String::from_utf8_lossy(&done.stderr)
        );
    }
}

/// The compiler, downloaded the first time.
fn compiler() -> PathBuf {
    let release = match env::consts::OS {
        "windows" => WINDOWS,
        "linux" => LINUX,
        other => panic!("no Slang compiler is set up for {other}: add its release to crates/slang"),
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("run by a build script"));
    let target = out
        .ancestors()
        .find(|p| p.join("CACHEDIR.TAG").exists())
        .expect("OUT_DIR lies in the target folder");
    let home = target.join(format!("slang-{VERSION}"));
    let program = home.join(release.program);
    if program.exists() {
        return program;
    }
    // Unpacked beside its place, then moved there whole: several build scripts may be at this at once.
    let fresh = target.join(format!("slang-{VERSION}-{}", std::process::id()));
    fs::create_dir_all(&fresh).expect("the target folder can be written");
    let packed = fresh.join(release.file);
    let url = format!(
        "https://github.com/shader-slang/slang/releases/download/v{VERSION}/slang-{VERSION}-{}",
        release.file
    );
    run(Command::new("curl")
        .args(["-sSfL", "--retry", "3", "-o"])
        .arg(&packed)
        .arg(&url));
    let sum = Sha256::digest(fs::read(&packed).expect("just downloaded"));
    let sum: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(sum, release.sha256, "{url} is not the file that was checked");
    // Windows has its own tar, which also reads zip; the one that comes with Git does not.
    let tar = env::var_os("SystemRoot").map_or("tar".into(), |w| Path::new(&w).join("System32").join("tar.exe"));
    run(Command::new(tar)
        .args(["-xf", release.file])
        .args(release.wanted)
        .current_dir(&fresh));
    fs::remove_file(&packed).expect("ours to remove");
    if fs::rename(&fresh, &home).is_err() {
        let _ = fs::remove_dir_all(&fresh); // another build script was first
    }
    assert!(program.exists(), "{} is missing", program.display());
    program
}

fn run(command: &mut Command) {
    let done = command.status().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(done.success(), "{command:?} failed");
}
