// SPDX-License-Identifier: GPL-3.0-or-later
//! How a scene wants its light shown: the settings of its color management.

use std::sync::LazyLock;

use orrastra_color::{Grade, looks, view, views};

use crate::{Kind, Name, Range, Scene, Setting, Value};

/// The settings, kept beside the units under "settings" in the file. A scene that says nothing means their defaults, so those never change:
/// when new scenes are to begin with another view, it is written into them.
pub fn color_settings() -> &'static [Setting] {
    static ALL: LazyLock<Vec<Setting>> = LazyLock::new(|| {
        let one = |id: &str, name: &str, help: &str, unit: &str, kind, default| Setting {
            id: id.into(),
            name: name.into(),
            help: help.into(),
            unit: unit.into(),
            kind,
            default,
        };
        let number = |min, max, usual, step, decimals| {
            Kind::Number(Range {
                min,
                max,
                usual,
                step,
                decimals,
                whole: false,
            })
        };
        let about = views().iter().map(|v| format!("{}: {}", v.name, v.help));
        let about: Vec<String> = ["How light becomes the colors of a screen".into()]
            .into_iter()
            .chain(about)
            .collect();
        vec![
            one(
                "view_transform",
                "View Transform",
                &about.join("\n"),
                "",
                Kind::Choice(views().iter().map(|v| v.name.into()).collect()),
                views()[0].name.into(),
            ),
            one(
                "look",
                "Look",
                "More or less contrast and color, before the view transform",
                "",
                Kind::Choice(looks().iter().map(|l| l.name.into()).collect()),
                looks()[0].name.into(),
            ),
            one(
                "exposure",
                "Exposure",
                "In stops: 1 is twice as bright. Layers and EXR files keep the light as it is",
                "",
                number(-32.0, 32.0, Some([-10.0, 10.0]), 0.1, 3),
                0.0.into(),
            ),
            one(
                "gamma",
                "Gamma",
                "Brightens or darkens what lies between black and white, after the view transform",
                "",
                number(0.01, 5.0, Some([0.5, 2.0]), 0.05, 3),
                1.0.into(),
            ),
            one(
                "white_balance",
                "White Balance",
                "Makes light of the temperature below look white",
                "",
                Kind::Switch,
                false.into(),
            ),
            one(
                "temperature",
                "Temperature",
                "The light that should look white, in kelvin: 3200 for bulbs, 6500 for daylight",
                "K",
                number(1000.0, 40000.0, Some([2500.0, 12000.0]), 50.0, 0),
                6500.0.into(),
            ),
            one(
                "tint",
                "Tint",
                "Takes out green above 0, magenta below",
                "",
                number(-500.0, 500.0, Some([-100.0, 100.0]), 1.0, 1),
                10.0.into(),
            ),
            one(
                "dither",
                "Dither",
                "Fine grain that hides the steps of dark and even colors in 8 bits. 0 is none",
                "",
                number(0.0, 2.0, None, 0.1, 2),
                1.0.into(),
            ),
        ]
    });
    &ALL
}

impl Scene {
    /// What a scene of the old app says of its colors, in the words of [`color_settings`].
    pub(crate) fn old_color(&self, id: &str) -> Option<Value> {
        let render = self.top("render")?.map()?;
        match id {
            "view_transform" => Some(render.get("view").cloned().unwrap_or("AgX".into())),
            "look" => {
                let old = render.map("options")?.text("look")?;
                let new = looks().iter().find(|l| l.name.eq_ignore_ascii_case(old));
                let gray = (**old == *"greyscale").then_some("Grayscale");
                new.map(|l| l.name).or(gray).map(Value::from)
            }
            "gamma" | "white_balance" | "temperature" | "tint" => render.map("options")?.get(id).cloned(),
            _ => None,
        }
    }

    pub fn grade(&self) -> Grade {
        let get = |id: &str| {
            let setting = color_settings().iter().find(|s| *s.id == *id);
            setting.map_or(Value::Null, |s| self.own_setting(s))
        };
        let number = |id| get(id).number().unwrap_or(0.0) as f32;
        let usual = Grade::default();
        let look = get("look");
        Grade {
            view: get("view_transform").text().and_then(view).unwrap_or(usual.view),
            look: looks()
                .iter()
                .find(|l| look.text() == Some(l.name))
                .unwrap_or(usual.look),
            exposure: number("exposure"),
            gamma: number("gamma"),
            white: (get("white_balance") == Value::Bool(true)).then(|| [number("temperature"), number("tint")]),
            dither: number("dither"),
        }
    }

    /// The view the scene names, where this Orrastra doesn't have it. A newer one saved it.
    pub fn unknown_view(&self) -> Option<Name> {
        let said = self.top("settings")?.map()?.text("view_transform")?;
        view(said).is_none().then(|| said.clone())
    }
}
