// SPDX-License-Identifier: GPL-3.0-or-later
//! Videos of pictures that are there. What comes out is read back by FFmpeg and held to the pictures.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use orrastra_core::{Desk, Eye, Finals, Folders, Progress, Stage, Start, VideoOf, Wish, encoder};
use orrastra_output::work;
use orrastra_scene::{Scene, Value};

const WIDE: usize = 320;
const HIGH: usize = 180;

/// What a pixel of this frame shows: four fields of one color, and in the last one the frame can be told.
fn color(frame: i64, x: usize, y: usize) -> [u8; 3] {
    match (x < WIDE / 2, y < HIGH / 2) {
        (true, true) => [200, 60, 40],
        (false, true) => [30, 160, 70],
        (true, false) => [40, 70, 190],
        (false, false) => [20 * frame as u8; 3],
    }
}

fn write_png(place: &Path, frame: i64, alpha: bool) {
    let mut to = png::Encoder::new(fs::File::create(place).unwrap(), WIDE as u32, HIGH as u32);
    to.set_color(if alpha {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    let mut all = vec![];
    for (y, x) in (0..HIGH).flat_map(|y| (0..WIDE).map(move |x| (y, x))) {
        all.extend(color(frame, x, y));
        all.extend(alpha.then_some(if x < WIDE / 2 { 255 } else { 128 }));
    }
    let mut to = to.write_header().unwrap();
    to.write_image_data(&all).unwrap();
    to.finish().unwrap();
}

const EYE: Eye = Eye {
    at: [0.0; 3],
    axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    half: 0.5,
    flat: false,
};

/// The way of a person: a scene with these settings, and Make Video, or a render that also makes one.
fn make(home: &Path, pictures: &str, settings: &[(&str, Value)], anyway: bool) -> Result<(PathBuf, Progress), String> {
    let mut scene = Scene::new();
    let frames = Value::read(r#"{"frame_start": 1, "frame_end": 12, "fps": 24}"#).unwrap();
    scene.set_top("settings", frames);
    for (id, value) in settings {
        scene.set_render(id, value.clone());
    }
    let file = home.join("shot.orrastra");
    fs::write(&file, scene.write()).unwrap();
    let folders = Folders {
        person: home.join("person"),
        local: home.join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    desk.open_now(&file).unwrap();
    let renders = settings.iter().any(|(id, _)| *id == "video");
    let wish = Wish {
        video_of: (!renders).then(|| VideoOf::Named(pictures.into())),
        eye: renders.then_some(EYE),
        anyway,
        ..Wish::default()
    };
    let asked = desk.final_of(&desk.now(), &wish);
    desk.close();
    let (one, scene) = asked.map_err(|e| format!("{e:#}"))?;
    let finals = Finals::new(home.join("local/renders"));
    finals.add(&one, &scene).unwrap();
    work(&finals, &one.id).unwrap();
    Ok((one.video.clone().unwrap(), finals.progress(&one.id).unwrap()))
}

fn ffmpeg(words: &[&str]) -> Vec<u8> {
    let mut command = Command::new(encoder().unwrap());
    let did = command
        .args(["-v", "error"])
        .args(words)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let says = String::from_utf8_lossy(&did.stderr);
    assert!(did.status.success() && says.is_empty(), "{words:?}: {says}");
    did.stdout
}

/// All frames of a video, four numbers a pixel.
fn read(video: &Path) -> Vec<Vec<u8>> {
    let all = ["-i", video.to_str().unwrap(), "-f", "rawvideo"];
    let filter = "scale=in_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=rgba";
    let all = ffmpeg(&[&all[..], &["-vf", filter, "pipe:1"]].concat());
    all.chunks(WIDE * HIGH * 4).map(<[u8]>::to_vec).collect()
}

fn at(all: &[u8], x: usize, y: usize) -> [u8; 4] {
    std::array::from_fn(|k| all[(y * WIDE + x) * 4 + k])
}

#[test]
fn every_codec_keeps_the_colors_the_frames_and_what_is_see_through() {
    let home = tempfile::tempdir().unwrap();
    // every second frame, as with Step 2: each stays for two
    for frame in [1, 3, 5] {
        write_png(&home.path().join(format!("a_{frame:04}.png")), frame, false);
        write_png(&home.path().join(format!("b_{frame:04}.png")), frame, true);
    }
    for (codec, end, off, see_through) in [
        ("h264", "mp4", 4, false),
        ("prores", "mov", 3, false),
        ("prores_4444", "mov", 3, true),
        ("dnxhr", "mov", 3, false),
        ("ffv1", "mkv", 0, true),
    ] {
        for (name, alpha) in [("a", false), ("b", true)] {
            let (video, now) = make(
                home.path(),
                &format!("{name}_####.png"),
                &[("video_codec", codec.into())],
                false,
            )
            .unwrap();
            assert_eq!(now.stage, Stage::Done, "{codec}: {}", now.why);
            assert_eq!(video, home.path().join(format!("{name}.{end}")));
            assert_eq!(
                now.why.contains("see-through"),
                alpha && !see_through,
                "{codec}: {}",
                now.why
            );
            let frames = read(&video);
            assert_eq!(frames.len(), 6, "{codec}");
            for (i, all) in frames.iter().enumerate() {
                let frame = [1, 1, 3, 3, 5, 5][i];
                for (x, y) in [(40, 40), (280, 40), (40, 140), (280, 140)] {
                    let share = if alpha && !see_through && x > WIDE / 2 {
                        0.5
                    } else {
                        1.0
                    };
                    let mut wants = color(frame, x, y).map(|c| f64::from(c) * share).to_vec();
                    wants.push(if alpha && see_through && x > WIDE / 2 {
                        128.0
                    } else {
                        255.0
                    });
                    let is = at(all, x, y);
                    let far = |(a, b): (&u8, &f64)| (f64::from(*a) - b).abs();
                    let worst = is.iter().zip(&wants).map(far).fold(0.0, f64::max);
                    assert!(
                        worst <= f64::from(off) + 0.5,
                        "{codec} {name} {i}: {is:?} for {wants:?}"
                    );
                }
            }
        }
    }
}

/// 16 bits a sample, one channel. Silent but for a tone from one moment on.
fn write_sound(place: &Path, from: f64, long: f64) {
    const RATE: u32 = 44100;
    let samples: Vec<u8> = (0..(long * f64::from(RATE)) as u32)
        .flat_map(|i| {
            let t = f64::from(i) / f64::from(RATE);
            let wave = if t < from { 0.0 } else { (t * 6000.0).sin() * 16000.0 };
            (wave as i16).to_le_bytes()
        })
        .collect();
    let mut all = b"RIFF".to_vec();
    all.extend((36 + samples.len() as u32).to_le_bytes());
    all.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    all.extend(RATE.to_le_bytes());
    all.extend((RATE * 2).to_le_bytes());
    all.extend(b"\x02\0\x10\0data");
    all.extend((samples.len() as u32).to_le_bytes());
    all.extend(samples);
    fs::write(place, all).unwrap();
}

/// The scene begins at frame 1, and only 7 to 12 are there: a tone 0.375 s into the sound comes 0.125 s after frame 7.
#[test]
fn the_sound_stays_with_the_frames() {
    let home = tempfile::tempdir().unwrap();
    for frame in 7..=12 {
        write_png(&home.path().join(format!("a_{frame:04}.png")), frame, false);
    }
    write_sound(&home.path().join("tone.wav"), 0.375, 0.45); // it ends before the pictures do
    for codec in ["h264", "prores"] {
        let settings = [("video_codec", codec.into()), ("video_sound", "tone.wav".into())];
        let (video, now) = make(home.path(), "a_0009.png", &settings, false).unwrap();
        assert_eq!(now.stage, Stage::Done, "{}", now.why);
        assert_eq!(read(&video).len(), 6);
        let sound = ffmpeg(&["-i", video.to_str().unwrap(), "-ac", "1", "-f", "s16le", "pipe:1"]);
        let sound: Vec<i16> = sound
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let second = |i: usize| i as f64 / 48000.0;
        assert!((second(sound.len()) - 0.25).abs() < 0.03, "{codec}: {}", sound.len());
        let begins = second(sound.iter().position(|s| s.abs() > 4000).unwrap());
        assert!((begins - 0.125).abs() < 0.005, "{codec}: the tone comes at {begins}");
    }
    let gone = make(home.path(), "a_####.png", &[("video_sound", "gone.wav".into())], false);
    assert!(gone.unwrap_err().contains("gone.wav is not there"));
}

/// What can't be made says why, and the video that was there before stays.
#[test]
fn a_video_that_fails_costs_nothing() {
    let home = tempfile::tempdir().unwrap();
    let place = |frame: i64| home.path().join(format!("a_{frame:04}.png"));
    for frame in [1, 2, 4] {
        write_png(&place(frame), frame, false);
    }
    let refused = make(home.path(), "", &[("output", "a_####.png".into())], false).unwrap_err();
    assert!(refused.contains("missing") && refused.contains(" 3."), "{refused}");
    let (video, now) = make(home.path(), "a_####.png", &[], true).unwrap();
    assert_eq!(now.stage, Stage::Done, "{}", now.why);
    assert_eq!(read(&video).len(), 4, "the picture before the gap stays for two");
    let before = fs::read(&video).unwrap();
    let keep = [("overwrite", false.into()), ("output", "a_####.png".into())];
    let render = [&[("video", true.into())], &keep[..]].concat();
    for settings in [&keep[..], &render] {
        let refused = make(home.path(), "", settings, true).unwrap_err();
        assert!(refused.contains("a.mp4 is there already"), "{refused}");
    }

    // a picture that was cut off is named with the missing one
    let whole = fs::read(place(4)).unwrap();
    fs::write(place(4), &whole[..whole.len() / 2]).unwrap();
    let refused = make(home.path(), "a_####.png", &[], false).unwrap_err();
    assert!(
        refused.contains("missing or damaged") && refused.contains(": 3, 4."),
        "{refused}"
    );
    // Make Video on a render that was stopped: all it was asked for counts, not only what is there
    let folders = Folders {
        person: home.path().join("person"),
        local: home.path().join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    let wish = Wish {
        video_of: Some(VideoOf::Of(home.path().join("a_####.png"), (1..=6).collect())),
        ..Wish::default()
    };
    let refused = format!("{:#}", desk.final_of(&desk.now(), &wish).unwrap_err());
    desk.close();
    assert!(refused.contains(": 3, 4, 5, 6."), "{refused}");
    // one that is broken inside is only found when it is read
    let mut inside = whole.clone();
    let middle = inside.len() / 2;
    inside[middle..middle + 8].fill(0x55);
    fs::write(place(4), &inside).unwrap();
    let (_, now) = make(home.path(), "a_####.png", &[], true).unwrap();
    assert!(now.stage == Stage::Failed && now.why.contains("a_0004.png"), "{now:?}");
    assert!(fs::read(&video).unwrap() == before && place(1).exists());
    let hidden = fs::read_dir(home.path()).unwrap().flatten();
    let hidden: Vec<_> = hidden
        .map(|f| f.file_name())
        .filter(|n| n.to_string_lossy().starts_with('.'))
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");

    fs::write(&video, "notes of somebody").unwrap();
    let refused = make(home.path(), "a_####.png", &[], true).unwrap_err();
    assert!(refused.contains("is no video"), "{refused}");
}
