// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view through a camera shows besides the picture: its frame, guides to compose by, safe areas. They go with the
//! scene, which keeps only what differs from the usual, and never change a render.

use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use orrastra_scene::{Kind, Map, Range, Scene, Setting, Value};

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

/// How a scene wants its cameras' views.
pub struct Viewing(Map);

/// Left, top, right and bottom of the picture as 0 and 1.
pub type Part = [f64; 4];

impl Viewing {
    pub fn of(scene: &Scene) -> Viewing {
        Viewing(of(scene))
    }

    pub fn get(&self, id: &str) -> Option<&Value> {
        self.0.get(id)
    }

    pub fn number(&self, id: &str) -> f64 {
        self.get(id).and_then(Value::number).unwrap_or_default()
    }

    pub fn is(&self, id: &str) -> bool {
        self.get(id) == Some(&true.into())
    }

    /// The guides to compose by, each from its first point to its second. `aspect` is the picture's width over its height.
    pub fn guides(&self, aspect: f64) -> Vec<Part> {
        let mut all = vec![];
        let golden = (5f64.sqrt() - 1.0) / 2.0;
        for (id, at) in [
            ("thirds", &[1.0 / 3.0, 2.0 / 3.0][..]),
            ("centre", &[0.5]),
            ("golden", &[1.0 - golden, golden]),
        ] {
            for a in at.iter().filter(|_| self.is(id)) {
                all.extend([[*a, 0.0, *a, 1.0], [0.0, *a, 1.0, *a]]);
            }
        }
        let across = [0.0, 0.0, 1.0, 1.0];
        let turned = |[a, b, c, d]: Part| [a, 1.0 - b, c, 1.0 - d];
        if self.is("diagonals") {
            all.extend([across, turned(across)]);
        }
        // a diagonal, and from the other corners the lines that meet it at a right angle on the screen
        let far = 1.0 - 1.0 / (1.0 + aspect * aspect);
        let triangles = [across, [1.0, 0.0, far, far], [0.0, 1.0, 1.0 - far, 1.0 - far]];
        // a diagonal, and from the other corners lines to the long sides where a square on the short side ends
        let short = aspect.min(1.0 / aspect);
        let harmony = match aspect >= 1.0 {
            true => [across, [0.0, 1.0, short, 0.0], [1.0, 0.0, 1.0 - short, 1.0]],
            false => [across, [0.0, 1.0, 1.0, 1.0 - short], [1.0, 0.0, 0.0, short]],
        };
        for (a, b, lines) in [("golden_a", "golden_b", triangles), ("harmony_a", "harmony_b", harmony)] {
            all.extend(lines.iter().filter(|_| self.is(a)));
            all.extend(lines.iter().filter(|_| self.is(b)).map(|line| turned(*line)));
        }
        all
    }

    /// Where every screen is sure to show words and what happens. Margins are shares of half the picture, as Blender counts them.
    pub fn safe(&self) -> Vec<Part> {
        let mut all = vec![];
        for of in ["safe", "safe_centre"] {
            for what in ["title", "action"].iter().filter(|_| self.is("safe") && self.is(of)) {
                let [x, y] = ["x", "y"].map(|side| 0.5 * self.number(&format!("{of}_{what}_{side}")));
                all.push([x, y, 1.0 - x, 1.0 - y]);
            }
        }
        all
    }

    /// The second shape inside the picture.
    pub fn crop(&self, aspect: f64) -> Option<Part> {
        let ratio = match self.get("crop")?.text()?.as_ref() {
            "own" => self.number("crop_own"),
            name => SHAPES.iter().find(|s| s.0 == name)?.1,
        };
        let (w, h) = if ratio >= aspect {
            (1.0, aspect / ratio)
        } else {
            (ratio / aspect, 1.0)
        };
        let [x, y] = [0.5 * (1.0 - w), 0.5 * (1.0 - h) * (1.0 - self.number("crop_y"))];
        Some([x, y, x + w, y + h])
    }
}
