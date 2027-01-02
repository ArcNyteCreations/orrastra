// SPDX-License-Identifier: GPL-3.0-or-later
//! For build scripts: turns Slang files into programs for the graphics card (SPIR-V), so none is compiled while a person
//! waits. The compiler is Slang's own release, downloaded once into `target` and checked.
//!
//! ```no_run
//! // build.rs; the crate then reads concat!(env!("OUT_DIR"), "/boxes.spv")
//! orrastra_slang::compile(&["shaders/boxes.slang"], &["../gpu/shaders"]);
//! ```

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::{env, fs, thread};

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
    compile_all(&[(&[], files)], beside);
}

/// Several sets of files side by side, each with names that are defined in all of its files (`#ifdef`). The programs are called FILE_NAME,
/// in small letters, with each name.
/// What begins with a `-` is no name but told to the compiler, such as `-O1`: made in a fifth of the time, and a little larger.
///
/// What was made before from the same words lies in `target/shaders` and is taken from there. So a build from nothing makes none of them
/// again, and the automatic build makes them once for all its machines, on Linux for Windows too: a program for the card is the same on both.
///
/// The automatic build shares them out between two machines: with `ORRASTRA_SHADERS_HALF` set to 1 or 2, only every other program is made,
/// and `target/shaders` keeps none of the rest. Cargo's build never has it set.
pub fn compile_all(sets: &[(&[&str], &[&str])], beside: &[&str]) {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("run by a build script"));
    let target = out
        .ancestors()
        .find(|p| p.join("CACHEDIR.TAG").exists())
        .expect("OUT_DIR lies in the target folder");
    let kept = target.join("shaders");
    fs::create_dir_all(&kept).expect("the target folder can be written");
    let owner = env::var("CARGO_PKG_NAME").expect("run by a build script");

    let mut folders: Vec<_> = beside.iter().map(Path::new).collect();
    for file in sets.iter().flat_map(|(_, files)| *files) {
        folders.push(Path::new(file).parent().expect("a file in a folder"));
    }
    folders.sort();
    folders.dedup();
    let mut words = Sha256::new();
    words.update(VERSION);
    for folder in &folders {
        println!("cargo::rerun-if-changed={}", folder.display());
        add_words(folder, &mut words);
    }

    let half: Option<usize> = env::var("ORRASTRA_SHADERS_HALF")
        .ok()
        .map(|h| h.parse().expect("1 or 2"));
    let mut missing = Vec::new();
    let mut count = 0;
    for &(names, files) in sets {
        for file in files {
            count += 1;
            let mut name = Path::new(file).file_stem().expect("a file name").display().to_string();
            let defined = names.iter().filter(|n| !is_option(n));
            name.extend(defined.map(|n| format!("_{}", n.to_lowercase())));
            let args = args(file, names, beside);
            let mut sum = words.clone();
            sum.update(args.join("\n"));
            let (to, name) = (out.join(format!("{name}.spv")), format!("{owner}-{name}-"));
            let from = kept.join(format!("{name}{}.spv", hex(&sum.finalize())));
            if half.is_some_and(|half| count % 2 != half % 2) {
                drop_others(&kept, &name, None); // the other machine's: nothing old of it is passed on
                continue;
            }
            if fs::copy(&from, &to).is_err() {
                missing.push((args, name, from, to));
            }
        }
    }
    if missing.is_empty() {
        return;
    }
    let compiler = compiler(target);
    let next = Mutex::new(missing.iter());
    let many = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for _ in 0..many.min(missing.len()) {
            scope.spawn(|| {
                loop {
                    let one = next.lock().expect("nobody panics with it").next();
                    let Some((args, name, from, to)) = one else { break };
                    let done = Command::new(&compiler).args(args).arg("-o").arg(to).output();
                    let done = done.expect("slangc starts");
                    assert!(
                        done.status.success(),
                        "{}:\n{}",
                        args[0],
                        String::from_utf8_lossy(&done.stderr)
                    );
                    let made = fs::read(to).expect("just made");
                    fs::write(to, with_marks(&made)).expect("the target folder can be written");
                    keep(&kept, name, from, to);
                }
            });
        }
    });
}

/// The program with a mark at each variable that holds an address, which says that others can lead to the same place. Vulkan wants that, and
/// with -O1 the compiler leaves it out at some.
fn with_marks(program: &[u8]) -> Vec<u8> {
    // as the SPIR-V book numbers them
    const TYPE_ARRAY: u32 = 28;
    const TYPE_POINTER: u32 = 32;
    const TYPE_FORWARD_POINTER: u32 = 39;
    const VARIABLE: u32 = 59;
    const DECORATE: u32 = 71;
    const MEMBER_DECORATE: u32 = 72;
    const IN_MEMORY: u32 = 5349;
    const RESTRICT: u32 = 5355;
    const ALIASED: u32 = 5356;
    let words = program.as_chunks().0.iter().map(|w| u32::from_le_bytes(*w));
    let words: Vec<u32> = words.collect();
    let [mut addresses, mut holders, mut marked, mut wants, mut others] = [const { BTreeSet::new() }; 5];
    let (mut at, mut marks_end) = (5, 5);
    while at < words.len() {
        let long = (words[at] >> 16).max(1) as usize;
        let one = &words[at..(at + long).min(words.len())];
        let (set, id) = match (one[0] & 0xffff, one) {
            (DECORATE, [_, id, RESTRICT | ALIASED, ..]) => (&mut marked, id),
            (TYPE_FORWARD_POINTER, [_, id, IN_MEMORY]) | (TYPE_POINTER, [_, id, IN_MEMORY, _]) => (&mut addresses, id),
            (TYPE_ARRAY, [_, id, of, _]) if addresses.contains(of) => (&mut addresses, id),
            (TYPE_POINTER, [_, id, _, of]) if addresses.contains(of) => (&mut holders, id),
            (VARIABLE, [_, kind, id, ..]) if holders.contains(kind) && !marked.contains(id) => (&mut wants, id),
            _ => (&mut others, &0),
        };
        set.insert(*id);
        at += long;
        if matches!(one[0] & 0xffff, DECORATE | MEMBER_DECORATE) {
            marks_end = at;
        }
    }
    let marks = wants.iter().flat_map(|id| [3 << 16 | DECORATE, *id, ALIASED]);
    let all = words[..marks_end]
        .iter()
        .copied()
        .chain(marks)
        .chain(words[marks_end..].iter().copied());
    all.flat_map(u32::to_le_bytes).collect()
}

/// Not a name that is defined, but something told to the compiler.
fn is_option(name: &str) -> bool {
    name.starts_with('-')
}

fn args(file: &str, names: &[&str], beside: &[&str]) -> Vec<String> {
    let mut args = vec![file];
    args.extend(["-target", "spirv", "-profile", "spirv_1_5", "-ignore-capabilities"]);
    // structs lie in memory as Rust's repr(C) lays them out
    args.extend(["-fvk-use-entrypoint-name", "-fvk-use-scalar-layout"]);
    let (options, names): (Vec<&str>, Vec<&str>) = names.iter().partition(|n| is_option(n));
    args.extend(if options.is_empty() { vec!["-O2"] } else { options });
    args.extend(["-warnings-as-errors", "all"]);
    for folder in beside {
        args.extend(["-I", folder]);
    }
    let names = names.iter().map(|name| format!("-D{name}"));
    args.into_iter().map(String::from).chain(names).collect()
}

/// All Slang files of a folder, by name, as any of them may be imported.
fn add_words(folder: &Path, words: &mut Sha256) {
    let files = fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    let mut files: Vec<_> = files.map(|f| f.expect("it can be listed").path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "slang"));
    files.sort();
    for file in files {
        let text = fs::read(&file).expect("it can be read");
        words.update(file.file_name().expect("a file has one").as_encoded_bytes());
        words.update((text.len() as u64).to_le_bytes());
        words.update(text);
    }
}

/// Keeps a finished program in place of the one that was made from older words. Another build may be at the same, so it is moved there whole.
fn keep(kept: &Path, name: &str, from: &Path, made: &Path) {
    let fresh = from.with_extension(std::process::id().to_string());
    fs::copy(made, &fresh).expect("the target folder can be written");
    let _ = fs::rename(&fresh, from);
    drop_others(kept, name, Some(from));
}

/// Takes away what is kept of a program, but for `wanted`.
fn drop_others(kept: &Path, name: &str, wanted: Option<&Path>) {
    for old in fs::read_dir(kept).expect("just made").flatten() {
        let other = Some(old.path().as_path()) != wanted;
        // after the name comes the sum and nothing else
        let ours = old
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix(name))
            .is_some_and(|n| n.len() == 68);
        if other && ours {
            let _ = fs::remove_file(old.path());
        }
    }
}

fn hex(sum: &[u8]) -> String {
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// The compiler, downloaded the first time.
fn compiler(target: &Path) -> PathBuf {
    let release = match env::consts::OS {
        "windows" => WINDOWS,
        "linux" => LINUX,
        other => panic!("no Slang compiler is set up for {other}: add its release to crates/slang"),
    };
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
    let sum = hex(&Sha256::digest(fs::read(&packed).expect("just downloaded")));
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
