// SPDX-License-Identifier: GPL-3.0-or-later
//! Lights: one node with all settings, shown by an object that says where it stands. It shines along the -Z of that object.

use std::f64::consts::{FRAC_PI_4, PI};

use orrastra_scene::{Matrix, Name, Object, STILL, Scene, Time, Turn, V3, Value, across, dot, flipped, unit};

use crate::camera::CAMERA;
use crate::channels::setting_at;
use crate::values::colors::glowing;
use crate::values::quick;
use crate::{Data, NodeCode};

/// The type of node that an object shows when it is a light.
pub const LIGHT: &str = "light";

pub(crate) const CODES: &[NodeCode] = &[quick(LIGHT, |call| {
    Ok(vec![Data::Light(Light::of(&|id| call.setting(id).clone()))])
})];

/// What a light is at one moment, wherever it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Of its light, with its temperature in it. White is 1, 1, 1.
    pub color: V3,
    /// In watts, and for a sun in watts for each square meter that faces it, with its exposure in it. Where it is not `normalized`, for
    /// each square meter of the light.
    power: f64,
    normalized: bool,
    pub shape: Shines,
}

/// The form of a light. Lengths are in meters, angles in degrees from side to side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shines {
    Sun { angle: f64 },
    Point { radius: f64 },
    Spot { radius: f64, angle: f64, blend: f64 },
    Area { size: [f64; 2], round: bool, spread: f64 },
}

impl Light {
    fn of(setting: &dyn Fn(&str) -> Value) -> Light {
        let number = |id| setting(id).number().unwrap_or_default();
        let on = |id| setting(id) == Value::Bool(true);
        let of = setting("kind");
        let of = of.text().unwrap_or_default();
        let mut color: V3 = setting("color").numbers().unwrap_or([1.0; 3]);
        if on("use_temperature") {
            let warm = glowing(&number("temperature").into()).everywhere().unwrap_or_default();
            color = std::array::from_fn(|k| color[k] * warm.get(k).map_or(1.0, |x| f64::from(*x)));
        }
        let shape = setting("shape");
        let shape = shape.text().unwrap_or_default();
        Light {
            color,
            power: number(if of == "sun" { "strength" } else { "power" }) * number("exposure").exp2(),
            normalized: of == "sun" || on("normalize"),
            shape: match of {
                "sun" => Shines::Sun { angle: number("angle") },
                "spot" => Shines::Spot {
                    radius: number("radius"),
                    angle: number("spot_angle"),
                    blend: number("spot_blend"),
                },
                "area" => Shines::Area {
                    size: match shape {
                        "rectangle" | "ellipse" => [number("size"), number("size_y")],
                        _ => [number("size"); 2],
                    },
                    round: matches!(shape, "disk" | "ellipse"),
                    spread: number("spread"),
                },
                _ => Shines::Point {
                    radius: number("radius"),
                },
            },
        }
    }

    /// The light an object is at a moment, before the object sizes it. None for all that is no light.
    pub fn at(scene: &Scene, object: &Object, time: Time) -> Option<Light> {
        let id = light_of(scene, object)?;
        let node = scene.nodes().get(id)?;
        let kind = scene.kind(node)?;
        let light = Light::of(&|name| {
            let setting = kind.setting(name).expect("a setting of a light");
            setting_at(scene, id, node, setting, time, None)
        });
        Some(match node.muted() {
            true => Light { power: 0.0, ..light },
            false => light,
        })
    }

    /// The same as it stands in the scene, sized by its object, and its place there with axes of length 1. Only a sheet is sized: the
    /// others have a radius of their own. A scale below zero mirrors the way it shines and never turns a sheet round unseen. Where an
    /// object is made flat along the way it shines, its sheet still says which way that is.
    pub fn stands(&self, at: &Matrix) -> (Light, Matrix) {
        let axis = |i: usize| at.turn.map(|row| row[i]);
        let long = |v: V3| dot(v, v).sqrt();
        let [x, y, z] = [0, 1, 2].map(axis);
        let back = unit(z).or_else(|| unit(across(x, y))).unwrap_or([0.0, 0.0, 1.0]);
        let level = |v: V3| {
            let off = dot(v, back);
            unit(std::array::from_fn(|k| v[k] - back[k] * off))
        };
        let side = level(x).or_else(|| level(across(y, back)));
        let side = side.or_else(|| STILL.into_iter().find_map(level)).unwrap_or(STILL[0]);
        let mut light = *self;
        if let Shines::Area { size, .. } = &mut light.shape {
            *size = [size[0] * long(x), size[1] * long(y)];
        }
        let turn: Turn = flipped(&[side, across(back, side), back]);
        (light, Matrix { turn, at: at.at })
    }

    /// In watts, or for a sun in watts for each square meter that faces it.
    pub fn watts(&self) -> f64 {
        /// As the picture engine has it: a light without any size still shines.
        const LEAST: f64 = 1e-4;
        let area = match self.shape {
            _ if self.normalized => 1.0,
            Shines::Sun { .. } => 1.0,
            Shines::Point { radius } | Shines::Spot { radius, .. } => 4.0 * PI * radius.max(LEAST).powi(2),
            Shines::Area {
                size: [x, y], round, ..
            } => x.max(LEAST) * y.max(LEAST) * if round { FRAC_PI_4 } else { 1.0 },
        };
        self.power * area
    }
}

/// The node of the light that an object is.
pub fn light_of<'a>(scene: &'a Scene, object: &'a Object) -> Option<&'a Name> {
    let node = object.node()?;
    (*scene.nodes().get(node)?.kind == *LIGHT).then_some(node)
}

/// Whether what a node makes is never a shape: a camera or a light. Lines stand for an object that shows it.
pub fn never_a_shape(scene: &Scene, node: &str) -> bool {
    let node = scene.nodes().get(node);
    node.is_some_and(|node| [CAMERA, LIGHT].contains(&&*node.kind))
}
