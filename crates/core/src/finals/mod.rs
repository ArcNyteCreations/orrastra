// SPDX-License-Identifier: GPL-3.0-or-later
//! Finals: pictures that are rendered into files by a process of their own (`crates/output`), one after the other, whatever becomes of the
//! window. Here is the window's side: what is asked for is looked at, put on the disk and begun, and how far it is gets known.

mod kept;
mod names;
mod record;
mod slots;
mod video;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use orrastra_nodes::camera::{self, Camera};
use orrastra_scene::{Kind, Map, Name, Scene, Value, outside::Looker, render_settings};
use orrastra_store::{Share, drive, size};

use crate::commands::cameras::find as find_camera;
use crate::desk::file_name;
use crate::edit::checked;
use crate::{Desk, State, lock, memory};

pub use kept::{KeptPicture, how_made, made_apart};
pub use names::{Format, file_of, frames_in, is_whole};
pub use record::{Eye, Final, Finals, Progress, Stage, Wanted, is_full, unfinished};
pub(crate) use slots::SlotAct;
pub use slots::{SLOTS, Slot, Slots};
pub use video::{Codec, encoder, sound as sound_of_video, step};

/// The word a program is started with to render. Whoever has a `main` looks for it before anything else.
pub const RENDER: &str = "--render";
/// In the folder of what belongs to this PC.
const FOLDER: &str = "renders";
/// How often it looks how far the processes are while one goes.
const LOOK: Duration = Duration::from_millis(200);
/// After a hand moved, whoever renders makes room for so long.
pub const HAND_RESTS: Duration = Duration::from_millis(400);
/// So many finals that are over stay in the list.
const OLD: usize = 50;

/// What somebody asks to have rendered. What is left out goes by the scene.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub still: bool,
    /// Of a still.
    pub frame: Option<f64>,
    /// Of an animation, as a person writes them.
    pub frames: Option<String>,
    pub eye: Option<Eye>,
    /// By its name or id, in place of the ones the scene cuts to.
    pub camera: Option<Name>,
    /// One of several renders of the same frames: its files carry this, the name of its camera.
    pub take: Option<Name>,
    /// In place of what the scene says.
    pub settings: Map,
    /// Also when files are missing that the scene uses.
    pub anyway: bool,
    /// Nothing but what is picked is seen.
    pub picked: bool,
    /// Renders nothing, and makes a video of pictures that are there.
    pub video_of: Option<VideoOf>,
}

/// Which pictures a video is made of.
#[derive(Clone, Debug)]
pub enum VideoOf {
    /// As the setting *Render File* names them, or one of them by its name. Empty: what that setting says.
    Named(Name),
    /// Those of a render: their files, with `#` for the frame, and all the frames it was asked for.
    Of(PathBuf, Arc<[i64]>),
}

impl Wish {
    /// Sets a render setting for this once, from what somebody typed.
    pub fn set(&mut self, id: &str, typed: &str) -> Result<()> {
        let setting = render_settings().iter().find(|(_, s)| *s.id == *id);
        let (_, setting) = setting.with_context(|| {
            let all: Vec<&str> = render_settings().iter().map(|(_, s)| &*s.id).collect();
            format!("There is no render setting {id}. There are {}", all.join(", "))
        })?;
        let value = match setting.kind {
            Kind::Text => typed.into(),
            _ => Value::read(typed).unwrap_or_else(|_| typed.into()),
        };
        self.settings.set(
            id,
            checked(setting, value).with_context(|| format!("{} can't be {typed}", setting.name))?,
        );
        Ok(())
    }
}

/// A final and how far it is.
#[derive(Clone, Debug, PartialEq)]
pub struct FinalNow {
    pub of: Arc<Final>,
    pub now: Progress,
    pub wanted: Wanted,
}

/// What a person does with a final that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Pause,
    GoOn,
    Stop,
    /// Before the one it comes after now.
    Sooner,
    Remove,
}

enum Message {
    Look,
    /// It is on the disk, and begins when its turn comes.
    Added(Name),
    Do(Name, Act),
    /// To a slot, by its place.
    Slot(usize, SlotAct),
}

/// What the window knows of all finals.
pub(crate) struct FinalsShown {
    to: Sender<Message>,
    /// None without a place on the disk.
    finals: Option<Finals>,
    shown: Mutex<Arc<[FinalNow]>>,
    slots: Mutex<Arc<Slots>>,
    /// When a render window was looked at last, in milliseconds since this began.
    watched: AtomicU64,
    /// How often a person here had something rendered.
    asked: AtomicU64,
    /// When a hand moved last, in milliseconds since this began.
    hand: AtomicU64,
    began: Instant,
    /// So many were asked for and are not in the list yet.
    coming: AtomicUsize,
}

struct Manager {
    desk: Desk,
    finals: Finals,
    /// What the process may take of our memory while it lives.
    share: Option<Share>,
    /// Finals this window saw at work, whose end it tells.
    seen: Vec<Name>,
    /// Finals that a person here had go on, or begin.
    begun: Vec<Name>,
    /// Those that were there before this window. Only until they were looked at.
    old: Vec<Name>,
    hand: u64,
    watched: u64,
    looked: bool,
    /// That all slots are locked was said.
    told_full: bool,
    tries: usize,
}

impl Desk {
    /// All finals that are there, in the order they get their turn. Takes no time.
    pub fn finals(&self) -> Arc<[FinalNow]> {
        lock(&self.shared.finals.shown).clone()
    }

    /// A hand moves something in the window, so everybody else is to make room for a moment.
    pub fn hand_moves(&self) {
        let finals = &self.shared.finals;
        finals
            .hand
            .store(finals.began.elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
    }

    /// The pictures of the last renders, for the render window. Takes no time.
    pub fn slots(&self) -> Arc<Slots> {
        lock(&self.shared.finals.slots).clone()
    }

    /// Where the picture of a slot is, to be read with [`KeptPicture::read`].
    pub fn slot_file(&self, slot: &Slot) -> Option<PathBuf> {
        Some(self.shared.finals.finals.as_ref()?.picture_file(slot.of.as_ref()?))
    }

    /// A render window is looked at, so pictures are to be shown while they come.
    pub fn watches_renders(&self) {
        let finals = &self.shared.finals;
        let now = finals.began.elapsed().as_millis() as u64 + 1;
        finals.watched.store(now, Ordering::Relaxed);
    }

    /// Counts how often a person here had pictures rendered, and not a script.
    pub fn renders_asked(&self) -> u64 {
        self.shared.finals.asked.load(Ordering::Relaxed)
    }

    /// Has pictures rendered, all of these or none. Looks first whether they can be, in a job, and says where they go.
    pub(crate) fn render(&self, state: &State, wishes: Vec<Wish>) {
        let state = state.clone();
        self.shared.finals.coming.fetch_add(wishes.len(), Ordering::AcqRel);
        self.quietly(move |desk| {
            let all = desk.add_finals(&state, &wishes)?;
            if all.iter().any(|one| one.renders) {
                desk.shared.finals.asked.fetch_add(1, Ordering::Relaxed);
                desk.wake();
            }
            let first = all
                .first()
                .map(|one| one.video.as_ref().filter(|_| !one.renders).unwrap_or(&one.output));
            let more = if all.len() > 1 {
                format!(", and {} more", all.len() - 1)
            } else {
                String::new()
            };
            if let Some(place) = first {
                let why = match state.place() {
                    Some(_) => "",
                    None => ". This scene isn't saved yet: after that, pictures go beside its file",
                };
                desk.note(&format!("It goes into {}{more}{why}", place.display()));
            }
            Ok(())
        });
    }

    /// The same for a script, which waits until they are in the list and hears why not.
    pub(crate) fn render_now(&self, state: &State, wishes: &[Wish]) -> Result<Vec<Name>> {
        self.shared.finals.coming.fetch_add(wishes.len(), Ordering::AcqRel);
        let added = self.add_finals(state, wishes)?;
        // the list is kept by a thread of its own
        let until = Instant::now() + Duration::from_secs(10);
        while self.shared.finals.coming.load(Ordering::Acquire) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(added.into_iter().map(|one| one.id).collect())
    }

    /// Puts them into the list. They are counted as coming already, and counted off here or where they arrive.
    fn add_finals(&self, state: &State, wishes: &[Wish]) -> Result<Vec<Final>> {
        let shown = &self.shared.finals;
        let mut added = vec![];
        let mut add = || {
            let finals = shown
                .finals
                .as_ref()
                .context("Renders need a place on the disk, and this Orrastra has none")?;
            let all = wishes.iter().map(|wish| self.final_of(state, wish));
            for (one, scene) in all.collect::<Result<Vec<_>>>()? {
                finals.add(&one, &scene)?;
                if state.place().is_none() {
                    self.hand_frames(state.opened, &finals.scene_file(&one.id)); // what was simulated so far goes along
                }
                let _ = shown.to.send(Message::Added(one.id.clone()));
                added.push(one);
            }
            Ok(())
        };
        let did: Result<()> = add();
        shown.coming.fetch_sub(wishes.len() - added.len(), Ordering::AcqRel);
        did.map(|()| added)
    }

    /// For a program without a window too: what is to be rendered, and the scene it is of.
    pub fn final_of(&self, state: &State, wish: &Wish) -> Result<(Final, Scene)> {
        let mut scene = state.scene.clone();
        for (id, value) in wish.settings.iter() {
            scene.set_render(id, value.clone());
        }
        if wish.picked {
            ensure!(!state.picked.is_empty(), "Nothing is picked");
            scene.render_only(state.picked.iter());
        }
        let said = |id| scene.render_setting(id).text().unwrap_or_default().to_owned();
        let is = |id| *scene.render_setting(id) == true.into();
        if is("burn_in") {
            video::known_words(&said("burn_what"))?;
        }
        if let Some(of) = &wish.video_of {
            return Ok((self.video_of(state, &scene, of, wish.anyway)?, scene));
        }
        let frames = match wish.still {
            true => vec![wish.frame.or(self.frame()).unwrap_or(scene.frames()[0]).round() as i64],
            false => frames_of(&scene, wish.frames.as_deref().unwrap_or(&said("frame_list")))?,
        };
        ensure!(!frames.is_empty(), "There are no frames to render");
        let first = frames[0] as f64;
        let camera = match (&wish.eye, &wish.camera) {
            (Some(_), _) => None,
            (None, Some(named)) => Some(find_camera(state, named, first)?),
            (None, None) => Some(camera::in_use(&scene, first).with_context(|| {
                if !camera::cameras(&scene).is_empty() {
                    "None of the cameras here is chosen. Take Camera > Use Camera"
                } else {
                    "Rendering needs a camera, and this scene has none. Take Add > Camera, or Render > Render View"
                }
            })?),
        };
        let known = camera::cameras(&scene);
        let seen = known.iter().find(|c| Some(c.id) == camera.as_ref());
        let words = words(state.place(), wish.take.as_deref().or(seen.map(|c| &**c.name)));
        let text = match wish.take {
            Some(_) => names::of_takes(&said("output")),
            None => said("output"),
        };
        let home = self.home_of_pictures(state);
        let output = names::output(&text, home.as_deref(), &words, frames.len() > 1)?;
        let files = frames.iter().map(|f| file_of(&output, *f));
        may_write(&output)?;
        if !is("overwrite") && files.clone().all(|f| f.exists()) {
            bail!("Every file is there already. Turn on Overwrite to render over them, or take Render > Make Video");
        }
        let video = match is("video") && !wish.still {
            true => {
                let text = match wish.take {
                    Some(_) if !said("video_file").trim().is_empty() => names::of_takes(&said("video_file")),
                    _ => said("video_file"),
                };
                let place = names::of_video(&text, &output, home.as_deref(), &words, Codec::of(&scene))?;
                video::may_be_made(&scene, size_of(&scene, seen))?;
                video::may_replace(&place)?;
                if !is("overwrite") && place.exists() {
                    bail!(
                        "{} is there already. Give the video another name under Video File, or turn off Make a Video and take Render > Make Video later",
                        place.display()
                    );
                }
                may_write(&place)?;
                Some(place)
            }
            false => None,
        };
        if !wish.anyway
            && let Some((need, free)) = too_much(&scene, seen, &output, frames.len())?
        {
            bail!(
                "The drive has {} free, and these pictures need about {}. Make room, or turn on Render Anyway: it waits for room when the drive is full",
                size(free),
                size(need)
            );
        }
        let missing = missing(&scene);
        if !missing.is_empty() && !wish.anyway {
            let some: Vec<&str> = missing.iter().take(5).map(|m| &**m).collect();
            let more = missing.len() - some.len();
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            bail!(
                "Files are missing that this scene uses: {}{more}. Find them with File > Find Missing Files, or turn on Render Anyway",
                some.join(", ")
            );
        }
        let title = state.place().map_or("untitled".into(), name_of);
        let one = Final {
            title: match &wish.take {
                Some(take) => format!("{title}, {take}").as_str().into(),
                None => title.as_str().into(),
            },
            eye: wish.eye,
            camera: wish.camera.as_ref().and(camera),
            still: wish.still,
            video,
            scripts: self.scripts_with_render(&scene).into(),
            ..self.plain_final(state, frames, output)
        };
        Ok((one, scene))
    }

    /// The folder that the names of pictures begin in: that of the scene, or one among the person's pictures before there is that.
    fn home_of_pictures(&self, state: &State) -> Option<PathBuf> {
        let home = state.scene.home().map(Into::into);
        home.or_else(|| Some(self.folders()?.pictures()))
    }

    /// Where the picture of this frame goes by the scene's settings, to be shown beside them. Asks no disk.
    pub fn output_now(&self, state: &State, frame: f64) -> Result<String> {
        let scene = &state.scene;
        let used = camera::in_use(scene, frame);
        let known = camera::cameras(scene);
        let name = known.iter().find(|c| Some(c.id) == used.as_ref()).map(|c| &**c.name);
        let text = scene.render_setting("output").text().unwrap_or_default();
        let home = self.home_of_pictures(state);
        let file = names::example(text, home.as_deref(), &words(state.place(), name), frame.round() as i64)?;
        let (folder, file) = file.rsplit_once(['/', '\\']).unwrap_or(("", &file));
        Ok(format!("In an animation: {file} in {folder}"))
    }

    /// A final that says nothing but which files, and what is the same for all of this PC.
    fn plain_final(&self, state: &State, frames: Vec<i64>, output: PathBuf) -> Final {
        let [memory, disk] = memory::limits(&self.preferences());
        Final {
            id: Finals::new_id(),
            title: "".into(),
            home: state.scene.home().map(Into::into),
            beside: state.place().map(Into::into),
            eye: None,
            camera: None,
            frames: frames.into(),
            still: false,
            output,
            renders: true,
            video: None,
            card: self.preferences().text("graphics_card"),
            limits: [(memory / 2).max(1 << 30), disk],
            every: self.preferences().number("render_saves") * 60.0,
            scripts: [].into(),
            servers: self
                .preferences()
                .text("servers")
                .split(',')
                .map(|s| s.trim().into())
                .collect(),
        }
    }

    /// Of pictures that are there, however they came there.
    fn video_of(&self, state: &State, scene: &Scene, of: &VideoOf, anyway: bool) -> Result<Final> {
        let said = |id| scene.render_setting(id).text().unwrap_or_default();
        let used = camera::in_use(scene, scene.frames()[0].round());
        let known = camera::cameras(scene);
        let camera = known.iter().find(|c| Some(c.id) == used.as_ref()).map(|c| &**c.name);
        let words = words(state.place(), camera);
        let (output, mut frames) = match of {
            VideoOf::Named(text) if text.trim().is_empty() => {
                names::pictures_there(said("output"), scene.home(), &words)?
            }
            VideoOf::Named(text) => names::pictures_there(text, scene.home(), &words)?,
            VideoOf::Of(files, _) => (files.clone(), names::frames_there(files)?),
        };
        // a damaged picture counts as a missing one
        let mut missing = video::missing(&frames);
        let there = frames.len();
        let (whole, damaged): (Vec<i64>, Vec<i64>) =
            frames.into_iter().partition(|f| is_whole(&names::file_of(&output, *f)));
        frames = whole;
        let damaged_too = !damaged.is_empty();
        match of {
            VideoOf::Of(_, asked) => missing = asked.iter().copied().filter(|f| !frames.contains(f)).collect(),
            VideoOf::Named(_) => missing.extend(damaged),
        }
        missing.sort();
        ensure!(
            !frames.is_empty(),
            "All {there} pictures in {} are damaged",
            output.display()
        );
        if !missing.is_empty() && !anyway {
            let some: Vec<String> = missing.iter().take(8).map(i64::to_string).collect();
            let more = if missing.len() > 8 { " and more" } else { "" };
            bail!(
                "These frames are missing{} in {}: {}{more}. Render them first, or turn on Make It Anyway: then the picture before stays until the next",
                if damaged_too { " or damaged" } else { "" },
                output.display(),
                some.join(", ")
            );
        }
        let place = names::of_video(said("video_file"), &output, scene.home(), &words, Codec::of(scene))?;
        video::may_be_made(scene, [u32::MAX; 2])?; // how large they are is seen when they are read
        video::may_replace(&place)?;
        if place.exists() && *scene.render_setting("overwrite") != true.into() {
            bail!("{} is there already. Turn on Overwrite to replace it", place.display());
        }
        may_write(&place)?;
        Ok(Final {
            title: words.scene.as_str().into(),
            renders: false,
            video: Some(place),
            ..self.plain_final(state, frames, output)
        })
    }

    /// Whether none is at work or waits its turn, nor was just asked for.
    pub(crate) fn finals_rest(&self) -> bool {
        let coming = self.shared.finals.coming.load(Ordering::Acquire) > 0;
        !coming
            && !self
                .finals()
                .iter()
                .any(|f| matches!(f.now.stage, Stage::Renders | Stage::Waits))
    }

    pub(crate) fn do_with_final(&self, id: &Name, act: Act) {
        let _ = self.shared.finals.to.send(Message::Do(id.clone(), act));
    }

    /// `at`: its place, from 0.
    pub(crate) fn do_with_slot(&self, at: usize, act: SlotAct) {
        let _ = self.shared.finals.to.send(Message::Slot(at, act));
    }
}

/// What stands for the words in the name of a file. Without a camera it is the view. A scene without a file says when
/// it was: each picture of it is a new one, and none asks whether it may take the place of the last.
fn words(file: Option<&Path>, camera: Option<&str>) -> names::Words {
    let [year, month, day, hour, minute, second] = crate::performance::clock();
    let date = format!("{year}-{month:02}-{day:02}");
    names::Words {
        scene: file.map_or_else(|| format!("untitled {date} {hour:02}.{minute:02}.{second:02}"), name_of),
        camera: camera.unwrap_or("view").into(),
        date,
    }
}

fn name_of(file: &Path) -> String {
    file.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// This moment on the person's clock: the date, and the time.
pub fn now_in_words() -> [String; 2] {
    let [year, month, day, hour, minute, _] = crate::performance::clock();
    [format!("{year}-{month:02}-{day:02}"), format!("{hour:02}:{minute:02}")]
}

/// The frames of an animation: those written down, or all of the scene.
fn frames_of(scene: &Scene, list: &str) -> Result<Vec<i64>> {
    if !list.trim().is_empty() {
        return frames_in(list);
    }
    let [first, last] = scene.frames().map(|f| f.round() as i64);
    ensure!(first <= last, "The start frame is larger than the end frame");
    let step = scene.render_setting("frame_step").number().unwrap_or(1.0).max(1.0);
    Ok((first..=last).step_by(step as usize).collect())
}

/// Before anything is worked out: no folder and no right to write there cost a night otherwise.
fn may_write(output: &Path) -> Result<()> {
    let folder = output.parent().context("Say in which folder the pictures go")?;
    let name = folder.display();
    std::fs::create_dir_all(folder).with_context(|| format!("The folder {name} can't be made"))?;
    // a name of its own each time: two renders are looked at side by side, and Windows refuses a file that the other is just deleting
    static LOOKS: AtomicU64 = AtomicU64::new(0);
    let look = LOOKS.fetch_add(1, Ordering::Relaxed);
    let probe = folder.join(format!(".orrastra-{}-{look}", std::process::id()));
    let did = std::fs::write(&probe, "x");
    let _ = std::fs::remove_file(&probe);
    did.with_context(|| format!("Nothing can be written into {name}"))
}

/// How large the pictures of this camera get.
fn size_of(scene: &Scene, camera: Option<&Camera>) -> [u32; 2] {
    let own = |id| camera.and_then(|c| c.node.setting(id)).unwrap_or(&Value::Null);
    let share = scene.render_setting("percent").number().unwrap_or(100.0) / 100.0;
    camera::size(scene, own("width"), own("height")).map(|s| (f64::from(s) * share).round().max(1.0) as u32)
}

/// How much the pictures need and how much is free, when that is surely not enough.
fn too_much(scene: &Scene, camera: Option<&Camera>, output: &Path, frames: usize) -> Result<Option<(u64, u64)>> {
    let is = |id| *scene.render_setting(id) == true.into();
    let [width, height] = size_of(scene, camera).map(f64::from);
    let pixels = width * height;
    // packed, as measured with some grain in the picture; a clean one is smaller
    let each = match Format::of(output)? {
        Format::Exr if is("exr_half") => 4.0,
        Format::Exr => 8.0,
        Format::Jpeg => 0.3,
        Format::Png | Format::Tiff if scene.render_setting("bits").text() == Some("16") => 4.0,
        Format::Png | Format::Tiff => 1.5,
    };
    let exr = Format::of(output)? == Format::Exr;
    let light = 6.0 * each;
    // the picture as it was, and two halves of guides
    let each = if exr && is("denoise") && is("denoising_data") {
        each * 2.0 + 4.0
    } else {
        each
    };
    let more = [("layers", 13.0), ("light_passes", light), ("mattes", 8.0)];
    let each = more
        .iter()
        .filter(|(id, _)| exr && is(id))
        .fold(each, |all, (_, more)| all + more);
    let need = (pixels * each) as u64 * frames as u64;
    let free = output.parent().and_then(drive).map(|d| d.free);
    Ok(free.filter(|free| *free < need).map(|free| (need, free)))
}

fn missing(scene: &Scene) -> Vec<Name> {
    let mut looker = Looker::default();
    scene
        .outside()
        .into_keys()
        .filter(|path| looker.find(path).is_none())
        .collect()
}

impl FinalsShown {
    pub fn new(local: Option<PathBuf>) -> (FinalsShown, impl FnOnce(Desk)) {
        let (to, from) = channel();
        let finals = local.map(|local| Finals::new(local.join(FOLDER)));
        let shown = FinalsShown {
            to,
            finals: finals.clone(),
            shown: Mutex::new([].into()),
            slots: Mutex::default(),
            watched: AtomicU64::new(0),
            asked: AtomicU64::new(0),
            hand: AtomicU64::new(0),
            began: Instant::now(),
            coming: AtomicUsize::new(0),
        };
        let begin = move |desk: Desk| {
            let Some(finals) = finals else { return };
            let old = finals.ids(); // before anyone can ask for another
            let manager = Manager {
                desk,
                old,
                finals,
                share: None,
                seen: vec![],
                begun: vec![],
                hand: 0,
                watched: 0,
                looked: false,
                told_full: false,
                tries: 0,
            };
            std::thread::Builder::new()
                .name("finals".into())
                .spawn(move || manager.run(&from))
                .expect("a thread can start");
        };
        (shown, begin)
    }

    /// Has it look whether something changed.
    pub fn look(&self) {
        let _ = self.to.send(Message::Look);
    }
}

impl Manager {
    fn run(mut self, from: &Receiver<Message>) {
        self.look();
        while !self.desk.over() {
            let busy = self.looked && self.desk.finals().iter().any(|f| !f.now.stage.is_over());
            // the hand is told of at once: that is what a person feels
            let long = if busy {
                Duration::from_millis(30)
            } else {
                Duration::from_secs(2)
            };
            let until = Instant::now() + LOOK;
            let (mut news, mut added) = (!busy, 0);
            loop {
                match from.recv_timeout(long) {
                    Ok(Message::Look) => news = true,
                    Ok(Message::Added(id)) => {
                        self.begun.push(id);
                        (news, added) = (true, added + 1);
                    }
                    Ok(Message::Do(id, act)) => {
                        news = true;
                        if let Err(e) = self.does(&id, act) {
                            self.desk.tell(&format!("{e:#}"), true);
                        }
                    }
                    Ok(Message::Slot(at, act)) => {
                        news = true;
                        let at_work = slots::at_work(&self.desk.finals());
                        if let Err(e) = self.finals.do_with_slot(at, act, &at_work) {
                            self.desk.tell(&format!("{e:#}"), true);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                if busy {
                    self.hand();
                }
                if news || Instant::now() >= until {
                    break;
                }
            }
            self.look();
            self.desk.shared.finals.coming.fetch_sub(added, Ordering::AcqRel);
        }
    }

    fn hand(&mut self) {
        let now = self.desk.shared.finals.hand.load(Ordering::Relaxed);
        if now != self.hand {
            self.hand = now;
            self.finals.hand_moves();
        }
        let now = self.desk.shared.finals.watched.load(Ordering::Relaxed);
        if now != self.watched {
            self.watched = now;
            self.finals.watches();
        }
    }

    fn does(&mut self, id: &Name, act: Act) -> Result<()> {
        let mut wanted = self.finals.wanted(id);
        match act {
            Act::Pause => wanted.pause = true,
            Act::Stop => wanted.stop = true,
            Act::GoOn => {
                wanted = Wanted::default();
                if let Some(mut now) = self.finals.progress(id).filter(|p| p.stage.is_over()) {
                    // stopped or failed: what is there stays, and the rest is tried again
                    (now.stage, now.failed, now.why) = (Stage::Waits, vec![], String::new());
                    self.finals.say(id, &now)?;
                }
                self.begun.push(id.clone());
                self.tries = 0;
            }
            Act::Sooner => {
                let mut ids = self.finals.ids();
                let at = ids.iter().position(|i| i == id).context("This render is gone")?;
                // past one that is still to come, not past what is over
                let over = |id: &Name| self.finals.progress(id).is_some_and(|p| p.stage != Stage::Waits);
                if let Some(before) = (0..at).rev().find(|i| !over(&ids[*i])) {
                    ids.swap(at, before);
                }
                return self.finals.set_order(&ids);
            }
            Act::Remove => {
                let at_work = |p: Progress| !p.stage.is_over() && p.stage != Stage::Waits;
                let at_work = self.finals.is_going() && self.finals.progress(id).is_some_and(at_work);
                ensure!(!at_work, "It is rendering. Stop it first");
                self.finals.remove(id)?;
                self.begun.retain(|b| b != id);
                return Ok(());
            }
        }
        self.finals.want(id, wanted)
    }

    fn look(&mut self) {
        let ids = self.finals.ids();
        let going = !ids.is_empty() && self.finals.is_going();
        // another window started the process, and it is not there yet: nothing of it is broken off
        let coming = !going && self.finals.is_starting();
        let mut undecided = HashSet::new();
        let before = self.desk.finals();
        let mut all = vec![];
        for id in &ids {
            let known = before.iter().find(|f| f.of.id == *id).map(|f| f.of.clone());
            let Some(of) = known.or_else(|| self.finals.get(id).map(Arc::new)) else {
                continue;
            };
            let wanted = self.finals.wanted(id);
            let mut now = self.finals.progress(id).unwrap_or_default();
            let on_its_way = coming && !self.begun.contains(id);
            if on_its_way && self.old.contains(id) {
                undecided.insert(id.clone());
            }
            if !going && !on_its_way && !now.stage.is_over() {
                if self.old.contains(id) && !wanted.stop {
                    // the process would take it along with the next one that is asked for
                    let _ = self.finals.want(
                        id,
                        Wanted {
                            pause: true,
                            stop: false,
                        },
                    );
                }
                now.stage = match wanted {
                    Wanted { stop: true, .. } => Stage::Stopped,
                    Wanted { pause: true, .. } if now.stage == Stage::Paused => Stage::Paused,
                    _ if !self.begun.contains(id) => Stage::BrokenOff,
                    Wanted { pause: true, .. } => Stage::Paused,
                    _ => Stage::Waits,
                };
                if now.stage == Stage::Stopped {
                    let _ = self.finals.say(id, &now); // nobody else is there to say so
                }
            }
            all.push(FinalNow { of, now, wanted });
        }
        self.tell(&all);
        self.start(&all, going);
        self.tidy(&all);
        self.slots(&all);
        let all: Arc<[FinalNow]> = all.into();
        if all != before {
            *lock(&self.desk.shared.finals.shown) = all;
            self.desk.wake();
        }
        self.looked = true;
        self.old.retain(|id| undecided.contains(id));
    }

    fn slots(&mut self, all: &[FinalNow]) {
        let slots = self.finals.keep_slots(all);
        if slots.full && !self.told_full {
            let text =
                "All slots of the render window are locked, so this render has none. Its file is where it should be";
            self.desk.note(text);
        }
        self.told_full = slots.full;
        if slots != *self.desk.slots() {
            *lock(&self.desk.shared.finals.slots) = Arc::new(slots);
            self.desk.wake();
        }
    }

    /// Starts the process that goes through them, when there is something for it.
    fn start(&mut self, all: &[FinalNow], going: bool) {
        if going {
            self.tries = 0;
            // two at their limits would take more than the PC has
            let memory = all.iter().find(|f| !f.now.stage.is_over()).map(|f| f.of.limits[0]);
            if let (None, Some(memory)) = (&self.share, memory) {
                self.share = self.desk.store().budget().take(memory).ok();
            }
            return;
        }
        self.share = None;
        if self.begun.is_empty() && self.finals.is_starting() {
            return; // another window's is on its way
        }
        if !all.iter().any(|f| f.now.stage == Stage::Waits) {
            return;
        }
        self.tries += 1;
        // it takes a moment until it is there, and one that never comes must not be started for ever
        if self.tries % 25 != 1 {
            return;
        }
        let did = match self.tries {
            ..100 => start(&self.finals),
            _ => Err(anyhow::anyhow!("The process that renders ends as soon as it starts")),
        };
        if let Err(e) = did {
            self.desk.tell(&format!("Nothing can be rendered: {e:#}"), true);
            for one in all.iter().filter(|f| f.now.stage == Stage::Waits) {
                self.begun.retain(|b| *b != one.of.id); // shown as broken off, to be tried again by hand
            }
        }
    }

    /// Says what came to its end, also when that was while no window was open, and what was broken off.
    fn tell(&mut self, all: &[FinalNow]) {
        for one in all {
            let id = &one.of.id;
            let told = self.finals.folder_of(id).join("told");
            match one.now.stage {
                Stage::BrokenOff if !self.looked => {
                    let at = one.now.frame.map(|f| format!(" at frame {f}")).unwrap_or_default();
                    let text = format!(
                        "Rendering {} was broken off{at}. Render > Go On goes on where it was",
                        one.of.title
                    );
                    self.desk.tell(&text, true);
                }
                stage if !stage.is_over() => {
                    if !self.seen.contains(id) {
                        self.seen.push(id.clone());
                        let _ = std::fs::remove_file(told); // it goes on after an end
                    }
                }
                stage if !told.exists() => {
                    let _ = std::fs::write(told, ""); // else it is said again at the next start, no more
                    self.seen.retain(|s| s != id);
                    if stage != Stage::Stopped {
                        self.desk.tell(&one.ended(), stage == Stage::Failed);
                    }
                }
                _ => {}
            }
        }
    }

    fn tidy(&self, all: &[FinalNow]) {
        let over: Vec<&FinalNow> = all.iter().filter(|f| f.now.stage.is_over()).collect();
        for one in &over[..over.len().saturating_sub(OLD)] {
            let _ = self.finals.remove(&one.of.id); // the next look tries again
        }
        // Go On may be asked of any that didn't come to its end, but only for the newest is it worth gigabytes to go on inside a picture
        for one in over.iter().rev().filter(|f| f.now.stage != Stage::Done).skip(1) {
            self.finals.forget_sums(&one.of.id);
        }
    }
}

impl FinalNow {
    /// What there is to say at its end.
    pub fn ended(&self) -> String {
        let (one, now) = (&self.of, &self.now);
        let place = match (&one.video, one.frames.len()) {
            (Some(video), _) if !one.renders => video.clone(),
            (_, 1) => one.file(one.frames[0]),
            _ => one.output.clone(),
        };
        let name = file_name(&place);
        let took = long(now.spent);
        match now.stage {
            Stage::Failed if !one.renders => format!("{name} could not be made: {}", now.why),
            Stage::Failed if now.failed.is_empty() => format!("{name} could not be rendered: {}", now.why),
            Stage::Failed => {
                let some: Vec<String> = now.failed.iter().take(8).map(|(f, _)| f.to_string()).collect();
                let more = if now.failed.len() > 8 { " and more" } else { "" };
                let why = &now.failed[0].1;
                format!(
                    "{name}: these frames could not be rendered: {}{more}. {why}",
                    some.join(", ")
                )
            }
            Stage::Stopped if !one.renders => format!("Making {name} was stopped"),
            Stage::Stopped => format!("Rendering {name} was stopped"),
            _ if !one.renders => format!("{name} is made of {} pictures, in {took}", one.frames.len()),
            _ if one.frames.len() == 1 => format!("{name} is rendered, in {took}"),
            _ => {
                let there = match now.skipped {
                    0 => String::new(),
                    many => format!(", and {many} were there already"),
                };
                let video = one.video.as_ref().filter(|v| now.file.as_ref() == Some(v));
                let video = video.map_or(String::new(), |v| format!(". The video is {}", file_name(v)));
                format!("{name}: {} pictures are rendered, in {took}{there}{video}", now.done)
            }
        }
    }

    /// The whole of it, from 0 to 1.
    pub fn part(&self) -> f64 {
        if !self.of.renders {
            return if self.now.stage == Stage::Done {
                1.0
            } else {
                self.now.part
            };
        }
        let all = self.of.frames.len().max(1) as f64;
        let over = self.now.done + self.now.skipped + self.now.failed.len();
        ((over as f64 + self.now.part) / all).min(1.0)
    }
}

/// A time as people say it.
pub fn long(seconds: f64) -> String {
    let all = seconds.max(0.0).round() as u64;
    let [hours, minutes, seconds] = [all / 3600, all / 60 % 60, all % 60];
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, m) if m < 10 => format!("{m} min {seconds} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Starts this same program to go through all finals. It outlives us.
fn start(finals: &Finals) -> Result<()> {
    let program: PathBuf = std::env::current_exe().context("Orrastra can't find itself")?;
    let mut command = Command::new(program);
    command.arg(RENDER).arg(finals.folder());
    finals.starts()?;
    let mut child = apart(&mut command)
        .spawn()
        .inspect_err(|_| finals.has_started())
        .context("The process that renders can't start")?;
    std::thread::spawn(move || child.wait()); // on Linux what nobody waits for stays in the list of processes
    Ok(())
}

/// Below the others in line, without a window, and without anything of ours that would end it with us.
pub fn apart(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000 | 0x4000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

/// What scripts get to know.
pub(crate) fn to_value(one: &FinalNow) -> Value {
    let now = &one.now;
    let failed = now
        .failed
        .iter()
        .map(|(frame, why)| Value::List([(*frame).into(), why.as_str().into()].into()));
    let all = [
        ("id", one.of.id.as_ref().into()),
        ("scene", one.of.title.as_ref().into()),
        ("output", (&*one.of.output.to_string_lossy()).into()),
        (
            "video",
            one.of
                .video
                .as_ref()
                .map_or(Value::Null, |v| (&*v.to_string_lossy()).into()),
        ),
        ("state", now.stage.word().into()),
        ("frames", (one.of.frames.len() as i64).into()),
        ("done", (now.done as i64).into()),
        ("skipped", (now.skipped as i64).into()),
        ("failed", Value::List(failed.collect())),
        ("frame", now.frame.map_or(Value::Null, Value::from)),
        ("part", one.part().into()),
        ("left", now.left.map_or(Value::Null, Value::from)),
        ("why", now.why.as_str().into()),
    ];
    Value::Map(all.into_iter().map(|(name, value)| (name.into(), value)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_asked_for_at_once_do_not_refuse_each_other() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("a.png");
        std::thread::scope(|all| {
            for _ in 0..8 {
                all.spawn(|| (0..100).for_each(|_| may_write(&output).unwrap()));
            }
        });
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
