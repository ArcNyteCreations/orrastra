// SPDX-License-Identifier: GPL-3.0-or-later
//! What a camera's body, lens, focus and 3D pair say, and the angle it sees because of it.

use std::collections::HashMap;
use std::sync::LazyLock;

use anyhow::{Context, Result, ensure};
use orrastra_scene::{Kind, Map, Name, Setting, Value, kind};

/// The picture area of real cameras in mm, from their makers' data sheets and the SMPTE and ISO gates. "custom" has none.
const SENSORS: &[(&str, [f64; 2])] = &[
    ("65mm_5_perf", [52.63, 23.01]),
    ("academy_35", [21.95, 16.0]),
    ("alexa_35", [27.99, 19.22]),
    ("alexa_65", [54.12, 25.58]),
    ("alexa_mini_lf", [36.70, 25.54]),
    ("aps_c", [23.6, 15.7]),
    ("full_frame", [36.0, 24.0]),
    ("imax_15_70", [70.41, 52.63]),
    ("micro_four_thirds", [17.3, 13.0]),
    ("one_inch", [13.2, 8.8]),
    ("phone", [9.8, 7.3]),
    ("red_vv", [40.96, 21.60]),
    ("sony_venice", [36.2, 24.1]),
    ("super_16", [12.52, 7.41]),
    ("super_35", [24.89, 18.66]),
    ("super_8", [5.79, 4.01]),
    ("vistavision", [37.72, 24.92]),
];

/// What Camera Body says of where the camera is. The rest of it is the camera's own.
const WHERE: [&str; 5] = ["position", "aim", "target", "angles", "roll"];
/// What Depth of Field says of the lens. The rest of it says what it focuses on.
const BLUR: [&str; 7] = [
    "fstop",
    "focus",
    "blades",
    "blade_rotation",
    "blade_curvature",
    "blur_ratio",
    "bokeh",
];

/// Every setting that a lens can have, with what a plain camera has there.
static PLAIN: LazyLock<HashMap<&'static str, (&'static Setting, Value)>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    for of in ["camera_body", "camera_lens", "camera_focus", "camera_stereo"] {
        for setting in &kind(of).expect("a type of the old app").settings {
            let mine = match of {
                "camera_body" => !WHERE.contains(&&*setting.id),
                "camera_focus" => BLUR.contains(&&*setting.id),
                _ => true,
            };
            let plain = match &*setting.id {
                "fstop" => 0.0.into(), // a camera without Depth of Field has everything sharp
                "stereo" => "off".into(),
                _ => setting.default.clone(),
            };
            if mine {
                all.insert(&*setting.id, (setting, plain));
            }
        }
    }
    all
});

/// The settings of a lens that are not those of a plain camera.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lens(Map);

impl Lens {
    /// Whether a lens has a setting of this name.
    pub fn has(id: &str) -> bool {
        PLAIN.contains_key(id)
    }

    /// Puts all of these on, but what no lens has.
    pub fn of<'a>(all: impl IntoIterator<Item = (&'a Name, &'a Value)>) -> Lens {
        let mut lens = Lens::default();
        for (id, value) in all.into_iter().filter(|(id, _)| Lens::has(id)) {
            lens.set(id, value.clone());
        }
        lens
    }

    /// What differs from a plain camera.
    pub fn all(&self) -> &Map {
        &self.0
    }

    pub fn set(&mut self, id: &str, value: Value) {
        let plain = &PLAIN[id].1;
        let same = *plain == value || plain.number().is_some() && plain.number() == value.number();
        self.0.put(id, if same { Value::Null } else { value });
    }

    pub fn get(&self, id: &str) -> &Value {
        self.0.get(id).unwrap_or_else(|| &PLAIN[id].1)
    }

    pub fn number(&self, id: &str) -> f64 {
        self.get(id).number().unwrap_or_default()
    }

    pub fn word(&self, id: &str) -> &str {
        self.get(id).text().unwrap_or_default()
    }

    /// Between two frames: numbers go evenly from one to the other, all else stays till the next.
    pub fn between(&self, next: &Lens, share: f64) -> Lens {
        let mut now = self.clone();
        for (id, _) in self.0.iter().chain(next.0.iter()) {
            if matches!(PLAIN[&**id].0.kind, Kind::Number(range) if !range.whole) {
                let [a, b] = [self, next].map(|lens| lens.number(id));
                now.set(id, (a + (b - a) * share).into());
            }
        }
        now
    }

    /// Width and height in mm.
    pub fn sensor(&self) -> [f64; 2] {
        let real = SENSORS.iter().find(|(name, _)| *name == self.word("sensor"));
        real.map_or_else(|| ["sensor_width", "sensor_height"].map(|id| self.number(id)), |s| s.1)
    }

    /// The side of the sensor that the picture fills, in mm, and whether it lies along the picture's width.
    fn across(&self, aspect: f64) -> (f64, bool) {
        let [wide, high] = self.sensor();
        match self.word("sensor_fit") {
            "auto" => (wide, aspect >= 1.0), // as Blender: the width goes along the longer side
            "horizontal" => (wide, true),
            _ => (high, false),
        }
    }

    /// How long the lens is in mm, whichever way it is set.
    pub fn focal(&self, aspect: f64) -> f64 {
        match self.word("lens_unit") {
            "angle" => 0.5 * self.across(aspect).0 / (0.5 * self.number("angle")).to_radians().tan(),
            _ => self.number("focal"),
        }
    }

    /// The angle it sees across the side the sensor fits, in degrees, whichever way it is set.
    pub fn spread(&self, aspect: f64) -> f64 {
        let half = 0.5 * self.across(aspect).0 / self.focal(aspect);
        (2.0 * half.atan()).to_degrees()
    }

    /// From the bottom to the top of the picture, in degrees. `aspect` is its width over its height as seen. The distance it is
    /// focused at, in meters, matters only to a lens that breathes.
    pub fn angle(&self, aspect: f64, focus: Option<f64>) -> f64 {
        let (size, along) = self.across(aspect);
        let mut focal = self.focal(aspect);
        let breathing = self.number("breathing");
        if let Some(focus) = focus.filter(|f| breathing > 0.0 && *f > 0.0) {
            let far = (focus * 1000.0).max(2.0 * focal); // a simple lens moves away from the sensor to focus close
            focal *= 1.0 + breathing * focal / (far - focal);
        }
        let mut half = 0.5 * size / focal;
        if along {
            half *= self.number("squeeze") / aspect;
        }
        (2.0 * half.atan()).to_degrees().clamp(0.05, 175.0)
    }

    /// How long the lens has to be to see this angle from the bottom to the top.
    pub fn focal_for(&self, aspect: f64, angle: f64) -> f64 {
        let (size, along) = self.across(aspect);
        let mut half = (0.5 * angle).to_radians().tan();
        if along {
            half *= aspect / self.number("squeeze");
        }
        0.5 * size / half
    }
}

/// How open the shutter is over its time, from a text such as "0:0 0.5:1 1:0". Nothing for one that is open throughout.
pub fn shutter_curve(text: &str) -> Result<Vec<[f64; 2]>> {
    let mut all = vec![];
    for part in parts(text) {
        let pair = part.split_once(':').map(|(t, open)| [t.parse(), open.parse()]);
        let Some([Ok(time), Ok(open)]) = pair else {
            anyhow::bail!(
                "A shutter curve is written as pairs of time and how open it is, such as 0:0 0.5:1 1:0, not {part}"
            );
        };
        let fits = (0.0..=1.0).contains(&time) && (0.0..f64::INFINITY).contains(&open);
        ensure!(
            fits,
            "The times of a shutter curve go from 0 to 1, and how open it is from 0 up"
        );
        all.push([time, open]);
    }
    ensure!(all.len() != 1, "A shutter curve needs two points or more");
    ensure!(
        all.is_empty() || all.iter().any(|[_, open]| *open > 0.0),
        "This shutter curve never opens"
    );
    all.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    Ok(all)
}

/// The five numbers of a fisheye that is told as a polynomial. None when none are given.
pub fn fisheye_polynomial(text: &str) -> Result<Option<[f64; 5]>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let all: Result<Vec<f64>, _> = parts(text).map(str::parse).collect();
    let five = all.ok().and_then(|all| <[f64; 5]>::try_from(all).ok());
    let five = five.filter(|all| all.iter().all(|x| x.is_finite()));
    Ok(Some(five.context("A fisheye polynomial is five numbers, K0 to K4")?))
}

/// What a text lists, with spaces or commas between.
pub(super) fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
}
