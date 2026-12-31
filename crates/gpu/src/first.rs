// SPDX-License-Identifier: GPL-3.0-or-later

/// Lets this thread go before others when every core has work. For the few that draw or take input, and rest most of the time: with
/// the workers on all cores a picture would else wait for its turn, longer than it takes. The workers are not put behind other
/// programs instead: beside a busy one they would stand still.
pub fn go_first() {
    // Linux gives this only to those it trusts
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        // SAFETY: only for this thread, whose handle is always good. When Windows refuses, it is only slower.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
}
