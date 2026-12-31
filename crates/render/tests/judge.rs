// SPDX-License-Identifier: GPL-3.0-or-later
//! What the judge says of pictures made up here, whose differences are known.

use std::fs;
use std::path::{Path, PathBuf};

use orrastra_render::judge::{Limits, Picture, blind, flicker, flip, light_error, old_pictures, write_png};

const SIZE: [usize; 2] = [160, 96];

/// A wall in warm light that falls off, with boards, and a scratch as wide as a pixel if there is to be one.
fn wall(scratch: bool) -> Vec<[f32; 3]> {
    let pixel = |i: usize| {
        let (x, y) = (i % SIZE[0], i / SIZE[0]);
        let light = 0.1 + 0.5 * x as f32 / SIZE[0] as f32;
        let board = if x % 40 < 2 { 0.4 } else { 1.0 };
        let scratch = if scratch && y == 40 + x / 8 && (60..100).contains(&x) {
            2.0
        } else {
            1.0
        };
        [0.9, 0.7, 0.5].map(|c| c * light * board * scratch)
    };
    (0..SIZE[0] * SIZE[1]).map(pixel).collect()
}

fn picture(pixels: Vec<[f32; 3]>) -> Picture {
    Picture::new(SIZE, pixels).unwrap()
}

/// Grain that is the same for the same `seed`: each pixel brighter or darker by up to `much` of itself.
fn grainy(mut pixels: Vec<[f32; 3]>, much: f32, seed: u32) -> Picture {
    for (i, p) in pixels.iter_mut().enumerate() {
        let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        let off = ((h ^ (h >> 15)) as f32 / u32::MAX as f32 * 2.0 - 1.0) * much;
        *p = p.map(|v| v * (1.0 + off));
    }
    picture(pixels)
}

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn old_app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app")
}

fn old(name: &str) -> Picture {
    Picture::read(&old_app().join(format!("answers/pictures/{name}.png"))).unwrap()
}

fn changed(from: &Picture, f: impl Fn(usize, usize, [f32; 3]) -> [f32; 3]) -> Picture {
    let [width, _] = from.size();
    let pixels = from
        .pixels()
        .iter()
        .enumerate()
        .map(|(i, p)| f(i % width, i / width, *p))
        .collect();
    Picture::new(from.size(), pixels).unwrap()
}

/// NVIDIA's own program (flip-evaluator 1.7, at its standard distance) on the same pairs of files.
#[test]
fn flip_says_what_nvidias_does() {
    let score = |one: &str, other: &str| {
        let score = flip(&old(one), &old(other)).unwrap().score();
        (score.mean, score.p99)
    };
    for (one, other, mean, p99) in [
        ("cottage_interior", "effects", 0.748_114, 0.969_715),
        ("keyed", "parts", 0.499_774, 0.962_788),
        ("village", "vehicle", 0.068_960, 0.703_982),
    ] {
        let (our_mean, our_p99) = score(one, other);
        assert!(
            (our_mean - mean).abs() < 2e-4 && (our_p99 - p99).abs() < 1e-3,
            "{one}, {other}: {our_mean} {our_p99}, not {mean} {p99}"
        );
    }
}

#[test]
fn a_lost_scratch_is_too_much_though_the_mean_hardly_moves() {
    let limits = Limits {
        mean: 0.02,
        p99: 0.1,
        worst_tile: 0.08,
    };
    let reference = picture(wall(true));
    let grain = flip(&reference, &grainy(wall(true), 0.02, 1)).unwrap().score();
    assert!(
        limits.broken_by(&grain).is_empty(),
        "a little grain is the same: {grain:?}"
    );
    let lost = flip(&reference, &picture(wall(false))).unwrap().score();
    assert!(lost.mean < limits.mean, "{lost:?}");
    let broken = limits.broken_by(&lost).join("; ");
    assert!(broken.contains("the worst tile"), "{broken} {lost:?}");
    assert!(
        (50..100).contains(&lost.at[0]) && (30..56).contains(&lost.at[1]),
        "it says where: {lost:?}"
    );
}

#[test]
fn light_that_is_made_up_is_measured_and_stray_pixels_are_named() {
    let reference = picture(vec![[1.0, 2.0, 0.5]; SIZE[0] * SIZE[1]]);
    let mut pixels: Vec<[f32; 3]> = reference.pixels().iter().map(|p| p.map(|v| v * 1.1)).collect();
    pixels[5 * SIZE[0] + 7] = [900.0, 2.0, 0.5];
    let stray = picture(pixels);
    let error = light_error(&reference, &stray).unwrap();
    // a tenth too much is 0.01 squared, a little less because of what keeps the dark from counting without end
    assert!((0.0097..0.01).contains(&error.without_worst), "{}", error.without_worst);
    assert!(error.with_worst > 10.0, "{}", error.with_worst);
    let first = &error.worst[0];
    assert_eq!((first.at, first.test[0]), ([7, 5], 900.0));
    // the same out of a file, where light over 1 has to stay and nothing may be turned over
    let file = folder("light").join("stray.exr");
    exr::prelude::write_rgb_file(&file, SIZE[0], SIZE[1], |x, y| {
        <(f32, f32, f32)>::from(stray.pixels()[y * SIZE[0] + x])
    })
    .unwrap();
    assert_eq!(Picture::read(&file).unwrap().pixels(), stray.pixels());
    let dim = light_error(
        &reference,
        &picture(reference.pixels().iter().map(|p| p.map(|v| v * 0.98)).collect()),
    )
    .unwrap();
    assert!((dim.brightness - 0.98).abs() < 1e-4);
}

#[test]
fn only_what_changes_in_time_flickers() {
    let clip = |much: f32, seed: fn(u32) -> u32| {
        flicker((0..4).map(|frame| Ok((picture(wall(true)), grainy(wall(true), much, seed(frame)))))).unwrap()
    };
    let still = clip(0.2, |_| 1);
    let (calm, wild) = (clip(0.05, |frame| frame), clip(0.2, |frame| frame));
    assert!(still.mean < 1e-6, "{}", still.mean);
    assert!(
        calm.mean > 0.01 && wild.mean > calm.mean * 2.0,
        "{} {}",
        calm.mean,
        wild.mean
    );
    // a scratch that is gone in the third frame, and stays gone
    let lost = flicker((0..4).map(|frame| Ok((picture(wall(true)), picture(wall(frame < 2)))))).unwrap();
    assert_eq!(lost.frame, 2);
    assert!(lost.worst_tile > 0.05, "{}", lost.worst_tile);
}

/// The limits let through what differs by grain only, and stop faults a person would see.
#[test]
fn old_pictures_have_limits_that_tell_grain_from_faults() {
    let all = old_pictures(&old_app()).unwrap();
    assert_eq!(
        all.len(),
        old_app().join("answers/pictures").read_dir().unwrap().count(),
        "each picture has its limits"
    );
    for limited in &all {
        let reference = old(&limited.name);
        let [width, _] = reference.size();
        let broken = |test: &Picture| limited.limits.broken_by(&flip(&reference, test).unwrap().score());
        let whole = changed(&reference, |x, y, p| {
            if (x * 7 + y * 13) % 5 == 0 {
                p.map(|v| v * 1.02)
            } else {
                p
            }
        });
        assert!(broken(&whole).is_empty(), "{}: {:?}", limited.name, broken(&whole));
        let faults = [
            ("a fifth darker", changed(&reference, |_, _, p| p.map(|v| v * 0.8))),
            (
                "moved by 3 pixels",
                changed(&reference, |x, y, _| reference.pixels()[y * width + (x + 3) % width]),
            ),
            (
                "a warmer lamp",
                changed(&reference, |_, _, [r, g, b]| [r * 1.15, g, b * 0.8]),
            ),
            (
                "nothing in the middle",
                changed(&reference, |x, y, p| {
                    if x.abs_diff(160) < 60 && y.abs_diff(90) < 50 {
                        reference.pixels()[4 * width + 4]
                    } else {
                        p
                    }
                }),
            ),
        ];
        for (fault, test) in faults {
            assert!(!broken(&test).is_empty(), "{}: {fault} goes through", limited.name);
        }
    }
}

#[test]
fn blind_pairs_are_answered_before_they_are_opened() {
    let folder = folder("blind");
    let write = |name: &str, scratch: bool| {
        write_png(&folder.join(name), SIZE, &picture(wall(scratch)).shown()).unwrap();
        folder.join(name)
    };
    let (one, other) = (write("with.png", true), write("without.png", false));
    let mut wanted = blind::Wanted {
        one,
        other,
        at: vec![],
        crops: 1,
        pairs: 20,
        per_second: 24,
    };
    let pairs = folder.join("scratch");
    let (key, count) = blind::make(&wanted, &pairs).unwrap();
    assert_eq!((count, pairs.read_dir().unwrap().count()), (24, 24));
    assert!(
        blind::make(&wanted, &pairs).is_err(),
        "pairs that were shown are never made anew"
    );

    // someone who sees the scratch, which is brighter: twice as wide a picture, and the sum of each half
    let light = |half: &[[f32; 3]]| half.iter().map(|p| f64::from(p[0])).sum::<f64>();
    let mut answers = Vec::new();
    for n in 1..=count {
        let sheet = Picture::read(&pairs.join(format!("pair-{n:02}.png"))).unwrap();
        // under the strip with the number, which is brighter on the left
        let rows = sheet.pixels().chunks_exact(sheet.size()[0]).skip(60);
        let [left, right] = rows.fold([0.0, 0.0], |sum, row| {
            [
                sum[0] + light(&row[..row.len() / 2]),
                sum[1] + light(&row[row.len() / 2..]),
            ]
        });
        answers.push(format!(
            "{n} {}",
            if (left - right).abs() < 1.0 {
                "same"
            } else if left > right {
                "left"
            } else {
                "right"
            }
        ));
    }
    let few = blind::open(&key, &answers[1..].join(", ")).unwrap_err().to_string();
    assert_eq!(few, "these pairs have no answer yet: 1");
    let said = blind::open(&key, &answers.join(", ")).unwrap();
    assert!(
        said.contains("with.png: 20 of 20") && said.contains("Past chance"),
        "{said}"
    );
    assert!(
        said.contains("Of the 4 that were the same picture twice, 4 were called the same"),
        "{said}"
    );
    assert!(
        blind::open(&key, &answers.join(", ")).is_err(),
        "answers can't be given again once it was opened"
    );

    // a crop that lacks the scratch would count as "can't tell them apart"
    let wide = |name: &str| {
        let narrow = picture(wall(name == "wide-with.png")).shown();
        let rows: Vec<_> = narrow
            .as_chunks::<{ SIZE[0] }>()
            .0
            .iter()
            .flat_map(|row| [&row[..], &[[90; 3]; 400][..]].concat())
            .collect();
        write_png(&folder.join(name), [SIZE[0] + 400, SIZE[1]], &rows).unwrap();
        folder.join(name)
    };
    (wanted.one, wanted.other, wanted.at) = (wide("wide-with.png"), wide("wide-without.png"), vec![[0, 0], [200, 0]]);
    let refused = format!("{:#}", blind::make(&wanted, &folder.join("wide")).unwrap_err());
    assert!(
        refused.contains("in the crop at 200, 0 the two are the same"),
        "{refused}"
    );
}
