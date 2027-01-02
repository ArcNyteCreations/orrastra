// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders one final, from its scene to its last file. It can be ended at any moment, by force too: another one goes on from what is on
//! the disk, and comes to the same pictures.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use orrastra_core::{
    Desk, Final, Finals, Folders, Format, HAND_RESTS, Progress, Rendered, Stage, Start, Wanted, is_whole, long,
    now_in_words, scripts_of_render, size,
};
use orrastra_denoise::{Cleaned, Denoiser, Grainy};
use orrastra_gpu::Card;
use orrastra_nodes::camera::Shot;
use orrastra_render::{Done, Exposure, Finish, Given, Limits, Noise, Part, Projection, Quality, Saved, Tracer, View};
use orrastra_scene::{Name, Scene};

use crate::ahead::{Coming, Meshes, Ready};
use crate::beside::{AROUND, Beside, Steadier, parts, step};
use crate::passes::Passes;
use crate::pictures::{How, Picture, is_other};
use crate::shown::{Showing, Shown, Shows};
use crate::sums::{Kept, Pace, SumsFiles};
use crate::video::Video;
use crate::words::About;

/// The sums come down to main memory this often: so much a lost card costs.
const SAVES: Duration = Duration::from_secs(10);
/// How far it is, is said so often.
const SAYS: Duration = Duration::from_millis(500);
/// Whoever stops or pauses it waits this long at most for the paths under way to end. If they take longer it goes on from the last sums later.
const ENDS: Duration = Duration::from_secs(3);
/// Whether somebody wants something of it is looked at so often, and whether a hand moves.
const LOOKS: Duration = Duration::from_millis(200);
const HANDS: Duration = Duration::from_millis(20);
/// Pictures that may wait for the disk. The next one has to wait then, or memory would run full.
const IN_LINE: usize = 2;
/// The card is opened in less when its programs were made before. The first render of a new version makes them, for seconds.
const PATIENT: Duration = Duration::from_secs(1);
/// The rays of a picture without perspective start so many meters before the place it is seen from.
const FAR: f64 = 1000.0;
/// After so many lost cards in a row it is no accident any more.
const LOSSES: usize = 5;
/// After taking out grain failed, it is tried once more after so long.
const AGAIN: Duration = Duration::from_secs(1);
/// While a drive has no room, it is asked again so often.
const ROOM: Duration = Duration::from_secs(5);

/// Why it ends before its last picture.
#[derive(Clone, Copy, Debug)]
enum Break {
    Paused,
    Stopped,
}

impl std::fmt::Display for Break {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        to.write_str("Somebody asked for it")
    }
}

/// The writer waited for room when it was asked.
impl std::error::Error for Break {}

impl Break {
    fn wanted(wanted: Wanted) -> Option<Break> {
        match wanted {
            Wanted { stop: true, .. } => Some(Break::Stopped),
            Wanted { pause: true, .. } => Some(Break::Paused),
            _ => None,
        }
    }
}

struct Work<'a> {
    finals: &'a Finals,
    one: Arc<Final>,
    desk: Desk,
    scene: Scene,
    how: How,
    now: Progress,
    /// How long it worked before this process, and since when this one does. Pauses for a hand count: they are short.
    before: f64,
    began: Instant,
    said: Instant,
    looked: Instant,
    /// How long the pictures took that were made here, all together, and how many they are.
    took: (Duration, u32),
    /// How many pictures there were when this process began, and how many it handed to the writer.
    there: usize,
    /// Listed as made, but gone or damaged when this process began.
    gone: Vec<i64>,
    handed: usize,
    /// So many frames before and after each are looked at to keep it steady. 0: each is by itself.
    around: usize,
    row: Row,
    writer: Writer,
    sums: SumsWriter,
    shown: Shown,
    saves: Duration,
    /// Told one by one, as they came.
    notes: Vec<String>,
    /// Once it is made.
    video: Option<PathBuf>,
}

/// The pictures of an animation that wait for those beside them, by their place in the list of frames, and those that others still look at.
#[derive(Default)]
struct Row {
    beside: BTreeMap<usize, Beside>,
    /// What is needed to write their files, until that is done.
    waits: BTreeMap<usize, Made>,
    /// Those that are on the disk to go on from, as sums.
    kept: Vec<i64>,
    /// When some were put there last, and how many bytes they were.
    last: Option<(Instant, u64)>,
}

/// What is under way on the card.
struct OnCard {
    tracer: Tracer,
    /// Once a picture wants its grain taken out.
    denoiser: Option<Denoiser>,
    /// Once one has others beside it.
    steadier: Option<Steadier>,
    card: Arc<Card>,
}

/// Renders it, and says at the end how that went. Whoever calls is alone with it.
pub fn work(finals: &Finals, id: &str) -> Result<()> {
    let one = finals.get(id).context("There is no such render")?;
    if !one.renders {
        return only_video(finals, &one);
    }
    let local = finals
        .folder()
        .parent()
        .context("The folder of renders lies in another one")?;
    let folders = Folders {
        // what the person set and this has to know is in the final
        person: finals.folder_of(id).join("person"),
        local: local.into(),
    };
    let start = Start {
        safe: true,
        passing: true,
        limits: Some(one.limits),
        ..Start::default()
    };
    let desk = Desk::open_in(Some(folders), start, || {});
    desk.log_performance(None);
    let mut now = finals.progress(id).unwrap_or_default();
    (now.stage, now.does) = (Stage::Renders, "Opening the scene".into());
    // what a person or a crash took away or broke since is made again. The list stays: a drive may be away for just this start
    let (made, gone): (Vec<i64>, Vec<i64>) = finals.made(id).into_iter().partition(|f| is_whole(&one.file(*f)));
    now.skipped = 0;
    now.done = made.len();
    let _ = finals.say(id, &now);
    finals.log(
        id,
        &format!("Begins, with {} of {} pictures there", made.len(), one.frames.len()),
    );
    let did = desk.open_final(finals, &one).and_then(|()| {
        let said = desk.python().hear();
        let log = (finals.clone(), one.id.clone());
        std::thread::spawn(move || said.iter().for_each(|line| log.0.log(&log.1, line.text.trim_end())));
        let failed = desk.run_with_final(&one, "before_render");
        let scene = desk.now().scene.clone();
        let every = Duration::from_secs_f64(one.every.max(0.0));
        let shown = Shown::start(finals, &one)?;
        let mut work = Work {
            how: How::of(&scene),
            writer: Writer::start(finals.clone(), Arc::new(one.clone()), shown.shows())?,
            shown,
            saves: SAVES.min(every),
            sums: SumsWriter::start(finals.clone(), id, every)?,
            finals,
            one: Arc::new(one.clone()),
            desk: desk.clone(),
            before: now.spent,
            began: Instant::now(),
            said: Instant::now(),
            looked: Instant::now(),
            took: (Duration::ZERO, 0),
            there: made.len(),
            gone,
            handed: 0,
            around: if steadies(&scene, &one) { AROUND } else { 0 },
            row: Row::default(),
            notes: vec![],
            video: None,
            now: now.clone(),
            scene,
        };
        for name in failed {
            work.note(format!("The script {name} failed"));
        }
        let refused = scripts_of_render(&work.scene)
            .into_iter()
            .filter(|name| !one.scripts.contains(name));
        for name in refused.collect::<Vec<_>>() {
            work.note(format!("The script {name} did not run: nobody allowed it"));
        }
        let did = work.run(made);
        if matches!(did, Ok(None)) {
            for name in desk.run_with_final(&one, "after_render") {
                work.note(format!("The script {name} failed"));
            }
        }
        now = work.end(did);
        Ok(())
    });
    if let Err(e) = did {
        (now.stage, now.why) = (Stage::Failed, format!("{e:#}"));
    }
    now.does = String::new();
    if !matches!(now.stage, Stage::Paused | Stage::Stopped) {
        now.part = 0.0; // else it says how far the picture is that it goes on with
    }
    finals.log(
        id,
        &format!("Ends: {}, after {}. {}", now.stage.word(), long(now.spent), now.why),
    );
    let said = says_the_end(finals, id, &now);
    desk.close();
    said
}

fn says_the_end(finals: &Finals, id: &str, now: &Progress) -> Result<()> {
    let mut said = finals.say(id, now);
    while said.as_ref().is_err_and(is_full) {
        std::thread::sleep(ROOM); // whoever started this would start it again, not knowing how it ended
        said = finals.say(id, now);
    }
    if now.stage == Stage::Done && said.is_ok() {
        finals.settle(id); // only now: without its scene and that word it would count as failed
    }
    said
}

/// Makes a video of pictures that were there before. It needs no card, and nothing of the scene but its settings.
fn only_video(finals: &Finals, one: &Final) -> Result<()> {
    let id = &one.id;
    let mut now = finals.progress(id).unwrap_or_default();
    let (before, began) = (now.spent, Instant::now());
    now.stage = Stage::Renders;
    now.frame = None;
    let _ = finals.say(id, &now);
    let did = finals.scene(one).and_then(|scene| {
        make_video(finals, one, &scene, &mut |part, does| {
            (now.part, now.does) = (part, does.into());
            now.spent = before + began.elapsed().as_secs_f64();
            let went = began.elapsed().as_secs_f64();
            now.left = (went > 2.0 && part > 0.002).then(|| went * (1.0 - part) / part);
            let _ = finals.say(id, &now); // the next one comes soon
        })
    });
    now.spent = before + began.elapsed().as_secs_f64();
    (now.does, now.part, now.left, now.why) = (String::new(), 0.0, None, String::new());
    now.stage = match did {
        Ok(note) => {
            now.file.clone_from(&one.video);
            now.why = note.unwrap_or_default();
            Stage::Done
        }
        Err(e) => match e.downcast_ref() {
            Some(Break::Stopped) => Stage::Stopped,
            Some(Break::Paused) => Stage::Paused,
            None => {
                now.why = words(&e);
                Stage::Failed
            }
        },
    };
    finals.log(id, &format!("Ends: {}. {}", now.stage.word(), now.why));
    says_the_end(finals, id, &now)
}

/// Makes the video of a final whose pictures are all there. A drive without room is waited for. `says` hears twice a second how far it
/// is and what it does.
fn make_video(finals: &Finals, one: &Final, scene: &Scene, says: &mut dyn FnMut(f64, &str)) -> Result<Option<String>> {
    let place = one.video.as_ref().context("No video was asked for")?;
    let video = Video::of(scene)?;
    let began = Instant::now();
    let (mut looked, mut said) = (None::<Instant>, None::<Instant>);
    let mut goes = |part: f64, does: &str| -> Result<()> {
        if looked.is_none_or(|l| l.elapsed() > LOOKS) {
            looked = Some(Instant::now());
            if let Some(ends) = Break::wanted(finals.wanted(&one.id)) {
                return Err(ends.into());
            }
        }
        if said.is_none_or(|s| s.elapsed() > SAYS) {
            said = Some(Instant::now());
            says(part, does);
        }
        Ok(())
    };
    loop {
        match video.make(one, place, &mut |part| goes(part, "Makes the video")) {
            Err(e) if is_full(&e) => {
                let words = format!(
                    "Waits: the drive of {} is full",
                    place.parent().unwrap_or(place).display()
                );
                finals.log(&one.id, &words);
                let until = Instant::now() + ROOM;
                while Instant::now() < until {
                    goes(0.0, &words)?;
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            Err(e) => return Err(e),
            Ok(note) => {
                finals.log(
                    &one.id,
                    &format!(
                        "{} is made, in {}",
                        place.display(),
                        long(began.elapsed().as_secs_f64())
                    ),
                );
                return Ok(note);
            }
        }
    }
}

impl Work<'_> {
    fn run(&mut self, made: Vec<i64>) -> Result<Option<Break>> {
        let did = self.frames(made);
        let ends = match &did {
            Ok(ends) => ends.is_some(),
            Err(e) => e.is::<Break>(),
        };
        if ends {
            self.keeps_row(); // before the process ends
        }
        if !matches!(did, Ok(None)) {
            return did;
        }
        // stops can still come while the last ones are written
        while self.writer.is_at_it() {
            self.does("Writing files");
            std::thread::sleep(Duration::from_millis(10));
        }
        self.writer.finish()?;
        self.video()?;
        Ok(None)
    }

    /// Goes through all frames until each is handed to the writer.
    fn frames(&mut self, made: Vec<i64>) -> Result<Option<Break>> {
        let frames = self.one.frames.clone();
        let skips = self.scene.render_setting("overwrite") != &true.into();
        let shares = self.scene.render_setting("placeholders") == &true.into();
        let given_up: Vec<i64> = self.now.failed.iter().map(|(f, _)| *f).collect(); // until a person says Go On
        let left = |f: i64| !made.contains(&f) && !given_up.contains(&f);
        // Programs take a second or two to make, so the card is opened while the scene is worked out
        let opens = {
            let (name, programs) = (self.one.card.clone(), self.programs());
            std::thread::spawn(move || open(&name, &programs))
        };
        let mut opens = Some(opens);
        let mut on_card: Option<OnCard> = None;
        let mut coming: Option<Coming> = None;
        let mut turn = 0;
        let meshes = Meshes::default();
        let (around, step) = (self.around, step(&frames));
        let near = |i: usize, j: usize| frames[i].abs_diff(frames[j]) <= step.unsigned_abs() * i.abs_diff(j) as u64;
        let first = parts(frames.len(), shares && around > 0);
        let many = first.len();
        // where another PC is at work already, this one helps only once there is nothing else
        let mut parts: std::collections::VecDeque<_> = first.into_iter().collect();
        let mut gone = 0;
        while let Some(part) = parts.pop_front() {
            gone += 1;
            let is_taken = |i: usize| left(frames[i]) && self.is_taken(&self.one.file(frames[i]), frames[i]);
            if gone <= many && many > 1 && part.clone().any(is_taken) {
                parts.push_back(part);
                continue;
            }
            self.row
                .leave(|i| i + 2 * around >= part.start && i < part.end, self.finals, &self.one);
            let mut mine = HashMap::<usize, bool>::new();
            for i in part.start.saturating_sub(around)..part.end + around {
                for j in i.max(part.start)..(i + around + 1).min(part.end) {
                    if mine.contains_key(&j) {
                        continue;
                    }
                    let is = left(frames[j]) && {
                        let is = self.is_mine(&self.one.file(frames[j]), frames[j], skips, shares)?;
                        self.now.skipped += usize::from(!is);
                        is
                    };
                    mine.insert(j, is);
                }
                let is_mine = |j: usize| mine.get(&j) == Some(&true);
                let failed = |f: i64| self.now.failed.iter().any(|(of, _)| *of == f);
                let wanted = i < frames.len()
                    && !self.row.beside.contains_key(&i)
                    && !failed(frames[i])
                    && (i.saturating_sub(around)..=i + around).any(|j| is_mine(j) && near(i, j));
                if wanted {
                    let frame = frames[i];
                    if self.now.frame != Some(frame) {
                        self.now.part = 0.0;
                    }
                    (self.now.frame, self.now.samples) = (Some(frame), 0.0);
                    let next = coming.take().filter(|c| c.frame == frame);
                    let next = next.unwrap_or_else(|| self.comes(frame, &mut turn, &meshes));
                    let ready = match self.worked_out(&next)? {
                        Ok(ready) => ready,
                        Err(ends) => return Ok(Some(ends)),
                    };
                    let did = match ready {
                        Err(e) => Err((e, true)),
                        Ok(ready) => {
                            for wrong in &ready.wrong {
                                self.note(format!("Frame {frame} is without {wrong}"));
                            }
                            if let Some(opens) = opens.take() {
                                on_card = Some(self.opened(opens)?);
                            }
                            // the one after next would only take up memory
                            let after = (i + 1..frames.len().min(part.end + around)).find(|k| {
                                let all = k.saturating_sub(around).max(part.start)..(k + around + 1).min(part.end);
                                let comes =
                                    |j: usize| left(frames[j]) && !(skips && is_whole(&self.one.file(frames[j])));
                                !self.row.beside.contains_key(k)
                                    && all
                                        .into_iter()
                                        .any(|j| near(*k, j) && *mine.get(&j).unwrap_or(&comes(j)))
                            });
                            coming = after.map(|k| self.comes(frames[k], &mut turn, &meshes));
                            match self.trace(frame, &ready, &mut on_card) {
                                Ok(Ok(made)) => Ok((ready, made)),
                                Ok(Err(ends)) => return Ok(Some(ends)),
                                Err(e) => Err((e, on_card.is_some())),
                            }
                        }
                    };
                    if did.is_ok() {
                        self.now.part = 0.0; // it counts as a whole one now
                    }
                    match did {
                        Ok((_, made)) if around == 0 => self.writes(frame, made)?,
                        Ok((ready, made)) => self.waits(i, &ready, made),
                        Err((e, false)) => return Err(e), // no card, no pictures
                        Err((e, true)) => {
                            self.writer.check()?; // without files there is nothing to go on for
                            if mine.get(&i) == Some(&true) {
                                self.fails(frame, &e);
                            } else {
                                self.finals.log(&self.one.id, &format!("Frame {frame} failed: {e:#}"));
                            }
                        }
                    }
                }
                if let Some(j) = i.checked_sub(around).filter(|_| around > 0) {
                    if mine.get(&j) == Some(&true) && self.row.waits.contains_key(&j) {
                        match self.steadied(j, step, &mut on_card)? {
                            Ok(made) => self.writes(frames[j], made)?,
                            Err(ends) => return Ok(Some(ends)),
                        }
                    }
                    self.row.leave(|k| k + around > j, self.finals, &self.one);
                }
            }
        }
        Ok(None)
    }

    /// Has the scene worked out at this frame, beside the paths.
    fn comes(&self, frame: i64, turn: &mut usize, meshes: &Meshes) -> Coming {
        *turn += 1;
        Coming::begin(&self.desk, &self.one, frame, *turn, meshes)
    }

    fn worked_out(&mut self, next: &Coming) -> Result<Result<Result<Ready>, Break>> {
        loop {
            if let Some(ready) = next.look() {
                return Ok(Ok(ready));
            }
            let does = if next.waits() {
                "Waits for a simulation"
            } else {
                "Working out the scene"
            };
            if let Some(ends) = self.looks(does)? {
                return Ok(Err(ends));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn opened(&mut self, opens: JoinHandle<Result<OnCard>>) -> Result<OnCard> {
        self.does("Opening the graphics card");
        let began = Instant::now();
        while !opens.is_finished() {
            if began.elapsed() > PATIENT {
                self.does("Getting the graphics card ready, which takes long only this once");
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        opens.join().map_err(|_| anyhow!("Opening the graphics card broke"))?
    }

    /// Puts a picture into the row.
    fn waits(&mut self, at: usize, ready: &Ready, mut made: Made) {
        let before = self.row.beside.values().next_back().map(|b| &b.subject);
        let beside = Beside {
            frame: made.frame,
            view: made.view,
            camera: ready
                .shot
                .as_ref()
                .map_or_else(String::new, |(_, name)| name.to_string()),
            size: made.saved.size(),
            subject: ready.subject.places(before),
            given: made.saved.given(),
            clean: made.clean.as_mut().map(|c| std::mem::take(&mut c.all)),
        };
        self.row.beside.insert(at, beside);
        let bytes = made.saved.parts().iter().map(Vec::len).sum::<usize>() as u64 / 2; // packed, about
        self.row.waits.insert(at, made);
        let pace = Pace::new(Duration::from_secs_f64(self.one.every.max(0.0)));
        let (since, last) = self.row.last.unwrap_or((self.began, 0));
        if pace.is_due(since.elapsed(), Some(last.max(bytes))) {
            // all of them: one alone is of little use without those beside it
            let many = self.keeps_row();
            self.row.last = Some((Instant::now(), bytes * many));
        }
    }

    /// Puts what waits on the disk, as far as it isn't there. Gives how many that were.
    fn keeps_row(&mut self) -> u64 {
        let all: Vec<_> = self
            .row
            .waits
            .values()
            .map(|m| (m.frame, m.of, m.saved.clone(), m.spent))
            .collect();
        let mut many = 0;
        for (frame, of, saved, spent) in all {
            if !self.row.kept.contains(&frame) {
                self.sums
                    .keep(self.finals.waits_file(&self.one.id, frame), of, &saved, spent);
                self.row.kept.push(frame);
                many += 1;
            }
        }
        many
    }

    /// A picture that waited, steady by what is beside it. What goes wrong leaves it as it was by itself.
    fn steadied(&mut self, at: usize, step: i64, on_card: &mut Option<OnCard>) -> Result<Result<Made, Break>> {
        let mut made = self.row.waits.remove(&at).expect("the caller looked");
        let (frame, began) = (made.frame, Instant::now());
        let (mut losses, mut tries) = (0, 0);
        let row = std::mem::take(&mut self.row.beside);
        let did = loop {
            let there = match on_card {
                Some(there) => there,
                None => on_card.insert(open(&self.one.card, &self.programs())?),
            };
            let mut ends = None;
            let mut all = || -> Result<Option<Vec<[f32; 3]>>> {
                if there.steadier.is_none() {
                    there.steadier = Some(Steadier::new(&there.card)?);
                    there.card.save_programs();
                }
                let steadier = there.steadier.as_mut().expect("just made");
                let mut hands = Instant::now();
                steadier.light(&row, at, step, &made.saved, &mut || {
                    self.goes_on(&mut hands, &mut ends, "Keeps the animation steady")
                })
            };
            match all() {
                Ok(_) if ends.is_some() => break Err(ends.expect("just seen")),
                Ok(light) => break Ok(light),
                Err(e) if there.card.is_lost() => {
                    *on_card = None;
                    losses += 1;
                    if losses > LOSSES {
                        self.row.beside = row;
                        return Err(e.context("The graphics card was lost again and again"));
                    }
                    std::thread::sleep(Duration::from_millis(300 * losses as u64)); // its driver starts anew
                }
                Err(_) if tries == 0 => {
                    tries = 1;
                    std::thread::sleep(AGAIN);
                }
                Err(e) => {
                    self.note(format!(
                        "Frame {frame} may flicker, as those beside it could not be used: {}",
                        words(&e)
                    ));
                    break Ok(None);
                }
            }
        };
        self.row.beside = row;
        match did {
            Err(ends) => {
                self.row.waits.insert(at, made); // to be kept
                Ok(Err(ends))
            }
            Ok(light) => {
                let alone = self.row.beside[&at].clean.as_ref();
                let how = match (&light, alone) {
                    (None, None) => ", but has its grain",
                    (None, Some(_)) => " by itself",
                    (Some(_), None) => " without its own light, as its grain could not be taken out",
                    (Some(_), Some(_)) => "",
                };
                let took = began.elapsed().as_secs_f64();
                self.finals
                    .log(&self.one.id, &format!("Frame {frame} is steady{how}, in {took:.2} s"));
                if alone.is_none() {
                    self.note(match light {
                        Some(_) => format!(
                            "The grain of frame {frame} could not be taken out, so it is made of the frames beside it"
                        ),
                        None => format!("Frame {frame} has its grain, as it could not be taken out"),
                    });
                }
                let alone = self.row.beside[&at].clean.as_ref();
                made.steady = light.or_else(|| Some(alone?.iter().map(|c| c.light).collect()));
                Ok(Ok(made))
            }
        }
    }

    /// Whether a work beside the paths may go on. It waits for a moving hand, and `ends` says what somebody wants.
    fn goes_on(&mut self, hands: &mut Instant, ends: &mut Option<Break>, does: &str) -> Result<bool> {
        let mut moves = hands.elapsed() > HANDS && self.finals.hand_moved(HAND_RESTS);
        while moves && ends.is_none() {
            std::thread::sleep(Duration::from_millis(5));
            *ends = self.looks("Makes room while you work")?;
            moves = self.finals.hand_moved(HAND_RESTS);
        }
        if hands.elapsed() > HANDS {
            *hands = Instant::now();
        }
        if ends.is_none() {
            *ends = self.looks(does)?;
        }
        Ok(ends.is_none())
    }

    /// Of all its pictures, when one is wanted.
    fn video(&mut self) -> Result<()> {
        let one = self.one.clone();
        if one.video.is_none() {
            return Ok(());
        }
        let missing: Vec<String> = one
            .frames
            .iter()
            .filter(|f| !is_whole(&one.file(**f)))
            .take(8)
            .map(i64::to_string)
            .collect();
        if !missing.is_empty() {
            self.note(format!(
                "There is no video yet, as frames are missing: {}. Once they are there, take Render > Make Video",
                missing.join(", ")
            ));
            return Ok(());
        }
        self.now.frame = None; // the next try would count it as failed
        let (finals, scene) = (self.finals, self.scene.clone());
        let did = make_video(finals, &one, &scene, &mut |part, does| {
            self.now.does = match does.starts_with("Waits") {
                true => does.into(),
                false => format!("{does}, {:.0} %", part * 100.0),
            };
            self.say();
        });
        match did {
            Ok(note) => {
                note.into_iter().for_each(|note| self.note(note));
                self.video = one.video.clone();
                Ok(())
            }
            Err(e) if e.is::<Break>() => Err(e),
            Err(e) => Err(anyhow!(
                "The pictures are all there, but not the video. {}. Render > Make Video tries it again",
                words(&e)
            )),
        }
    }

    fn programs(&self) -> PathBuf {
        self.finals.folder().with_file_name("programs")
    }

    /// Whether another PC is at this frame.
    fn is_taken(&self, place: &Path, frame: i64) -> bool {
        let claimed = self.finals.folder_of(&self.one.id).join(format!("claimed {frame}"));
        !claimed.exists() && fs::metadata(place).is_ok_and(|m| m.len() == 0)
    }

    /// Whether this frame is still to be made here. Takes its place on the disk when others share the work.
    fn is_mine(&mut self, place: &Path, frame: i64, skips: bool, shares: bool) -> Result<bool> {
        let claimed = self.finals.folder_of(&self.one.id).join(format!("claimed {frame}"));
        if skips {
            if is_whole(place) {
                return Ok(false);
            }
            if is_other(place) {
                let place = place.display();
                self.note(format!("{place} is no such picture and stays, as Overwrite is off"));
                return Ok(false);
            }
            if shares && self.is_taken(place, frame) {
                return Ok(false);
            }
        }
        if shares && !place.exists() {
            fs::write(&claimed, "")?;
            let put = fs::File::options().create_new(true).write(true).open(place);
            if let Err(e) = put {
                let _ = fs::remove_file(&claimed);
                if e.kind() == std::io::ErrorKind::AlreadyExists && skips {
                    return Ok(false); // just now
                }
                return Err(e).with_context(|| format!("{} can't be written", place.display()));
            }
        }
        Ok(true)
    }

    /// Follows the paths of one picture until all are in, whatever becomes of the card meanwhile.
    fn trace(&mut self, frame: i64, ready: &Ready, on_card: &mut Option<OnCard>) -> Result<Result<Made, Break>> {
        let (view, picture, quality) = self.asked(frame, ready)?;
        let of = self.print(frame, &view, picture, quality)?;
        let kept = self.sums.read(of, self.finals.waits_file(&self.one.id, frame));
        let mut spent = kept.as_ref().map_or(Duration::ZERO, |k| k.spent);
        if kept.is_some() {
            self.finals.log(
                &self.one.id,
                &format!("Frame {frame} goes on after {}", long(spent.as_secs_f64())),
            );
        }
        let mut saved = kept.map(|k| Arc::new(k.saved));
        let mut losses = 0;
        loop {
            let there = match on_card {
                Some(there) => there,
                None => on_card.insert(open(&self.one.card, &self.programs())?),
            };
            let from = saved.as_ref().map_or(0, |s| s.samples());
            let did = self.on_card(
                frame,
                ready,
                there,
                (&view, picture, quality, of),
                &mut saved,
                &mut spent,
            );
            match did {
                Err(e) if there.card.is_lost() => {
                    losses = if saved.as_ref().map_or(0, |s| s.samples()) > from {
                        1
                    } else {
                        losses + 1
                    };
                    *on_card = None;
                    if losses > LOSSES {
                        return Err(e.context("The graphics card was lost again and again"));
                    }
                    self.note(format!(
                        "The graphics card was lost at frame {frame}. It goes on from {} ago at most",
                        long(SAVES.as_secs_f64())
                    ));
                    std::thread::sleep(Duration::from_millis(300 * losses as u64)); // its driver starts anew
                }
                did => return did,
            }
        }
    }

    fn on_card(
        &mut self,
        frame: i64,
        ready: &Ready,
        there: &mut OnCard,
        (view, picture, quality, of): (&View, [u32; 2], Quality, [u8; 32]),
        saved: &mut Option<Arc<Saved>>,
        spent: &mut Duration,
    ) -> Result<Result<Made, Break>> {
        self.now.card = there.card.name().into();
        let tracer = &mut there.tracer;
        // what counts so far is in the sums: a card that is lost takes along what came after them
        let (base, entered) = (*spent, Instant::now());
        let exposure = match &ready.shutter {
            Some((shutter, shots)) => shutter.exposure(self.moments(shots, view, picture)?),
            None => Exposure::default(),
        };
        tracer.exposes(exposure);
        tracer.kinds(self.wants_light()?);
        let finish = self.finish();
        tracer.finishes((finish.limit > 0.0).then(|| finish.clone()));
        let begin = tracer.begin(&ready.subject, false, view, picture, quality, saved.as_deref());
        begin.with_context(|| match tracer.card().memory_free() {
            free if free < 1 << 30 => format!(
                "The graphics card has only {} free, which may be too little",
                size(free)
            ),
            _ => "The picture could not be begun".into(),
        })?;
        self.now.memory = tracer.memory().iter().sum();
        let pixels = f64::from(picture[0]) * f64::from(picture[1]);
        let began = (tracer.part(), Instant::now());
        let (from, mut told) = (tracer.done(), tracer.done());
        let (mut working, mut asked, mut hands) = (Duration::ZERO, Instant::now(), Instant::now());
        let mut last = Instant::now();
        self.shown.begins();
        let mut coming = Duration::ZERO; // how long it had worked when the sums on their way were asked for
        let mut ending: Option<Option<Break>> = None;
        let (mut ends, mut late) = (None, false);
        loop {
            if let Some(Some(why)) = ending
                && ends.get_or_insert_with(Instant::now).elapsed() > ENDS
            {
                if let Some(saved) = saved {
                    self.sums.write_now(of, saved, *spent);
                }
                return Ok(Err(why));
            }
            if ending.is_none() && hands.elapsed() > HANDS {
                hands = Instant::now();
                while self.finals.hand_moved(HAND_RESTS) && ending.is_none() {
                    ending = self.looks("Makes room while you work")?.map(Some);
                    std::thread::sleep(Duration::from_millis(5));
                    last = Instant::now();
                }
            }
            tracer.work()?;
            working += last.elapsed();
            last = Instant::now();
            let time = base + working;
            if let Some(new) = tracer.saved() {
                let new = Arc::new(new);
                *saved = Some(new.clone());
                *spent = coming;
                match &ending {
                    Some(Some(_)) => {
                        // what somebody paused is on the disk before the process ends
                        self.sums.write_now(of, &new, *spent);
                        return Ok(Err(ending.flatten().expect("just seen")));
                    }
                    // sums that were asked for before the last sample was in are not all of them
                    Some(None) if new.samples() == tracer.done().samples => {
                        self.tell(tracer, &mut told);
                        let (done, after) = (tracer.done().since(&from), Instant::now());
                        let noise = tracer.noise(&finish.curve, finish.room)?;
                        self.says_noise(frame, &noise, &finish, quality, late);
                        let clean = match self.clean(frame, there, picture)? {
                            Ok(clean) => clean,
                            Err(ends) => {
                                self.sums.write_now(of, &new, *spent);
                                return Ok(Err(ends));
                            }
                        };
                        let passes = match self.passes(there, ready)? {
                            Ok(passes) => passes,
                            Err(ends) => {
                                self.sums.write_now(of, &new, *spent);
                                return Ok(Err(ends));
                            }
                        };
                        // with what it had before going on, or the others would seem quick
                        self.took = (self.took.0 + time + after.elapsed(), self.took.1 + 1);
                        self.finals.log(
                            &self.one.id,
                            &format!(
                                "Frame {frame}: {} to get it onto the card, {} to follow its light, {} for its grain and passes",
                                long((began.1 - entered).as_secs_f64()),
                                long(time.as_secs_f64()),
                                long(after.elapsed().as_secs_f64())
                            ),
                        );
                        return Ok(Ok(Made {
                            frame,
                            of,
                            saved: new,
                            clean,
                            passes,
                            steady: None,
                            spent: time,
                            done,
                            noise,
                            ends: match (late, noise.clean) {
                                (true, _) => "Time Limit",
                                (_, clean) if finish.limit > 0.0 && clean >= 1.0 => "Noise Limit",
                                _ => "Samples",
                            },
                            view: *view,
                            shot: ready.shot.clone(),
                        }));
                    }
                    None if !tracer.is_finished() => self.sums.offer(of, &new, *spent),
                    _ => {}
                }
                asked = Instant::now();
            }
            // with a noise limit nobody knows the whole before it is done, and a bar never goes back
            let part = tracer.part();
            self.now.part = part.max(self.now.part).min(1.0);
            self.now.samples = tracer.done().samples as f64 / pixels;
            if ending.is_none() {
                // no pixel stays empty, however short the limit
                if quality.time.is_some_and(|t| time >= t) && self.now.samples >= 1.0 {
                    tracer.stop();
                    late = true;
                }
                if tracer.is_finished() {
                    ending = Some(None);
                } else if self.looked.elapsed() > LOOKS {
                    ending = self.looks("Renders")?.map(Some);
                }
            }
            if let Some(light) = self.shown.looks(tracer, ending.is_some()) {
                let seen = Seen {
                    size: picture,
                    samples: (self.now.samples * 100.0).round() / 100.0,
                    clean: false,
                    grain: None,
                    spent: time,
                    view,
                    shot: ready.shot.as_ref(),
                };
                let showing = self.showing(frame, &seen);
                self.shown.offer(showing, light);
            }
            if ending.is_some() || asked.elapsed() > self.saves {
                coming = time;
                tracer.save();
            }
            if self.said.elapsed() > SAYS {
                self.now.left = self.left(working, part, began.0, quality.time.map(|t| t.saturating_sub(time)));
                self.now.kept = self.sums.wrote();
                self.now.frame = Some(frame);
                self.tell(tracer, &mut told);
                self.say();
            }
        }
    }

    /// The finished picture on the card without its grain, when the scene wants that, and what was known of its pixels when a file is to have
    /// it. What goes wrong leaves the picture as it is, with a note, unless the card is lost.
    fn clean(&mut self, frame: i64, there: &mut OnCard, size: [u32; 2]) -> Result<Result<Option<Clean>, Break>> {
        if self.scene.render_setting("denoise") != &true.into() {
            return Ok(Ok(None));
        }
        self.does("Takes out the grain");
        let (mut ends, began) = (None, Instant::now());
        let keeps = self.keeps()?;
        let mut hands = Instant::now();
        let mut goes = || self.goes_on(&mut hands, &mut ends, "Takes out the grain");
        let mut all = || -> Result<Option<Clean>> {
            let Some(seen) = there.tracer.grainy(&mut goes)? else {
                return Ok(None);
            };
            if there.denoiser.is_none() {
                there.denoiser = Some(Denoiser::new(&there.card)?);
                there.card.save_programs();
            }
            let denoiser = there.denoiser.as_mut().expect("just made");
            let Some(all) = denoiser.clean(&seen, size, |_| goes())? else {
                return Ok(None);
            };
            let seen = match keeps {
                true => denoiser.bring_down(&seen, &mut |_| goes())?,
                false => Some(vec![]),
            };
            Ok(seen.map(|seen| Clean { all, seen }))
        };
        let mut did = all();
        if did.is_err() && !there.card.is_lost() {
            // memory may have been short for a moment, and one frame with grain flashes between others
            std::thread::sleep(AGAIN);
            did = all();
        }
        match did {
            Ok(None) => Ok(Err(ends.expect("only that ends it"))),
            Ok(clean) => {
                let took = began.elapsed().as_secs_f64();
                let load = there.denoiser.as_ref().map(Denoiser::load).unwrap_or_default();
                self.desk.performance().rendered(Rendered {
                    works: load.works,
                    took: load.took,
                    longest: load.longest,
                    ..Rendered::default()
                });
                self.finals.log(
                    &self.one.id,
                    &format!("Frame {frame}: its grain was out in {took:.2} s, {} works of the network, the longest {:.1} ms", load.works, load.longest),
                );
                Ok(Ok(clean))
            }
            Err(e) if there.card.is_lost() => Err(e),
            Err(e) => {
                self.writer.check()?;
                let why = format!(
                    "Frame {frame} has its grain, as it could not be taken out: {}",
                    words(&e)
                );
                match self.around {
                    0 => self.note(why),
                    _ => self.finals.log(&self.one.id, &why), // those beside it may still help
                }
                Ok(Ok(None))
            }
        }
    }

    fn is_exr_with(&self, setting: &str) -> Result<bool> {
        Ok(Format::of(&self.one.output)? == Format::Exr && self.scene.render_setting(setting) == &true.into())
    }

    /// Whether the files have the light of the picture in its parts too.
    fn wants_light(&self) -> Result<bool> {
        self.is_exr_with("light_passes")
    }

    /// When parts of a picture are clean, by the look of the scene.
    fn finish(&self) -> Finish {
        let number = |id| self.scene.render_setting(id).number().unwrap_or_default() as f32;
        Finish {
            limit: number("noise_limit"),
            least: number("min_samples") as u32,
            room: number("noise_room"),
            curve: self.how.curve.clone(),
        }
    }

    /// How much grain is left, and where it comes from.
    fn says_noise(&mut self, frame: i64, noise: &Noise, finish: &Finish, quality: Quality, late: bool) {
        let parts = Noise::PARTS.iter().zip(noise.parts);
        let parts: Vec<String> = parts.map(|(name, off)| format!("{off:.4} from {name}")).collect();
        let mut says = format!(
            "Frame {frame}: grain {:.4} where white is 1, {}, at most {:.4} in one place",
            noise.whole,
            parts.join(", "),
            noise.worst
        );
        if finish.limit > 0.0 {
            let share = |part: f32| (part * 1000.0).floor() / 10.0;
            says += &format!(". {} % of the picture is under the Noise Limit", share(noise.clean));
            if noise.hidden > 0.0 {
                says += &format!(
                    ", and {} % is not sure yet that no lamp reaches it",
                    share(noise.hidden).max(0.1)
                );
            }
        }
        self.finals.log(&self.one.id, &says);
        if finish.limit > 0.0 && noise.clean < 0.99 && !late {
            self.note(format!(
                "Some of the picture is still over the Noise Limit, as no pixel gets more than {} Samples",
                quality.samples
            ));
        }
    }

    /// What the finished picture on the card shows, for the passes that want it. Their light comes with the sums.
    fn passes(&mut self, there: &mut OnCard, ready: &Ready) -> Result<Result<Passes, Break>> {
        let mut passes = Passes {
            mattes: self.is_exr_with("mattes")?,
            names: ready.names.clone(),
            ..Passes::default()
        };
        if passes.mattes || self.wants_light()? {
            let (mut ends, mut hands) = (None, Instant::now());
            let goes = || self.goes_on(&mut hands, &mut ends, "Gathers the passes");
            let did = there.tracer.shows(goes, |some| passes.shows.extend_from_slice(some))?;
            if !did {
                return Ok(Err(ends.expect("only that ends it")));
            }
        }
        Ok(Ok(passes))
    }

    /// Whether the files have the picture with its grain too, when that was taken out.
    fn keeps(&self) -> Result<bool> {
        self.is_exr_with("denoising_data")
    }

    /// How long all of it still takes, from how it went so far. None as long as that says nothing.
    fn left(&self, working: Duration, part: f64, begun: f64, limit: Option<Duration>) -> Option<f64> {
        let went = part - begun;
        let enough = working > Duration::from_secs(2) && went > 0.002;
        let one = enough.then(|| working.as_secs_f64() / went);
        let this = match (one, limit) {
            (Some(one), Some(limit)) => Some((one * (1.0 - part)).min(limit.as_secs_f64())),
            (Some(one), None) => Some(one * (1.0 - part)),
            (None, _) => None,
        };
        let over = self.now.done + self.row.waits.len() + self.now.skipped + self.now.failed.len() + 1;
        let more = self.one.frames.len().saturating_sub(over) as f64;
        let each = match self.took {
            (_, 0) => one,
            (all, many) => Some(all.as_secs_f64() / f64::from(many)),
        };
        if more == 0.0 { this } else { Some(this? + each? * more) }
    }

    fn asked(&self, frame: i64, ready: &Ready) -> Result<(View, [u32; 2], Quality)> {
        let number = |id| self.scene.render_setting(id).number().unwrap_or_default();
        let percent = number("percent") / 100.0;
        let is = |id| self.scene.render_setting(id) == &true.into();
        let own = ready
            .shot
            .as_ref()
            .and_then(|(shot, _)| shot.size.map(|s| s.map(f64::from)));
        let whole = own.unwrap_or_else(|| ["width", "height"].map(number));
        let whole = whole.map(|s| ((s * percent).round() as u32).max(1));
        let pixel = number("pixel_aspect");
        let mut view = match (&ready.shot, self.one.eye) {
            (Some((shot, _)), _) => orrastra_view::through(shot, whole, pixel)?,
            (None, Some(eye)) => View {
                pixel,
                kind: match eye.flat {
                    true => Projection::Flat {
                        half: eye.half,
                        before: FAR,
                    },
                    false => Projection::Eye { half: eye.half },
                },
                ..View::plain(eye.at, eye.axes, eye.half)
            },
            (None, None) => bail!("Rendering needs a camera"),
        };
        let picture = if is("region") {
            let ends = [["region_x0", "region_x1"], ["region_y0", "region_y1"]];
            let ends = [0, 1].map(|k| {
                let [a, b] = ends[k].map(|id| (number(id) * f64::from(whole[k])).round() as u32);
                let from = a.min(b).min(whole[k] - 1);
                [from, a.max(b).max(from + 1)]
            });
            view.part = Some(Part {
                whole,
                begin: ends.map(|[from, _]| from as i32),
            });
            ends.map(|[from, to]| to - from)
        } else {
            let more = whole.map(|s| (f64::from(s) * number("overscan") / 100.0).round() as u32);
            view.part = more.iter().any(|m| *m > 0).then(|| Part {
                whole,
                begin: more.map(|m| -(m as i32)),
            });
            [0, 1].map(|k| whole[k] + 2 * more[k])
        };
        let seed = number("seed") as u32;
        // what differs from frame to frame can only go in their mean when it does differ
        let own = self.scene.render_setting("animate_seed") == &true.into() || self.around > 0;
        let quality = Quality {
            samples: number("spp") as u32,
            bounces: (number("max_bounces") as u32).clamp(1, 63),
            clamp_indirect: number("clamp_indirect") as f32,
            filter_glossy: number("filter_glossy") as f32,
            seed: if own {
                seed.wrapping_add((frame as u32).wrapping_mul(0x9e37_79b9))
            } else {
                seed
            },
            time: Some(number("time_limit"))
                .filter(|t| *t > 0.0)
                .map(Duration::from_secs_f64),
        };
        Ok((view, picture, quality))
    }

    /// What the camera sees at each of these moments, for the picture of this view.
    fn moments(&self, shots: &[Shot], view: &View, picture: [u32; 2]) -> Result<Vec<View>> {
        let whole = view.part.map_or(picture, |part| part.whole);
        let one = |shot| {
            let seen = orrastra_view::through(shot, whole, view.pixel)?;
            Ok(View {
                part: view.part,
                ..seen
            })
        };
        shots.iter().map(one).collect()
    }

    /// One sum for everything the picture depends on. The scene is the final's own and never changes.
    fn print(&self, frame: i64, view: &View, picture: [u32; 2], quality: Quality) -> Result<[u8; 32]> {
        let finish = self.finish(); // its curve comes from the scene
        let all = format!(
            "{} {frame} {view:?} {picture:?} {quality:?} {:?} {} {}",
            self.one.id,
            (finish.limit, finish.least, finish.room),
            self.wants_light()?,
            env!("CARGO_PKG_VERSION")
        );
        Ok(*blake3::hash(all.as_bytes()).as_bytes())
    }

    fn writes(&mut self, frame: i64, made: Made) -> Result<()> {
        let place = self.one.file(frame);
        if made.done.bad > 0 {
            self.note(format!(
                "Frame {frame}: {} paths gave light that is no number, and count as dark",
                made.done.bad
            ));
        }
        // the same words for each frame, so that they are said once
        let some = made.done.samples / 200;
        if made.done.cut > some {
            self.note(format!(
                "Some light ran out of Bounces inside of glass or water, which looks darker than it is. There are {} now",
                self.scene.render_setting("max_bounces").number().unwrap_or_default()
            ));
        }
        if made.done.crowded > some {
            self.note(
                "Where more than four clear things are in one place, only the four with the highest Priority count"
                    .to_owned(),
            );
        }
        self.finals.log(
            &self.one.id,
            &format!(
                "Frame {frame}: {} samples in {}",
                made.samples(),
                long(made.spent.as_secs_f64())
            ),
        );
        let seen = Seen {
            size: made.saved.size(),
            samples: made.samples(),
            clean: made.clean.is_some() || made.steady.is_some(),
            grain: Some((made.noise.whole, made.ends)),
            spent: made.spent,
            view: &made.view,
            shot: made.shot.as_ref(),
        };
        let showing = self.showing(frame, &seen);
        let mut about = self.about(frame, &seen);
        let burned = self.how.burn.as_ref().map(|burn| burn.words(&about));
        if self.scene.render_setting("metadata") != &true.into() {
            about.retain(|(name, _)| *name == "Note");
        }
        let is = |id| self.scene.render_setting(id) == &true.into();
        let fill = is("region") && !is("region_crop");
        let layers = self.is_exr_with("layers")?;
        let how = self.how.clone();
        let next = Next {
            frame,
            place,
            made,
            showing,
            about,
            words: burned.unwrap_or_default(),
            layers,
            fill,
            how,
        };
        // the queue is short, so that memory doesn't fill when the disk is slower than the card
        let mut next = Some(next);
        while let Some(one) = next.take() {
            next = self.writer.offer(one)?;
            if next.is_some() {
                self.does("Waits for the disk");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.handed += 1;
        self.now.done += 1;
        self.now.part = 0.0;
        Ok(())
    }

    /// All there is to say about a picture.
    fn about(&self, frame: i64, seen: &Seen) -> About {
        let [width, height] = seen.size;
        let [date, time] = now_in_words();
        let mut about = vec![
            ("Software", format!("Orrastra {}", env!("CARGO_PKG_VERSION"))),
            ("Scene", self.one.title.to_string()),
            ("Frame", frame.to_string()),
            ("Size", format!("{width} x {height}")),
            ("Samples", seen.samples.to_string()),
            ("Denoised", if seen.clean { "yes" } else { "no" }.into()),
            ("RenderTime", long(seen.spent.as_secs_f64())),
            ("Date", date),
            ("Time", time),
        ];
        if let Some((grain, ends)) = seen.grain {
            about.push(("Grain", format!("{grain:.4}")));
            about.push(("EndedBy", ends.into()));
        }
        if let Some((shot, name)) = seen.shot {
            let [width, height] = seen.view.part.map_or([width, height], |part| part.whole).map(f64::from);
            let lens = (shot.lens.focal(width * seen.view.pixel / height) * 10.0).round() / 10.0;
            about.push(("Camera", name.to_string()));
            about.push(("Lens", format!("{lens} mm")));
            // a camera that has everything sharp is focused nowhere
            if shot.lens.number("fstop") > 0.0 {
                about.push(("Focus", format!("{:.2} m", shot.lens.number("focus"))));
            }
        }
        let note = self.scene.render_setting("note").text().unwrap_or_default();
        if !note.is_empty() {
            about.push(("Note", note.into()));
        }
        about
    }

    /// What goes with a picture into the render window.
    fn showing(&mut self, frame: i64, seen: &Seen) -> Showing {
        let about = self.about(frame, seen).into_iter();
        let camera = seen.shot.map(|(_, name)| name.clone());
        let part = seen.view.part;
        Showing {
            frame,
            size: seen.size,
            whole: part.map_or(seen.size, |part| part.whole),
            begin: part.map_or([0; 2], |part| part.begin),
            pixel: seen.view.pixel,
            about: about.map(|(name, text)| (name.to_owned(), text)).collect(),
            made: self.shown.how_made(&self.scene, camera),
        }
    }

    /// Looks at what somebody wants, and says how far it is.
    fn looks(&mut self, does: &str) -> Result<Option<Break>> {
        if self.looked.elapsed() < LOOKS {
            return Ok(None);
        }
        self.looked = Instant::now();
        self.writer.check()?;
        self.does(does);
        Ok(Break::wanted(self.finals.wanted(&self.one.id)))
    }

    /// Unless the writer waits for room: that is what a person needs to hear.
    fn does(&mut self, what: &str) {
        let waits = self.writer.waits();
        let what = waits.as_deref().unwrap_or(what);
        if self.now.does != what || self.said.elapsed() > SAYS {
            self.now.does = what.into();
            self.say();
        }
    }

    fn say(&mut self) {
        self.said = Instant::now();
        self.now.spent = self.before + self.began.elapsed().as_secs_f64();
        self.now.file = self.video.clone().or_else(|| self.writer.newest());
        let _ = self.finals.say(&self.one.id, &self.now); // the next one comes soon
    }

    fn tell(&self, tracer: &mut Tracer, told: &mut Done) {
        let (load, done) = (tracer.load(), tracer.done());
        let since = done.since(told);
        *told = done;
        self.desk.performance().rendered(Rendered {
            paths: since.samples,
            rays: since.samples + since.bounces + since.shadows,
            works: load.works,
            took: load.busy,
            longest: load.longest,
            waited: load.waited,
            ready: load.ready,
            slow: load.slow,
        });
    }

    fn fails(&mut self, frame: i64, why: &anyhow::Error) {
        let why = format!("{why:#}");
        self.finals.log(&self.one.id, &format!("Frame {frame} failed: {why}"));
        self.now.failed.push((frame, why));
    }

    fn note(&mut self, what: String) {
        self.finals.log(&self.one.id, &what);
        if self.notes.len() < 5 && !self.notes.contains(&what) {
            self.notes.push(what);
        }
    }

    /// Waits for what is still being written, and says how it all went.
    fn end(mut self, did: Result<Option<Break>>) -> Progress {
        let wrote = self.writer.finish();
        let did = did.and_then(|d| wrote.map(|()| d));
        let did = did.or_else(|e| e.downcast::<Break>().map(Some));
        self.sums.finish();
        self.shown.finish();
        self.now.kept = self.sums.wrote();
        self.say();
        self.finals.log(
            &self.one.id,
            &format!("Wrote {} to go on from after a crash", size(self.now.kept)),
        );
        let made = self.finals.made(&self.one.id).into_iter();
        let there = |f: &i64| !self.gone.contains(f) || is_whole(&self.one.file(*f));
        self.now.done = made.filter(there).count();
        for dark in self.writer.dark() {
            self.note(format!("Frame {dark} is all black"));
        }
        if !matches!(did, Ok(Some(Break::Paused))) {
            self.leave_places();
        }
        let lost = (self.there + self.handed).saturating_sub(self.now.done);
        match did {
            Ok(Some(ends)) if lost > 0 => {
                let after = match ends {
                    Break::Paused => ", so they are rendered again. Make room without a pause to keep them",
                    Break::Stopped => "",
                };
                self.note(format!("There was no room for {lost} finished pictures{after}"));
            }
            _ => {}
        }
        self.now.why = self.notes.join(". ");
        self.now.left = None;
        self.now.stage = match did {
            Err(e) => {
                self.now.why = words(&e);
                Stage::Failed
            }
            Ok(Some(Break::Stopped)) => Stage::Stopped,
            Ok(Some(Break::Paused)) => Stage::Paused,
            Ok(None) if self.now.failed.is_empty() => Stage::Done,
            Ok(None) => Stage::Failed,
        };
        self.now.clone()
    }
}

impl Work<'_> {
    /// Takes away the empty files that kept places for frames which were not made, so that others can make them.
    fn leave_places(&self) {
        for frame in self.one.frames.iter() {
            let claimed = self.finals.folder_of(&self.one.id).join(format!("claimed {frame}"));
            let place = self.one.file(*frame);
            if claimed.exists() && fs::metadata(&place).is_ok_and(|m| m.len() == 0) {
                let _ = fs::remove_file(&place); // or a person does
            }
            let _ = fs::remove_file(claimed); // most frames have none
        }
    }
}

/// `programs` is where the window keeps its own too: made once, they are there for both.
fn open(name: &str, programs: &Path) -> Result<OnCard> {
    let card = Arc::new(Card::open_named(None, name)?);
    card.keep_programs(programs);
    let mut tracer = Tracer::new(&card, Limits::default())?;
    tracer.ready()?;
    card.save_programs();
    Ok(OnCard {
        tracer,
        denoiser: None,
        steadier: None,
        card,
    })
}

/// Whether the pictures of this final go by those beside them too.
fn steadies(scene: &Scene, one: &Final) -> bool {
    let is = |id| scene.render_setting(id) == &true.into();
    one.frames.len() > 1 && is("denoise") && is("denoise_steady")
}

impl Row {
    /// Lets go of all pictures but these.
    fn leave(&mut self, stay: impl Fn(usize) -> bool, finals: &Finals, one: &Final) {
        self.beside.retain(|i, _| stay(*i));
        self.waits.retain(|i, _| stay(*i));
        let stays: Vec<i64> = self.beside.values().map(|b| b.frame).collect();
        self.kept.retain(|frame| {
            let stays = stays.contains(frame);
            if !stays {
                let _ = fs::remove_file(finals.waits_file(&one.id, *frame)); // all of them go at the end
            }
            stays
        });
    }
}

/// A picture whose samples are all in.
struct Made {
    frame: i64,
    /// Everything it depends on, in one sum.
    of: [u8; 32],
    saved: Arc<Saved>,
    /// It without its grain, when that was taken out. In the row [`Beside`] has the pixels of it.
    clean: Option<Clean>,
    /// But for the light in them, which is in the sums.
    passes: Passes,
    /// Its light, when it goes by the pictures beside it too.
    steady: Option<Vec<[f32; 3]>>,
    spent: Duration,
    done: Done,
    noise: Noise,
    /// The setting that ended it.
    ends: &'static str,
    view: View,
    /// The camera with its name.
    shot: Option<(Shot, Name)>,
}

/// What there is to say of a picture, finished or not.
struct Seen<'a> {
    size: [u32; 2],
    /// For each pixel, on the whole.
    samples: f64,
    /// Its grain is out.
    clean: bool,
    /// Its grain, and what ended it, once it is done.
    grain: Option<(f32, &'static str)>,
    spent: Duration,
    view: &'a View,
    shot: Option<&'a (Shot, Name)>,
}

struct Clean {
    all: Vec<Cleaned>,
    /// Empty unless the file is to have it.
    seen: Vec<Grainy>,
}

impl Made {
    /// For each pixel, on the whole. A time limit can end it before all that were asked for.
    fn samples(&self) -> f64 {
        let pixels = self.saved.size().iter().map(|s| f64::from(*s)).product::<f64>();
        (self.saved.samples() as f64 / pixels * 100.0).round() / 100.0
    }
}

struct Next {
    frame: i64,
    place: PathBuf,
    made: Made,
    showing: Showing,
    about: About,
    words: Vec<String>,
    layers: bool,
    /// Around a region goes what the file had there before.
    fill: bool,
    how: How,
}

#[derive(Default)]
struct WriterSays {
    failed: Option<String>,
    /// Somebody asked while it waited for room.
    asked: Option<Break>,
    waits: Option<String>,
    newest: Option<PathBuf>,
    dark: Vec<i64>,
}

/// Turns sums into files, on a thread of its own.
struct Writer {
    to: Option<SyncSender<Next>>,
    says: Arc<Mutex<WriterSays>>,
    thread: Option<JoinHandle<()>>,
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Writer {
    fn start(finals: Finals, one: Arc<Final>, shows: Arc<Shows>) -> Result<Writer> {
        let (to, from) = sync_channel::<Next>(IN_LINE - 1);
        let says = Arc::<Mutex<WriterSays>>::default();
        let mine = says.clone();
        let run = move || {
            for next in from {
                if let Err(e) = write(&finals, &one, next, &mine, &shows) {
                    let mut says = lock(&mine);
                    match e.downcast_ref::<Break>() {
                        Some(asked) => says.asked = Some(*asked),
                        None => says.failed = Some(words(&e)),
                    }
                    return; // whoever hands over the next one hears of it
                }
            }
        };
        let thread = std::thread::Builder::new().name("writes".into()).spawn(run)?;
        Ok(Writer {
            to: Some(to),
            says,
            thread: Some(thread),
        })
    }

    /// Gives it back when there is no room in line.
    fn offer(&self, next: Next) -> Result<Option<Next>> {
        self.check()?;
        match self.to.as_ref().context("The writer has ended")?.try_send(next) {
            Ok(()) => Ok(None),
            Err(TrySendError::Full(next)) => Ok(Some(next)),
            Err(TrySendError::Disconnected(_)) => {
                self.check()?;
                bail!("Writing the pictures broke")
            }
        }
    }

    fn check(&self) -> Result<()> {
        let says = lock(&self.says);
        if let Some(asked) = says.asked {
            return Err(asked.into());
        }
        says.failed.clone().map_or(Ok(()), |why| Err(anyhow!(why)))
    }

    fn waits(&self) -> Option<String> {
        lock(&self.says).waits.clone()
    }

    fn newest(&self) -> Option<PathBuf> {
        lock(&self.says).newest.clone()
    }

    fn dark(&self) -> Vec<i64> {
        std::mem::take(&mut lock(&self.says).dark)
    }

    /// Whether there is still something to write, when nothing more comes.
    fn is_at_it(&mut self) -> bool {
        self.to = None;
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Waits until all is on the disk.
    fn finish(&mut self) -> Result<()> {
        self.to = None;
        if let Some(thread) = self.thread.take() {
            thread.join().map_err(|_| anyhow!("Writing the pictures broke"))?;
        }
        self.check()
    }
}

fn is_full(e: &anyhow::Error) -> bool {
    let mut all = e.chain().filter_map(|c| c.downcast_ref::<std::io::Error>());
    all.any(orrastra_core::is_full)
}

/// What went wrong and why, each thing once: some errors say the same as what they come from.
fn words(e: &anyhow::Error) -> String {
    let mut all: Vec<String> = e.chain().map(|c| c.to_string()).collect();
    all.dedup();
    all.join(": ")
}

/// Tries again as long as the drive is full, until somebody wants a pause or the end.
fn with_room(
    finals: &Finals,
    one: &Final,
    says: &Mutex<WriterSays>,
    folder: &Path,
    write: impl Fn() -> Result<()>,
) -> Result<()> {
    while let Err(e) = write() {
        if !is_full(&e) {
            return Err(e);
        }
        let folder = folder.display();
        let words = format!("Waits: the drive of {folder} is full");
        let before = lock(says).waits.replace(words);
        if before.is_none() {
            finals.log(&one.id, &format!("The drive of {folder} is full"));
        }
        let until = Instant::now() + ROOM;
        while Instant::now() < until {
            if let Some(asked) = Break::wanted(finals.wanted(&one.id)) {
                return Err(asked.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    lock(says).waits = None;
    Ok(())
}

/// Where in the world each of these pixels lies, and 0 where nothing is, as Blender has it.
fn places(view: &View, size: [u32; 2], given: &[Given]) -> Vec<[f32; 3]> {
    let mut all = vec![[0.0; 3]; given.len()];
    let wide = size[0] as usize;
    let many = std::thread::available_parallelism().map_or(1, usize::from);
    let rows = (size[1] as usize).div_ceil(many) * wide; // a lens that bends takes a while to go through
    std::thread::scope(|s| {
        for (i, (all, given)) in all.chunks_mut(rows).zip(given.chunks(rows)).enumerate() {
            s.spawn(move || {
                for (k, (at, given)) in all.iter_mut().zip(given).enumerate() {
                    let pixel = [k % wide, i * rows / wide + k / wide].map(|x| x as u32);
                    *at = view.place(size, pixel, given).unwrap_or_default().map(|x| x as f32);
                }
            });
        }
    });
    all
}

/// Writes one picture. A drive without room is waited for: nothing that was rendered is lost.
fn write(finals: &Finals, one: &Final, next: Next, says: &Mutex<WriterSays>, shows: &Shows) -> Result<()> {
    let Next {
        frame,
        place,
        made,
        showing,
        about,
        words,
        layers,
        fill,
        how,
    } = next;
    let size = made.saved.size();
    let noisy = made.saved.light(0..(size[0] * size[1]) as usize);
    let (clean, seen) = made.clean.map_or((None, vec![]), |c| (Some(c.all), c.seen));
    let clean = clean.map(|all| all.into_iter().map(|c| c.light).collect());
    let (light, noisy) = match made.steady.or(clean) {
        Some(light) if seen.is_empty() => (light, vec![]),
        Some(light) => (light, noisy),
        None => (noisy, vec![]),
    };
    let dark = light.iter().all(|l| *l == [0.0; 3]);
    let part = made.view.part.unwrap_or(Part {
        whole: size,
        begin: [0; 2],
    });
    let given = if layers { made.saved.given() } else { vec![] };
    let mut passes = made.passes;
    passes.light = made.saved.kinds(0..(size[0] * size[1]) as usize).unwrap_or_default();
    let picture = Picture {
        size,
        part,
        fill,
        pixel: made.view.pixel,
        light,
        noisy,
        seen,
        layers,
        at: places(&made.view, size, &given),
        given,
        passes,
        about,
        words,
    };
    let depth = match shows.wants(frame) {
        true => Some(made.saved.given().iter().map(|g| g.depth).collect()),
        false => None,
    };
    drop(made.saved); // the sums of a large picture are a gigabyte
    let folder = place.parent().unwrap_or(&place);
    with_room(finals, one, says, folder, || picture.write(&place, &one.id, &how))?;
    with_room(finals, one, says, finals.folder(), || finals.has_made(&one.id, frame))?;
    if let Some(depth) = depth {
        shows.finished(showing, &picture.light, depth);
    }
    let mut says = lock(says);
    says.newest = Some(place);
    if dark {
        says.dark.push(frame);
    }
    Ok(())
}

/// The last is a file of its own for it, instead of the two that take turns.
type Sums = ([u8; 32], Arc<Saved>, Duration, Option<PathBuf>);

/// Puts sums on the disk, on a thread of its own: the paths go on meanwhile.
struct SumsWriter {
    files: Arc<Mutex<SumsFiles>>,
    /// Only the first picture can have some from a process before.
    first: bool,
    to: Option<SyncSender<Sums>>,
    back: Receiver<Option<u64>>,
    thread: Option<JoinHandle<()>>,
    pace: Pace,
    since: Instant,
    last: Option<u64>,
    busy: bool,
    wrote: Arc<AtomicU64>,
}

/// The sums of one finished picture in a file of their own.
fn alone(place: &Path) -> SumsFiles {
    SumsFiles::new([place.into(), place.into()])
}

impl SumsWriter {
    fn start(finals: Finals, id: &str, every: Duration) -> Result<SumsWriter> {
        let (to, from) = sync_channel::<Sums>(0);
        let (done, back) = sync_channel(4);
        let id = id.to_owned();
        let files = Arc::new(Mutex::new(SumsFiles::new(finals.sums_files(&id))));
        let writes = files.clone();
        let wrote = Arc::<AtomicU64>::default();
        let mine = wrote.clone();
        let run = move || {
            for (of, saved, spent, place) in from {
                let did = match &place {
                    Some(place) => alone(place).write(of, &saved, spent),
                    None => lock(&writes).write(of, &saved, spent),
                };
                match &did {
                    Ok(bytes) => drop(mine.fetch_add(*bytes, Ordering::Relaxed)),
                    // the picture goes on, only a crash would cost more now
                    Err(e) => finals.log(&id, &format!("How far it is could not be written down: {e:#}")),
                }
                if place.is_none() {
                    let _ = done.send(did.ok());
                }
            }
        };
        let thread = std::thread::Builder::new().name("saves".into()).spawn(run)?;
        Ok(SumsWriter {
            files,
            first: true,
            to: Some(to),
            back,
            thread: Some(thread),
            pace: Pace::new(every),
            since: Instant::now(),
            last: None,
            busy: false,
            wrote,
        })
    }

    /// What is there of this picture, from a process before. `place`: where it is when it waited.
    fn read(&mut self, of: [u8; 32], place: PathBuf) -> Option<Kept> {
        (self.since, self.last) = (Instant::now(), None);
        alone(&place).read(of).or_else(|| {
            let kept = self.first.then(|| lock(&self.files).read(of))?;
            self.first = false;
            kept
        })
    }

    /// Has a finished picture written into a file of its own.
    fn keep(&mut self, place: PathBuf, of: [u8; 32], saved: &Arc<Saved>, spent: Duration) {
        if let Some(to) = &self.to {
            let _ = to.send((of, saved.clone(), spent, Some(place))); // as below
        }
    }

    fn heard(&mut self) {
        while let Ok(did) = self.back.try_recv() {
            self.busy = false;
            self.last = Some(did.unwrap_or(0));
        }
    }

    /// Has them written when it is time, and nothing else is being written.
    fn offer(&mut self, of: [u8; 32], saved: &Arc<Saved>, spent: Duration) {
        self.heard();
        if self.busy || !self.pace.is_due(self.since.elapsed(), self.last) {
            return;
        }
        let to = self.to.as_ref().expect("it has not ended");
        if to.try_send((of, saved.clone(), spent, None)).is_ok() {
            (self.busy, self.since) = (true, Instant::now());
        }
    }

    fn write_now(&mut self, of: [u8; 32], saved: &Arc<Saved>, spent: Duration) {
        if let Some(to) = &self.to {
            let _ = to.send((of, saved.clone(), spent, None)); // if its thread broke, a crash costs more
        }
    }

    fn wrote(&self) -> u64 {
        self.wrote.load(Ordering::Relaxed)
    }

    fn finish(&mut self) {
        self.to = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // it was only for a crash
        }
    }
}
