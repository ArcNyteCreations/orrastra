// SPDX-License-Identifier: GPL-3.0-or-later
//! Which frames a final renders, and what their files are called.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use super::video::{self, Codec, is_video};
use crate::near::meant;

/// More pictures than this at once are a slip of the finger.
const MOST: usize = 1_000_000;

/// What a picture file can be. The end of its name says which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Exr,
    Png,
    Tiff,
    Jpeg,
}

impl Format {
    pub fn of(file: &Path) -> Result<Format> {
        let end = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        Ok(match &*end {
            "exr" => Format::Exr,
            "png" => Format::Png,
            "tif" | "tiff" => Format::Tiff,
            "jpg" | "jpeg" => Format::Jpeg,
            _ if is_video(file) => bail!(
                "{} would be a video. Pictures come first: give them a name that ends in .exr or .png, and turn on Make a Video",
                crate::desk::file_name(file)
            ),
            _ => bail!(
                "A picture ends in .exr, .png, .tif or .jpg, and {} doesn't",
                crate::desk::file_name(file)
            ),
        })
    }
}

/// What stands for the words in braces.
pub(crate) struct Words {
    pub scene: String,
    pub camera: String,
    /// As 2026-12-31.
    pub date: String,
}

const WORDS: [&str; 5] = ["scene", "camera", "date", "version", "frame"];

/// The place of the files with everything filled in but the frame, whose digits stay as `#`. `many` says that there will be several.
pub(crate) fn output(text: &str, home: Option<&Path>, words: &Words, many: bool) -> Result<PathBuf> {
    let place = before_version(text, home, words, many)?;
    Ok(match place.to_string_lossy().contains(VERSION) {
        true => next_version(&place),
        false => place,
    })
}

/// The file of a video of the pictures in `pictures`. An empty text is a place beside them.
pub(crate) fn of_video(
    text: &str,
    pictures: &Path,
    home: Option<&Path>,
    words: &Words,
    codec: Codec,
) -> Result<PathBuf> {
    if text.trim().is_empty() {
        return Ok(video::beside(pictures, codec));
    }
    let place = video::ended(at_home(&filled(text.trim(), words)?, home)?, codec)?;
    Ok(match place.to_string_lossy().contains(VERSION) {
        true => next_version(&place),
        false => place,
    })
}

/// Pictures that are there already: their files with `#` for the frame, and which frames there are. The text can also be the name of one
/// of them. Of several versions the last one is meant.
pub(crate) fn pictures_there(text: &str, home: Option<&Path>, words: &Words) -> Result<(PathBuf, Vec<i64>)> {
    let place = before_version(text, home, words, false)?;
    let place = match place.to_string_lossy().contains(VERSION) {
        true => version_of(&place, 0),
        false => place,
    };
    let place = match digits(&place.to_string_lossy()) {
        Some(_) => place,
        None => {
            // the last digits of the name are the frame
            let stem = place.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let end = place.extension().unwrap_or_default().to_string_lossy().into_owned();
            let begin = stem.trim_end_matches(|c: char| c.is_ascii_digit());
            let many = stem.len() - begin.len();
            match many {
                // the setting names a still, and an animation puts the frame behind it
                0 => place.with_file_name(format!("{stem}_####.{end}")),
                _ => place.with_file_name(format!("{begin}{}.{end}", "#".repeat(many))),
            }
        }
    };
    let frames = frames_there(&place)?;
    Ok((place, frames))
}

/// Whether a file is a picture from its beginning to its end, as far as one can tell without reading all of it.
pub fn is_whole(place: &Path) -> bool {
    let look = || -> Result<bool> {
        let mut file = File::open(place)?;
        let long = file.metadata()?.len();
        ensure!(long > 32, "too short");
        let mut first = [0; 8];
        file.read_exact(&mut first)?;
        let mut last = [0; 8];
        file.seek(SeekFrom::End(-8))?;
        file.read_exact(&mut last)?;
        Ok(match Format::of(place)? {
            Format::Png => first == *b"\x89PNG\r\n\x1a\n" && last[..4] == *b"IEND",
            Format::Jpeg => first[..2] == [0xff, 0xd8] && last[6..] == [0xff, 0xd9],
            Format::Tiff => {
                let at = |b: [u8; 4]| {
                    if first[0] == b'I' {
                        u32::from_le_bytes(b)
                    } else {
                        u32::from_be_bytes(b)
                    }
                };
                let at = u64::from(at([first[4], first[5], first[6], first[7]]));
                [b"II*\0", b"MM\0*"].iter().any(|m| first[..4] == **m) && at > 0 && at < long
            }
            Format::Exr => {
                // Right behind its head lie the places of its rows, which are written last.
                file.seek(SeekFrom::Start(0))?;
                let mut head = vec![];
                (&file).take(1 << 20).read_to_end(&mut head)?;
                let mut left = &head[..];
                let meta = exr::meta::MetaData::read_from_buffered(&mut left, true)?;
                let rows: usize = meta.headers.iter().map(|h| h.chunk_count).sum();
                let end = head.len() - left.len(); // or one less: it may have looked at what comes next
                let places = |at: usize| -> Option<u64> {
                    let places = head.get(at..at + 8 * rows)?.chunks(8);
                    let mut places = places.map(|p| u64::from_le_bytes(p.try_into().expect("8 bytes")));
                    let from = (at + 8 * rows) as u64;
                    places.try_fold(0, |last, place| (place >= from).then_some(last.max(place)))
                };
                let last = [end, end - 1]
                    .into_iter()
                    .find_map(places)
                    .context("rows are missing")?;
                // which row it is, how long, and the row itself
                let mut row = [0; 8];
                file.seek(SeekFrom::Start(last))?;
                file.read_exact(&mut row)?;
                let bytes = u32::from_le_bytes([row[4], row[5], row[6], row[7]]);
                meta.headers.len() > 1 || last + 8 + u64::from(bytes) <= long
            }
        })
    };
    look().unwrap_or(false)
}

/// The frames of these pictures that are there, the first one first.
pub(crate) fn frames_there(place: &Path) -> Result<Vec<i64>> {
    let name = crate::desk::file_name(place);
    let at = digits(&name).with_context(|| format!("{name} is one picture, and a video needs several"))?;
    let (before, after) = (&name[..at.start], &name[at.end..]);
    let folder = place.parent().context("Say in which folder the pictures are")?;
    let files = std::fs::read_dir(folder)
        .with_context(|| format!("The folder {} can't be read", folder.display()))?
        .flatten();
    let mut frames: Vec<i64> = files
        .filter_map(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            let frame: i64 = name.strip_prefix(before)?.strip_suffix(after)?.parse().ok()?;
            // an empty one only keeps the place for somebody who renders it
            let is = file_of(place, frame) == folder.join(&name) && file.metadata().is_ok_and(|m| m.len() > 0);
            is.then_some(frame)
        })
        .collect();
    ensure!(!frames.is_empty(), "There are no pictures {}", place.display());
    frames.sort();
    Ok(frames)
}

/// The file of one frame of an animation, for the eye: it asks no disk, so the version stays open.
pub(crate) fn example(text: &str, home: Option<&Path>, words: &Words, frame: i64) -> Result<String> {
    let place = file_of(&before_version(text, home, words, true)?, frame);
    Ok(place.to_string_lossy().replace(VERSION, "{version}"))
}

fn before_version(text: &str, home: Option<&Path>, words: &Words, many: bool) -> Result<PathBuf> {
    let text = text.trim();
    ensure!(!text.is_empty(), "Say which file the picture goes into");
    let mut said = filled(text, words)?;
    let from = said.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let name = said[from..].to_owned();
    ensure!(
        !name.trim_start_matches('.').is_empty(),
        "{text} is a folder. Say what the files in it are called"
    );
    if Path::new(&name).extension().is_none() {
        said += ".exr";
    }
    if many && digits(&said).is_none() {
        let dot = said.rfind('.').expect("just seen or added");
        said.insert_str(dot, "_####");
    }
    let place = at_home(&said, home)?;
    Format::of(&place)?;
    Ok(place)
}

fn at_home(text: &str, home: Option<&Path>) -> Result<PathBuf> {
    let place = PathBuf::from(text);
    Ok(match home {
        Some(home) if place.is_relative() => home.join(place),
        None if place.is_relative() => bail!(
            "{text} is meant beside the scene's file, and this scene has none yet. Save it, or write where the files go from the drive on"
        ),
        _ => place,
    })
}

/// The same with the name of the camera in it, before the frame, so that takes don't write over each other.
pub(crate) fn of_takes(text: &str) -> String {
    let text = text.trim();
    if text.contains("{camera}") {
        return text.into();
    }
    let from = text.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let name = &text[from..];
    let ends = name
        .rfind('.')
        .filter(|dot| !name[*dot..].contains('}'))
        .unwrap_or(name.len());
    let frame = digits(name).map(|d| d.start).or_else(|| name.rfind("{frame}"));
    let at = from + frame.unwrap_or(ends);
    let before = text[..at].trim_end_matches(['_', '.', '-', ' ']);
    let gap = &text[before.len()..at];
    match before.len() > from {
        true => format!(
            "{before}_{{camera}}{}{}",
            if gap.is_empty() && frame.is_some() { "_" } else { gap },
            &text[at..]
        ),
        false => format!(
            "{}{{camera}}{}{}",
            &text[..from],
            if frame.is_some() { "_" } else { "" },
            &text[at..]
        ),
    }
}

/// Stands for the version until it is known. No file can be called so on Windows.
const VERSION: &str = "?version?";

fn filled(text: &str, words: &Words) -> Result<String> {
    let mut said = String::new();
    let mut rest = text;
    while let Some(from) = rest.find('{') {
        said += &rest[..from];
        let long = rest[from..]
            .find('}')
            .with_context(|| format!("A brace is open in {text}: write {{scene}}, for example"))?;
        match &rest[from + 1..from + long] {
            "scene" => said += &fit(&words.scene),
            "camera" => said += &fit(&words.camera),
            "date" => said += &words.date,
            "version" => said += VERSION,
            "frame" => said += "####",
            other => bail!(
                "Nothing is called {{{other}}} in the name of a file{}",
                meant(other, WORDS.into_iter())
            ),
        }
        rest = &rest[from + long + 1..];
    }
    Ok(said + rest)
}

/// Without what no file can be called.
fn fit(name: &str) -> String {
    let fit = |c: char| {
        if c.is_control() || "<>:\"/\\|?*#".contains(c) {
            '_'
        } else {
            c
        }
    };
    let name: String = name.trim().trim_end_matches('.').chars().map(fit).collect();
    if name.is_empty() { "scene".into() } else { name }
}

/// Where the digits of the frame go: the last row of `#` in the name of the file.
fn digits(place: &str) -> Option<Range<usize>> {
    let from = place.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let end = from + place[from..].rfind('#')? + 1;
    let begin = place[from..end].trim_end_matches('#').len() + from;
    Some(begin..end)
}

/// The file of this frame.
pub fn file_of(output: &Path, frame: i64) -> PathBuf {
    let place = output.to_string_lossy();
    match digits(&place) {
        None => output.into(),
        Some(at) => {
            let long = at.len() + usize::from(frame < 0);
            format!("{}{frame:0long$}{}", &place[..at.start], &place[at.end..]).into()
        }
    }
}

/// One past the highest version that is there, in a folder or in the names of files.
fn next_version(place: &Path) -> PathBuf {
    version_of(place, 1)
}

/// So many past the highest version that is there.
fn version_of(place: &Path, past: u64) -> PathBuf {
    let place = place.to_string_lossy();
    let at = place.find(VERSION).expect("whoever calls saw it");
    let from = place[..at].rfind(['/', '\\']).map_or(0, |i| i + 1);
    let part = &place[from..];
    let part = &part[..part.find(['/', '\\']).unwrap_or(part.len())]; // the folder or file that has the version in its name
    let (before, after) = part.split_once(VERSION).expect("it is in there");
    // behind it the frame can stand, and the name can go on
    let after = after.split(['#', '?']).next().unwrap_or_default();
    let version = |name: &str| -> Option<u64> {
        let rest = name.strip_prefix(before)?;
        let long = rest.bytes().take_while(u8::is_ascii_digit).count();
        rest[long..].starts_with(after).then(|| rest[..long].parse().ok())?
    };
    let names = std::fs::read_dir(if from == 0 { "." } else { &place[..from] });
    let names = names.into_iter().flatten().flatten();
    let last = names.filter_map(|f| version(&f.file_name().to_string_lossy())).max();
    let next = format!("{:03}", last.map_or(1, |v| v + past));
    place.replace(VERSION, &next).into()
}

/// Reads "1, 5, 10-20" and "1-48x2", with commas or spaces between. Each frame once, in the order they are written.
pub fn frames_in(text: &str) -> Result<Vec<i64>> {
    let wrong = |part: &str| format!("{part} is no frame. Write 12, 10-20 or 1-48x2, with commas between");
    let (mut all, mut seen) = (vec![], HashSet::new());
    for part in text.split([',', ';', ' ']).filter(|p| !p.is_empty()) {
        let (range, step) = part.split_once(['x', 'X']).unwrap_or((part, "1"));
        let step: usize = step.parse().ok().filter(|s| *s > 0).with_context(|| wrong(part))?;
        // a minus at the very start belongs to the number
        let cut = range.char_indices().skip(1).find(|(_, c)| *c == '-').map(|(i, _)| i);
        let (first, last) = cut.map_or((range, range), |i| (&range[..i], &range[i + 1..]));
        let [first, last] = [first, last].map(|n| n.parse::<i64>().ok());
        let (first, last) = first.zip(last).with_context(|| wrong(part))?;
        ensure!(first <= last, "{part}: the start frame is larger than the end frame");
        ensure!(
            last.saturating_sub(first) as usize / step < MOST,
            "{part} are too many frames"
        );
        all.extend((first..=last).step_by(step).filter(|f| seen.insert(*f)));
    }
    ensure!(all.len() <= MOST, "These are too many frames at once");
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        Words {
            scene: "Hall: 2".into(),
            camera: "Wide".into(),
            date: "2026-12-31".into(),
        }
    }

    #[test]
    fn names_are_filled_in() {
        let home = Some(Path::new("/films"));
        let name =
            |text: &str, many| output(text, home, &words(), many).map(|p| p.to_string_lossy().replace('\\', "/"));
        assert_eq!(
            name("out/{scene}_####.exr", true).unwrap(),
            "/films/out/Hall_ 2_####.exr"
        );
        assert_eq!(name("/a.b/{camera}", true).unwrap(), "/a.b/Wide_####.exr");
        assert_eq!(name("still.png", false).unwrap(), "/films/still.png");
        assert_eq!(name("x{date}##.tif", true).unwrap(), "/films/x2026-12-31##.tif");
        for wrong in ["", "out/", "a.gif", "{sene}.png", "{scene.png"] {
            assert!(name(wrong, true).is_err(), "{wrong}");
        }
        assert!(output("a.png", None, &words(), false).is_err());
        let file = |output: &str, frame| file_of(Path::new(output), frame).to_string_lossy().into_owned();
        assert_eq!(file("/s#1/a_####.png", 12), "/s#1/a_0012.png");
        assert_eq!(file("/a_##.png", 12345), "/a_12345.png");
        assert_eq!(file("/a_###.png", -4), "/a_-004.png");
        assert_eq!(file("/a#/b.png", 4), "/a#/b.png");
    }

    #[test]
    fn takes_have_the_camera_in_their_names() {
        for (text, wants) in [
            ("renders/{scene}_####.exr", "renders/{scene}_{camera}_####.exr"),
            ("a.b/shot.png", "a.b/shot_{camera}.png"),
            ("####.png", "{camera}_####.png"),
            ("x{frame}.png", "x_{camera}_{frame}.png"),
            ("{camera}/#.png", "{camera}/#.png"),
            ("a", "a_{camera}"),
        ] {
            assert_eq!(of_takes(text), wants);
        }
    }

    #[test]
    fn versions_go_up() {
        let home = tempfile::tempdir().unwrap();
        let name = |text: &str| {
            let place = output(text, Some(home.path()), &words(), true).unwrap();
            place
                .strip_prefix(home.path())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        };
        assert_eq!(name("v{version}/a_####.png"), "v001/a_####.png");
        std::fs::create_dir(home.path().join("v007")).unwrap();
        assert_eq!(name("v{version}/a_####.png"), "v008/a_####.png");
        std::fs::write(home.path().join("a_v002_0001.png"), "").unwrap();
        assert_eq!(name("a_v{version}_####.png"), "a_v003_####.png");
        let shown = example("a_v{version}/{camera}.png", Some(Path::new("")), &words(), 12).unwrap();
        assert_eq!(shown, "a_v{version}/Wide_0012.png");
    }

    #[test]
    fn pictures_that_are_there_are_found() {
        let home = tempfile::tempdir().unwrap();
        for name in [
            "v001/a_0001.png",
            "v002/a_0001.png",
            "v002/a_0003.png",
            "v002/a_12345.png",
            "v002/a_02.png",
            "v002/a_0005.exr",
            "v002/b_0007.png",
        ] {
            let file = home.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        }
        std::fs::write(home.path().join("v002/a_0004.png"), "").unwrap();
        let find = |text: &str| pictures_there(text, Some(home.path()), &words());
        for text in ["v{version}/a_####.png", "v002/a_0003.png", "v002/a.png"] {
            let (place, frames) = find(text).unwrap();
            assert_eq!(place, home.path().join("v002/a_####.png"), "{text}");
            assert_eq!(frames, [1, 3, 12345], "{text}");
        }
        assert!(find("v002/c_####.png").is_err() && find("v003/a_####.png").is_err());
    }

    #[test]
    fn frames_are_read() {
        let read = |text| frames_in(text).ok();
        assert_eq!(read("12"), Some(vec![12]));
        assert_eq!(read("5, 1-7x3 4"), Some(vec![5, 1, 4, 7]));
        assert_eq!(read("-3--1"), Some(vec![-3, -2, -1]));
        for wrong in ["a", "5-1", "1-5x0", "1-", "1-99999999999"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }
}
