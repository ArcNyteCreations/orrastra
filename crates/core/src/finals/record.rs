// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window and the process that renders tell each other: small files in a folder for each final. So either may end, by itself or
//! by force, and the other goes on.

use std::collections::HashSet;
use std::fs::{self, File, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use orrastra_scene::{Map, Name, Scene, Value, write_whole};

use super::names::file_of;

const FINAL: &str = "final.json";
const SAID: &str = "said.json";
const ASKED: &str = "asked.json";
const SCENE: &str = "scene.orrastra";
const ORDER: &str = "order.json";
const HAND: &str = "hand";
/// Where the processes write what they did, line by line.
const LOG: &str = "log.txt";
/// The frames that are in their files, a line each.
const MADE: &str = "made.txt";
/// Held by the process that goes through the finals, as long as it lives.
const GOING: &str = "going";
/// How the files of pictures that wait begin.
const WAITS: &str = "waits-";
/// There from when a render window looks last, so that whoever renders shows how far the picture is.
const WATCHED: &str = "watched";
/// There from when a window starts that process until it holds its turn.
const STARTING: &str = "starting";
/// After so long it is not coming any more.
const STARTS_WITHIN: Duration = Duration::from_secs(60);

/// Where a picture is taken from without a camera in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub at: [f64; 3],
    /// To the right, up and back, each of length 1.
    pub axes: [[f64; 3]; 3],
    /// Half the height of the picture at distance 1 or, when flat, everywhere.
    pub half: f64,
    /// Without perspective.
    pub flat: bool,
}

impl Eye {
    pub(crate) fn read(from: &Value) -> Option<Eye> {
        let n = from.numbers::<14>()?;
        Some(Eye {
            at: [n[0], n[1], n[2]],
            axes: std::array::from_fn(|i| std::array::from_fn(|k| n[3 + 3 * i + k])),
            half: n[12],
            flat: n[13] != 0.0,
        })
    }

    pub fn write(&self) -> Value {
        let all = self
            .at
            .into_iter()
            .chain(self.axes.into_iter().flatten())
            .chain([self.half, f64::from(self.flat)]);
        Value::List(all.map(Value::from).collect())
    }
}

/// Pictures that are rendered into files, of a scene as it was when somebody asked for them. It never changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Final {
    /// The name of its folder.
    pub id: Name,
    /// What the scene is called.
    pub title: Name,
    /// The folder that paths in the scene begin at.
    pub home: Option<PathBuf>,
    /// The file that the frames of its simulations lie beside.
    pub beside: Option<PathBuf>,
    pub eye: Option<Eye>,
    /// All of it through this camera, whatever the scene cuts to. Without it and an eye, each frame through the one in use then.
    pub camera: Option<Name>,
    pub frames: Arc<[i64]>,
    /// One picture, and not an animation of one frame.
    pub still: bool,
    /// Where they go. A row of `#` stands for the frame.
    pub output: PathBuf,
    /// Not when the pictures were there before, and only the video is made.
    pub renders: bool,
    /// What a video of them goes into.
    pub video: Option<PathBuf>,
    /// Only on this graphics card, when the person chose one.
    pub card: Name,
    /// How many bytes results may take in the memory of its process and on the disk.
    pub limits: [u64; 2],
    pub servers: Arc<[Name]>,
    /// The scripts of the scene that may run with it.
    pub scripts: Arc<[Name]>,
    /// At most so often its process writes down how far a picture is, in seconds.
    pub every: f64,
}

/// How far a final is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// Its turn comes.
    #[default]
    Waits,
    Renders,
    Paused,
    /// Its process is gone, with the PC or by force. It goes on when somebody says so.
    BrokenOff,
    /// Every picture is in its file.
    Done,
    Stopped,
    /// Some pictures or all could not be made.
    Failed,
}

const STAGES: [(Stage, &str); 7] = [
    (Stage::Waits, "waits"),
    (Stage::Renders, "renders"),
    (Stage::Paused, "paused"),
    (Stage::BrokenOff, "broken off"),
    (Stage::Done, "done"),
    (Stage::Stopped, "stopped"),
    (Stage::Failed, "failed"),
];

impl Stage {
    /// Nothing more comes of it by itself.
    pub fn is_over(self) -> bool {
        matches!(self, Stage::Done | Stage::Stopped | Stage::Failed)
    }

    pub fn word(self) -> &'static str {
        STAGES.iter().find(|(s, _)| *s == self).expect("all are in there").1
    }
}

/// What the process says of a final.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub stage: Stage,
    /// What it does right now, in words.
    pub does: String,
    pub frame: Option<i64>,
    /// Pictures that are in their files, and those that were there before.
    pub done: usize,
    pub skipped: usize,
    pub failed: Vec<(i64, String)>,
    /// Of the picture it is at, from 0 to 1, and samples of each pixel.
    pub part: f64,
    pub samples: f64,
    /// In seconds. None: nobody can know yet.
    pub left: Option<f64>,
    /// How long it worked, in seconds, without pauses.
    pub spent: f64,
    /// Of the graphics card, in bytes.
    pub memory: u64,
    pub card: String,
    /// Bytes it put on the disk to go on from.
    pub kept: u64,
    /// The newest picture.
    pub file: Option<PathBuf>,
    /// What went wrong.
    pub why: String,
}

/// What somebody wants of a final.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub pause: bool,
    pub stop: bool,
}

/// The folder of all finals of a person on this PC.
#[derive(Clone, Debug)]
pub struct Finals(PathBuf);

fn text(path: &Path) -> Value {
    path.to_string_lossy().as_ref().into()
}

pub(super) fn short(all: Vec<(&str, Value)>) -> String {
    let all: Map = all.into_iter().map(|(name, value)| (name.into(), value)).collect();
    Value::Map(all).write_short()
}

/// So long each small file is at least, with spaces. A drive gives files room in blocks of this size, and on Windows a shorter one may have
/// none of its own.
const BLOCK: usize = 4096;

/// Whoever reads it finds the old one or the new one. It is not forced to the disk: this is written every second, and after the PC went
/// down an older one is as good. On a full drive it goes over the old one's text, or nobody would hear that it is full.
pub(super) fn swap(path: &Path, all: Vec<(&str, Value)>) -> Result<()> {
    let fresh = path.with_extension(format!("{}", std::process::id()));
    let mut words = short(all).into_bytes();
    words.resize(words.len().max(BLOCK), b' ');
    if let Err(e) = fs::write(&fresh, &words) {
        let _ = fs::remove_file(&fresh); // half of it
        let over = || {
            let mut file = File::options().write(true).open(path)?;
            file.write_all(&words)?;
            file.set_len(BLOCK as u64) // the old one may have been longer
        };
        if is_full(&e) && words.len() == BLOCK && over().is_ok() {
            return Ok(());
        }
        return Err(e).with_context(|| format!("{} can't be written", path.display()));
    }
    put_over(&fresh, path)
}

pub(super) fn put_over(fresh: &Path, path: &Path) -> Result<()> {
    let mut did = fs::rename(fresh, path);
    for _ in 0..20 {
        if did.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5)); // on Windows somebody may be reading the old one
        did = fs::rename(fresh, path);
    }
    did.with_context(|| format!("{} can't be written", path.display()))
}

/// A value as a person reads it, without its unit.
pub(super) fn text_of(value: &Value) -> String {
    match value {
        Value::List(all) => all.iter().map(text_of).collect::<Vec<_>>().join(", "),
        value if *value == true.into() => "on".into(),
        value if *value == false.into() => "off".into(),
        value => match (value.text(), value.number()) {
            (Some(text), _) => text.to_owned(),
            (_, Some(n)) if n.abs() < 1e-4 || n.abs() > 1e9 => n.to_string(),
            (_, Some(n)) => ((n * 1e4).round() / 1e4).to_string(),
            _ => value.write_short(),
        },
    }
}

/// Whether it says that a drive has no room, or no more for this person.
pub fn is_full(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    matches!(e.kind(), StorageFull | QuotaExceeded)
}

/// None also while somebody is just putting another one there.
pub(super) fn read(path: &Path) -> Option<Map> {
    Value::read(&fs::read_to_string(path).ok()?).ok()?.map().cloned()
}

fn millis() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

impl Finals {
    pub fn new(folder: impl Into<PathBuf>) -> Finals {
        Finals(folder.into())
    }

    pub fn folder(&self) -> &Path {
        &self.0
    }

    pub fn folder_of(&self, id: &str) -> PathBuf {
        self.0.join(id)
    }

    /// A name for the next one: those made later come later.
    pub(crate) fn new_id() -> Name {
        let mut chance = [0; 2];
        getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
        format!("{:013}-{:04x}", millis(), u16::from_le_bytes(chance)).into()
    }

    /// Every final, in the order they get their turn.
    pub fn ids(&self) -> Vec<Name> {
        let all = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut all: Vec<Name> = all
            .filter(|f| f.path().join(FINAL).exists())
            .map(|f| f.file_name().to_string_lossy().as_ref().into())
            .collect();
        let order = read(&self.0.join(ORDER));
        let order = order
            .as_ref()
            .and_then(|all| all.get("order"))
            .and_then(Value::list)
            .unwrap_or_default();
        let place = |id: &Name| order.iter().position(|o| o.text() == Some(id)).unwrap_or(usize::MAX);
        all.sort_by_key(|id| (place(id), id.clone()));
        all
    }

    pub(crate) fn set_order(&self, ids: &[Name]) -> Result<()> {
        let ids = Value::List(ids.iter().map(|id| id.as_ref().into()).collect());
        swap(&self.0.join(ORDER), vec![("order", ids)])
    }

    /// Puts it on the disk, whole or not at all.
    pub fn add(&self, one: &Final, scene: &Scene) -> Result<()> {
        let folder = self.folder_of(&one.id);
        fs::create_dir_all(&folder)?;
        write_whole(
            &folder.join(SCENE),
            &mut orrastra_nodes::with_tiles(scene).write().as_bytes(),
        )?;
        let path = |path: &Option<PathBuf>| path.as_deref().map_or(Value::Null, text);
        let all = vec![
            ("title", one.title.as_ref().into()),
            ("home", path(&one.home)),
            ("beside", path(&one.beside)),
            ("eye", one.eye.map_or(Value::Null, |e| e.write())),
            ("camera", one.camera.as_deref().map_or(Value::Null, Value::from)),
            ("frames", Value::List(one.frames.iter().map(|f| (*f).into()).collect())),
            ("still", one.still.into()),
            ("output", text(&one.output)),
            ("renders", one.renders.into()),
            ("video", path(&one.video)),
            ("card", one.card.as_ref().into()),
            (
                "limits",
                Value::List(one.limits.iter().map(|b| (*b as i64).into()).collect()),
            ),
            ("every", one.every.into()),
            (
                "servers",
                Value::List(one.servers.iter().map(|s| s.as_ref().into()).collect()),
            ),
            (
                "scripts",
                Value::List(one.scripts.iter().map(|s| s.as_ref().into()).collect()),
            ),
        ];
        // they are there from the start, so on a full drive they can be written over
        self.want(&one.id, Wanted::default())?;
        self.say(&one.id, &Progress::default())?;
        // last: without it there is no final
        write_whole(&folder.join(FINAL), &mut short(all).as_bytes())
    }

    pub fn get(&self, id: &str) -> Option<Final> {
        let all = read(&self.folder_of(id).join(FINAL))?;
        let path = |name| all.text(name).map(|t| PathBuf::from(&**t));
        let list = |name| all.get(name).and_then(Value::list);
        Some(Final {
            id: id.into(),
            title: all.text("title")?.clone(),
            home: path("home"),
            beside: path("beside"),
            eye: all.get("eye").and_then(Eye::read),
            camera: all.text("camera").cloned(),
            frames: list("frames")?
                .iter()
                .filter_map(|f| Some(f.number()? as i64))
                .collect(),
            still: all.get("still") == Some(&true.into()),
            output: path("output")?,
            renders: all.get("renders") != Some(&false.into()),
            video: path("video"),
            card: all.text("card")?.clone(),
            limits: all.get("limits")?.numbers::<2>()?.map(|b| b as u64),
            every: all.get("every")?.number()?,
            servers: list("servers")?.iter().filter_map(|s| Some(s.text()?.into())).collect(),
            scripts: list("scripts")?.iter().filter_map(|s| Some(s.text()?.into())).collect(),
        })
    }

    /// The scene as it was.
    pub fn scene(&self, one: &Final) -> Result<Scene> {
        let text = fs::read_to_string(self.scene_file(&one.id)).context("The scene of this render is gone")?;
        let mut scene = Scene::read(&text)?;
        scene.set_home(one.home.as_deref());
        Ok(scene)
    }

    pub(crate) fn scene_file(&self, id: &str) -> PathBuf {
        self.folder_of(id).join(SCENE)
    }

    pub fn wanted(&self, id: &str) -> Wanted {
        let all = read(&self.folder_of(id).join(ASKED)).unwrap_or_default();
        let is = |name| all.get(name) == Some(&true.into());
        Wanted {
            pause: is("pause"),
            stop: is("stop"),
        }
    }

    pub(crate) fn want(&self, id: &str, wanted: Wanted) -> Result<()> {
        let all = vec![("pause", wanted.pause.into()), ("stop", wanted.stop.into())];
        swap(&self.folder_of(id).join(ASKED), all)
    }

    pub fn progress(&self, id: &str) -> Option<Progress> {
        let all = read(&self.folder_of(id).join(SAID))?;
        let number = |name| all.get(name).and_then(Value::number);
        let said = |name| all.text(name).map(|t| t.to_string()).unwrap_or_default();
        let failed = all.get("failed").and_then(Value::list).unwrap_or_default();
        let failed = failed.iter().filter_map(|f| {
            let [frame, why] = f.list()? else { return None };
            Some((frame.number()? as i64, why.text()?.to_owned()))
        });
        Some(Progress {
            stage: STAGES.iter().find(|(_, word)| *word == said("stage"))?.0,
            does: said("does"),
            frame: number("frame").map(|f| f as i64),
            done: number("done")? as usize,
            skipped: number("skipped")? as usize,
            failed: failed.collect(),
            part: number("part")?,
            samples: number("samples")?,
            left: number("left"),
            spent: number("spent")?,
            memory: number("memory")? as u64,
            card: said("card"),
            kept: number("kept")? as u64,
            file: all.text("file").map(|t| PathBuf::from(&**t)),
            why: said("why"),
        })
    }

    pub fn say(&self, id: &str, now: &Progress) -> Result<()> {
        // the log has all of it, and here it has to fit on a full drive too
        let short = |why: &str| Value::from(why.chars().take(500).collect::<String>().as_str());
        let failed = now.failed.iter();
        let failed = failed.map(|(frame, why)| Value::List([(*frame).into(), short(why)].into()));
        let all = vec![
            ("stage", now.stage.word().into()),
            ("does", now.does.as_str().into()),
            ("frame", now.frame.map_or(Value::Null, Value::from)),
            ("done", (now.done as i64).into()),
            ("skipped", (now.skipped as i64).into()),
            ("failed", Value::List(failed.collect())),
            ("part", now.part.into()),
            ("samples", now.samples.into()),
            ("left", now.left.map_or(Value::Null, Value::from)),
            ("spent", now.spent.into()),
            ("memory", (now.memory as i64).into()),
            ("card", now.card.as_str().into()),
            ("kept", (now.kept as i64).into()),
            ("file", now.file.as_deref().map_or(Value::Null, text)),
            ("why", short(&now.why)),
        ];
        swap(&self.folder_of(id).join(SAID), all)
    }

    /// Adds a line to what it did.
    pub fn log(&self, id: &str, line: &str) {
        let file = File::options().create(true).append(true).open(self.log_file(id));
        let _ = file.and_then(|mut f| writeln!(f, "{line}")); // a log is not worth a picture
    }

    pub fn log_file(&self, id: &str) -> PathBuf {
        self.folder_of(id).join(LOG)
    }

    /// Lets go of what only a final that goes on needs. What it was stays.
    pub fn settle(&self, id: &str) {
        for file in fs::read_dir(self.folder_of(id)).into_iter().flatten().flatten() {
            if ![FINAL, SAID, ASKED, LOG, MADE].contains(&&*file.file_name().to_string_lossy()) {
                let path = file.path();
                let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path)); // it goes with the folder at the latest
            }
        }
    }

    /// Which frames of it are in their files, by its own doing.
    pub fn made(&self, id: &str) -> Vec<i64> {
        let all = fs::read_to_string(self.folder_of(id).join(MADE)).unwrap_or_default();
        // one that was made again, as it was gone, stands there twice
        let mut seen = HashSet::new();
        let frames = all.lines().filter_map(|l| l.parse().ok());
        frames.filter(|f| seen.insert(*f)).collect()
    }

    pub fn has_made(&self, id: &str, frame: i64) -> Result<()> {
        let path = self.folder_of(id).join(MADE);
        let mut file = File::options().create(true).truncate(false).write(true).open(path)?;
        let before = file.seek(SeekFrom::End(0))?;
        let did = file.write_all(format!("{frame}\n").as_bytes());
        if did.is_err() {
            file.set_len(before)?; // on a full drive half the number may be there, and the next try would come behind it
        }
        Ok(did?)
    }

    /// The two files that hold how far a picture is, in turn.
    pub fn sums_files(&self, id: &str) -> [PathBuf; 2] {
        ["sums-0", "sums-1"].map(|name| self.folder_of(id).join(name))
    }

    /// Holds a picture of an animation that waits for those beside it, as the files above do.
    pub fn waits_file(&self, id: &str, frame: i64) -> PathBuf {
        self.folder_of(id).join(format!("{WAITS}{frame}"))
    }

    /// Lets go of all that only saves time when a final goes on.
    pub(crate) fn forget_sums(&self, id: &str) {
        for file in fs::read_dir(self.folder_of(id)).into_iter().flatten().flatten() {
            if file.file_name().to_string_lossy().starts_with(WAITS) {
                let _ = fs::remove_file(file.path());
            }
        }
        for file in self.sums_files(id) {
            let _ = fs::remove_file(file); // most often it is not there
        }
    }

    pub(crate) fn remove(&self, id: &str) -> Result<()> {
        let folder = self.folder_of(id);
        let one = self.get(id);
        fs::remove_file(folder.join(FINAL)).context("This render is gone already")?;
        if let Some(frame) = self.progress(id).and_then(|p| p.frame) {
            // its process may have been ended while it wrote this one or one of those before, of which two may wait for it
            let frames = one.iter().flat_map(|one| {
                let at = one.frames.iter().position(|f| *f == frame).unwrap_or(0);
                one.frames[at.saturating_sub(5)..one.frames.len().min(at + 2)]
                    .iter()
                    .map(|f| one.file(*f))
            });
            for place in frames.flat_map(|place| [place.with_extension("png"), place]) {
                let _ = fs::remove_file(unfinished(&place, id)); // most often there is none
            }
        }
        let _ = fs::remove_dir_all(folder); // without its first file it is none, whatever else stays
        Ok(())
    }

    /// Marks that a hand moves in the window, so that whoever renders makes room.
    pub(crate) fn hand_moves(&self) {
        let _ = fs::write(self.0.join(HAND), millis().to_string()); // it only makes the window smoother
    }

    /// Whether a hand moved so shortly ago. What was written long ago means nothing, whoever wrote it.
    pub fn hand_moved(&self, within: Duration) -> bool {
        self.was(HAND, within)
    }

    /// Marks that a render window is open, so that pictures are shown while they come.
    pub(crate) fn watches(&self) {
        let _ = fs::write(self.0.join(WATCHED), millis().to_string()); // without it there is a picture at the end
    }

    /// Whether somebody looked so shortly ago.
    pub fn watched(&self, within: Duration) -> bool {
        self.was(WATCHED, within)
    }

    fn was(&self, mark: &str, within: Duration) -> bool {
        let at = fs::read_to_string(self.0.join(mark))
            .ok()
            .and_then(|t| t.trim().parse::<u128>().ok());
        at.is_some_and(|at| millis().abs_diff(at) < within.as_millis())
    }

    /// Said before the process is started: on a slow PC it takes a while until it holds its turn, and a window that opens
    /// meanwhile must not take its renders for broken off.
    pub fn starts(&self) -> Result<()> {
        fs::create_dir_all(&self.0)?;
        Ok(fs::write(self.0.join(STARTING), millis().to_string())?)
    }

    /// The process holds its turn.
    pub fn has_started(&self) {
        let _ = fs::remove_file(self.0.join(STARTING)); // it may have been gone
    }

    pub fn is_starting(&self) -> bool {
        let at = fs::read_to_string(self.0.join(STARTING)).ok();
        let at = at.and_then(|t| t.trim().parse::<u128>().ok());
        at.is_some_and(|at| millis().abs_diff(at) < STARTS_WITHIN.as_millis())
    }

    /// Takes the turn of going through all finals. None while another process has it.
    pub fn go(&self) -> Result<Option<File>> {
        fs::create_dir_all(&self.0)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.0.join(GOING))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e).context("Orrastra can't tell whether it renders already"),
        }
    }

    pub fn is_going(&self) -> bool {
        self.0.join(GOING).exists() && matches!(self.go(), Ok(None))
    }

    /// The next one to render.
    pub fn next(&self) -> Option<Name> {
        self.ids().into_iter().find(|id| {
            let over = self.progress(id).is_some_and(|p| p.stage.is_over());
            !over && self.wanted(id) == Wanted::default()
        })
    }
}

/// The file a picture grows in beside its place until it is whole. It goes by the final and not by the process: when that is ended, the next
/// one of the same final writes over what it left.
pub fn unfinished(place: &Path, id: &str) -> PathBuf {
    let name = place.file_name().unwrap_or_default().to_string_lossy();
    place.with_file_name(format!(".{name}.{id}"))
}

impl Final {
    pub fn file(&self, frame: i64) -> PathBuf {
        file_of(&self.output, frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_final_reads_back_as_it_was_written() {
        let folder = tempfile::tempdir().unwrap();
        let finals = Finals::new(folder.path().join("renders"));
        let one = Final {
            id: Finals::new_id(),
            title: "Hall \"2\"".into(),
            home: Some("/films/ü".into()),
            beside: None,
            camera: Some("wide".into()),
            eye: Some(Eye {
                at: [1.0, 2.0, 1.0 / 3.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                half: 0.36,
                flat: true,
            }),
            frames: [-1, 3, 7].into(),
            still: false,
            output: "/films/ü/a_####.exr".into(),
            renders: false,
            video: Some("/films/ü/a.mov".into()),
            card: "".into(),
            limits: [5 << 30, 6 << 30],
            servers: ["nas".into()].into(),
            scripts: ["Set \"up\"".into()].into(),
            every: 300.0,
        };
        finals.add(&one, &Scene::new()).unwrap();
        assert_eq!(finals.get(&one.id), Some(one.clone()));
        let now = Progress {
            stage: Stage::Paused,
            does: "Paused".into(),
            frame: Some(3),
            done: 1,
            failed: vec![(-1, "No light".into())],
            left: Some(12.5),
            file: Some("/a.exr".into()),
            ..Default::default()
        };
        finals.say(&one.id, &now).unwrap();
        assert_eq!(finals.progress(&one.id), Some(now));
        let later = Final {
            id: "9".into(),
            ..one.clone()
        };
        finals.add(&later, &Scene::new()).unwrap();
        assert_eq!(finals.next(), Some(one.id.clone()));
        finals.set_order(std::slice::from_ref(&later.id)).unwrap();
        assert_eq!(finals.next(), Some(later.id.clone()));
        finals
            .want(
                &later.id,
                Wanted {
                    pause: true,
                    stop: false,
                },
            )
            .unwrap();
        assert_eq!(finals.next(), Some(one.id));
        let first = finals.go().unwrap();
        assert!(first.is_some() && finals.go().unwrap().is_none() && finals.is_going());
        drop(first);
        assert!(!finals.is_going());
    }
}
