// SPDX-License-Identifier: GPL-3.0-or-later
//! Add-ons: a folder with an `addon.json` that says what is in it, and a `main.py` that does it. Each runs in a Python of its
//! own. What the window shows of one comes from the first file, so a broken add-on is only a line that says why.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Name, Setting, Value, read_setting};

use crate::commands::{Args, Command, Run, Unseen, Where, own_commands, set_more};
use crate::edit::checked;
use crate::python::Host;
use crate::rights::Rights;
use crate::{Desk, Urgency, Who, commands, lock};

/// The menus an add-on can put its tools in.
const MENUS: [&str; 8] = ["File", "Edit", "Script", "View", "Select", "Add", "Object", "Node"];
/// What it has to say that it uses.
const USES: [&str; 3] = ["files", "internet", "programs"];
/// What it can react to.
const EVENTS: [&str; 3] = ["start", "opened", "saved"];
/// The most a package may hold once it is unpacked.
const BIGGEST: u64 = 2 << 30;
const FILES: usize = 20_000;

/// One add-on, as its folder says it is.
#[derive(Clone, Default)]
pub struct Addon {
    pub id: Name,
    pub name: Name,
    pub version: Name,
    pub help: Name,
    pub licence: Name,
    pub uses: Vec<Name>,
    pub folder: PathBuf,
    pub settings: Vec<Setting>,
    /// What the person set, over the defaults of `settings`.
    pub set: Map,
    pub commands: Vec<&'static Command>,
    pub panels: Vec<Panel>,
    events: Vec<Name>,
    /// It works now.
    pub on: bool,
    /// The person turned it on. After a safe start it works from the next start on.
    pub wanted: bool,
    /// Why it can't be on.
    pub broken: Option<Name>,
    /// Keys and names it wanted that something else has, in words.
    pub taken: Vec<String>,
    /// The version that Put Back brings back.
    pub before: Option<Name>,
    /// How its last call went.
    pub last: Option<Did>,
}

/// How long a call took, and whether it went well.
#[derive(Clone, Copy, Debug)]
pub struct Did {
    pub took: Duration,
    pub good: bool,
}

/// A part of the sidebar.
#[derive(Clone)]
pub struct Panel {
    pub name: Name,
    pub rows: Vec<PanelRow>,
}

#[derive(Clone)]
pub enum PanelRow {
    Text(Name),
    /// One of the add-on's settings.
    Setting(Name),
    /// A button for a tool, with what to give it.
    Button(&'static Command, Args),
}

/// A package someone is about to install, for them to read what it wants.
#[derive(Clone)]
pub struct Offer {
    pub path: PathBuf,
    pub addon: Addon,
    /// The version that is there already.
    pub instead: Option<Name>,
}

impl Addon {
    pub(crate) fn hears(&self, event: &str) -> bool {
        self.events.iter().any(|e| **e == *event)
    }
}

#[derive(Clone)]
pub struct Addons(Arc<Shared>);

struct Shared {
    folder: Option<PathBuf>,
    rights: Rights,
    all: Mutex<Arc<[Addon]>>,
    hosts: Mutex<HashMap<Name, Host>>,
    offer: Mutex<Option<Arc<Offer>>>,
    /// Held while something changes in the folder.
    busy: Mutex<()>,
}

impl Addons {
    pub(crate) fn new(folder: Option<PathBuf>, rights: Rights) -> Addons {
        Addons(Arc::new(Shared {
            folder,
            rights,
            all: Mutex::new([].into()),
            hosts: Mutex::default(),
            offer: Mutex::default(),
            busy: Mutex::default(),
        }))
    }

    pub fn all(&self) -> Arc<[Addon]> {
        lock(&self.0.all).clone()
    }

    fn get(&self, id: &str) -> Result<Addon> {
        let all = self.all();
        let one = all.iter().find(|a| *a.id == *id);
        one.cloned().ok_or_else(|| anyhow!("The add-on {id} is not installed"))
    }

    fn folder(&self) -> Result<&Path> {
        let folder = self.0.folder.as_deref();
        folder.ok_or_else(|| anyhow!("There is no folder for add-ons"))
    }

    /// Reads the folder, and puts the tools of those that are on into the one list.
    pub(crate) fn read(&self, desk: &Desk) {
        let Ok(folder) = self.folder() else { return };
        let mut folders: Vec<PathBuf> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.is_dir() && !file_name(p).starts_with('.'))
            .collect();
        folders.sort();
        let was = self.all();
        let mut all: Vec<Addon> = vec![];
        for path in folders {
            let id: Name = file_name(&path).as_str().into();
            let mut addon = read(&path).unwrap_or_else(|e| Addon {
                id: id.clone(),
                name: says(&path, "name").unwrap_or(id.clone()),
                version: version(&path).unwrap_or_default(),
                folder: path.clone(),
                broken: Some(format!("{e:#}").into()),
                ..Addon::default()
            });
            if addon.id != id {
                addon.broken = Some(format!("Its folder has to be called {}", addon.id).into());
                addon.id = id;
            }
            let set = self.0.rights.addon(&addon.id);
            addon.wanted = addon.broken.is_none() && set.get("on") == Some(&Value::Bool(true));
            addon.on = addon.wanted && !desk.safe();
            addon.set = set.map("settings").cloned().unwrap_or_default();
            addon.before = version(&before(folder, &addon.id));
            addon.last = was.iter().find(|a| a.id == addon.id).and_then(|a| a.last);
            all.push(addon);
        }
        let mut keys: Vec<(&str, Where, &str)> = commands()
            .iter()
            .filter(|c| !matches!(c.run, Run::Addon(_)))
            .flat_map(|c| c.keys.iter().map(|k| (*k, c.at, c.name)))
            .collect();
        // two tools can't have one name, or a button would do something else than it says
        let mut called: HashMap<&str, &str> = own_commands().iter().map(|c| (c.id, c.name)).collect();
        for addon in all.iter_mut().filter(|a| a.on) {
            let mut left = vec![];
            for command in std::mem::take(&mut addon.commands) {
                match called.get(command.id) {
                    Some(by) => {
                        addon.taken.push(format!(
                            "{} is missing, because {by} is called {} too",
                            command.name, command.id
                        ));
                        left.push(command.id);
                    }
                    None => {
                        called.insert(command.id, command.name);
                        addon.commands.push(command);
                    }
                }
            }
            for panel in &mut addon.panels {
                let is_left = |c: &Command| matches!(c.run, Run::Addon(id) if *id == *addon.id) && left.contains(&c.id);
                panel
                    .rows
                    .retain(|row| !matches!(row, PanelRow::Button(c, _) if is_left(c)));
            }
            for command in &mut addon.commands {
                let mut free = vec![];
                for key in command.keys {
                    match keys.iter().find(|(k, _, _)| k == key) {
                        Some((_, _, by)) => addon
                            .taken
                            .push(format!("{key} is the key of {by}, so {} doesn't get it", command.name)),
                        None => {
                            keys.push((key, command.at, command.name));
                            free.push(*key);
                        }
                    }
                }
                if free.len() < command.keys.len() {
                    let keys = Box::leak(free.into_boxed_slice());
                    *command = Box::leak(Box::new(Command { keys, ..copy(command) }));
                }
            }
        }
        set_more(
            all.iter()
                .filter(|a| a.on)
                .flat_map(|a| a.commands.iter().copied())
                .collect(),
        );
        desk.tools_changed();
        {
            let mut hosts = lock(&self.0.hosts);
            hosts.retain(|id, _| all.iter().any(|a| a.id == *id && a.on));
            for addon in all.iter().filter(|a| a.on) {
                let how = self.how(addon);
                let host = hosts
                    .entry(addon.id.clone())
                    .or_insert_with(|| Host::new(&addon.id, 0, Value::Null));
                host.change((self.0.rights.memory() * f64::from(1 << 30)) as u64, how);
            }
        }
        *lock(&self.0.all) = all.into();
    }

    /// What its Python is told about it. When that changes, it starts anew.
    fn how(&self, addon: &Addon) -> Value {
        let online = self.0.rights.online();
        let uses = addon.uses.iter().map(|u| Value::Text(u.clone())).collect();
        let code = fs::metadata(addon.folder.join("main.py")).and_then(|m| m.modified());
        let code = code.map(|t| format!("{t:?}")).unwrap_or_default();
        let how = [
            ("id", Value::Text(addon.id.clone())),
            ("name", Value::Text(addon.name.clone())),
            ("version", format!("{} {code}", addon.version).as_str().into()),
            ("folder", (&*addon.folder.to_string_lossy()).into()),
            ("uses", Value::List(uses)),
            ("online", online.into()),
        ];
        Value::Map(how.into_iter().map(|(n, v)| (n.into(), v)).collect())
    }

    pub(crate) fn host(&self, id: &str) -> Result<Host> {
        let host = lock(&self.0.hosts).get(id).cloned();
        host.ok_or_else(|| anyhow!("The add-on {id} is off"))
    }

    /// The message that has its Python call this function of `main.py`.
    pub(crate) fn asks(&self, id: &str, what: &str, mut args: Map, event: bool) -> Result<Map> {
        args.take("frame"); // every tool is given it, and these work at it anyway
        let addon = self.get(id)?;
        let settings = addon.settings.iter().map(|s| {
            let set = addon.set.get(&s.id).filter(|v| s.refuses(v).is_none());
            (s.id.clone(), set.unwrap_or(&s.default).clone())
        });
        let what = [
            ("do", what.into()),
            ("args", Value::Map(args)),
            ("settings", Value::Map(settings.collect())),
            ("event", event.into()),
            ("name", Value::Text(addon.name.clone())),
        ];
        Ok(what.into_iter().map(|(n, v)| (n.into(), v)).collect())
    }

    /// Does a tool of an add-on for the person, on a thread of its own.
    pub(crate) fn start(&self, desk: &Desk, id: &str, command: &'static Command, args: Args) -> Result<()> {
        let turn = self.host(id)?.take(command.name);
        let turn = turn.ok_or_else(|| anyhow!("{} is still at work. Stop it first", self.name(id)))?;
        let what = self.asks(id, function(id, command.id), args.0, false)?;
        let (all, desk, id) = (self.clone(), desk.clone(), Name::from(id));
        std::thread::spawn(move || {
            let good = desk.python().finish(
                &desk,
                &turn,
                what,
                command.name.trim_end_matches("..."),
                Who::Addon,
                false,
            );
            all.did(&id, &turn, good);
        });
        Ok(())
    }

    /// Tells the add-ons that listen that something happened, one after the other, and waits for each. For a thread.
    pub(crate) fn happened(&self, desk: &Desk, event: &str) {
        for addon in self.all().iter().filter(|a| a.on && a.hears(event)) {
            if desk.over() {
                return;
            }
            let Ok(host) = self.host(&addon.id) else { continue };
            let Some(turn) = host.take(&format!("{}, {event}", addon.name)) else {
                let text = format!(
                    "{} was busy when a scene was {event}, so it did nothing about it",
                    addon.name
                );
                desk.python().say(desk, &text, crate::LineKind::Note);
                continue;
            };
            let Ok(what) = self.asks(&addon.id, event, Map::default(), true) else {
                continue;
            };
            let good = desk.python().finish(desk, &turn, what, &addon.name, Who::Addon, true);
            self.did(&addon.id, &turn, good);
        }
    }

    fn did(&self, id: &str, turn: &crate::python::Turn, good: bool) {
        let took = turn.host().running().map_or(Duration::ZERO, |r| r.since.elapsed());
        self.edit(id, |a| a.last = Some(Did { took, good }));
    }

    fn edit(&self, id: &str, change: impl FnOnce(&mut Addon)) {
        let mut all = lock(&self.0.all);
        let mut new = all.to_vec();
        if let Some(addon) = new.iter_mut().find(|a| *a.id == *id) {
            change(addon);
        }
        *all = new.into();
    }

    /// What people call it.
    pub fn name(&self, id: &str) -> Name {
        self.get(id).map_or(id.into(), |a| a.name)
    }

    /// The add-ons that do something now.
    pub fn running(&self) -> Vec<(Name, crate::Running)> {
        let hosts = lock(&self.0.hosts);
        let mut all: Vec<_> = hosts
            .iter()
            .filter_map(|(id, h)| Some((id.clone(), h.running()?)))
            .collect();
        all.sort_by_key(|(_, r)| r.since);
        all
    }

    pub fn stop(&self, id: &str) {
        if let Ok(host) = self.host(id) {
            host.stop();
        }
    }

    pub(crate) fn end(&self) {
        lock(&self.0.hosts).drain().for_each(|(_, h)| h.end());
    }

    // --- what the person does with them

    pub fn online(&self) -> bool {
        self.0.rights.online()
    }

    /// Does something to the folder in a job, reads it again, and says how it went.
    fn change(&self, desk: &Desk, name: &'static str, what: impl FnOnce(&Addons) -> Result<String> + Send + 'static) {
        let (all, then, own) = (self.clone(), desk.clone(), desk.clone());
        let work = move |_: &Arc<crate::Job>| {
            let _busy = lock(&all.0.busy);
            let did = what(&all);
            all.read(&own);
            did
        };
        desk.jobs().must(name, work, move |did| match did {
            Ok(said) => then.tell(&said, false),
            Err(e) => then.tell(&format!("{e:#}"), true),
        });
    }

    pub fn set_online(&self, desk: &Desk, on: bool) {
        self.0.rights.set_online(on);
        self.change(desk, "Online access", move |_| {
            Ok(format!("Add-ons {} go online now", if on { "may" } else { "can't" }))
        });
    }

    pub(crate) fn set_memory(&self, desk: &Desk) {
        self.change(desk, "Memory limit", |all| {
            Ok(format!("Each may have {} GB now", all.0.rights.memory()))
        });
    }

    /// Turns one on or off. Nothing else has to start again.
    pub fn turn(&self, desk: &Desk, id: &str, on: bool) {
        let (id, safe) = (Name::from(id), desk.safe());
        self.change(desk, "Add-ons", move |all| {
            let addon = all.get(&id)?;
            if let Some(why) = addon.broken.filter(|_| on) {
                bail!("{} can't be on: {why}", addon.name);
            }
            all.set(&id, "on", on.into());
            Ok(format!(
                "{} is {}",
                addon.name,
                match on {
                    true if safe => "on from the next start on: this one goes without add-ons",
                    true => "on",
                    false => "off. What it left in scenes stays there",
                }
            ))
        });
    }

    pub fn set_setting(&self, desk: &Desk, id: &str, setting: &str, value: Value) {
        let Ok(addon) = self.get(id) else { return };
        let known = addon.settings.iter().find(|s| *s.id == *setting);
        let value = match known.map(|s| checked(s, value.clone())) {
            Some(Err(why)) => return desk.tell(&why.to_string(), true),
            Some(Ok(value)) => value,
            None => value,
        };
        let mut set = addon.set;
        set.set(setting, value);
        self.set(id, "settings", Value::Map(set.clone()));
        self.edit(id, |a| a.set = set);
        desk.wake();
    }

    fn set(&self, id: &str, name: &str, value: Value) {
        let mut now = self.0.rights.addon(id);
        now.set(name, value);
        self.0.rights.set_addon(id, Some(now));
    }

    pub fn read_again(&self, desk: &Desk) {
        self.change(desk, "Add-ons", |all| {
            all.end();
            Ok("Read the add-ons again".into())
        });
    }

    pub fn remove(&self, desk: &Desk, id: &str) {
        let id = Name::from(id);
        self.change(desk, "Add-ons", move |all| {
            let (addon, folder) = (all.get(&id)?, all.folder()?);
            all.end_one(&id);
            remove(&addon.folder)?;
            remove(&before(folder, &id))?;
            all.0.rights.set_addon(&id, None);
            Ok(format!("{} is removed. What it left in scenes stays there", addon.name))
        });
    }

    /// Goes back to the version before the last install. Doing it twice comes back to this one.
    pub fn put_back(&self, desk: &Desk, id: &str) {
        let id = Name::from(id);
        self.change(desk, "Add-ons", move |all| {
            let (addon, folder) = (all.get(&id)?, all.folder()?);
            let old = before(folder, &id);
            ensure!(old.is_dir(), "There is no version of {} from before", addon.name);
            all.end_one(&id);
            let aside = folder.join(format!(".aside-{id}"));
            remove(&aside)?;
            rename(&addon.folder, &aside)?;
            rename(&old, &addon.folder)?;
            rename(&aside, &old)?;
            let now = version(&addon.folder).unwrap_or_default();
            Ok(format!("{} is at version {now} again", addon.name))
        });
    }

    fn end_one(&self, id: &str) {
        if let Some(host) = lock(&self.0.hosts).remove(id) {
            host.end(); // Windows lets go of its files then
        }
    }

    /// Looks into a package, for the page that says what it wants. Nothing of it runs.
    pub(crate) fn look(&self, desk: &Desk, path: PathBuf) {
        let (all, then) = (self.clone(), desk.clone());
        let work = move |_: &Arc<crate::Job>| {
            let folder = all.folder()?.join(format!(".look-{}", std::process::id()));
            remove(&folder)?;
            let addon = unpack(&path, &folder).and_then(|()| read(&folder));
            let did = remove(&folder);
            let addon = addon.with_context(|| format!("{} is no add-on", file_name(&path)))?;
            did?;
            let instead = all.get(&addon.id).ok().map(|a| a.version);
            *lock(&all.0.offer) = Some(Arc::new(Offer { path, addon, instead }));
            Ok(())
        };
        desk.jobs().start(
            "look at add-on",
            "Reading the add-on",
            Urgency::Hand,
            work,
            move |did| {
                if let Err(e) = did {
                    then.tell(&format!("{e:#}"), true);
                }
                then.wake();
            },
        );
    }

    pub fn offer(&self) -> Option<Arc<Offer>> {
        lock(&self.0.offer).clone()
    }

    /// The person's answer to the offer.
    pub fn answer(&self, desk: &Desk, yes: bool) {
        let Some(offer) = lock(&self.0.offer).take().filter(|_| yes) else {
            return;
        };
        self.change(desk, "Installing the add-on", move |all| {
            let (folder, id) = (all.folder()?, offer.addon.id.clone());
            let new = folder.join(format!(".new-{id}"));
            remove(&new)?;
            let _new = Gone(new.clone());
            unpack(&offer.path, &new)?;
            let addon = read(&new)?;
            let same = |a: &Addon| (a.id.clone(), a.version.clone(), a.uses.clone());
            ensure!(
                same(&addon) == same(&offer.addon),
                "The package has changed meanwhile. Install it again"
            );
            let (place, old) = (folder.join(&*id), before(folder, &id));
            all.end_one(&id);
            let instead = place.is_dir();
            if instead {
                remove(&old)?;
                rename(&place, &old)?;
            }
            if let Err(e) = rename(&new, &place) {
                if instead {
                    rename(&old, &place)?; // the one from before stays
                }
                return Err(e);
            }
            all.set(&id, "on", true.into());
            Ok(format!("{} {} is installed", addon.name, addon.version))
        });
    }

    /// Everything someone who writes add-ons needs to know about one that fails.
    pub fn report(&self, desk: &Desk, id: &str) -> String {
        let Ok(a) = self.get(id) else { return String::new() };
        let (lines, _) = desk.python().log();
        let newest = lines.len().saturating_sub(60);
        let log: Vec<&str> = lines[newest..].iter().map(|l| &*l.text).collect();
        format!(
            "{} {} ({})\nOrrastra {}, {} {}\n{}\n\n{}\n",
            a.name,
            a.version,
            a.id,
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            a.broken.as_deref().unwrap_or("The last lines of the output:"),
            log.join("\n")
        )
    }
}

fn copy(c: &Command) -> Command {
    Command {
        inputs: c.inputs.clone(),
        ..*c
    }
}

/// What the function of a command is called in `main.py`: its id without the add-on's.
pub(crate) fn function<'a>(addon: &str, command: &'a str) -> &'a str {
    command
        .strip_prefix(addon)
        .map_or(command, |c| c.trim_start_matches('_'))
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn before(folder: &Path, id: &str) -> PathBuf {
    folder.join(".before").join(id)
}

fn version(folder: &Path) -> Option<Name> {
    says(folder, "version")
}

/// What it says about itself, also when the rest makes no sense.
fn says(folder: &Path, what: &str) -> Option<Name> {
    let text = fs::read_to_string(folder.join("addon.json")).ok()?;
    match Value::read(&text).ok()? {
        Value::Map(all) => all.text(what).cloned(),
        _ => None,
    }
}

fn remove(folder: &Path) -> Result<()> {
    if folder.is_dir() {
        fs::remove_dir_all(folder).with_context(|| format!("{} can't be removed", folder.display()))?;
    }
    Ok(())
}

/// Takes a folder away in the end, however that comes.
struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    to.parent().map(fs::create_dir_all).transpose()?;
    fs::rename(from, to).with_context(|| format!("{} can't be moved", from.display()))
}

/// Puts a package, a folder or a .zip of one, into a new folder.
fn unpack(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    if from.is_dir() {
        let (mut files, mut bytes) = (0, 0);
        return copy_folder(from, to, &mut files, &mut bytes);
    }
    let file = fs::File::open(from).with_context(|| format!("{} can't be opened", from.display()))?;
    let mut zip = zip::ZipArchive::new(file)?;
    ensure!(zip.len() <= FILES, "It has more than {FILES} files");
    // many put everything into one folder with the add-on's name
    let names = zip.file_names().map(|n| Ok(PathBuf::from(&*n?)));
    let names: Vec<PathBuf> = names.collect::<Result<_>>()?;
    let within = if names.iter().any(|n| *n == *"addon.json") {
        PathBuf::new()
    } else {
        let inner = names
            .iter()
            .find(|n| n.components().count() == 2 && n.ends_with("addon.json"));
        let inner = inner.ok_or_else(|| anyhow!("There is no addon.json in it"))?;
        inner.parent().map(PathBuf::from).unwrap_or_default()
    };
    let mut left = BIGGEST;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        let whole = file.name()?.starts_with(['/', '\\']);
        let name = file
            .enclosed_name()
            .filter(|_| !whole)
            .ok_or_else(|| anyhow!("A file in it wants to be outside of it"))?;
        ensure!(!file.is_symlink(), "It has links in it, and an add-on can't have any");
        let Ok(name) = name.strip_prefix(&within) else { continue };
        if file.is_dir() || name.as_os_str().is_empty() {
            continue;
        }
        let path = to.join(name);
        path.parent().map(fs::create_dir_all).transpose()?;
        let mut out = fs::File::create(&path)?;
        let wrote = std::io::copy(&mut std::io::Read::take(&mut file, left + 1), &mut out)?;
        left = left
            .checked_sub(wrote)
            .ok_or_else(|| anyhow!("It is bigger than 2 GB"))?;
    }
    Ok(())
}

fn copy_folder(from: &Path, to: &Path, files: &mut usize, bytes: &mut u64) -> Result<()> {
    fs::create_dir_all(to)?;
    for file in fs::read_dir(from).with_context(|| format!("{} can't be read", from.display()))? {
        let file = file?;
        let (path, kind) = (file.path(), file.file_type()?);
        if [".git", "__pycache__"].contains(&&*file_name(&path)) {
            continue;
        }
        *files += 1;
        ensure!(*files <= FILES, "It has more than {FILES} files");
        ensure!(!kind.is_symlink(), "It has links in it, and an add-on can't have any");
        if kind.is_dir() {
            copy_folder(&path, &to.join(file.file_name()), files, bytes)?;
        } else {
            *bytes += file.metadata()?.len();
            ensure!(*bytes <= BIGGEST, "It is bigger than 2 GB");
            fs::copy(&path, to.join(file.file_name()))?;
        }
    }
    Ok(())
}

/// Reads what an add-on says it is, and checks all of it before anything of it is used.
fn read(folder: &Path) -> Result<Addon> {
    let text = fs::read_to_string(folder.join("addon.json")).context("There is no addon.json in it")?;
    let Value::Map(all) = Value::read(&text).context("addon.json is not written right")? else {
        bail!("addon.json is not written right");
    };
    let need = |name: &str| {
        let text = all.text(name).filter(|t| !t.is_empty());
        text.cloned().ok_or_else(|| anyhow!("addon.json has no \"{name}\""))
    };
    let maybe = |name: &str| all.text(name).cloned().unwrap_or_default();
    let id = need("id")?;
    ensure!(
        is_name(&id),
        "\"{id}\" is no id: take small letters, digits and _, and begin with a letter"
    );
    ensure!(
        !kept_by_windows(&id),
        "An add-on can't be called \"{id}\": Windows keeps that name for itself"
    );
    fits(&all)?;
    ensure!(folder.join("main.py").is_file(), "There is no main.py in it");
    let uses = names(&all, "uses", &USES)?;
    let settings = settings(&all, "settings")?;
    let mut commands = vec![];
    for one in maps(&all, "commands")? {
        let command = command(&id, one)?;
        ensure!(
            commands.iter().all(|c: &&'static Command| c.id != command.id),
            "It has two tools called {}",
            command.id
        );
        commands.push(command);
    }
    let mut panels = vec![];
    for one in maps(&all, "panels")? {
        panels.push(panel(&id, one, &settings, &commands)?);
    }
    Ok(Addon {
        name: need("name")?,
        version: need("version")?,
        help: maybe("help"),
        licence: maybe("licence"),
        uses,
        folder: folder.into(),
        settings,
        commands,
        panels,
        events: names(&all, "on", &EVENTS)?,
        id,
        ..Addon::default()
    })
}

fn is_name(text: &str) -> bool {
    let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    text.len() <= 64 && text.starts_with(|c: char| c.is_ascii_lowercase()) && text.chars().all(fine)
}

/// Names of devices, which no folder can have there.
fn kept_by_windows(name: &str) -> bool {
    let port = name.strip_prefix("com").or(name.strip_prefix("lpt"));
    ["con", "prn", "aux", "nul"].contains(&name) || port.is_some_and(|n| matches!(n.as_bytes(), [b'0'..=b'9']))
}

/// Whether it is for this Orrastra: `"orrastra": {"from": "0.1", "until": "2"}`, or only the first of them.
fn fits(all: &Map) -> Result<()> {
    let ours = numbers(env!("CARGO_PKG_VERSION"));
    let (from, until) = match all.get("orrastra") {
        None => (None, None),
        Some(Value::Map(m)) => (m.text("from").cloned(), m.text("until").cloned()),
        Some(v) => (v.text().map(Name::from), None),
    };
    if let Some(from) = from {
        ensure!(numbers(&from) <= ours, "It needs Orrastra {from} or newer");
    }
    if let Some(until) = until {
        ensure!(ours < numbers(&until), "It is for Orrastra before {until}");
    }
    Ok(())
}

fn numbers(version: &str) -> Vec<u32> {
    let mut all: Vec<u32> = version.split(['.', '-']).map_while(|n| n.parse().ok()).collect();
    all.resize(3, 0);
    all
}

fn names(all: &Map, name: &str, known: &[&str]) -> Result<Vec<Name>> {
    let list = all
        .get(name)
        .map(|v| v.list().ok_or_else(|| anyhow!("\"{name}\" is a list of texts")));
    let list = list.transpose()?.unwrap_or_default();
    let read = |v: &Value| {
        let text = v.text().filter(|t| known.contains(t));
        text.map(Name::from)
            .ok_or_else(|| anyhow!("\"{name}\" can have {}, and nothing else", known.join(", ")))
    };
    list.iter().map(read).collect()
}

fn maps<'a>(all: &'a Map, name: &str) -> Result<Vec<&'a Map>> {
    let list = all
        .get(name)
        .map(|v| v.list().ok_or_else(|| anyhow!("\"{name}\" is a list")));
    let one = |v: &'a Value| match v {
        Value::Map(m) => Ok(m),
        _ => Err(anyhow!("\"{name}\" is a list of {{...}}")),
    };
    list.transpose()?.unwrap_or_default().iter().map(one).collect()
}

/// Settings and inputs, described as the settings of nodes are.
fn settings(all: &Map, name: &str) -> Result<Vec<Setting>> {
    let Some(value) = all.get(name) else { return Ok(vec![]) };
    let Value::Map(each) = value else {
        bail!("\"{name}\" is a {{...}}")
    };
    let read = |(id, how): (&Name, &Value)| {
        let how = match how {
            Value::Map(how) => read_setting(id, how),
            _ => None,
        };
        let mut setting =
            how.ok_or_else(|| anyhow!("\"{id}\" in \"{name}\" needs a \"default\", and \"choices\" are texts"))?;
        if setting.name.is_empty() {
            setting.name = id.clone();
        }
        if let Some(why) = setting.refuses(&setting.default) {
            bail!("The default of \"{id}\" does not fit: {why}");
        }
        Ok(setting)
    };
    each.iter().map(read).collect()
}

fn command(addon: &str, all: &Map) -> Result<&'static Command> {
    let need = |name: &str| {
        let text = all.text(name).filter(|t| !t.is_empty());
        text.ok_or_else(|| anyhow!("A tool in \"commands\" has no \"{name}\""))
    };
    let id = need("id")?;
    ensure!(
        is_name(id),
        "\"{id}\" is no id for a tool: take small letters, digits and _"
    );
    let menu = all.text("menu").map_or("Script", |m| &**m);
    let menu = MENUS
        .iter()
        .find(|m| **m == menu)
        .ok_or_else(|| anyhow!("There is no menu {menu}"))?;
    let inputs = settings(all, "inputs")?;
    ensure!(
        inputs.iter().all(|i| *i.id != *"frame"),
        "No input can be called \"frame\": every tool has that one already. app.get_frame() says which it is"
    );
    let mut name = need("name")?.to_string();
    if !inputs.is_empty() && !name.ends_with("...") {
        name.push_str("..."); // it opens a form
    }
    let list = all.get("keys").and_then(Value::list).unwrap_or_default();
    let keys: Vec<&'static str> = list.iter().filter_map(|k| Some(keep(k.text()?))).collect();
    Ok(Box::leak(Box::new(Command {
        id: keep(&format!("{addon}_{id}")),
        name: keep(&name),
        help: keep(need("help")?),
        words: keep(all.text("words").map_or("", |w| &**w)),
        keys: Box::leak(keys.into_boxed_slice()),
        menu: Some((menu, 9)),
        icon: None,
        at: Where::Anywhere,
        inputs,
        long: true,
        unseen: Unseen::Left,
        refuses: |_| None,
        run: Run::Addon(keep(addon)),
    })))
}

/// The list of tools lives as long as the app, and its texts with it. The same text is kept once.
fn keep(text: &str) -> &'static str {
    static ALL: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut all = lock(&ALL);
    let all = all.get_or_insert_default();
    if let Some(have) = all.get(text) {
        return have;
    }
    let new: &'static str = Box::leak(text.into());
    all.insert(new);
    new
}

fn panel(addon: &str, all: &Map, settings: &[Setting], commands: &[&'static Command]) -> Result<Panel> {
    let name = all.text("name").ok_or_else(|| anyhow!("A panel has no \"name\""))?;
    let row = |one: &Map| {
        if let Some(text) = one.text("text") {
            return Ok(PanelRow::Text(text.clone()));
        }
        if let Some(id) = one.text("setting") {
            ensure!(
                settings.iter().any(|s| s.id == *id),
                "The panel {name} shows a setting {id} there isn't"
            );
            return Ok(PanelRow::Setting(id.clone()));
        }
        let id = one.text("command");
        let id =
            id.ok_or_else(|| anyhow!("A row of the panel {name} is a \"text\", a \"setting\" or a \"command\""))?;
        let own = format!("{addon}_{id}");
        let theirs = commands.iter().copied().find(|c| *c.id == *own);
        let command = theirs.or_else(|| crate::command(id));
        let command =
            command.ok_or_else(|| anyhow!("The panel {name} has a button for {id}, and there is no such tool"))?;
        let given = Args(one.map("inputs").cloned().unwrap_or_default());
        command.fill(&given)?;
        Ok(PanelRow::Button(command, given))
    };
    Ok(Panel {
        name: name.clone(),
        rows: maps(all, "rows")?.into_iter().map(row).collect::<Result<_>>()?,
    })
}
