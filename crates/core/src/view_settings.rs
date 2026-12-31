// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view through a camera shows besides the picture: its frame, guides to compose by, safe areas. They go with the
//! scene, which keeps only what differs from the usual, and never change a render.

use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use orrastra_scene::{Kind, Map, Range, Scene, Setting};

use crate::edit::checked;
use crate::near::meant;

/// Where the render settings have them.
pub(crate) const VIEWING: &str = "viewing";

/// A setting, and the heading it stands under.
pub struct ViewSetting {
    pub setting: Setting,
    pub part: &'static str,
}

/// The shapes a picture can be cut to, by their width over their height.
const SHAPES: [(&str, f64); 11] = [
    ("9:16", 9.0 / 16.0),
    ("4:5", 0.8),
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("1.43", 1.43),
    ("16:9", 16.0 / 9.0),
    ("1.85", 1.85),
    ("1.90", 1.9),
    ("2.20", 2.2),
    ("2.39", 2.39),
    ("2.76", 2.76),
];

/// All of them, in the order of the panel.
pub fn view_settings() -> &'static [ViewSetting] {
    &ALL
}

static ALL: LazyLock<Vec<ViewSetting>> = LazyLock::new(|| {
    const FRAME: &str = "Frame in View";
    const GUIDES: &str = "Composition Guides";
    const SAFE: &str = "Safe Areas";
    let one = |part, id: &str, name: &str, help: &str, kind, default| ViewSetting {
        part,
        setting: Setting {
            id: id.into(),
            name: name.into(),
            help: help.into(),
            unit: "".into(),
            kind,
            default,
        },
    };
    let share = |part, id, name, help, usual: f64, [min, max]: [f64; 2]| {
        let range = Range {
            min,
            max,
            usual: None,
            step: 0.01,
            decimals: 3,
            whole: false,
        };
        one(part, id, name, help, Kind::Number(range), usual.into())
    };
    let switch = |part, id, name, help, on: bool| one(part, id, name, help, Kind::Switch, on.into());
    let shapes = ["off"].into_iter().chain(SHAPES.iter().map(|s| s.0)).chain(["own"]);
    vec![
        share(
            FRAME,
            "fill",
            "Zoom",
            "How much of the view the camera's picture takes",
            0.88,
            [0.1, 4.0],
        ),
        share(FRAME, "offset_x", "Offset X", "", 0.0, [-4.0, 4.0]),
        share(FRAME, "offset_y", "Offset Y", "", 0.0, [-4.0, 4.0]),
        share(
            FRAME,
            "surround",
            "Passepartout",
            "Darkens what the picture leaves out; 1 hides it",
            0.5,
            [0.0, 1.0],
        ),
        switch(FRAME, "border", "Border", "", true),
        switch(FRAME, "say", "Frame Name", "", true),
        one(
            FRAME,
            "crop",
            "Action Crop",
            "A second shape inside the frame: keep the action in 2.39 while the picture is IMAX, or in 9:16 for phones",
            Kind::Choice(shapes.map(Into::into).collect()),
            "off".into(),
        ),
        share(
            FRAME,
            "crop_own",
            "Crop Aspect",
            "Width over height, for the crop \"own\"",
            2.0,
            [0.1, 10.0],
        ),
        share(
            FRAME,
            "crop_y",
            "Crop Offset Y",
            "-1 at the bottom, 1 at the top",
            0.0,
            [-1.0, 1.0],
        ),
        switch(GUIDES, "thirds", "Thirds", "", false),
        switch(GUIDES, "centre", "Center", "", false),
        switch(GUIDES, "diagonals", "Center Diagonal", "", false),
        switch(GUIDES, "golden", "Golden Ratio", "", false),
        switch(GUIDES, "golden_a", "Golden Triangle A", "", false),
        switch(GUIDES, "golden_b", "Golden Triangle B", "", false),
        switch(GUIDES, "harmony_a", "Harmonious Triangle A", "", false),
        switch(GUIDES, "harmony_b", "Harmonious Triangle B", "", false),
        share(GUIDES, "guide_strength", "Opacity", "", 0.5, [0.0, 1.0]),
        switch(
            SAFE,
            "safe",
            "Safe Areas",
            "Where old and new screens are sure to show text and action",
            false,
        ),
        share(
            SAFE,
            "safe_title_x",
            "Title Safe Margins X",
            "Share of the half picture left free",
            0.1,
            [0.0, 1.0],
        ),
        share(SAFE, "safe_title_y", "Title Safe Margins Y", "", 0.05, [0.0, 1.0]),
        share(SAFE, "safe_action_x", "Action Safe Margins X", "", 0.035, [0.0, 1.0]),
        share(SAFE, "safe_action_y", "Action Safe Margins Y", "", 0.035, [0.0, 1.0]),
        switch(
            SAFE,
            "safe_centre",
            "Center-Cut Safe Areas",
            "The same for the 4:3 middle of a wide picture",
            false,
        ),
        share(SAFE, "safe_centre_title_x", "Center Title X", "", 0.175, [0.0, 1.0]),
        share(SAFE, "safe_centre_title_y", "Center Title Y", "", 0.05, [0.0, 1.0]),
        share(SAFE, "safe_centre_action_x", "Center Action X", "", 0.15, [0.0, 1.0]),
        share(SAFE, "safe_centre_action_y", "Center Action Y", "", 0.05, [0.0, 1.0]),
    ]
});

fn kept(scene: &Scene) -> Option<&Map> {
    scene.top("render")?.map()?.map(VIEWING)
}

/// Each of them as this scene has it. What an old scene says about something that is still to come is among them.
pub(crate) fn of(scene: &Scene) -> Map {
    let usual = view_settings()
        .iter()
        .map(|s| (s.setting.id.clone(), s.setting.default.clone()));
    let mut all: Map = usual.collect();
    for (id, value) in kept(scene).into_iter().flat_map(Map::iter) {
        all.set(id, value.clone());
    }
    all
}

/// What the scene keeps once these are changed: only what is not as usual.
pub(crate) fn with(scene: &Scene, new: &Map) -> Result<Map> {
    let mut all = kept(scene).cloned().unwrap_or_default();
    for (id, value) in new.iter() {
        let known = view_settings().iter().find(|s| s.setting.id == *id);
        let known = known.ok_or_else(|| {
            let have = view_settings().iter().map(|s| &*s.setting.id);
            anyhow!("There is no view setting {id}{}", meant(id, have))
        })?;
        let value = checked(&known.setting, value.clone())?;
        if value == known.setting.default {
            all.take(id);
        } else {
            all.set(id, value);
        }
    }
    Ok(all)
}
