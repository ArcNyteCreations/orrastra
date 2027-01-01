// SPDX-License-Identifier: GPL-3.0-or-later
//! How shapes look in Solid and Color, for each view on its own: whoever models reads the form by it, not the materials.

use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use orrastra_scene::{Kind, Map, Name, Range, Setting, Value};

use crate::edit::checked;

/// What a view has of [`solid_settings`]. It keeps only what differs from the usual.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SolidLook(Map);

/// All of them, in the order of their box.
pub fn solid_settings() -> &'static [Setting] {
    &ALL
}

/// The balls that `orrastra_render::MATCAPS` draws, by their names.
pub const MATCAPS: [&str; 9] = [
    "clay",
    "studio gray",
    "red wax",
    "chrome",
    "jade",
    "ceramic",
    "skin",
    "toon",
    "normals",
];

static ALL: LazyLock<Vec<Setting>> = LazyLock::new(|| {
    let one = |id: &str, name: &str, help: &str, kind, default| Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: "".into(),
        kind,
        default,
    };
    let number = |usual: f64, [min, max]: [f64; 2], step| {
        let range = Range {
            min,
            max,
            usual: None,
            step,
            decimals: 2,
            whole: false,
        };
        (Kind::Number(range), Value::from(usual))
    };
    let choice = |all: &[&str]| {
        let names = all.iter().map(|c| Name::from(*c)).collect();
        (Kind::Choice(names), Value::from(all[0]))
    };
    let strength = || number(1.0, [0.0, 2.5], 0.1);
    let (colors, which) = choice(&["random", "material"]);
    let (lights, studio) = choice(&["studio", "matcap", "flat"]);
    let (balls, clay) = choice(&MATCAPS);
    let (turn, none) = number(0.0, [-180.0, 180.0], 1.0);
    let (opacity, half) = number(0.6, [0.0, 1.0], 0.1);
    let (kinds, both) = choice(&["both", "world", "screen"]);
    let ((ridge, much), (valley, as_much)) = (strength(), strength());
    let (reach, far) = number(0.1, [0.001, 100.0], 0.01);
    vec![
        one(
            "color_by",
            "Color By",
            "In Color, each object has a color of its own, or the plain color of its material",
            colors,
            which,
        ),
        one(
            "light",
            "Light",
            "Studio: a few soft lights. MatCap: each side gets the color a ball has there, so forms are read without any light to set up. \
             Flat: only colors",
            lights,
            studio,
        ),
        Setting {
            unit: "°".into(),
            ..one(
                "light_turn",
                "Light Rotation",
                "Turns the lights of the studio around what stands there",
                turn,
                none,
            )
        },
        one(
            "light_stays",
            "World Space Lighting",
            "The lights stay where they are when the view turns, instead of going with it",
            Kind::Switch,
            false.into(),
        ),
        one(
            "matcap",
            "MatCap",
            "The ball whose colors all sides get. Chrome shows kinks best, clay and wax small dents",
            balls,
            clay,
        ),
        one(
            "flip",
            "Flip MatCap",
            "As in a mirror: its light comes from the other side",
            Kind::Switch,
            false.into(),
        ),
        one(
            "cavity",
            "Cavity",
            "Edges that stand out are lighter and corners darker, so that small cuts and bevels can be read",
            Kind::Switch,
            false.into(),
        ),
        one(
            "cavity_kind",
            "Cavity Type",
            "Screen marks fine edges, as wide as a few pixels. World shades what lies within the reach, as if corners got less light",
            kinds,
            both,
        ),
        one("ridge", "Ridge", "How much lighter edges are", ridge, much),
        one("valley", "Valley", "How much darker corners are", valley, as_much),
        Setting {
            unit: "m".into(),
            ..one(
                "reach",
                "Reach",
                "How wide the shading of World is. Set wide, whole rooms get darker towards their corners",
                reach,
                far,
            )
        },
        one(
            "wires",
            "Wireframe",
            "Dark lines along the edges of shapes, where their steps meet, and around the faces of meshes",
            Kind::Switch,
            false.into(),
        ),
        one(
            "wires_opacity",
            "Wireframe Opacity",
            "How dark the lines are",
            opacity,
            half,
        ),
    ]
});

impl SolidLook {
    /// As it is set, or as it usually is.
    pub fn get(&self, id: &str) -> Value {
        let usual = || ALL.iter().find(|s| *s.id == *id).map(|s| s.default.clone());
        self.0.get(id).cloned().or_else(usual).unwrap_or(Value::Null)
    }

    pub fn is(&self, id: &str) -> bool {
        self.get(id) == Value::Bool(true)
    }

    pub fn number(&self, id: &str) -> f64 {
        self.get(id).number().unwrap_or_default()
    }

    pub fn has(&self, id: &str, value: &str) -> bool {
        self.get(id).text() == Some(value)
    }

    pub fn set(&mut self, id: &str, value: Value) -> Result<()> {
        let setting = ALL.iter().find(|s| *s.id == *id);
        let setting = setting.ok_or_else(|| anyhow!("Solid has no setting {id}"))?;
        let value = checked(setting, value)?;
        if value == setting.default {
            self.0.take(id);
        } else {
            self.0.set(id, value);
        }
        Ok(())
    }

    pub(crate) fn write(&self) -> Option<Value> {
        (!self.0.is_empty()).then(|| Value::Map(self.0.clone()))
    }

    /// What a file says, as far as it is known here.
    pub(crate) fn read(all: Option<&Value>) -> SolidLook {
        let mut look = SolidLook::default();
        if let Some(Value::Map(all)) = all {
            for (id, value) in all.iter() {
                let _ = look.set(id, value.clone()); // of a newer version: as usual here
            }
        }
        look
    }
}
