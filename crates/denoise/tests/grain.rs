// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures without their grain, held to what Intel's own program makes of the same ones.

use std::f32::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use half::f16;
use orrastra_denoise::Denoiser;
use orrastra_gpu::{Buffer, Card};

/// As in render/shaders/grainy.slang.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Grainy {
    light: [f32; 3],
    off: f32,
    facing: [i16; 2],
    color: [u8; 4],
}

const SIZE: [u32; 2] = [150, 90];

/// A ball over checkers, with the grain of a few samples. `off` is how strong its grain is said to be.
fn ball(size: [u32; 2], off: f32) -> Vec<Grainy> {
    let mut chance = 7u32;
    let mut next = || {
        chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (chance >> 8) as f32 / (1 << 24) as f32
    };
    let [w, h] = size.map(|s| s as f32);
    let pixel = |i: u32| {
        let [x, y] = [(i % size[0]) as f32 - w / 2.0, (i / size[0]) as f32 - h / 2.0];
        let out = (x * x + y * y).sqrt() / (0.35 * h);
        let on = (x / 12.0).floor() as i32 + (y / 12.0).floor() as i32;
        let color = if out < 1.0 {
            [200, 60, 30, 0]
        } else {
            [[40, 40, 50, 0], [220, 210, 200, 0]][on.rem_euclid(2) as usize]
        };
        // as `pack_way16` has it: a way with z > 0 stays as it is, over the sum of its sides
        let n = if out < 1.0 {
            let n = [x, y].map(|k| k / (0.35 * h));
            let z = (1.0 - out * out).sqrt();
            n.map(|k| k / (n[0].abs() + n[1].abs() + z))
        } else {
            [0.0; 2]
        };
        let bright = 3.0 * (1.2 + (y / h * PI).sin()) * if out < 1.0 { 1.3 - out } else { 1.0 };
        let grain = -(0..4).map(|_| next().max(1e-6).ln()).sum::<f32>() / 4.0;
        Grainy {
            light: [0, 1, 2].map(|k| f32::from(color[k]) / 255.0 * bright * grain),
            off,
            facing: n.map(|k| (k * 32767.0).round() as i16),
            color,
        }
    };
    (0..size[0] * size[1]).map(pixel).collect()
}

fn card() -> Arc<Card> {
    Arc::new(Card::open(None).unwrap())
}

fn clean(denoiser: &mut Denoiser, card: &Arc<Card>, grainy: &[Grainy], size: [u32; 2]) -> Vec<[f32; 3]> {
    let grainy = Buffer::of(card, grainy).unwrap();
    denoiser.clean(&grainy, size, |_| Ok(true)).unwrap().unwrap()
}

fn intels() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ball.bin")
}

#[test]
fn it_comes_out_as_from_open_image_denoise() {
    let card = card();
    let made = clean(&mut Denoiser::new(&card).unwrap(), &card, &ball(SIZE, 1e30), SIZE);
    let intels = fs::read(intels()).unwrap();
    let intels = intels.as_chunks().0.iter().map(|b| f16::from_le_bytes(*b).to_f32());
    let made: Vec<f32> = made.into_iter().flatten().collect();
    assert_eq!(made.len(), intels.len());
    // the measure of its own tests, which ask for 0.003
    let off = made.iter().zip(intels).map(|(a, b)| (a - b).abs() / (a + b + 0.01));
    let off = off.sum::<f32>() / made.len() as f32;
    println!("{off}");
    assert!(off < 0.001, "{off}");
    assert_eq!(card.mistakes(), 0);
}

/// Where the grain is too weak to be grainy the plain mean stays, to the bit.
#[test]
fn what_is_clean_stays_as_it_is() {
    let card = card();
    let grainy = ball(SIZE, 0.0);
    let made = clean(&mut Denoiser::new(&card).unwrap(), &card, &grainy, SIZE);
    assert!(made.iter().zip(&grainy).all(|(made, grainy)| *made == grainy.light));
}

#[test]
fn nobody_sees_where_tiles_meet() {
    let card = card();
    let size = [250, 230];
    let grainy = ball(size, 1e30);
    let mut denoiser = Denoiser::new(&card).unwrap();
    let whole = clean(&mut denoiser, &card, &grainy, size);
    denoiser.tiles_of(224);
    assert!(clean(&mut denoiser, &card, &grainy, size) == whole);
    // and it ends when it is told to
    let grainy = Buffer::of(&card, &grainy).unwrap();
    assert!(denoiser.clean(&grainy, size, |part| Ok(part < 0.5)).unwrap().is_none());
}

/// `oidnDenoise` (version 2.5.1, `--device cpu --hdr ball.pfm --alb color.pfm --nrm facing.pfm -o clean.pfm`) gets the picture from the
/// folder in ORRASTRA_BALL. The second time around its answer is there and is taken over.
#[test]
#[ignore = "it makes what the test above reads"]
fn take_intels_answer() {
    let folder = PathBuf::from(std::env::var_os("ORRASTRA_BALL").unwrap());
    let head = format!("PF\n{} {}\n-1.0\n", SIZE[0], SIZE[1]);
    // such a file begins with its last row
    let rows =
        |all: Vec<[f32; 3]>| -> Vec<[f32; 3]> { all.chunks(SIZE[0] as usize).rev().flatten().copied().collect() };
    if let Ok(clean) = fs::read(folder.join("clean.pfm")) {
        let clean = &clean[clean.len() - ball(SIZE, 0.0).len() * 12..];
        let all: Vec<u8> = rows(bytemuck::pod_collect_to_vec(clean))
            .into_iter()
            .flatten()
            .flat_map(|x| f16::from_f32(x).to_le_bytes())
            .collect();
        return fs::write(intels(), all).unwrap();
    }
    let grainy = ball(SIZE, 0.0);
    let way = |s: &Grainy| {
        let [x, y] = s.facing.map(|k| f32::from(k) / 32767.0);
        let z = 1.0 - x.abs() - y.abs();
        [x, y, z].map(|k| k / (x * x + y * y + z * z).sqrt())
    };
    let color = |s: &Grainy| [0, 1, 2].map(|k| f32::from(s.color[k]) / 255.0);
    for (name, all) in [
        ("ball", grainy.iter().map(|s| s.light).collect::<Vec<_>>()),
        ("color", grainy.iter().map(color).collect()),
        ("facing", grainy.iter().map(way).collect()),
    ] {
        let mut file = head.clone().into_bytes();
        file.extend(bytemuck::cast_slice::<_, u8>(&rows(all)));
        fs::write(folder.join(format!("{name}.pfm")), file).unwrap();
    }
}
