// SPDX-License-Identifier: GPL-3.0-or-later
//! The end of the program, once everything is saved.

/// Ends it here and now. To leave in the usual way runs what the driver left to be done at the end, while the picture engine's thread may
/// still make a program in there: the driver takes seconds for one and can't be told to stop. Closed right after it opened, Orrastra
/// crashed in about a third of all tries.
pub fn now(code: i32) -> ! {
    #[cfg(unix)]
    // SAFETY: nothing of this process is needed any more, and it is gone after this.
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    // SAFETY: as above. The handle is the one that always means this process.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code as u32);
    }
    #[cfg(windows)]
    std::process::exit(code); // it could not be ended so
}
