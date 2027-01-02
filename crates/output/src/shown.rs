// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture for the render window, while it comes and when it is there. Nothing here may hold up or end a render: its files are what
//! counts, and a render window is one way to look at it.

use std::path::Path;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use half::f16;
use orrastra_core::{Final, Finals, Format, KeptPicture, how_made, is_whole};
use orrastra_render::{Part, Tracer};
use orrastra_scene::{Name, Scene, write_whole};

use crate::passes::Passes;
use crate::pictures::{How, Picture};

/// A window that is looked at says so each second.
const WATCHES: Duration = Duration::from_secs(3);
/// The first look at a picture comes this soon. The next ones come after a quarter of the time it took so far, within these two.
const FIRST: Duration = Duration::from_millis(250);
const OFTEN: Duration = Duration::from_secs(1);
const SELDOM: Duration = Duration::from_secs(60);
/// While nobody looks, one picture of an animation is kept so often.
const UNSEEN: Duration = Duration::from_secs(10);

type Made = Arc<[(String, String)]>;

/// What goes with the light of a picture.
#[derive(Clone)]
pub struct Showing {
    pub frame: i64,
    pub size: [u32; 2],
    pub whole: [u32; 2],
    pub begin: [i32; 2],
    pub pixel: f64,
    pub about: Vec<(String, String)>,
    pub made: Made,
}

impl Showing {
    fn with(self, light: Vec<[f16; 4]>, depth: Vec<f32>, finished: bool) -> KeptPicture {
        KeptPicture {
            size: self.size,
            whole: self.whole,
            begin: self.begin,
            pixel: self.pixel,
            frame: self.frame,
            finished,
            about: self.about,
            made: self.made,
            light,
            depth,
        }
    }
}

/// Puts them where the window finds them. Pictures of two frames can come at the same time, so the order is kept here.
pub struct Shows {
    finals: Finals,
    one: Final,
    /// The place of its frame in the list, whether it is finished, and when it was written.
    last: Mutex<Option<(usize, bool, Instant)>>,
}

impl Shows {
    fn place(&self, frame: i64) -> usize {
        self.one.frames.iter().position(|f| *f == frame).unwrap_or_default()
    }

    /// Whether the finished picture of this frame is to be shown.
    pub fn wants(&self, frame: i64) -> bool {
        let last = *self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let is_last = self.one.frames.last() == Some(&frame);
        is_last || self.finals.watched(WATCHES) || last.is_none_or(|(_, _, at)| at.elapsed() > UNSEEN)
    }

    pub fn finished(&self, showing: Showing, light: &[[f32; 3]], depth: Vec<f32>) {
        let half = |v: f32| f16::from_f32(v.clamp(-f16::MAX.to_f32(), f16::MAX.to_f32()));
        let light = light.iter().map(|[r, g, b]| [half(*r), half(*g), half(*b), f16::ONE]);
        self.write(&showing.with(light.collect(), depth, true));
    }

    fn write(&self, picture: &KeptPicture) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let at = self.place(picture.frame);
        if last.is_some_and(|(frame, finished, _)| (frame, finished) > (at, picture.finished)) {
            return;
        }
        let id = &self.one.id;
        if let Err(e) = picture.write(&self.finals.picture_file(id)) {
            self.finals.log(
                id,
                &format!("The picture for the render window could not be written: {e:#}"),
            );
        }
        *last = Some((at, picture.finished, Instant::now()));
    }
}

/// Has the picture that is being made come down now and then while somebody looks, and written on a thread of its own.
pub struct Shown {
    shows: Arc<Shows>,
    to: Option<SyncSender<KeptPicture>>,
    thread: Option<JoinHandle<()>>,
    began: Instant,
    next: Instant,
    /// Of this camera.
    made: Option<(Option<Name>, Made)>,
}

impl Shown {
    pub fn start(finals: &Finals, one: &Final) -> Result<Shown> {
        let shows = Arc::new(Shows {
            finals: finals.clone(),
            one: one.clone(),
            last: Mutex::default(),
        });
        let (to, from) = sync_channel::<KeptPicture>(1);
        let mine = shows.clone();
        let run = move || from.iter().for_each(|picture| mine.write(&picture));
        let thread = std::thread::Builder::new().name("shows".into()).spawn(run)?;
        Ok(Shown {
            shows,
            to: Some(to),
            thread: Some(thread),
            began: Instant::now(),
            next: Instant::now(),
            made: None,
        })
    }

    pub fn shows(&self) -> Arc<Shows> {
        self.shows.clone()
    }

    /// Another picture begins.
    pub fn begins(&mut self) {
        self.began = Instant::now();
        self.next = self.began + FIRST;
    }

    /// Asks for the picture when it is time, and gives its light once it came. `ends`: soon there is a better one.
    pub fn looks(&mut self, tracer: &mut Tracer, ends: bool) -> Option<Vec<[f16; 4]>> {
        // a card that is lost or full is for the works of the picture to find out
        if let Ok(Some(light)) = tracer.peeked() {
            self.next = Instant::now() + (self.began.elapsed() / 4).clamp(OFTEN, SELDOM);
            return (!ends).then(|| bytemuck::allocation::cast_vec(light));
        }
        if !ends && Instant::now() >= self.next {
            if self.shows.finals.watched(WATCHES) {
                let _ = tracer.peek();
            }
            self.next = Instant::now() + OFTEN; // also when nobody looks: the file says so, and is not read more often
        }
        None
    }

    /// Lets it go when the one before is still being written.
    pub fn offer(&mut self, showing: Showing, light: Vec<[f16; 4]>) {
        if let Some(to) = &self.to
            && let Err(TrySendError::Disconnected(_)) = to.try_send(showing.with(light, vec![], false))
        {
            self.to = None;
        }
    }

    pub fn how_made(&mut self, scene: &Scene, camera: Option<Name>) -> Made {
        match &self.made {
            Some((of, made)) if *of == camera => made.clone(),
            _ => {
                let made: Made = how_made(scene, camera.as_deref()).into();
                self.made = Some((camera, made.clone()));
                made
            }
        }
    }

    pub fn finish(&mut self) {
        self.to = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // it broke: there is no picture in the window then
        }
    }
}

/// Saves the picture of a render window under another name. An EXR has its light: the render's own file with all its layers, when that is one
/// and still there. All others look as the scene's view shows them now.
pub fn save_kept(picture: &KeptPicture, file: Option<&Path>, scene: &Scene, place: &Path) -> Result<()> {
    let is_exr = Format::of(place)? == Format::Exr;
    let own = file.filter(|f| is_exr && Format::of(f).is_ok_and(|f| f == Format::Exr) && is_whole(f));
    if let Some(own) = own {
        if *own != *place {
            write_whole(place, &mut std::fs::File::open(own)?)?;
        }
        return Ok(());
    }
    // what a file says about itself has a fixed name for each thing
    const KNOWN: [&str; 14] = [
        "Software",
        "Scene",
        "Frame",
        "Size",
        "Samples",
        "Denoised",
        "Grain",
        "EndedBy",
        "RenderTime",
        "Date",
        "Time",
        "Camera",
        "Lens",
        "Note",
    ];
    let says = scene.render_setting("metadata") == &true.into();
    let about = KNOWN
        .into_iter()
        .filter(|name| says || *name == "Note")
        .filter_map(|name| Some((name, picture.said(name)?.to_owned())));
    let mut how = How::of(scene);
    how.preview = false;
    let picture = Picture {
        size: picture.size,
        part: Part {
            whole: picture.whole,
            begin: picture.begin,
        },
        fill: false,
        pixel: picture.pixel,
        light: picture
            .light
            .iter()
            .map(|[r, g, b, _]| [*r, *g, *b].map(f32::from))
            .collect(),
        noisy: vec![],
        seen: vec![],
        layers: false,
        given: vec![],
        at: vec![],
        passes: Passes::default(),
        about: about.collect(),
        words: vec![],
    };
    picture.write(place, "saved", &how)
}
