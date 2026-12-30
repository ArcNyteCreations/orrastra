// SPDX-License-Identifier: GPL-3.0-or-later
use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() {
    let ask = |what: &str| {
        let qmake = std::env::var("QMAKE").expect("set QMAKE to Qt's qmake6 (ci/qt/get.sh gets Qt)");
        let out = Command::new(qmake).args(["-query", what]).output().expect("qmake runs");
        String::from_utf8(out.stdout).expect("a path").trim().to_owned()
    };
    println!("cargo::rerun-if-env-changed=QMAKE");
    if cfg!(unix) {
        println!("cargo::rustc-link-arg=-Wl,-rpath,{}", ask("QT_INSTALL_LIBS")); // so it finds this Qt when it runs
    }
    let (headers, version) = (PathBuf::from(ask("QT_INSTALL_HEADERS")), ask("QT_VERSION"));

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    // what goes into the program, and under which name
    let mut inside: Vec<(String, PathBuf)> = vec![];
    for name in ["card.vert", "card.frag"] {
        let (from, to) = (format!("shaders/{name}"), out.join(format!("{name}.qsb")));
        println!("cargo::rerun-if-changed={from}");
        // SPIR-V only: Vulkan is all we use
        let qsb = Path::new(&ask("QT_HOST_BINS")).join("qsb");
        let did = Command::new(qsb).arg("-o").arg(&to).arg(&from).status();
        assert!(did.is_ok_and(|d| d.success()), "qsb could not compile {from}");
        inside.push((format!("shaders/{name}.qsb"), to));
    }
    let files = |folder: &str, ends: &str| -> Vec<String> {
        println!("cargo::rerun-if-changed={folder}");
        let all = std::fs::read_dir(folder).expect("a folder of ours");
        let names = all.map(|f| f.expect("readable").path().to_string_lossy().replace('\\', "/"));
        let mut all: Vec<_> = names.filter(|n| n.ends_with(ends)).collect();
        all.sort();
        all
    };
    let qml = files("qml", ".qml").into_iter().map(|f| {
        let one = f.ends_with("/Theme.qml") || f.ends_with("/Commands.qml");
        QmlFile::from(f).singleton(one)
    });
    let module = QmlModule::new("orrastra").qml_files(qml);
    for (folder, ends) in [("icons", ".svg"), ("fonts", ".ttf")] {
        for file in files(&format!("../../assets/{folder}"), ends) {
            let name = Path::new(&file).file_name().expect("a file").to_string_lossy();
            inside.push((format!("{folder}/{name}"), here.join(&file)));
        }
    }
    let list = inside
        .iter()
        .map(|(name, file)| format!("<file alias=\"{name}\">{}</file>", file.display()));
    let list = format!(
        "<RCC><qresource prefix=\"/\">{}</qresource></RCC>",
        list.collect::<String>()
    );
    let qrc = out.join("inside.qrc");
    std::fs::write(&qrc, list).expect("the build folder can be written");
    let builder = CxxQtBuilder::new_qml_module(module)
        .files(["src/app.rs", "src/lists.rs", "src/glue.rs"])
        .cpp_files(["src/window.cpp", "src/items.cpp", "src/items.h"])
        .qt_module("Quick")
        .qt_module("QuickControls2")
        .qrc(qrc);
    // SAFETY: only adds folders with Qt's own headers: for its events, and what it draws with.
    let builder = unsafe {
        builder.cc_builder(|cc| {
            let gui = headers.join("QtGui").join(&version);
            cc.include(&gui).include(gui.join("QtGui"));
            if cfg!(windows) {
                cc.include(headers.join("..")); // Vulkan's headers; Linux has them in its own place
            }
        })
    };
    builder.build();
}
