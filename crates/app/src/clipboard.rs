// SPDX-License-Identifier: GPL-3.0-or-later
//! The system's clipboard, for text. Another program can hold it for a while: then nothing is copied or pasted.

/// On Linux what was copied lives only as long as this does.
#[cfg(not(windows))]
pub struct Held(Option<arboard::Clipboard>);

#[cfg(not(windows))]
impl Held {
    pub fn new() -> Held {
        Held(None)
    }

    fn get(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.0.is_none() {
            self.0 = arboard::Clipboard::new().ok();
        }
        self.0.as_mut()
    }

    pub fn read(&mut self) -> Option<String> {
        self.get()?.get_text().ok()
    }

    pub fn write(&mut self, text: &str) {
        if let Some(clipboard) = self.get() {
            let _ = clipboard.set_text(text); // see above
        }
    }
}

#[cfg(windows)]
pub struct Held;

#[cfg(windows)]
mod windows {
    use std::ptr::null_mut;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

    const TEXT: u32 = 13; // CF_UNICODETEXT

    /// The clipboard is ours until this is dropped.
    struct Open;

    impl Open {
        fn new() -> Option<Open> {
            // Another program has it for a moment only, as a rule.
            for _ in 0..20 {
                // SAFETY: no window has to be named; it is closed again in `drop`.
                if unsafe { OpenClipboard(null_mut()) } != 0 {
                    return Some(Open);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: this thread opened it.
            unsafe { CloseClipboard() };
        }
    }

    impl super::Held {
        pub fn new() -> super::Held {
            super::Held
        }

        pub fn read(&mut self) -> Option<String> {
            let _open = Open::new()?;
            // SAFETY: the clipboard is open, so the memory stays there. It is read only while it is locked, and only as far
            // as it goes.
            unsafe {
                let memory = GetClipboardData(TEXT);
                if memory.is_null() {
                    return None; // no text
                }
                let start = GlobalLock(memory).cast::<u16>();
                if start.is_null() {
                    return None;
                }
                let all = std::slice::from_raw_parts(start, GlobalSize(memory) / 2);
                let text = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
                GlobalUnlock(memory);
                Some(text.replace("\r\n", "\n"))
            }
        }

        pub fn write(&mut self, text: &str) {
            let text: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
            let Some(_open) = Open::new() else { return };
            // SAFETY: the clipboard is open. The new memory is as long as what is copied into it, and is the system's once
            // it took it; otherwise it is freed here.
            unsafe {
                EmptyClipboard();
                let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
                if memory.is_null() {
                    return;
                }
                let start = GlobalLock(memory).cast::<u16>();
                if !start.is_null() {
                    start.copy_from_nonoverlapping(text.as_ptr(), text.len());
                    GlobalUnlock(memory);
                    if !SetClipboardData(TEXT, memory).is_null() {
                        return;
                    }
                }
                GlobalFree(memory);
            }
        }
    }

    /// It is our own code against the system's, and only here.
    #[test]
    fn what_is_copied_can_be_pasted() {
        let mut held = super::Held;
        let before = held.read();
        held.write("箱\nbox");
        assert_eq!(held.read().as_deref(), Some("箱\nbox"));
        held.write(&before.unwrap_or_default());
    }
}
