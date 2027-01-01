// SPDX-License-Identifier: GPL-3.0-or-later
//! A stroke as it is kept: where the hand led the brush, and all that is needed to lay the same dabs again.

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Map, STILL, Turn, V3, Value, base64, from_base64, lengths, minus, plus, unit, volume};

use crate::Brush;

/// The version of the code that makes dabs of points. A change that would lay them otherwise raises it and keeps the old way for
/// strokes that say so.
const MADE: i64 = 1;

/// One press of the brush until it is let go. All of it is in the shape's own space.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// The version of the code that makes its dabs. It stays what it was.
    pub made: i64,
    /// The brush as it was then, in full.
    pub brush: Brush,
    /// It takes away what the brush would add.
    pub invert: bool,
    /// What its chances go by.
    pub seed: u32,
    pub symmetry: Symmetry,
    pub eye: Eye,
    /// What a step in the shape is in the world, by the size and turn of the object. The brush is round there.
    pub world: Turn,
    pub points: Vec<Point>,
    /// What others keep with it: the face it began on, how fine it was laid. And what we don't know.
    pub more: Map,
}

/// The person's place while the stroke was drawn. Ways are as they are in the world, after [`Stroke::world`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// None when all lines of sight are parallel.
    pub at: Option<V3>,
    /// From the middle of the view toward the person, one long in the world.
    pub toward: V3,
    /// Right on the screen, likewise.
    pub right: V3,
}

impl Default for Eye {
    fn default() -> Eye {
        Eye {
            at: None,
            toward: [0.0, 0.0, 1.0],
            right: [1.0, 0.0, 0.0],
        }
    }
}

/// Copies that a stroke lays with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Symmetry {
    /// Left and right of the planes across X, Y and Z.
    pub mirror: [bool; 3],
    /// So many all the way round an axis (0 to 2). 0 or 1 is none.
    pub around: (usize, u32),
    /// Where the planes and the axis go through.
    pub origin: V3,
}

/// Where the brush came by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: V3,
    /// Away from the surface, one long.
    pub out: V3,
    /// The brush's radius here in the world, before pressure and chance.
    pub radius: f64,
    /// How far the next one was to lie from here, in meters of the world: what one pass does goes by it.
    pub apart: f64,
    /// From 0 to 1. A mouse presses fully.
    pub pressure: f64,
    /// How far the pen leans to the right and away on the screen, in degrees.
    pub tilt: [f64; 2],
    /// How far the pen is turned about itself, in degrees; of an anchored stroke, how the drag turned it.
    pub turn: f64,
    /// Seconds since the stroke began.
    pub time: f64,
}

/// Places lie on a grid as fine as this, a millionth of a millimeter, so that a mirrored place is exact to the last digit.
const GRID: f64 = (1_u64 << 30) as f64;
/// Beyond this from the zero point the grid is finer than the numbers: 1,000 km.
const FAR: f64 = 1e6;
const BYTES: usize = 36;

pub(crate) fn on_grid(at: V3) -> V3 {
    at.map(|x| (x * GRID).round() / GRID)
}

impl Point {
    /// As a file gives it back, so that a stroke is the same before and after it was saved. Places go by the first point.
    pub(crate) fn kept(self, first: V3) -> Point {
        Point::from_bytes(self.to_bytes(first), first)
    }

    fn to_bytes(self, first: V3) -> [u8; BYTES] {
        let mut all = Vec::with_capacity(BYTES);
        for x in minus(self.at, first) {
            all.extend((x as f32).to_le_bytes());
        }
        for x in folded(self.out) {
            all.extend(whole(x).to_le_bytes());
        }
        all.extend((self.radius as f32).to_le_bytes());
        all.extend((self.apart as f32).to_le_bytes());
        let pressure = self.pressure.clamp(0.0, 1.0) * f64::from(u16::MAX);
        all.extend((pressure.round() as u16).to_le_bytes());
        for tilt in self.tilt {
            all.extend(whole(tilt / 90.0).to_le_bytes());
        }
        let turn = self.turn - 360.0 * (self.turn / 360.0).round();
        all.extend(whole(turn / 180.0).to_le_bytes());
        all.extend((self.time as f32).to_le_bytes());
        all.try_into().expect("they are so many")
    }

    fn from_bytes(all: [u8; BYTES], first: V3) -> Point {
        let real = |i: usize| f64::from(f32::from_le_bytes([all[i], all[i + 1], all[i + 2], all[i + 3]]));
        let short = |i: usize| f64::from(i16::from_le_bytes([all[i], all[i + 1]])) / f64::from(i16::MAX);
        Point {
            at: on_grid(plus(first, [real(0), real(4), real(8)])),
            out: unfolded([short(12), short(14)]),
            radius: real(16),
            apart: real(20),
            pressure: f64::from(u16::from_le_bytes([all[24], all[25]])) / f64::from(u16::MAX),
            tilt: [short(26) * 90.0, short(28) * 90.0],
            turn: short(30) * 180.0,
            time: real(32),
        }
    }

    pub(crate) fn is_sound(&self) -> bool {
        self.at.iter().all(|x| x.abs() <= FAR)
            && self.radius.is_finite()
            && self.radius > 0.0
            && self.apart.is_finite()
            && self.apart > 0.0
            && self.time.is_finite()
            && self.time >= 0.0
    }
}

fn whole(x: f64) -> i16 {
    (x.clamp(-1.0, 1.0) * f64::from(i16::MAX)).round() as i16
}

/// A way out as a place in a square: the sphere laid on an octahedron, and that unfolded.
fn folded(out: V3) -> [f64; 2] {
    let all: f64 = out.iter().map(|x| x.abs()).sum();
    let [x, y, z] = out.map(|k| k / all);
    if z >= 0.0 {
        [x, y]
    } else {
        [(1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)]
    }
}

fn unfolded([x, y]: [f64; 2]) -> V3 {
    let z = 1.0 - x.abs() - y.abs();
    let out = if z >= 0.0 {
        [x, y, z]
    } else {
        [(1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y), z]
    };
    unit(out).expect("no place of the square is the middle")
}

impl Stroke {
    /// One that nothing was drawn with yet, seen from above.
    pub fn new(brush: Brush) -> Stroke {
        Stroke {
            made: MADE,
            brush,
            invert: false,
            seed: 0,
            symmetry: Symmetry::default(),
            eye: Eye::default(),
            world: STILL,
            points: vec![],
            more: Map::default(),
        }
    }

    /// A stroke is in the file as a map: `made`, the brush, how it was drawn, and its points as one text.
    pub fn write(&self) -> Map {
        let mut all = Map::default();
        all.set("made", self.made.into());
        all.set("brush", Value::Map(self.brush.write()));
        if self.invert {
            all.set("invert", true.into());
        }
        all.set("seed", i64::from(self.seed).into());
        let Symmetry {
            mirror,
            around: (axis, count),
            origin,
        } = self.symmetry;
        let mut symmetry = Map::default();
        symmetry.set("mirror", Value::List(mirror.map(Value::Bool).into()));
        symmetry.set("axis", (axis as i64).into());
        symmetry.set("count", i64::from(count).into());
        symmetry.set("origin", origin.into());
        if self.symmetry != Symmetry::default() {
            all.set("symmetry", Value::Map(symmetry));
        }
        let mut eye = Map::default();
        if let Some(at) = self.eye.at {
            eye.set("at", at.into());
        }
        eye.set("toward", self.eye.toward.into());
        eye.set("right", self.eye.right.into());
        all.set("eye", Value::Map(eye));
        if self.world != STILL {
            all.set("world", Value::List(self.world.map(Value::from).into()));
        }
        if let Some(first) = self.points.first() {
            all.set("first", first.at.into());
            let bytes: Vec<u8> = self.points.iter().flat_map(|p| p.to_bytes(first.at)).collect();
            all.set("points", base64(&bytes).as_str().into());
        }
        for (name, value) in self.more.iter() {
            match (all.map(name).cloned(), value) {
                // what we don't know of something that we know
                (Some(mut known), Value::Map(more)) => {
                    more.iter().for_each(|(n, v)| known.set(n, v.clone()));
                    all.set(name, Value::Map(known));
                }
                _ => all.set(name, value.clone()),
            }
        }
        all
    }

    /// Says what is wrong with it: it may come from a script, a damaged file or a newer Orrastra.
    pub fn read(all: &Map) -> Result<Stroke> {
        let mut more = all.clone();
        let mut take = |name: &str| more.take(name);
        let made = match take("made") {
            Some(Value::Int(made @ 1..=MADE)) => made,
            Some(Value::Int(newer)) if newer > MADE => bail!("This stroke was made by a newer Orrastra"),
            _ => bail!("The stroke doesn't say which version made it"),
        };
        let brush = take("brush");
        let brush = brush.as_ref().and_then(Value::map).context("The stroke has no brush")?;
        let place = |value: Value| {
            let at = value.numbers().filter(|v: &V3| v.iter().all(|x| x.abs() <= FAR));
            at.context("A place of the stroke is not three numbers")
        };
        let one_long = |value: Option<Value>| {
            let way: Option<V3> = value.as_ref().and_then(Value::numbers);
            // as it stands when it is: made so once more, it could change in the last digit
            way.filter(|w| (w.iter().map(|x| x * x).sum::<f64>() - 1.0).abs() < 1e-6)
                .context("The stroke doesn't say from where it was drawn")
        };
        let eye = take("eye");
        let mut unknown = eye.as_ref().and_then(Value::map).cloned().unwrap_or_default();
        let mut part = |name: &str| unknown.take(name);
        let eye = Eye {
            at: match part("at") {
                None => None,
                Some(at) => {
                    let at = at.numbers().filter(|v: &V3| v.iter().all(|x| x.is_finite()));
                    Some(at.context("The stroke doesn't say from where it was drawn")?)
                }
            },
            toward: one_long(part("toward"))?,
            right: one_long(part("right"))?,
        };
        let world = match take("world") {
            None => STILL,
            Some(rows) => {
                let rows = rows.list().unwrap_or_default().iter().map(Value::numbers);
                let rows: Option<Vec<V3>> = rows.collect();
                let world = rows.and_then(|r| Turn::try_from(r).ok());
                let world = world.filter(has_size);
                world.context("The stroke lies on an object without a size")?
            }
        };
        let symmetry = take("symmetry");
        let symmetry = symmetry.map(|s| s.map().cloned().context("The symmetry of a stroke is a map"));
        let mut unknown_too = symmetry.transpose()?.unwrap_or_default();
        let symmetry = Symmetry::take(&mut unknown_too)?;
        let first = take("first").map(place).transpose()?;
        let points = match (first, take("points")) {
            (None, None) => vec![],
            (Some(first), Some(Value::Text(points))) => {
                let bytes = from_base64(&points).context("The points of the stroke are damaged")?;
                let (all, left) = bytes.as_chunks::<BYTES>();
                let points: Vec<Point> = all.iter().map(|b| Point::from_bytes(*b, first)).collect();
                ensure!(
                    left.is_empty() && !points.is_empty() && points.iter().all(Point::is_sound),
                    "The points of the stroke are damaged"
                );
                points
            }
            _ => bail!("The points of the stroke are damaged"),
        };
        let mut stroke = Stroke {
            made,
            brush: Brush::read(brush)?,
            invert: match take("invert") {
                None => false,
                Some(Value::Bool(invert)) => invert,
                _ => bail!("A stroke is inverted or it isn't"),
            },
            seed: match take("seed") {
                None => 0,
                Some(seed) => match seed {
                    Value::Int(seed) => u32::try_from(seed).ok(),
                    _ => None,
                }
                .context("The seed of a stroke is a whole number")?,
            },
            symmetry,
            eye,
            world,
            points,
            more: Map::default(),
        };
        for (name, unknown) in [("eye", unknown), ("symmetry", unknown_too)] {
            if !unknown.is_empty() {
                more.set(name, Value::Map(unknown));
            }
        }
        stroke.more = more;
        Ok(stroke)
    }
}

/// Whether there is a way back from it that all dabs can go, whichever way they are turned. Something 1,000 times as long as
/// thick is fine, and so is a wire of 100,000 times. Ask before a stroke begins: one on something flatter can't be read again.
pub fn has_size(world: &Turn) -> bool {
    let longest = lengths(world).into_iter().fold(0.0, f64::max);
    world.iter().flatten().all(|x| x.is_finite())
        && (1e-9..=1e9).contains(&longest)
        && volume(world).abs() > 1e-11 * longest.powi(3)
}

/// More copies than this round an axis are a mistake.
const MOST_AROUND: i64 = 1000;

impl Symmetry {
    /// Takes what it knows out of the map.
    fn take(all: &mut Map) -> Result<Symmetry> {
        let mirror = all.take("mirror");
        let mirror = match mirror.as_ref().map(Value::list) {
            None => [false; 3],
            Some(Some([Value::Bool(x), Value::Bool(y), Value::Bool(z)])) => [*x, *y, *z],
            _ => bail!("The mirror of a stroke is on or off for X, Y and Z"),
        };
        let mut whole = |name: &str| match all.take(name) {
            None => Ok(0),
            Some(Value::Int(i)) => Ok(i),
            _ => bail!("The {name} of a symmetry is a whole number"),
        };
        let (axis, count) = (whole("axis")?, whole("count")?);
        ensure!((0..3).contains(&axis), "The axis of a symmetry is 0, 1 or 2");
        ensure!(
            (0..=MOST_AROUND).contains(&count),
            "A stroke has at most {MOST_AROUND} copies round an axis"
        );
        let origin = match all.take("origin") {
            None => Some([0.0; 3]),
            Some(at) => at.numbers(),
        };
        let origin = origin.filter(|o: &V3| o.iter().all(|x| x.abs() <= FAR));
        Ok(Symmetry {
            mirror,
            around: (axis as usize, count as u32),
            origin: origin.context("The middle of a symmetry is three numbers")?,
        })
    }
}
