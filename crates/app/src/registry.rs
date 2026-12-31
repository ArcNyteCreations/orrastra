// SPDX-License-Identifier: GPL-3.0-or-later
//! Which program Windows opens scenes with. Only when the person asks for it, and only for whoever is signed in.

use anyhow::Result;

/// What Windows calls our kind of file.
#[cfg(windows)]
const KIND: &str = "Orrastra.Scene";

/// Has scenes opened with this Orrastra from now on, or no more. Gives what to tell the person.
#[cfg(windows)]
pub fn open_scenes_here(on: bool) -> Result<String> {
    let classes = r"Software\Classes";
    let opens = format!(r"{classes}\{KIND}\shell\open\command");
    let mine = format!("\"{}\" \"%1\"", std::env::current_exe()?.display());
    let ending = format!(r"{classes}\.orrastra");
    if on {
        windows::write(&format!(r"{classes}\{KIND}"), "Orrastra scene")?;
        windows::write(&opens, &mine)?;
        windows::write(&ending, KIND)?;
        windows::say_it_changed();
        return Ok("Double-clicking a scene opens it here now".into());
    }
    match windows::read(&opens) {
        // another Orrastra on this PC was given them: that is not ours to take away
        Some(other) if other != mine => Ok(format!("Another Orrastra opens scenes, and still does: {other}")),
        Some(_) => {
            windows::remove(&format!(r"{classes}\{KIND}"))?;
            if windows::read(&ending).as_deref() == Some(KIND) {
                windows::write(&ending, "")?;
            }
            windows::say_it_changed();
            Ok("Scenes don't open here any more when they are double-clicked".into())
        }
        None => Ok("Scenes were not opened with Orrastra before".into()),
    }
}

#[cfg(not(windows))]
pub fn open_scenes_here(_: bool) -> Result<String> {
    anyhow::bail!("this is only for Windows")
}

#[cfg(windows)]
mod windows {
    use std::ptr::{null, null_mut};

    use anyhow::{Result, ensure};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
    };
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn did(what: u32) -> Result<()> {
        let why = std::io::Error::from_raw_os_error(what as i32);
        ensure!(what == 0, "{why}");
        Ok(())
    }

    /// Sets the main text of a key, and makes the key when it is not there.
    pub fn write(key: &str, text: &str) -> Result<()> {
        let (key, text) = (wide(key), wide(text));
        let bytes = (text.len() * 2) as u32;
        // SAFETY: both texts end in 0 and outlive the call, and `bytes` is the length of the second.
        did(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                null(),
                REG_SZ,
                text.as_ptr().cast(),
                bytes,
            )
        })
    }

    pub fn read(key: &str) -> Option<String> {
        let key = wide(key);
        let mut text = vec![0u16; 4096];
        let mut bytes = (text.len() * 2) as u32;
        // SAFETY: the key ends in 0, and `bytes` says how much room `text` has. Both outlive the call.
        let failed = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                null(),
                RRF_RT_REG_SZ,
                null_mut(),
                text.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        let end = text.iter().position(|c| *c == 0)?;
        (failed == 0).then(|| String::from_utf16_lossy(&text[..end]))
    }

    pub fn remove(key: &str) -> Result<()> {
        let key = wide(key);
        // SAFETY: the text ends in 0 and outlives the call.
        did(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) })
    }

    /// So that the desktop shows it at once.
    pub fn say_it_changed() {
        // SAFETY: this message takes nothing, so both places are empty.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
    }
}

/// On GitHub's machines only: it changes what Windows does with a double click.
#[cfg(all(windows, test))]
#[test]
fn windows_opens_scenes_here_and_no_more() {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let ending = r"Software\Classes\.orrastra";
    open_scenes_here(true).unwrap();
    assert_eq!(windows::read(ending).as_deref(), Some(KIND));
    let opens = format!(r"Software\Classes\{KIND}\shell\open\command");
    assert!(windows::read(&opens).unwrap().ends_with("\"%1\""));
    windows::write(&opens, "another.exe").unwrap();
    assert!(open_scenes_here(false).unwrap().contains("another.exe"));
    open_scenes_here(true).unwrap();
    open_scenes_here(false).unwrap();
    assert_eq!(windows::read(&opens), None);
    assert_eq!(windows::read(ending).as_deref(), Some(""));
}
