// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows shuts down, restarts for an update or signs the person out: what they did is on the disk before it goes on. winit doesn't
//! tell of it.

use std::time::Duration;

use orrastra_core::Desk;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_NCDESTROY, WM_QUERYENDSESSION};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Windows ends a program that takes longer than 5 seconds to answer.
const LONGEST: Duration = Duration::from_secs(4);
const OURS: usize = 1;

/// From the window's own thread.
pub fn watch(window: &Window, desk: &Desk) {
    let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    let desk = Box::into_raw(Box::new(desk.clone()));
    // SAFETY: the window is there, and this is its thread. `heard` frees the desk when the window goes; when Windows refuses, it is
    // freed here, and nobody else knows of it.
    unsafe {
        if SetWindowSubclass(handle.hwnd.get() as HWND, Some(heard), OURS, desk as usize) == 0 {
            drop(Box::from_raw(desk));
        }
    }
}

/// # Safety
/// Windows calls it, with the desk that `watch` handed over.
unsafe extern "system" fn heard(window: HWND, what: u32, w: WPARAM, l: LPARAM, _: usize, desk: usize) -> LRESULT {
    let desk = desk as *mut Desk;
    match what {
        WM_ENDSESSION if w == 0 => {} // it was called off
        // The window's thread waits here, which it never does otherwise: once it answers, Windows may end the program.
        // SAFETY: the desk lives until WM_NCDESTROY, the last message of a window.
        WM_QUERYENDSESSION | WM_ENDSESSION => drop(unsafe { &*desk }.flush(LONGEST)),
        // SAFETY: as above, and no message comes after this one.
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(window, Some(heard), OURS);
            drop(Box::from_raw(desk));
        },
        _ => {}
    }
    // SAFETY: handed on just as it came.
    unsafe { DefSubclassProc(window, what, w, l) }
}
