// SPDX-License-Identifier: GPL-3.0-or-later
//! Tells the person why Orrastra can't go on.

#[cfg(windows)]
pub fn tell(why: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (why, title) = (wide(why), wide("Orrastra can't start"));
    // SAFETY: both texts end in 0 and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), why.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}

#[cfg(not(windows))]
pub fn tell(why: &str) {
    eprintln!("Orrastra can't start: {why}");
}
