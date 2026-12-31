// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory that a Python can look at too. It has a name nobody can guess, and is only this person's. Python opens it at once,
//! so it goes here as soon as the script asks for the next thing, or is over; what Python still looks at stays until it is done.

#[cfg(windows)]
pub use windows::Shared;

#[cfg(unix)]
pub use unix::Shared;

fn name() -> anyhow::Result<String> {
    let mut chance = [0; 16];
    getrandom::fill(&mut chance).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(format!("orrastra-data-{:032x}", u128::from_le_bytes(chance)))
}

/// A file, in memory where the system has such a place.
#[cfg(unix)]
mod unix {
    use std::fs::{File, OpenOptions};
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use anyhow::Result;

    pub struct Shared {
        file: File,
        path: PathBuf,
    }

    impl Shared {
        pub fn new(long: u64) -> Result<Shared> {
            let memory = Path::new("/dev/shm");
            // a small one can be full
            if free(memory).is_some_and(|free| free > long)
                && let Ok(shared) = Shared::new_in(memory, long)
            {
                return Ok(shared);
            }
            Shared::new_in(&std::env::temp_dir(), long)
        }

        fn new_in(folder: &Path, long: u64) -> Result<Shared> {
            clean(folder);
            let path = folder.join(super::name()?);
            let mut how = OpenOptions::new();
            let file = how.write(true).create_new(true).mode(0o600).open(&path)?;
            let shared = Shared { file, path };
            shared.file.set_len(long)?;
            Ok(shared)
        }

        /// How host.py finds it.
        pub fn name(&self) -> String {
            self.path.to_string_lossy().into_owned()
        }

        pub fn write(&self, bytes: &[u8], at: u64) -> Result<()> {
            Ok(self.file.write_all_at(bytes, at)?)
        }
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path); // whoever has it open keeps it
        }
    }

    /// Bytes there is room for, where the folder is there.
    fn free(folder: &Path) -> Option<u64> {
        let folder = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: all zeros is a value of this plain struct; the call writes only there, and the name ends with a zero.
        unsafe {
            let mut told: libc::statvfs = std::mem::zeroed();
            #[allow(clippy::unnecessary_cast)] // as wide as this on Linux, not on macOS
            (libc::statvfs(folder.as_ptr(), &mut told) == 0).then(|| told.f_bavail as u64 * told.f_frsize as u64)
        }
    }

    /// Takes away what an Orrastra that crashed days ago left.
    fn clean(folder: &Path) {
        let day = Duration::from_secs(24 * 60 * 60);
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let ours = file.file_name().to_string_lossy().starts_with("orrastra-data-");
            let old = || {
                let made = file.metadata().and_then(|m| m.modified()).ok()?;
                SystemTime::now().duration_since(made).ok()
            };
            if ours && old().is_some_and(|age| age > day) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// Memory with a name. There is no file, and Windows frees it with the last program that has it, also after a crash.
#[cfg(windows)]
mod windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use anyhow::{Context, Result, ensure};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Memory as memory;

    pub struct Shared {
        name: String,
        long: usize,
        view: memory::MEMORY_MAPPED_VIEW_ADDRESS,
        _memory: OwnedHandle,
    }

    // SAFETY: the memory belongs to the program and not to a thread, and only `write` touches it.
    unsafe impl Send for Shared {}
    // SAFETY: `write` says what its callers have to keep apart; nothing here reads.
    unsafe impl Sync for Shared {}

    impl Shared {
        pub fn new(long: u64) -> Result<Shared> {
            let name = format!("Local\\{}", super::name()?);
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: `wide` ends with a zero and lives through the call; the handle that comes back is new and only ours.
            let handle = unsafe {
                let page = memory::PAGE_READWRITE;
                let (high, low) = ((long >> 32) as u32, long as u32);
                let handle =
                    memory::CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), page, high, low, wide.as_ptr());
                (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle))
            };
            let handle = handle.ok_or_else(std::io::Error::last_os_error)?;
            // SAFETY: the handle is one of a mapping and open, and the view is as long as that.
            let view = unsafe { memory::MapViewOfFile(handle.as_raw_handle(), memory::FILE_MAP_WRITE, 0, 0, 0) };
            if view.Value.is_null() {
                return Err(std::io::Error::last_os_error()).context("The memory can't be used");
            }
            Ok(Shared {
                name,
                long: long as usize,
                view,
                _memory: handle,
            })
        }

        /// How host.py finds it.
        pub fn name(&self) -> String {
            self.name.clone()
        }

        /// No two threads write the same place: each has blocks of its own.
        pub fn write(&self, bytes: &[u8], at: u64) -> Result<()> {
            let at = at as usize;
            ensure!(at + bytes.len() <= self.long, "There is no room");
            // SAFETY: it ends within the view, which lives as long as `self`, and `bytes` is memory of our own beside it.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.view.Value.cast::<u8>().add(at), bytes.len());
            }
            Ok(())
        }
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            // SAFETY: the view is ours, and nobody can write to it any more.
            unsafe { memory::UnmapViewOfFile(self.view) };
        }
    }
}
