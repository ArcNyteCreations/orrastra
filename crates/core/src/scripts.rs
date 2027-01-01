// SPDX-License-Identifier: GPL-3.0-or-later
//! The scripts that are open in the editor. All of them are on disk a moment after each letter, so none is lost, whatever
//! happens to Orrastra.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_scene::{Map, Name, Value};

use crate::paper::{self, Paper};
use crate::python::contents;
use crate::{Desk, Urgency, lock};

/// Lines of the console that are kept, and closed scripts.
const LINES: usize = 500;
const CLOSED: usize = 20;
/// The biggest text the editor takes.
const BIGGEST: u64 = 4 << 20;
const MARK: &str = "\u{feff}";

/// A script that is open.
#[derive(Clone, Debug)]
pub struct Page {
    pub id: u64,
    pub name: Name,
    pub text: Name,
    pub file: Option<PathBuf>,
    /// Stands for what is in `file`.
    saved: Option<String>,
    form: Form,
    /// There is more here than in its file.
    pub unsaved: bool,
    /// Its file was changed by another program, and so was the text here.
    pub other: bool,
}

/// How the file of a script is written. In the editor a line always ends with `\n`, and the file keeps what it had.
#[derive(Clone, Copy, Debug, Default)]
struct Form {
    /// Lines end with `\r\n`.
    windows: bool,
    /// It begins with the mark some programs put before UTF-8.
    mark: bool,
}

impl Form {
    fn bytes(self, text: &str) -> Vec<u8> {
        let mark = if self.mark { MARK } else { "" };
        let text = if self.windows {
            text.replace('\n', "\r\n")
        } else {
            text.into()
        };
        (mark.to_owned() + &text).into()
    }
}

#[derive(Clone)]
pub struct Scripts(Arc<Shared>);

struct Shared {
    all: Mutex<All>,
    paper: Option<Paper>,
    /// Another Orrastra that is open finds this one's folder locked, and takes one of its own.
    held: Mutex<Option<File>>,
}

#[derive(Clone, Default)]
struct All {
    pages: Vec<Page>,
    closed: Vec<Page>,
    active: u64,
    next: u64,
    /// What was typed into the console.
    lines: Vec<Name>,
}

impl Scripts {
    pub(crate) fn open(folder: Option<PathBuf>, failed: impl Fn(String) + Send + 'static) -> Scripts {
        let mut all = All::default();
        let Some((folder, held)) = folder.and_then(|f| find(&f, &mut all)) else {
            return Scripts(Arc::new(Shared {
                all: Mutex::new(all),
                paper: None,
                held: Mutex::default(),
            }));
        };
        let scripts = Scripts(Arc::new(Shared {
            all: Mutex::new(all),
            paper: Some(Paper::new(folder.join(FILE), failed)),
            held: Mutex::new(Some(held)),
        }));
        scripts.keep(&lock(&scripts.0.all));
        scripts
    }

    fn keep(&self, all: &All) {
        if let Some(paper) = self.0.paper.as_ref().filter(|_| lock(&self.0.held).is_some()) {
            let all = all.clone();
            paper.write(move || all.write());
        }
    }

    fn change<R>(&self, what: impl FnOnce(&mut All) -> R) -> R {
        let mut all = lock(&self.0.all);
        let did = what(&mut all);
        self.keep(&all);
        did
    }

    /// Waits until the pages are on disk, and leaves their folder to the next start. What changes after that is not kept.
    pub(crate) fn end(&self) {
        let _all = lock(&self.0.all); // so nobody changes anything in between
        self.0.paper.iter().for_each(Paper::flush);
        if let Some(held) = lock(&self.0.held).take() {
            // closing it is not enough: a program that is just being started has it open too for a moment
            let _ = held.unlock();
        }
    }

    pub fn pages(&self) -> Vec<Page> {
        lock(&self.0.all).pages.clone()
    }

    pub fn active(&self) -> Option<Page> {
        let all = lock(&self.0.all);
        all.pages.iter().find(|p| p.id == all.active).cloned()
    }

    /// Everything the console was given, as one script.
    pub fn console(&self) -> String {
        self.lines().iter().map(|l| format!("{l}\n")).collect()
    }

    /// Nobody has written anything here yet.
    pub fn fresh(&self) -> bool {
        let all = lock(&self.0.all);
        all.pages.is_empty() && all.closed.is_empty() && all.lines.is_empty() && all.next == 0
    }

    pub fn pick(&self, id: u64) {
        self.change(|a| a.active = id);
    }

    pub fn write(&self, id: u64, text: Name) {
        self.change(|a| {
            if let Some(page) = a.pages.iter_mut().find(|p| p.id == id) {
                page.text = text;
                page.unsaved = page.differs();
            }
        });
    }

    /// Opens a new page with this text.
    pub fn add(&self, name: &str, text: &str) {
        self.change(|a| {
            let name = match name {
                "" => (1..)
                    .map(|i| format!("Script {i}"))
                    .find(|n| a.pages.iter().all(|p| *p.name != **n)),
                name => Some(name.into()),
            };
            a.add(&name.unwrap_or_default(), text, Form::default(), None);
        });
    }

    /// Takes a page out of the row. What was not saved can be opened again.
    pub fn close(&self, id: u64) {
        self.change(|a| {
            let Some(i) = a.pages.iter().position(|p| p.id == id) else {
                return;
            };
            let page = a.pages.remove(i);
            if !page.text.trim().is_empty() {
                a.closed.push(page);
            }
            let over = a.closed.len().saturating_sub(CLOSED);
            a.closed.drain(..over);
            if a.active == id {
                a.active = a.pages.get(i).or(a.pages.last()).map_or(0, |p| p.id);
            }
        });
    }

    pub(crate) fn open_again(&self) -> Result<()> {
        self.change(|a| {
            let page = a.closed.pop().ok_or_else(|| anyhow!("No script was closed"))?;
            a.active = page.id;
            a.pages.push(page);
            Ok(())
        })
    }

    /// What was typed into the console, the oldest first.
    pub fn lines(&self) -> Vec<Name> {
        lock(&self.0.all).lines.clone()
    }

    pub fn remember(&self, line: &str) {
        self.change(|a| {
            a.lines.retain(|l| **l != *line);
            a.lines.push(line.into());
            let over = a.lines.len().saturating_sub(LINES);
            a.lines.drain(..over);
        });
    }

    pub(crate) fn open_file(&self, desk: &Desk, path: PathBuf) {
        let (all, then, from) = (self.clone(), desk.clone(), path.clone());
        desk.jobs().start(
            "open script",
            "Opening the script",
            Urgency::Hand,
            move |_| read(&from),
            move |text| {
                match text {
                    Ok((text, form)) => all.change(|a| {
                        let there = a.pages.iter().find(|p| p.file.as_deref() == Some(&path)).map(|p| p.id);
                        a.active = match there {
                            Some(id) => id,
                            None => a.add(&name(&path), &text, form, Some(path)),
                        };
                    }),
                    Err(e) => then.tell(&format!("{e:#}"), true),
                }
                then.wake();
            },
        );
    }

    /// Saves a page to its file, or to this one from now on. `over`: also when another program has changed it.
    pub fn save(&self, desk: &Desk, id: u64, path: Option<PathBuf>, over: bool) -> Result<()> {
        let page = self.pages().into_iter().find(|p| p.id == id);
        let page = page.ok_or_else(|| anyhow!("There is no script to save"))?;
        let over = over || path.is_some();
        let path = path.or(page.file.clone());
        let path = path.ok_or_else(|| anyhow!("Use Save Script As first: this script has no file yet"))?;
        let (all, then, to, text) = (self.clone(), desk.clone(), path.clone(), page.text.clone());
        let work = move |_: &Arc<crate::Job>| {
            let as_known = |text: &str| page.saved.as_ref().is_none_or(|s| *s == contents(text));
            let same = !to.exists() || read(&to).is_ok_and(|(text, _)| as_known(&text));
            if same || over {
                paper::write(&to, &page.form.bytes(&page.text))
                    .with_context(|| format!("{} can't be saved", name(&to)))?;
            }
            Ok(same || over)
        };
        desk.jobs().must("Saving the script", work, move |did| {
            match did {
                Ok(saved) => {
                    all.change(|a| {
                        let Some(page) = a.pages.iter_mut().find(|p| p.id == id) else {
                            return;
                        };
                        if saved {
                            page.saved = Some(contents(&text));
                            page.name = name(&path).as_str().into();
                            page.file = Some(path.clone());
                            page.unsaved = page.differs();
                        }
                        page.other = !saved;
                    });
                    if saved {
                        then.tell(&format!("Saved {}", name(&path)), false);
                    }
                }
                Err(e) => then.tell(&format!("{e:#}"), true),
            }
            then.wake();
        });
        Ok(())
    }

    /// Looks whether other programs have changed the files. A page with nothing new in it follows its file.
    pub fn look(&self, desk: &Desk) {
        let (all, then) = (self.clone(), desk.clone());
        let work = move |_: &Arc<crate::Job>| {
            let mut news = false;
            for page in all.pages() {
                let Some((text, form)) = page.file.as_ref().and_then(|f| read(f).ok()) else {
                    continue;
                };
                if page.saved.as_ref() != Some(&contents(&text)) && *text != *page.text && !page.other {
                    news = true;
                    all.change(|a| {
                        a.pages
                            .iter_mut()
                            .filter(|p| p.id == page.id)
                            .for_each(|p| p.follow(&text, form))
                    });
                }
            }
            Ok(news)
        };
        desk.jobs()
            .start("look at scripts", "Scripts", Urgency::Panel, work, move |news| {
                if news.unwrap_or_default() {
                    then.wake();
                }
            });
    }

    /// Takes the text of the file in place of the one here.
    pub fn take_file(&self, desk: &Desk, id: u64) {
        self.change(|a| {
            if let Some(page) = a.pages.iter_mut().find(|p| p.id == id) {
                let mut old = page.clone(); // Open Closed Script brings it back
                (old.id, old.file, old.saved, old.unsaved, old.other) = (a.next, None, None, true, false);
                a.next += 1;
                (page.unsaved, page.other, page.saved) = (false, false, None);
                a.closed.push(old);
            }
        });
        self.look(desk);
    }
}

impl Page {
    fn differs(&self) -> bool {
        match &self.saved {
            Some(saved) => *saved != contents(&self.text),
            None => self.file.is_some() || !self.text.trim().is_empty(),
        }
    }

    /// Its file has another text now.
    fn follow(&mut self, text: &str, form: Form) {
        if self.unsaved {
            self.other = true;
        } else {
            self.text = text.into();
            self.saved = Some(contents(text));
            self.form = form;
        }
    }

    fn write(&self) -> Value {
        let mut all = Map::default();
        all.set("name", Value::Text(self.name.clone()));
        all.set("text", Value::Text(self.text.clone()));
        if let Some(file) = &self.file {
            all.set("file", (&*file.to_string_lossy()).into());
        }
        if let Some(saved) = &self.saved {
            all.set("saved", saved.as_str().into());
        }
        for (name, on) in [("windows", self.form.windows), ("mark", self.form.mark)] {
            if on {
                all.set(name, true.into());
            }
        }
        Value::Map(all)
    }

    fn read(value: &Value, id: u64) -> Option<Page> {
        let Value::Map(all) = value else { return None };
        let mut page = Page {
            id,
            name: all.text("name")?.clone(),
            text: all.text("text")?.clone(),
            file: all.text("file").map(|f| PathBuf::from(&**f)),
            saved: all.text("saved").map(|s| s.to_string()),
            form: Form {
                windows: all.get("windows").is_some(),
                mark: all.get("mark").is_some(),
            },
            unsaved: false,
            other: false,
        };
        page.unsaved = page.differs();
        Some(page)
    }
}

impl All {
    fn add(&mut self, name: &str, text: &str, form: Form, file: Option<PathBuf>) -> u64 {
        self.next += 1;
        let mut page = Page {
            id: self.next,
            name: name.into(),
            text: text.into(),
            saved: file.as_ref().map(|_| contents(text)),
            form,
            file,
            unsaved: false,
            other: false,
        };
        page.unsaved = page.differs();
        self.active = page.id;
        self.pages.push(page);
        self.active
    }

    fn write(&self) -> String {
        let list = |all: &[Page]| Value::List(all.iter().map(Page::write).collect());
        let active = self.pages.iter().position(|p| p.id == self.active).unwrap_or(0);
        let all = [
            ("pages", list(&self.pages)),
            ("closed", list(&self.closed)),
            ("active", (active as i64).into()),
            (
                "lines",
                Value::List(self.lines.iter().cloned().map(Value::Text).collect()),
            ),
        ];
        Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect()).write()
    }

    /// Adds what is in the file of an Orrastra from before.
    fn take(&mut self, text: &str) {
        let Ok(Value::Map(all)) = Value::read(text) else { return };
        let list = |name: &str| all.get(name).and_then(Value::list).unwrap_or_default();
        let mut pages = |name: &str| -> Vec<Page> {
            let read = |v| {
                self.next += 1;
                Page::read(v, self.next)
            };
            list(name).iter().filter_map(read).collect()
        };
        let (new, closed) = (pages("pages"), pages("closed"));
        if self.pages.is_empty() {
            let active = all.get("active").and_then(Value::number).unwrap_or(0.0) as usize;
            self.active = new.get(active).or(new.first()).map_or(0, |p| p.id);
        }
        self.pages.extend(new);
        self.closed.extend(closed);
        self.lines
            .extend(list("lines").iter().filter_map(|l| Some(Name::from(l.text()?))));
    }
}

const FILE: &str = "open.json";

/// A folder no other Orrastra has now, with what the last one left there, and in others that nobody has.
fn find(scripts: &Path, all: &mut All) -> Option<(PathBuf, File)> {
    let mut mine = None;
    for i in 0..100 {
        let folder = scripts.join(i.to_string());
        if mine.is_some() && !folder.is_dir() {
            break;
        }
        fs::create_dir_all(&folder).ok()?;
        let held = File::create(folder.join("lock")).ok()?;
        if held.try_lock().is_err() {
            continue; // another one that is open
        }
        let file = folder.join(FILE);
        let text = fs::read_to_string(&file).unwrap_or_default();
        all.take(&text);
        if mine.is_none() {
            mine = Some((folder, held));
        } else if let Some((mine, _)) = &mine {
            // it goes only once it is written where it is now
            if paper::write(&mine.join(FILE), all.write().as_bytes()).is_ok() {
                let _ = fs::remove_file(&file);
            }
        }
    }
    mine
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The text as the editor has it, and how the file has it.
fn read(path: &Path) -> Result<(String, Form)> {
    let name = name(path);
    let long = fs::metadata(path)
        .with_context(|| format!("{name} can't be opened"))?
        .len();
    ensure!(
        long <= BIGGEST,
        "{name} is too big for the editor. Run it from a small script, with runpy"
    );
    let bytes = fs::read(path).with_context(|| format!("{name} can't be read"))?;
    let text = String::from_utf8(bytes).map_err(|_| anyhow!("{name} is no text in UTF-8"))?;
    let form = Form {
        windows: text.contains("\r\n"),
        mark: text.starts_with(MARK),
    };
    Ok((text.trim_start_matches(MARK).replace("\r\n", "\n"), form))
}
