// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard and the file dialog. Both can wait for another program, so neither is on the window's thread.

use std::sync::mpsc::{Sender, channel};

use orrastra_window::File;
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::{What, clipboard};

/// A thread that has the clipboard. On Linux what was copied lives only as long as it does.
pub struct Clipboard(Sender<Option<String>>);

impl Clipboard {
    pub fn open(to: EventLoopProxy<What>) -> Clipboard {
        let (ask, asked) = channel::<Option<String>>();
        std::thread::spawn(move || {
            let mut held = clipboard::Held::new();
            for ask in asked {
                match ask {
                    Some(text) => held.write(&text),
                    None => {
                        if let Some(text) = held.read() {
                            let _ = to.send_event(What::Pasted(text));
                        }
                    }
                }
            }
        });
        Clipboard(ask)
    }

    pub fn copy(&self, text: String) {
        let _ = self.0.send(Some(text)); // the thread lives as long as we do
    }

    pub fn paste(&self) {
        let _ = self.0.send(None);
    }
}

/// Lets the person choose a file, with the system's own dialog. The answer comes as [`What::Chosen`].
pub fn ask_file(file: File, name: &str, window: &Window, to: EventLoopProxy<What>) {
    // scenes of the old app are opened too, and saved as ours beside themselves
    let (what, kinds): (&str, &[&str]) = match file {
        File::Open => ("Scene", &["orrastra", "orrun"]),
        File::Save => ("Scene", &["orrastra"]),
        File::OpenScript | File::SaveScript => ("Script", &["py"]),
        File::SaveOutput => ("Text", &["txt"]),
        File::Addon => ("Add-on", &["zip"]),
        File::Import | File::Export => ("Preferences", &["json"]),
    };
    let dialog = rfd::FileDialog::new().set_parent(window).add_filter(what, kinds);
    let name = match file {
        File::Export => "orrastra-preferences.json".to_owned(),
        _ => format!("{name}.{}", kinds[0]),
    };
    std::thread::spawn(move || {
        let path = match file {
            File::Open | File::OpenScript | File::Addon | File::Import => dialog.pick_file(),
            File::Save | File::SaveScript | File::SaveOutput | File::Export => dialog.set_file_name(name).save_file(),
        };
        let _ = to.send_event(What::Chosen(file, path));
    });
}
