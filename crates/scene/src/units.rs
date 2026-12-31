// SPDX-License-Identifier: GPL-3.0-or-later
//! In what a scene shows its lengths and angles. What is kept in it is always meters and degrees: other units move nothing.

use std::sync::LazyLock;

use crate::{Kind, Map, Name, Range, Scene, Setting, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Units {
    /// "m", "cm", "in"...
    pub length: Name,
    /// How much longer everything reads than it is.
    pub scale: f64,
    /// Meters and centimeters, or feet and inches, beside each other.
    pub separate: bool,
    /// "°" or "rad"
    pub angle: Name,
}

/// The settings the units are kept in, under "settings" in the file.
pub fn unit_settings() -> &'static [Setting] {
    static ALL: LazyLock<Vec<Setting>> = LazyLock::new(|| {
        let one = |id: &str, name: &str, help: &str, kind, default| Setting {
            id: id.into(),
            name: name.into(),
            help: help.into(),
            unit: "".into(),
            kind,
            default,
        };
        let words = |all: &[&str]| Kind::Choice(all.iter().map(|w| Name::from(*w)).collect());
        vec![
            one(
                "length_unit",
                "Length",
                "What lengths are shown and typed in. Nothing changes its size",
                words(&["m", "km", "cm", "mm", "ft", "in", "mi"]),
                "m".into(),
            ),
            one(
                "unit_scale",
                "Unit Scale",
                "How much longer everything reads than it is",
                Kind::Number(Range {
                    min: 1e-6,
                    max: 1e6,
                    usual: None,
                    step: 0.01,
                    decimals: 4,
                    whole: false,
                }),
                1.0.into(),
            ),
            one(
                "separate_units",
                "Separate Units",
                "Shows 1 m 20 cm, or 3' 6\"",
                Kind::Switch,
                false.into(),
            ),
            one(
                "angle_unit",
                "Angle",
                "What angles are shown and typed in",
                words(&["°", "rad"]),
                "°".into(),
            ),
        ]
    });
    &ALL
}

impl Scene {
    fn settings(&self) -> Option<&Map> {
        match self.top("settings") {
            Some(Value::Map(all)) => Some(all),
            _ => None,
        }
    }

    /// The value of one of the scene's own settings, [`unit_settings`] or [`crate::color_settings`]: the default where the file says
    /// nothing we know.
    pub fn own_setting(&self, setting: &Setting) -> Value {
        let said = self.settings().and_then(|s| s.get(&setting.id)).cloned();
        said.or_else(|| self.old_color(&setting.id))
            .filter(|v| setting.refuses(v).is_none())
            .unwrap_or_else(|| setting.default.clone())
    }

    pub fn units(&self) -> Units {
        let [length, scale, separate, angle] = [0, 1, 2, 3].map(|i| self.own_setting(&unit_settings()[i]));
        Units {
            length: length.text().unwrap_or("m").into(),
            scale: scale.number().unwrap_or(1.0),
            separate: separate == Value::Bool(true),
            angle: angle.text().unwrap_or("°").into(),
        }
    }

    pub fn set_own_setting(&mut self, id: &str, value: Value) {
        let mut all = self.settings().cloned().unwrap_or_default();
        all.set(id, value);
        self.set_top("settings", Value::Map(all));
    }
}
