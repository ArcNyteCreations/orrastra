// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures and light profiles from files.

use std::f64::consts::{PI, TAU};
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use image::{ColorType, ImageReader};
use orrastra_geometry::{
    Bench, Compare, Dots, Formula, Math, MathTwo, Picture, RowMath, Tiles, ValueKind, Wrap, light,
};
use orrastra_scene::outside;

use super::values;
use crate::{Call, Data, NodeCode, Reads, Sort};

pub(super) const CODES: &[NodeCode] = &[
    file("value_ies", &[Reads::File("file")], lamp),
    file("value_image", &[Reads::Picture("image")], picture),
    file("value_image_info", &[Reads::File("image")], info),
];

/// A type that reads a file.
pub(crate) const fn file(of: &'static str, reads: &'static [Reads], work: super::Work) -> NodeCode {
    NodeCode {
        sort: Sort::Rows,
        ..super::quick_reads(of, reads, work)
    }
}

/// Where the file is that is wired in or typed. None while no name is given.
pub(super) fn chosen(call: &Call, id: &str) -> Result<Option<PathBuf>> {
    match call.texts(id).next() {
        Some(name) if name.trim().is_empty() => Ok(None),
        Some(name) => call.file_named(name).map(Some),
        None => typed(call, id),
    }
}

/// Where the typed file is. None while no name is given.
pub(crate) fn typed(call: &Call, id: &str) -> Result<Option<PathBuf>> {
    match call.word(id).trim() {
        "" => Ok(None),
        _ => call.file(id).map(Some),
    }
}

trait Bytes: BufRead + Seek {}
impl<T: BufRead + Seek> Bytes for T {}

const MOST_DOTS: u64 = 8192 * 8192;
/// Bytes of a light profile. Real ones have some thousand.
const MOST_PROFILE: u64 = 16 << 20;

/// What the numbers of a file mean.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Space {
    Data,
    /// As a screen gets colors.
    Screen,
    Light,
    /// Light by other red, green and blue: the rows give ours.
    Wide([[f32; 3]; 3]),
    /// The same, as a screen gets them.
    WideScreen([[f32; 3]; 3]),
}

/// A color as light in our red, green and blue, from a color space by its name on Image Texture.
pub fn in_light(space: &str, [r, g, b]: [f32; 3]) -> [f32; 3] {
    let [r, g, b, _] = Space::of(space).light([r, g, b, 1.0], false);
    [r, g, b]
}

impl Space {
    fn of(name: &str) -> Space {
        match name {
            "data" => Space::Data,
            "linear" => Space::Light,
            "ACEScg" => Space::Wide([
                [1.705_05, -0.621_79, -0.083_26],
                [-0.130_26, 1.140_80, -0.010_55],
                [-0.024_00, -0.128_97, 1.152_97],
            ]),
            "ACES2065-1" => Space::Wide([
                [2.521_69, -1.134_13, -0.387_56],
                [-0.276_48, 1.372_72, -0.096_24],
                [-0.015_38, -0.152_98, 1.168_35],
            ]),
            "Rec.2020" => Space::Wide([
                [1.660_491, -0.587_641, -0.072_85],
                [-0.124_55, 1.132_9, -0.008_349],
                [-0.018_151, -0.100_579, 1.118_73],
            ]),
            "Display P3" => Space::WideScreen([
                [1.224_94, -0.224_94, 0.0],
                [-0.042_057, 1.042_057, 0.0],
                [-0.019_638, -0.078_636, 1.098_274],
            ]),
            _ => Space::Screen,
        }
    }

    /// Ours, from what a file has. `lit`: it holds light, whatever a screen would do.
    fn light(self, [r, g, b, a]: [f32; 4], lit: bool) -> [f32; 4] {
        let decoded = || [r, g, b].map(|x| if lit { x } else { light(x) });
        let by = |rows: [[f32; 3]; 3], c: [f32; 3]| rows.map(|row| row[0] * c[0] + row[1] * c[1] + row[2] * c[2]);
        let [r, g, b] = match self {
            Space::Data | Space::Light => [r, g, b],
            Space::Screen => decoded(),
            Space::Wide(rows) => by(rows, [r, g, b]),
            Space::WideScreen(rows) => by(rows, decoded()),
        };
        [r, g, b, a]
    }
}

/// How a file keeps what can be seen through.
#[derive(Clone, Copy, PartialEq)]
enum Alpha {
    Straight,
    Premultiplied,
    Packed,
    Without,
}

impl Alpha {
    fn of(name: &str) -> Alpha {
        match name {
            "premultiplied" => Alpha::Premultiplied,
            "channel packed" => Alpha::Packed,
            "none" => Alpha::Without,
            _ => Alpha::Straight,
        }
    }

    /// Whether color and alpha belong together, so that dots are mixed as light and divided after.
    fn is_color(self) -> bool {
        matches!(self, Alpha::Straight | Alpha::Premultiplied)
    }

    /// The picture with its color times how solid it is, where the two belong together.
    fn given(self, picture: Picture, path: &Path) -> Picture {
        let done = self == Alpha::Premultiplied || ending(path) == "exr";
        let change = match self {
            Alpha::Without => |[r, g, b, _]: [f32; 4]| [r, g, b, 1.0],
            Alpha::Straight if !done => |[r, g, b, a]: [f32; 4]| [r * a, g * a, b * a, a],
            _ => return picture,
        };
        if !picture.see_through() {
            return picture;
        }
        let ([wide, _], dots) = (picture.size(), picture.light());
        Picture::new(wide, Dots::Reals(dots.map(change).collect()))
    }
}

/// Lowercase, without its point.
fn ending(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Whether a picture that says nothing of itself is one for the eye, as USD has it: three channels of eight bits. None when it can't be
/// read.
pub fn is_for_the_eye(path: &Path, inside: &str) -> Option<bool> {
    use image::ImageDecoder;
    let bytes: Box<dyn Bytes> = match orrastra_exchange::has_pictures(path) {
        true => Box::new(Cursor::new(orrastra_exchange::picture(path, inside).ok()?)),
        false => Box::new(BufReader::new(File::open(path).ok()?)),
    };
    let reader = ImageReader::new(bytes).with_guessed_format().ok()?;
    let color = reader.into_decoder().ok()?.color_type();
    Some(matches!(color, ColorType::Rgb8 | ColorType::Rgba8))
}

pub(crate) fn read(bench: &Bench, path: &Path, space: Space) -> Result<Picture> {
    read_inside(bench, path, "", space)
}

/// The same. `inside`: which one it is when the file is a model.
fn read_inside(bench: &Bench, path: &Path, inside: &str, space: Space) -> Result<Picture> {
    let said = path.display();
    let ending = ending(path);
    if ending == "hdr" {
        let long = std::fs::metadata(path)?.len();
        ensure!(long <= 5 * MOST_DOTS, "{said} is too big for a picture");
        bench.needs(long)?;
        let picture = radiance(bench, &std::fs::read(path)?).with_context(|| format!("Can't read {said}"))?;
        return Ok(match space {
            Space::Wide(_) | Space::WideScreen(_) => {
                let dots = picture.light().map(|dot| space.light(dot, true)).collect();
                Picture::new(picture.size()[0], Dots::Reals(dots))
            }
            _ => picture,
        });
    }
    let packed = match orrastra_exchange::has_pictures(path) {
        true => Some(orrastra_exchange::picture(path, inside)?),
        false => None,
    };
    let open = || -> Result<ImageReader<Box<dyn Bytes>>> {
        let bytes: Box<dyn Bytes> = match &packed {
            Some(packed) => Box::new(Cursor::new(packed.clone())),
            None => Box::new(BufReader::new(File::open(path)?)),
        };
        Ok(ImageReader::new(bytes).with_guessed_format()?)
    };
    let [wide, high] = match open()?.into_dimensions() {
        Ok((wide, high)) => [wide, high].map(u64::from),
        Err(why) => bail!(
            "{said} is no picture that can be read here (PNG, JPEG, EXR, TIFF, TGA, BMP, WebP or Radiance HDR): {why}"
        ),
    };
    ensure!(wide * high > 0, "{said} is an empty picture");
    let of_million = MOST_DOTS / 1_000_000;
    ensure!(
        wide * high <= MOST_DOTS,
        "{said} has more than {of_million} million dots"
    );
    bench.needs(24 * wide * high)?;
    let mut open = open()?;
    open.no_limits(); // the size was looked at above
    let mut made = open.decode().with_context(|| format!("Can't read {said}"))?;
    made.apply_orientation(image::metadata::Orientation::FlipVertical); // the first row of a file is the top one
    let deep = !matches!(
        made.color(),
        ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8
    );
    let wide_space = matches!(space, Space::Wide(_) | Space::WideScreen(_));
    let dots = if deep || wide_space {
        let lit = ending == "exr"; // these hold light always
        Dots::Reals(made.to_rgba32f().pixels().map(|dot| space.light(dot.0, lit)).collect())
    } else {
        Dots::Bytes {
            all: made.into_rgba8().pixels().map(|dot| dot.0).collect::<Vec<_>>().into(),
            screen: space == Space::Screen,
        }
    };
    Ok(Picture::new(wide as usize, dots))
}

/// A picture of Radiance: light itself, each dot three bytes and one that says how big they are.
fn radiance(bench: &Bench, all: &[u8]) -> Result<Picture> {
    let broken = "it is no Radiance picture, or it is broken";
    ensure!(all.starts_with(b"#?RADIANCE") || all.starts_with(b"#?RGBE"), broken);
    let end = all.windows(2).position(|two| two == b"\n\n").context(broken)? + 2;
    let line = all[end..].iter().position(|b| *b == b'\n').context(broken)?;
    let size = std::str::from_utf8(&all[end..end + line])?;
    let words: Vec<&str> = size.split_whitespace().collect();
    let ["-Y", high, "+X", wide] = words[..] else {
        bail!("its rows are in an order that can't be read here ({size})");
    };
    let (wide, high) = (wide.parse::<u32>()? as usize, high.parse::<u32>()? as usize);
    ensure!(
        wide > 0 && high > 0 && wide as u64 * high as u64 <= MOST_DOTS,
        "it is empty or too big"
    );
    bench.needs(16 * wide as u64 * high as u64)?;
    let mut rest = &all[end + line + 1..];
    let mut dots = vec![[0.0; 4]; wide * high];
    let mut row = vec![[0u8; 4]; wide];
    for line in dots.chunks_mut(wide).rev() {
        let packed = [2, 2, (wide >> 8) as u8, wide as u8];
        if (8..32768).contains(&wide) && rest.starts_with(&packed) {
            rest = &rest[4..];
            for k in 0..4 {
                let mut x = 0;
                while x < wide {
                    // more than 128: one byte so many times; else so many bytes
                    let many = usize::from(*rest.first().context(broken)?);
                    let (many, again) = if many > 128 { (many - 128, true) } else { (many, false) };
                    let takes = if again { 1 } else { many };
                    ensure!(many > 0 && x + many <= wide && rest.len() > takes, broken);
                    for (i, dot) in row[x..x + many].iter_mut().enumerate() {
                        dot[k] = rest[1 + if again { 0 } else { i }];
                    }
                    rest = &rest[1 + takes..];
                    x += many;
                }
            }
        } else {
            ensure!(rest.len() >= 4 * wide, broken);
            row.copy_from_slice(rest[..4 * wide].as_chunks::<4>().0);
            rest = &rest[4 * wide..];
        }
        for (dot, [r, g, b, e]) in line.iter_mut().zip(&row) {
            let much = if *e > 0 {
                libm::scalbn(1.0, i32::from(*e) - 136) as f32
            } else {
                0.0
            };
            *dot = [f32::from(*r), f32::from(*g), f32::from(*b), 0.0].map(|x| (x + 0.5) * much);
            dot[3] = 1.0;
        }
    }
    Ok(Picture::new(wide, Dots::Reals(dots)))
}

fn picture(call: &Call) -> Result<Vec<Data>> {
    let typed = call.word("image").to_owned();
    let name = call.texts("image").next().map_or(typed, |name| name.to_string());
    let projection = call.word("projection");
    let (space, alpha) = (Space::of(call.word("holds")), Alpha::of(call.word("alpha")));
    let mut faint = false;
    let mut dots = |path: &Path| {
        let picture = alpha.given(read_inside(call.bench, path, call.word("inside"), space)?, path);
        faint |= alpha.is_color() && picture.see_through();
        Ok::<_, anyhow::Error>(Arc::new(picture))
    };
    let wrap = match call.word("outside") {
        "hold the edge" => Wrap::Extend,
        "nothing outside" => Wrap::Clip,
        "mirror" => Wrap::Mirror,
        _ => Wrap::Repeat,
    };
    let smooth = call.on("smooth");
    let (how, size) = if outside::has_tiles(&name) {
        let tiles = call.tiles(&name)?.into_iter();
        let tiles: Vec<_> = tiles.map(|(n, path)| Ok((n, dots(&path)?))).collect::<Result<_>>()?;
        // a softer curve needs one size for all: that of the first
        let size = tiles[0].1.size();
        (RowMath::tiles(Arc::new(Tiles::new(tiles)), wrap, smooth), size)
    } else {
        let Some(path) = chosen(call, "image")? else {
            return values([Formula::fixed(&[1.0; 3], ValueKind::Color), 1.0.into()]);
        };
        let picture = dots(&path)?;
        let size = picture.size();
        (RowMath::picture(picture, wrap, smooth), size)
    };
    let look = |at: &Formula| {
        let plain = |at: Formula| Formula::rows(how.clone(), &[&at.sized(3)], ValueKind::Several(4));
        match call.on("cubic") && smooth {
            true => curved(&plain, at, size),
            false => plain(at.clone()),
        }
    };
    let at = call.wired("at", ValueKind::Vector);
    let own = || Formula::attribute_or("obj_own", &Formula::place());
    let dot = match projection {
        "box" => boxed(&look, &at.unwrap_or_else(own), &call.number("blend").into()),
        "sphere" => look(&on_sphere(&at.map_or_else(own, around))),
        "tube" => look(&on_tube(&at.map_or_else(own, around))),
        _ => look(&at.unwrap_or_else(|| Formula::attribute_or("uv", &own()))),
    };
    let [r, g, b, a] = dot.picks();
    let mut color = Formula::join([r, g, b]);
    if faint {
        // mixed as light, so what can't be seen gives no rim; dividing by nothing gives nothing
        color = color / &a;
    }
    values([color.named(ValueKind::Color), a])
}

/// From 0 to 1, as generated coordinates are, to from -1 to 1.
fn around(at: Formula) -> Formula {
    (at - 0.5) * 2.0
}

/// The four dots around it four times, so that together they are the 16 of a cubic B-spline.
fn curved(look: &impl Fn(Formula) -> Formula, at: &Formula, size: [usize; 2]) -> Formula {
    let [x, y, _] = at.sized(3).picks();
    let one = |at: Formula, size: usize| {
        let at = at * size as f64 - 0.5;
        let low = at.floor();
        let t = at - &low;
        let (t2, u) = (&t * &t, 1.0 - &t);
        let t3 = &t2 * &t;
        let w = [
            &u * &u * &u / 6.0,
            (&t3 * 3.0 - &t2 * 6.0 + 4.0) / 6.0,
            (&t3 * -3.0 + &t2 * 3.0 + &t * 3.0 + 1.0) / 6.0,
            t3 / 6.0,
        ];
        let (near, far) = (&w[0] + &w[1], &w[2] + &w[3]);
        let place = |by: Formula| (&low + by + 0.5) / size as f64;
        let places = [place(&w[1] / &near - 1.0), place(&w[3] / &far + 1.0)];
        (places, [near, far])
    };
    let ((x, a), (y, b)) = (one(x, size[0]), one(y, size[1]));
    let row = |j: usize| {
        let dot = |i: usize| look(Formula::join([x[i].clone(), y[j].clone(), 0.0.into()])) * &a[i];
        (dot(0) + dot(1)) * &b[j]
    };
    (row(0) + row(1)).named(ValueKind::Several(4))
}

/// On a ball around the middle, once round and once from down to up.
fn on_sphere(at: &Formula) -> Formula {
    let [x, y, z] = at.picks();
    let round = 0.5 - x.with(MathTwo::Arctangent, y) / TAU;
    let up = 1.0 - (z / at.length()).math(Math::Arccosine) / PI;
    Formula::join([round, up, 0.0.into()])
}

/// On a tube around z that is 2 high.
fn on_tube(at: &Formula) -> Formula {
    let [x, y, z] = at.picks();
    let round = 0.5 - x.with(MathTwo::Arctangent, y) / TAU;
    Formula::join([round, (z + 1.0) * 0.5, 0.0.into()])
}

/// From three sides, by where the surface faces in the object's own space (kernel/svm/image.h of Cycles).
fn boxed(look: &impl Fn(&Formula) -> Formula, at: &Formula, blend: &Formula) -> Formula {
    let faces = crate::materials::own_normal();
    let [x, y, z] = faces.abs().picks();
    let all = &x + &y + &z;
    let [x, y, z] = [x / &all, y / &all, z / &all];
    let blend = blend.max(0.0).min(1.0);
    let limit = (&blend + 1.0) * 0.5;
    let over = |a: &Formula, b: &Formula, c: &Formula| {
        let more = |other: &Formula| a.is(Compare::Greater, &limit * (a + other));
        more(b).is(Compare::And, more(c))
    };
    let two = |a: &Formula, b: &Formula| ((a / (a + b) - (1.0 - &blend) * 0.5) / &blend).max(0.0).min(1.0);
    let small = |c: &Formula, a: &Formula, b: &Formula| c.is(Compare::Less, (1.0 - &limit) * (a + b));
    let of_three = |a: &Formula| ((2.0 - &limit) * a + &limit - 1.0) / (&limit * 2.0 - 1.0);
    let v = |x: Formula, y: Formula, z: Formula| Formula::join([x, y, z]);
    let zero = || Formula::from(0.0);
    let (xy, yz, xz) = (two(&x, &y), two(&y, &z), two(&x, &z));
    let mixed = small(&z, &x, &y).choose(
        &v(xy.clone(), 1.0 - xy, zero()),
        &small(&x, &y, &z).choose(
            &v(zero(), yz.clone(), 1.0 - yz),
            &small(&y, &x, &z).choose(
                &v(xz.clone(), zero(), 1.0 - xz),
                &v(of_three(&x), of_three(&y), of_three(&z)),
            ),
        ),
    );
    let mixed = blend
        .is(Compare::Greater, 0.0)
        .choose(&mixed, &Formula::vector([1.0, 0.0, 0.0]));
    let share = over(&x, &y, &z).choose(
        &Formula::vector([1.0, 0.0, 0.0]),
        &over(&y, &x, &z).choose(
            &Formula::vector([0.0, 1.0, 0.0]),
            &over(&z, &x, &y).choose(&Formula::vector([0.0, 0.0, 1.0]), &mixed),
        ),
    );
    let [fx, fy, fz] = faces.picks();
    let [px, py, pz] = at.picks();
    let turned = |turns: Formula, p: &Formula| turns.choose(&(1.0 - p), p);
    let sides = [
        (turned(fx.is(Compare::Less, 0.0), &py), pz.clone()),
        (turned(fy.is(Compare::Greater, 0.0), &px), pz),
        (turned(fz.is(Compare::Greater, 0.0), &py), px),
    ];
    let dots = sides.into_iter().zip(share.picks::<3>());
    let dots = dots.map(|((u, v), share)| look(&Formula::join([u, v, 0.0.into()])) * share);
    let all = dots.reduce(|a, b| a + b).expect("three");
    all.named(ValueKind::Several(4))
}

fn info(call: &Call) -> Result<Vec<Data>> {
    let (mut wide, mut high, mut see_through) = (0.0, 0.0, false);
    if let Some(path) = chosen(call, "image")? {
        let picture = read(call.bench, &path, Space::Data)?;
        [wide, high] = picture.size().map(|x| x as f64);
        see_through = picture.see_through();
    }
    values([
        Formula::fixed(&[wide], ValueKind::Whole),
        Formula::fixed(&[high], ValueKind::Whole),
        (if high > 0.0 { wide / high } else { 1.0 }).into(),
        Formula::yes(see_through),
    ])
}

/// From candela to the watts of white light that lamps are given in, as Cycles counts them.
const WATTS: f64 = 4.0 * std::f64::consts::PI / 177.83;
/// A profile as a picture: every 5 degrees round, every degree from down to up.
pub(crate) const PROFILE: [usize; 2] = [73, 181];

/// How much light a real lamp sends each way, as its maker measured it.
fn lamp(call: &Call) -> Result<Vec<Data>> {
    let strength = call.value("strength");
    let Some(path) = typed(call, "file")? else {
        return values([strength]);
    };
    let dots = read_profile(call, &path)?.into_iter().map(|x| [x as f32; 4]).collect();
    let picture = Picture::new(PROFILE[0], Dots::Reals(dots));
    let [x, y, z] = call.place("direction").unit().picks();
    let turn = x.with(MathTwo::Arctangent, y) / std::f64::consts::TAU;
    let round = [
        turn.math(Math::Fraction),
        (-z).math(Math::Arccosine) / std::f64::consts::PI,
    ];
    // from the middle of the first dot to the middle of the last
    let [u, v] = std::array::from_fn(|k| (&round[k] * (PROFILE[k] - 1) as f64 + 0.5) / PROFILE[k] as f64);
    let how = RowMath::picture(Arc::new(picture), Wrap::Extend, true);
    let much = Formula::rows(how, &[&Formula::join([u, v, 0.0.into()])], ValueKind::Several(4));
    values([much.pick(0) * strength])
}

fn read_profile(call: &Call, path: &Path) -> Result<Vec<f64>> {
    let said = path.display();
    let long = std::fs::metadata(path)
        .with_context(|| format!("{said} can't be read"))?
        .len();
    ensure!(long <= MOST_PROFILE, "{said} is too big for a light profile");
    call.bench.needs(6 * long)?;
    let text: String = std::fs::read(path)?.into_iter().map(char::from).collect(); // each byte a letter, as such old files have it
    profile(&text)
}

/// The candela of a real lamp to each way, see [`PROFILE`] and [`profile`].
pub(crate) fn candela(call: &Call, path: &Path) -> Result<Vec<f64>> {
    let all = read_profile(call, path).with_context(|| format!("Can't read {}", path.display()))?;
    Ok(all.into_iter().map(|x| x / WATTS).collect())
}

/// A light profile of the IESNA (LM-63, type C): the first row straight down, the first in each row towards y and then round by x.
fn profile(text: &str) -> Result<Vec<f64>> {
    let broken = "This light profile is broken";
    let mut lines = text.lines().map(str::trim);
    let tilt = lines.find_map(|line| Some(line.to_uppercase().strip_prefix("TILT=")?.trim().to_string()));
    let tilt = tilt.context("This is no IES light profile: it has no TILT line")?;
    let rest = lines.collect::<Vec<_>>().join(" ").replace(',', " ");
    let all: Result<Vec<f64>, _> = rest.split_whitespace().map(str::parse).collect();
    let all = all.context(broken)?;
    let mut all = &all[..];
    if tilt == "INCLUDE" {
        let many = *all.get(1).context(broken)?;
        ensure!((0.0..1e6).contains(&many), broken);
        all = all.get(2 + 2 * many as usize..).context(broken)?;
    }
    ensure!(all.len() > 13, broken);
    ensure!(all[5] == 1.0, "Only light profiles of type C can be read");
    let (much, [many, turns]) = (all[2] * all[10] * all[11] * WATTS, [all[3], all[4]]);
    ensure!((1.0..4e6).contains(&many) && (1.0..4e6).contains(&turns), broken);
    let (many, turns) = (many as usize, turns as usize);
    let rest = &all[13..];
    ensure!(rest.len() >= many + turns + many * turns, broken);
    let (down, rest) = rest.split_at(many);
    let (round, rest) = rest.split_at(turns);
    let rows = rest.chunks(many).take(turns);
    let mut rows: Vec<Vec<f64>> = rows.map(|row| row.iter().map(|x| x * much).collect()).collect();
    let grows = |all: &[f64]| all.is_sorted_by(|a, b| a < b);
    ensure!(
        rows.iter().flatten().all(|x| x.is_finite()) && grows(down) && grows(round),
        broken
    );

    // a part of the way round, mirrored to all of it
    let (mut round, mut shift) = (round.to_vec(), 0.0);
    if turns > 1 {
        if round[0] >= 89.9 && round[turns - 1] <= 270.1 {
            round.iter_mut().for_each(|x| *x -= 90.0);
            shift = 90.0;
        }
        for whole in [180.0, 360.0] {
            if round[round.len() - 1] <= whole / 2.0 + 0.1 {
                let more: Vec<f64> = round.iter().rev().skip(1).map(|x| whole - x).collect();
                let back: Vec<Vec<f64>> = rows.iter().rev().skip(1).cloned().collect();
                round.extend(more);
                rows.extend(back);
            }
        }
    }
    let last = round.len() - 1;
    let full = round.len() > 2 && round[last] - round[0] >= 359.9;
    let [wide, high] = PROFILE;
    let mut made = Vec::with_capacity(wide * high);
    for v in 0..high {
        let row: Vec<f64> = rows.iter().map(|row| between(v as f64, down, row, [0.0; 2])).collect();
        let ends = if full { [row[last - 1], row[1]] } else { [0.0; 2] };
        made.extend((0..wide).map(|u| between((u as f64 * 5.0 - shift).rem_euclid(360.0), &round, &row, ends)));
    }
    Ok(made)
}

/// What is at `x` between the numbers `of` that are at these places: a curve through the four around it, as Cycles reads a
/// profile. 0 outside. `ends`: what comes before the first and after the last.
fn between(x: f64, places: &[f64], of: &[f64], ends: [f64; 2]) -> f64 {
    let many = places.len();
    if many == 1 {
        return of[0];
    }
    if x < places[0] - 1e-9 || x > places[many - 1] + 1e-9 {
        return 0.0;
    }
    let k = places.partition_point(|p| *p <= x).clamp(1, many - 1) - 1;
    let t = ((x - places[k]) / (places[k + 1] - places[k])).clamp(0.0, 1.0);
    let (a, b, c) = (if k > 0 { of[k - 1] } else { ends[0] }, of[k], of[k + 1]);
    let d = of.get(k + 2).copied().unwrap_or(ends[1]);
    let curve = ((d + 3.0 * (b - c) - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d)) * t + (c - a);
    (0.5 * curve * t + b).max(0.0)
}
