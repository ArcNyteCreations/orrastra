// SPDX-License-Identifier: GPL-3.0-or-later
//! How `orrastra-mcp` reaches a window: a pipe on this PC that only the same user can open, with a new name and a new word to
//! say each time. A connection carries one request: a line in, lines with how far it is out, and the answer. Somebody who gives up just
//! goes away. One connection stands as long as the AI program runs, so the window knows it is there.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Map, Name, Value};

use crate::Desk;

/// Letters a request and an answer may have.
const ASKED: usize = 1 << 20;
const ANSWERED: u64 = 64 << 20;
/// Connections at once.
const MOST: usize = 32;
/// How long someone who connects may take to say what they want.
const HURRY: Duration = Duration::from_secs(5);
const BEAT: Duration = Duration::from_millis(250);

/// A window that AI programs can connect to.
#[derive(Clone, Debug)]
pub struct Window {
    /// The scene that is open in it.
    pub scene: Name,
    /// What every version of a scene in it begins with.
    pub mark: Name,
    address: Name,
    word: Name,
}

/// Open as long as this lives.
pub(super) struct Door {
    shut: Arc<AtomicBool>,
    address: String,
    paper: PathBuf,
}

impl Door {
    pub fn open(desk: Desk, folder: &Path) -> Result<Door> {
        fs::create_dir_all(folder)?;
        clear(folder);
        let (name, word) = (chance(), chance());
        let address = way::address(&name);
        let mut listener = way::Listener::open(&address).context("The way for AI programs can't be opened")?;
        let door = Door {
            shut: Arc::default(),
            address: address.clone(),
            paper: folder.join(format!("{name}.json")),
        };
        let paper = Value::Map(map([
            ("address", address.as_str().into()),
            ("word", word.as_str().into()),
        ]));
        way::new_file(&door.paper)?.write_all(paper.write_short().as_bytes())?;
        let (shut, many) = (door.shut.clone(), Arc::new(AtomicUsize::new(0)));
        std::thread::Builder::new().name("ai door".into()).spawn(move || {
            while let Ok(stream) = listener.next() {
                if shut.load(Ordering::Acquire) {
                    return;
                }
                if many.fetch_add(1, Ordering::AcqRel) >= MOST {
                    many.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let (desk, word, shut, many) = (desk.clone(), word.clone(), shut.clone(), many.clone());
                std::thread::spawn(move || {
                    let _ = serve(&desk, stream, &word, &shut); // whoever asked is gone, and nobody else waits for it
                    many.fetch_sub(1, Ordering::AcqRel);
                });
            }
        })?;
        Ok(door)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.shut.store(true, Ordering::Release);
        let _ = fs::remove_file(&self.paper);
        let _ = way::knock(&self.address); // the thread at the door looks up, and goes
        way::clear(&self.address);
    }
}

fn map<const N: usize>(all: [(&str, Value); N]) -> Map {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

fn chance() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("every system we run on has a source of chance");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn papers(folder: &Path) -> Vec<(PathBuf, Map)> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    let one = |path: PathBuf| {
        let mut text = String::new();
        fs::File::open(&path).ok()?.take(4096).read_to_string(&mut text).ok()?;
        match Value::read(&text) {
            Ok(Value::Map(paper)) if way::is_ours(paper.text("address")?) => Some((path, paper)),
            _ => None,
        }
    };
    files
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .take(1000)
        .filter_map(one)
        .collect()
}

/// Takes away what windows that broke left behind.
fn clear(folder: &Path) {
    for (path, paper) in papers(folder) {
        let address = paper.text("address").cloned().unwrap_or_default();
        if way::knock(&address).is_err() {
            let _ = fs::remove_file(path);
            way::clear(&address);
        }
    }
}

fn say(stream: &mut way::Stream, what: &str, said: Map) -> io::Result<()> {
    let mut line = Value::Map(map([(what, Value::Map(said))])).write_short();
    line.push('\n');
    stream.write_all(line.as_bytes())
}

/// The first line somebody sends. Whoever sends nothing, or no end, is not waited for.
fn first_line(stream: &mut way::Stream) -> Result<String> {
    let (until, mut line, mut part) = (Instant::now() + HURRY, vec![], [0; 4096]);
    while !line.ends_with(b"\n") {
        ensure!(line.len() <= ASKED, "too long");
        ensure!(way::has_more(stream, until)?, "too slow");
        let got = stream.read(&mut part)?;
        ensure!(got > 0, "gone");
        line.extend(&part[..got]);
    }
    Ok(String::from_utf8(line)?)
}

fn serve(desk: &Desk, mut stream: way::Stream, word: &str, shut: &AtomicBool) -> Result<()> {
    let line = first_line(&mut stream)?;
    let Value::Map(asked) = Value::read(&line)? else {
        bail!("no request");
    };
    ensure!(asked.text("word").is_some_and(|w| **w == *word), "a stranger");
    let agent: String = asked
        .text("agent")
        .into_iter()
        .flat_map(|a| a.chars())
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let agent = if agent.trim().is_empty() {
        "An AI program"
    } else {
        agent.trim()
    };
    let tool = asked.text("tool").cloned().unwrap_or_default();
    let args = asked.map("args").cloned().unwrap_or_default();
    let mut last = Instant::now();
    let mut there = true;
    let mut out = stream;
    let mut beat = |how: &Map| {
        there &= !shut.load(Ordering::Acquire);
        if there && last.elapsed() >= BEAT {
            last = Instant::now();
            there = say(&mut out, "beat", how.clone()).is_ok();
        }
        there
    };
    let ai = desk.ai();
    if *tool == *"here" {
        ai.came(agent, true);
        desk.wake();
        while beat(&Map::default()) {
            std::thread::sleep(Duration::from_millis(50));
        }
        ai.came(agent, false);
        desk.wake();
        return Ok(());
    }
    let answer = if *tool == *"hello" {
        map([
            ("scene", desk.now().name().as_str().into()),
            ("mark", ai.0.mark.as_str().into()),
        ])
    } else {
        ai.tool(desk, agent, &tool, &args, &mut beat)
    };
    say(&mut out, "answer", answer)?;
    way::all_read(&out);
    Ok(())
}

/// The windows that are open for AI programs, by what they wrote in this folder.
pub fn windows(folder: &Path) -> Vec<Window> {
    let one = |(_, paper): (PathBuf, Map)| {
        let mut window = Window {
            scene: "".into(),
            mark: "".into(),
            address: paper.text("address")?.clone(),
            word: paper.text("word")?.clone(),
        };
        let hello = ask(&window, "", "hello", Map::default(), &mut |_| true).ok()?;
        window.scene = hello.text("scene")?.clone();
        window.mark = hello.text("mark")?.clone();
        Some(window)
    };
    papers(folder).into_iter().filter_map(one).collect()
}

/// Has a window do something for an AI program. `heard` is told how far it is, and says whether to go on.
pub fn ask(window: &Window, agent: &str, tool: &str, args: Map, heard: &mut dyn FnMut(&Map) -> bool) -> Result<Map> {
    let gone = "This window was closed, or AI access was turned off in it";
    let mut stream = way::knock(&window.address).context(gone)?;
    let request = map([
        ("word", Value::Text(window.word.clone())),
        ("agent", agent.into()),
        ("tool", tool.into()),
        ("args", Value::Map(args)),
    ]);
    let mut line = Value::Map(request).write_short();
    ensure!(
        line.len() < ASKED,
        "That is too long. A script may have 200,000 letters at most"
    );
    line.push('\n');
    stream.write_all(line.as_bytes()).context(gone)?;
    let mut lines = BufReader::new(stream.take(ANSWERED));
    loop {
        let mut line = String::new();
        lines.read_line(&mut line).context(gone)?;
        ensure!(line.ends_with('\n'), gone);
        let Value::Map(said) = Value::read(&line)? else {
            bail!("The window says something that makes no sense");
        };
        if let Some(answer) = said.map("answer") {
            return Ok(answer.clone());
        }
        ensure!(heard(said.map("beat").unwrap_or(&Map::default())), "Given up");
        // what was heard doesn't count
        let left = lines.get_ref().limit();
        lines.get_mut().set_limit(left.max(ANSWERED / 2));
    }
}

/// Lets a window know that this AI program is there, until one of the two goes.
pub fn stay(window: &Window, agent: &str) {
    let _ = ask(window, agent, "here", Map::default(), &mut |_| true); // it ends with one of them going, which is no mistake
}

#[cfg(unix)]
mod way {
    use std::fs::File;
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::Instant;

    pub type Stream = UnixStream;

    pub struct Listener(UnixListener);

    /// A socket in a folder that only this user can enter.
    pub fn address(name: &str) -> String {
        let folder = std::env::temp_dir().join(format!("orrastra-{name}"));
        folder.join("ai").to_string_lossy().into_owned()
    }

    pub fn is_ours(address: &str) -> bool {
        let path = Path::new(address);
        let folder = path
            .parent()
            .and_then(|p| p.file_name())
            .unwrap_or_default()
            .to_string_lossy();
        path.is_absolute() && path.ends_with("ai") && folder.starts_with("orrastra-")
    }

    impl Listener {
        pub fn open(address: &str) -> io::Result<Listener> {
            let folder = Path::new(address).parent().unwrap_or(Path::new("/"));
            std::fs::DirBuilder::new().mode(0o700).create(folder)?; // fails when it is there already
            Ok(Listener(UnixListener::bind(address)?))
        }

        pub fn next(&mut self) -> io::Result<Stream> {
            Ok(self.0.accept()?.0)
        }
    }

    /// A new file that only this user can read.
    pub fn new_file(path: &Path) -> io::Result<File> {
        File::options().write(true).create_new(true).mode(0o600).open(path)
    }

    pub fn knock(address: &str) -> io::Result<Stream> {
        UnixStream::connect(address)
    }

    pub fn clear(address: &str) {
        let _ = std::fs::remove_file(address);
        let _ = Path::new(address).parent().map(std::fs::remove_dir); // only an empty one goes
    }

    pub fn has_more(stream: &Stream, until: Instant) -> io::Result<bool> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        stream.set_read_timeout(Some(left))?;
        stream.set_write_timeout(Some(super::HURRY))?;
        Ok(true)
    }

    pub fn all_read(_: &Stream) {} // what was written stays there to read
}

#[cfg(windows)]
mod way {
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::Storage::FileSystem::{
        CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers,
        PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    pub type Stream = File;

    const OURS: &str = r"\\.\pipe\orrastra-";

    pub struct Listener {
        name: Vec<u16>,
        rights: Vec<u16>,
        next: File,
    }

    pub fn address(name: &str) -> String {
        format!("{OURS}{name}")
    }

    /// Never a pipe of another computer.
    pub fn is_ours(address: &str) -> bool {
        address
            .strip_prefix(OURS)
            .is_some_and(|n| n.chars().all(|c| c.is_ascii_hexdigit()))
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Everything for this user, nothing for anybody else, written as Windows writes rights.
    fn only_me() -> io::Result<Vec<u16>> {
        let mut token: HANDLE = null_mut();
        // SAFETY: the handle of our own process is always good, and `token` is there to be filled.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was just opened, and nobody else has it.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut user = [0u64; 32]; // a TOKEN_USER with its SID, which has 68 bytes at most; u64 so that it lies right
        let mut long = 0;
        // SAFETY: `user` has the size that is given, and the token is open.
        let got = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                user.as_mut_ptr().cast(),
                size_of_val(&user) as u32,
                &mut long,
            )
        };
        if got == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut text = null_mut();
        // SAFETY: Windows filled `user` with a TOKEN_USER whose SID lies in the same memory. `text` becomes a text with a zero
        // at its end, which is read before it is given back.
        let sid = unsafe {
            let user = &*user.as_ptr().cast::<TOKEN_USER>();
            if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let long = (0..).take_while(|i| *text.add(*i) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, long));
            LocalFree(text.cast());
            sid
        };
        Ok(wide(&format!("D:P(A;;GA;;;{sid})")))
    }

    /// Makes a pipe or a file with these rights and no others, whatever the folder it is in allows.
    fn with(rights: &[u16], make: impl FnOnce(&SECURITY_ATTRIBUTES) -> HANDLE) -> io::Result<File> {
        let mut told = null_mut();
        // SAFETY: `rights` ends with a zero. What comes back is given back below.
        let read = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rights.as_ptr(),
                SDDL_REVISION_1,
                &mut told,
                null_mut(),
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: told,
            bInheritHandle: 0,
        };
        let made = make(&security);
        let why = io::Error::last_os_error();
        // SAFETY: Windows made it for us to give back, and nothing uses it any more.
        unsafe { LocalFree(told) };
        if made == INVALID_HANDLE_VALUE {
            return Err(why);
        }
        // SAFETY: it is new and only ours.
        Ok(unsafe { File::from_raw_handle(made) })
    }

    fn pipe(name: &[u16], rights: &[u16], first: bool) -> io::Result<File> {
        // SAFETY: `name` ends with a zero, and `security` with what it points to is there until the pipe is made.
        with(rights, |security| unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 },
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                1 << 16,
                1 << 16,
                0,
                security,
            )
        })
    }

    /// A new file that only this user can read.
    pub fn new_file(path: &Path) -> io::Result<File> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `name` ends with a zero, and `security` with what it points to is there until the file is made.
        with(&only_me()?, |security| unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                security,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        })
    }

    impl Listener {
        pub fn open(address: &str) -> io::Result<Listener> {
            let (name, rights) = (wide(address), only_me()?);
            let next = pipe(&name, &rights, true)?;
            Ok(Listener { name, rights, next })
        }

        pub fn next(&mut self) -> io::Result<Stream> {
            loop {
                // SAFETY: the pipe is open, and without an OVERLAPPED the call waits.
                let came = unsafe { ConnectNamedPipe(self.next.as_raw_handle(), null_mut()) } != 0
                    || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32);
                // the next one is there before this one is used, so the name is never free for others
                let one = std::mem::replace(&mut self.next, pipe(&self.name, &self.rights, false)?);
                if came {
                    return Ok(one);
                }
            }
        }
    }

    pub fn knock(address: &str) -> io::Result<Stream> {
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let mut how = std::fs::OpenOptions::new();
            how.read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION); // it can't act in our name
            match how.open(address) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                done => return done,
            }
        }
    }

    pub fn clear(_: &str) {} // a pipe goes with the program

    pub fn has_more(stream: &Stream, until: Instant) -> io::Result<bool> {
        while Instant::now() < until {
            let mut waits = 0;
            // SAFETY: the pipe is open, and only `waits` is asked for.
            let good = unsafe {
                PeekNamedPipe(
                    stream.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut waits,
                    null_mut(),
                )
            };
            if good == 0 {
                return Err(io::Error::last_os_error());
            }
            if waits > 0 {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(false)
    }

    /// Waits until the other side has it: closing a pipe throws away what was not read.
    pub fn all_read(stream: &Stream) {
        // SAFETY: the pipe is open.
        unsafe { FlushFileBuffers(stream.as_raw_handle()) };
    }
}
