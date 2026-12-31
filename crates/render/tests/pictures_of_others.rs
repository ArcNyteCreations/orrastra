// SPDX-License-Identifier: GPL-3.0-or-later
//! Every socket of Blender's Principled BSDF against a picture by Blender itself, and every input of OpenPBR against one by its makers' own
//! code. `cases.txt` in `blender` and in `openpbr` says what the pictures show; `render.py` and `render.cpp` made them. Asked of the processor's half of the surfaces, which another test holds the card to.

#[path = "blender/plane.rs"]
mod plane;

use orrastra_render::{Look, Material, OpenPbr, Principled};
use plane::{NUMBERS, apart};

/// Name and numbers of everything that is not as it comes.
fn told(line: &str) -> impl Iterator<Item = (&str, [f32; 3])> {
    line.split(';').map(str::trim).filter(|s| !s.is_empty()).map(|one| {
        let (name, value) = one.split_once('=').unwrap();
        let all: Vec<f32> = value.split(',').map(|x| x.parse().unwrap()).collect();
        (name, std::array::from_fn(|k| all[k.min(all.len() - 1)]))
    })
}

fn principled(line: &str) -> Look {
    let mut p = Principled::default();
    for (name, color) in told(line) {
        let one = color[0];
        match name {
            "Base Color" => p.base_color = color,
            "Metallic" => p.metallic = one,
            "Roughness" => p.roughness = one,
            "IOR" => p.ior = one,
            "Alpha" => p.alpha = one,
            "Thin Wall" => p.thin_wall = one > 0.0,
            "Diffuse Roughness" => p.diffuse_roughness = one,
            "Subsurface Weight" => p.subsurface_weight = one,
            "Subsurface Anisotropy" => p.subsurface_anisotropy = one,
            "Specular IOR Level" => p.specular_ior_level = one,
            "Specular Tint" => p.specular_tint = color,
            "Anisotropic" => p.anisotropic = one,
            "Anisotropic Rotation" => p.anisotropic_rotation = one,
            "Transmission Weight" => p.transmission_weight = one,
            "Coat Weight" => p.coat_weight = one,
            "Coat Roughness" => p.coat_roughness = one,
            "Coat IOR" => p.coat_ior = one,
            "Coat Tint" => p.coat_tint = color,
            "Sheen Weight" => p.sheen_weight = one,
            "Sheen Roughness" => p.sheen_roughness = one,
            "Sheen Tint" => p.sheen_tint = color,
            "Emission Color" => p.emission_color = color,
            "Emission Strength" => p.emission_strength = one,
            "Thin Film Thickness" => p.thin_film_thickness = one,
            "Thin Film IOR" => p.thin_film_ior = one,
            _ => panic!("{name}?"),
        }
    }
    Look::Principled(p)
}

fn open_pbr(line: &str) -> Look {
    let mut p = OpenPbr::default();
    for (name, color) in told(line) {
        let one = color[0];
        match name {
            "base_weight" => p.base_weight = one,
            "base_color" => p.base_color = color,
            "base_metalness" => p.base_metalness = one,
            "base_diffuse_roughness" => p.base_diffuse_roughness = one,
            "specular_weight" => p.specular_weight = one,
            "specular_color" => p.specular_color = color,
            "specular_roughness" => p.specular_roughness = one,
            "specular_roughness_anisotropy" => p.specular_roughness_anisotropy = one,
            "specular_ior" => p.specular_ior = one,
            "transmission_weight" => p.transmission_weight = one,
            "transmission_color" => p.transmission_color = color,
            "subsurface_weight" => p.subsurface_weight = one,
            "subsurface_color" => p.subsurface_color = color,
            "subsurface_scatter_anisotropy" => p.subsurface_scatter_anisotropy = one,
            "coat_weight" => p.coat_weight = one,
            "coat_color" => p.coat_color = color,
            "coat_roughness" => p.coat_roughness = one,
            "coat_roughness_anisotropy" => p.coat_roughness_anisotropy = one,
            "coat_ior" => p.coat_ior = one,
            "coat_darkening" => p.coat_darkening = one,
            "fuzz_weight" => p.fuzz_weight = one,
            "fuzz_color" => p.fuzz_color = color,
            "fuzz_roughness" => p.fuzz_roughness = one,
            "thin_film_weight" => p.thin_film_weight = one,
            "thin_film_thickness" => p.thin_film_thickness = one,
            "thin_film_ior" => p.thin_film_ior = one,
            "emission_luminance" => p.emission_luminance = one,
            "emission_color" => p.emission_color = color,
            "geometry_thin_walled" => p.geometry_thin_walled = one > 0.0,
            _ => panic!("{name}?"),
        }
    }
    Look::OpenPbr(p)
}

/// `usual` is how far off each number may be, in % of the picture's light: on the mean, and at the worst pixel.
fn like(cases: &str, theirs: &[u8], look: fn(&str) -> Look, usual: [f64; 2]) {
    let cases: Vec<_> = cases.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(theirs.len(), cases.len() * NUMBERS * 2);
    let mut off = vec![];
    for (case, theirs) in cases.iter().zip(theirs.chunks(NUMBERS * 2)) {
        let parts: Vec<_> = case.split('|').map(str::trim).collect();
        let (name, side, line) = (parts[0], parts[1], parts[2]);
        let limits: Vec<f64> = parts.get(3).map_or(usual.to_vec(), |l| {
            l.split(',').map(|x| x.trim().parse().unwrap()).collect()
        });
        let [mean, most] = apart(name, &Material::new(look(line)), side == "front", theirs);
        if mean > limits[0] || most > limits[1] {
            off.push(name);
        }
    }
    assert!(off.is_empty(), "not the same picture: {off:?}");
}

#[test]
fn like_blender() {
    let theirs = include_bytes!("blender/pictures.bin");
    like(include_str!("blender/cases.txt"), theirs, principled, [2.2, 10.0]);
}

#[test]
fn like_the_makers_of_openpbr() {
    let theirs = include_bytes!("openpbr/pictures.bin");
    like(include_str!("openpbr/cases.txt"), theirs, open_pbr, [2.5, 12.0]);
}
