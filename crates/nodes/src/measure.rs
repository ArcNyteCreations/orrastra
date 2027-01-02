// SPDX-License-Identifier: GPL-3.0-or-later
//! How much space a shape takes and how much skin it has, for its weight.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{Gauge, add, cross, dot, long, scale, sub, unit};
use orrastra_geometry::copies::{DEEPEST, MOST, NO_TURN, both, turned};
use orrastra_geometry::{Bench, Geometry, Held, Reader};
use orrastra_scene::{Object, STILL, Scene, Turn, Value, matter, volume};

use crate::Data;

type P3 = [f64; 3];

/// Lines along each side at first, and at most.
const LINES: [usize; 2] = [48, 96];
/// So far may two tries differ, as a part of the whole.
const RIGHT: f64 = 0.006;
/// One in so many lines may have missed something thin. In every solid a few run right beside a face.
const ROUGH: usize = 20;

/// A stretch of a shape that is of one thing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Portion {
    /// What the shape itself says it is made of, with *Physical Material*.
    pub material: Option<Arc<str>>,
    /// It is a thin wall, this thick in meters.
    pub thickness: Option<f64>,
    /// In m³.
    pub volume: f64,
    /// In m².
    pub area: f64,
    /// The volume times where its middle is.
    pub moment: P3,
}

impl Portion {
    /// How much of it is there, in m³: a thin wall is mostly not.
    fn filled(&self) -> f64 {
        self.thickness.map_or(self.volume, |t| self.volume.min(self.area * t))
    }
}

/// How dense a part of an object is: as its shape says of that part, and otherwise as the object's material says.
fn density(scene: &Scene, object: &Object, portion: &Portion) -> f64 {
    let own = portion.material.as_deref().and_then(matter).map(|m| m.density);
    own.unwrap_or_else(|| scene.material_of(object).1.density())
}

/// Where a solid object balances in its shape's own space, when its shape says that parts of it are of something else. None when all
/// of it is of one thing: then its weight doesn't matter.
pub fn balance(scene: &Scene, object: &Object, data: &Data, bench: &Bench) -> Result<Option<P3>> {
    let mixed = matches!(data, Data::Field(shape) if !Gauge::new(shape).materials().is_empty());
    if !mixed {
        return Ok(None);
    }
    let measure = Measure::of(data, &STILL, bench)?;
    Ok(measure.balance(|p| density(scene, object, p)))
}

/// What an object weighs. It is measured only when its size counts. The error says what keeps it from having a weight.
pub fn weight(scene: &Scene, object: &Object, measure: impl FnOnce() -> Result<Arc<Measure>>) -> Result<Weight> {
    let number = |id: &str| object.setting(id).and_then(Value::number).unwrap_or_default();
    let how = object.setting("weigh").and_then(Value::text).unwrap_or_default();
    if how == "TYPED" {
        return Ok(Weight {
            kilos: number("weight"),
            about: false,
        });
    }
    let measure = measure()?;
    let wall = (how == "HOLLOW").then(|| number("wall"));
    if let Some(why) = measure.open.as_ref().filter(|_| wall.is_none()) {
        bail!(
            "{why}, so it has no inside to weigh. Weigh it as Hollow with the thickness of its wall, or type its weight"
        );
    }
    let filled = |p: &Portion| match wall {
        Some(wall) if measure.open.is_some() => p.area * wall,
        Some(wall) => p.volume.min(p.area * wall),
        None => p.filled(),
    };
    // paint and the like, on all that looks like the object's material
    let covers = scene.has_material(object);
    let layers = scene.material_of(object).1.layers().filter_map(|layer| {
        let of = scene.materials().get(layer.material)?;
        Some(layer.thickness * layer.coverage * of.density())
    });
    let on_top: f64 = layers.sum();
    let skin = |p: &Portion| {
        if covers || p.material.is_none() {
            p.area * on_top
        } else {
            0.0
        }
    };
    let weights = (measure.portions.iter()).map(|p| filled(p) * density(scene, object, p) + skin(p));
    Ok(Weight {
        kilos: weights.sum(),
        about: measure.about,
    })
}

/// All of it, by what it is made of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measure {
    pub portions: Vec<Portion>,
    /// Why it has no volume, when it has none.
    pub open: Option<Arc<str>>,
    /// It could not be measured as exactly as usual.
    pub about: bool,
}

/// What an object weighs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weight {
    pub kilos: f64,
    /// It can be further off than usual, because the shape was hard to measure.
    pub about: bool,
}

impl Measure {
    /// Measures a shape that is turned and sized like this, so sizes are those in the world.
    pub fn of(data: &Data, turn: &Turn, bench: &Bench) -> Result<Measure> {
        match data {
            Data::Geometry(geometry) => {
                let mut walk = Walk {
                    bench,
                    known: HashMap::new(),
                    may_go_through: geometry.real_rows(bench)?.into_iter().max() <= Some(MOST),
                };
                let mut skin = walk.skin(geometry, turn, DEEPEST)?;
                ensure!(skin.has_faces, "it has no faces");
                // faces that look inwards, or a mirrored object
                if skin.volume < 0.0 {
                    skin = skin.inside_out();
                }
                let open = skin.is_open.then(|| "its faces don't close".into());
                let one = Portion {
                    volume: skin.volume,
                    area: skin.area,
                    moment: skin.moment,
                    ..Portion::default()
                };
                Ok(Measure {
                    portions: vec![one],
                    open,
                    about: false,
                })
            }
            Data::Field(shape) => {
                let gauge = Arc::new(Gauge::new(shape));
                ensure!(!gauge.is_endless(), "it goes on without an end");
                let [low, high] = gauge.tight();
                ensure!((0..3).all(|k| low[k] <= high[k]), "there is nothing in it");
                ensure!(
                    (0..3).all(|k| high[k] - low[k] < 1e8),
                    "how large it is can't be told well enough"
                );
                let mut lines = LINES[0];
                let mut all = by_lines(&gauge, lines, turn, bench)?;
                while !all.right && lines < LINES[1] {
                    lines *= 2;
                    all = by_lines(&gauge, lines, turn, bench)?;
                }
                let about = all.about;
                let mut all = all.portions;
                all.retain(|p| p.volume > 0.0 || p.area > 0.0);
                ensure!(!all.is_empty(), "there is nothing in it");
                Ok(Measure {
                    portions: all,
                    open: None,
                    about,
                })
            }
            _ => bail!("it has no shape"),
        }
    }

    /// Where it balances when each portion is so dense, in kg/m³. None when nothing of it weighs anything.
    fn balance(&self, density: impl Fn(&Portion) -> f64) -> Option<P3> {
        let (mut sum, mut whole) = ([0.0; 3], 0.0);
        for p in self.portions.iter().filter(|p| p.volume > 0.0) {
            let weight = p.filled() * density(p);
            sum = add(sum, scale(p.moment, weight / p.volume));
            whole += weight;
        }
        (whole > 0.0).then(|| scale(sum, 1.0 / whole))
    }

    pub fn volume(&self) -> f64 {
        self.portions.iter().map(|p| p.volume).sum()
    }

    pub fn area(&self) -> f64 {
        self.portions.iter().map(|p| p.area).sum()
    }
}

/// What the faces of a geometry come to.
#[derive(Clone, Copy, Default)]
struct Skin {
    /// Below 0 when they look inwards.
    volume: f64,
    area: f64,
    /// The volume times where its middle is.
    moment: P3,
    has_faces: bool,
    /// Some side of a face has no other face beside it.
    is_open: bool,
}

impl Skin {
    fn inside_out(self) -> Skin {
        Skin {
            volume: -self.volume,
            moment: scale(self.moment, -1.0),
            ..self
        }
    }

    fn moved(self, by: P3) -> Skin {
        Skin {
            moment: add(self.moment, scale(by, self.volume)),
            ..self
        }
    }

    fn with(self, other: Skin) -> Skin {
        Skin {
            volume: self.volume + other.volume,
            area: self.area + other.area,
            moment: add(self.moment, other.moment),
            has_faces: self.has_faces || other.has_faces,
            is_open: self.is_open || other.is_open,
        }
    }
}

/// Goes through the faces of a geometry and of its copies block by block, so a mesh of any size needs next to no memory.
struct Walk<'a> {
    bench: &'a Bench,
    /// By where a thing lies in memory, and how deep its copies count: what it comes to as it is, for its copies that are only turned and sized.
    known: HashMap<(usize, usize), Skin>,
    /// The faces of all copies are few enough to look at each.
    may_go_through: bool,
}

impl Walk<'_> {
    /// All of it when it is turned and sized like this, with copies of copies so `deep`.
    fn skin(&mut self, geometry: &Arc<Geometry>, turn: &Turn, deep: usize) -> Result<Skin> {
        let mut all = self.own(geometry, turn)?;
        if deep == 0 || !geometry.may_have_copies() {
            return Ok(all);
        }
        for i in 0..geometry.points.cuts.blocks() {
            self.bench.job.check()?;
            for copy in geometry.copies_in(i)? {
                let Some(thing) = copy.thing.map(|thing| &geometry.things[thing]) else {
                    continue;
                };
                let whole = both(turn, &copy.turn);
                let one = match size_of_all(&whole) {
                    Some(size) => {
                        let key = (Arc::as_ptr(thing).addr(), deep);
                        let plain = match self.known.get(&key) {
                            Some(plain) => *plain,
                            None => {
                                let plain = self.skin(thing, &NO_TURN, deep - 1)?;
                                self.known.insert(key, plain);
                                plain
                            }
                        };
                        let bigger = volume(&whole);
                        Skin {
                            volume: plain.volume * bigger,
                            area: plain.area * size * size,
                            moment: scale(turned(&whole, plain.moment), bigger),
                            ..plain
                        }
                    }
                    None => {
                        ensure!(
                            self.may_go_through,
                            "its copies have more than {MOST} points or corners, and are too many to measure when they are stretched"
                        );
                        self.skin(thing, &whole, deep - 1)?
                    }
                };
                // a mirrored copy goes round its faces the other way, so that they still look out
                let one = if volume(&copy.turn) < 0.0 {
                    one.inside_out()
                } else {
                    one
                };
                all = all.with(one.moved(turned(turn, copy.place)));
            }
        }
        Ok(all)
    }

    /// Its own faces.
    fn own(&self, geometry: &Arc<Geometry>, turn: &Turn) -> Result<Skin> {
        if geometry.faces.many() == 0 {
            return Ok(Skin::default());
        }
        let place = geometry.points.get("P").context("points without a place")?;
        let place_of = |reader: &mut Reader, row: i64| -> Result<P3> {
            let row = u64::try_from(row).context("a face goes through a point that isn't there")?;
            Ok(reader.row::<[f32; 3]>(row)?.map(f64::from))
        };
        let first = place_of(&mut Reader::new(place, &geometry.points.cuts), 0)?;
        let (of, turn) = (geometry.clone(), *turn);
        let parts = geometry.each_faces(self.bench, move |from, starts, points| {
            let closed = &of.build.closed;
            let closed = closed.block(of.faces.cuts.block_of(from), |all: &[u8]| all.to_vec())?;
            let place = of.points.get("P").context("points without a place")?;
            let mut reader = Reader::new(place, &of.points.cuts);
            let (mut skin, mut sides) = (Skin::default(), 0);
            let mut face = Held {
                place: vec![],
                point: vec![],
                start: vec![0, 0],
                closed: vec![true],
            };
            for (ends, _) in starts.windows(2).zip(closed).filter(|(_, closed)| *closed != 0) {
                let own = &points[(ends[0] - starts[0]) as usize..(ends[1] - starts[0]) as usize];
                for (k, a) in own.iter().enumerate() {
                    sides ^= side(*a, own[(k + 1) % own.len()]);
                }
                face.place.clear();
                for row in own {
                    let at = sub(place_of(&mut reader, *row)?, first);
                    face.place.push(turned(&turn, at));
                }
                face.point.clear();
                face.point.extend(0..own.len());
                face.start[1] = own.len();
                face.triangles(0, &mut |corners| {
                    let [a, b, c] = corners.map(|c| face.place[c]);
                    let part = dot(a, cross(b, c)) / 6.0;
                    skin.volume += part;
                    skin.area += long(cross(sub(b, a), sub(c, a))) / 2.0;
                    skin.moment = add(skin.moment, scale(add(a, add(b, c)), part / 4.0));
                });
            }
            Ok((skin, sides))
        })?;
        let sides = parts.iter().fold(0, |all, (_, sides)| all ^ sides);
        let all = parts.into_iter().fold(Skin::default(), |all, (skin, _)| all.with(skin));
        Ok(Skin {
            has_faces: true,
            is_open: sides != 0,
            ..all
        }
        .moved(turned(&turn, first)))
    }
}

/// Stands for the side of a face between two points, whichever comes first. Two that are the same cancel out, so when all sides are
/// taken together nothing is left exactly where each has another face beside it. That chance makes it so is out of the question.
fn side(a: i64, b: i64) -> u128 {
    let mixed = |start: u64| {
        let mix = |x: u64| {
            let x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^ x >> 31
        };
        mix(mix(start.wrapping_add(a.min(b) as u64)).wrapping_add(a.max(b) as u64))
    };
    u128::from(mixed(0x9e37_79b9_7f4a_7c15)) << 64 | u128::from(mixed(0xd1b5_4a32_d192_ed03))
}

/// How many times as long everything gets, when that is the same in all directions.
fn size_of_all(turn: &Turn) -> Option<f64> {
    let size = volume(turn).abs().cbrt();
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-5 * size * size;
    let is_even = (0..3).all(|i| (0..=i).all(|k| near(dot(turn[i], turn[k]), if i == k { size * size } else { 0.0 })));
    is_even.then_some(size)
}

struct Try {
    portions: Vec<Portion>,
    /// Its halves say the same.
    right: bool,
    /// Its volume may be further off: the halves of the lines that make it differ, or too many of these can have missed something thin.
    about: bool,
}

/// Straight lines through all of it, along each of its three axes: how long they are inside makes the volume, and where they go
/// through the skin makes the area. Nothing is too thin for that, as it is for cells. In two halves, to see how right it is.
fn by_lines(gauge: &Arc<Gauge>, many: usize, turn: &Turn, bench: &Bench) -> Result<Try> {
    let [low, high] = gauge.tight();
    let size = sub(high, low);
    let longest = size.into_iter().fold(0.0, f64::max);
    ensure!(longest > 0.0, "there is nothing in it");
    let near = 1e-7 * longest;
    let empty: Vec<Portion> = std::iter::once(Portion::default())
        .chain(gauge.materials().iter().map(|m| Portion {
            material: Some(m.name.as_str().into()),
            thickness: m.thickness,
            ..Portion::default()
        }))
        .collect();
    let (bigger, turn) = (volume(turn).abs(), *turn);
    // how much a piece of skin grows, by where it looks: the cofactors of the turn
    let grown = [
        cross(turn[1], turn[2]),
        cross(turn[2], turn[0]),
        cross(turn[0], turn[1]),
    ];
    let (shared, start) = (gauge.clone(), empty.clone());
    let rows = bench.job.share(3 * many, move |row| {
        let mut probe = shared.probe();
        let (mut all, mut rough) = ([start.clone(), start.clone()], 0);
        let (k, row) = (row / many, row % many);
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        let tile = size[i] * size[j] / (many * many) as f64;
        let mut way = [0.0; 3];
        way[k] = 1.0;
        for column in 0..many {
            let chance = |salt: usize| {
                let mut x = (((k * many + row) * many + column) * 2 + salt) as u64;
                x = (x ^ x >> 30)
                    .wrapping_add(0x9e37_79b9_7f4a_7c15)
                    .wrapping_mul(0xbf58_476d_1ce4_e5b9);
                x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
                ((x ^ x >> 31) >> 11) as f64 / (1u64 << 53) as f64
            };
            let mut from = low;
            from[i] += size[i] * (row as f64 + chance(0)) / many as f64;
            from[j] += size[j] * (column as f64 + chance(1)) / many as f64;
            // with room at both ends, for one that is a little larger than its steps say
            let room = 0.01 * longest;
            from[k] -= room;
            let sums = &mut all[(row + column) % 2];
            let crossed = probe.crossings(from, way, size[k] + 2.0 * room, near);
            rough += usize::from(probe.rough);
            for pair in crossed.as_chunks::<2>().0 {
                let long = pair[1] - pair[0];
                let steps = if sums.len() > 1 { 8 } else { 1 };
                for step in 0..steps {
                    let far = pair[0] + long * (step as f64 + 0.5) / f64::from(steps);
                    let mut at = from;
                    at[k] += far;
                    let who = if steps > 1 { probe.owner(at).1.material } else { None };
                    let part = tile * bigger * long / f64::from(steps);
                    let sum = &mut sums[who.map_or(0, |m| m as usize + 1)];
                    sum.volume += part;
                    sum.moment = add(sum.moment, scale(turned(&turn, at), part));
                }
                for far in pair {
                    let mut at = from;
                    at[k] += far;
                    let facing = probe.normal(at, 4.0 * near);
                    let who = if steps > 1 { probe.owner(at).1.material } else { None };
                    // each axis sees a piece of skin as large as it looks there, and counts for as much
                    let skin = tile * facing[k].abs() * long3(&grown, unit(facing));
                    sums[who.map_or(0, |m| m as usize + 1)].area += skin;
                }
            }
        }
        probe.check()?;
        Ok((all, rough))
    })?;
    // each half has half the lines
    let mut sums = [0; 3].map(|_| [empty.clone(), empty.clone()]);
    let mut rough = [0; 3];
    for (row, (halves, lines)) in rows.into_iter().enumerate() {
        rough[row / many] += lines;
        for (sums, half) in sums[row / many].iter_mut().zip(halves) {
            for (sum, one) in sums.iter_mut().zip(half) {
                sum.volume += one.volume * 2.0;
                sum.moment = add(sum.moment, scale(one.moment, 2.0));
                sum.area += one.area * 2.0;
            }
        }
    }
    let whole = |axis: usize, half: usize| sums[axis][half].iter().map(|p| p.volume).sum::<f64>();
    let apart = |a: f64, b: f64| if a == b { 0.0 } else { 2.0 * (a - b).abs() / (a + b) };
    // any axis tells the volume. Along the plane of a plate few lines meet it, so the one that is surest counts
    let halves = [0, 1, 2].map(|axis| apart(whole(axis, 0), whole(axis, 1)));
    let off = [0, 1, 2].map(|axis| halves[axis] + rough[axis] as f64 / (many * many) as f64);
    let best = (0..3).min_by(|a, b| off[*a].total_cmp(&off[*b])).unwrap_or(0);
    let others = (0..3).map(|axis| (whole(axis, 0) + whole(axis, 1)) / 6.0).sum::<f64>();
    let volume = (whole(best, 0) + whole(best, 1)) / 2.0;
    let area = |half: usize| sums.iter().flat_map(|axis| &axis[half]).map(|p| p.area).sum::<f64>();
    let right = halves[best] <= RIGHT && apart(others, volume) <= 3.0 * RIGHT && apart(area(0), area(1)) <= RIGHT;
    let portions = empty.into_iter().enumerate().map(|(i, one)| {
        let [a, b] = [0, 1].map(|half| &sums[best][half][i]);
        Portion {
            volume: (a.volume + b.volume) / 2.0,
            moment: scale(add(a.moment, b.moment), 0.5),
            area: sums.iter().flatten().map(|half| half[i].area).sum::<f64>() / 2.0,
            ..one
        }
    });
    Ok(Try {
        portions: portions.collect(),
        right,
        about: halves[best] > RIGHT || rough[best] > many * many / ROUGH,
    })
}

fn long3(rows: &[P3; 3], p: P3) -> f64 {
    // the cofactors are the rows of the turn crossed, so they take the facing as a turn does
    long(rows.map(|row| dot(row, p)))
}
