// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures as files. What is put in place is whole: it is written beside its place, and moved there only once the disk has all of it.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use exr::prelude::{
    AnyChannel, AnyChannels, AttributeValue, Encoding, FlatSamples, Image, Layer, LayerAttributes, Text, WritableImage,
};
use exr::{compression::Compression, meta::attribute::Chromaticities};
use image::ImageEncoder;
use orrastra_color::{Check, Colors, Output};
use orrastra_core::{Format, unfinished};
use orrastra_denoise::Grainy;
use orrastra_render::{Given, Part};
use orrastra_scene::Scene;

use crate::words::{About, BURNED, Burn, Level};

/// Keeps the error of a write as it was: not every format hands it on, and a full drive is waited for.
struct Watched<W> {
    to: W,
    broke: Option<io::Error>,
}

impl<W: Write> Write for Watched<W> {
    fn write(&mut self, what: &[u8]) -> io::Result<usize> {
        self.to.write(what).map_err(|e| {
            let same = io::Error::new(e.kind(), e.to_string());
            self.broke = Some(e);
            same
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

impl<W: Seek> Seek for Watched<W> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.to.seek(to)
    }
}

/// A finished picture. Rows from the top.
pub struct Picture {
    pub size: [u32; 2],
    /// Which part of the camera's picture it is.
    pub part: Part,
    /// The file has all of the camera's picture: around this part what it had there before, or nothing.
    pub fill: bool,
    /// Of a pixel, its width over its height.
    pub pixel: f64,
    /// As it is, linear, with the red, green and blue of sRGB.
    pub light: Vec<[f32; 3]>,
    /// The same with its grain, when that was taken out and is to be kept. Else empty.
    pub noisy: Vec<[f32; 3]>,
    /// What was known of its pixels when that was done. As many as `noisy` has.
    pub seen: Vec<Grainy>,
    /// The depth and what goes with it is wanted beside the light.
    pub layers: bool,
    /// For those.
    pub given: Vec<Given>,
    /// What the file says about it, by name.
    pub about: About,
    /// Burned into it, but for an EXR.
    pub words: Vec<String>,
}

/// How the scene wants its files.
#[derive(Clone)]
pub struct How {
    codec: Compression,
    half: bool,
    sixteen: bool,
    quality: u8,
    pub preview: bool,
    /// For pictures that are looked at. An EXR has the light as it is.
    pub colors: Arc<Colors>,
    pub burn: Option<Burn>,
}

impl How {
    pub fn of(scene: &Scene) -> How {
        let get = |id| scene.render_setting(id);
        let is = |id| *get(id) == true.into();
        How {
            codec: match get("exr_codec").text().unwrap_or_default() {
                "zips" => Compression::ZIP1,
                "piz" => Compression::PIZ,
                "rle" => Compression::RLE,
                "none" => Compression::Uncompressed,
                "pxr24" => Compression::PXR24,
                "b44" => Compression::B44,
                "b44a" => Compression::B44A,
                _ => Compression::ZIP16,
            },
            half: is("exr_half"),
            sixteen: get("bits").text() == Some("16"),
            quality: get("quality").number().unwrap_or(90.0) as u8,
            preview: is("preview"),
            colors: Arc::new(Colors::new(&scene.grade(), Output::Srgb, Check::None, None)),
            burn: Burn::of(scene),
        }
    }
}

impl Picture {
    /// Its pixels with the place each has.
    fn pixels(&self) -> impl Iterator<Item = ([f32; 3], [u32; 2])> {
        let wide = self.size[0];
        // the fine grain against bands goes by the place in the whole picture
        let place = move |i: u32| [0, 1].map(|k| [i % wide, i / wide][k].wrapping_add_signed(self.part.begin[k]));
        self.light.iter().zip(0u32..).map(move |(light, i)| (*light, place(i)))
    }

    /// As the scene's view shows it.
    fn bytes(&self, how: &How) -> Vec<u8> {
        self.pixels()
            .flat_map(|(light, at)| how.colors.bytes(light, at))
            .collect()
    }

    fn sixteens(&self, how: &How) -> Vec<u16> {
        let all = self.pixels().flat_map(|(light, at)| how.colors.of(light, at));
        all.map(|c| (c * 65535.0).round().clamp(0.0, 65535.0) as u16).collect()
    }

    /// The size of what is in the file.
    fn wide_and_high(&self) -> [u32; 2] {
        if self.fill { self.part.whole } else { self.size }
    }

    /// Puts the part to where it belongs, `each` values for a pixel, in a picture that was there or in one full of `none`.
    fn filled<T: Copy>(&self, part: Vec<T>, each: usize, none: T, before: impl FnOnce() -> Option<Vec<T>>) -> Vec<T> {
        if !self.fill {
            return part;
        }
        let [width, height] = self.part.whole.map(|s| s as usize);
        let many = width * height * each;
        let mut all = before().filter(|b| b.len() == many).unwrap_or_else(|| vec![none; many]);
        let [x, y] = self.part.begin.map(|b| b as usize); // a part that is filled around lies inside
        let long = self.size[0] as usize * each;
        for (i, row) in part.chunks_exact(long).enumerate() {
            let at = ((y + i) * width + x) * each;
            all[at..at + long].copy_from_slice(row);
        }
        all
    }

    /// The picture that was there, when it is as large as this one gets.
    fn before(&self, place: &Path) -> Option<image::DynamicImage> {
        let [width, height] = self.part.whole;
        let reader = image::ImageReader::open(place).ok()?;
        let there = reader.decode().ok()?;
        ((there.width(), there.height()) == (width, height)).then_some(there)
    }

    fn all_bytes(&self, place: &Path, how: &How) -> Vec<u8> {
        let all = self.filled(self.bytes(how), 3, 0, || {
            Some(self.before(place)?.into_rgb8().into_raw())
        });
        self.burned(all, how)
    }

    /// With its words, where the camera's picture ends at the bottom. What is around a region has its own already.
    fn burned<T: Level>(&self, mut all: Vec<T>, how: &How) -> Vec<T> {
        if let (Some(burn), false) = (&how.burn, self.fill) {
            let ends = [0, 1].map(|k| {
                let from = -i64::from(self.part.begin[k]);
                [from, from + i64::from(self.part.whole[k])].map(|e| e.clamp(0, i64::from(self.size[k])) as usize)
            });
            let within = [0, 1].map(|end| ends.map(|e| e[end]));
            burn.into(&mut all, self.size[0] as usize, 3, within, &self.words);
        }
        all
    }

    /// What its file says, and whether there are words in it.
    fn said(&self, place: &Path, how: &How) -> About {
        let mut all = self.about.clone();
        let words = match (self.fill, &how.burn) {
            // those of the picture that stays around it
            (true, _) => {
                let before = Format::of(place)
                    .and_then(|format| says(place, format))
                    .unwrap_or_default();
                before
                    .into_iter()
                    .find(|(name, _)| name == BURNED)
                    .map(|(_, text)| text)
            }
            (false, Some(_)) => Some(self.words.join(", ")),
            (false, None) => None,
        };
        all.extend(words.filter(|w| !w.is_empty()).map(|words| (BURNED, words)));
        all
    }

    fn all_sixteens(&self, place: &Path, how: &How) -> Vec<u16> {
        let all = self.filled(self.sixteens(how), 3, 0, || {
            Some(self.before(place)?.into_rgb16().into_raw())
        });
        self.burned(all, how)
    }

    /// Writes it to its place, and the one for the screen beside an EXR when that is wanted.
    pub fn write(&self, place: &Path, by: &str, how: &How) -> Result<()> {
        let format = Format::of(place)?;
        whole(place, by, |file| self.encode(file, place, format, how))?;
        if format == Format::Exr && how.preview {
            let beside = place.with_extension("png");
            whole(&beside, by, |file| self.encode(file, &beside, Format::Png, how))?;
        }
        Ok(())
    }

    fn encode(&self, file: impl Write + Seek, place: &Path, format: Format, how: &How) -> Result<()> {
        let mut to = BufWriter::with_capacity(1 << 20, Watched { to: file, broke: None });
        let did = self.encode_to(&mut to, place, format, how);
        let did = did.and_then(|()| Ok(to.flush()?));
        match to.get_mut().broke.take() {
            Some(e) if did.is_err() => Err(e.into()),
            _ => did,
        }
    }

    fn encode_to(&self, to: &mut (impl Write + Seek), place: &Path, format: Format, how: &How) -> Result<()> {
        match format {
            Format::Exr => self.exr(to, place, how)?,
            Format::Png => self.png(to, place, how)?,
            Format::Tiff => self.tiff(to, place, how)?,
            Format::Jpeg => {
                let mut all = vec![];
                let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut all, how.quality);
                let [width, height] = self.wide_and_high();
                encoder.write_image(
                    &self.all_bytes(place, how),
                    width,
                    height,
                    image::ExtendedColorType::Rgb8,
                )?;
                // the format has a place for a remark, right behind its beginning
                let about = lines_of(&self.said(place, how));
                let (begin, rest) = all.split_at(2);
                to.write_all(begin)?;
                if let (Ok(long @ 3..), false) = (u16::try_from(about.len() + 2), about.is_empty()) {
                    to.write_all(&[0xff, REMARK])?;
                    to.write_all(&long.to_be_bytes())?;
                    to.write_all(about.as_bytes())?;
                }
                to.write_all(rest)?;
            }
        }
        Ok(())
    }

    fn png(&self, to: &mut impl Write, place: &Path, how: &How) -> Result<()> {
        let [width, height] = self.wide_and_high();
        let mut info = png::Info::with_size(width, height);
        info.color_type = png::ColorType::Rgb;
        info.bit_depth = if how.sixteen {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        };
        info.srgb = Some(png::SrgbRenderingIntent::RelativeColorimetric);
        let mut encoder = png::Encoder::with_info(to, info)?;
        for (name, text) in self.said(place, how) {
            encoder.add_itxt_chunk(name.into(), text)?;
        }
        let mut writer = encoder.write_header()?;
        if how.sixteen {
            let all: Vec<u8> = self
                .all_sixteens(place, how)
                .into_iter()
                .flat_map(u16::to_be_bytes)
                .collect();
            writer.write_image_data(&all)?;
        } else {
            writer.write_image_data(&self.all_bytes(place, how))?;
        }
        Ok(writer.finish()?)
    }

    fn tiff(&self, to: &mut (impl Write + Seek), place: &Path, how: &How) -> Result<()> {
        use tiff::encoder::{TiffEncoder, colortype::RGB8, colortype::RGB16};
        let mut encoder = TiffEncoder::new(to)?.with_compression(tiff::encoder::Compression::Lzw);
        let about = lines_of(&self.said(place, how));
        // the format says that a text there has only plain letters
        let about: String = about.chars().map(|c| if c.is_ascii() { c } else { '?' }).collect();
        let [width, height] = self.wide_and_high();
        let say =
            |to: &mut tiff::encoder::DirectoryEncoder<_, _>| to.write_tag(tiff::tags::Tag::ImageDescription, &*about);
        if how.sixteen {
            let mut image = encoder.new_image::<RGB16>(width, height)?;
            say(image.encoder())?;
            image.write_data(&self.all_sixteens(place, how))?;
        } else {
            let mut image = encoder.new_image::<RGB8>(width, height)?;
            say(image.encoder())?;
            image.write_data(&self.all_bytes(place, how))?;
        }
        Ok(())
    }

    fn exr(&self, to: &mut (impl Write + Seek), place: &Path, how: &How) -> Result<()> {
        use exr::prelude::f16;
        let before = self
            .fill
            .then(|| exr::prelude::read_all_flat_layers_from_file(place).ok());
        let before = before.flatten().and_then(|image| {
            let [width, height] = self.part.whole.map(|s| s as usize);
            let layer = image.layer_data.into_iter().next()?;
            (layer.size == (width, height).into()).then_some(layer.channel_data.list)
        });
        let was = |name: &str| -> Option<Vec<f32>> {
            let of = before.as_ref()?.iter().find(|c| c.name == *name)?;
            Some(of.sample_data.values_as_f32().collect())
        };
        // half: 16 bits for each number
        let channel = |name: &str, all: Vec<f32>, none: f32, half: bool| {
            let all = self.filled(all, 1, none, || was(name));
            let samples = match half {
                true => FlatSamples::F16(all.into_iter().map(|x| f16::from_f32(x.min(65504.0))).collect()),
                false => FlatSamples::F32(all),
            };
            AnyChannel::new(name, samples)
        };
        let layers = self.layers;
        let name = |of: &str| {
            if layers {
                format!("ViewLayer.Combined.{of}")
            } else {
                of.to_owned()
            }
        };
        let mut channels = exr::prelude::SmallVec::new();
        for (k, of) in ["R", "G", "B"].into_iter().enumerate() {
            let light = self.light.iter().map(|l| l[k]).collect();
            channels.push(channel(&name(of), light, 0.0, how.half));
        }
        if layers {
            // Blender's names, so that its compositor finds them. What lies behind everything is as far as it says there.
            const FAR: f32 = 1e10;
            let depth = |g: &Given| if g.depth > 0.0 { g.depth } else { FAR };
            let depth = self.given.iter().map(depth).collect();
            channels.push(channel("ViewLayer.Depth.Z", depth, FAR, false));
            for (k, of) in ["X", "Y", "Z"].into_iter().enumerate() {
                let all = self.given.iter().map(|g| g.normal()[k]).collect();
                channels.push(channel(&format!("ViewLayer.Normal.{of}"), all, 0.0, true));
            }
            // 0 is nothing there, as in Blender
            let index = self.given.iter().map(|g| g.thing.wrapping_add(1) as f32).collect();
            channels.push(channel("ViewLayer.IndexOB.X", index, 0.0, false));
        }
        if !self.noisy.is_empty() {
            // Blender's names too: its Denoise node takes these three
            for (k, of) in ["R", "G", "B"].into_iter().enumerate() {
                let all = self.noisy.iter().map(|l| l[k]).collect();
                channels.push(channel(&format!("ViewLayer.Noisy Image.{of}"), all, 0.0, how.half));
                let all = self.seen.iter().map(|s| s.color[k].to_f32()).collect();
                channels.push(channel(&format!("ViewLayer.Denoising Albedo.{of}"), all, 0.0, true));
            }
            for (k, of) in ["X", "Y", "Z"].into_iter().enumerate() {
                let all = self.seen.iter().map(|s| s.facing[k].to_f32()).collect();
                channels.push(channel(&format!("ViewLayer.Denoising Normal.{of}"), all, 0.0, true));
            }
        }
        let encoding = Encoding {
            compression: how.codec,
            blocks: exr::prelude::Blocks::ScanLines, // every program reads those
            line_order: exr::prelude::LineOrder::Increasing,
        };
        let [width, height] = self.wide_and_high().map(|s| s as usize);
        let begin = if self.fill { [0; 2] } else { self.part.begin };
        let layer = Layer::new(
            (width, height),
            LayerAttributes {
                layer_position: (begin[0], begin[1]).into(),
                ..LayerAttributes::default()
            },
            encoding,
            AnyChannels::sort(channels),
        );
        let mut image = Image::from_layer(layer);
        // where in the camera's picture the pixels lie, and beyond it with overscan
        image.attributes.display_window = exr::prelude::IntegerBounds {
            position: (0, 0).into(),
            size: (self.part.whole[0] as usize, self.part.whole[1] as usize).into(),
        };
        image.attributes.pixel_aspect = self.pixel as f32;
        image.attributes.chromaticities = Some(Chromaticities {
            red: (0.64, 0.33).into(),
            green: (0.3, 0.6).into(),
            blue: (0.15, 0.06).into(),
            white: (0.3127, 0.329).into(),
        });
        let about = self
            .about
            .iter()
            .map(|(name, text)| (Text::from(*name), AttributeValue::Text(text.as_str().into())));
        image.attributes.other.extend(about);
        Ok(image.write().non_parallel().to_buffered(to)?)
    }
}

/// In a JPEG, what comes before a remark.
const REMARK: u8 = 0xfe;

fn lines_of(about: &[(&str, String)]) -> String {
    let all: Vec<String> = about.iter().map(|(name, text)| format!("{name}: {text}")).collect();
    all.join("\n")
}

/// What a picture file of ours says about itself, by name. An EXR says it where its light is read.
pub fn says(place: &Path, format: Format) -> Result<Vec<(String, String)>> {
    let mut file = io::BufReader::new(File::open(place)?);
    let lines = match format {
        Format::Exr => return Ok(vec![]),
        Format::Png => {
            let reader = png::Decoder::new(file).read_info()?;
            let all = &reader.info().utf8_text;
            let all = all.iter().map(|t| Ok((t.keyword.clone(), t.get_text()?)));
            return all.collect();
        }
        Format::Tiff => {
            let mut reader = tiff::decoder::Decoder::new(file)?;
            reader.get_tag_ascii_string(tiff::tags::Tag::ImageDescription)?
        }
        Format::Jpeg => {
            let mut first = [0; 6];
            file.read_exact(&mut first)?;
            ensure!(first[2..4] == [0xff, REMARK], "it has no remark");
            let mut all = vec![0; usize::from(u16::from_be_bytes([first[4], first[5]])).saturating_sub(2)];
            file.read_exact(&mut all)?;
            String::from_utf8(all)?
        }
    };
    let lines = lines.lines().filter_map(|l| l.split_once(": "));
    Ok(lines.map(|(name, text)| (name.into(), text.into())).collect())
}

/// Moves a finished file to its place. What was there is gone then.
pub fn put_there(fresh: &Path, place: &Path) -> Result<()> {
    let mut did = fs::rename(fresh, place);
    for _ in 0..50 {
        if did.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20)); // a program that shows the old one, or looks for viruses
        did = fs::rename(fresh, place);
    }
    did.with_context(|| format!("{} can't be written", place.display()))
}

/// Has `write` fill a file beside the place, and moves it there. What a process of the same final left there when it was ended is written over.
fn whole(place: &Path, by: &str, write: impl FnOnce(&File) -> Result<()>) -> Result<()> {
    let fresh = unfinished(place, by);
    let did = File::create(&fresh).map_err(anyhow::Error::from).and_then(|file| {
        write(&file)?;
        file.sync_all()?;
        drop(file);
        Ok(())
    });
    let did = did.with_context(|| format!("{} can't be written", place.display()));
    let did = did.and_then(|()| put_there(&fresh, place));
    if did.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    did
}

/// Whether something else than a picture of the kind its name says is there, however broken that may be.
pub fn is_other(place: &Path) -> bool {
    let begin: &[&[u8]] = match Format::of(place) {
        Ok(Format::Png) => &[b"\x89PNG"],
        Ok(Format::Jpeg) => &[b"\xff\xd8"],
        Ok(Format::Tiff) => &[b"II*\0", b"MM\0*"],
        Ok(Format::Exr) => &[b"\x76\x2f\x31\x01"],
        Err(_) => return false,
    };
    let mut first = vec![];
    let read = File::open(place).and_then(|f| f.take(4).read_to_end(&mut first));
    read.is_ok() && !first.is_empty() && !begin.iter().any(|b| first.starts_with(b) || b.starts_with(&first))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Picture {
        let light = (0..40 * 30).map(|i| [i as f32 / 100.0, 0.5, 0.1]).collect();
        let given = Given {
            depth: 2.5,
            facing: 0,
            color: 0,
            shine: 0,
            rough_shift: 0,
            moved: 0,
            thing: 3,
            material: 0,
        };
        Picture {
            size: [40, 30],
            part: Part {
                whole: [40, 30],
                begin: [0; 2],
            },
            fill: false,
            pixel: 1.0,
            noisy: vec![],
            seen: vec![],
            light,
            layers: true,
            given: vec![given; 1200],
            about: vec![("Scene", "Häll".into())],
            words: vec![],
        }
    }

    #[test]
    fn around_a_region_stays_what_was_there() {
        let folder = tempfile::tempdir().unwrap();
        let mut how = How::of(&Scene::new());
        (how.preview, how.half) = (false, true);
        let read = |place: &Path, name: &str| -> Vec<f32> {
            let read = exr::prelude::read_all_flat_layers_from_file(place).unwrap();
            assert_eq!(read.attributes.display_window.size, (40, 30).into());
            let all = &read.layer_data[0].channel_data.list;
            let found = all.iter().find(|c| c.name == *name).unwrap();
            found.sample_data.values_as_f32().collect()
        };
        let mut part = picture();
        part.part.begin = [10, 5];
        (part.size, part.fill) = ([20, 8], true);
        part.light = vec![[9.0; 3]; 160];
        part.given.truncate(160);
        part.given.iter_mut().for_each(|g| g.depth = 1.0);
        for there in [true, false] {
            let place = folder.path().join(format!("{there}.exr"));
            if there {
                picture().write(&place, "test", &how).unwrap();
            }
            part.write(&place, "test", &how).unwrap();
            let (red, depth) = (read(&place, "ViewLayer.Combined.R"), read(&place, "ViewLayer.Depth.Z"));
            assert_eq!([red.len(), depth.len()], [1200; 2]);
            for (i, (red, depth)) in red.into_iter().zip(depth).enumerate() {
                let inside = (10..30).contains(&(i % 40)) && (5..13).contains(&(i / 40));
                let before = if there { [i as f32 / 100.0, 2.5] } else { [0.0, 1e10] };
                let wants = if inside { [9.0, 1.0] } else { before };
                assert!((red - wants[0]).abs() < 0.01 && depth == wants[1], "{i} {red} {depth}");
            }
        }
        // alone, it says where it lies
        part.fill = false;
        let place = folder.path().join("alone.exr");
        // what a process left there that was ended in the middle of it goes with the next try
        fs::write(unfinished(&place, "test"), "half").unwrap();
        part.write(&place, "test", &how).unwrap();
        assert_eq!(read(&place, "ViewLayer.Depth.Z").len(), 160);
        let read = exr::prelude::read_all_flat_layers_from_file(&place).unwrap();
        assert_eq!(read.layer_data[0].attributes.layer_position, (10, 5).into());
        assert_eq!(
            fs::read_dir(folder.path()).unwrap().count(),
            3,
            "something is left beside the pictures"
        );
    }

    /// A full drive is waited for, and that has to be heard whatever the format makes of it.
    #[test]
    fn every_format_says_that_the_drive_is_full() {
        struct Full(io::Cursor<Vec<u8>>);
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl Seek for Full {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                self.0.seek(to)
            }
        }
        let size = [1600, 900];
        let mut x = 1_u32;
        // noise, so that the file is larger than what is gathered before a write
        let light = (0..size[0] * size[1]).map(|_| {
            [(); 3].map(|()| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as f32 / 255.0
            })
        });
        let picture = Picture {
            size,
            part: Part {
                whole: size,
                begin: [0; 2],
            },
            light: light.collect(),
            layers: false,
            ..picture()
        };
        let how = How::of(&Scene::new());
        for name in ["a.exr", "a.png", "a.tif", "a.jpg"] {
            let place = Path::new(name);
            let to = Full(io::Cursor::default());
            let e = picture.encode(to, place, Format::of(place).unwrap(), &how).unwrap_err();
            let of = e.downcast_ref::<io::Error>().map(io::Error::kind);
            assert_eq!(of, Some(io::ErrorKind::StorageFull), "{name}: {e:#}");
        }
    }

    /// Words go into the pictures people look at, once, and never into the light of an EXR. A video gets them from there.
    #[test]
    fn words_are_burned_in_once() {
        let folder = tempfile::tempdir().unwrap();
        let mut scene = Scene::new();
        let plain = How::of(&scene);
        scene.set_render("burn_in", true.into());
        scene.set_render("burn_size", 12.into());
        scene.set_render("burn_what", "scene, frame".into());
        let how = How::of(&scene);
        let about = vec![("Scene", "Häll".to_owned()), ("Frame", "7".to_owned())];
        let picture = Picture {
            size: [400, 100],
            part: Part {
                whole: [400, 100],
                begin: [0; 2],
            },
            light: vec![[0.5; 3]; 40_000],
            layers: false,
            words: how.burn.as_ref().unwrap().words(&about),
            about,
            ..picture()
        };
        assert_eq!(picture.words, ["Häll", "Frame    7"]);
        let burn = how.burn.as_ref();
        let numbers = |frame: &crate::frames::Frame| frame.bytes([400, 100], false, false);
        for name in ["a.exr", "a.png", "a.tif", "a.jpg"] {
            let place = folder.path().join(name);
            picture.write(&place, "test", &how).unwrap();
            let read = |burn| crate::frames::Frame::read(&place, &how.colors, burn, &vec![]).unwrap();
            let [with, as_it_is] = [read(burn), read(None)].map(|frame| numbers(&frame));
            let row = |all: &[u8], y: usize| all[y * 1200..][..1200].to_vec();
            let differ = |all: &[u8], y| row(all, y).iter().any(|c| c.abs_diff(all[0]) > 20);
            assert!(
                differ(&with, 88) && !differ(&with, 40),
                "{name}: at the bottom, and only there"
            );
            match name {
                "a.exr" => assert!(!differ(&as_it_is, 88), "its light stays clean"),
                _ => assert!(with == as_it_is, "{name}: not a second time"),
            }
        }
        // a region that goes into it leaves its words and the mark that they are there
        let place = folder.path().join("a.png");
        let part = Picture {
            size: [10, 10],
            part: Part {
                whole: [400, 100],
                begin: [5, 5],
            },
            fill: true,
            light: vec![[0.0; 3]; 100],
            ..picture
        };
        let before = read_rows(&place);
        part.write(&place, "test", &how).unwrap();
        assert!(read_rows(&place)[70 * 1200..] == before[70 * 1200..]);
        assert!(
            says(&place, Format::Png)
                .unwrap()
                .iter()
                .any(|(name, _)| name == BURNED)
        );
        assert!(plain.burn.is_none());
    }

    fn read_rows(place: &Path) -> Vec<u8> {
        image::open(place).unwrap().into_rgb8().into_raw()
    }

    /// Read back by other code than ours.
    #[test]
    fn every_format_holds_the_picture_and_half_of_it_is_seen() {
        let folder = tempfile::tempdir().unwrap();
        let (picture, mut how) = (picture(), How::of(&Scene::new()));
        how.preview = false;
        let expect = picture.bytes(&how);
        for name in ["a.png", "a.tif", "a.jpg", "a.exr"] {
            let place = folder.path().join(name);
            picture.write(&place, "test", &how).unwrap();
            assert!(is_whole(&place), "{name}");
            let bytes = fs::read(&place).unwrap();
            match &name[2..] {
                "png" => {
                    let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes)).read_info().unwrap();
                    let mut read = vec![0; reader.output_buffer_size().unwrap()];
                    reader.next_frame(&mut read).unwrap();
                    assert!(read == expect);
                }
                "tif" => {
                    let mut reader = tiff::decoder::Decoder::new(std::io::Cursor::new(&bytes)).unwrap();
                    let tiff::decoder::DecodingResult::U8(read) = reader.read_image().unwrap() else {
                        panic!()
                    };
                    assert!(read == expect);
                }
                "exr" => {
                    let read = exr::prelude::read_all_flat_layers_from_file(&place).unwrap();
                    let about = [&read.attributes.other, &read.layer_data[0].attributes.other];
                    assert!(about.iter().any(|a| a.contains_key(&Text::from("Scene"))));
                    let all = &read.layer_data[0].channel_data.list;
                    let channel = |name: &str| -> Vec<f32> {
                        let found = all.iter().find(|c| c.name == *name);
                        found.unwrap().sample_data.values_as_f32().collect()
                    };
                    assert_eq!(channel("ViewLayer.Combined.R")[777], 7.77);
                    assert_eq!(
                        [channel("ViewLayer.Depth.Z")[5], channel("ViewLayer.IndexOB.X")[5]],
                        [2.5, 4.0]
                    );
                    assert_eq!(channel("ViewLayer.Normal.Z")[5], 1.0);
                }
                _ => {}
            }
            fs::write(&place, &bytes[..bytes.len() * 2 / 3]).unwrap();
            assert!(!is_whole(&place), "{name} is cut");
            assert!(!is_other(&place), "{name} may be replaced");
            fs::write(&place, "notes").unwrap();
            assert!(is_other(&place), "{name} is somebody's");
            fs::write(&place, "").unwrap();
            assert!(!is_whole(&place) && !is_other(&place));
        }
        assert_eq!(
            fs::read_dir(folder.path()).unwrap().count(),
            4,
            "nothing else is left there"
        );
    }
}
