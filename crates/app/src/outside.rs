// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard, the file dialog and how the system is set. The first two can wait for another program, so neither is on
//! the window's thread.

use std::sync::mpsc::{Sender, channel};

use orrastra_core::{Copied, State};
use orrastra_ui::Theme;
use orrastra_window::{File, System};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::Window;

use crate::{What, clipboard};

/// A thread that has the clipboard. On Linux what was copied lives only as long as it does.
pub struct Clipboard(Sender<Does>);

enum Does {
    Copy(String),
    CopyObjects(Copied),
    Paste,
    PasteObjects,
}

impl Clipboard {
    pub fn open(window: &Window, to: EventLoopProxy<What>) -> Clipboard {
        let (ask, asked) = channel();
        let mut held = clipboard::Held::new(window);
        std::thread::spawn(move || {
            for ask in asked {
                match ask {
                    Does::Copy(text) => held.write(&text),
                    Does::CopyObjects(copied) => held.write_objects(&copied.piece, &copied.names),
                    Does::Paste => {
                        if let Some(text) = held.read() {
                            let _ = to.send_event(What::Pasted(text));
                        }
                    }
                    Does::PasteObjects => {
                        let _ = to.send_event(What::PastedObjects(held.read_objects().unwrap_or_default()));
                    }
                }
            }
        });
        Clipboard(ask)
    }

    // The thread lives as long as we do, so nothing below can fail.

    pub fn copy(&self, text: String) {
        let _ = self.0.send(Does::Copy(text));
    }

    pub fn copy_objects(&self, copied: Copied) {
        let _ = self.0.send(Does::CopyObjects(copied));
    }

    pub fn paste(&self) {
        let _ = self.0.send(Does::Paste);
    }

    pub fn paste_objects(&self) {
        let _ = self.0.send(Does::PasteObjects);
    }
}

/// Lets the person choose a file, with the system's own dialog. The answer comes as [`What::Chosen`].
pub fn ask_file(file: File, material: String, now: &State, window: &Window, to: EventLoopProxy<What>) {
    // scenes of the old app are opened too, and saved as ours beside themselves
    let (title, kinds): (&str, &[&str]) = match file {
        File::Open => ("Open", &["orrastra", "orrun"]),
        File::Bring => ("Bring In from Scene", &["orrastra", "orrun"]),
        File::Link => ("Link Scene", &["orrastra", "orrun"]),
        File::Model => ("Import Model", &orrastra_exchange::ENDINGS),
        File::Material => (
            "Import Material",
            &["glb", "gltf", "mtlx", "usdz", "usd", "usda", "usdc", "fbx", "obj"],
        ),
        File::SendMaterial if material.ends_with(".mtlx") => ("Export Material", &["mtlx"]),
        File::SendMaterial if material.ends_with(".usdz") => ("Export Material", &["usdz"]),
        File::SendMaterial => ("Export Material", &["glb"]),
        File::Sky => (
            "Sky Picture",
            &["hdr", "exr", "png", "jpg", "jpeg", "tif", "tiff", "webp"],
        ),
        File::Town => ("Save Town As", &["orrastra"]),
        File::Older => ("Open Older Version", &[]),
        File::Folder => ("Look for Missing Files in", &[]),
        File::Other => ("Use This File Instead", &[]),
        File::Setting => ("Choose a File", &[]),
        File::Save => ("Save As", &["orrastra"]),
        File::Copy => ("Save Copy", &["orrastra"]),
        File::Pack => ("Pack into One File", &["orrastra"]),
        File::OpenScript => ("Open Script", &["py"]),
        File::SaveScript => ("Save Script As", &["py"]),
        File::SaveOutput => ("Save Output", &["txt"]),
        File::SaveRender => ("Save Picture As", &["png", "exr", "tif", "tiff", "jpg", "jpeg"]),
        File::Addon => ("Install Add-on", &["zip"]),
        File::Drawing => ("Cut with a Drawing", &["svg", "svgz", "dxf"]),
        File::Import => ("Import Preferences", &["json"]),
        File::Export => ("Export Preferences", &["json"]),
    };
    let mut dialog = rfd::FileDialog::new().set_parent(window).set_title(title);
    if !kinds.is_empty() {
        let what = match kinds[0] {
            "json" => "Preferences",
            "py" => "Script",
            "txt" => "Text",
            "zip" => "Add-on",
            "svg" => "Drawing",
            _ if matches!(file, File::Model | File::Material) => "Model",
            "glb" if file == File::SendMaterial => "glTF",
            "mtlx" => "MaterialX",
            "usdz" => "USD",
            _ if matches!(file, File::Sky | File::SaveRender) => "Picture",
            _ => "Scene",
        };
        dialog = dialog.add_filter(what, kinds);
    }
    if file != File::Folder {
        dialog = dialog.add_filter("All files", &["*"]);
    }
    // beside the scene that is open; without one the system goes where it was last
    let beside = now.place().and_then(|f| f.parent());
    if let Some(folder) = beside {
        dialog = dialog.set_directory(folder);
    }
    let name = now.name();
    std::thread::spawn(move || {
        let save = |name: String| dialog.clone().set_file_name(format!("{name}.orrastra")).save_file();
        let path = match file {
            File::Open
            | File::Import
            | File::Bring
            | File::Link
            | File::Model
            | File::Material
            | File::Sky
            | File::Older
            | File::Other
            | File::Setting
            | File::OpenScript
            | File::Drawing
            | File::Addon => dialog.pick_file(),
            File::Folder => dialog.pick_folder(),
            File::Save => save(name),
            File::SendMaterial => dialog.set_file_name(material).save_file(),
            File::Town => save("town".into()),
            File::Copy => save(format!("{name} copy")),
            File::Pack => save(format!("{name} packed")),
            File::Export => dialog.set_file_name("orrastra-preferences.json").save_file(),
            File::SaveScript => dialog.set_file_name(format!("{name}.py")).save_file(),
            File::SaveRender => dialog.set_file_name(format!("{name}.png")).save_file(),
            File::SaveOutput => dialog.set_file_name(format!("{name}.txt")).save_file(),
        };
        let _ = to.send_event(What::Chosen(file, path));
    });
}

/// How the system is set to look.
pub fn system(events: &ActiveEventLoop) -> System {
    let theme = match events.system_theme() {
        _ if contrast() => Theme::Contrast,
        Some(winit::window::Theme::Light) => Theme::Light,
        _ => Theme::Dark,
    };
    System { theme, still: still() }
}

#[cfg(windows)]
fn contrast() -> bool {
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut set = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: this question is answered into such a struct, whose size it is told.
    let known = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut set).cast(), 0) };
    known != 0 && set.dwFlags & HCF_HIGHCONTRASTON != 0
}

/// "Animation effects" are off.
#[cfg(windows)]
fn still() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

    let mut on = 1i32;
    // SAFETY: this question is answered into a BOOL, which is an i32.
    let known = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    known != 0 && on == 0
}

#[cfg(not(windows))]
fn contrast() -> bool {
    false
}

#[cfg(not(windows))]
fn still() -> bool {
    false
}
