// SPDX-License-Identifier: GPL-3.0-or-later
//! The ways light can be shown, by name. A scene keeps the name, so what is behind one never changes: an improved view goes in beside it
//! as "Orrastra 2", and `tests/colors.rs` holds every one to its numbers.

use crate::table::{Table, aces};
use crate::{decoded, encoded, luminance};

/// What Blender calls a view transform.
#[derive(Debug)]
pub struct View {
    pub name: &'static str,
    pub help: &'static str,
    pub(crate) how: How,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum How {
    /// The numbers themselves.
    Raw,
    /// The curve every screen expects, and nothing else.
    Plain,
    /// Light to a color as the screen takes it, by how much brighter than white the screen goes.
    By(fn([f32; 3], f32) -> [f32; 3]),
}

impl PartialEq for View {
    fn eq(&self, other: &View) -> bool {
        self.name == other.name
    }
}

/// All of them. The first is what a scene means that names none.
pub fn views() -> &'static [View] {
    const ALL: &[View] = &[
        View {
            name: "Standard",
            help: "Colors as they are. What is brighter than white is cut off",
            how: How::Plain,
        },
        View {
            name: "Orrastra",
            help: "Colors as they are up to half of white. Brighter light gets closer to white and never quite there",
            how: How::By(ours),
        },
        View {
            name: "AgX",
            help: "Like film: soft contrast, and bright colors go pale. Takes color out of skin",
            how: How::By(agx),
        },
        View {
            name: "ACES 2.0",
            help: "The film industry's: strong contrast",
            how: How::By(aces),
        },
        View {
            name: "Khronos PBR Neutral",
            help: "For pictures of products: colors nearly as they are, with a short roll-off",
            how: How::By(neutral),
        },
        View {
            name: "Raw",
            help: "The numbers themselves, for data and for looking at a channel. Too dark for pictures",
            how: How::Raw,
        },
    ];
    ALL
}

pub fn view(name: &str) -> Option<&'static View> {
    views().iter().find(|v| v.name == name)
}

/// A change to the light before the view, about middle gray.
#[derive(Debug)]
pub struct Look {
    pub name: &'static str,
    /// The power of the light, and how colorful it is.
    pub(crate) contrast: f32,
    pub(crate) colorful: f32,
}

impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        self.name == other.name
    }
}

/// The old app's looks, with its numbers.
pub fn looks() -> &'static [Look] {
    const fn look(name: &'static str, contrast: f32, colorful: f32) -> Look {
        Look {
            name,
            contrast,
            colorful,
        }
    }
    const ALL: &[Look] = &[
        look("None", 1.0, 1.0),
        look("Very Low Contrast", 0.75, 1.0),
        look("Low Contrast", 0.85, 1.0),
        look("Medium Low Contrast", 0.93, 1.0),
        look("Medium High Contrast", 1.08, 1.0),
        look("High Contrast", 1.18, 1.0),
        look("Very High Contrast", 1.32, 1.0),
        look("Punchy", 1.12, 1.18),
        look("Grayscale", 1.0, 0.0),
    ];
    ALL
}

impl Look {
    pub(crate) fn of(&self, c: [f32; 3]) -> [f32; 3] {
        const GRAY: f32 = 0.18;
        let c = match self.contrast {
            1.0 => c,
            p => c.map(|x| GRAY * (x / GRAY).powf(p)),
        };
        let gray = luminance(c);
        match self.colorful {
            1.0 => c,
            s => c.map(|x| (gray + (x - gray) * s).max(0.0)),
        }
    }
}

/// How the view shows light that is not negative, without a table.
pub(crate) fn exact(view: &View, look: &Look, light: [f32; 3], peak: f32) -> [f32; 3] {
    let light = look.of(light);
    match view.how {
        How::Raw => light,
        How::Plain => light.map(encoded),
        How::By(shows) => shows(light, peak),
    }
}

/// Our own. Ordinary light stays as it is; above [`KNEE`] the brightest of the three channels bends toward the screen's peak and takes the
/// other two along, so no color turns into another. What was bent far goes toward white, by the eye's own measure (Oklab): in the
/// numbers of a screen blue would turn purple on the way.
fn ours(light: [f32; 3], peak: f32) -> [f32; 3] {
    const KNEE: f32 = 0.5;
    /// How soon bright light goes pale.
    const PALE: f32 = 0.15;
    let most = light[0].max(light[1]).max(light[2]);
    if most <= KNEE {
        return light.map(encoded);
    }
    let room = peak - KNEE;
    let new = peak - room * room / (most + room - KNEE);
    let color = light.map(|x| x * new / most);
    let pale = 1.0 - 1.0 / (PALE * (most - new) + 1.0);
    let [l, a, b] = oklab(color);
    let keep = 1.0 - pale;
    let mixed = from_oklab([l * keep + new.cbrt() * pale, a * keep, b * keep]).map(|x| x.max(0.0));
    // the way there can lead a little out of what a screen shows
    let top = mixed[0].max(mixed[1]).max(mixed[2]);
    mixed.map(|x| encoded(x * new / top))
}

/// Björn Ottosson's (public domain).
fn oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let cube = |x: f32| x * x * x;
    let (l, m, s) = (
        cube(l + 0.396_337_78 * a + 0.215_803_76 * b),
        cube(l - 0.105_561_346 * a - 0.063_854_17 * b),
        cube(l - 0.089_484_18 * a - 1.291_485_5 * b),
    );
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// AgX is Troy Sobotka's; this is Benjamin Wrensch's short form of it (MIT), number for number as the old app had it.
fn agx(light: [f32; 3], _: f32) -> [f32; 3] {
    const IN: [[f32; 3]; 3] = [
        [0.842_479_06, 0.078_433_6, 0.079_223_745],
        [0.042_328_242, 0.878_468_64, 0.079_166_13],
        [0.042_375_655, 0.078_433_6, 0.879_142_97],
    ];
    const OUT: [[f32; 3]; 3] = [
        [1.196_879, -0.098_020_88, -0.099_029_744],
        [-0.052_896_85, 1.151_903_1, -0.098_961_18],
        [-0.052_971_636, -0.098_043_45, 1.151_073_7],
    ];
    const LOW: f32 = -12.473_93;
    const HIGH: f32 = 4.026_069;
    let curve = |x: f32| {
        let x = ((x.max(1e-10).log2() - LOW) / (HIGH - LOW)).clamp(0.0, 1.0);
        let (x2, x4) = (x * x, x * x * x * x);
        15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.002_32
    };
    let bent = crate::times(&IN, light).map(curve);
    crate::times(&OUT, bent).map(|x| encoded(x.max(0.0).powf(2.2).min(1.0)))
}

/// Khronos' PBR Neutral (Apache-2.0), number for number.
fn neutral(light: [f32; 3], _: f32) -> [f32; 3] {
    const FROM: f32 = 0.8 - 0.04;
    const PALE: f32 = 0.15;
    let low = light[0].min(light[1]).min(light[2]);
    let off = if low < 0.08 { low - 6.25 * low * low } else { 0.04 };
    let color = light.map(|x| x - off);
    let most = color[0].max(color[1]).max(color[2]);
    if most < FROM {
        return color.map(encoded);
    }
    let room = 1.0 - FROM;
    let new = 1.0 - room * room / (most + room - FROM);
    let pale = 1.0 - 1.0 / (PALE * (most - new) + 1.0);
    color.map(|x| encoded(x * new / most * (1.0 - pale) + new * pale))
}

/// For [`crate::Colors`]: what a table is made for, or that none is needed.
pub(crate) fn table_for(view: &'static View, look: &'static Look, peak: f32) -> Option<Table> {
    let plain = matches!(view.how, How::Raw | How::Plain) && look == &looks()[0];
    (!plain).then(|| Table::of(|light| exact(view, look, light, peak)))
}

pub(crate) fn to_p3(c: [f32; 3]) -> [f32; 3] {
    const P3: [[f32; 3]; 3] = [
        [0.822_461_97, 0.177_538_04, 0.0],
        [0.033_194_2, 0.966_805_8, 0.0],
        [0.017_082_63, 0.072_397_44, 0.910_519_9],
    ];
    crate::times(&P3, c.map(decoded)).map(encoded)
}
