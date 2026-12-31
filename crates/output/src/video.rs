// SPDX-License-Identifier: GPL-3.0-or-later
//! A video of pictures that are in their files. FFmpeg makes it, a program beside ours: a picture or a sound it can't take, or a mistake in
//! it, costs a video and never a render. It gets the pictures as the scene's view shows them, one after the other.

use std::collections::VecDeque;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::{Context, Result, bail, ensure};
use orrastra_color::Colors;
use orrastra_core::{Codec, Final, apart, encoder, step};
use orrastra_scene::Scene;

use crate::frames::Frame;
use crate::pictures::{How, put_there};
use crate::words::Burn;

/// Pictures that are read side by side, at most. A large one takes 66 MB.
const READERS: usize = 6;
/// So many sound samples a second a video has, whatever its file had.
const SOUND: &str = "48000";
/// Rates that a time code can count.
const COUNTED: [u32; 8] = [24, 25, 30, 48, 50, 60, 100, 120];

/// How the scene wants its video.
pub struct Video {
    codec: Codec,
    quality: f64,
    keys: f64,
    fps: f64,
    /// The first frame of the scene, where the sound begins.
    begins: f64,
    sound: Option<PathBuf>,
    /// Of a pixel, its width over its height.
    pixel: f64,
    colors: Arc<Colors>,
    burn: Option<Burn>,
    about: bool,
}

impl Video {
    pub fn of(scene: &Scene) -> Result<Video> {
        let number = |id| scene.render_setting(id).number().unwrap_or_default();
        let how = How::of(scene);
        Ok(Video {
            codec: Codec::of(scene),
            quality: number("video_quality"),
            keys: number("video_keys"),
            fps: scene.fps(),
            begins: scene.frames()[0].round(),
            sound: orrastra_core::sound_of_video(scene)?,
            pixel: number("pixel_aspect"),
            colors: how.colors,
            burn: how.burn,
            about: *scene.render_setting("metadata") == true.into(),
        })
    }

    /// Makes it and puts it in its place. `goes` hears how far it is, from 0 to 1, and an error of its own ends the work. What was done
    /// otherwise than asked comes back in words.
    pub fn make(&self, one: &Final, to: &Path, goes: &mut dyn FnMut(f64) -> Result<()>) -> Result<Option<String>> {
        let mut frames = one.frames.to_vec();
        frames.sort();
        let step = step(&frames);
        let first = frames[0];
        // each picture stays until the next one's turn comes, so everything keeps its speed and its place in the sound
        let shown = |i: usize| frames.get(i + 1).map_or(step, |next| next - frames[i]);
        let total: i64 = (0..frames.len()).map(shown).sum();

        let read = |frame: i64| {
            let place = one.file(frame);
            let (colors, burn) = (self.colors.clone(), self.burn.clone());
            let known = vec![("Scene", one.title.to_string()), ("Frame", frame.to_string())];
            std::thread::spawn(move || Frame::read(&place, &colors, burn.as_ref(), &known))
        };
        let readers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2);
        let mut left = frames.iter().copied();
        let mut coming: VecDeque<JoinHandle<Result<Frame>>> =
            left.by_ref().take(readers.clamp(1, READERS)).map(read).collect();

        clear_beside(to);
        let mut going: Option<(Going, Stream)> = None;
        let mut note = None;
        let mut sent = 0;
        for (i, frame) in frames.iter().enumerate() {
            let picture = coming.pop_front().expect("as many come as there are frames");
            while !picture.is_finished() {
                goes(sent as f64 / total as f64)?;
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let picture = picture
                .join()
                .map_err(|_| anyhow::anyhow!("Reading {} broke", one.file(*frame).display()))??;
            coming.extend(left.next().map(read));
            let (going, stream) = match &mut going {
                Some(there) => there,
                none => {
                    let stream = Stream::of(self.codec, &picture);
                    note = stream.note(self.codec, &picture);
                    let words = self.words(&stream, first, total, one, to);
                    none.insert((Going::begin(&words?, to)?, stream))
                }
            };
            ensure!(
                picture.size == stream.pictures,
                "{} is {} x {}, and the pictures before it are {} x {}. A video has one size",
                one.file(*frame).display(),
                picture.size[0],
                picture.size[1],
                stream.pictures[0],
                stream.pictures[1]
            );
            let bytes = picture.bytes(stream.size, stream.alpha, stream.sixteen);
            for _ in 0..shown(i) {
                goes(sent as f64 / total as f64)?;
                going.send(&bytes)?;
                sent += 1;
            }
        }
        let (going, _) = going.context("There are no pictures to make a video of")?;
        going.finish(to, goes)?;
        Ok(note)
    }

    /// All that FFmpeg is told, but for the file.
    fn words(&self, stream: &Stream, first: i64, total: i64, one: &Final, to: &Path) -> Result<Vec<String>> {
        let mut all: Vec<String> = vec![];
        let mut say = |words: &[&str]| all.extend(words.iter().map(|w| w.to_string()));
        let rate = rate(self.fps);
        let deep = stream.sixteen;
        let raw = match (stream.alpha, deep) {
            (false, false) => "rgb24",
            (true, false) => "rgba",
            (false, true) => "rgb48le",
            (true, true) => "rgba64le",
        };
        let size = format!("{}x{}", stream.size[0], stream.size[1]);
        say(&["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
        say(&["-f", "rawvideo", "-pixel_format", raw, "-video_size", &size]);
        say(&["-framerate", &rate, "-i", "pipe:0"]);
        if let Some(sound) = &self.sound {
            say(&["-i", &file(sound)?]);
        }
        let slices = if stream.size.iter().all(|s| *s >= 4) { "16" } else { "0" }; // 0: as many as fit
        let (codec, pixels): (Vec<String>, &str) = match (self.codec, stream.alpha) {
            (Codec::H264, _) => {
                let crf = (42.0 - 0.3 * self.quality).round().to_string();
                let keys = self.keys.round().to_string();
                let all = [
                    "libx264",
                    "-profile:v",
                    "high",
                    "-preset",
                    "medium",
                    "-crf",
                    &crf,
                    "-g",
                    &keys,
                ];
                (all.map(String::from).into(), "yuv420p")
            }
            (Codec::ProRes, _) => (
                ["prores_ks", "-profile:v", "hq", "-vendor", "apl0"]
                    .map(String::from)
                    .into(),
                "yuv422p10le",
            ),
            (Codec::ProRes4444, alpha) => (
                [
                    "prores_ks",
                    "-profile:v",
                    "4444",
                    "-vendor",
                    "apl0",
                    "-alpha_bits",
                    "16",
                ]
                .map(String::from)
                .into(),
                if alpha { "yuva444p10le" } else { "yuv444p10le" },
            ),
            (Codec::DnxHr, _) => (
                ["dnxhd", "-profile:v", "dnxhr_hqx"].map(String::from).into(),
                "yuv422p10le",
            ),
            (Codec::Ffv1, alpha) => (
                ["ffv1", "-level", "3", "-g", "1", "-slices", slices, "-slicecrc", "1"]
                    .map(String::from)
                    .into(),
                match (alpha, deep) {
                    (false, false) => "bgr0",
                    (true, false) => "bgra",
                    (false, true) => "gbrp16le",
                    (true, true) => "gbrap16le",
                },
            ),
        };
        // Red, green and blue stay so in FFV1. The others get brightness and color apart, the way every player of HD video expects.
        let shape = format!("setsar={:.6}", self.pixel);
        let tags = "color_primaries=bt709:color_trc=bt709";
        let filter = match self.codec {
            Codec::Ffv1 => format!("format={pixels},{shape},setparams=color_primaries=bt709:color_trc=iec61966-2-1"),
            _ => format!(
                "scale=out_color_matrix=bt709:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_int+full_chroma_inp,\
                 format={pixels},{shape},setparams={tags}:colorspace=bt709:range=tv"
            ),
        };
        say(&["-map", "0:v:0", "-vf", &filter, "-c:v"]);
        say(&codec.iter().map(|w| &**w).collect::<Vec<_>>());
        let long = total as f64 / self.fps;
        if self.sound.is_some() {
            // where these frames begin in the sound; what is missing at either end is silence, and the video is as long as its pictures
            let from = (first as f64 - self.begins) / self.fps;
            let cut = match from >= 0.0 {
                true => format!("atrim=start={from:.6},asetpts=PTS-STARTPTS"),
                false => format!("adelay=delays={:.3}:all=1", -from * 1000.0),
            };
            let filter = format!("aresample={SOUND},{cut},apad,atrim=end={long:.6}");
            say(&["-map", "1:a:0", "-af", &filter, "-ar", SOUND, "-c:a"]);
            match self.codec {
                Codec::H264 => say(&["aac", "-b:a", "256k"]),
                _ => say(&["pcm_s24le"]),
            }
        }
        let kind = to.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let quick = kind != "mkv";
        if self.about {
            say(&["-metadata", &format!("title={}", one.title)]);
        }
        if quick {
            // what tells how it is packed comes first, so it plays while it still loads
            say(&["-movflags", "+faststart"]);
        }
        let whole = self.fps.round() as u32;
        if quick && self.codec != Codec::H264 && first >= 0 && COUNTED.contains(&whole) {
            say(&["-timecode", &time_code(first, whole)]); // so an editing program shows the numbers of our frames
        }
        say(&["-f", if quick { &kind } else { "matroska" }]);
        Ok(all)
    }
}

/// What all pictures of a video are given as.
struct Stream {
    pictures: [usize; 2],
    size: [usize; 2],
    alpha: bool,
    sixteen: bool,
}

impl Stream {
    fn of(codec: Codec, first: &Frame) -> Stream {
        let size = match codec {
            Codec::Ffv1 => first.size,
            _ => first.size.map(|s| s.next_multiple_of(2)), // two pixels share a color there
        };
        Stream {
            pictures: first.size,
            size,
            alpha: first.alpha && codec.has_alpha(),
            sixteen: first.sixteen(),
        }
    }

    fn note(&self, codec: Codec, first: &Frame) -> Option<String> {
        let mut all = vec![];
        if self.size != self.pictures {
            let ([w, h], name) = (self.size, codec.name());
            all.push(format!(
                "The video is {w} x {h}, as {name} takes only even numbers of pixels"
            ));
        }
        if first.alpha && !self.alpha {
            all.push(format!(
                "What is see-through is black in the video. The codecs {} keep it",
                "prores_4444 and ffv1"
            ));
        }
        (!all.is_empty()).then(|| all.join(". "))
    }
}

/// Frames a second as a share, since 23.976 is 24000 in 1001 seconds.
fn rate(fps: f64) -> String {
    let near = (fps * 1.001).round();
    if (fps - fps.round()).abs() < 1e-6 {
        format!("{fps:.0}/1")
    } else if near > 0.0 && (near / 1.001 - fps).abs() < 0.005 {
        format!("{:.0}/1001", near * 1000.0)
    } else {
        format!("{:.0}/1000", fps * 1000.0)
    }
}

/// The number of a frame as hours, minutes, seconds and frames.
fn time_code(frame: i64, fps: u32) -> String {
    let fps = i64::from(fps);
    let all = frame / fps;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        all / 3600 % 24,
        all / 60 % 60,
        all % 60,
        frame % fps
    )
}

/// A file as FFmpeg takes it, whatever is in its name.
fn file(place: &Path) -> Result<String> {
    let text = place
        .to_str()
        .with_context(|| format!("{} has letters in its name that FFmpeg can't take", place.display()))?;
    Ok(format!("file:{text}"))
}

/// Where a video grows until it is whole.
fn growing(to: &Path) -> PathBuf {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    to.with_file_name(format!(".{name}.{}", std::process::id()))
}

/// Takes away what others left of the same video that were ended by force: they are as large as videos are.
fn clear_beside(to: &Path) {
    let name = format!(".{}.", to.file_name().unwrap_or_default().to_string_lossy());
    let folder = to.parent().and_then(|f| fs::read_dir(f).ok());
    for file in folder.into_iter().flatten().flatten() {
        let left = file.file_name().to_string_lossy().into_owned();
        let number = left.strip_prefix(&name).unwrap_or_default();
        let ours = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        // Linux would take it from a process that still writes it; Windows leaves it, and it goes the next time
        let goes_on = number != std::process::id().to_string() && Path::new("/proc").join(number).exists();
        if ours && !goes_on {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// FFmpeg at work. It ends when this is dropped, and what it wrote goes.
struct Going {
    child: Child,
    to: Option<ChildStdin>,
    says: Option<JoinHandle<String>>,
    file: PathBuf,
    done: bool,
}

impl Going {
    fn begin(words: &[String], to: &Path) -> Result<Going> {
        let growing = growing(to);
        let program = encoder()?;
        let mut command = Command::new(&program);
        apart(command.args(words).arg(file(&growing)?));
        let mut child = command
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("FFmpeg, which makes the videos, can't start ({})", program.display()))?;
        let mut says = child.stderr.take().expect("it was asked for");
        let says = std::thread::spawn(move || {
            let mut all = vec![];
            let _ = says.read_to_end(&mut all); // what came until it broke is as good
            String::from_utf8_lossy(&all).into_owned()
        });
        Ok(Going {
            to: child.stdin.take(),
            child,
            says: Some(says),
            file: growing,
            done: false,
        })
    }

    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        let to = self.to.as_mut().context("FFmpeg has ended")?;
        match to.write_all(bytes) {
            Ok(()) => Ok(()),
            // it ended, and says why
            Err(e) if matches!(e.kind(), ErrorKind::BrokenPipe | ErrorKind::InvalidInput) => {
                self.to = None;
                self.child.wait()?;
                self.fails()
            }
            Err(e) => Err(e).context("FFmpeg takes no more pictures"),
        }
    }

    fn fails(&mut self) -> Result<()> {
        let says = self.says.take().and_then(|s| s.join().ok()).unwrap_or_default();
        if says.contains("No space left on device") {
            return Err(std::io::Error::from(ErrorKind::StorageFull).into()); // and that is waited for
        }
        let lines: Vec<&str> = says.lines().filter(|l| !l.trim().is_empty()).take(3).collect();
        ensure!(
            !lines.is_empty(),
            "FFmpeg, which makes the videos, was ended before this one was done"
        );
        bail!("FFmpeg says: {}", lines.join(". "))
    }

    /// Waits until all is packed, and puts it there.
    fn finish(mut self, to: &Path, goes: &mut dyn FnMut(f64) -> Result<()>) -> Result<()> {
        self.to = None;
        let ended = loop {
            if let Some(ended) = self.child.try_wait()? {
                break ended;
            }
            goes(1.0)?;
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        if !ended.success() {
            return self.fails();
        }
        // on Windows only a file that may be written can be forced to the disk
        fs::File::options().write(true).open(&self.file)?.sync_all()?;
        put_there(&self.file, to)?;
        self.done = true;
        Ok(())
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        if !self.done {
            self.to = None;
            let _ = self.child.kill(); // most often it has ended already
            let _ = self.child.wait();
            let _ = fs::remove_file(&self.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_and_time_codes_are_those_of_film() {
        for (fps, is) in [
            (24.0, "24/1"),
            (23.976, "24000/1001"),
            (29.97, "30000/1001"),
            (12.5, "12500/1000"),
            (59.94, "60000/1001"),
        ] {
            assert_eq!(rate(fps), is);
        }
        assert_eq!(time_code(24 * 3661 + 5, 24), "01:01:01:05");
    }
}
