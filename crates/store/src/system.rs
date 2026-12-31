// SPDX-License-Identifier: GPL-3.0-or-later
//! What the PC has: its memory, and the room on a drive.

use std::path::Path;

/// The bytes of memory in this PC. 8 GB where it doesn't say.
pub fn memory() -> u64 {
    read_memory().unwrap_or(8 << 30)
}

/// Has the memory of a big block go back to the system when the block goes. Linux else keeps it for the next one, and what it
/// keeps comes on top of the budget: 300 MB beside 256 in our test. Windows gives it back by itself.
pub(crate) fn give_back() {
    #[cfg(target_os = "linux")]
    // SAFETY: it sets one number, and may be called at any time.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 << 10);
    }
}

/// The room on a drive.
#[derive(Clone, Copy, Debug)]
pub struct Drive {
    pub free: u64,
    pub all: u64,
}

#[cfg(unix)]
fn read_memory() -> Option<u64> {
    // SAFETY: it only reads two numbers of the system.
    let [pages, size] = [libc::_SC_PHYS_PAGES, libc::_SC_PAGESIZE].map(|of| unsafe { libc::sysconf(of) });
    Some(u64::try_from(pages).ok()? * u64::try_from(size).ok()?)
}

/// Of the drive this folder is on, which has to be there.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // the numbers have other sizes on other systems
pub fn drive(folder: &Path) -> Option<Drive> {
    use std::os::unix::ffi::OsStrExt;
    let folder = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut says = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `folder` ends in a 0 and lives longer than the call, which writes no more than one `statvfs`. All zeros are one too.
    let says = unsafe {
        if libc::statvfs(folder.as_ptr(), says.as_mut_ptr()) != 0 {
            return None;
        }
        says.assume_init()
    };
    let size = says.f_frsize as u64;
    Some(Drive {
        free: says.f_bavail as u64 * size,
        all: says.f_blocks as u64 * size,
    })
}

#[cfg(windows)]
fn read_memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut says = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: it writes into `says`, whose length it is told.
    (unsafe { GlobalMemoryStatusEx(&mut says) } != 0).then_some(says.ullTotalPhys)
}

/// Of the drive this folder is on, which has to be there.
#[cfg(windows)]
pub fn drive(folder: &Path) -> Option<Drive> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut all) = (0, 0);
    // SAFETY: `folder` ends in a 0, and the call writes one number to each of the two places. The third may be left out.
    let did = unsafe { GetDiskFreeSpaceExW(folder.as_ptr(), &mut free, &mut all, std::ptr::null_mut()) };
    (did != 0).then_some(Drive { free, all })
}
