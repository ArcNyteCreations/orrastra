// SPDX-License-Identifier: GPL-3.0-or-later
//! What the eyedropper sees: the screen under the mouse, in any window of any program.

#[cfg(not(windows))]
use orrastra_ui::Under;

/// Whether colors can be taken from the screen here. On Linux each desktop has its own way, and none is built.
pub const SEEN: bool = cfg!(windows);

/// As long as this is there, the buttons of the mouse are the eyedropper's, and no window gets them: a color can be taken from the
/// X of another program without closing it.
#[cfg(not(windows))]
pub struct Eyedropper;

#[cfg(not(windows))]
impl Eyedropper {
    pub fn new() -> Option<Eyedropper> {
        None
    }

    pub fn look(&self) -> Option<Under> {
        None
    }
}

#[cfg(windows)]
pub use windows::Eyedropper;

#[cfg(windows)]
mod windows {
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

    use orrastra_ui::Under;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CLR_INVALID, GetDC, GetPixel, ReleaseDC};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetCursorPos, HHOOK, MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
    };

    // Windows gives the hook no place for data of our own. There is one eyedropper at a time.
    static HELD: AtomicBool = AtomicBool::new(false);
    static LET_GO: AtomicBool = AtomicBool::new(false);
    static GIVEN_UP: AtomicBool = AtomicBool::new(false);
    /// Where it was let go. The mouse may be elsewhere at the next look.
    static PLACE: [AtomicI32; 2] = [AtomicI32::new(0), AtomicI32::new(0)];

    pub struct Eyedropper(HHOOK);

    /// Called for whatever the mouse does, anywhere, before a window hears of it.
    unsafe extern "system" fn takes(code: i32, what: WPARAM, more: LPARAM) -> LRESULT {
        if code >= 0 {
            match what as u32 {
                WM_LBUTTONDOWN => HELD.store(true, Relaxed),
                WM_LBUTTONUP if HELD.swap(false, Relaxed) => {
                    // SAFETY: for a mouse hook Windows gives one of these, which is there until we return.
                    let at = unsafe { (*(more as *const MSLLHOOKSTRUCT)).pt };
                    PLACE[0].store(at.x, Relaxed);
                    PLACE[1].store(at.y, Relaxed);
                    LET_GO.store(true, Relaxed);
                }
                WM_RBUTTONDOWN => {}
                WM_RBUTTONUP => GIVEN_UP.store(true, Relaxed),
                // SAFETY: handed on as it came.
                _ => return unsafe { CallNextHookEx(null_mut(), code, what, more) },
            }
            return 1; // no window gets it
        }
        // SAFETY: handed on as it came.
        unsafe { CallNextHookEx(null_mut(), code, what, more) }
    }

    impl Eyedropper {
        /// To be made on the window's thread: Windows calls the hook there.
        pub fn new() -> Option<Eyedropper> {
            for all in [&HELD, &LET_GO, &GIVEN_UP] {
                all.store(false, Relaxed);
            }
            // SAFETY: the function stays, and the hook is taken off in `drop`. One for all threads of this kind needs no module.
            let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(takes), null_mut(), 0) };
            (!hook.is_null()).then_some(Eyedropper(hook))
        }

        /// None where Windows shows nothing of the screen, as while it asks for a password.
        pub fn look(&self) -> Option<Under> {
            let let_go = LET_GO.swap(false, Relaxed);
            let mut at = POINT { x: 0, y: 0 };
            // SAFETY: it only writes the point. The screen's own drawing place is given back.
            let color = unsafe {
                if GetCursorPos(&mut at) == 0 {
                    return None;
                }
                if let_go {
                    at = POINT {
                        x: PLACE[0].load(Relaxed),
                        y: PLACE[1].load(Relaxed),
                    };
                }
                let screen = GetDC(null_mut());
                if screen.is_null() {
                    return None;
                }
                let color = GetPixel(screen, at.x, at.y);
                ReleaseDC(null_mut(), screen);
                color
            };
            let part = |k: u32| orrastra_ui::linear(f64::from(color >> (8 * k) & 255) / 255.0);
            (color != CLR_INVALID).then(|| Under {
                color: [0, 1, 2].map(part),
                held: HELD.load(Relaxed),
                let_go,
                given_up: GIVEN_UP.swap(false, Relaxed),
            })
        }
    }

    impl Drop for Eyedropper {
        fn drop(&mut self) {
            // SAFETY: it was made in `new` and is taken off once.
            unsafe { UnhookWindowsHookEx(self.0) };
        }
    }
}
