// SPDX-License-Identifier: GPL-3.0-or-later
//! Every socket of Blender's Principled BSDF against a picture by Blender itself, and every input of OpenPBR against one by its makers' own
//! code. `cases.txt` in `blender` and in `openpbr` says what the pictures show; `render.py` and `render.cpp` made them. Asked of the processor's half of the surfaces, which another test holds the card to.

use orrastra_render::{Look, Material, OpenPbr, Principled, Spot};

type P = [f64; 3];

fn dot(a: P, b: P) -> f64 {
    (0..3).map(|k| a[k] * b[k]).sum()
}

fn unit(a: P) -> P {
    a.map(|x| x / dot(a, a).sqrt())
}

/// The light from everywhere: as in render.py.
fn world(way: P) -> P {
    let slope = 0.6 + dot(way, [0.4, -0.2, 0.3]);
    let above = dot(way, unit([0.3, 0.6, 0.74])).max(0.0).powi(40);
    let below = dot(way, unit([-0.2, 0.5, -0.84])).max(0.0).powi(20);
    std::array::from_fn(|k| slope * [0.4, 0.5, 0.7][k] + above * [8.0, 7.0, 5.0][k] + below * [2.0, 4.0, 5.0][k])
}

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

const SIZE: [usize; 2] = [12, 8];
const SAMPLES: u32 = 1024;

/// The camera of render.py, seen from the side where the plane is.
fn spot(pixel: usize, front: bool) -> Spot {
    let side = if front { 1.0 } else { -1.0 };
    let at = [0.4, -1.0, 0.8 * side];
    let back = unit(std::array::from_fn(|k| at[k] - [0.3, 0.2, 0.0][k]));
    // up in the picture is the world's y, as far as it can be: Blender's to_track_quat("-Z", "Y") keeps the world's z up instead
    let right = unit([-back[1], back[0], 0.0]);
    let up = [
        back[1] * right[2] - back[2] * right[1],
        back[2] * right[0] - back[0] * right[2],
        back[0] * right[1] - back[1] * right[0],
    ];
    let half = 0.5_f64.tan();
    let x = (2.0 * ((pixel % SIZE[0]) as f64 + 0.5) / SIZE[0] as f64 - 1.0) * half;
    let y = (1.0 - 2.0 * ((pixel / SIZE[0]) as f64 + 0.5) / SIZE[1] as f64) * half * SIZE[1] as f64 / SIZE[0] as f64;
    let way = unit(std::array::from_fn(|k| x * right[k] + y * up[k] - back[k]));
    let far = -at[2] / way[2];
    Spot {
        place: std::array::from_fn(|k| at[k] + far * way[k]),
        up: [0.0, 0.0, side],
        eye: way.map(|w| -w),
        wide: 1.0e-4,
        inside: !front,
        first: true,
    }
}

fn picture(material: &Material, front: bool) -> Vec<P> {
    let one = |pixel| {
        let surface = material.at(&spot(pixel, front));
        let mut sum = surface.glow;
        for i in 0..SAMPLES {
            // spread evenly over all three numbers
            let u = [0.8191725133961645, 0.6710436067037893, 0.5497004779019703]
                .map(|step| (0.5 + step * f64::from(i)).fract());
            if let Some(way) = surface.goes_on([u[0], u[1]], u[2]) {
                let light = world(way.to);
                for k in 0..3 {
                    sum[k] += light[k] * way.share[k] / f64::from(SAMPLES);
                }
            }
        }
        sum
    };
    (0..SIZE[0] * SIZE[1]).map(one).collect()
}

fn half(b: &[u8; 2]) -> f64 {
    let h = u16::from_le_bytes(*b);
    let (e, m) = (i32::from(h >> 10 & 31), f64::from(h & 1023) / 1024.0);
    if e == 0 {
        m * 2f64.powi(-14)
    } else {
        (1.0 + m) * 2f64.powi(e - 15)
    }
}

/// `usual` is how far off each number may be, in % of the picture's light: on the mean, and at the worst pixel.
fn like(cases: &str, theirs: &[u8], look: fn(&str) -> Look, usual: [f64; 2]) {
    let cases: Vec<_> = cases.lines().filter(|l| !l.starts_with('#')).collect();
    let theirs = theirs.as_chunks::<2>().0;
    let numbers = SIZE[0] * SIZE[1] * 3;
    assert_eq!(theirs.len(), cases.len() * numbers);
    let mut off = vec![];
    for (case, theirs) in cases.iter().zip(theirs.chunks(numbers)) {
        let parts: Vec<_> = case.split('|').map(str::trim).collect();
        let (name, side, line) = (parts[0], parts[1], parts[2]);
        let limits: Vec<f64> = parts.get(3).map_or(usual.to_vec(), |l| {
            l.split(',').map(|x| x.trim().parse().unwrap()).collect()
        });
        let ours = picture(&Material::new(look(line)), side == "front");
        let theirs: Vec<f64> = theirs.iter().map(half).collect();
        let light = theirs.iter().sum::<f64>() / numbers as f64;
        let apart: Vec<f64> = (ours.iter().flatten().zip(&theirs))
            .map(|(a, b)| (a - b) / light)
            .collect();
        let mean = apart.iter().map(|x| x.abs()).sum::<f64>() / numbers as f64;
        let more = apart.iter().sum::<f64>() / numbers as f64;
        let most = apart.iter().fold(0.0, |a: f64, b| a.max(b.abs()));
        let [mean_, more, most_] = [mean, more, most].map(|x| x * 100.0);
        println!("{name:26} {mean_:6.2} % apart, {more:6.2} % brighter, at most {most_:6.2} %");
        if mean_ > limits[0] || most_ > limits[1] {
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
