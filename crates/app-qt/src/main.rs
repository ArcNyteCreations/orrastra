// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra's window with Qt Quick (docs/DESIGN.md). Qt draws the panels and the node editor; the 3D view is our own
//! picture, on the same card. What it looks like is in `qml`, what it does in `app.rs`.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod glue;
mod graph;
mod keys;
mod lists;
mod pictures;
mod settings;
mod trouble;

use std::ptr::NonNull;
use std::sync::Arc;

use anyhow::{Result, bail};
use orrastra_gpu::Card;
use raw_window_handle::{RawDisplayHandle, WaylandDisplayHandle, WindowsDisplayHandle, XcbDisplayHandle};

use glue::ffi;

fn main() {
    std::panic::set_hook(Box::new(|what| {
        trouble::tell(&format!("Something in Orrastra broke.\n\n{what}"))
    }));
    if let Err(e) = run() {
        trouble::tell(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let system = ffi::begin();
    let did = open(&system);
    ffi::end();
    did?;
    pictures::why_broken().map_or(Ok(()), Err)
}

fn open(system: &str) -> Result<()> {
    // Only the kind of window system counts: the card asks Vulkan for what windows need there.
    let display = match system {
        "windows" => RawDisplayHandle::Windows(WindowsDisplayHandle::new()),
        "xcb" => RawDisplayHandle::Xcb(XcbDisplayHandle::new(None, 0)),
        "wayland" => RawDisplayHandle::Wayland(WaylandDisplayHandle::new(NonNull::dangling())),
        other => bail!("Orrastra can't open windows on {other}"),
    };
    let card = Arc::new(Card::open(Some(display))?);
    pictures::follow(&card)?;
    let raw = card.raw();
    let making = card.clone();
    let programs = std::thread::spawn(move || {
        if let Err(e) = pictures::prepare(&making) {
            pictures::broke(e);
        }
        app::wake();
    });
    let opened = ffi::show(&ffi::Device {
        instance: raw.instance,
        physical: raw.physical_device,
        device: raw.device,
        family: raw.queue_family,
    });
    app::close();
    let _ = programs.join(); // it has told of its trouble itself
    pictures::end();
    if !opened {
        bail!("Qt could not open the window");
    }
    if card.mistakes() > 0 {
        bail!("Vulkan's checker found {} mistakes", card.mistakes());
    }
    Ok(())
}
