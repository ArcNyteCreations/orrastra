// SPDX-License-Identifier: GPL-3.0-or-later
//! What a surface is like, as data: the numbers of one of two models, and instructions that change them from place to place. A few fixed
//! programs read all of it (shaders/material.slang), so no material ever has to be compiled. [`crate::surface`] says what light does there.

use bytemuck::{Pod, Zeroable};
use orrastra_field::V3;

/// One material. Its look keeps the names, the units and the numbers of its own model, and is never turned into the other's.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub look: Look,
    /// Work out some of the look's numbers for each place. Made with [`Instructions`].
    pub instructions: Instructions,
    /// Shadow rays go through its holes. Off: its shadow is that of a solid thing.
    pub open_shadows: bool,
    /// The eye looks through it from behind. It is still there for all other light.
    pub hidden_back: bool,
    /// Shadow rays go through it from behind too.
    pub hidden_back_shadows: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Principled(Principled),
    OpenPbr(OpenPbr),
}

/// Blender's Principled BSDF, with its names, units and defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Principled {
    pub base_color: V3,
    pub metallic: f32,
    pub roughness: f32,
    pub ior: f32,
    pub alpha: f32,
    pub thin_wall: bool,
    pub diffuse_roughness: f32,
    pub subsurface_weight: f32,
    /// Only of a thin wall by now: the light that goes on behind it, from -1, none, to 1, all.
    pub subsurface_anisotropy: f32,
    /// 0.5 leaves the reflection as the IOR says.
    pub specular_ior_level: f32,
    pub specular_tint: V3,
    pub anisotropic: f32,
    /// 1 is a full turn.
    pub anisotropic_rotation: f32,
    pub transmission_weight: f32,
    pub coat_weight: f32,
    pub coat_roughness: f32,
    pub coat_ior: f32,
    pub coat_tint: V3,
    pub sheen_weight: f32,
    pub sheen_roughness: f32,
    pub sheen_tint: V3,
    pub emission_color: V3,
    /// 1 shows the color as it is.
    pub emission_strength: f32,
    /// In nanometers. 0: no film.
    pub thin_film_thickness: f32,
    pub thin_film_ior: f32,
}

impl Default for Principled {
    fn default() -> Principled {
        Principled {
            base_color: [0.8; 3],
            metallic: 0.0,
            roughness: 0.5,
            ior: 1.5,
            alpha: 1.0,
            thin_wall: false,
            diffuse_roughness: 0.0,
            subsurface_weight: 0.0,
            subsurface_anisotropy: 0.0,
            specular_ior_level: 0.5,
            specular_tint: [1.0; 3],
            anisotropic: 0.0,
            anisotropic_rotation: 0.0,
            transmission_weight: 0.0,
            coat_weight: 0.0,
            coat_roughness: 0.03,
            coat_ior: 1.5,
            coat_tint: [1.0; 3],
            sheen_weight: 0.0,
            sheen_roughness: 0.5,
            sheen_tint: [1.0; 3],
            emission_color: [1.0; 3],
            emission_strength: 0.0,
            thin_film_thickness: 0.0,
            thin_film_ior: 1.33,
        }
    }
}

/// OpenPBR Surface 1.1, with its names, units and defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenPbr {
    pub base_weight: f32,
    pub base_color: V3,
    pub base_metalness: f32,
    pub base_diffuse_roughness: f32,
    /// May go past 1, where there is no metal.
    pub specular_weight: f32,
    pub specular_color: V3,
    pub specular_roughness: f32,
    pub specular_roughness_anisotropy: f32,
    pub specular_ior: f32,
    pub transmission_weight: f32,
    pub transmission_color: V3,
    pub subsurface_weight: f32,
    pub subsurface_color: V3,
    /// See [`Principled::subsurface_anisotropy`].
    pub subsurface_scatter_anisotropy: f32,
    pub coat_weight: f32,
    pub coat_color: V3,
    pub coat_roughness: f32,
    pub coat_roughness_anisotropy: f32,
    pub coat_ior: f32,
    pub coat_darkening: f32,
    pub fuzz_weight: f32,
    pub fuzz_color: V3,
    pub fuzz_roughness: f32,
    pub thin_film_weight: f32,
    /// In micrometers.
    pub thin_film_thickness: f32,
    pub thin_film_ior: f32,
    /// In nits.
    pub emission_luminance: f32,
    pub emission_color: V3,
    pub geometry_opacity: f32,
    pub geometry_thin_walled: bool,
}

impl Default for OpenPbr {
    fn default() -> OpenPbr {
        OpenPbr {
            base_weight: 1.0,
            base_color: [0.8; 3],
            base_metalness: 0.0,
            base_diffuse_roughness: 0.0,
            specular_weight: 1.0,
            specular_color: [1.0; 3],
            specular_roughness: 0.3,
            specular_roughness_anisotropy: 0.0,
            specular_ior: 1.5,
            transmission_weight: 0.0,
            transmission_color: [1.0; 3],
            subsurface_weight: 0.0,
            subsurface_color: [0.8; 3],
            subsurface_scatter_anisotropy: 0.0,
            coat_weight: 0.0,
            coat_color: [1.0; 3],
            coat_roughness: 0.0,
            coat_roughness_anisotropy: 0.0,
            coat_ior: 1.6,
            coat_darkening: 1.0,
            fuzz_weight: 0.0,
            fuzz_color: [1.0; 3],
            fuzz_roughness: 0.5,
            thin_film_weight: 0.0,
            thin_film_thickness: 0.5,
            thin_film_ior: 1.4,
            emission_luminance: 0.0,
            emission_color: [1.0; 3],
            geometry_opacity: 1.0,
            geometry_thin_walled: false,
        }
    }
}

/// So many nits are 1 in a picture: OpenPBR's emission is told in them, all other light here is not.
pub const NITS: f32 = 1000.0;

impl Material {
    pub fn new(look: Look) -> Material {
        Material {
            look,
            instructions: Instructions::default(),
            open_shadows: true,
            hidden_back: false,
            hidden_back_shadows: false,
        }
    }

    /// Chalk: gives back so much of each color, the same to all sides.
    pub fn plain(color: V3) -> Material {
        Material::new(Look::Principled(Principled {
            base_color: color,
            specular_ior_level: 0.0,
            ..Default::default()
        }))
    }
}

/// A number of a look, by the place it has in the list the programs read, or one that instructions keep for themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(pub(crate) u8);

impl Slot {
    /// The second or the third of three.
    pub fn part(self, k: u8) -> Slot {
        Slot(self.0 + k)
    }
}

/// Both models fill the same list. Where one has a number the other lacks, the other puts what changes nothing.
macro_rules! slots {
    ($($(#[$about:meta])* $name:ident = $at:literal;)*) => {
        impl Slot { $($(#[$about])* pub const $name: Slot = Slot($at);)* }
    };
}

slots! {
    /// Three, one for each color.
    BASE_COLOR = 0;
    BASE_WEIGHT = 3;
    METALLIC = 4;
    DIFFUSE_ROUGHNESS = 5;
    ROUGHNESS = 6;
    IOR = 7;
    /// Of Principled the IOR level, of OpenPBR the specular weight.
    SPECULAR = 8;
    /// Three.
    SPECULAR_TINT = 9;
    ANISOTROPIC = 12;
    ANISOTROPIC_ROTATION = 13;
    TRANSMISSION = 14;
    /// Three, of OpenPBR.
    TRANSMISSION_COLOR = 15;
    SUBSURFACE = 18;
    /// Three, of OpenPBR.
    SUBSURFACE_COLOR = 19;
    SUBSURFACE_ANISOTROPY = 22;
    COAT = 23;
    /// Three.
    COAT_TINT = 24;
    COAT_ROUGHNESS = 27;
    COAT_ANISOTROPIC = 28;
    COAT_IOR = 29;
    COAT_DARKENING = 30;
    SHEEN = 31;
    /// Three.
    SHEEN_TINT = 32;
    SHEEN_ROUGHNESS = 35;
    THIN_FILM = 36;
    /// In nanometers.
    THIN_FILM_THICKNESS = 37;
    THIN_FILM_IOR = 38;
    /// Three. 1 is 1 in the picture.
    EMISSION = 39;
    ALPHA = 42;
    /// How steeply the surface rises over its smooth form, to each of its three axes: meters to a meter. A bump.
    SLOPE = 43;
    /// The same of the coat, which otherwise lies smooth over the bumps.
    COAT_SLOPE = 46;
    /// How much slopes too small to see differ, squared, to each axis. The programs make roughness of it.
    LOST = 49;
    /// Which way the surface is brushed, in its own space. None: around its z axis.
    TANGENT = 52;
}

pub(crate) const LOOK_SLOTS: usize = 55;
/// Of the look, constants and what instructions keep.
pub(crate) const SLOTS: usize = 256;
pub(crate) const INSTRUCTIONS_MOST: usize = 256;
pub(crate) const OCTAVES_MOST: usize = 8;

/// What one instruction does with the numbers in its slots a, b, c, d. One entry a line, the same as in shaders/values.slang.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Does {
    Copy = 0,
    Add = 1,
    Multiply = 2,
    Mix = 3,
    /// From 0 at b to 1 at c, gently.
    Smooth = 4,
    Least = 5,
    Most = 6,
    /// e to the power of a.
    Exp = 7,
    Power = 8,
    /// The place in the form's own space, in meters. Three.
    Place = 9,
    /// Perlin's noise at the three numbers from a on, b octaves, each c as strong as the one before.
    Noise = 10,
    /// The slopes of a relief of such noise, and those too small to see: added to the three from `into` on, and to the lost ones.
    Relief = 11,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Instruction {
    pub does: u8,
    pub into: u8,
    pub from: [u8; 6],
}

/// A list of instructions, as it is built: each call adds one and says where its answer is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instructions {
    pub(crate) list: Vec<Instruction>,
    /// What is in the slots after the look's before the first instruction.
    pub(crate) kept: Vec<f32>,
    /// Which of them never change: one that is asked for twice is kept once.
    constant: Vec<Slot>,
    /// The same for three in a row.
    threes: Vec<Slot>,
    /// It asked for more than the programs have room for.
    pub(crate) too_many: bool,
}

/// Noise as a relief or as a number: how long its waves are, how strong it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    /// Waves in a meter, along each axis of the form.
    pub scale: V3,
    /// Another one is another noise.
    pub offset: V3,
    pub octaves: u32,
    /// How strong each octave is against the one before, which has waves twice as long.
    pub roughness: f32,
}

impl Instructions {
    /// Room for so many numbers, with this in them.
    fn keep(&mut self, what: &[f32]) -> Slot {
        let at = LOOK_SLOTS + self.kept.len();
        if at + what.len() > SLOTS {
            self.too_many = true;
            return Slot(LOOK_SLOTS as u8);
        }
        self.kept.extend_from_slice(what);
        Slot(at as u8)
    }

    fn add(&mut self, does: Does, into: Slot, from: &[Slot]) -> Slot {
        if self.list.len() == INSTRUCTIONS_MOST {
            self.too_many = true;
            return into;
        }
        let mut all = [0; 6];
        for (to, slot) in all.iter_mut().zip(from) {
            *to = slot.0;
        }
        self.list.push(Instruction {
            does: does as u8,
            into: into.0,
            from: all,
        });
        into
    }

    fn one(&mut self, does: Does, from: &[Slot]) -> Slot {
        let into = self.keep(&[0.0]);
        self.add(does, into, from)
    }

    /// A number that stays as it is: nothing may be [`Instructions::set`] there.
    pub fn number(&mut self, x: f32) -> Slot {
        let same = |s: &&Slot| self.kept[s.0 as usize - LOOK_SLOTS].to_bits() == x.to_bits();
        if let Some(slot) = self.constant.iter().find(same) {
            return *slot;
        }
        let slot = self.keep(&[x]);
        if !self.too_many {
            self.constant.push(slot);
        }
        slot
    }

    fn three(&mut self, x: V3) -> Slot {
        let bits = |x: &[f32]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let same = |s: &&Slot| bits(&self.kept[s.0 as usize - LOOK_SLOTS..][..3]) == bits(&x);
        if let Some(slot) = self.threes.iter().find(same) {
            return *slot;
        }
        let slot = self.keep(&x);
        if !self.too_many {
            self.threes.push(slot);
        }
        slot
    }

    pub fn plus(&mut self, a: Slot, b: Slot) -> Slot {
        self.one(Does::Add, &[a, b])
    }

    pub fn times(&mut self, a: Slot, b: Slot) -> Slot {
        self.one(Does::Multiply, &[a, b])
    }

    pub fn mix(&mut self, a: Slot, b: Slot, share: Slot) -> Slot {
        self.one(Does::Mix, &[a, b, share])
    }

    pub fn smooth(&mut self, x: Slot, from: f32, to: f32) -> Slot {
        let (from, to) = (self.number(from), self.number(to));
        self.one(Does::Smooth, &[x, from, to])
    }

    pub fn least(&mut self, a: Slot, b: Slot) -> Slot {
        self.one(Does::Least, &[a, b])
    }

    pub fn most(&mut self, a: Slot, b: Slot) -> Slot {
        self.one(Does::Most, &[a, b])
    }

    pub fn exp(&mut self, a: Slot) -> Slot {
        self.one(Does::Exp, &[a])
    }

    pub fn power(&mut self, a: Slot, b: Slot) -> Slot {
        self.one(Does::Power, &[a, b])
    }

    /// The place on the thing, in meters along its own axes. Three.
    pub fn place(&mut self) -> Slot {
        let into = self.keep(&[0.0; 3]);
        self.add(Does::Place, into, &[])
    }

    fn told(&mut self, noise: &Noise) -> [Slot; 4] {
        [
            self.three(noise.scale),
            self.three(noise.offset),
            self.number(noise.octaves.min(OCTAVES_MOST as u32) as f32),
            self.number(noise.roughness),
        ]
    }

    /// About -1 to 1 at `place`.
    pub fn noise(&mut self, place: Slot, noise: &Noise) -> Slot {
        let [scale, offset, octaves, roughness] = self.told(noise);
        self.one(Does::Noise, &[place, scale, offset, octaves, roughness])
    }

    /// Gives the surface a relief of noise, so many meters high. What of it is too fine to see from where the eye is becomes roughness,
    /// so brushed steel seen from afar shines as steel does from afar.
    pub fn relief(&mut self, place: Slot, noise: &Noise, high: f32) {
        let [scale, offset, octaves, roughness] = self.told(noise);
        let high = self.number(high);
        self.add(
            Does::Relief,
            Slot::SLOPE,
            &[place, scale, offset, octaves, roughness, high],
        );
    }

    /// Puts an answer where the look has a number.
    pub fn set(&mut self, into: Slot, from: Slot) {
        self.add(Does::Copy, into, &[from]);
    }

    /// Puts so many answers, one after the other, where the look has a color or a way.
    pub fn set_three(&mut self, into: Slot, from: [Slot; 3]) {
        for (k, from) in from.into_iter().enumerate() {
            self.set(Slot(into.0 + k as u8), from);
        }
    }

    /// Only what these slots depend on, in the same order.
    fn only_for(&self, slots: &[Slot]) -> Vec<Instruction> {
        let mut wanted = [false; SLOTS];
        slots.iter().for_each(|s| wanted[s.0 as usize] = true);
        let mut kept = vec![];
        for i in self.list.iter().rev() {
            let (into, from): (&[u8], &[u8]) = match i.does {
                d if d == Does::Place as u8 => (&[0, 1, 2], &[]),
                d if d == Does::Noise as u8 => (&[0], &[0, 1, 2, 10, 11, 12, 20, 21, 22, 30, 40]),
                d if d == Does::Relief as u8 => continue, // it has no part in what is open
                _ => (&[0], &[0, 10, 20]),
            };
            let into = into.iter().map(|k| usize::from(i.into + k));
            if !into.clone().any(|at| wanted[at]) {
                continue;
            }
            into.for_each(|at| wanted[at] = false);
            for f in from {
                wanted[usize::from(i.from[usize::from(f / 10)] + f % 10)] = true;
            }
            kept.push(*i);
        }
        kept.reverse();
        kept
    }
}

/// Of a material, as the programs know them: shaders/material.slang.
pub(crate) mod flags {
    pub const OPEN_PBR: u32 = 1;
    pub const THIN: u32 = 2;
    pub const HIDDEN_BACK: u32 = 4;
    /// Light may go straight through: a shadow ray that meets it has to ask.
    pub const OPEN_SHADOWS: u32 = 8;
    pub const HIDDEN_BACK_SHADOWS: u32 = 16;
}

/// A material as the programs read it.
#[derive(Clone, Debug)]
pub(crate) struct Packed {
    pub values: Vec<f32>,
    pub instructions: Vec<Instruction>,
    /// Only what says how open it is.
    pub open: Vec<Instruction>,
    pub flags: u32,
}

impl Material {
    /// Why this material can't be drawn as it says, in words for a person. What is shown for it is [`Material::cannot`].
    pub fn wrong(&self) -> Option<String> {
        self.instructions.too_many.then(|| {
            format!(
                "This material is too big: at most {INSTRUCTIONS_MOST} steps and {} numbers fit. Take some nodes out",
                SLOTS - LOOK_SLOTS
            )
        })
    }

    /// What stands for a material that can't be drawn: pink, by its own light, so nobody takes it for a look.
    pub fn cannot() -> Material {
        Material::new(Look::Principled(Principled {
            base_color: [0.0; 3],
            specular_ior_level: 0.0,
            emission_color: [1.0, 0.0, 1.0],
            emission_strength: 1.0,
            ..Default::default()
        }))
    }

    pub(crate) fn packed(&self) -> Packed {
        if self.wrong().is_some() {
            return Material::cannot().packed();
        }
        let mut values = vec![0.0; LOOK_SLOTS];
        let mut put = |at: Slot, what: &[f32]| values[at.0 as usize..at.0 as usize + what.len()].copy_from_slice(what);
        let (model, thin) = match &self.look {
            Look::Principled(p) => {
                put(Slot::BASE_COLOR, &p.base_color);
                put(Slot::BASE_WEIGHT, &[1.0]);
                put(Slot::METALLIC, &[p.metallic]);
                put(Slot::DIFFUSE_ROUGHNESS, &[p.diffuse_roughness]);
                put(Slot::ROUGHNESS, &[p.roughness]);
                put(Slot::IOR, &[p.ior]);
                put(Slot::SPECULAR, &[p.specular_ior_level]);
                put(Slot::SPECULAR_TINT, &p.specular_tint);
                put(Slot::ANISOTROPIC, &[p.anisotropic]);
                put(Slot::ANISOTROPIC_ROTATION, &[p.anisotropic_rotation]);
                put(Slot::TRANSMISSION, &[p.transmission_weight]);
                put(Slot::SUBSURFACE, &[p.subsurface_weight]);
                put(Slot::SUBSURFACE_ANISOTROPY, &[p.subsurface_anisotropy]);
                put(Slot::COAT, &[p.coat_weight]);
                put(Slot::COAT_TINT, &p.coat_tint);
                put(Slot::COAT_ROUGHNESS, &[p.coat_roughness]);
                put(Slot::COAT_IOR, &[p.coat_ior]);
                put(Slot::SHEEN, &[p.sheen_weight]);
                put(Slot::SHEEN_TINT, &p.sheen_tint);
                put(Slot::SHEEN_ROUGHNESS, &[p.sheen_roughness]);
                put(Slot::THIN_FILM, &[1.0, p.thin_film_thickness, p.thin_film_ior]);
                put(Slot::EMISSION, &p.emission_color.map(|c| c * p.emission_strength));
                put(Slot::ALPHA, &[p.alpha]);
                (0, p.thin_wall)
            }
            Look::OpenPbr(p) => {
                put(Slot::BASE_COLOR, &p.base_color);
                put(Slot::BASE_WEIGHT, &[p.base_weight]);
                put(Slot::METALLIC, &[p.base_metalness]);
                put(Slot::DIFFUSE_ROUGHNESS, &[p.base_diffuse_roughness]);
                put(Slot::ROUGHNESS, &[p.specular_roughness]);
                put(Slot::IOR, &[p.specular_ior]);
                put(Slot::SPECULAR, &[p.specular_weight]);
                put(Slot::SPECULAR_TINT, &p.specular_color);
                put(Slot::ANISOTROPIC, &[p.specular_roughness_anisotropy]);
                put(Slot::TRANSMISSION, &[p.transmission_weight]);
                put(Slot::TRANSMISSION_COLOR, &p.transmission_color);
                put(Slot::SUBSURFACE, &[p.subsurface_weight]);
                put(Slot::SUBSURFACE_COLOR, &p.subsurface_color);
                put(Slot::SUBSURFACE_ANISOTROPY, &[p.subsurface_scatter_anisotropy]);
                put(Slot::COAT, &[p.coat_weight]);
                put(Slot::COAT_TINT, &p.coat_color);
                put(Slot::COAT_ROUGHNESS, &[p.coat_roughness]);
                put(Slot::COAT_ANISOTROPIC, &[p.coat_roughness_anisotropy]);
                put(Slot::COAT_IOR, &[p.coat_ior]);
                put(Slot::COAT_DARKENING, &[p.coat_darkening]);
                put(Slot::SHEEN, &[p.fuzz_weight]);
                put(Slot::SHEEN_TINT, &p.fuzz_color);
                put(Slot::SHEEN_ROUGHNESS, &[p.fuzz_roughness]);
                let film = [p.thin_film_weight, p.thin_film_thickness * 1000.0, p.thin_film_ior];
                put(Slot::THIN_FILM, &film);
                put(
                    Slot::EMISSION,
                    &p.emission_color.map(|c| c * p.emission_luminance / NITS),
                );
                put(Slot::ALPHA, &[p.geometry_opacity]);
                (flags::OPEN_PBR, p.geometry_thin_walled)
            }
        };
        let list = &self.instructions.list;
        let sets = |slot: Slot| list.iter().any(|i| i.into == slot.0);
        let value = |slot: Slot| values[slot.0 as usize];
        let clear = thin && (value(Slot::TRANSMISSION) > 0.0 || sets(Slot::TRANSMISSION));
        // anything but a sure 1 has to be looked at, a broken number as well
        let holes = value(Slot::ALPHA) < 1.0 || value(Slot::ALPHA).is_nan() || sets(Slot::ALPHA);
        let mut flags = model;
        let mut flag = |on: bool, which: u32| flags |= if on { which } else { 0 };
        flag(thin, flags::THIN);
        flag(self.hidden_back, flags::HIDDEN_BACK);
        flag((holes || clear) && self.open_shadows, flags::OPEN_SHADOWS);
        flag(self.hidden_back_shadows, flags::HIDDEN_BACK_SHADOWS);
        let open = if clear {
            list.clone()
        } else {
            self.instructions.only_for(&[Slot::ALPHA])
        };
        values.extend_from_slice(&self.instructions.kept);
        // a place that belongs to another list reads as 0, not as what the material before left there
        let named = list.iter().flat_map(|i| i.from).max().map_or(0, |k| k as usize + 1);
        values.resize(values.len().max(named), 0.0);
        Packed {
            values,
            instructions: list.clone(),
            open,
            flags,
        }
    }
}
