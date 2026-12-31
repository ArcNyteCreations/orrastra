// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures that are in their files, read again for a video: as they are, or an EXR's light as the scene's view shows it.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use exr::prelude::{AttributeValue, FlatSamples, Text};
use orrastra_color::Colors;
use orrastra_core::Format;

use crate::words::{About, Burn, Level};

/// The numbers of a picture: red, green, blue and how solid, row by row from the top.
pub enum Pixels {
    Eight(Vec<u8>),
    Sixteen(Vec<u16>),
}

/// One picture of a video.
pub struct Frame {
    pub size: [usize; 2],
    pub pixels: Pixels,
    /// Something in it may be see-through.
    pub alpha: bool,
}

impl Frame {
    /// Reads one. `burn` writes words into it, unless its file says that they are in there. What the file doesn't say comes from `known`.
    pub fn read(place: &Path, colors: &Colors, burn: Option<&Burn>, known: &About) -> Result<Frame> {
        let read = match Format::of(place)? {
            Format::Exr => exr(place, colors),
            format => plain(place, format),
        };
        let (mut frame, about) = read.with_context(|| format!("{} can't be read", place.display()))?;
        if let (Some(burn), Some(about)) = (burn, about) {
            let about = about.iter().map(|(name, text)| (&**name, text.clone()));
            let about: Vec<(&str, String)> = about.chain(known.iter().cloned()).collect();
            let (words, [wide, high]) = (burn.words(&about), frame.size);
            let whole = [[0; 2], [wide, high]];
            match &mut frame.pixels {
                Pixels::Eight(all) => burn.into(all, wide, 4, whole, &words),
                Pixels::Sixteen(all) => burn.into(all, wide, 4, whole, &words),
            }
        }
        Ok(frame)
    }

    /// As the encoder takes it: of this size, with so many numbers a pixel, and with 8 or 16 bits. What was see-through and can't stay so
    /// lies on black.
    pub fn bytes(&self, size: [usize; 2], alpha: bool, sixteen: bool) -> Vec<u8> {
        let mut to = Vec::with_capacity(size[0] * size[1] * 4 * (1 + usize::from(sixteen)));
        match &self.pixels {
            Pixels::Eight(all) => each(all, self.size, size, |p| {
                let p = if alpha { p } else { on_black(p, 255.0) };
                let long = if alpha { 4 } else { 3 };
                match sixteen {
                    true => to.extend(p[..long].iter().flat_map(|c| (u16::from(*c) * 257).to_le_bytes())),
                    false => to.extend_from_slice(&p[..long]),
                }
            }),
            Pixels::Sixteen(all) => each(all, self.size, size, |p| {
                let p = if alpha { p } else { on_black(p, 65535.0) };
                let long = if alpha { 4 } else { 3 };
                match sixteen {
                    true => to.extend(p[..long].iter().flat_map(|c| c.to_le_bytes())),
                    false => to.extend(p[..long].iter().map(|c| ((u32::from(*c) + 128) / 257) as u8)),
                }
            }),
        }
        to
    }

    pub fn sixteen(&self) -> bool {
        matches!(self.pixels, Pixels::Sixteen(_))
    }
}

fn on_black<T: Level + Copy + Into<f32>>([r, g, b, a]: [T; 4], most: f32) -> [T; 4] {
    let gone = 1.0 - a.into() / most;
    [r.mixed(0.0, gone), g.mixed(0.0, gone), b.mixed(0.0, gone), a]
}

/// Every pixel of a picture that is as large or a pixel larger: its last row and column go on there.
fn each<T: Copy>(all: &[T], [wide, high]: [usize; 2], to: [usize; 2], mut give: impl FnMut([T; 4])) {
    for y in 0..to[1] {
        let row = &all[y.min(high - 1) * wide * 4..][..wide * 4];
        for x in 0..to[0] {
            let at = x.min(wide - 1) * 4;
            give([row[at], row[at + 1], row[at + 2], row[at + 3]]);
        }
    }
}

/// What a file says about itself. None when words are burned into it already.
type Says = Option<Vec<(String, String)>>;

fn plain(place: &Path, format: Format) -> Result<(Frame, Says)> {
    let mut reader = image::ImageReader::open(place)?;
    reader.no_limits(); // a large picture is no attack here
    let picture = reader.decode()?;
    let size = [picture.width() as usize, picture.height() as usize];
    let alpha = picture.color().has_alpha();
    let deep = picture.color().bytes_per_pixel() / picture.color().channel_count() > 1;
    let pixels = match deep {
        true => Pixels::Sixteen(picture.into_rgba16().into_raw()),
        false => Pixels::Eight(picture.into_rgba8().into_raw()),
    };
    let about = crate::pictures::says(place, format).unwrap_or_default(); // it is only for words
    let burned = about.iter().any(|(name, _)| name == crate::words::BURNED);
    let frame = Frame { size, pixels, alpha };
    Ok((frame, (!burned).then_some(about)))
}

/// The light of an EXR, ours or Blender's, as far as the camera's picture goes.
fn exr(place: &Path, colors: &Colors) -> Result<(Frame, Says)> {
    let image = exr::prelude::read_all_flat_layers_from_file(place)?;
    if let Some(of) = &image.attributes.chromaticities {
        let ours = [(of.red, (0.64, 0.33)), (of.green, (0.3, 0.6)), (of.blue, (0.15, 0.06))];
        let same = ours
            .iter()
            .all(|(is, (x, y))| (is.x() - x).abs() < 0.01 && (is.y() - y).abs() < 0.01);
        ensure!(
            same,
            "its colors are not those of sRGB, and only such light can go through the view yet"
        );
    }
    let window = image.attributes.display_window;
    let [wide, high] = [window.size.x(), window.size.y()];
    let find = |of: &str| {
        image.layer_data.iter().find_map(|layer| {
            let is = |name: &Text| {
                let name = name.to_string();
                name == of || name.ends_with(&format!(".Combined.{of}"))
            };
            let channel = layer.channel_data.list.iter().find(|c| is(&c.name))?;
            Some((layer, &channel.sample_data))
        })
    };
    let (Some((layer, red)), Some((_, green)), Some((_, blue))) = (find("R"), find("G"), find("B")) else {
        bail!("it has no red, green and blue");
    };
    let solid = find("A").map(|(_, all)| all);
    let [across, down] = [layer.size.x(), layer.size.y()];
    ensure!(
        [red, green, blue].iter().all(|all| long(all) == across * down),
        "its colors are not all of one size"
    );
    let from = layer.attributes.layer_position - window.position;
    let mut pixels = vec![0u16; wide * high * 4];
    for y in 0..high {
        for x in 0..wide {
            let [u, v] = [x as i64 - i64::from(from.x()), y as i64 - i64::from(from.y())];
            let to = &mut pixels[(y * wide + x) * 4..][..4];
            to[3] = u16::MAX;
            if u < 0 || v < 0 || u >= across as i64 || v >= down as i64 {
                continue; // it was cropped to a region, and around that is nothing
            }
            let i = v as usize * across + u as usize;
            let a = solid.map_or(1.0, |all| at(all, i).clamp(0.0, 1.0));
            // the light in the file is what is left of it, so it is made whole before the view
            let light = [red, green, blue].map(|all| at(all, i) / if a > 0.0 { a } else { 1.0 });
            let seen = colors.of(light, [x as u32, y as u32]);
            for (to, c) in to.iter_mut().zip(seen.into_iter().chain([a])) {
                *to = (c * 65535.0).round().clamp(0.0, 65535.0) as u16;
            }
        }
    }
    let all = image.attributes.other.iter().chain(&layer.attributes.other);
    let about = all.filter_map(|(name, value)| match value {
        AttributeValue::Text(text) => Some((name.to_string(), text.to_string())),
        _ => None,
    });
    let frame = Frame {
        size: [wide, high],
        pixels: Pixels::Sixteen(pixels),
        alpha: solid.is_some(),
    };
    Ok((frame, Some(about.collect())))
}

fn long(all: &FlatSamples) -> usize {
    match all {
        FlatSamples::F16(all) => all.len(),
        FlatSamples::F32(all) => all.len(),
        FlatSamples::U32(all) => all.len(),
    }
}

fn at(all: &FlatSamples, i: usize) -> f32 {
    match all {
        FlatSamples::F16(all) => all[i].to_f32(),
        FlatSamples::F32(all) => all[i],
        FlatSamples::U32(all) => all[i] as f32,
    }
}
