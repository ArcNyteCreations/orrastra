// SPDX-License-Identifier: GPL-3.0-or-later
//! A material as a file of glTF: on a ball, so that programs that bring in models only take it too.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use serde_json::{Map, json};

use super::*;

/// How thick the ball is, in meters. Glass that is no thin wall says so too, for those who can't follow light through it.
const THICK: f64 = 1.0;
/// Its squares, across and down.
const SQUARES: [usize; 2] = [64, 32];

/// The bytes of a `.glb` with this material. The pictures it shows are those of `pictures` whose names are in [`Shown::inside`], as PNG,
/// with their first row on top.
pub fn written(of: &Material, pictures: &[(Arc<str>, Vec<u8>)]) -> Result<Vec<u8>> {
    let (points, mut bytes) = packed(&ball());
    let [many, corners] = points;
    let mut views = vec![];
    let mut at = 0;
    for (long, target) in [
        (12 * many, 34962),
        (12 * many, 34962),
        (16 * many, 34962),
        (8 * many, 34962),
        (4 * corners, 34963),
    ] {
        views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": long, "target": target}));
        at += long;
    }
    let (mut images, mut textures, mut samplers) = (vec![], vec![], vec![]);
    for (name, png) in pictures {
        images.push(json!({"name": **name, "mimeType": "image/png", "bufferView": views.len()}));
        views.push(json!({"buffer": 0, "byteOffset": bytes.len(), "byteLength": png.len()}));
        bytes.extend(png);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    let mut picture = |shown: &Option<Shown>| -> Result<Option<Value>> {
        let Some(shown) = shown else { return Ok(None) };
        let image = pictures
            .iter()
            .position(|(name, _)| Some(name) == shown.inside.as_ref());
        let image = image.context("a picture of the material is missing")?;
        let wrap = match shown.outside {
            Outside::Repeat => 10497,
            Outside::Hold => 33071,
            Outside::Mirror => 33648,
        };
        let sampler = json!({"magFilter": 9729, "minFilter": 9987, "wrapS": wrap, "wrapT": wrap});
        let texture = json!({"source": image, "sampler": place(&mut samplers, sampler)});
        Ok(Some(json!({"index": place(&mut textures, texture)})))
    };
    let (material, used) = material(of, &mut picture)?;
    let mut all = json!({
        "asset": {"version": "2.0", "generator": "Orrastra"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": *of.name, "mesh": 0}],
        "meshes": [{"name": *of.name, "primitives": [
            {"attributes": {"POSITION": 0, "NORMAL": 1, "TANGENT": 2, "TEXCOORD_0": 3}, "indices": 4, "material": 0}
        ]}],
        "materials": [material],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": many, "type": "VEC3", "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]},
            {"bufferView": 1, "componentType": 5126, "count": many, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": many, "type": "VEC4"},
            {"bufferView": 3, "componentType": 5126, "count": many, "type": "VEC2"},
            {"bufferView": 4, "componentType": 5125, "count": corners, "type": "SCALAR"}
        ],
        "bufferViews": views,
        "buffers": [{"byteLength": bytes.len()}]
    });
    for (name, list) in [("images", images), ("textures", textures), ("samplers", samplers)] {
        if !list.is_empty() {
            all[name] = list.into();
        }
    }
    if !used.is_empty() {
        all["extensionsUsed"] = used.into();
    }
    let mut text = all.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let long = 12 + 8 + text.len() + 8 + bytes.len();
    let long = u32::try_from(long).context("the pictures are too large for one file. Choose a smaller size")?;
    let mut file = vec![];
    file.extend(b"glTF");
    file.extend([2, long, text.len() as u32].map(u32::to_le_bytes).as_flattened());
    file.extend(b"JSON");
    file.extend(text);
    file.extend((bytes.len() as u32).to_le_bytes());
    file.extend(b"BIN\0");
    file.extend(bytes);
    Ok(file)
}

/// Where this stands in a list, at whose end it is put when it is new.
fn place(list: &mut Vec<Value>, one: Value) -> usize {
    list.iter().position(|old| *old == one).unwrap_or_else(|| {
        list.push(one);
        list.len() - 1
    })
}

/// What it says, and the extensions it needs for that.
fn material(
    of: &Material,
    picture: &mut dyn FnMut(&Option<Shown>) -> Result<Option<Value>>,
) -> Result<(Value, Vec<String>)> {
    let mut surface = Map::new();
    let [r, g, b] = of.color.map(f64::from);
    surface.insert("baseColorFactor".into(), json!([r, g, b, of.opacity]));
    surface.insert("metallicFactor".into(), of.metallic.into());
    surface.insert("roughnessFactor".into(), of.roughness.into());
    let mut put = |into: &mut Map<String, Value>, name: &str, shown: &Option<Shown>| -> Result<()> {
        if let Some(found) = picture(shown)? {
            into.insert(name.into(), found);
        }
        Ok(())
    };
    put(&mut surface, "baseColorTexture", &of.color_picture)?;
    // one picture has both, each in its own color
    let both = of.rough_picture.as_ref().or(of.metal_picture.as_ref()).cloned();
    put(&mut surface, "metallicRoughnessTexture", &both)?;

    let mut all = Map::new();
    all.insert("name".into(), (*of.name).into());
    put(&mut all, "normalTexture", &of.normal_picture)?;
    if of.glow != [0.0; 3] {
        all.insert("emissiveFactor".into(), json!(of.glow.map(f64::from)));
        put(&mut all, "emissiveTexture", &of.glow_picture)?;
    }
    match of.see_through {
        SeeThrough::No => {}
        SeeThrough::Mixed => drop(all.insert("alphaMode".into(), "BLEND".into())),
        SeeThrough::Cut(least) => {
            all.insert("alphaMode".into(), "MASK".into());
            all.insert("alphaCutoff".into(), least.into());
        }
    }
    // a wall without an inside is seen from both sides
    if of.thin || of.see_through != SeeThrough::No {
        all.insert("doubleSided".into(), true.into());
    }

    let mut more: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut says = |extension: &str, name: &str, value: Value| {
        let extension = more.entry(format!("KHR_materials_{extension}")).or_default();
        if !name.is_empty() {
            extension.insert(name.into(), value);
        }
    };
    let color = |c: [f32; 3]| json!(c.map(f64::from));
    if of.unlit {
        says("unlit", "", Value::Null);
    }
    if of.glow != [0.0; 3] && of.glow_strength != 1.0 {
        says("emissive_strength", "emissiveStrength", of.glow_strength.into());
    }
    if of.ior != 1.5 {
        says("ior", "ior", of.ior.into());
    }
    if of.clear > 0.0 {
        says("transmission", "transmissionFactor", of.clear.into());
    }
    if of.behind > 0.0 {
        says("diffuse_transmission", "diffuseTransmissionFactor", of.behind.into());
    }
    if of.clear > 0.0 && !of.thin {
        says("volume", "thicknessFactor", THICK.into());
        let (inside, far) = of.inside;
        if far > 0.0 {
            says("volume", "attenuationColor", color(inside));
            says("volume", "attenuationDistance", far.into());
        }
        if of.splits > 0.0 {
            says("dispersion", "dispersion", of.splits.into());
        }
    }
    if of.specular != 1.0 {
        says("specular", "specularFactor", of.specular.into());
    }
    if of.specular_color != [1.0; 3] {
        says("specular", "specularColorFactor", color(of.specular_color));
    }
    if of.coat > 0.0 {
        says("clearcoat", "clearcoatFactor", of.coat.into());
        says("clearcoat", "clearcoatRoughnessFactor", of.coat_roughness.into());
    }
    if of.sheen != [0.0; 3] {
        says("sheen", "sheenColorFactor", color(of.sheen));
        says("sheen", "sheenRoughnessFactor", of.sheen_roughness.into());
    }
    if of.brushed > 0.0 {
        says("anisotropy", "anisotropyStrength", of.brushed.into());
        says(
            "anisotropy",
            "anisotropyRotation",
            (of.brushed_turn * std::f64::consts::TAU).into(),
        );
    }
    if of.film > 0.0 {
        says("iridescence", "iridescenceFactor", 1.0.into());
        says("iridescence", "iridescenceIor", of.film_ior.into());
        says("iridescence", "iridescenceThicknessMaximum", of.film.into());
        if of.pictures.iter().any(|one| one.gives == Gives::Film) {
            says("iridescence", "iridescenceThicknessMinimum", 0.0.into());
        }
    }
    let mut shown = |extension: &str, name: &str, shown: &Option<Shown>| -> Result<()> {
        if let Some(found) = picture(shown)? {
            says(extension, name, found);
        }
        Ok(())
    };
    shown("anisotropy", "anisotropyTexture", &of.brushed_picture)?;
    for one in &of.pictures {
        let (extension, name) = match one.gives {
            Gives::Clear => ("transmission", "transmissionTexture"),
            Gives::Behind => ("diffuse_transmission", "diffuseTransmissionTexture"),
            Gives::Specular => ("specular", "specularTexture"),
            Gives::SpecularColor => ("specular", "specularColorTexture"),
            Gives::Coat => ("clearcoat", "clearcoatTexture"),
            Gives::CoatRoughness => ("clearcoat", "clearcoatRoughnessTexture"),
            Gives::Sheen => ("sheen", "sheenColorTexture"),
            Gives::SheenRoughness => ("sheen", "sheenRoughnessTexture"),
            Gives::Film => ("iridescence", "iridescenceThicknessTexture"),
        };
        shown(extension, name, &Some(one.shown.clone()))?;
    }
    let mut extensions: Map<String, Value> = more.into_iter().map(|(name, of)| (name, of.into())).collect();
    // what a file said of it once goes on as it was
    if let Some(Value::Object(kept)) = of.kept.as_deref().and_then(|kept| serde_json::from_str(kept).ok()) {
        for (name, value) in kept {
            match (&*name, value) {
                ("extensions", Value::Object(of)) => of.into_iter().for_each(|(name, of)| {
                    extensions.entry(name).or_insert(of);
                }),
                ("extras", value) => drop(all.insert(name, value)),
                _ => {}
            }
        }
    }
    let used = extensions.keys().cloned().collect();
    all.insert("pbrMetallicRoughness".into(), surface.into());
    if !extensions.is_empty() {
        all.insert("extensions".into(), extensions.into());
    }
    Ok((all.into(), used))
}

/// The ball that shows a material.
pub(crate) struct Ball {
    pub places: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Which way the picture runs.
    pub ways: Vec<[f32; 4]>,
    /// Where on the picture, counted down from its top.
    pub flat: Vec<[f32; 2]>,
    /// Of its triangles.
    pub corners: Vec<u32>,
}

pub(crate) fn ball() -> Ball {
    let [wide, high] = SQUARES;
    let (mut places, mut normals, mut ways) = (vec![], vec![], vec![]);
    let (mut flat, mut corners) = (vec![], vec![]);
    for y in 0..=high {
        for x in 0..=wide {
            let (u, v) = (x as f32 / wide as f32, y as f32 / high as f32);
            let (round, down) = (u * TAU, v * PI);
            let n = [-round.cos() * down.sin(), down.cos(), round.sin() * down.sin()];
            places.push(n.map(|x| x * 0.5));
            normals.push(n);
            ways.push([round.sin(), 0.0, round.cos(), 1.0]);
            flat.push([u, v]);
            if x < wide && y < high {
                let at = (y * (wide + 1) + x) as u32;
                let below = at + wide as u32 + 1;
                // at each end one of the two has no size
                if y > 0 {
                    corners.extend([at, below + 1, at + 1]);
                }
                if y + 1 < high {
                    corners.extend([at, below, below + 1]);
                }
            }
        }
    }
    Ball {
        places,
        normals,
        ways,
        flat,
        corners,
    }
}

/// How many points and corners it has, and the bytes: places, normals, ways, where on the picture, and corners.
fn packed(ball: &Ball) -> ([usize; 2], Vec<u8>) {
    let numbers = (ball.places.as_flattened().iter())
        .chain(ball.normals.as_flattened())
        .chain(ball.ways.as_flattened())
        .chain(ball.flat.as_flattened());
    let mut bytes: Vec<u8> = numbers.flat_map(|x| x.to_le_bytes()).collect();
    bytes.extend(ball.corners.iter().flat_map(|x| x.to_le_bytes()));
    ([ball.places.len(), ball.corners.len()], bytes)
}
