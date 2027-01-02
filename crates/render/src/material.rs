// SPDX-License-Identifier: GPL-3.0-or-later
//! What a surface is like, as data: the numbers of one of two models, and formulas that change them from place to place. A few fixed
//! programs read all of it (shaders/material.slang), so no material ever has to be compiled. [`crate::surface`] says what light does there.

mod formulas;

use std::collections::BTreeSet;
use std::sync::Arc;

use orrastra_field::V3;
use orrastra_geometry::{Formula, ValueKind};

pub(crate) use formulas::Beside;
pub use formulas::KNOWN;
pub(crate) use formulas::at_a_surface;
use formulas::{Constants, words};

/// One material. Its look keeps the names, the units and the numbers of its own model, and is never turned into the other's.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub look: Look,
    /// These numbers of the look are worked out for each place: see [`Material::set`]. What a formula can read there is in [`KNOWN`].
    pub given: Vec<(Slot, Formula)>,
    pub reliefs: Vec<Relief>,
    pub lobe: Lobe,
    /// Where this is there, the material is made of others, and its own look, numbers and reliefs count for nothing.
    pub mixture: Option<Mixture>,
    /// Shadow rays go through its holes. Off: its shadow is that of a solid thing.
    pub open_shadows: bool,
    /// The eye looks through it from behind. It is still there for all other light.
    pub hidden_back: bool,
    /// Shadow rays go through it from behind too.
    pub hidden_back_shadows: bool,
    /// Light comes up on its bumps as it is, though the edge between light and shade is hard then.
    pub bumps_as_they_are: bool,
    /// What has the same number counts as one thing where lines are drawn around things by that ([`orrastra_geometry::Rays::Line`]).
    pub group: u32,
    /// Where clear things reach into each other, only the one with the most counts. Of those with as much it is the denser one.
    pub priority: i32,
    /// Of what is clear and has an inside.
    pub glass_shadow: GlassShadow,
}

/// What a clear thing does to the light of lamps that comes to others through it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassShadow {
    /// As in the world: it is bent, and gathers in bright patterns.
    #[default]
    Caustic,
    /// It goes straight on and takes on the color: an even, tinted shadow without grain.
    Straight,
    /// None comes through.
    Dark,
}

/// Which way of answering light a look is kept to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lobe {
    #[default]
    All,
    /// Clear, and all light goes through: Blender's Refraction.
    Refraction,
    /// What is scattered comes in steps, as in a drawing. How rough it is says how wide the lit part is, and how rough the coat is how soft
    /// its edge.
    Toon,
    /// The same around the way that a mirror would send it.
    ToonShine,
    /// A hair after Chiang 2016: Blender's Principled Hair. Of the look only these count, under other names. The base color is how much light dies
    /// away in it, for each of its radii, with no end to it. Roughness is that along the hair, and that of the coat the one around it; the coat
    /// takes roughness from what comes off the skin. The turn of the brushing is the angle of its scales. The tangent is which way it goes,
    /// where its strand doesn't say that.
    HairChiang,
    /// The same after Huang 2022, with one roughness. The specular tint is how much of each part there is: off it, through it, and back from
    /// its far side. The sheen's roughness is how flat it is, and the normal which way its wide side faces.
    HairHuang,
    /// What comes off the skin of Blender's older Hair BSDF, and what goes through. Two roughnesses and the scales as above, and no other number.
    HairReflection,
    HairTransmission,
}

impl Lobe {
    /// As `Fiber.kind` in shaders/hair.slang. 0: no hair.
    fn hair(self) -> u32 {
        match self {
            Lobe::HairChiang => 1,
            Lobe::HairHuang => 2,
            Lobe::HairReflection => 3,
            Lobe::HairTransmission => 4,
            Lobe::All | Lobe::Refraction | Lobe::Toon | Lobe::ToonShine => 0,
        }
    }
}

/// Several materials in one place. At each hit one of them answers, as often as it brings light, so all together come out right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mixture {
    pub parts: Vec<Mixed>,
    /// Light that goes straight on, by color. Nothing of it is taken from the parts.
    pub open: Option<Formula>,
    /// By what the way of that light changes: a vector in the world, beside a way of length 1. Shadows go straight on all the same.
    pub bend: Option<Formula>,
    /// Light the surface gives by itself, by color.
    pub glow: Option<Formula>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mixed {
    /// How much of it there is, one number or one for each color.
    pub much: Formula,
    /// Not a mixture itself. What it says of its back and its shadows counts for nothing.
    pub of: Material,
}

impl Mixture {
    /// As in the old app. The nodes know it too: `nodes::Shader::PARTS_MOST`.
    pub const PARTS_MOST: usize = 24;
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
    /// How far light of each color goes under the surface, on the mean, before it is scattered: this times the scale, which is in meters.
    pub subsurface_radius: V3,
    pub subsurface_scale: f32,
    /// Where the light under the surface goes when it is scattered: 1 on ahead, 0 to all sides, -1 back. Of a thin wall how much goes on
    /// behind it, from -1, none, to 1, all.
    pub subsurface_anisotropy: f32,
    /// 0.5 leaves the reflection as the IOR says.
    pub specular_ior_level: f32,
    pub specular_tint: V3,
    pub anisotropic: f32,
    /// 1 is a full turn.
    pub anisotropic_rotation: f32,
    pub transmission_weight: f32,
    /// How many meters it takes until what is white has the color of it. 0: light takes the color on at the surface, however thick it is.
    pub transmission_depth: f32,
    /// How much of the light is scattered on that way, by color: tea, milk glass, ice with air in it. Counts only with a depth.
    pub transmission_scatter: V3,
    /// Where that goes: 1 on ahead, 0 to all sides, -1 back.
    pub transmission_scatter_anisotropy: f32,
    /// How much of what `transmission_dispersion_abbe_number` says is there: 0 bends all colors alike.
    pub transmission_dispersion_scale: f32,
    /// How little it splits light into its colors: water has 56, window glass 59, flint glass 36, diamond 55.
    pub transmission_dispersion_abbe_number: f32,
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
            subsurface_radius: [1.0, 0.2, 0.1],
            subsurface_scale: 0.05,
            subsurface_anisotropy: 0.0,
            specular_ior_level: 0.5,
            specular_tint: [1.0; 3],
            anisotropic: 0.0,
            anisotropic_rotation: 0.0,
            transmission_weight: 0.0,
            transmission_depth: 0.0,
            transmission_scatter: [0.0; 3],
            transmission_scatter_anisotropy: 0.0,
            transmission_dispersion_scale: 0.0,
            transmission_dispersion_abbe_number: 20.0,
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
    /// See [`Principled::transmission_depth`].
    pub transmission_depth: f32,
    /// See [`Principled::transmission_scatter`].
    pub transmission_scatter: V3,
    /// See [`Principled::transmission_scatter_anisotropy`].
    pub transmission_scatter_anisotropy: f32,
    /// See [`Principled::transmission_dispersion_scale`].
    pub transmission_dispersion_scale: f32,
    /// See [`Principled::transmission_dispersion_abbe_number`].
    pub transmission_dispersion_abbe_number: f32,
    pub subsurface_weight: f32,
    pub subsurface_color: V3,
    /// In meters, how far light goes under the surface before it is scattered; and how much of that each color gets.
    pub subsurface_radius: f32,
    pub subsurface_radius_scale: V3,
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
            transmission_depth: 0.0,
            transmission_scatter: [0.0; 3],
            transmission_scatter_anisotropy: 0.0,
            transmission_dispersion_scale: 0.0,
            transmission_dispersion_abbe_number: 20.0,
            subsurface_weight: 0.0,
            subsurface_color: [0.8; 3],
            subsurface_radius: 1.0,
            subsurface_radius_scale: [1.0, 0.5, 0.25],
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
            given: vec![],
            reliefs: vec![],
            lobe: Lobe::All,
            mixture: None,
            open_shadows: true,
            hidden_back: false,
            hidden_back_shadows: false,
            bumps_as_they_are: false,
            group: 0,
            priority: 0,
            glass_shadow: GlassShadow::Caustic,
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

/// What a form says at its corners: see [`crate::Form::with_columns`].
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Column {
    pub name: Arc<str>,
    /// How many numbers it has at each corner, 4 at most. They come in threes.
    pub size: usize,
    /// A way along the surface: it turns with the thing.
    pub is_way: bool,
}

impl Column {
    pub fn threes(&self) -> usize {
        self.size.div_ceil(3)
    }
}

/// Noise as a real relief of the surface. What of it is too fine to see from where the eye is becomes roughness, so brushed steel seen from
/// afar shines as steel does from afar.
#[derive(Clone, Debug, PartialEq)]
pub struct Relief {
    /// Where the noise is read, along the axes of the form: "sh_own", or something made of it that is as long.
    pub place: Formula,
    /// Waves in a meter, along each axis.
    pub scale: V3,
    /// Another one is another noise.
    pub offset: V3,
    /// 8 at most.
    pub octaves: u32,
    /// How strong each octave is against the one before, which has waves twice as long.
    pub roughness: f32,
    /// In meters.
    pub high: f32,
}

/// A number of a look, by the place it has in the list the programs read.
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
    /// Which way the surface is brushed, in the world. None: around the z axis of its form.
    TANGENT = 52;
    /// Which way it faces, in the world and on the side of the eye. None: as its shape does. A slope comes on top.
    NORMAL = 55;
    /// The same of the coat.
    COAT_NORMAL = 58;
    /// Three: how far light goes under the surface, times the scale in meters.
    SUBSURFACE_RADIUS = 61;
    SUBSURFACE_SCALE = 64;
}

pub(crate) const LOOK_SLOTS: usize = 81;
/// What the formulas of a mixture give instead: three numbers for each part from 0 on, and these.
pub(crate) const MIXED_GLOW: Slot = Slot(72);
pub(crate) const MIXED_OPEN: Slot = Slot(75);
pub(crate) const MIXED_BEND: Slot = Slot(78);

/// Of a material, as the programs know them: shaders/material.slang.
pub(crate) mod flags {
    pub const OPEN_PBR: u32 = 1;
    pub const THIN: u32 = 2;
    pub const HIDDEN_BACK: u32 = 4;
    /// Light may go straight through: a shadow ray that meets it has to ask.
    pub const OPEN_SHADOWS: u32 = 8;
    pub const HIDDEN_BACK_SHADOWS: u32 = 16;
    pub const MIXED: u32 = 32;
    pub const TOON: u32 = 64;
    pub const TOON_SHINE: u32 = 128;
    pub const NO_REFLECTION: u32 = 256;
    pub const BUMPS_AS_THEY_ARE: u32 = 1024;
    /// Clear, and light goes straight through to what is behind: a shadow ray that meets it has to ask.
    pub const STRAIGHT_SHADOWS: u32 = 4096;
    /// Clear, and its color comes with the way through it: none of it is in the surface.
    pub const DEEP_COLOR: u32 = 2048;
    /// From here on three bits: which kind of hair it is.
    pub const HAIR_AT: u32 = 13;
    /// Thin, and light goes through. Only for whoever mixes it.
    pub const CLEAR: u32 = 512;
}

/// A material as the programs read it.
#[derive(Clone, Debug)]
pub(crate) struct Packed {
    /// The look's numbers, and what the formulas name.
    pub values: Vec<f32>,
    pub words: Vec<u32>,
    /// Only what says how open it is.
    pub open: Vec<u32>,
    pub beside: Vec<Beside>,
    pub flags: u32,
    /// Of a mixture.
    pub parts: Vec<Packed>,
    pub cost: u64,
    pub group: u32,
    /// Whether its formulas send rays themselves.
    pub sends: bool,
}

impl Material {
    /// Has a number of the look worked out for each place, or the three of a color or a way.
    pub fn set(&mut self, slot: Slot, f: impl Into<Formula>) {
        let f = f.into();
        let parts = (0..f.size() as u8).map(|k| (slot.part(k), f.pick(k.into())));
        self.given.extend(parts);
    }

    /// Why this material can't be drawn as it says, in words for a person. What is shown for it is [`Material::cannot`].
    pub fn wrong(&self) -> Option<String> {
        self.worded().err()
    }

    /// All its formulas.
    fn formulas(&mut self) -> Vec<&mut Formula> {
        let mut all: Vec<&mut Formula> = self.given.iter_mut().map(|(_, f)| f).collect();
        if let Some(mixture) = &mut self.mixture {
            all.extend(
                [&mut mixture.open, &mut mixture.glow, &mut mixture.bend]
                    .into_iter()
                    .flatten(),
            );
            for part in &mut mixture.parts {
                all.push(&mut part.much);
                all.extend(part.of.given.iter_mut().map(|(_, f)| f));
            }
        }
        all
    }

    /// All attributes that its formulas ask for beside those in [`KNOWN`], and how many numbers of each.
    pub fn asks(&mut self) -> BTreeSet<(Arc<str>, usize)> {
        let all: Vec<Formula> = self.formulas().into_iter().map(|f| f.clone()).collect();
        let mut all = Formula::all_attributes(&all);
        all.retain(|(name, _)| !KNOWN.iter().any(|k| *k.0 == **name));
        all
    }

    /// Has the forms it is put on say what these attributes are there: see [`crate::Form::with_columns`]. Of what is more than 16 threes of
    /// numbers the rest is left out.
    pub fn reads_columns(&mut self, columns: &[Column]) {
        let mut firsts = vec![0];
        columns
            .iter()
            .for_each(|c| firsts.push(firsts[firsts.len() - 1] + c.threes()));
        let read = |name: &Arc<str>, size| {
            let i = columns.iter().position(|c| c.name == *name && c.size == size)?;
            if firsts[i + 1] > formulas::COLUMNS_MOST {
                return None;
            }
            let three = |k: usize| {
                let name = formulas::column(firsts[i] + k, columns[i].is_way);
                Formula::attribute(&name, ValueKind::Vector, [0.0; 3])
            };
            let all: Vec<Formula> = (0..size).map(|k| three(k / 3).pick(k % 3)).collect();
            Some(Formula::together(&all))
        };
        let mut all = self.formulas();
        let old: Vec<Formula> = all.iter().map(|f| (**f).clone()).collect();
        let new = Formula::filled_by(&old, read);
        all.iter_mut().zip(new).for_each(|(to, f)| **to = f);
    }

    /// Attributes its formulas read that no surface has here: they count as 0.
    pub fn lacks(&self) -> Vec<Arc<str>> {
        let mut all: Vec<Formula> = self.given.iter().map(|(_, f)| f.clone()).collect();
        if let Some(mixture) = &self.mixture {
            all.extend(mixture.given().into_iter().map(|(_, f)| f));
            all.extend(
                mixture
                    .parts
                    .iter()
                    .flat_map(|p| p.of.given.iter().map(|(_, f)| f.clone())),
            );
        }
        let mut all = Formula::attributes(&all);
        all.retain(|name| !formulas::is_known(name));
        all.into_iter().collect()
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
        self.worded()
            .unwrap_or_else(|_| Material::cannot().one_worded().expect("it has no formulas"))
    }

    fn worded(&self) -> Result<Packed, String> {
        let Some(mixture) = &self.mixture else {
            return self.one_worded();
        };
        if mixture.parts.len() > Mixture::PARTS_MOST {
            return Err(format!(
                "This material is mixed of {} surfaces. The picture engine takes {} at most: put some of them into one Principled BSDF",
                mixture.parts.len(),
                Mixture::PARTS_MOST
            ));
        }
        let parts: Vec<Packed> = mixture
            .parts
            .iter()
            .map(|p| p.of.one_worded())
            .collect::<Result<_, _>>()?;
        let mut constants = Constants::new(vec![0.0; LOOK_SLOTS]);
        let all = words(&mixture.given(), &[], &mut constants)?;
        let open = words(&single(MIXED_OPEN, &mixture.all_open()), &[], &mut constants)?;
        let any = |which: u32| parts.iter().any(|p| p.flags & which != 0);
        // thin and clear: how much light gets through is known only once its layers are
        let clear = parts.iter().any(|p| p.flags & flags::CLEAR != 0);
        let mut flags = flags::MIXED | (parts.len() as u32) << 16;
        let mut flag = |on: bool, which: u32| flags |= if on { which } else { 0 };
        flag(clear, flags::THIN);
        // one that is flat has to be asked as a whole, whatever else is there
        let hair = |p: &&Packed| p.flags & flags::OPEN_SHADOWS != 0 && p.flags >> flags::HAIR_AT & 7 != 0;
        let hair = parts.iter().find(hair).map_or(0, |p| p.flags & 7 << flags::HAIR_AT);
        flag(hair != 0, hair);
        flag(
            (mixture.open.is_some() || any(flags::OPEN_SHADOWS)) && self.open_shadows,
            flags::OPEN_SHADOWS,
        );
        let cost = all.cost + parts.iter().map(|p| p.cost).max().unwrap_or(0);
        if cost > formulas::COST_MOST {
            return Err(formulas::too_big());
        }
        Ok(self.with_flags_of_sides(constants.packed(all, open, flags, parts, cost)))
    }

    fn one_worded(&self) -> Result<Packed, String> {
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
                put(Slot::SUBSURFACE_RADIUS, &p.subsurface_radius);
                put(Slot::SUBSURFACE_SCALE, &[p.subsurface_scale]);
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
                put(Slot::SUBSURFACE_RADIUS, &p.subsurface_radius_scale);
                put(Slot::SUBSURFACE_SCALE, &[p.subsurface_radius]);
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
        let sets = |slot: Slot| self.given.iter().any(|(s, _)| *s == slot);
        let value = |slot: Slot| values[slot.0 as usize];
        let clear = thin && (value(Slot::TRANSMISSION) > 0.0 || sets(Slot::TRANSMISSION));
        // anything but a sure 1 has to be looked at, a broken number as well
        let holes = value(Slot::ALPHA) < 1.0 || value(Slot::ALPHA).is_nan() || sets(Slot::ALPHA);
        let mut flags = model;
        let mut flag = |on: bool, which: u32| flags |= if on { which } else { 0 };
        flag(thin, flags::THIN);
        flag(clear, flags::CLEAR);
        // light goes past a flat hair where it is seen from its narrow side
        let flat = self.lobe == Lobe::HairHuang && (value(Slot::SHEEN_ROUGHNESS) != 1.0 || sets(Slot::SHEEN_ROUGHNESS));
        flag((holes || clear || flat) && self.open_shadows, flags::OPEN_SHADOWS);
        flag(self.lobe == Lobe::Toon, flags::TOON);
        flag(self.lobe == Lobe::ToonShine, flags::TOON_SHINE);
        flag(self.lobe == Lobe::Refraction, flags::NO_REFLECTION);
        flag(self.clear().is_some_and(|c| c.deep), flags::DEEP_COLOR);
        flags |= self.lobe.hair() << flags::HAIR_AT;
        let mut constants = Constants::new(values);
        let all = words(&self.given, &self.reliefs, &mut constants)?;
        let open: Vec<_> = self.given.iter().filter(|(s, _)| *s == Slot::ALPHA).cloned().collect();
        let open = words(&open, &[], &mut constants)?;
        let cost = all.cost;
        Ok(self.with_flags_of_sides(constants.packed(all, open, flags, vec![], cost)))
    }

    fn with_flags_of_sides(&self, mut packed: Packed) -> Packed {
        if self.glass_shadow == GlassShadow::Straight && self.clear().is_some() {
            packed.flags |= flags::STRAIGHT_SHADOWS;
        }
        packed.group = self.group;
        if self.bumps_as_they_are {
            let parts = packed.parts.iter_mut().map(|p| &mut p.flags);
            parts
                .chain([&mut packed.flags])
                .for_each(|f| *f |= flags::BUMPS_AS_THEY_ARE);
        }
        for (on, flag) in [
            (self.hidden_back, flags::HIDDEN_BACK),
            (self.hidden_back_shadows, flags::HIDDEN_BACK_SHADOWS),
        ] {
            packed.flags |= if on { flag } else { 0 };
        }
        packed
    }

    /// How much light goes straight through its holes, 0 to 1.
    fn openness(&self) -> Formula {
        let formula = self
            .given
            .iter()
            .rev()
            .find(|(s, _)| *s == Slot::ALPHA)
            .map(|(_, f)| f.clone());
        let alpha = formula.unwrap_or_else(|| {
            Formula::number(f64::from(match &self.look {
                Look::Principled(p) => p.alpha,
                Look::OpenPbr(p) => p.geometry_opacity,
            }))
        });
        1.0 - alpha.max(0.0).min(1.0)
    }
}

/// What is inside of a clear thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Clear {
    /// For light of [`YELLOW`].
    pub ior: f32,
    /// How much more it is for other light (Cauchy): this times 1 / λ² - 1 / [`YELLOW`]², λ in micrometers.
    pub splits: f32,
    /// The color light takes on where it goes in or out.
    pub tint: V3,
    /// Of the light, with each meter.
    pub lost: V3,
    pub scattered: V3,
    pub leans: f32,
    /// The color comes with the way through it.
    pub deep: bool,
    pub shadow: GlassShadow,
    /// How much of its surface is clear, 0 to 1.
    pub much: f32,
}

/// The light that IORs are told for, in micrometers: the yellow line of helium. rainbow.slang has the same.
const YELLOW: f32 = 0.5876;

/// An Abbe number says how far apart the IORs of the blue and the red line of hydrogen are.
fn splits(ior: f32, scale: f32, abbe: f32) -> f32 {
    let apart = 1.0 / (0.4861_f32 * 0.4861) - 1.0 / (0.6563 * 0.6563);
    let much = (ior - 1.0) * scale.clamp(0.0, 1e3) / (abbe.max(1.0) * apart);
    // blue light still goes slower than red, and no color faster than in nothing
    much.clamp(0.0, (ior - 1.0).max(0.0) * YELLOW * YELLOW)
}

impl Material {
    pub(crate) fn is_hair(&self) -> bool {
        let parts = self.mixture.iter().flat_map(|m| &m.parts);
        self.lobe.hair() != 0 || parts.map(|p| &p.of).any(Material::is_hair)
    }

    /// Whether light goes on under its surface, somewhere at least.
    pub(crate) fn goes_under(&self) -> bool {
        if let Some(mixture) = &self.mixture {
            return mixture.parts.iter().any(|p| p.of.goes_under());
        }
        let gives = |slot: Slot| self.given.iter().any(|(s, _)| *s == slot);
        let (thin, weight, radius, scale) = match &self.look {
            Look::Principled(p) => (
                p.thin_wall,
                p.subsurface_weight,
                p.subsurface_radius,
                p.subsurface_scale,
            ),
            Look::OpenPbr(p) => (
                p.geometry_thin_walled,
                p.subsurface_weight,
                p.subsurface_radius_scale,
                p.subsurface_radius,
            ),
        };
        let far = radius.iter().any(|r| *r > 0.0) || (0..3).any(|k| gives(Slot::SUBSURFACE_RADIUS.part(k)));
        !thin && (weight > 0.0 || gives(Slot::SUBSURFACE)) && far && (scale > 0.0 || gives(Slot::SUBSURFACE_SCALE))
    }

    /// Of a clear one that has an inside, else `None`. It is what the material says itself, without what formulas change from place to place.
    pub(crate) fn clear(&self) -> Option<Clear> {
        if let Some(mixture) = &self.mixture {
            let part = mixture.parts.iter().find_map(|p| p.of.clear());
            return part.map(|c| Clear {
                shadow: self.glass_shadow,
                ..c
            });
        }
        let gives = |slot: Slot| self.given.iter().any(|(s, _)| *s == slot);
        let (weight, thin, ior, color, given, depth, scatter, leans, [scale, abbe]) = match &self.look {
            Look::Principled(p) => (
                p.transmission_weight,
                p.thin_wall,
                p.ior,
                p.base_color.map(|x| x.clamp(0.0, 1.0)),
                gives(Slot::BASE_COLOR),
                p.transmission_depth,
                p.transmission_scatter,
                p.transmission_scatter_anisotropy,
                [p.transmission_dispersion_scale, p.transmission_dispersion_abbe_number],
            ),
            Look::OpenPbr(p) => {
                let level = f64::from(p.specular_weight.clamp(0.0, 1e3));
                (
                    p.transmission_weight,
                    p.geometry_thin_walled,
                    crate::surface::scaled_ior(p.specular_ior.clamp(1e-3, 100.0).into(), level) as f32,
                    p.transmission_color.map(|x| x.clamp(0.0, 1.0)),
                    gives(Slot::TRANSMISSION_COLOR),
                    p.transmission_depth,
                    p.transmission_scatter,
                    p.transmission_scatter_anisotropy,
                    [p.transmission_dispersion_scale, p.transmission_dispersion_abbe_number],
                )
            }
        };
        if thin || !(weight > 0.0 || gives(Slot::TRANSMISSION)) {
            return None;
        }
        let at_surface = match &self.look {
            _ if given => [1.0; 3],
            Look::Principled(_) => color.map(f32::sqrt),
            Look::OpenPbr(_) => color,
        };
        let ior = ior.clamp(1e-3, 100.0);
        let clear = Clear {
            ior,
            splits: splits(ior, scale, abbe),
            tint: at_surface,
            lost: [0.0; 3],
            scattered: [0.0; 3],
            leans: leans.clamp(-0.99, 0.99),
            deep: false,
            shadow: self.glass_shadow,
            much: if gives(Slot::TRANSMISSION) {
                1.0
            } else {
                weight.min(1.0)
            },
        };
        if !(depth > 0.0 && depth < 1e30) {
            return Some(clear);
        }
        // as OpenPBR says it: the color is what gets through so much, scattered light left out. Where that leaves less than nothing to be
        // lost, more is lost of every color
        let depth = depth.max(1e-5);
        let scattered = scatter.map(|s| s.clamp(0.0, 1e3) / depth);
        let lost: V3 = std::array::from_fn(|k| -color[k].max(1e-4).ln() / depth - scattered[k]);
        let least = lost.iter().fold(0.0, |a: f32, b| a.min(*b));
        Some(Clear {
            tint: [1.0; 3],
            lost: lost.map(|x| x - least),
            scattered,
            deep: true,
            ..clear
        })
    }
}

/// A slot for each number of it.
fn single(slot: Slot, f: &Formula) -> Vec<(Slot, Formula)> {
    (0..3).map(|k| (slot.part(k), f.sized(3).pick(k.into()))).collect()
}

impl Mixture {
    /// What its own formulas give: how much there is of each part, and what it does as a whole.
    pub(crate) fn given(&self) -> Vec<(Slot, Formula)> {
        let parts = self.parts.iter().enumerate();
        let mut all: Vec<_> = parts.flat_map(|(k, p)| single(Slot(3 * k as u8), &p.much)).collect();
        for (slot, f) in [
            (MIXED_GLOW, &self.glow),
            (MIXED_OPEN, &self.open),
            (MIXED_BEND, &self.bend),
        ] {
            all.extend(f.iter().flat_map(|f| single(slot, f)));
        }
        all
    }

    /// All the light that goes straight on, with that through the holes of the parts.
    fn all_open(&self) -> Formula {
        let start = self.open.clone().unwrap_or_else(|| 0.0.into()).sized(3);
        self.parts.iter().fold(start, |sum, p| {
            sum + p.much.max(0.0).sized(3) * p.of.openness().sized(3)
        })
    }
}
