// SPDX-License-Identifier: GPL-3.0-or-later
//! `orrastra-judge`: compares pictures, and makes blind pairs for a person.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail, ensure};
use orrastra_render::judge::{
    Limits, Picture, blind, flicker, flip, frame_pairs, light_error, old_pictures, write_png,
};

const HELP: &str = "\
orrastra-judge compare REFERENCE TEST [--limits MEAN,P99,TILE] [--map FILE.png]
    Two pictures (.png or .exr), or two folders with the numbered frames of a clip. A clip whose camera and scene stand still can have
    one picture as its reference. Ends with 1 when a limit is broken. --map draws where two pictures differ: brighter is more.

orrastra-judge old FOLDER [--answers tests/old-app]
    Holds FOLDER/NAME.png to the old app's finals: 320 x 180, at frame 0, through AgX.

orrastra-judge pairs NEW-FOLDER ONE OTHER [--at X,Y]... [--crops 2] [--pairs 20] [--fps 24]
    Numbered pairs of crops, enlarged 3 times, for a person to judge blind. ONE and OTHER are two pictures, or two folders
    that hold pictures or clips by the same names; a clip is a folder of frames in there. The key lies beside the new
    folder: don't read it before all have answered.

orrastra-judge open KEY \"1 left, 2 right, 3 same, ...\"
    Takes the answers, then says what they mean.";

fn main() -> ExitCode {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    match run(&mut words) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::from(2)
        }
    }
}

/// Whether everything was within its limits.
fn run(words: &mut Vec<String>) -> Result<bool> {
    let limits = option(words, "--limits")?.map(|l| numbers::<f32>(&l)).transpose()?;
    let map = option(words, "--map")?;
    let answers = option(words, "--answers")?.unwrap_or_else(|| "tests/old-app".into());
    let mut at = Vec::new();
    while let Some(place) = option(words, "--at")? {
        at.push(
            <[usize; 2]>::try_from(numbers(&place)?)
                .ok()
                .context("--at takes X,Y")?,
        );
    }
    let crops = option(words, "--crops")?
        .map_or(Ok(2), |n| n.parse())
        .context("--crops takes a number")?;
    let pairs = option(words, "--pairs")?
        .map_or(Ok(20), |n| n.parse())
        .context("--pairs takes a number")?;
    let per_second = option(words, "--fps")?
        .map_or(Ok(24), |n| n.parse())
        .context("--fps takes a number")?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["compare", reference, test] => {
            let limits = match limits.as_deref() {
                None => None,
                Some(&[mean, p99, worst_tile]) => Some(Limits { mean, p99, worst_tile }),
                Some(_) => bail!("--limits takes three numbers: MEAN,P99,TILE"),
            };
            compare(
                Path::new(reference),
                Path::new(test),
                limits,
                map.as_deref().map(Path::new),
            )
        }
        ["old", folder] => old(Path::new(folder), Path::new(&answers)),
        ["pairs", folder, one, other] => {
            let wanted = blind::Wanted {
                one: one.into(),
                other: other.into(),
                at,
                crops,
                pairs,
                per_second,
            };
            let (key, count) = blind::make(&wanted, Path::new(folder))?;
            println!(
                "{count} pairs in {folder}. The key is {}: don't read it before all have an answer.",
                key.display()
            );
            println!("Ask for each number: left, right or same?");
            Ok(true)
        }
        ["open", key, text] => {
            println!("{}", blind::open(Path::new(key), text)?);
            Ok(true)
        }
        _ => bail!("{HELP}"),
    }
}

/// Takes an option and its value out of the words.
fn option(words: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(at) = words.iter().position(|w| w == name) else {
        return Ok(None);
    };
    ensure!(at + 1 < words.len(), "{name} needs a value");
    words.remove(at);
    Ok(Some(words.remove(at)))
}

fn numbers<T: std::str::FromStr>(text: &str) -> Result<Vec<T>> {
    text.split(',')
        .map(|n| {
            n.trim()
                .parse()
                .ok()
                .with_context(|| format!("{n:?} is no number that fits here"))
        })
        .collect()
}

fn compare(reference: &Path, test: &Path, limits: Option<Limits>, map: Option<&Path>) -> Result<bool> {
    let pairs = frame_pairs(reference, test)?;
    let need = pairs.len();
    ensure!(map.is_none() || need == 1, "--map takes two pictures, not clips");
    let mut fits = true;
    for (frame, (r, t)) in pairs.iter().enumerate() {
        let (reference, test) = (Picture::read(r)?, Picture::read(t)?);
        let looks = flip(&reference, &test)?;
        let score = looks.score();
        let name = if need > 1 {
            format!("frame {frame}: ")
        } else {
            String::new()
        };
        let [x, y] = score.at;
        println!(
            "{name}looks (FLIP): mean {:.4}, 99th of 100 {:.4}, worst tile {:.4} at {x}, {y}",
            score.mean, score.p99, score.worst_tile
        );
        for broken in limits.iter().flat_map(|l| l.broken_by(&score)) {
            println!("  too different: {broken}");
            fits = false;
        }
        // a screen's light is cut off, so its error would say too little
        if [r, t]
            .iter()
            .all(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exr")))
        {
            let light = light_error(&reference, &test)?;
            println!(
                "{name}light: error {:.6}, brightness {:.4} of the reference",
                light.without_worst, light.brightness
            );
            println!(
                "  with the worst {} pixels, left out above: {:.6}. The first of them:",
                light.worst.len(),
                light.with_worst
            );
            for stray in light.worst.iter().take(5).filter(|s| s.error > 0.0) {
                println!(
                    "    {}, {}: {:?} where {:?} was right",
                    stray.at[0], stray.at[1], stray.test, stray.reference
                );
            }
        }
        if let Some(file) = map {
            let gray: Vec<[u8; 3]> = looks.values.iter().map(|v| [(v * 255.0).round() as u8; 3]).collect();
            write_png(file, looks.size, &gray)?;
        }
    }
    if need > 1 {
        let found = flicker(pairs.iter().map(|(r, t)| Ok((Picture::read(r)?, Picture::read(t)?))))?;
        let [x, y] = found.at;
        println!(
            "flicker: mean {:.4}, 99th of 100 {:.4}, worst tile {:.4} at {x}, {y} when frame {} came",
            found.mean, found.p99, found.worst_tile, found.frame
        );
    }
    Ok(fits)
}

fn old(folder: &Path, answers: &Path) -> Result<bool> {
    ensure!(folder.is_dir(), "there is no folder {}", folder.display());
    let (mut fits, mut judged) = (true, 0);
    for picture in old_pictures(answers)? {
        let name = &picture.name;
        let ours: PathBuf = folder.join(format!("{name}.png"));
        if !ours.exists() {
            println!("{name}: not there. {} (stage {})", picture.notes, picture.stage);
            continue;
        }
        let score = flip(
            &Picture::read(&answers.join(format!("answers/pictures/{name}.png")))?,
            &Picture::read(&ours)?,
        )?
        .score();
        let broken = picture.limits.broken_by(&score);
        fits &= broken.is_empty();
        judged += 1;
        println!(
            "{name}: {}",
            if broken.is_empty() {
                "the same".into()
            } else {
                format!("not the same: {}. {}", broken.join("; "), picture.notes)
            }
        );
    }
    ensure!(
        judged > 0,
        "{} has none of the old app's pictures, so nothing was judged",
        folder.display()
    );
    Ok(fits)
}
