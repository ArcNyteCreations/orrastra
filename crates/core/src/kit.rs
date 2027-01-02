// SPDX-License-Identifier: GPL-3.0-or-later
//! The kit pieces a person keeps: small scenes in a folder of their own, each with a picture of it. What is in such a file stands on its
//! origin, with Z out of the face it is put on. What is not in renders is cut out there, all else is joined.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_field::{Change, Gauge, Operation, Seam, Shape, ShapeKind, Spot, add, cross, dot, scale, unit};
use orrastra_scene::{Name, Scene, one_file};

use crate::home::Home;

const ENDING: &str = "orrastra";
const PICTURE: &str = "png";
/// How wide and high the pictures are.
const SIZE: u32 = 192;

/// One that is kept.
#[derive(Clone, Debug, PartialEq)]
pub struct KitPiece {
    pub name: Name,
    pub path: PathBuf,
    /// When its picture was made. None when it has none.
    pub picture: Option<SystemTime>,
}

impl KitPiece {
    pub fn picture_path(&self) -> PathBuf {
        self.path.with_extension(PICTURE)
    }

    /// What is in it, as `put_kit_piece` takes it. Reads the file.
    pub fn read(&self) -> Result<Name> {
        let (scene, _) = one_file::open_any(&self.path, |_| Ok(()))?;
        let all: Vec<Name> = scene
            .objects()
            .in_order()
            .into_iter()
            .map(|(id, _)| id.clone())
            .collect();
        ensure!(!all.is_empty(), "There is nothing in the file of {}", self.name);
        Ok(scene.piece(&all, &[], &[]).write().into())
    }
}

impl Home {
    fn kit_folder(&self) -> PathBuf {
        self.0.person.join("kit")
    }

    /// All that are kept, by name. Looks into the folder.
    pub fn kit(&self) -> Vec<KitPiece> {
        let Ok(all) = std::fs::read_dir(self.kit_folder()) else {
            return vec![]; // none was ever kept
        };
        let one = |path: PathBuf| {
            (path.extension()? == ENDING && path.is_file()).then_some(())?;
            let mut piece = KitPiece {
                name: path.file_stem()?.to_str()?.into(),
                path,
                picture: None,
            };
            piece.picture = std::fs::metadata(piece.picture_path()).and_then(|m| m.modified()).ok();
            Some(piece)
        };
        let mut all: Vec<KitPiece> = all.flatten().filter_map(|entry| one(entry.path())).collect();
        all.sort_by_cached_key(|piece| (piece.name.to_lowercase(), piece.name.clone()));
        all
    }

    /// Writes one down. Gives where.
    pub(crate) fn keep_in_kit(&self, name: &str, scene: &Scene, picture: &[u8], replace: bool) -> Result<PathBuf> {
        ensure!(!name.is_empty(), "Give it a name");
        let odd = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
        if let Some(odd) = name.chars().find(|c| odd(*c)) {
            return Err(anyhow!(
                "It is kept as a file of this name, and that can't have {odd} in it"
            ));
        }
        ensure!(
            !name.starts_with('.') && !name.ends_with('.'),
            "The name can't begin or end with a dot"
        );
        let path = self.kit_folder().join(format!("{name}.{ENDING}"));
        ensure!(
            replace || !path.exists(),
            "There is a kit piece called {name} already. Give this one another name, or turn Replace on"
        );
        std::fs::create_dir_all(self.kit_folder()).context("The folder for kit pieces can't be made")?;
        orrastra_scene::save(scene, &path, orrastra_scene::How::default())?;
        orrastra_scene::write_whole(&path.with_extension(PICTURE), &mut &*picture)?;
        Ok(path)
    }

    /// Takes one off the list. Its files go into a folder beside the others, so a wrong click loses nothing.
    pub(crate) fn take_from_kit(&self, name: &str) -> Result<PathBuf> {
        let piece = self.kit().into_iter().find(|piece| *piece.name == *name);
        let piece = piece.ok_or_else(|| anyhow!("There is no kit piece called {name}"))?;
        let away = self.kit_folder().join("removed");
        std::fs::create_dir_all(&away)?;
        let free = |n: usize| match n {
            1 => away.join(format!("{name}.{ENDING}")),
            _ => away.join(format!("{name} {n}.{ENDING}")),
        };
        let to = (1..).map(free).find(|path| !path.exists()).expect("one is free");
        std::fs::rename(&piece.path, &to).with_context(|| format!("{name} can't be removed"))?;
        let data = orrastra_scene::data::folder;
        for (from, to) in [
            (piece.picture_path(), to.with_extension(PICTURE)),
            (data(&piece.path), data(&to)),
        ] {
            let _ = std::fs::rename(from, to); // most have no data
        }
        Ok(away)
    }
}

/// Draws a piece as it sits on a face, in one color. It doesn't need the graphics card.
pub(crate) fn picture(
    joins: Vec<Arc<Shape>>,
    cuts: Vec<Arc<Shape>>,
    goes_on: impl Fn() -> Result<()>,
) -> Result<Vec<u8>> {
    const SAMPLES: [[f64; 2]; 4] = [[0.125, 0.375], [0.375, 0.875], [0.625, 0.125], [0.875, 0.625]];
    const PART: [f64; 3] = [0.55, 0.57, 0.6];
    const PIECE: [f64; 3] = [0.93, 0.62, 0.3];
    const PLATE: &str = "the plate of the picture";
    let shape = |kind| Shape::new(kind, &PLATE.into());
    let all = joins.iter().chain(&cuts).map(|s| Gauge::new(s).tight());
    let (low, high) = all.fold(([f64::MAX; 3], [f64::MIN; 3]), |(a, b), [low, high]| {
        (
            std::array::from_fn(|i| a[i].min(low[i])),
            std::array::from_fn(|i| b[i].max(high[i])),
        )
    });
    let wide = 0.5 * (high[0] - low[0]).max(high[1] - low[1]);
    ensure!(
        wide > 0.0 && low.iter().chain(&high).all(|x| x.is_finite()),
        "There is nothing in it to see"
    );
    // a plate under it, deep enough for what it cuts
    let more = 0.3 * wide;
    let (low, high) = (
        [low[0] - more, low[1] - more, (low[2] - 0.2 * wide).min(-0.3 * wide)],
        [high[0] + more, high[1] + more, high[2].max(0.0)],
    );
    let side = |normal, offset| shape(ShapeKind::HalfSpace { normal, offset });
    let mut whole = shape(ShapeKind::Joined {
        a: side([0.0, 0.0, 1.0], 0.0),
        b: vec![
            side([0.0, 0.0, -1.0], -low[2]),
            side([1.0, 0.0, 0.0], high[0]),
            side([-1.0, 0.0, 0.0], -low[0]),
            side([0.0, 1.0, 0.0], high[1]),
            side([0.0, -1.0, 0.0], -low[1]),
        ],
        how: Operation::Intersect,
        seam: Seam::SHARP,
    });
    // what cuts goes on a little above the face, or a skin stays there
    let over = |cut: &Arc<Shape>| {
        let up = Spot {
            at: [0.0, 0.0, 1e-3 * wide],
            ..Spot::HERE
        };
        shape(ShapeKind::Placed(up, cut.clone()))
    };
    let lifted: Vec<_> = cuts.iter().map(over).collect();
    for (b, how) in [
        (cuts, Operation::Subtract),
        (lifted, Operation::Subtract),
        (joins, Operation::Union),
    ] {
        if !b.is_empty() {
            let seam = Seam::SHARP;
            whole = shape(ShapeKind::Joined { a: whole, b, how, seam });
        }
    }
    let gauge = Gauge::new(&whole);
    let back = unit([-0.55, -0.9, 0.95]);
    let right = unit(cross([0.0, 0.0, 1.0], back));
    let up = cross(back, right);
    let light = unit([-0.5, -0.25, 1.0]);
    let half: [f64; 3] = std::array::from_fn(|i| 0.5 * (high[i] - low[i]));
    let middle: [f64; 3] = std::array::from_fn(|i| low[i] + half[i]);
    let reach = |way: [f64; 3]| dot(way.map(f64::abs), half);
    let room = 1.04 * reach(right).max(reach(up));
    let far = 4.0 * reach(back);
    let mut probe = gauge.probe();
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        goes_on()?;
        for x in 0..SIZE {
            let (mut sum, mut seen) = ([0.0; 3], 0.0);
            for [a, b] in SAMPLES {
                let at = |i: u32, off: f64| (f64::from(i) + off) / f64::from(SIZE) * 2.0 - 1.0;
                let from = add(scale(right, room * at(x, a)), scale(up, -room * at(y, b)));
                let from = add(add(middle, from), scale(back, 0.5 * far));
                let Some(found) = probe.hit_in(300, from, scale(back, -1.0), far) else {
                    continue;
                };
                let near = 1e-3 * wide;
                let out = probe.normal(found.at, 0.2 * near);
                // how open it is there, by how far away the rest is a little above it
                let open = [0.06, 0.2]
                    .map(|up| (probe.value(add(found.at, scale(out, up * wide))) / (up * wide)).clamp(0.0, 1.0));
                let is_lit = probe
                    .hit_in(200, add(found.at, scale(out, 2.0 * near)), light, far)
                    .is_none();
                let lit = if is_lit { dot(out, light).max(0.0) } else { 0.0 };
                let bright = (0.35 + 0.15 * out[2]) * (0.3 + 0.35 * (open[0] + open[1])) + 0.6 * lit;
                let of_plate = gauge
                    .leaves()
                    .get(found.who.leaf as usize)
                    .is_none_or(|by| **by == *PLATE);
                let color = if of_plate { PART } else { PIECE };
                sum = add(sum, scale(color, bright));
                seen += 1.0;
            }
            let much = SAMPLES.len() as f64;
            // as a screen has it, and clear where nothing is
            let color = sum.map(|c| (c / f64::max(seen, 1.0)).clamp(0.0, 1.0).powf(1.0 / 2.2));
            pixels.extend(color.iter().chain([&(seen / much)]).map(|c| (c * 255.0).round() as u8));
        }
    }
    let mut file = vec![];
    let mut to = png::Encoder::new(&mut file, SIZE, SIZE);
    to.set_color(png::ColorType::Rgba);
    let mut to = to.write_header()?;
    to.write_image_data(&pixels)?;
    to.finish()?;
    Ok(file)
}

/// A shape as it stands in a place.
pub(crate) fn placed(shape: &Arc<Shape>, place: &orrastra_scene::Matrix) -> Arc<Shape> {
    let way = |k: usize| std::array::from_fn(|i| place.turn[i][k]);
    let change = Change::Matrix([way(0), way(1), way(2), place.at]);
    Shape::new(
        ShapeKind::Changed {
            of: shape.clone(),
            change,
        },
        &shape.by,
    )
}
