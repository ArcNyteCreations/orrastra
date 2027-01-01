// SPDX-License-Identifier: GPL-3.0-or-later
//! The sky: one node with all settings, shown by an object whose rotation turns it. It gives the light that comes from endlessly far away,
//! with the sun in it, and what is seen behind everything.

mod air;
mod sun;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use anyhow::Result;
use orrastra_geometry::{Bench, LightPicture};
use orrastra_scene::{Name, Object, Scene, V3};

use crate::key::{Key, KeyMaker};
use crate::values::pictures::{Space, file, read, typed};
use crate::{Call, Data, NodeCode, Reads};

pub use air::{Air, sunlight};
pub use sun::{Moment, sun_at};

/// The type of node that an object shows when it is the sky.
pub const SKY: &str = "sky";

pub(crate) const CODES: &[NodeCode] = &[file(
    SKY,
    &[Reads::File("image"), Reads::File("background_image")],
    |call| Ok(vec![Data::Sky(Arc::new(sky(call)?))]),
)];

/// What a sky gives. Turns and ways are in the space of its object, where +Z is up and +Y is north.
#[derive(Clone, Debug)]
pub struct Sky {
    /// What its picture is multiplied by, and all there is of a sky of one color.
    pub light: V3,
    pub picture: Option<Arc<LightPicture>>,
    /// How far the picture is turned about Z, in degrees, seen from above to the left.
    pub turn: f64,
    pub sun: Option<Sun>,
    /// What the camera sees in its place.
    pub background: Option<Background>,
    /// Whether the camera sees it, or its background.
    pub seen: bool,
    /// How much of it counts for what scatters light, for what shines and for what lets it through.
    pub shares: [f32; 3],
    /// It comes from a file that holds colors and no light: nothing in it is brighter than white paper.
    pub is_dim: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    /// The way to it.
    pub to: V3,
    /// In watts for each square meter that faces it.
    pub light: V3,
    /// How wide it is, in degrees.
    pub angle: f64,
}

#[derive(Clone, Debug)]
pub struct Background {
    pub light: V3,
    /// None: all of one color.
    pub picture: Option<Arc<LightPicture>>,
    /// As [`Sky::turn`].
    pub turn: f64,
}

/// Skies that somebody still has, by what they were made of: a setting that changes nothing of the picture itself doesn't read a large file again.
static KNOWN: Mutex<Vec<(Key, Weak<LightPicture>)>> = Mutex::new(vec![]);

fn once(key: Key, make: impl FnOnce() -> Result<LightPicture>) -> Result<Arc<LightPicture>> {
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let found = known()
        .iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, sky)| sky.upgrade());
    if let Some(sky) = found {
        return Ok(sky);
    }
    let made = Arc::new(make()?);
    let mut all = known();
    all.retain(|(_, sky)| sky.strong_count() > 0);
    all.push((key, Arc::downgrade(&made)));
    Ok(made)
}

type Keyed = (Arc<LightPicture>, Key);

fn of_file(bench: &Bench, path: &Path, saturation: f64) -> Result<Keyed> {
    let is = std::fs::metadata(path)?;
    let mut key = KeyMaker::new("sky of a file");
    key.text(&path.to_string_lossy()).number(is.len());
    key.text(&format!("{:?}", is.modified().ok()))
        .number(saturation.to_bits());
    let key = key.done();
    let made = once(key, || {
        let picture = read(bench, path, Space::Screen)?;
        let [wide, high] = picture.size();
        bench.needs(4 * (wide * high) as u64)?;
        Ok(LightPicture::new(&picture, false, saturation as f32))
    })?;
    Ok((made, key))
}

/// `sun`: as [`LightPicture::blurred`] takes it.
fn blurred((sky, of): &Keyed, over: f64, sun: Option<(V3, V3)>) -> Result<Arc<LightPicture>> {
    let mut key = KeyMaker::new("blurred sky");
    key.key(of).number(over.to_bits());
    for x in sun.iter().flat_map(|(to, light)| to.iter().chain(light)) {
        key.number(x.to_bits());
    }
    once(key.done(), || Ok(sky.blurred(over, sun)))
}

fn sky(call: &Call) -> Result<Sky> {
    let number = |id| call.number(id);
    let kind = call.word("kind");
    let much = number("strength") * number("exposure").exp2();
    let light = call.numbers::<3>("color").map(|c| c * much);
    let (mut picture, mut turn, mut sun, mut is_dim) = (None::<Keyed>, 0.0, None, false);
    let mut smeared = None;
    match kind {
        "picture" => {
            if let Some(path) = typed(call, "image")? {
                picture = Some(of_file(call.bench, &path, number("saturation"))?);
                let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
                is_dim = ending != "hdr" && ending != "exr";
            }
        }
        "color" => {}
        _ => {
            let [high, round] = where_is_the_sun(call);
            let air = Air {
                altitude: number("altitude"),
                air: number("air"),
                dust: number("dust"),
                ozone: number("ozone"),
            };
            let mut key = KeyMaker::new("sky of air, 1");
            for x in [high, air.altitude, air.air, air.dust, air.ozone, number("saturation")] {
                key.number(x.to_bits());
            }
            let key = key.done();
            let made = once(key, || {
                let dots = air.picture(high, call.bench)?;
                Ok(LightPicture::new(&dots, true, number("saturation") as f32))
            })?;
            picture = Some((made, key));
            // the picture has the sun on its way +X
            turn = 90.0 - round;
            let angle = number("sun_size");
            let falls = sunlight(&air, high, angle).map(|x| x * number("sun_strength"));
            let gray = 0.2126 * falls[0] + 0.7152 * falls[1] + 0.0722 * falls[2];
            let falls = falls.map(|x| (gray + (x - gray) * number("saturation")).max(0.0));
            if call.on("sun_disc") && falls.iter().any(|x| *x > 0.0) {
                smeared = Some((way_to(high, 90.0), falls));
                sun = Some(Sun {
                    to: way_to(high, round),
                    light: std::array::from_fn(|k| falls[k] * light[k]),
                    angle,
                });
            }
        }
    }
    let blur = number("blur");
    let soft = |picture: Option<Keyed>, sun| match picture {
        Some(sky) if blur > 0.0 => blurred(&sky, blur, sun).map(Some),
        other => Ok(other.map(|(sky, _)| sky)),
    };
    let brighter = number("background_strength");
    let background = match call.word("background") {
        "color" => Some(Background {
            light: call.numbers::<3>("background_color").map(|c| c * brighter),
            picture: None,
            turn: 0.0,
        }),
        "picture" => {
            let path = typed(call, "background_image")?;
            let picture = path.map(|path| of_file(call.bench, &path, 1.0)).transpose()?;
            Some(Background {
                light: [brighter; 3],
                picture: soft(picture, None)?,
                turn: number("background_rotation"),
            })
        }
        _ if blur > 0.0 && picture.is_some() => Some(Background {
            light,
            picture: soft(picture.clone(), smeared)?,
            turn,
        }),
        _ => None,
    };
    Ok(Sky {
        light,
        picture: picture.map(|(sky, _)| sky),
        turn,
        sun,
        background,
        seen: call.on("visible_camera"),
        shares: ["diffuse", "glossy", "transmission"].map(|id| number(id) as f32),
        is_dim,
    })
}

/// How high the sun stands and where on the compass, in degrees.
fn where_is_the_sun(call: &Call) -> [f64; 2] {
    let number = |id| call.number(id);
    if call.word("sun_from") != "time" {
        return [number("sun_elevation"), number("sun_rotation")];
    }
    sun_at(&Moment {
        latitude: number("latitude"),
        longitude: number("longitude"),
        year: number("year"),
        month: number("month"),
        day: number("day"),
        hour: number("hour"),
        zone: number("time_zone"),
    })
}

/// North is +Y and east is +X.
fn way_to(high: f64, round: f64) -> V3 {
    let ((sin, cos), (east, north)) = (high.to_radians().sin_cos(), round.to_radians().sin_cos());
    [cos * east, cos * north, sin]
}

/// The node of the sky that an object is.
pub fn sky_of<'a>(scene: &'a Scene, object: &'a Object) -> Option<&'a Name> {
    let node = object.node()?;
    (*scene.nodes().get(node)?.kind == *SKY).then_some(node)
}

/// All objects that are skies.
pub fn skies(scene: &Scene) -> impl Iterator<Item = &Name> {
    scene.nodes_typed(SKY).flat_map(|node| scene.objects_of(node))
}
