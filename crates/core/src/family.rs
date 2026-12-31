// SPDX-License-Identifier: GPL-3.0-or-later
//! A program that goes together with everything it starts, and with us: also when Orrastra crashes.

use std::io;
use std::ops::{Deref, DerefMut};
use std::process::Child;

pub struct Whole {
    child: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle, // Windows ends what is in it when this closes, whatever closes it
}

impl Deref for Whole {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for Whole {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Whole {
    /// The program has to be the first of a process group of its own. When Orrastra goes without a word, it sees its input
    /// end and has to end the group itself.
    #[cfg(unix)]
    pub fn of(child: Child, _memory: u64, _alone: bool) -> io::Result<Whole> {
        Ok(Whole { child }) // it sets its own limit
    }

    /// `memory` is what all of it together may have, in bytes. 0 sets no limit. `alone`: it can start no other program, nor
    /// get at the clipboard, other windows or the settings of the desktop.
    #[cfg(windows)]
    pub fn of(mut child: Child, memory: u64, alone: bool) -> io::Result<Whole> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects as jobs;

        let limits = jobs::JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: jobs::JOBOBJECT_BASIC_LIMIT_INFORMATION {
                LimitFlags: jobs::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                    | if memory > 0 {
                        jobs::JOB_OBJECT_LIMIT_JOB_MEMORY
                    } else {
                        0
                    }
                    | if alone {
                        jobs::JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                    } else {
                        0
                    },
                ActiveProcessLimit: 1,
                ..Default::default()
            },
            JobMemoryLimit: memory as usize,
            ..Default::default()
        };
        let ui = jobs::JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: jobs::JOB_OBJECT_UILIMIT_DESKTOP
                | jobs::JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | jobs::JOB_OBJECT_UILIMIT_EXITWINDOWS
                | jobs::JOB_OBJECT_UILIMIT_GLOBALATOMS
                | jobs::JOB_OBJECT_UILIMIT_HANDLES
                | jobs::JOB_OBJECT_UILIMIT_READCLIPBOARD
                | jobs::JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                | jobs::JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        };
        // SAFETY: the handle is new and only ours, `limits` and `ui` are what their class of information asks for and their
        // sizes are given, and the child's handle is open as long as `child` is.
        let job = unsafe {
            let job = jobs::CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                None
            } else {
                let job = OwnedHandle::from_raw_handle(job);
                let set = jobs::SetInformationJobObject(
                    job.as_raw_handle(),
                    jobs::JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_val(&limits) as u32,
                );
                let shut = !alone
                    || jobs::SetInformationJobObject(
                        job.as_raw_handle(),
                        jobs::JobObjectBasicUIRestrictions,
                        (&raw const ui).cast(),
                        size_of_val(&ui) as u32,
                    ) != 0;
                let put =
                    set != 0 && shut && jobs::AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) != 0;
                put.then_some(job)
            }
        };
        match job {
            Some(job) => Ok(Whole { child, _job: job }),
            None => {
                let why = io::Error::last_os_error();
                let _ = child.kill();
                Err(why)
            }
        }
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: only sends a signal. The child has not been waited for unless it ended by itself, and its number names
        // its group as long as anything is in that.
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
