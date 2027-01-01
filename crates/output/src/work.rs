// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders one final, from its scene to its last file. It can be ended at any moment, by force too: another one goes on from what is on
//! the disk, and comes to the same pictures.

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
use orrastra_denoise::{Denoiser, Grainy};
use orrastra_gpu::Card;
use orrastra_nodes::camera::Shot;
use orrastra_render::{Done, Limits, Part, Projection, Quality, Saved, Tracer, View};
use orrastra_scene::{Name, Scene};

use crate::ahead::{Coming, Meshes, Ready};
use crate::pictures::{How, Picture, is_other};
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
    /// How many pictures there were when this process began.
    there: usize,
    /// Listed as made, but gone or damaged when this process began.
    gone: Vec<i64>,
    writer: Writer,
    sums: SumsWriter,
    saves: Duration,
    /// Told one by one, as they came.
    notes: Vec<String>,
    /// Once it is made.
    video: Option<PathBuf>,
}

/// What is under way on the card.
struct OnCard {
    tracer: Tracer,
    /// Once a picture wants its grain taken out.
    denoiser: Option<Denoiser>,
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
        let mut work = Work {
            how: How::of(&scene),
            writer: Writer::start(finals.clone(), Arc::new(one.clone()))?,
            saves: SAVES.min(every),
            sums: SumsWriter::start(finals.clone(), id, every)?,
            finals,
            one: Arc::new(one.clone()),
            desk: desk.clone(),
            scene,
            before: now.spent,
            began: Instant::now(),
            said: Instant::now(),
            looked: Instant::now(),
            took: (Duration::ZERO, 0),
            there: made.len(),
            gone,
            notes: vec![],
            video: None,
            now: now.clone(),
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
        let frames = self.one.frames.clone();
        let skips = self.scene.render_setting("overwrite") != &true.into();
        let shares = self.scene.render_setting("placeholders") == &true.into();
        let given_up: Vec<i64> = self.now.failed.iter().map(|(f, _)| *f).collect(); // until a person says Go On
        let left: Vec<i64> = frames
            .iter()
            .copied()
            .filter(|f| !made.contains(f) && !given_up.contains(f))
            .collect();
        // Programs take a second or two to make, so the card is opened while the scene is worked out
        let opens = {
            let (name, programs) = (self.one.card.clone(), self.programs());
            std::thread::spawn(move || open(&name, &programs))
        };
        let mut opens = Some(opens);
        let mut on_card: Option<OnCard> = None;
        let mut coming: Option<Coming> = None;
        let meshes = Meshes::default();
        for (i, frame) in left.iter().copied().enumerate() {
            let place = self.one.file(frame);
            if !self.is_mine(&place, frame, skips, shares)? {
                self.now.skipped += 1;
                continue;
            }
            if self.now.frame != Some(frame) {
                self.now.part = 0.0;
            }
            (self.now.frame, self.now.samples) = (Some(frame), 0.0);
            let next = coming.take().filter(|c| c.frame == frame);
            let next = next.unwrap_or_else(|| Coming::begin(&self.desk, &self.one, frame, i, &meshes));
            let ready = loop {
                if let Some(ready) = next.look() {
                    break ready;
                }
                let does = if next.waits() {
                    "Waits for a simulation"
                } else {
                    "Working out the scene"
                };
                if let Some(ends) = self.looks(does)? {
                    return Ok(Some(ends));
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            let ready = match ready {
                Ok(ready) => ready,
                Err(e) => {
                    self.fails(frame, &e);
                    continue;
                }
            };
            for wrong in &ready.wrong {
                self.note(format!("Frame {frame} is without {wrong}"));
            }
            if let Some(opens) = opens.take() {
                self.does("Opening the graphics card");
                let began = Instant::now();
                while !opens.is_finished() {
                    if began.elapsed() > PATIENT {
                        self.does("Getting the graphics card ready, which takes long only this once");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                on_card = Some(opens.join().map_err(|_| anyhow!("Opening the graphics card broke"))??);
            }
            // the one after next would only take up memory
            let after = left[i + 1..]
                .iter()
                .copied()
                .find(|f| !skips || !is_whole(&self.one.file(*f)));
            coming = after.map(|f| Coming::begin(&self.desk, &self.one, f, i + 1, &meshes));
            match self.trace(frame, &ready, &mut on_card) {
                Ok(Ok(picture)) => {
                    self.now.part = 0.0; // it counts as a whole one now
                    self.writes(frame, place, picture)?
                }
                Ok(Err(ends)) => return Ok(Some(ends)),
                Err(e) => {
                    if on_card.is_none() {
                        return Err(e); // no card, no pictures
                    }
                    self.writer.check()?; // without files there is nothing to go on for
                    self.fails(frame, &e);
                }
            }
        }
        // stops can still come while the last ones are written
        while self.writer.is_at_it() {
            self.does("Writing files");
            std::thread::sleep(Duration::from_millis(10));
        }
        self.writer.finish()?;
        drop(on_card); // its memory is of no use to a video
        self.video()?;
        Ok(None)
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
            let taken = shares && !claimed.exists() && fs::metadata(place).is_ok_and(|m| m.len() == 0);
            if taken {
                return Ok(false); // another PC is at it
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
        let of = self.print(frame, &view, picture, quality);
        let kept = self.sums.read(of);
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
        let base = *spent;
        let begin = tracer.begin(&ready.subject, false, view, picture, quality, saved.as_deref());
        begin.with_context(|| match tracer.card().memory_free() {
            free if free < 1 << 30 => format!(
                "The graphics card has only {} free, which may be too little",
                size(free)
            ),
            _ => "The picture could not be begun".into(),
        })?;
        self.now.memory = tracer.memory().iter().sum();
        let all = u64::from(picture[0]) * u64::from(picture[1]) * u64::from(quality.samples);
        let (from, mut told) = (tracer.done(), tracer.done());
        let (mut working, mut asked, mut hands) = (Duration::ZERO, Instant::now(), Instant::now());
        let mut last = Instant::now();
        let mut coming = Duration::ZERO; // how long it had worked when the sums on their way were asked for
        let mut ending: Option<Option<Break>> = None;
        let mut ends = None;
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
                        let (done, began) = (tracer.done().since(&from), Instant::now());
                        let clean = match self.clean(frame, there, picture)? {
                            Ok(clean) => clean,
                            Err(ends) => {
                                self.sums.write_now(of, &new, *spent);
                                return Ok(Err(ends));
                            }
                        };
                        // with what it had before going on, or the others would seem quick
                        self.took = (self.took.0 + time + began.elapsed(), self.took.1 + 1);
                        return Ok(Ok(Made {
                            saved: new,
                            clean,
                            spent: time,
                            done,
                            view: *view,
                            shot: ready.shot.clone(),
                        }));
                    }
                    None if !tracer.is_finished() => self.sums.offer(of, &new, *spent),
                    _ => {}
                }
                asked = Instant::now();
            }
            let part = tracer.done().samples as f64 / all as f64;
            self.now.part = part.min(1.0);
            self.now.samples = part * f64::from(quality.samples);
            if ending.is_none() {
                // no pixel stays empty, however short the limit
                if quality.time.is_some_and(|t| time >= t) && self.now.samples >= 1.0 {
                    tracer.stop();
                }
                if tracer.is_finished() {
                    ending = Some(None);
                } else if self.looked.elapsed() > LOOKS {
                    ending = self.looks("Renders")?.map(Some);
                }
            }
            if ending.is_some() || asked.elapsed() > self.saves {
                coming = time;
                tracer.save();
            }
            if self.said.elapsed() > SAYS {
                let begun = from.samples as f64 / all as f64;
                self.now.left = self.left(working, part, begun, quality.time.map(|t| t.saturating_sub(time)));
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
        let mut goes = || -> Result<bool> {
            let mut moves = hands.elapsed() > HANDS && self.finals.hand_moved(HAND_RESTS);
            while moves && ends.is_none() {
                std::thread::sleep(Duration::from_millis(5));
                ends = self.looks("Makes room while you work")?;
                moves = self.finals.hand_moved(HAND_RESTS);
            }
            if hands.elapsed() > HANDS {
                hands = Instant::now();
            }
            if ends.is_none() {
                ends = self.looks("Takes out the grain")?;
            }
            Ok(ends.is_none())
        };
        let mut all = || -> Result<Option<Clean>> {
            let Some(seen) = there.tracer.grainy(&mut goes)? else {
                return Ok(None);
            };
            if there.denoiser.is_none() {
                there.denoiser = Some(Denoiser::new(&there.card)?);
                there.card.save_programs();
            }
            let denoiser = there.denoiser.as_mut().expect("just made");
            let Some(light) = denoiser.clean(&seen, size, |_| goes())? else {
                return Ok(None);
            };
            let seen = match keeps {
                true => denoiser.bring_down(&seen, &mut |_| goes())?,
                false => Some(vec![]),
            };
            Ok(seen.map(|seen| Clean { light, seen }))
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
                self.note(format!(
                    "Frame {frame} has its grain, as it could not be taken out: {}",
                    words(&e)
                ));
                Ok(Ok(None))
            }
        }
    }

    /// Whether the files have the picture with its grain too, when that was taken out.
    fn keeps(&self) -> Result<bool> {
        Ok(Format::of(&self.one.output)? == Format::Exr && self.scene.render_setting("denoising_data") == &true.into())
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
        let over = self.now.done + self.now.skipped + self.now.failed.len() + 1;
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
        let own = self.scene.render_setting("animate_seed") == &true.into();
        let quality = Quality {
            samples: number("spp") as u32,
            bounces: (number("max_bounces") as u32).clamp(1, 63),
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

    /// One sum for everything the picture depends on. The scene is the final's own and never changes.
    fn print(&self, frame: i64, view: &View, picture: [u32; 2], quality: Quality) -> [u8; 32] {
        let all = format!(
            "{} {frame} {view:?} {picture:?} {quality:?} {}",
            self.one.id,
            env!("CARGO_PKG_VERSION")
        );
        *blake3::hash(all.as_bytes()).as_bytes()
    }

    fn writes(&mut self, frame: i64, place: PathBuf, made: Made) -> Result<()> {
        if made.done.bad > 0 {
            self.note(format!(
                "Frame {frame}: {} paths gave light that is no number, and count as dark",
                made.done.bad
            ));
        }
        self.finals.log(
            &self.one.id,
            &format!(
                "Frame {frame}: {} samples in {}",
                made.samples(),
                long(made.spent.as_secs_f64())
            ),
        );
        let mut about = self.about(frame, &made);
        let burned = self.how.burn.as_ref().map(|burn| burn.words(&about));
        if self.scene.render_setting("metadata") != &true.into() {
            about.retain(|(name, _)| *name == "Note");
        }
        let is = |id| self.scene.render_setting(id) == &true.into();
        let fill = is("region") && !is("region_crop");
        let exr = Format::of(&place)? == Format::Exr;
        let how = self.how.clone();
        let next = Next {
            frame,
            place,
            made,
            about,
            words: burned.unwrap_or_default(),
            layers: exr && is("layers"),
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
        self.now.done += 1;
        self.now.part = 0.0;
        Ok(())
    }

    /// All there is to say about a picture.
    fn about(&self, frame: i64, made: &Made) -> About {
        let [width, height] = made.saved.size();
        let [date, time] = now_in_words();
        let mut about = vec![
            ("Software", format!("Orrastra {}", env!("CARGO_PKG_VERSION"))),
            ("Scene", self.one.title.to_string()),
            ("Frame", frame.to_string()),
            ("Size", format!("{width} x {height}")),
            ("Samples", made.samples().to_string()),
            ("Denoised", if made.clean.is_some() { "yes" } else { "no" }.into()),
            ("RenderTime", long(made.spent.as_secs_f64())),
            ("Date", date),
            ("Time", time),
        ];
        if let Some((shot, name)) = &made.shot {
            let [width, height] = made.view.part.map_or([width, height], |part| part.whole).map(f64::from);
            let lens = (shot.lens.focal(width * made.view.pixel / height) * 10.0).round() / 10.0;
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
        let lost = (self.there + self.took.1 as usize).saturating_sub(self.now.done);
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
        card,
    })
}

/// A picture whose samples are all in.
struct Made {
    saved: Arc<Saved>,
    /// Its light without the grain, when that was taken out.
    clean: Option<Clean>,
    spent: Duration,
    done: Done,
    view: View,
    /// The camera with its name.
    shot: Option<(Shot, Name)>,
}

struct Clean {
    light: Vec<[f32; 3]>,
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
    fn start(finals: Finals, one: Arc<Final>) -> Result<Writer> {
        let (to, from) = sync_channel::<Next>(IN_LINE - 1);
        let says = Arc::<Mutex<WriterSays>>::default();
        let mine = says.clone();
        let run = move || {
            for next in from {
                if let Err(e) = write(&finals, &one, next, &mine) {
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

/// Writes one picture. A drive without room is waited for: nothing that was rendered is lost.
fn write(finals: &Finals, one: &Final, next: Next, says: &Mutex<WriterSays>) -> Result<()> {
    let Next {
        frame,
        place,
        made,
        about,
        words,
        layers,
        fill,
        how,
    } = next;
    let size = made.saved.size();
    let noisy = made.saved.light(0..(size[0] * size[1]) as usize);
    let (light, noisy, seen) = match made.clean {
        Some(Clean { light, seen }) if seen.is_empty() => (light, vec![], seen),
        Some(Clean { light, seen }) => (light, noisy, seen),
        None => (noisy, vec![], vec![]),
    };
    let dark = light.iter().all(|l| *l == [0.0; 3]);
    let part = made.view.part.unwrap_or(Part {
        whole: size,
        begin: [0; 2],
    });
    let picture = Picture {
        size,
        part,
        fill,
        pixel: made.view.pixel,
        light,
        noisy,
        seen,
        layers,
        given: if layers { made.saved.given() } else { vec![] },
        about,
        words,
    };
    drop(made.saved); // the sums of a large picture are a gigabyte
    let folder = place.parent().unwrap_or(&place);
    with_room(finals, one, says, folder, || picture.write(&place, &one.id, &how))?;
    with_room(finals, one, says, finals.folder(), || finals.has_made(&one.id, frame))?;
    let mut says = lock(says);
    says.newest = Some(place);
    if dark {
        says.dark.push(frame);
    }
    Ok(())
}

type Sums = ([u8; 32], Arc<Saved>, Duration);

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
            for (of, saved, spent) in from {
                let did = lock(&writes).write(of, &saved, spent);
                match &did {
                    Ok(bytes) => drop(mine.fetch_add(*bytes, Ordering::Relaxed)),
                    // the picture goes on, only a crash would cost more now
                    Err(e) => finals.log(&id, &format!("How far it is could not be written down: {e:#}")),
                }
                let _ = done.send(did.ok());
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

    /// What is there of this picture, from a process before.
    fn read(&mut self, of: [u8; 32]) -> Option<Kept> {
        (self.since, self.last) = (Instant::now(), None);
        std::mem::take(&mut self.first).then(|| lock(&self.files).read(of))?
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
        if to.try_send((of, saved.clone(), spent)).is_ok() {
            (self.busy, self.since) = (true, Instant::now());
        }
    }

    fn write_now(&mut self, of: [u8; 32], saved: &Arc<Saved>, spent: Duration) {
        if let Some(to) = &self.to {
            let _ = to.send((of, saved.clone(), spent)); // if its thread broke, a crash costs more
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
