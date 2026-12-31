// SPDX-License-Identifier: GPL-3.0-or-later
//! The system's clipboard, for text and for objects of a scene. Another program can hold it for a while: then nothing is copied or pasted.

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

    /// Objects go as text here, and other programs see all of it. On Windows they get the names.
    pub fn write_objects(&mut self, piece: &str, _names: &str) {
        self.write(piece);
    }

    pub fn read_objects(&mut self) -> Option<String> {
        self.read()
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
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

    const TEXT: u32 = 13; // CF_UNICODETEXT

    /// The number the system gave our own format, the same in every Orrastra. 0 when it gave none.
    fn objects() -> u32 {
        let name: Vec<u16> = "Orrastra Objects\0".encode_utf16().collect();
        // SAFETY: the name ends with a zero.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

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

        /// What is there in this format, as numbers of its own size.
        fn get<T: Copy>(format: u32) -> Option<Vec<T>> {
            let _open = Open::new()?;
            // SAFETY: the clipboard is open, so the memory stays there. It is read only while it is locked, and only as far
            // as it goes.
            unsafe {
                let memory = GetClipboardData(format);
                if memory.is_null() {
                    return None; // nothing of that kind
                }
                let start = GlobalLock(memory).cast::<T>();
                if start.is_null() {
                    return None;
                }
                let all = std::slice::from_raw_parts(start, GlobalSize(memory) / size_of::<T>()).to_vec();
                GlobalUnlock(memory);
                Some(all)
            }
        }

        pub fn read(&mut self) -> Option<String> {
            let all = Self::get::<u16>(TEXT)?;
            let text = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
            Some(text.replace("\r\n", "\n"))
        }

        pub fn read_objects(&mut self) -> Option<String> {
            let ours = objects();
            let piece = (ours != 0).then(|| Self::get::<u8>(ours)).flatten();
            // the memory can be longer than what was put there
            let piece = piece.and_then(|all| String::from_utf8(all.split(|b| *b == 0).next()?.to_vec()).ok());
            piece.or_else(|| self.read())
        }

        pub fn write(&mut self, text: &str) {
            let Some(_open) = Open::new() else { return };
            // SAFETY: the clipboard is open.
            unsafe { EmptyClipboard() };
            Self::add_text(text);
        }

        /// The piece for an Orrastra, and the names for every other program.
        pub fn write_objects(&mut self, piece: &str, names: &str) {
            let piece: Vec<u8> = piece.bytes().chain([0]).collect();
            let ours = objects();
            let Some(_open) = Open::new() else { return };
            // SAFETY: the clipboard is open.
            unsafe { EmptyClipboard() };
            if ours != 0 {
                Self::add(ours, &piece);
            }
            Self::add_text(names);
        }

        fn add_text(text: &str) {
            let text: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
            Self::add(TEXT, &text);
        }

        /// Only while the clipboard is open.
        fn add<T: Copy>(format: u32, what: &[T]) {
            // SAFETY: the clipboard is open. The new memory is as long as what is copied into it, and is the system's once
            // it took it; otherwise it is freed here.
            unsafe {
                let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(what));
                if memory.is_null() {
                    return;
                }
                let start = GlobalLock(memory).cast::<T>();
                if !start.is_null() {
                    start.copy_from_nonoverlapping(what.as_ptr(), what.len());
                    GlobalUnlock(memory);
                    if !SetClipboardData(format, memory).is_null() {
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
        held.write_objects("{\"a\": \"箱\"}", "箱");
        assert_eq!(held.read().as_deref(), Some("箱"), "for other programs");
        assert_eq!(held.read_objects().as_deref(), Some("{\"a\": \"箱\"}"));
        held.write(&before.unwrap_or_default());
    }
}
