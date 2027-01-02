// SPDX-License-Identifier: GPL-3.0-or-later
//! What a compositor gets in an EXR beside the picture: its light in parts that add up to it, and mattes. All under Blender's names, so that its
//! compositor and others find them.

use std::collections::BTreeMap;
use std::sync::Arc;

use orrastra_render::{Kinds, Shows};

/// What the numbers in [`orrastra_render::Given`] and [`Shows`] stand for.
#[derive(Default)]
pub struct Names {
    pub things: Vec<String>,
    pub materials: Vec<String>,
}

/// Of each pixel, or empty when it isn't wanted.
#[derive(Default)]
pub struct Passes {
    pub light: Vec<Kinds>,
    /// With `light` too: the colors of the surfaces come from it.
    pub shows: Vec<Shows>,
    pub mattes: bool,
    pub names: Arc<Names>,
}

/// The largest number of 16 bits.
const MOST: f32 = 65504.0;

/// One number for each pixel. 0 where nothing was rendered.
pub struct Channel {
    pub name: String,
    pub all: Vec<f32>,
    /// 16 bits are enough when the file is to be small.
    pub half: bool,
}

/// So many things of one kind are told apart in a pixel, two in each layer.
const DEEP: usize = 6;

impl Passes {
    pub fn channels(&self) -> Vec<Channel> {
        let mut to = vec![];
        if !self.light.is_empty() {
            self.lights(&mut to);
        }
        if self.mattes {
            self.matte(&mut to, OBJECT, &self.names.things, 0);
            self.matte(&mut to, MATERIAL, &self.names.materials, 1);
        }
        to
    }

    /// Blender's: the picture is (direct + indirect) * color for each way a surface gives light back, and what glows, what is
    /// behind everything, and the light of smoke.
    fn lights(&self, to: &mut Vec<Channel>) {
        type Light = fn(&Kinds) -> &[[f32; 3]; 2];
        type Color = fn(&Shows) -> &[f32; 3];
        let ways: [(&str, Light, Color); 3] = [
            ("Diff", |k| &k.scattered, |s| &s.scattered),
            ("Gloss", |k| &k.shining, |s| &s.shining),
            ("Trans", |k| &k.passed_on, |s| &s.passed_on),
        ];
        for (way, light, color) in ways {
            for (k, of) in ["R", "G", "B"].into_iter().enumerate() {
                let (mut direct, mut indirect, mut colors) = (vec![], vec![], vec![]);
                for (kinds, shows) in self.light.iter().zip(&self.shows) {
                    let [first, later] = light(kinds).map(|l| l[k]);
                    let mut c = color(shows)[k] / shows.samples.max(1) as f32;
                    if c < 1e-4 && first + later > 0.0 {
                        c = 1.0; // nothing is lost where a surface gives light that its color doesn't tell of
                    }
                    // no number of 16 bits is larger, and a glint is divided by little: then the color takes the rest
                    c = c.max(first.max(later) / MOST);
                    let by = |light: f32| if c > 0.0 { light / c } else { 0.0 };
                    direct.push(by(first));
                    indirect.push(by(later));
                    colors.push(c);
                }
                for (which, all) in [("Dir", direct), ("Ind", indirect), ("Col", colors)] {
                    let name = format!("ViewLayer.{way}{which}.{of}");
                    to.push(Channel { name, all, half: true });
                }
            }
        }
        for (k, of) in ["R", "G", "B"].into_iter().enumerate() {
            let one = |name, light: fn(&Kinds) -> &[f32; 3]| Channel {
                name: format!("ViewLayer.{name}.{of}"),
                all: self.light.iter().map(|l| light(l)[k]).collect(),
                half: true,
            };
            to.push(one("Emit", |l| &l.glowing));
            to.push(one("Env", |l| &l.around));
            to.push(one("VolumeDir", |l| &l.in_air[0]));
            to.push(one("VolumeInd", |l| &l.in_air[1]));
        }
    }

    /// As Cryptomatte has it: in each pixel the things with the most of it first, each by a number made of its name, and its share.
    fn matte(&self, to: &mut Vec<Channel>, layer: &str, names: &[String], which: usize) {
        let ids: Vec<f32> = names.iter().map(|name| id_of(name)).collect();
        let mut all = vec![Vec::new(); 2 * DEEP];
        for shows in &self.shows {
            let mut there: Vec<(f32, u32)> = vec![];
            for (whose, many) in shows.whose.iter().zip(shows.many).filter(|(_, many)| *many > 0) {
                let id = ids.get(whose[which] as usize).copied().unwrap_or(0.0);
                match there.iter_mut().find(|(of, _)| *of == id) {
                    Some((_, all)) => *all += many,
                    None => there.push((id, many)),
                }
            }
            there.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.total_cmp(&b.0)));
            for (i, pair) in all.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let (id, many) = there.get(i).copied().unwrap_or_default();
                pair[0].push(id);
                pair[1].push(many as f32 / shows.samples.max(1) as f32);
            }
        }
        for (i, all) in all.into_iter().enumerate() {
            to.push(Channel {
                name: format!("{layer}{:02}.{}", i / 4, ["r", "g", "b", "a"][i % 4]),
                all,
                half: false, // the numbers would be others
            });
        }
    }

    /// What else the file has to say for others to read the mattes.
    pub fn tells(&self) -> Vec<(String, String)> {
        if !self.mattes {
            return vec![];
        }
        let one = |(layer, names): (&str, &Vec<String>)| {
            let key = format!("{:08x}", murmur(layer.as_bytes()));
            let all: BTreeMap<&str, String> = (names.iter())
                .map(|name| (&**name, format!("{:08x}", id_of(name).to_bits())))
                .collect();
            let manifest = serde_json::to_string(&all).expect("names and numbers");
            [
                ("name", layer.to_owned()),
                ("hash", "MurmurHash3_32".into()),
                ("conversion", "uint32_to_float32".into()),
                ("manifest", manifest),
            ]
            .map(|(what, text)| (format!("cryptomatte/{}/{what}", &key[..7]), text))
        };
        let both = [(OBJECT, &self.names.things), (MATERIAL, &self.names.materials)];
        both.into_iter().flat_map(one).collect()
    }
}

const OBJECT: &str = "ViewLayer.CryptoObject";
const MATERIAL: &str = "ViewLayer.CryptoMaterial";

/// The number Cryptomatte gives a name. Never one that is none, as not every program keeps those.
fn id_of(name: &str) -> f32 {
    let bits = murmur(name.as_bytes());
    let steps = bits >> 23 & 255;
    f32::from_bits(if steps == 0 || steps == 255 {
        bits ^ 1 << 23
    } else {
        bits
    })
}

/// MurmurHash3 for 32 bits, by Austin Appleby, who gave it to everybody.
fn murmur(text: &[u8]) -> u32 {
    let mixed = |k: u32| k.wrapping_mul(0xcc9e_2d51).rotate_left(15).wrapping_mul(0x1b87_3593);
    let (pieces, left) = text.as_chunks::<4>();
    let mut h = pieces.iter().fold(0u32, |h, four| {
        let k = u32::from_le_bytes(*four);
        (h ^ mixed(k)).rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64)
    });
    h ^= mixed(left.iter().rev().fold(0, |k, byte| k << 8 | u32::from(*byte)));
    h ^= text.len() as u32;
    h = (h ^ h >> 16).wrapping_mul(0x85eb_ca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2_ae35);
    h ^ h >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sun in lacquer: as bright as the picture itself can hold, and its color is dark.
    #[test]
    fn a_glint_is_whole_in_numbers_of_16_bits() {
        let passes = Passes {
            light: vec![Kinds {
                shining: [[30_000.0; 3], [10.0; 3]],
                ..Kinds::default()
            }],
            shows: vec![Shows {
                shining: [0.04; 3],
                samples: 1,
                ..Shows::default()
            }],
            ..Passes::default()
        };
        let all = passes.channels();
        let of = |name: &str| {
            all.iter()
                .find(|c| c.name == format!("ViewLayer.Gloss{name}.R"))
                .unwrap()
                .all[0]
        };
        let [direct, indirect, color] = ["Dir", "Ind", "Col"].map(of);
        assert!(direct <= MOST && ((direct + indirect) * color - 30_010.0).abs() < 1.0);
    }

    /// Known answers of MurmurHash3 with seed 0. Compositors pick things by these numbers.
    #[test]
    fn names_have_the_numbers_others_give_them() {
        for (text, wants) in [
            ("", 0),
            ("hello", 0x248b_fa47),
            ("hello, world", 0x149b_bb7f),
            ("The quick brown fox jumps over the lazy dog", 0x2e4f_f723),
        ] {
            assert_eq!(murmur(text.as_bytes()), wants, "{text}");
        }
    }
}
