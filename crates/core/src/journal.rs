// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that is done to a scene goes to disk while it is done, on a thread of its own, so a crash or a power cut loses five
//! seconds at most, and mostly far less. The disk may take 2.4 seconds for each forcing then; a slower one loses more. The scene's
//! thread only hands over states, which cost nothing to keep. What lies on disk, and how it is read again, is in `sessions.rs`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use orrastra_nodes::with_tiles;
use orrastra_scene::{FORMAT, Map, Name, Stamp, Touched, Value};

use crate::desk::WholePick;
use crate::sessions::{self, Found, copy_text, line, way, without_long, write_parts, write_picked};
use crate::{State, Who, lock};

/// How long the end waits for the disk.
const ENDS: Duration = Duration::from_secs(10);
/// What is written goes from the system to the disk itself this often.
const SYNC: Duration = Duration::from_secs(1);
/// A drag, picking and looking around are written this often while they go on.
const DRAG: Duration = Duration::from_millis(700);
/// The same for a drag that writes more than [`MUCH`] each time. With what a busy disk holds up on top, 2.4 seconds at worst so far, it stays
/// within the five.
const BIG_DRAG: Duration = Duration::from_millis(2500);
const MUCH: u64 = 1 << 20;
/// A hand that holds still for so long may have let go.
const RESTS: Duration = Duration::from_millis(300);
/// The whole scene is written this often, and when the journal has grown longer than it, but not for less than [`LEAST`].
const COPY: Duration = Duration::from_secs(300);
const LEAST: u64 = 64 << 10;
/// When the disk refused something, it is asked again after this, and then after twice as long each time, up to [`AGAIN`]. Windows
/// often refuses for a moment only, while a virus scanner looks at a file that was just written.
const SOON: Duration = Duration::from_millis(20);
const AGAIN: Duration = Duration::from_secs(2);
/// What is refused for longer than this is not over in a moment.
const LASTS: Duration = Duration::from_secs(1);
/// A scene that was brought back and is still there after this did not end Orrastra.
const TRIED: Duration = Duration::from_secs(10);

/// How things stand after something was done.
pub(crate) struct Moment {
    pub state: Arc<State>,
    /// What was done, when the scene is another one now.
    pub step: Option<Done>,
    /// The version redo reaches last.
    pub tip: u64,
    /// Versions that can be asked for by other ways than undo: marks, and steps that were just dropped.
    pub marks: Vec<(Name, u64)>,
    pub spare: Option<u64>,
    /// How many steps can be undone, and the version that undo ends at.
    pub undo: usize,
    pub oldest: u64,
}

pub(crate) struct Done {
    pub before: Arc<State>,
    pub name: Name,
    pub who: Who,
    pub touched: Touched,
    /// The gesture it belongs to. The next step of the same gesture takes its place.
    pub drag: Option<u64>,
}

/// Where the state of another scene comes from.
pub(crate) enum Origin {
    /// Made or opened: a new session begins.
    New,
    /// Brought back: its session goes on. Versions in it are lower than here by the last number.
    Back(Box<Session>),
}

/// An open session, as far as its folder goes.
pub(crate) struct Session {
    folder: PathBuf,
    lock: File,
    /// Of the journals and copies in it, the last number used.
    last: u64,
    steps: HashMap<u64, (u64, u64)>, // each version: the one before it, and the journal it is in
    copies: Vec<(u64, u64)>,         // number and version
    first: u64,
    shift: u64,
}

impl Session {
    pub fn of(folder: PathBuf, lock: File, found: &Found, shift: u64) -> Session {
        let all = ["journal-", "copy-"].map(|kind| sessions::numbered(&folder, kind));
        Session {
            last: all.iter().flatten().max().copied().unwrap_or(0),
            steps: found.steps.iter().map(|(v, s)| (*v, (s.after, s.journal))).collect(),
            copies: all[1]
                .iter()
                .filter_map(|n| Some((*n, sessions::copy_version(&folder, *n)?)))
                .collect(),
            first: found.first,
            folder,
            lock,
            shift,
        }
    }
}

enum News {
    Scene(Origin, Moment, Option<Stamp>),
    Now(Moment, Option<Stamp>),
}

impl News {
    fn moment(&self) -> &Moment {
        match self {
            News::Scene(_, m, _) | News::Now(m, _) => m,
        }
    }

    /// Whether more of the same is likely to come at once: then only the newest is written, now and then.
    fn goes_on(&self) -> bool {
        match self {
            News::Scene(..) => false,
            News::Now(m, _) => m.step.as_ref().is_none_or(|s| s.drag.is_some()),
        }
    }

    /// Whether this one says all that `last` did.
    fn replaces(&self, last: &News) -> bool {
        let (News::Now(new, _), News::Now(old, _)) = (self, last) else {
            return false;
        };
        match (&new.step, &old.step) {
            (Some(new), Some(old)) => new.drag.is_some() && new.drag == old.drag,
            (None, None) => new.state.version == old.state.version, // picks belong to a version
            _ => false,
        }
    }
}

#[derive(Default)]
struct Line {
    news: VecDeque<(News, Instant)>,
    view: Option<Value>,
    /// A whole copy is done, or could not be: in which session, its number, version and size.
    copied: Vec<(PathBuf, Copied)>,
    /// The disk has what it was given, or refused: in which session, up to which journal.
    synced: Vec<(PathBuf, u64, io::Result<()>)>, // one from the scene before can come at the same time
    /// Everything has to be on the disk itself; whoever waits is told.
    flush: Vec<std::sync::mpsc::Sender<bool>>,
    /// Who waits until there is a whole copy.
    whole: Vec<std::sync::mpsc::Sender<()>>,
    /// Orrastra ends. Whether the person is done with the scene.
    over: Option<bool>,
}

type Shared = Arc<(Mutex<Line>, Condvar)>;

/// A whole copy: its number, its version and how many bytes it has.
type Copied = io::Result<(u64, u64, u64)>;

/// Hands to the thread that writes. Nothing here waits, but for [`Journal::flush`], [`Journal::whole`] and [`Journal::end`].
pub(crate) struct Journal {
    line: Shared,
    trouble: Arc<Mutex<Option<String>>>,
    folder: Arc<Mutex<Option<(u64, PathBuf)>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Journal {
    /// Sessions go into folders in `root`. `wake` is called when [`Journal::trouble`] changes.
    pub fn start(root: PathBuf, wake: impl Fn() + Send + 'static) -> Journal {
        let line = Shared::default();
        let (trouble, folder) = (Arc::default(), Arc::default());
        let mut writer = Writer {
            root,
            line: line.clone(),
            trouble: Arc::clone(&trouble),
            place: Arc::clone(&folder),
            wake: Box::new(wake),
            open: None,
            view: None,
            looked: None,
            spoke: None,
            again: None,
            copies: None,
        };
        let thread = std::thread::Builder::new()
            .name("journal".into())
            .spawn(move || writer.run())
            .expect("a thread can start");
        Journal {
            line,
            trouble,
            folder,
            thread: Mutex::new(Some(thread)),
        }
    }

    /// Another scene is open now.
    pub fn scene(&self, origin: Origin, moment: Moment, stamp: Option<Stamp>) {
        self.add(News::Scene(origin, moment, stamp));
    }

    /// Something was done. Gives back what need not be written any more, to be dropped where time doesn't matter.
    pub fn now(&self, moment: Moment, stamp: Option<Stamp>) -> Option<impl Send + 'static> {
        self.add(News::Now(moment, stamp))
    }

    fn add(&self, news: News) -> Option<News> {
        let mut line = lock(&self.line.0);
        let old = line.news.pop_back_if(|(last, _)| news.replaces(last));
        line.news.push_back((news, Instant::now()));
        drop(line);
        self.line.1.notify_one();
        old.map(|(news, _)| news)
    }

    /// Where the window looks.
    pub fn view(&self, view: Value) {
        lock(&self.line.0).view = Some(view);
        self.line.1.notify_one();
    }

    /// Why nothing can be written, while that is so.
    pub fn trouble(&self) -> Option<String> {
        lock(&self.trouble).clone()
    }

    /// The folder of the session that is open.
    pub fn folder(&self) -> Option<PathBuf> {
        lock(&self.folder).as_ref().map(|(_, folder)| folder.clone())
    }

    /// The same for this opened scene. None until the journal has begun with it.
    pub fn folder_of(&self, opened: u64) -> Option<PathBuf> {
        lock(&self.folder)
            .as_ref()
            .filter(|(of, _)| *of == opened)
            .map(|(_, folder)| folder.clone())
    }

    /// Waits until everything so far is on the disk itself, but no longer than this. False when it is not.
    pub fn flush(&self, longest: Duration) -> bool {
        let (done, told) = std::sync::mpsc::channel();
        lock(&self.line.0).flush.push(done);
        self.line.1.notify_one();
        told.recv_timeout(longest).unwrap_or(false)
    }

    /// Waits until the scene can be saved: until there is a whole copy the journal starts from. No longer than
    /// for the end.
    pub fn whole(&self) {
        let (done, told) = std::sync::mpsc::channel();
        lock(&self.line.0).whole.push(done);
        self.line.1.notify_one();
        let _ = told.recv_timeout(ENDS);
    }

    /// Writes what is left and ends. `done` says that the person needs none of it any more; otherwise the next start offers it.
    /// False when the disk doesn't answer in time, such as that of a lost share: then Orrastra ends without it.
    pub fn end(&self, done: bool) -> bool {
        lock(&self.line.0).over = Some(done);
        self.line.1.notify_one();
        let Some(thread) = lock(&self.thread).take() else {
            return true;
        };
        let began = Instant::now();
        while !thread.is_finished() {
            if began.elapsed() > ENDS {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

/// The session that is written to.
struct Open {
    session: Session,
    number: u64,
    file: Arc<File>,
    /// Journals before it that may not be on the disk itself yet.
    before: Vec<Arc<File>>,
    /// How much of the journal is whole, and whether something half written may follow.
    good: u64,
    torn: bool,
    /// Since when something is with the system and not on the disk itself.
    waits: bool,
    synced: Option<Instant>,
    /// When that ended the last time, if it took longer than [`SYNC`].
    was_slow: Option<Instant>,
    /// Up to which journal that is being done.
    syncing: Option<u64>,
    /// The version the disk has when that is done.
    forced: u64,
    /// What nobody needs any more can go once this journal is on the disk.
    drops: Option<u64>,
    /// What the journal says now.
    state: Arc<State>,
    tip: u64,
    marks: Vec<(Name, u64)>,
    spare: Option<u64>,
    oldest: u64,
    undo: usize,
    stamp: Option<Stamp>,
    /// Something was done in it.
    changed: bool,
    /// Since the last whole copy: how long, how much, and how big that copy was. `copying` while a new one is made.
    since: Instant,
    written: u64,
    copy: u64,
    copying: bool,
    /// One is needed now, or as soon as five minutes are over.
    fresh: bool,
    dirty: bool,
    /// Taken away once it is sure that this scene doesn't end Orrastra.
    tried: Option<Instant>,
    /// How much the last entry of a drag took.
    much: u64,
}

/// What the disk does not take.
struct Refused {
    why: String,
    since: Instant,
    next: Instant,
    wait: Duration,
}

impl Refused {
    /// Once more, or for the first time.
    fn again(last: Option<Refused>, why: &io::Error) -> Refused {
        let now = Instant::now();
        let (since, wait) = last.map_or((now, SOON), |r| (r.since, (r.wait * 2).min(AGAIN)));
        Refused {
            why: why.to_string(),
            since,
            next: now + wait,
            wait,
        }
    }

    fn lasts(&self) -> bool {
        self.since.elapsed() > LASTS
    }
}

struct Writer {
    root: PathBuf,
    line: Shared,
    trouble: Arc<Mutex<Option<String>>>,
    place: Arc<Mutex<Option<(u64, PathBuf)>>>,
    wake: Box<dyn Fn() + Send>,
    open: Option<Open>,
    view: Option<Value>, // that the journal has
    looked: Option<Instant>,
    /// When the last entry of a drag was written, or of picking.
    spoke: Option<Instant>,
    /// It takes no more lines: they stay in line until it does.
    again: Option<Refused>,
    /// It takes no whole copy, or lost what it had. What is done meanwhile is still written.
    copies: Option<Refused>,
}

impl Writer {
    fn run(&mut self) {
        let shared = self.line.clone();
        let mut line = lock(&shared.0);
        loop {
            let now = Instant::now();
            let over = line.over.is_some();
            let hurry = over || !line.flush.is_empty();
            let eager = hurry || !line.whole.is_empty();
            let mut next: Option<Instant> = None;
            let mut wait_for = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));

            if let Some(copied) = line.copied.pop() {
                drop(line);
                self.copied(copied);
                line = self.tell(&shared);
                continue;
            }
            if let Some((folder, number, did)) = line.synced.pop() {
                drop(line);
                let open = self.open.as_mut().filter(|o| o.session.folder == folder);
                if let Some(Err(e)) = open.map(|open| open.synced(number, did)) {
                    self.copies = Some(Refused::again(self.copies.take(), &e));
                }
                line = self.tell(&shared);
                continue;
            }
            // while the disk refuses, everything stays in line, but for one try when someone asks and before the end
            let at_once = |r: &Refused| !line.flush.is_empty() || over && r.lasts();
            if let Some(next) = self
                .again
                .as_ref()
                .filter(|r| r.next > now && !at_once(r))
                .map(|r| r.next)
            {
                line = wait(&shared, line, Some(next));
                continue;
            }
            if let Some((news, since)) = line.news.front() {
                // On a slow disk a drag goes with each forcing, or it would wait for the whole of the next. Once for each: more of it can
                // come while it is written.
                let with_it = self.open.as_ref().is_some_and(|o| {
                    o.syncing.is_none() && o.was_slow.is_some_and(|ended| self.spoke.is_none_or(|s| s < ended))
                });
                let due = if eager || with_it || line.news.len() > 1 || !news.goes_on() {
                    now
                } else {
                    let much = self.open.as_ref().is_some_and(|o| o.much > MUCH) && news.moment().step.is_some();
                    let pace = if much { BIG_DRAG } else { DRAG };
                    self.spoke.map_or(now, |last| (last + pace).min(*since + RESTS))
                };
                if due <= now {
                    let (news, since) = line.news.pop_front().expect("just seen");
                    drop(line);
                    let went_on = news.goes_on();
                    let did = self.write(&news);
                    if went_on && did.is_ok() {
                        self.spoke = Some(Instant::now());
                    }
                    let failed = did.is_err();
                    line = self.wrote(&shared, did);
                    if failed {
                        // it stays the first, unless a newer one of the same drag came meanwhile
                        if line.news.front().is_none_or(|(newer, _)| !newer.replaces(&news)) {
                            line.news.push_front((news, since));
                        }
                        if line.over.is_some() && self.again.as_ref().is_some_and(Refused::lasts) {
                            break;
                        }
                    }
                    continue;
                }
                wait_for(due);
            }
            if let Some(view) = line.view.clone().filter(|v| self.view.as_ref() != Some(v))
                && self.open.as_ref().is_some_and(|o| o.changed)
            {
                let due = self.looked.map_or(now, |t| t + DRAG);
                if hurry || due <= now {
                    drop(line);
                    let did = self.look(view);
                    line = self.wrote(&shared, did);
                    if self.again.is_none() || line.over.is_none() {
                        continue;
                    }
                } else {
                    wait_for(due);
                }
            }
            // also with nothing changed yet: what is changed while it is saved needs that copy too
            let bare = |o: &Open| o.session.copies.is_empty();
            let mut refused = self.again.iter().chain(&self.copies);
            if refused.any(Refused::lasts) || !self.open.as_ref().is_some_and(bare) {
                line.whole.clear(); // who waits hears that
            }
            if let Some(open) = self.open.as_mut().filter(|o| o.waits && o.syncing.is_none()) {
                let due = open.synced.map_or(now, |t| t + SYNC);
                if hurry || due <= now {
                    open.sync(&shared);
                } else {
                    wait_for(due);
                }
            }
            if let Some(open) = &mut self.open {
                if open.tried.is_some_and(|t| now >= t + TRIED) {
                    open.tried = None;
                    let _ = fs::remove_file(open.session.folder.join("tried"));
                }
                open.tried.iter().for_each(|t| wait_for(*t + TRIED));
                let grown = open.written > open.copy.max(LEAST);
                let long = open.dirty && now >= open.since + COPY;
                let takes = self.again.is_none() && self.copies.is_none();
                let bare = hurry && line.over != Some(true) && open.is_bare() && takes;
                let next = self.copies.as_ref().map(|r| r.next).filter(|next| *next > now);
                next.iter().for_each(|next| wait_for(*next));
                if !open.copying && next.is_none() && (bare || !over && (grown || long || open.fresh)) {
                    drop(line);
                    self.make_copy();
                    line = lock(&shared.0);
                    continue;
                }
                if bare {
                    line = wait(&shared, line, None); // until that copy is whole
                    continue;
                }
                if !open.copying && open.dirty {
                    wait_for(open.since + COPY);
                }
            }
            if hurry && self.open.as_ref().is_some_and(|o| o.syncing.is_some()) {
                line = wait(&shared, line, None); // the disk is at it
                continue;
            }
            line.flush
                .drain(..)
                .for_each(|f| f.send(self.again.is_none() && self.copies.is_none()).unwrap_or(()));
            if over {
                break;
            }
            line = wait(&shared, line, next);
        }
        let done = line.over.unwrap_or(false);
        drop(line);
        self.leave(done);
    }

    /// Remembers whether the disk takes the lines it is given.
    fn wrote<'a>(&mut self, shared: &'a Shared, did: io::Result<()>) -> MutexGuard<'a, Line> {
        self.again = did.err().map(|e| Refused::again(self.again.take(), &e));
        self.tell(shared)
    }

    /// Lets the person and those who wait know what the disk does not take.
    fn tell<'a>(&self, shared: &'a Shared) -> MutexGuard<'a, Line> {
        let refused = self.again.as_ref().or(self.copies.as_ref());
        let text = refused.map(|r| r.why.clone());
        let mut trouble = lock(&self.trouble);
        if *trouble != text {
            *trouble = text;
            drop(trouble);
            (self.wake)();
        } else {
            drop(trouble);
        }
        let mut line = lock(&shared.0);
        if refused.is_some() {
            line.flush.drain(..).for_each(|f| f.send(false).unwrap_or(()));
        }
        line
    }

    fn write(&mut self, news: &News) -> io::Result<()> {
        match news {
            News::Now(moment, stamp) => {
                let Some(open) = &mut self.open else {
                    return self.begin(&Origin::New, moment, stamp); // the disk had refused it so far
                };
                if !open.session.folder.is_dir() {
                    self.open = None; // someone deleted it
                    return self.begin(&Origin::New, moment, stamp);
                }
                open.step_aside(self.view.as_ref());
                open.now(moment, stamp)
            }
            News::Scene(origin, moment, stamp) => {
                self.leave(true);
                self.begin(origin, moment, stamp)
            }
        }
    }

    /// The scene of this session is no longer open.
    fn leave(&mut self, done: bool) {
        let Some(open) = self.open.take() else { return };
        *lock(&self.place) = None;
        let folder = open.session.folder.clone();
        if !done {
            return; // the lock goes, and the next start finds it
        }
        let _ = fs::remove_file(folder.join("tried"));
        let (changed, copying) = (open.changed, open.copying);
        if changed {
            let _ = File::create(folder.join("closed"));
        }
        drop(open);
        if !changed && !copying {
            let _ = fs::remove_dir_all(folder); // otherwise the next start does it
        }
    }

    fn begin(&mut self, origin: &Origin, moment: &Moment, stamp: &Option<Stamp>) -> io::Result<()> {
        let session = match origin {
            Origin::Back(session) => Session {
                folder: session.folder.clone(),
                lock: session.lock.try_clone()?,
                last: session.last,
                steps: session.steps.clone(),
                copies: session.copies.clone(),
                first: session.first,
                shift: session.shift,
            },
            Origin::New => {
                let (folder, lock) = new_folder(&self.root)?;
                Session {
                    folder,
                    lock,
                    last: 0,
                    steps: HashMap::new(),
                    copies: vec![],
                    first: moment.state.version,
                    shift: 0,
                }
            }
        };
        let back = matches!(origin, Origin::Back(_));
        let (number, state) = (session.last + 1, moment.state.clone());
        let folder = session.folder.clone();
        let mut open = Open {
            number,
            file: Arc::new(
                File::options()
                    .write(true) // Windows cuts no file off that is open for adding only
                    .create(true)
                    .truncate(true) // there is one only when starting it failed before
                    .open(folder.join(format!("journal-{number}")))?,
            ),
            before: vec![],
            good: 0,
            torn: false,
            waits: false,
            synced: None,
            was_slow: None,
            syncing: None,
            forced: 0,
            drops: None,
            state,
            tip: moment.tip,
            marks: moment.marks.clone(),
            spare: moment.spare,
            oldest: moment.oldest,
            undo: moment.undo,
            stamp: stamp.clone(),
            changed: back || moment.step.is_some(),
            dirty: false,
            since: Instant::now(),
            written: 0,
            copy: 0,
            copying: false,
            fresh: true,
            tried: back.then(Instant::now),
            much: 0,
            session,
        };
        open.session.last = number;
        // someone may have written to the file since it was read
        let still = || {
            let file = open.state.file.as_ref().zip(open.stamp.as_ref());
            file.is_some_and(|(file, stamp)| stamp.still(file).unwrap_or(false))
        };
        if open.session.copies.is_empty() && !(open.is_from_file() && still()) {
            // So that there is something to start from at once, without waiting for the disk itself. The first whole copy follows
            // now, and takes its name and place.
            let text = copy_text(
                &open.state.scene,
                open.own(open.state.version),
                &open.state.whole_pick(),
            );
            let path = folder.join(format!("copy-{}", number + 1));
            fs::write(path.with_extension("part"), text)?;
            fs::rename(path.with_extension("part"), path)?;
        }
        let header = open.header(self.view.as_ref());
        open.put(header)?;
        if back {
            let _ = fs::remove_file(folder.join("closed"));
        }
        *lock(&self.place) = Some((moment.state.opened, folder));
        (self.open, self.copies) = (Some(open), None);
        (self.wake)();
        Ok(())
    }

    fn look(&mut self, view: Value) -> io::Result<()> {
        let Some(open) = &mut self.open else { return Ok(()) };
        self.looked = Some(Instant::now());
        open.step_aside(self.view.as_ref());
        open.put([("view".into(), view.clone())].into_iter().collect())?;
        self.view = Some(view);
        Ok(())
    }

    /// Has the whole scene written by a thread of its own, as the journal has it now.
    fn make_copy(&mut self) {
        let Some(open) = &mut self.open else { return };
        (open.copying, open.fresh) = (true, false);
        (open.since, open.written, open.dirty) = (Instant::now(), 0, false);
        open.session.last += 1;
        let (number, state, line) = (open.session.last, open.state.clone(), self.line.clone());
        let (folder, version) = (open.session.folder.clone(), open.own(state.version));
        std::thread::spawn(move || {
            pretend_slow(50, Instant::now());
            let write = || {
                // with what strokes left: after a crash only those since then are played
                let text = copy_text(&with_tiles(&state.scene), version, &state.whole_pick());
                write_whole(&folder.join(format!("copy-{number}")), text.as_bytes())?;
                Ok((number, version, text.len() as u64))
            };
            let did = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write));
            let did = did.unwrap_or_else(|_| Err(io::Error::other("Something in Orrastra broke")));
            lock(&line.0).copied.push((folder, did));
            line.1.notify_one();
        });
    }

    /// A copy is whole on the disk. From here on a new journal, and what nobody needs any more goes.
    fn copied(&mut self, (folder, did): (PathBuf, Copied)) {
        let Some(open) = self.open.as_mut().filter(|o| o.session.folder == folder) else {
            return;
        };
        open.copying = false;
        let did = did.and_then(|copy| open.go_on_from(copy, self.view.as_ref()));
        open.fresh |= did.is_err();
        self.copies = did.err().map(|e| Refused::again(self.copies.take(), &e));
    }
}

impl Open {
    /// Begins the journal that follows a whole copy. When that fails, the one before goes on.
    fn go_on_from(&mut self, (number, version, bytes): (u64, u64, u64), view: Option<&Value>) -> io::Result<()> {
        self.copy = bytes;
        self.session.copies.push((number, version));
        self.next_journal(view)?;
        self.drops = Some(self.number);
        Ok(())
    }

    /// Windows lets nobody write to a file while it is being forced to the disk, and that takes seconds when the disk is busy. What is
    /// done meanwhile goes into a journal of its own.
    fn step_aside(&mut self, view: Option<&Value>) {
        if self.syncing == Some(self.number) {
            let _ = self.next_journal(view); // the one that is there does it too, only later
        }
    }

    /// Goes on in a new journal, which says first how things stand.
    fn next_journal(&mut self, view: Option<&Value>) -> io::Result<()> {
        if self.torn {
            self.file.set_len(self.good)?;
        }
        let next = self.session.last + 1;
        let path = self.session.folder.join(format!("journal-{next}"));
        let text = line(self.header(view));
        // Not forced to the disk here: that can take long, and what is done meanwhile has to be written. Until it is, the old
        // journals stay.
        let fresh = path.with_extension("part");
        let mut file = File::create(&fresh)?;
        file.write_all(text.as_bytes())?;
        fs::rename(&fresh, &path)?; // the last thing that can fail: once it is there, it is the one that counts
        let old = std::mem::replace(&mut self.file, Arc::new(file));
        self.before.push(old);
        (self.number, self.session.last) = (next, next);
        (self.good, self.torn) = (text.len() as u64, false);
        self.written += text.len() as u64;
        self.waits = true;
        Ok(())
    }

    /// How the session numbers this version.
    fn own(&self, version: u64) -> u64 {
        version.saturating_sub(self.session.shift)
    }

    /// Whether nothing whole is on the disk yet that the journal could start from.
    fn is_bare(&self) -> bool {
        self.changed && self.session.copies.is_empty() && !self.is_from_file()
    }

    /// Whether the file on disk is the scene as this session began with it.
    fn is_from_file(&self) -> bool {
        self.stamp.is_some() && self.own(self.state.saved) == self.session.first
    }

    fn status(&self) -> Vec<(&'static str, Value)> {
        let number = |n: u64| Value::Int(n as i64);
        vec![
            ("at", number(self.own(self.state.version))),
            ("tip", number(self.own(self.tip))),
            ("undo", number(self.undo as u64)),
            ("objects", number(self.state.scene.objects().len() as u64)),
        ]
    }

    fn on_disk(&self) -> Vec<(&'static str, Value)> {
        let path = |p: &Option<PathBuf>| p.as_ref().map_or(Value::Null, |p| (&*p.to_string_lossy()).into());
        vec![
            ("saved", Value::Int(self.own(self.state.saved) as i64)),
            ("file", path(&self.state.file)),
            ("beside", path(&self.state.beside)),
            ("older", self.state.older.into()),
            ("files", self.state.scene.top("files").cloned().unwrap_or(Value::Null)),
            ("stamp", self.stamp.as_ref().map_or(Value::Null, Stamp::write)),
        ]
    }

    fn marked(&self) -> Value {
        let all = self
            .marks
            .iter()
            .map(|(name, v)| (name.clone(), Value::Int(self.own(*v) as i64)));
        Value::Map(all.collect())
    }

    /// The first line of a journal says how things stand, so the ones before it can go.
    fn header(&self, view: Option<&Value>) -> Map {
        let mut all = vec![
            ("format", Value::Int(FORMAT)),
            ("first", Value::Int(self.session.first as i64)),
            ("changed", self.changed.into()),
            ("marks", self.marked()),
            ("picked", write_picked(&self.state.whole_pick())),
            ("parts", write_parts(&self.state.parts)),
        ];
        all.extend(self.status());
        all.extend(self.on_disk());
        all.extend(view.map(|v| ("view", v.clone())));
        entry(all)
    }

    fn now(&mut self, moment: &Moment, stamp: &Option<Stamp>) -> io::Result<()> {
        let old = std::mem::replace(&mut self.state, moment.state.clone());
        let before = (old.clone(), self.tip, self.undo, self.oldest, self.changed);
        let on_side = (self.stamp.clone(), self.marks.clone());
        (self.tip, self.undo, self.oldest) = (moment.tip, moment.undo, moment.oldest);
        self.spare = moment.spare;
        let did = self.write(&old, before.1, moment, stamp);
        if did.is_err() {
            // as the journal has it, so the next try finds the same to say
            (self.state, self.tip, self.undo, self.oldest, self.changed) = before;
            (self.stamp, self.marks) = on_side;
        }
        did
    }

    fn write(&mut self, old: &State, tip: u64, moment: &Moment, stamp: &Option<Stamp>) -> io::Result<()> {
        let state = &moment.state;
        let mut all = vec![];
        let picked: Option<WholePick>;
        if let Some(step) = &moment.step {
            let change = step.before.scene.change_to(&state.scene, step.touched.clone());
            let Value::Map(change) = self.without_long(&Value::Map(change))? else {
                unreachable!("a map stays one")
            };
            let (version, after) = (self.own(state.version), self.own(step.before.version));
            all.extend([
                ("step", Value::Int(version as i64)),
                ("after", Value::Int(after as i64)),
                ("name", Value::Text(step.name.clone())),
                ("who", step.who.word().into()),
                ("change", Value::Map(change)),
            ]);
            self.changed = true;
            self.session.steps.insert(version, (after, self.number));
            all.extend(self.status().into_iter().filter(|(n, _)| *n != "at" && *n != "tip"));
            picked = Some(state.whole_pick());
        } else {
            if old.version != state.version || tip != moment.tip {
                all.extend(self.status());
            }
            picked = (old.whole_pick() != state.whole_pick() || !all.is_empty()).then(|| state.whole_pick());
        }
        all.extend(picked.map(|p| ("picked", write_picked(&p))));
        if !Arc::ptr_eq(&old.parts, &state.parts) && old.parts != state.parts {
            all.push(("parts", write_parts(&state.parts)));
        }
        if (&old.file, old.saved) != (&state.file, state.saved) || self.stamp != *stamp {
            self.stamp.clone_from(stamp);
            all.extend(self.on_disk());
        }
        if self.marks != moment.marks {
            self.marks.clone_from(&moment.marks);
            all.push(("marks", self.marked()));
        }
        if all.is_empty() {
            return Ok(());
        }
        self.dirty |= old.version != state.version;
        let bytes = self.good;
        self.put(entry(all))?;
        if moment.step.is_some() {
            self.much = self.good - bytes;
        }
        Ok(())
    }

    /// Long texts go into files of their own, which are on the disk before the line that names them.
    fn without_long(&self, value: &Value) -> io::Result<Value> {
        let folder = self.session.folder.join("big");
        without_long(value, &mut |sum, text| {
            let path = folder.join(sum);
            if path.exists() {
                return Ok(());
            }
            fs::create_dir_all(&folder)?;
            write_whole(&path, text.as_bytes())
        })
    }

    /// Adds a line, whole or not at all.
    fn put(&mut self, what: Map) -> io::Result<()> {
        let mut file = &*self.file;
        if self.torn {
            file.set_len(self.good)?;
            file.seek(SeekFrom::Start(self.good))?;
        }
        let text = line(what);
        self.torn = true;
        file.write_all(text.as_bytes())?;
        self.torn = false;
        self.good += text.len() as u64;
        self.written += text.len() as u64;
        self.waits = true;
        Ok(())
    }

    /// Has everything so far forced to the disk, by a thread of its own: a busy disk takes seconds for that.
    fn sync(&mut self, shared: &Shared) {
        self.synced = Some(Instant::now());
        (self.waits, self.syncing) = (false, Some(self.number));
        self.forced = self.own(self.state.version);
        let mut files = std::mem::take(&mut self.before);
        files.push(self.file.clone());
        let (folder, number, shared) = (self.session.folder.clone(), self.number, shared.clone());
        std::thread::spawn(move || {
            let began = Instant::now();
            let did = files
                .iter()
                .try_for_each(|f| f.sync_data())
                .and_then(|()| settle(&folder));
            pretend_slow(20, began);
            lock(&shared.0).synced.push((folder, number, did));
            shared.1.notify_one();
        });
    }

    fn synced(&mut self, number: u64, did: io::Result<()>) -> io::Result<()> {
        self.syncing = None;
        self.was_slow = self
            .synced
            .filter(|began| began.elapsed() > SYNC)
            .map(|_| Instant::now());
        #[cfg(test)]
        lock(&sessions::tests::FORCED).push((Instant::now(), self.forced));
        if did.is_err() {
            self.fresh = true; // nobody knows what the disk has now, so it gets all of it again
        } else if self.drops.take_if(|d| *d <= number).is_some() {
            self.drop_old(number);
            #[cfg(test)]
            sessions::tests::without_what_came_after(&self.session.folder, number, self.forced);
        }
        did
    }

    /// Deletes journals and copies that no version anyone can still ask for hangs on. The last two copies stay: when one is
    /// damaged, the other and the journals between them give the same. What comes after the journal `forced` may not be on the disk yet,
    /// so what the disk has must be enough without it.
    fn drop_old(&mut self, forced: u64) {
        let keep = self
            .session
            .copies
            .split_off(self.session.copies.len().saturating_sub(2));
        let old = std::mem::replace(&mut self.session.copies, keep);
        let folder = &self.session.folder;
        old.iter()
            .for_each(|(n, _)| drop(fs::remove_file(folder.join(format!("copy-{n}")))));

        let steps = &self.session.steps;
        let at = self.own(self.state.version);
        let marks = self.marks.iter().map(|(_, v)| *v).chain(self.spare);
        let ends = marks.chain([self.tip, self.oldest]).map(|v| self.own(v));
        let ends = ends
            .chain(self.session.copies.iter().map(|(_, v)| *v))
            .chain([self.forced]);
        let mut needed = HashSet::new();
        for end in ends {
            let Some((down, up)) = way(at, end, |v| steps.get(&v).map(|s| s.0)) else {
                continue;
            };
            needed.extend(down.iter().chain(&up).filter_map(|v| Some(steps.get(v)?.1)));
        }
        for n in sessions::numbered(folder, "journal-") {
            if n < forced && !needed.contains(&n) {
                let _ = fs::remove_file(folder.join(format!("journal-{n}")));
            }
        }
        self.session
            .steps
            .retain(|_, (_, journal)| *journal >= forced || needed.contains(journal));
    }
}

fn entry(all: Vec<(&'static str, Value)>) -> Map {
    let when = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let when = ("when", Value::Int(when.as_millis() as i64));
    all.into_iter().chain([when]).map(|(n, v)| (n.into(), v)).collect()
}

fn new_folder(root: &Path) -> io::Result<(PathBuf, File)> {
    fs::create_dir_all(root)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    for i in 0.. {
        let folder = root.join(format!("{now}-{}-{i}", std::process::id()));
        match fs::create_dir(&folder) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            did => did?,
        }
        if let Some(held) = sessions::lock(&folder) {
            return Ok((folder, held));
        }
        let _ = fs::remove_dir_all(&folder);
        break;
    }
    Err(io::Error::other(format!(
        "{} can't be used for what a crash would lose",
        root.display()
    )))
}

/// Writes beside the place, then moves it there, so there is never half a file of that name.
fn write_whole(path: &Path, what: &[u8]) -> io::Result<()> {
    let fresh = path.with_extension("part");
    let mut file = File::create(&fresh)?;
    file.write_all(what)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&fresh, path)?;
    path.parent().map_or(Ok(()), settle)
}

/// Tests ask for a disk that takes so many milliseconds in all; those in here get this one.
fn pretend_slow(here: u64, began: Instant) {
    let slow = std::env::var("ORRASTRA_SLOW_DISK").ok().and_then(|ms| ms.parse().ok());
    let slow = Duration::from_millis(slow.unwrap_or(if cfg!(test) { here } else { 0 }));
    std::thread::sleep(slow.saturating_sub(began.elapsed()));
}

/// Forces the names of the files in a folder to the disk, where that is needed.
fn settle(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}

fn wait<'a>(shared: &'a Shared, line: MutexGuard<'a, Line>, until: Option<Instant>) -> MutexGuard<'a, Line> {
    let Some(until) = until else {
        return shared.1.wait(line).unwrap_or_else(PoisonError::into_inner);
    };
    let left = until.saturating_duration_since(Instant::now());
    shared
        .1
        .wait_timeout(line, left)
        .unwrap_or_else(PoisonError::into_inner)
        .0
}
