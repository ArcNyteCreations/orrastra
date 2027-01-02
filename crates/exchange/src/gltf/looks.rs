// SPDX-License-Identifier: GPL-3.0-or-later
//! What a glTF file says of its materials, with the extensions by Khronos. <https://github.com/KhronosGroup/glTF/tree/main/extensions>

use super::*;

const IOR: &str = "KHR_materials_ior";
const DISPERSION: &str = "KHR_materials_dispersion";
const GLOSSY: &str = "KHR_materials_pbrSpecularGlossiness";
const TRANSFORM: &str = "KHR_texture_transform";

/// Those read here. What others say is kept as it is.
const KNOWN: [&str; 13] = [
    "KHR_materials_anisotropy",
    "KHR_materials_clearcoat",
    "KHR_materials_diffuse_transmission",
    DISPERSION,
    "KHR_materials_emissive_strength",
    IOR,
    "KHR_materials_iridescence",
    GLOSSY,
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_materials_volume",
];
/// Longer things that nobody here can read are not kept.
const MOST_KEPT: usize = 64 << 10;

pub(super) fn materials(path: &Path, json: &Value, left: &mut Left) -> Result<Vec<Material>> {
    let (mut known, names) = (Names::default(), pictures(json));
    let all = list(json, "materials").iter();
    all.map(|m| material(path, json, &names, m, &mut known, left)).collect()
}

fn material(
    path: &Path,
    json: &Value,
    names: &[Arc<str>],
    m: &Value,
    known: &mut Names,
    left: &mut Left,
) -> Result<Material> {
    let none = &Value::Null;
    let more = |name: &str| extension(m, name).unwrap_or(none);
    let mut shown = |of: Option<&Value>, channel: Channel| shown(path, json, names, m, of, channel, left);
    let rgb = |c: [f64; 3]| c.map(|x| x as f32);

    let surface = m.get("pbrMetallicRoughness").unwrap_or(none);
    let [r, g, b, opacity] = numbers(surface, "baseColorFactor", [1.0; 4]);
    let glow = numbers(m, "emissiveFactor", [0.0; 3]);
    let brighter = glow.into_iter().fold(1.0, f64::max); // what a color can't hold
    let unlit = extension(m, "KHR_materials_unlit").is_some();
    let mut made = Material {
        name: known.free(called(m).unwrap_or("material")),
        color: rgb([r, g, b]),
        opacity,
        see_through: match m.get("alphaMode").and_then(Value::as_str) {
            Some("BLEND") => SeeThrough::Mixed,
            Some("MASK") => SeeThrough::Cut(number(m, "alphaCutoff", 0.5)),
            _ => SeeThrough::No,
        },
        metallic: number(surface, "metallicFactor", 1.0),
        roughness: number(surface, "roughnessFactor", 1.0),
        // less than 1 is no glass there is: some write 0 for "mirrors everything"
        ior: Some(number(more(IOR), "ior", 1.5)).filter(|x| *x >= 1.0).unwrap_or(1.5),
        unlit,
        glow: rgb(glow.map(|x| x / brighter)),
        glow_strength: brighter * number(more("KHR_materials_emissive_strength"), "emissiveStrength", 1.0),
        bump: m.get("normalTexture").map_or(1.0, |n| number(n, "scale", 1.0)),
        color_picture: shown(surface.get("baseColorTexture"), Channel::All)?,
        rough_picture: shown(surface.get("metallicRoughnessTexture"), Channel::Green)?,
        metal_picture: shown(surface.get("metallicRoughnessTexture"), Channel::Blue)?,
        normal_picture: shown(m.get("normalTexture"), Channel::All)?,
        glow_picture: shown(m.get("emissiveTexture"), Channel::All)?,
        ..Material::default()
    };
    // whoever reads no other extension than this one is to take it for a plain surface of this color
    if unlit {
        return Ok(Material {
            kept: kept(json, names, m, &mut made.lost),
            ..made
        });
    }

    if let Some(old) = extension(m, GLOSSY) {
        let [r, g, b, opacity] = numbers(old, "diffuseFactor", [1.0; 4]);
        let gloss = number(old, "glossinessFactor", 1.0);
        let both = old.get("specularGlossinessTexture");
        made.color = rgb([r, g, b]);
        made.opacity = opacity;
        made.color_picture = shown(old.get("diffuseTexture"), Channel::All)?;
        (made.metallic, made.metal_picture) = (0.0, None);
        made.rough_picture = shown(both, Channel::Alpha)?;
        made.upside_down = made.rough_picture.is_some();
        made.roughness = if made.upside_down { gloss } else { 1.0 - gloss };
        // its mirror has the color it says, whatever the thing is made of
        made.ior = 1000.0;
        made.specular_color = rgb(numbers(old, "specularFactor", [1.0; 3]));
        let picture = shown(both, Channel::All)?;
        made.pictures.extend(given(Gives::SpecularColor, picture, 1.0));
    }

    let mut picture = |of: &Value, name: &str, channel, gives, by: f64| -> Result<()> {
        // none shows where the number is 0
        let picture = match by == 0.0 {
            true => None,
            false => shown(of.get(name), channel)?,
        };
        made.pictures.extend(given(gives, picture, by));
        Ok(())
    };

    let coat = more("KHR_materials_clearcoat");
    made.coat = number(coat, "clearcoatFactor", 0.0);
    made.coat_roughness = number(coat, "clearcoatRoughnessFactor", 0.0);
    picture(coat, "clearcoatTexture", Channel::Red, Gives::Coat, made.coat)?;
    if made.coat > 0.0 {
        let (name, by) = ("clearcoatRoughnessTexture", made.coat_roughness);
        picture(coat, name, Channel::Green, Gives::CoatRoughness, by)?;
        if coat.get("clearcoatNormalTexture").is_some() {
            made.lost.push("bumps of its coat alone".into());
        }
    }

    let clear = more("KHR_materials_transmission");
    made.clear = number(clear, "transmissionFactor", 0.0);
    picture(clear, "transmissionTexture", Channel::Red, Gives::Clear, made.clear)?;
    let leaf = more("KHR_materials_diffuse_transmission");
    made.behind = number(leaf, "diffuseTransmissionFactor", 0.0);
    let (name, by) = ("diffuseTransmissionTexture", made.behind);
    picture(leaf, name, Channel::Alpha, Gives::Behind, by)?;
    let inside = more("KHR_materials_volume");
    // how thick it says it is only tells those who can't follow light through the thing itself
    made.thin = (made.clear > 0.0 || made.behind > 0.0) && number(inside, "thicknessFactor", 0.0) <= 0.0;
    if made.behind > 0.0 {
        let own = numbers(leaf, "diffuseTransmissionColorFactor", [1.0; 3]) != [1.0; 3];
        if own || leaf.get("diffuseTransmissionColorTexture").is_some() {
            made.lost.push("another color for light from behind".into());
        }
        if !made.thin {
            made.lost.push("light from behind in something thick".into());
        }
    }
    if !made.thin && made.clear > 0.0 {
        let color = numbers(inside, "attenuationColor", [1.0; 3]);
        let far = number(inside, "attenuationDistance", 0.0);
        if color != [1.0; 3] && far > 0.0 {
            made.inside = (rgb(color), far);
        }
        made.splits = number(more(DISPERSION), "dispersion", 0.0).max(0.0);
    }

    if let Some(shine) = extension(m, "KHR_materials_specular") {
        made.specular = number(shine, "specularFactor", 1.0);
        made.specular_color = rgb(numbers(shine, "specularColorFactor", [1.0; 3]));
        let by = made.specular;
        picture(shine, "specularTexture", Channel::Alpha, Gives::Specular, by)?;
        picture(shine, "specularColorTexture", Channel::All, Gives::SpecularColor, 1.0)?;
    }

    let brushed = more("KHR_materials_anisotropy");
    made.brushed = number(brushed, "anisotropyStrength", 0.0);
    made.brushed_turn = (number(brushed, "anisotropyRotation", 0.0) / std::f64::consts::TAU).rem_euclid(1.0);
    let sheen = more("KHR_materials_sheen");
    made.sheen = rgb(numbers(sheen, "sheenColorFactor", [0.0; 3]));
    made.sheen_roughness = number(sheen, "sheenRoughnessFactor", 0.0);
    if made.sheen != [0.0; 3] {
        picture(sheen, "sheenColorTexture", Channel::All, Gives::Sheen, 1.0)?;
        let (name, by) = ("sheenRoughnessTexture", made.sheen_roughness);
        picture(sheen, name, Channel::Alpha, Gives::SheenRoughness, by)?;
    }

    let film = more("KHR_materials_iridescence");
    let much = number(film, "iridescenceFactor", 0.0);
    if much > 0.0 {
        let least = number(film, "iridescenceThicknessMinimum", 100.0);
        made.film = number(film, "iridescenceThicknessMaximum", 400.0);
        made.film_ior = number(film, "iridescenceIor", 1.3);
        let by = made.film - least;
        picture(film, "iridescenceThicknessTexture", Channel::Green, Gives::Film, by)?;
        if let Some(last) = made.pictures.last_mut().filter(|p| p.gives == Gives::Film) {
            last.plus = least;
        }
        if much < 1.0 || film.get("iridescenceTexture").is_some() {
            made.lost.push("how much of a film there is: all of it shows".into());
        }
    }
    if made.brushed != 0.0 {
        made.brushed_picture = shown(brushed.get("anisotropyTexture"), Channel::All)?;
    }

    made.kept = kept(json, names, m, &mut made.lost);
    Ok(made)
}

fn given(gives: Gives, shown: Option<Shown>, by: f64) -> Option<Picture> {
    let plus = 0.0;
    shown.map(|shown| Picture { gives, shown, by, plus })
}

/// The picture that a part of a material names.
fn shown(
    path: &Path,
    json: &Value,
    names: &[Arc<str>],
    material: &Value,
    of: Option<&Value>,
    channel: Channel,
    left: &mut Left,
) -> Result<Option<Shown>> {
    let Some((of, texture)) = of.and_then(|of| Some((of, list(json, "textures").get(index(of, "index")?)?))) else {
        return Ok(None);
    };
    let webp = extension(texture, "EXT_texture_webp").and_then(|t| index(t, "source"));
    let Some(image) = webp.or(index(texture, "source")) else {
        left.others.insert("pictures packed for a graphics card (KTX2)");
        return Ok(None);
    };
    let of_it = list(json, "images").get(image);
    let of_it = of_it.context("it is damaged: a picture is missing")?;
    let uri = of_it
        .get("uri")
        .and_then(Value::as_str)
        .filter(|uri| !uri.starts_with("data:"));
    let Ok(file) = uri.map_or(Ok(path.into()), |uri| in_folder(path, &plain(uri))) else {
        left.others.insert("pictures outside the folder of the model");
        return Ok(None);
    };
    let (set, own) = way(of);
    let (common, all) = common_way(material);
    let lies = beside(&own, &all).filter(|_| set == common);
    if lies.is_none() {
        left.others
            .insert("that pictures of a material lie in different ways: some lie as the first one");
    }
    let sampler = index(texture, "sampler").and_then(|s| list(json, "samplers").get(s));
    Ok(Some(Shown {
        file,
        inside: uri.is_none().then(|| names[image].clone()),
        outside: match sampler.and_then(|s| whole(s, "wrapS")) {
            Some(33071) => Outside::Hold,
            Some(33648) => Outside::Mirror,
            _ => Outside::Repeat,
        },
        channel,
        lies: lies.unwrap_or_default(),
        lies_alone: beside(&own, &FLAT).unwrap_or_default(),
    }))
}

/// Rows that take texture coordinates, counted downward, to where a picture is looked up.
pub(super) type Flat = [[f64; 3]; 2];
const FLAT: Flat = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

/// Which texture coordinates a picture goes by, and how it lies on them.
fn way(picture: &Value) -> (u64, Flat) {
    let moved = extension(picture, TRANSFORM).unwrap_or(&Value::Null);
    let set = whole(moved, "texCoord").or(whole(picture, "texCoord")).unwrap_or(0);
    let [x, y] = numbers(moved, "offset", [0.0; 2]);
    let [wide, high] = numbers(moved, "scale", [1.0; 2]);
    let (sin, cos) = number(moved, "rotation", 0.0).sin_cos();
    (set, [[cos * wide, sin * high, x], [-sin * wide, cos * high, y]])
}

/// The same for a whole material: what its model's points say is turned to lie so. That is the way of its bumps, where it can be: these
/// must know which way the picture runs along the surface.
pub(super) fn common_way(material: &Value) -> (u64, Flat) {
    let none = &Value::Null;
    let surface = material.get("pbrMetallicRoughness").unwrap_or(none);
    let old = extension(material, GLOSSY).unwrap_or(none);
    let all = [
        old.get("diffuseTexture"),
        old.get("specularGlossinessTexture"),
        surface.get("baseColorTexture"),
        surface.get("metallicRoughnessTexture"),
        material.get("normalTexture"),
        material.get("emissiveTexture"),
    ];
    let extensions = material.get("extensions").and_then(Value::as_object);
    let more = extensions
        .into_iter()
        .flat_map(|all| all.values())
        .filter_map(Value::as_object);
    let more = more.flat_map(|one| one.iter().filter(|(name, _)| name.ends_with("Texture")));
    let first = all.into_iter().flatten().next().or(more.map(|(_, of)| of).next());
    let first = way(first.unwrap_or(none));
    let bumps = material.get("normalTexture").map(way);
    bumps.filter(|(set, _)| *set == first.0).unwrap_or(first)
}

/// How a picture lies for who counts upward and has another way worked in already. None when that is no turn, size and move.
fn beside(own: &Flat, worked_in: &Flat) -> Option<Lies> {
    let [[a, b, x], [c, d, y]] = *worked_in;
    let whole = a * d - b * c;
    let back = match worked_in == own {
        true => return Some(Lies::default()),
        false if whole == 0.0 || !whole.is_finite() => return None,
        false => [[d / whole, -b / whole], [-c / whole, a / whole]],
    };
    let of = |r: usize, k: usize| own[r][0] * back[0][k] + own[r][1] * back[1][k];
    let ([a, b], [c, d]) = ([of(0, 0), of(0, 1)], [of(1, 0), of(1, 1)]);
    let (x, y) = (own[0][2] - a * x - b * y, own[1][2] - c * x - d * y);
    // counted upward on both sides
    let (b, c, x, y) = (-b, -c, x + b, 1.0 - y - d);
    let size = [a.hypot(c), b.hypot(d)];
    let turn = c.atan2(a);
    let high = d * turn.cos() - b * turn.sin(); // below 0 when it is mirrored
    let lies = Lies {
        size: [size[0], high],
        turn,
        away: [x, y],
    };
    let straight = (high.abs() - size[1]).abs() <= 1e-6 * size[1];
    let fine = [size[0], high, x, y].iter().all(|x| x.is_finite());
    (straight && fine).then_some(lies)
}

/// What of a material nobody reads here, as it stands in the file, with the pictures by their names.
fn kept(json: &Value, names: &[Arc<str>], m: &Value, lost: &mut Vec<String>) -> Option<String> {
    let mut all = serde_json::Map::new();
    let of = m.get("extensions").and_then(Value::as_object);
    let of = of.into_iter().flatten().filter(|(name, _)| !KNOWN.contains(&&***name));
    let of: serde_json::Map<String, Value> = of.map(|(name, of)| (name.clone(), of.clone())).collect();
    for name in of.keys() {
        lost.push(match &**name {
            "KHR_materials_retroreflection" => "light thrown back to where it came from, as by road signs".into(),
            _ => name.clone(),
        });
    }
    if !of.is_empty() {
        all.insert("extensions".into(), Value::Object(of));
    }
    for name in ["extras", "occlusionTexture"] {
        if let Some(of) = m.get(name) {
            all.insert(name.into(), of.clone());
        }
    }
    if all.is_empty() {
        return None;
    }
    let mut all = Value::Object(all);
    name_pictures(json, names, &mut all);
    Some(all.to_string()).filter(|all| all.len() <= MOST_KEPT)
}

/// Numbers of pictures say nothing outside their file.
fn name_pictures(json: &Value, names: &[Arc<str>], of: &mut Value) {
    match of {
        Value::Object(all) => {
            for (name, of) in all {
                if name.ends_with("Texture")
                    && let Some(texture) = index(of, "index").and_then(|i| list(json, "textures").get(i))
                    && let Some(image) = index(texture, "source")
                    && let (Some(of), Some(name)) = (of.as_object_mut(), names.get(image))
                {
                    let uri = list(json, "images")[image].get("uri").and_then(Value::as_str);
                    let file = uri.filter(|uri| !uri.starts_with("data:")).map(plain);
                    of.remove("index");
                    of.insert("picture".into(), file.unwrap_or_else(|| (**name).into()).into());
                }
                name_pictures(json, names, of);
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|of| name_pictures(json, names, of)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pictures of one material that are turned, sized and moved each in its own way: looked up by way of the other, a picture lies as
    /// it does alone.
    #[test]
    fn a_picture_lies_beside_another() {
        let way = |size: [f64; 2], turn: f64, away: [f64; 2]| {
            let transform = serde_json::json!({"scale": size, "rotation": turn, "offset": away});
            super::way(&serde_json::json!({"extensions": {TRANSFORM: transform}})).1
        };
        let (own, other) = (way([2.0, -2.0], 0.7, [0.25, 0.5]), way([3.0, 3.0], -0.4, [0.1, -0.2]));
        let by = |way: &Flat, [x, y]: [f64; 2]| way.map(|r| r[0] * x + r[1] * y + r[2]);
        let over = |[x, y]: [f64; 2]| [x, 1.0 - y];
        let lies = beside(&own, &other).unwrap();
        for at in [[0.0, 0.0], [0.3, 0.8], [-1.0, 0.5]] {
            let [x, y] = over(by(&other, at));
            let (x, y) = (x * lies.size[0], y * lies.size[1]);
            let (sin, cos) = lies.turn.sin_cos();
            let found = [x * cos - y * sin + lies.away[0], x * sin + y * cos + lies.away[1]];
            let right = over(by(&own, at));
            assert!(
                (0..2).all(|k| (found[k] - right[k]).abs() < 1e-9),
                "{at:?}: {found:?} {right:?}"
            );
        }
    }
}
