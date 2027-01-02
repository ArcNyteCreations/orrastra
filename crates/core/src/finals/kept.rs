// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture of a final as it is kept for the render window: its light in 16 bits a number, with what there is to say about it. The
//! process that renders writes it again and again while somebody looks, and once more at the end.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use half::f16;
use orrastra_nodes::camera;
use orrastra_nodes::light::lights;
use orrastra_scene::{Map, Name, Scene, Setting, Value, color_settings, object_setting, render_settings};

use super::record::{short, text_of};

/// How a file of this kind begins. Another form of it gets another number, and an older Orrastra then shows none.
const BEGIN: &[u8; 8] = b"ORRPIC01";
/// The name of a new one ends so until it is whole.
pub(super) const FRESH: &str = "fresh";
/// So many rows are packed together: each part by a thread of its own.
const ROWS: usize = 256;
/// So many lights say how they are set. More are only counted.
const LIGHTS: usize = 200;
/// The longest side a picture can have here, as for renders with the widest overscan.
const LONGEST: u32 = 1 << 16;

/// Rows from the top.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptPicture {
    pub size: [u32; 2],
    /// The camera's whole picture, and where in it this one begins: a region is less, overscan is more.
    pub whole: [u32; 2],
    pub begin: [i32; 2],
    /// Of a pixel, its width over its height.
    pub pixel: f64,
    pub frame: i64,
    /// All its samples are in, and its grain is out if it was to be.
    pub finished: bool,
    /// What the file says about it, by name.
    pub about: Vec<(String, String)>,
    /// How it was made, from the scene: see [`how_made`].
    pub made: Arc<[(String, String)]>,
    /// Linear, with the red, green and blue of sRGB. The fourth is 1.
    pub light: Vec<[f16; 4]>,
    /// In meters, 0 where nothing is. Empty until it is finished.
    pub depth: Vec<f32>,
}

fn pairs(all: &[(String, String)]) -> Value {
    let one = |(a, b): &(String, String)| Value::List([a.as_str().into(), b.as_str().into()].into());
    Value::List(all.iter().map(one).collect())
}

fn read_pairs(from: Option<&Value>) -> Option<Vec<(String, String)>> {
    let all = from?.list()?.iter().map(|pair| {
        let [a, b] = pair.list()? else { return None };
        Some((a.text()?.to_owned(), b.text()?.to_owned()))
    });
    all.collect()
}

/// Bytes that mean the same lie beside each other: packed, the picture is a third smaller and done sooner.
fn apart<const N: usize>(all: &[[u8; N]]) -> Vec<u8> {
    (0..N).flat_map(|k| all.iter().map(move |one| one[k])).collect()
}

fn together<const N: usize>(all: &[u8]) -> Vec<[u8; N]> {
    let many = all.len() / N;
    (0..many).map(|i| std::array::from_fn(|k| all[k * many + i])).collect()
}

/// Does this to each on threads of their own, a few at a time, and gives what came of it in order.
fn beside<T: Sync, R: Send>(all: &[T], what: impl Fn(&T) -> Result<R> + Sync) -> Result<Vec<R>> {
    let threads = std::thread::available_parallelism().map_or(4, usize::from).clamp(1, 8);
    let each = all.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let what = &what;
        let parts: Vec<_> = all
            .chunks(each)
            .map(|part| scope.spawn(move || part.iter().map(what).collect::<Result<Vec<R>>>()))
            .collect();
        let mut done = vec![];
        for part in parts {
            done.extend(part.join().map_err(|_| anyhow::anyhow!("packing broke"))??);
        }
        Ok(done)
    })
}

impl KeptPicture {
    /// One process at a time writes to a place. Whoever reads it finds the old one or this one, whole. It is not forced to the disk: the picture's own file is what counts.
    pub fn write(&self, place: &Path) -> Result<()> {
        let pixels = self.size.iter().map(|s| *s as usize).product::<usize>();
        ensure!(
            self.light.len() == pixels && [0, pixels].contains(&self.depth.len()),
            "it has another size than it says"
        );
        let wide = (self.size[0] as usize * ROWS).max(1);
        let light: Vec<&[[f16; 4]]> = self.light.chunks(wide).collect();
        let depth: Vec<&[f32]> = self.depth.chunks(wide).collect();
        let light = beside(&light, |rows| {
            let bytes = |p: &[f16; 4]| {
                let [r, g, b, _] = p.map(f16::to_le_bytes);
                [r[0], g[0], b[0], r[1], g[1], b[1]]
            };
            let all: Vec<[u8; 6]> = rows.iter().map(bytes).collect();
            Ok(zstd::bulk::compress(&apart(&all), 1)?)
        })?;
        let depth = beside(&depth, |rows| {
            let all: Vec<[u8; 4]> = rows.iter().map(|d| d.to_le_bytes()).collect();
            Ok(zstd::bulk::compress(&apart(&all), 1)?)
        })?;
        let list = |all: &[f64]| Value::List(all.iter().map(|n| (*n).into()).collect());
        let long = |all: &[Vec<u8>]| list(&all.iter().map(|p| p.len() as f64).collect::<Vec<_>>());
        let head = short(vec![
            ("size", list(&self.size.map(f64::from))),
            ("whole", list(&self.whole.map(f64::from))),
            ("begin", list(&self.begin.map(f64::from))),
            ("pixel", self.pixel.into()),
            ("frame", self.frame.into()),
            ("finished", self.finished.into()),
            ("about", pairs(&self.about)),
            ("made", pairs(&self.made)),
            ("light", long(&light)),
            ("depth", long(&depth)),
        ]);
        let mut all = BEGIN.to_vec();
        all.extend((head.len() as u32).to_le_bytes());
        all.extend(head.as_bytes());
        light.iter().chain(&depth).for_each(|part| all.extend(part));
        let folder = place.parent().context("it has no folder")?;
        fs::create_dir_all(folder)?;
        let fresh = place.with_extension(FRESH);
        let did = fs::write(&fresh, &all).map_err(Into::into);
        let did = did.and_then(|()| super::record::put_over(&fresh, place));
        if did.is_err() {
            let _ = fs::remove_file(&fresh); // half of it
        }
        did
    }

    pub fn read(place: &Path) -> Result<KeptPicture> {
        let all = fs::read(place)?;
        let head = Head::of(&all)?;
        let (known, mut rest) = (&head.all, &all[head.end..]);
        let numbers = |name| known.get(name).and_then(Value::numbers::<2>).context("it is damaged");
        let size = numbers("size")?.map(|s| s as u32);
        ensure!(size.iter().all(|s| (1..=LONGEST).contains(s)), "its size can't be");
        let mut parts = |name| -> Result<Vec<&[u8]>> {
            let long = known.get(name).and_then(Value::list).context("it is damaged")?;
            let each = long.iter().map(|long| {
                let long = long.number().context("it is damaged")? as usize;
                let (part, left) = rest.split_at_checked(long).context("its end is missing")?;
                rest = left;
                Ok(part)
            });
            each.collect()
        };
        let (light, depth) = (parts("light")?, parts("depth")?);
        let (most, pixels) = (size[0] as usize * ROWS, size[0] as usize * size[1] as usize);
        let light = beside(&light, |part| {
            let all = together::<6>(&zstd::bulk::decompress(part, most * 6)?);
            let of = |p: [u8; 6]| {
                let n = |k: usize| f16::from_le_bytes([p[k], p[k + 3]]);
                [n(0), n(1), n(2), f16::ONE]
            };
            Ok(all.into_iter().map(of).collect::<Vec<_>>())
        })?;
        let depth = beside(&depth, |part| {
            let all = together::<4>(&zstd::bulk::decompress(part, most * 4)?);
            Ok(all.into_iter().map(f32::from_le_bytes).collect::<Vec<_>>())
        })?;
        let picture = KeptPicture {
            size,
            whole: numbers("whole")?.map(|s| s as u32),
            begin: numbers("begin")?.map(|s| s as i32),
            pixel: known.get("pixel").and_then(Value::number).unwrap_or(1.0),
            frame: known.get("frame").and_then(Value::number).unwrap_or_default() as i64,
            finished: known.get("finished") == Some(&true.into()),
            about: read_pairs(known.get("about")).unwrap_or_default(),
            made: read_pairs(known.get("made")).unwrap_or_default().into(),
            light: light.concat(),
            depth: depth.concat(),
        };
        ensure!(
            picture.light.len() == pixels && [0, pixels].contains(&picture.depth.len()),
            "a part of it is missing"
        );
        Ok(picture)
    }

    /// What is said about it under this name.
    pub fn said(&self, name: &str) -> Option<&str> {
        self.about.iter().find(|(n, _)| n == name).map(|(_, text)| &**text)
    }

    /// The bytes it takes in memory.
    pub fn bytes(&self) -> u64 {
        (self.light.len() * 8 + self.depth.len() * 4) as u64
    }
}

struct Head {
    all: Map,
    /// Where the pixels begin.
    end: usize,
}

impl Head {
    fn of(all: &[u8]) -> Result<Head> {
        let begin = all.get(..12).context("it is no picture")?;
        ensure!(begin[..8] == BEGIN[..], "another version of Orrastra made it");
        let end = 12 + u32::from_le_bytes(begin[8..].try_into().expect("4 bytes")) as usize;
        let text = std::str::from_utf8(all.get(12..end).context("its end is missing")?)?;
        let all = Value::read(text)?.map().cloned().context("it is damaged")?;
        Ok(Head { all, end })
    }
}

/// How a picture of this frame is made, as far as the scene says it: a line for each render setting that changes pixels, each setting of its
/// camera, and what was set of each light. Two such lists tell what differs between two renders.
pub fn how_made(scene: &Scene, camera: Option<&str>) -> Vec<(String, String)> {
    let mut all = vec![];
    let region = *scene.render_setting("region") == true.into();
    for (group, setting) in render_settings() {
        let counts = match *group {
            "Render Size" | "Render Quality" => true,
            "Render Region" => region || *setting.id == *"overscan",
            _ => false,
        };
        if counts {
            all.push((setting.name.to_string(), text_of(scene.render_setting(&setting.id))));
        }
    }
    for setting in color_settings() {
        all.push((setting.name.to_string(), text_of(&scene.own_setting(setting))));
    }
    let mut thing = |title: &str, object: Option<&Name>, node: &Name, every: bool| {
        if let Some(object) = object.and_then(|id| scene.objects().get(id)) {
            for id in ["location", "rotation", "scale"] {
                if let (Some(value), Some(setting)) = (object.setting(id), object_setting(id)) {
                    all.push((format!("{title}: {}", setting.name), text_of(value)));
                }
            }
        }
        let Some(node) = scene.nodes().get(node) else { return };
        let settings = scene.kind_of(&node.kind).map_or(&[][..], |kind| &kind.settings);
        let set = |s: &&Setting| every || node.setting(&s.id).is_some_and(|v| *v != s.default);
        for setting in settings.iter().filter(|s| scene.reads(node, &s.id)).filter(set) {
            let value = node.setting(&setting.id).unwrap_or(&setting.default);
            all.push((format!("{title}: {}", setting.name), text_of(value)));
        }
    };
    if let Some(camera) = camera
        && let Some(seen) = camera::cameras(scene)
            .iter()
            .find(|c| **c.id == *camera || **c.name == *camera)
    {
        thing("Camera", seen.object, seen.id, true);
    }
    let shown = scene.all_shown("render");
    let shines: Vec<&Name> = lights(scene)
        .filter(|id| scene.objects().get(id).is_some_and(|o| shown(o)))
        .collect();
    for id in shines.iter().take(LIGHTS) {
        if let Some(node) = scene.objects().get(id).and_then(|o| o.node()) {
            thing(scene.label(id), Some(id), node, false);
        }
    }
    all.push(("Lights".into(), shines.len().to_string()));
    all
}

/// What differs between how two pictures were made: the name of each setting, and what each of them has.
pub fn made_apart(a: &KeptPicture, b: &KeptPicture) -> Vec<[String; 3]> {
    const USUAL: &str = "usual";
    let find = |all: &[(String, String)], name: &str| all.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
    let mut all = vec![];
    for name in ["Frame", "Camera"] {
        let [x, y] = [a, b].map(|p| p.said(name).unwrap_or("none").to_owned());
        if x != y {
            all.push([name.to_owned(), x, y]);
        }
    }
    for (name, text) in a.made.iter() {
        let other = find(&b.made, name).unwrap_or_else(|| USUAL.into());
        if *text != other {
            all.push([name.clone(), text.clone(), other]);
        }
    }
    for (name, text) in b.made.iter() {
        if find(&a.made, name).is_none() {
            all.push([name.clone(), USUAL.into(), text.clone()]);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(high: u32) -> KeptPicture {
        let size = [5, high];
        let many = (size[0] * size[1]) as usize;
        KeptPicture {
            size,
            whole: [9, 700],
            begin: [-2, 3],
            pixel: 1.5,
            frame: -4,
            finished: true,
            about: vec![("Frame".into(), "-4".into())],
            made: [("Seed".to_owned(), "3".to_owned())].into(),
            light: (0..many)
                .map(|i| [i as f32, 0.25, -1.0].map(f16::from_f32))
                .map(|[r, g, b]| [r, g, b, f16::ONE])
                .collect(),
            depth: (0..many).map(|i| i as f32 * 0.1).collect(),
        }
    }

    #[test]
    fn a_picture_comes_back_and_half_of_it_does_not() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("pictures/a.picture");
        let whole = picture(600); // more than one part
        whole.write(&place).unwrap();
        assert!(KeptPicture::read(&place).unwrap() == whole);
        let all = fs::read(&place).unwrap();
        for long in [0, 5, 40, all.len() / 2, all.len() - 1] {
            fs::write(&place, &all[..long]).unwrap();
            assert!(
                KeptPicture::read(&place).is_err(),
                "{long} bytes are taken for a whole picture"
            );
        }
    }

    #[test]
    fn what_was_set_differently_is_told() {
        let (a, mut b) = (picture(1), picture(1));
        assert!(made_apart(&a, &b).is_empty());
        b.about[0].1 = "7".into();
        b.made = [("Lamp: Power".to_owned(), "40".to_owned())].into();
        let told = made_apart(&a, &b);
        let told: Vec<String> = told.iter().map(|all| all.join("|")).collect();
        assert_eq!(told, ["Frame|-4|7", "Seed|3|usual", "Lamp: Power|usual|40"]);
    }
}
