// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures as the judge reads and writes them.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

/// Light, row by row from the top: red, green and blue in proportion to the light itself. A PNG holds what a screen shows,
/// so its light ends at 1; an EXR holds what the renderer added up.
#[derive(Clone, Debug)]
pub struct Picture {
    size: [usize; 2],
    pixels: Vec<[f32; 3]>,
}

impl Picture {
    /// Refuses pixels that are no number: any measure would hide them or be hidden by them.
    pub fn new(size: [usize; 2], pixels: Vec<[f32; 3]>) -> Result<Picture> {
        ensure!(size[0] > 0 && size[1] > 0, "the picture is empty");
        ensure!(
            pixels.len() == size[0] * size[1],
            "{} pixels don't fill {} x {}",
            pixels.len(),
            size[0],
            size[1]
        );
        let is_bad = |p: &[f32; 3]| p.iter().any(|v| !v.is_finite());
        if let Some(first) = pixels.iter().position(is_bad) {
            let count = pixels.iter().filter(|p| is_bad(p)).count();
            bail!(
                "{count} pixels are no number or endless, the first at {}, {}",
                first % size[0],
                first / size[0]
            );
        }
        Ok(Picture { size, pixels })
    }

    pub fn read(path: &Path) -> Result<Picture> {
        let ending = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_lowercase();
        match ending.as_str() {
            "png" => read_png(path),
            "exr" => read_exr(path),
            _ => Err(anyhow::anyhow!("it is neither a .png nor an .exr")),
        }
        .with_context(|| format!("can't judge {}", path.display()))
    }

    /// Its light as it is, into an .exr. The file is whole or not there: a long render writes over it again and again.
    pub fn write(&self, path: &Path) -> Result<()> {
        use exr::prelude::{Image, SpecificChannels, Vec2, WritableImage};
        let [w, h] = self.size;
        let near = path.with_extension("exr.part");
        let write = || -> Result<()> {
            let light = SpecificChannels::rgb(|at: Vec2<usize>| {
                let [r, g, b] = self.pixels[at.y() * w + at.x()];
                (r, g, b)
            });
            Image::from_channels((w, h), light).write().to_file(&near)?;
            Ok(std::fs::rename(&near, path)?)
        };
        write().with_context(|| format!("can't write {}", path.display()))
    }

    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    pub fn pixels(&self) -> &[[f32; 3]] {
        &self.pixels
    }

    /// As a screen shows it: Blender's Standard, which cuts off at 1.
    pub fn shown(&self) -> Vec<[u8; 3]> {
        self.pixels
            .iter()
            .map(|p| p.map(|v| (encode(v) * 255.0).round() as u8))
            .collect()
    }

    pub(super) fn ensure_same_size(&self, other: &Picture) -> Result<()> {
        let ([w, h], [ow, oh]) = (self.size, other.size);
        ensure!(
            self.size == other.size,
            "the pictures have different sizes: {w} x {h} and {ow} x {oh}"
        );
        Ok(())
    }
}

/// Whether it is a file we read.
pub(super) fn is_picture(file: &Path) -> bool {
    file.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("exr"))
}

/// Which frames of two clips belong together: those with the same number. A clip is a folder of pictures, or one picture. One
/// picture is the reference of every frame.
pub fn frame_pairs(reference: &Path, test: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let (references, tests) = (frames(reference)?, frames(test)?);
    if !reference.is_dir() {
        return Ok(tests
            .into_iter()
            .map(|(_, test)| (reference.to_owned(), test))
            .collect());
    }
    let (have, need) = (references.len(), tests.len());
    ensure!(
        have == need,
        "the clips {} and {} have {have} and {need} frames",
        reference.display(),
        test.display()
    );
    let pair = |((r_number, r), (t_number, t)): ((u64, PathBuf), (u64, PathBuf))| {
        ensure!(
            r_number == t_number,
            "the clips have different frames: {} and {}",
            r.display(),
            t.display()
        );
        Ok((r, t))
    };
    references.into_iter().zip(tests).map(pair).collect()
}

/// The frames of a clip in order, by the number at the end of their names.
fn frames(path: &Path) -> Result<Vec<(u64, PathBuf)>> {
    if !path.is_dir() {
        ensure!(path.exists(), "there is no {}", path.display());
        return Ok(vec![(0, path.to_owned())]);
    }
    let mut found = Vec::new();
    let mut kinds = BTreeSet::new();
    for entry in path.read_dir()? {
        let file = entry?.path();
        if is_picture(&file) {
            let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let name = stem.trim_end_matches(|c: char| c.is_ascii_digit());
            found.push((stem[name.len()..].parse().unwrap_or(0), file.clone()));
            kinds.insert(format!(
                "{name}#.{}",
                file.extension().unwrap_or_default().to_string_lossy()
            ));
        }
    }
    ensure!(!found.is_empty(), "{} holds no .png or .exr", path.display());
    let kinds: Vec<String> = kinds.into_iter().collect();
    ensure!(
        kinds.len() == 1,
        "{} is to be one clip, but holds more: {}",
        path.display(),
        kinds.join(", ")
    );
    found.sort();
    Ok(found)
}

/// The sRGB curve of a screen, from light to the number in a file.
fn encode(light: f32) -> f32 {
    let v = light.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn decode(number: f32) -> f32 {
    if number <= 0.04045 {
        number / 12.92
    } else {
        ((number + 0.055) / 1.055).powf(2.4)
    }
}

fn read_png(path: &Path) -> Result<Picture> {
    let mut from = png::Decoder::new(BufReader::new(File::open(path)?));
    from.set_transformations(png::Transformations::EXPAND);
    let mut from = from.read_info()?;
    let mut bytes = vec![0; from.output_buffer_size().context("it is too large")?];
    let info = from.next_frame(&mut bytes)?;
    let wide = info.bit_depth == png::BitDepth::Sixteen;
    let row = |i: usize| {
        if wide {
            f32::from(u16::from_be_bytes([bytes[i * 2], bytes[i * 2 + 1]])) / 65535.0
        } else {
            f32::from(bytes[i]) / 255.0
        }
    };
    let (colors, sees_through) = match info.color_type {
        png::ColorType::Grayscale => (1, false),
        png::ColorType::GrayscaleAlpha => (1, true),
        png::ColorType::Rgb => (3, false),
        png::ColorType::Rgba => (3, true),
        png::ColorType::Indexed => bail!("its colors are in a table"),
    };
    let step = colors + usize::from(sees_through);
    let size = [info.width as usize, info.height as usize];
    let count = size[0] * size[1];
    ensure!(
        !sees_through || (0..count).all(|p| row(p * step + colors) == 1.0),
        "parts of it are see-through"
    );
    let color = |p: usize, c: usize| decode(row(p * step + if colors == 3 { c } else { 0 }));
    Picture::new(
        size,
        (0..count).map(|p| [color(p, 0), color(p, 1), color(p, 2)]).collect(),
    )
}

fn read_exr(path: &Path) -> Result<Picture> {
    use exr::prelude::{ReadChannels, ReadLayers, read};
    let image = read()
        .no_deep_data()
        .largest_resolution_level()
        .rgb_channels(
            |size, _| (size.width(), vec![[0.0f32; 3]; size.area()]),
            |(width, pixels), at, (r, g, b): (f32, f32, f32)| pixels[at.y() * *width + at.x()] = [r, g, b],
        )
        .first_valid_layer()
        .all_attributes()
        .from_file(path)?;
    let layer = image.layer_data;
    Picture::new([layer.size.width(), layer.size.height()], layer.channel_data.pixels.1)
}

fn encoder(path: &Path, size: [usize; 2]) -> Result<png::Encoder<'static, BufWriter<File>>> {
    let file = File::create(path).with_context(|| format!("can't write {}", path.display()))?;
    let mut to = png::Encoder::new(BufWriter::new(file), u32::try_from(size[0])?, u32::try_from(size[1])?);
    to.set_color(png::ColorType::Rgb);
    to.set_depth(png::BitDepth::Eight);
    Ok(to)
}

pub fn write_png(path: &Path, size: [usize; 2], shown: &[[u8; 3]]) -> Result<()> {
    write_moving(path, size, std::slice::from_ref(&shown.to_vec()), 1)
}

/// A PNG that moves, over and over, when there is more than one frame. It loses nothing, as a video would.
pub fn write_moving(path: &Path, size: [usize; 2], frames: &[Vec<[u8; 3]>], per_second: u16) -> Result<()> {
    let mut to = encoder(path, size)?;
    if frames.len() > 1 {
        to.set_animated(u32::try_from(frames.len())?, 0)?;
        to.set_frame_delay(1, per_second)?;
    }
    let mut to = to.write_header()?;
    for frame in frames {
        to.write_image_data(frame.as_flattened())?;
    }
    Ok(to.finish()?)
}
