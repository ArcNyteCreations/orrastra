// SPDX-License-Identifier: GPL-3.0-or-later
//! Videos: always made of pictures that are in their files. Here is what is known before one is made; the making is in `crates/output`.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::Scene;

use crate::desk::file_name;
use crate::near::meant;

/// How the pictures of a video are packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    ProRes,
    ProRes4444,
    DnxHr,
    Ffv1,
}

impl Codec {
    pub const ALL: [Codec; 5] = [Codec::H264, Codec::ProRes, Codec::ProRes4444, Codec::DnxHr, Codec::Ffv1];

    pub fn of(scene: &Scene) -> Codec {
        let said = scene.render_setting("video_codec").text().unwrap_or_default();
        let found = Codec::ALL.into_iter().find(|c| c.id() == said);
        found.unwrap_or(Codec::H264)
    }

    /// As the setting has it.
    fn id(self) -> &'static str {
        match self {
            Codec::H264 => "h264",
            Codec::ProRes => "prores",
            Codec::ProRes4444 => "prores_4444",
            Codec::DnxHr => "dnxhr",
            Codec::Ffv1 => "ffv1",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::ProRes => "ProRes",
            Codec::ProRes4444 => "ProRes 4444",
            Codec::DnxHr => "DNxHR",
            Codec::Ffv1 => "FFV1",
        }
    }

    /// How its files end, the usual one first.
    fn endings(self) -> &'static [&'static str] {
        match self {
            Codec::H264 => &["mp4", "mov", "mkv"],
            Codec::ProRes | Codec::ProRes4444 | Codec::DnxHr => &["mov"],
            Codec::Ffv1 => &["mkv"],
        }
    }

    pub fn has_alpha(self) -> bool {
        matches!(self, Codec::ProRes4444 | Codec::Ffv1)
    }
}

/// Everything that ends a video's file name, to tell what somebody typed.
const ENDINGS: [&str; 6] = ["mp4", "mov", "mkv", "webm", "avi", "mxf"];

/// Whether a name is one of a video, which no single picture can be.
pub(super) fn is_video(file: &Path) -> bool {
    let end = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    ENDINGS.contains(&&*end)
}

/// The file beside the pictures, with their name but for the frame.
pub(super) fn beside(pictures: &Path, codec: Codec) -> PathBuf {
    let stem = pictures.file_stem().unwrap_or_default().to_string_lossy();
    let name = match stem.rfind('#') {
        None => stem.to_string(),
        Some(end) => {
            let begin = stem[..=end]
                .trim_end_matches('#')
                .trim_end_matches(['_', '.', '-', ' ']);
            format!("{begin}{}", &stem[end + 1..])
        }
    };
    let name = if name.is_empty() { "video" } else { &name };
    pictures.with_file_name(format!("{name}.{}", codec.endings()[0]))
}

/// The place with its ending, when this codec can go into such a file.
pub(super) fn ended(place: PathBuf, codec: Codec) -> Result<PathBuf> {
    let name = file_name(&place);
    ensure!(!name.contains('#'), "{name}: a video is one file, so its name has no #");
    if !is_video(&place) {
        // what is behind a dot may be a part of the name
        return Ok(place.with_file_name(format!("{name}.{}", codec.endings()[0])));
    }
    let end = place.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    ensure!(
        codec.endings().contains(&&*end),
        "{} doesn't go into a .{end} file. Call it .{}, or take another Video Codec",
        codec.name(),
        codec.endings().join(" or .")
    );
    Ok(place)
}

/// What would only be found out after all pictures are rendered.
pub(super) fn may_be_made(scene: &Scene, [width, height]: [u32; 2]) -> Result<()> {
    encoder()?;
    if Codec::of(scene) == Codec::DnxHr {
        ensure!(
            width >= 256 && height >= 120,
            "DNxHR takes no pictures under 256 x 120, and these are {width} x {height}"
        );
    }
    if let Some(sound) = sound(scene)? {
        ensure!(sound.is_file(), "The sound {} is not there", sound.display());
    }
    Ok(())
}

/// The sound that goes into the video of this scene.
pub fn sound(scene: &Scene) -> Result<Option<PathBuf>> {
    let text = scene.render_setting("video_sound").text().unwrap_or_default().trim();
    if text.is_empty() {
        return Ok(None);
    }
    let path = Path::new(text);
    if path.is_absolute() {
        return Ok(Some(path.into()));
    }
    let home = scene
        .home()
        .with_context(|| format!("{text} is meant beside the scene's file, and this scene has none yet"))?;
    Ok(Some(home.join(path)))
}

/// What words in a picture can say, as a person writes it.
const WORDS: [&str; 11] = [
    "scene", "date", "time", "frame", "camera", "lens", "focus", "size", "samples", "seconds", "note",
];

/// Whether all that is to be burned in is something we know.
pub(super) fn known_words(text: &str) -> Result<()> {
    for word in text.split([',', ' ']).filter(|w| !w.is_empty()) {
        if !WORDS.contains(&word) {
            bail!(
                "Nothing called {word} can be burned into a picture{}. There are {}",
                meant(word, WORDS.into_iter()),
                WORDS.join(", ")
            );
        }
    }
    Ok(())
}

/// The frames that are missing between these, which are in order: most often they are evenly apart.
pub(super) fn missing(frames: &[i64]) -> Vec<i64> {
    let step = step(frames);
    let gaps = frames
        .windows(2)
        .flat_map(|w| (w[0]..w[1]).step_by(step as usize).skip(1));
    gaps.take(100).collect() // it only tells the first ones
}

/// How far apart frames are, the first one first: a video shows each picture until the next one's turn comes.
pub fn step(frames: &[i64]) -> i64 {
    frames.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(1).max(1)
}

/// Whether the video may go there: nothing is there, or a video.
pub(super) fn may_replace(place: &Path) -> Result<()> {
    let mut first = vec![];
    let read = File::open(place).and_then(|f| f.take(8).read_to_end(&mut first));
    let is = first.starts_with(b"\x1a\x45\xdf\xa3") || first.get(4..8).is_some_and(|kind| KINDS.contains(&kind));
    ensure!(
        read.is_err() || first.is_empty() || is,
        "{} is there and is no video, so it stays. Give the video another name",
        place.display()
    );
    Ok(())
}

/// What a .mp4 or .mov begins with.
const KINDS: [&[u8]; 6] = [b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip"];

/// The program that makes videos, FFmpeg: the one beside the app; for work on Orrastra itself, the one of `ORRASTRA_FFMPEG` or Linux's own.
pub fn encoder() -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "ffmpeg/ffmpeg.exe"
    } else {
        "ffmpeg/ffmpeg"
    };
    let beside = std::env::current_exe().ok();
    let beside = beside.and_then(|exe| Some(exe.parent()?.join(name)).filter(|p| p.is_file()));
    let own = std::env::var_os("ORRASTRA_FFMPEG")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);
    match own.or(beside) {
        Some(ffmpeg) => Ok(ffmpeg),
        None if cfg!(windows) => {
            bail!("The folder ffmpeg beside Orrastra is missing, and it makes the videos. Unpack Orrastra again")
        }
        None => Ok("ffmpeg".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_named_after_its_pictures() {
        let name = |text: &str, codec| beside(Path::new(text), codec).to_string_lossy().replace('\\', "/");
        assert_eq!(name("/a/shot_####.exr", Codec::H264), "/a/shot.mp4");
        assert_eq!(name("/a/s.1_##_v2.png", Codec::ProRes), "/a/s.1_v2.mov");
        assert_eq!(name("/a#/####.png", Codec::Ffv1), "/a#/video.mkv");
        let typed = |text: &str, codec| ended(text.into(), codec).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(typed("shot.v2", Codec::DnxHr).unwrap(), "shot.v2.mov");
        assert_eq!(typed("shot.MOV", Codec::H264).unwrap(), "shot.MOV");
        assert_eq!((missing(&[1, 3, 5, 9, 11]), missing(&[4])), (vec![7], vec![]));
        assert!(typed("shot.mp4", Codec::ProRes).is_err() && typed("a_##.mp4", Codec::H264).is_err());
    }
}
