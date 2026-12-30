// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard and the file dialog. Both can wait for another program, so neither is on the window's thread.

use std::sync::mpsc::{Sender, channel};

use orrastra_core::{Copied, State};
use orrastra_window::File;
use winit::event_loop::EventLoopProxy;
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
    pub fn open(to: EventLoopProxy<What>) -> Clipboard {
        let (ask, asked) = channel();
        std::thread::spawn(move || {
            let mut held = clipboard::Held::new();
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
pub fn ask_file(file: File, now: &State, window: &Window, to: EventLoopProxy<What>) {
    // scenes of the old app are opened too, and saved as ours beside themselves
    let (title, kinds): (&str, &[&str]) = match file {
        File::Open | File::Dropped => ("Open", &["orrastra", "orrun"]),
        File::Bring => ("Bring In from Scene", &["orrastra", "orrun"]),
        File::Older => ("Open Older Version", &[]),
        File::Folder => ("Look for Missing Files in", &[]),
        File::Other => ("Use This File Instead", &[]),
        File::Save => ("Save As", &["orrastra"]),
        File::Copy => ("Save Copy", &["orrastra"]),
        File::Pack => ("Pack into One File", &["orrastra"]),
    };
    let mut dialog = rfd::FileDialog::new().set_parent(window).set_title(title);
    if !kinds.is_empty() {
        dialog = dialog.add_filter("Scene", kinds);
    }
    if file != File::Folder {
        dialog = dialog.add_filter("All files", &["*"]);
    }
    // beside the scene that is open; without one the system goes where it was last
    let beside = now.file.as_deref().or(now.beside.as_deref()).and_then(|f| f.parent());
    if let Some(folder) = beside {
        dialog = dialog.set_directory(folder);
    }
    let name = now.name();
    std::thread::spawn(move || {
        let save = |name: String| dialog.clone().set_file_name(format!("{name}.orrastra")).save_file();
        let path = match file {
            File::Open | File::Dropped | File::Bring | File::Older | File::Other => dialog.pick_file(),
            File::Folder => dialog.pick_folder(),
            File::Save => save(name),
            File::Copy => save(format!("{name} copy")),
            File::Pack => save(format!("{name} packed")),
        };
        let _ = to.send_event(What::Chosen(file, path));
    });
}
