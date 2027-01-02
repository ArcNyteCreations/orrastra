// SPDX-License-Identifier: GPL-3.0-or-later
//! glTF 2.0, as one file (.glb) or as text with its numbers beside it (.gltf): in meters, Y up, triangles only.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::Engine;
use serde_json::Value;

use crate::place::{NONE, Place, UPRIGHT, V3, back, for_normals, placed, stands, turned, unit, volume, within};
use crate::track::{How, Track};
use crate::{
    Channel, Form, MOST_FRAMES, Material, Model, Names, Outside, Piece, SeeThrough, Shown, Size, Thing, in_folder,
    stands_as,
};

const MAGIC: [u8; 4] = *b"glTF";
/// A list of numbers that the file only says the length of.
const MOST_NOTHING: u64 = 50_000_000;
/// Without these a file can't be read at all.
const PACKED: [(&str, &str); 3] = [
    ("KHR_draco_mesh_compression", "Draco"),
    ("EXT_meshopt_compression", "meshopt"),
    ("KHR_meshopt_compression", "meshopt"),
];

pub(crate) struct File {
    json: Value,
    buffers: Vec<Bytes>,
    meshes: Vec<Vec<Part>>,
    skins: Vec<Skin>,
    /// What each of [`Model::things`] is.
    nodes: Vec<Node>,
    fps: f64,
    /// The frame that its time begins at.
    start: f64,
}

/// Where the numbers are.
enum Bytes {
    /// So many of a file, from there on.
    In {
        path: PathBuf,
        from: u64,
        many: u64,
    },
    Here(Vec<u8>),
    /// The file is missing.
    Gone(String),
}

impl Bytes {
    fn read(&self, at: u64, many: u64) -> Result<Vec<u8>> {
        let is_short = || anyhow!("it is cut short");
        let end = at.checked_add(many).ok_or_else(is_short)?;
        match self {
            Bytes::In { path, from, many: most } => {
                ensure!(end <= *most, is_short());
                let mut file = std::fs::File::open(path)?;
                file.seek(SeekFrom::Start(from + at))?;
                let mut bytes = vec![0; many as usize];
                file.read_exact(&mut bytes).map_err(|_| is_short())?;
                Ok(bytes)
            }
            Bytes::Here(held) => Ok(held.get(at as usize..end as usize).ok_or_else(is_short)?.to_vec()),
            Bytes::Gone(name) => bail!("{name}, which has its points, is missing beside it"),
        }
    }
}

struct Node {
    place: Place,
    at: V3,
    turn: [f64; 4],
    size: V3,
    /// Of its place, its turn and its size.
    tracks: [Option<Track>; 3],
    mesh: Option<usize>,
    skin: Option<usize>,
    weights: Vec<f64>,
    weighs: Option<Track>,
}

struct Skin {
    /// Each one's thing, and the way from the mesh to it.
    joints: Vec<(usize, Place)>,
}

/// What a mesh has of one material. Numbers are those of accessors.
struct Part {
    form: Form,
    mode: u64,
    points: usize,
    corners: Option<usize>,
    normals: Option<usize>,
    uv: Option<(usize, [[f64; 3]; 2])>,
    material: Option<usize>,
    /// Which joints, and how much each counts: four for each pair.
    joints: Vec<[usize; 2]>,
    /// How far each shape moves points and normals.
    shapes: Vec<[Option<usize>; 2]>,
}

fn list<'a>(of: &'a Value, name: &str) -> &'a [Value] {
    of.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn whole(of: &Value, name: &str) -> Option<u64> {
    of.get(name).and_then(Value::as_u64)
}

fn index(of: &Value, name: &str) -> Option<usize> {
    whole(of, name).map(|i| i as usize)
}

fn number(of: &Value, name: &str, without: f64) -> f64 {
    of.get(name).and_then(Value::as_f64).unwrap_or(without)
}

fn numbers<const N: usize>(of: &Value, name: &str, without: [f64; N]) -> [f64; N] {
    let all = list(of, name);
    match all.len() >= N {
        true => std::array::from_fn(|i| all[i].as_f64().unwrap_or(without[i])),
        false => without,
    }
}

fn called(of: &Value) -> Option<&str> {
    of.get("name").and_then(Value::as_str).filter(|name| !name.is_empty())
}

/// What an extension says of it.
fn extension<'a>(of: &'a Value, name: &str) -> Option<&'a Value> {
    of.get("extensions")?.get(name)
}

pub(crate) fn open(path: &Path, fps: f64) -> Result<Model> {
    let (json, inside) = head(path)?;
    let version = json.get("asset").and_then(|a| a.get("version")).and_then(Value::as_str);
    let version = version.ok_or_else(|| anyhow!("it is no glTF file"))?;
    ensure!(
        version.starts_with("2."),
        "it is glTF {version}, and only 2 can be read"
    );
    let needs: Vec<&str> = list(&json, "extensionsRequired")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if let Some((_, how)) = PACKED.iter().find(|(name, _)| needs.contains(name)) {
        bail!("its shapes are packed with {how} compression. Export it again without compression");
    }

    let (buffers, files) = buffers(path, &json, inside)?;
    let own = json.get("extras").filter(|e| e.get("fps").is_some());
    let mut file = File {
        buffers,
        meshes: vec![],
        skins: vec![],
        nodes: vec![],
        fps: fps.max(1e-6), // a scene can say 0
        start: own.map_or(0.0, |e| number(e, "start_frame", 0.0)),
        json,
    };
    let mut left_out = Left::default();
    left_out.look(&file.json);
    for mesh in list(&file.json, "meshes") {
        let parts = list(mesh, "primitives").iter().map(|p| file.part(p, &mut left_out));
        let parts = parts.collect::<Result<_>>()?;
        file.meshes.push(parts);
    }
    let materials = materials(path, &file.json, &mut left_out)?;
    let (things, frames) = file.tree(&mut left_out)?;
    let first = file.places(&things, file.seconds(frames[0]));
    let model = Model {
        things,
        materials,
        left_out: left_out.said(),
        files,
        frames,
        file: crate::File::Gltf(file),
        own_names: HashMap::new(),
    };
    Ok(model.settle(&first, &UPRIGHT))
}

/// Where the numbers of a file are, and the files: itself, and those beside it.
fn buffers(path: &Path, json: &Value, mut inside: Option<Bytes>) -> Result<(Vec<Bytes>, Vec<PathBuf>)> {
    let mut files = vec![path.to_path_buf()];
    let mut buffers = vec![];
    for buffer in list(json, "buffers") {
        buffers.push(match buffer.get("uri").and_then(Value::as_str) {
            Some(uri) => match uri.strip_prefix("data:") {
                Some(data) => Bytes::Here(written(data)?),
                None => {
                    let name = plain(uri);
                    let at = in_folder(path, &name)?;
                    files.push(at.clone());
                    match at.metadata() {
                        Ok(about) if about.is_file() => Bytes::In {
                            path: at,
                            from: 0,
                            many: about.len(),
                        },
                        _ => Bytes::Gone(name),
                    }
                }
            },
            None => inside.take().context("its numbers are missing")?,
        });
    }
    Ok((buffers, files))
}

/// A picture in the file by its name, as it was packed: PNG, JPEG or WebP.
pub(crate) fn picture(path: &Path, name: &str) -> Result<Vec<u8>> {
    let (json, inside) = head(path)?;
    let names = pictures(&json);
    let at = match name.trim() {
        "" => 0,
        name => (names.iter().position(|n| **n == *name))
            .with_context(|| format!("there is no picture {name} in it any more"))?,
    };
    let of = list(&json, "images").get(at).context("there is no picture in it")?;
    if let Some(uri) = of.get("uri").and_then(Value::as_str) {
        return match uri.strip_prefix("data:") {
            Some(data) => written(data),
            None => Ok(std::fs::read(in_folder(path, &plain(uri))?)?),
        };
    }
    let is_damaged = "it is damaged: a picture is missing";
    let view = index(of, "bufferView").and_then(|v| list(&json, "bufferViews").get(v));
    let view = view.context(is_damaged)?;
    let (buffers, _) = buffers(path, &json, inside)?;
    let buffer = index(view, "buffer").and_then(|b| buffers.get(b)).context(is_damaged)?;
    buffer.read(
        whole(view, "byteOffset").unwrap_or(0),
        whole(view, "byteLength").unwrap_or(0),
    )
}

/// What its pictures are called: each otherwise.
fn pictures(json: &Value) -> Vec<Arc<str>> {
    let mut known = Names::default();
    let all = list(json, "images").iter();
    all.map(|image| {
        known.free(
            called(image)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or("picture"),
        )
    })
    .collect()
}

pub(crate) fn beside(path: &Path) -> Result<Vec<PathBuf>> {
    let (json, _) = head(path)?;
    let names = list(&json, "buffers").iter().filter_map(|b| b.get("uri")?.as_str());
    let names = names.filter(|uri| !uri.starts_with("data:"));
    names.map(|uri| in_folder(path, &plain(uri))).collect()
}

/// The text of a file, and where the numbers inside it are.
fn head(path: &Path) -> Result<(Value, Option<Bytes>)> {
    let mut file = std::fs::File::open(path)?;
    let long = file.metadata()?.len();
    let mut first = [0u8; 12];
    let is_short = || anyhow!("it is cut short");
    if long < 12 {
        bail!("it is empty or cut short");
    }
    file.read_exact(&mut first)?;
    let number = |bytes: &[u8], i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("four of them"));
    let (text, inside) = if first[..4] == MAGIC {
        let version = number(&first, 4);
        ensure!(version == 2, "it is glTF {version}, and only 2 can be read");
        ensure!(u64::from(number(&first, 8)) <= long, is_short());
        let mut chunk = [0u8; 8];
        file.read_exact(&mut chunk).map_err(|_| is_short())?;
        ensure!(&chunk[4..] == b"JSON", "it is damaged: it begins without its text");
        let many = u64::from(number(&chunk, 0));
        ensure!(20 + many <= long, is_short());
        let mut text = vec![0; many as usize];
        file.read_exact(&mut text)?;
        let mut inside = None;
        if file.read_exact(&mut chunk).is_ok() && &chunk[4..] == b"BIN\0" {
            let from = 28 + many;
            let many = u64::from(number(&chunk, 0));
            ensure!(from + many <= long, is_short());
            inside = Some(Bytes::In {
                path: path.into(),
                from,
                many,
            });
        }
        (text, inside)
    } else {
        file.seek(SeekFrom::Start(0))?;
        let mut text = vec![];
        file.read_to_end(&mut text)?;
        (text, None)
    };
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
    let json = serde_json::from_slice(text).map_err(|e| anyhow!("its text is damaged at line {}", e.line()))?;
    Ok((json, inside))
}

/// Bytes that are written in the text itself, behind what they are.
fn written(data: &str) -> Result<Vec<u8>> {
    let (_, data) = data
        .split_once(";base64,")
        .context("its numbers are written in an unknown way")?;
    let way = base64::engine::general_purpose::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    way.decode(data).map_err(|_| anyhow!("its numbers are damaged"))
}

/// A name without `%20` and the like.
fn plain(uri: &str) -> String {
    let mut bytes = Vec::with_capacity(uri.len());
    let mut left = uri.as_bytes();
    while let [first, rest @ ..] = left {
        let digits = rest.get(..2).and_then(|two| std::str::from_utf8(two).ok());
        let byte = digits.and_then(|two| u8::from_str_radix(two, 16).ok());
        left = match byte.filter(|_| *first == b'%') {
            Some(byte) => {
                bytes.push(byte);
                &rest[2..]
            }
            None => {
                bytes.push(*first);
                rest
            }
        };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn materials(path: &Path, json: &Value, left: &mut Left) -> Result<Vec<Material>> {
    let mut known = Names::default();
    let names = pictures(json);
    let mut shown = |of: Option<&Value>, channel: Channel| -> Result<Option<Shown>> {
        let Some(texture) = of.and_then(|of| list(json, "textures").get(index(of, "index")?)) else {
            return Ok(None);
        };
        let webp = extension(texture, "EXT_texture_webp").and_then(|t| index(t, "source"));
        let Some(image) = webp.or(index(texture, "source")) else {
            left.others.insert("pictures packed for a graphics card (KTX2)");
            return Ok(None);
        };
        let of = list(json, "images").get(image);
        let of = of.context("it is damaged: a picture is missing")?;
        let uri = of
            .get("uri")
            .and_then(Value::as_str)
            .filter(|uri| !uri.starts_with("data:"));
        let Ok(file) = uri.map_or(Ok(path.into()), |uri| in_folder(path, &plain(uri))) else {
            left.others.insert("pictures outside the folder of the model");
            return Ok(None);
        };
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
        }))
    };
    let mut all = vec![];
    for m in list(json, "materials") {
        let none = &Value::Null;
        let surface = m.get("pbrMetallicRoughness").unwrap_or(none);
        let more = |name: &str| extension(m, name).unwrap_or(none);
        let coat = more("KHR_materials_clearcoat");
        let glow = numbers(m, "emissiveFactor", [0.0; 3]);
        let brighter = glow.into_iter().fold(1.0, f64::max); // what a color can't hold
        let [r, g, b, opacity] = numbers(surface, "baseColorFactor", [1.0; 4]);
        all.push(Material {
            name: known.free(called(m).unwrap_or("material")),
            color: [r, g, b].map(|x| x as f32),
            opacity,
            see_through: match m.get("alphaMode").and_then(Value::as_str) {
                Some("BLEND") => SeeThrough::Mixed,
                Some("MASK") => SeeThrough::Cut(number(m, "alphaCutoff", 0.5)),
                _ => SeeThrough::No,
            },
            metallic: number(surface, "metallicFactor", 1.0),
            roughness: number(surface, "roughnessFactor", 1.0),
            // less than 1 is no glass there is: some write 0 for "mirrors everything"
            ior: Some(number(more("KHR_materials_ior"), "ior", 1.5))
                .filter(|x| *x >= 1.0)
                .unwrap_or(1.5),
            clear: number(more("KHR_materials_transmission"), "transmissionFactor", 0.0),
            coat: number(coat, "clearcoatFactor", 0.0),
            coat_roughness: number(coat, "clearcoatRoughnessFactor", 0.0),
            glow: glow.map(|x| (x / brighter) as f32),
            glow_strength: brighter * number(more("KHR_materials_emissive_strength"), "emissiveStrength", 1.0),
            bump: m.get("normalTexture").map_or(1.0, |n| number(n, "scale", 1.0)),
            color_picture: shown(surface.get("baseColorTexture"), Channel::All)?,
            rough_picture: shown(surface.get("metallicRoughnessTexture"), Channel::Green)?,
            upside_down: false,
            metal_picture: shown(surface.get("metallicRoughnessTexture"), Channel::Blue)?,
            opacity_picture: None,
            normal_picture: shown(m.get("normalTexture"), Channel::All)?,
            height_picture: None,
            glow_picture: shown(m.get("emissiveTexture"), Channel::All)?,
        });
    }
    Ok(all)
}

/// What of a file nobody gets to see.
#[derive(Default)]
struct Left {
    /// What one is called, what many are, and how many.
    counted: Vec<(&'static str, &'static str, usize)>,
    others: BTreeSet<&'static str>,
}

impl Left {
    fn look(&mut self, json: &Value) {
        let lights = extension(json, "KHR_lights_punctual").map_or(0, |e| list(e, "lights").len());
        self.counted = vec![
            ("camera", "cameras", list(json, "cameras").len()),
            ("light", "lights", lights),
            (
                "other scene in it",
                "other scenes in it",
                list(json, "scenes").len().saturating_sub(1),
            ),
        ];
        let used = list(json, "extensionsUsed");
        if used.iter().any(|e| e == "EXT_mesh_gpu_instancing") {
            self.others.insert("copies made on the card, of which one is shown");
        }
    }

    fn said(self) -> Vec<String> {
        let counted = self.counted.iter().filter(|(.., many)| *many > 0);
        let counted = counted.map(|(one, all, many)| format!("{many} {}", if *many == 1 { one } else { all }));
        counted.chain(self.others.iter().map(|o| (*o).to_owned())).collect()
    }
}

impl File {
    // What is in it

    fn part(&self, of: &Value, left: &mut Left) -> Result<Part> {
        let has = of.get("attributes").unwrap_or(&Value::Null);
        let mode = whole(of, "mode").unwrap_or(4);
        let form = match mode {
            0 => Form::Dots,
            1..=3 => Form::Curves,
            4..=6 => Form::Faces,
            _ => bail!("it is damaged: a part of a mesh is neither triangles nor lines nor points"),
        };
        if has.get("COLOR_0").is_some() {
            left.others.insert("the colors of its points");
        }
        if has.get("TEXCOORD_1").is_some() {
            left.others.insert("texture coordinates beside the first ones");
        }
        let material = index(of, "material");
        let all = list(&self.json, "materials");
        let of_it = match material {
            Some(i) => all.get(i).context("it is damaged: a material is missing")?,
            None => &Value::Null,
        };
        let (set, flat, same) = flat_map(of_it);
        if !same {
            left.others
                .insert("that pictures of a material lie in different ways: all lie as the first one");
        }
        let joints = (0..).map_while(|i| {
            let [joints, weights] = ["JOINTS", "WEIGHTS"].map(|what| index(has, &format!("{what}_{i}")));
            Some([joints?, weights?])
        });
        let shapes = list(of, "targets").iter();
        Ok(Part {
            form,
            mode,
            points: index(has, "POSITION").context("a part of a mesh has no points")?,
            corners: index(of, "indices"),
            normals: index(has, "NORMAL"),
            uv: index(has, &format!("TEXCOORD_{set}")).map(|uv| (uv, flat)),
            material,
            joints: joints.collect(),
            shapes: shapes.map(|s| [index(s, "POSITION"), index(s, "NORMAL")]).collect(),
        })
    }

    fn many(&self, accessor: usize) -> u64 {
        let all = list(&self.json, "accessors");
        all.get(accessor).and_then(|a| whole(a, "count")).unwrap_or(0)
    }

    fn size(&self, part: &Part) -> Size {
        let points = self.many(part.points);
        let given = part.corners.map_or(points, |c| self.many(c));
        let (corners, faces) = match part.mode {
            0 => (0, 0),
            1 => (given, given / 2),
            2 => (given.saturating_add(1), 1),
            3 => (given, 1),
            4 => (given, given / 3),
            _ => (given.saturating_mul(3), given),
        };
        Size { points, corners, faces }
    }

    /// Its nodes, parents first, and the frames between which they move.
    fn tree(&mut self, left: &mut Left) -> Result<(Vec<Thing>, [f64; 2])> {
        let nodes = list(&self.json, "nodes");
        let mut parent = vec![None; nodes.len()];
        for (i, node) in nodes.iter().enumerate() {
            for child in list(node, "children") {
                let child = child
                    .as_u64()
                    .map(|c| c as usize)
                    .filter(|c| *c < nodes.len() && *c != i);
                let child = child.context("it is damaged: a part of its tree is missing")?;
                ensure!(
                    parent[child].is_none(),
                    "it is damaged: a part of its tree hangs in two places"
                );
                parent[child] = Some(i);
            }
        }
        let scene = index(&self.json, "scene").unwrap_or(0);
        let roots: Vec<usize> = match list(&self.json, "scenes").get(scene) {
            Some(scene) => list(scene, "nodes")
                .iter()
                .filter_map(Value::as_u64)
                .map(|i| i as usize)
                .collect(),
            None => (0..nodes.len()).filter(|i| parent[*i].is_none()).collect(),
        };
        ensure!(
            roots.iter().all(|r| *r < nodes.len()),
            "it is damaged: a part of its tree is missing"
        );

        let (mut tracks, frames) = self.tracks(left)?;
        let mut known = Names::default();
        let (mut things, mut made, mut place_of) = (Vec::<Thing>::new(), vec![], HashMap::new());
        let mut left: Vec<usize> = roots.into_iter().rev().collect();
        while let Some(i) = left.pop() {
            let node = &nodes[i];
            ensure!(
                place_of.insert(i, things.len()).is_none(),
                "it is damaged: its tree runs in a circle"
            );
            let children = list(node, "children").iter().rev();
            left.extend(children.filter_map(Value::as_u64).map(|c| c as usize));
            let mesh = index(node, "mesh");
            let parts = match mesh {
                Some(m) => self.meshes.get(m).context("it is damaged: a mesh is missing")?,
                None => &vec![],
            };
            let size = parts.iter().map(|p| self.size(p)).fold(Size::default(), |a, b| Size {
                points: a.points.saturating_add(b.points),
                corners: a.corners.saturating_add(b.corners),
                faces: a.faces.saturating_add(b.faces),
            });
            let own = ["translation", "rotation", "scale"].map(|what| tracks.remove(&(i, what)));
            let weighs = tracks.remove(&(i, "weights"));
            let before = parent[i].and_then(|p| place_of.get(&p)).copied();
            let name = called(node).map_or_else(|| format!("node_{i}"), str::to_owned);
            things.push(Thing {
                own_name: known.free(&name),
                spare: false,
                bends: false,
                plain: false,
                name: name.into(),
                parent: before,
                moves: own.iter().any(Option::is_some) || before.is_some_and(|p| things[p].moves),
                size,
            });
            let shapes = parts.iter().map(|p| p.shapes.len()).max().unwrap_or(0);
            let of_mesh = mesh
                .and_then(|m| list(&self.json, "meshes").get(m))
                .unwrap_or(&Value::Null);
            let weights = [node, of_mesh]
                .into_iter()
                .map(|of| list(of, "weights"))
                .find(|w| !w.is_empty());
            let mut weights: Vec<f64> = weights.unwrap_or_default().iter().filter_map(Value::as_f64).collect();
            weights.resize(shapes, 0.0);
            if let Some(track) = weighs.as_ref().filter(|_| mesh.is_some()) {
                ensure!(
                    track.wide == shapes,
                    "it is damaged: a mesh has {shapes} shapes, and {} numbers say how much they count",
                    track.wide
                );
            }
            made.push(Node {
                place: match list(node, "matrix").len() {
                    16 => {
                        let all: [f64; 16] = numbers(node, "matrix", [0.0; 16]);
                        std::array::from_fn(|r| std::array::from_fn(|c| all[4 * c + r]))
                    }
                    _ => NONE,
                },
                at: numbers(node, "translation", [0.0; 3]),
                turn: numbers(node, "rotation", [0.0, 0.0, 0.0, 1.0]),
                size: numbers(node, "scale", [1.0; 3]),
                tracks: own,
                mesh,
                skin: index(node, "skin").filter(|_| mesh.is_some()),
                weights,
                weighs,
            });
        }

        let mut skins = vec![];
        for skin in list(&self.json, "skins") {
            let rest = match index(skin, "inverseBindMatrices") {
                Some(all) => self.floats(all, 16)?,
                None => vec![],
            };
            let mut joints = vec![];
            for (i, joint) in list(skin, "joints").iter().enumerate() {
                let thing = joint.as_u64().and_then(|j| place_of.get(&(j as usize)));
                let way: Place = match rest.as_chunks::<16>().0.get(i) {
                    Some(all) => std::array::from_fn(|r| std::array::from_fn(|c| f64::from(all[4 * c + r]))),
                    None if rest.is_empty() => NONE,
                    None => bail!("it is damaged: a skeleton lacks where its bones were"),
                };
                joints.push((*thing.context("it is damaged: a bone is missing")?, way));
            }
            skins.push(Skin { joints });
        }
        for (i, node) in made.iter().enumerate() {
            if let Some(skin) = node.skin {
                let skin = skins.get(skin).context("it is damaged: a skeleton is missing")?;
                // seen from itself it changes with its own place too: bones take it to where they are in the world
                let own = things[i].moves;
                things[i].moves = skin.joints.iter().any(|(joint, _)| things[*joint].moves);
                things[i].bends = own || things[i].moves;
            }
        }
        for (thing, node) in things.iter_mut().zip(&made) {
            let shaped = node.weighs.is_some() && node.mesh.is_some();
            thing.moves |= shaped;
            thing.bends |= shaped;
        }
        (self.nodes, self.skins) = (made, skins);
        Ok((things, frames))
    }

    /// What moves, by node and by what of it, and the frames from the first to the last.
    #[allow(clippy::type_complexity)]
    fn tracks(&self, left: &mut Left) -> Result<(HashMap<(usize, &'static str), Track>, [f64; 2])> {
        const KNOWN: [&str; 4] = ["translation", "rotation", "scale", "weights"];
        let mut tracks = HashMap::new();
        let (mut from, mut to) = (f64::INFINITY, 0f64);
        for animation in list(&self.json, "animations") {
            let samplers = list(animation, "samplers");
            for channel in list(animation, "channels") {
                let target = channel.get("target").unwrap_or(&Value::Null);
                let what = target.get("path").and_then(Value::as_str);
                let what = what.and_then(|what| KNOWN.into_iter().find(|known| *known == what));
                let (Some(node), Some(what)) = (index(target, "node"), what) else {
                    continue;
                };
                if tracks.contains_key(&(node, what)) {
                    left.others.insert("movements that move what an earlier one moves");
                    continue;
                }
                let sampler = index(channel, "sampler").and_then(|s| samplers.get(s));
                let accessors = sampler.and_then(|s| Some((s, index(s, "input")?, index(s, "output")?)));
                let (sampler, input, output) = accessors.context("it is damaged: a movement lacks its numbers")?;
                let times: Vec<f64> = self.floats(input, 1)?.into_iter().map(f64::from).collect();
                let in_order = times.is_sorted() && times.iter().all(|t| t.is_finite()) && !times.is_empty();
                ensure!(in_order, "it is damaged: the times of a movement are out of order");
                let how = match sampler.get("interpolation").and_then(Value::as_str) {
                    Some("STEP") => How::Steps,
                    Some("CUBICSPLINE") => How::Curves,
                    _ => How::Lines,
                };
                let each = times.len() * if how == How::Curves { 3 } else { 1 };
                let values = match what {
                    "weights" => self.floats(output, 1)?,
                    "rotation" => self.floats(output, 4)?,
                    _ => self.floats(output, 3)?,
                };
                let wide = values.len() / each;
                ensure!(
                    wide > 0 && wide * each == values.len(),
                    "it is damaged: a movement has too few numbers"
                );
                (from, to) = (from.min(times[0]), to.max(times[times.len() - 1]));
                let track = Track {
                    times,
                    values: values.into_iter().map(f64::from).collect(),
                    wide,
                    how,
                    turns: what == "rotation",
                };
                tracks.insert((node, what), track);
            }
        }
        if tracks.is_empty() {
            return Ok((tracks, [self.start; 2]));
        }
        let first = (from * self.fps + 1e-3).floor().max(0.0);
        let last = (to * self.fps - 1e-3).ceil().max(first);
        ensure!(
            last - first < MOST_FRAMES,
            "its movement is {} frames long, and at most {MOST_FRAMES} can be read",
            last - first + 1.0
        );
        Ok((tracks, [first, last].map(|frame| self.start + frame)))
    }

    // Numbers

    /// So many rows of `long` bytes each, and how far it is from one to the next.
    fn rows(&self, view: Option<usize>, offset: u64, long: u64, many: u64) -> Result<(Vec<u8>, usize)> {
        let view = view.and_then(|v| list(&self.json, "bufferViews").get(v));
        let view = view.context("it is damaged: a list of numbers is missing")?;
        let buffer = index(view, "buffer").and_then(|b| self.buffers.get(b));
        let step = whole(view, "byteStride").filter(|s| *s > 0).unwrap_or(long);
        let is_short = || anyhow!("it is cut short");
        ensure!(step >= long, "it is damaged: its numbers lie over each other");
        if many == 0 {
            return Ok((vec![], step as usize));
        }
        let at = whole(view, "byteOffset")
            .unwrap_or(0)
            .checked_add(offset)
            .ok_or_else(is_short)?;
        let all = (many - 1)
            .checked_mul(step)
            .and_then(|all| all.checked_add(long))
            .ok_or_else(is_short)?;
        let bytes = buffer
            .context("it is damaged: a list of numbers is missing")?
            .read(at, all)?;
        Ok((bytes, step as usize))
    }

    /// The numbers of an accessor one after the other, `wide` for each row, made by `read` from their bytes.
    fn all<T: Copy + Default>(
        &self,
        accessor: usize,
        wide: usize,
        read: impl Fn(u64, bool, &[u8]) -> T,
    ) -> Result<Vec<T>> {
        let of = list(&self.json, "accessors").get(accessor);
        let of = of.context("it is damaged: a list of numbers is missing")?;
        let many = whole(of, "count").unwrap_or(0);
        let kind = whole(of, "componentType").unwrap_or(0);
        let own = match of.get("type").and_then(Value::as_str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => 0,
        };
        ensure!(own == wide, "it is damaged: a list has other numbers than it says");
        let long = |kind: u64| match kind {
            5120 | 5121 => Ok(1),
            5122 | 5123 => Ok(2),
            5125 | 5126 => Ok(4),
            _ => Err(anyhow!("it is damaged: a list has unknown numbers")),
        };
        let normal = of.get("normalized") == Some(&Value::Bool(true));
        let each = long(kind)?;
        let row = each * wide;
        let into = |bytes: &[u8], step: usize, to: &mut dyn FnMut(usize, T)| {
            for (r, row) in bytes.chunks(step).enumerate() {
                for (i, one) in row[..each * wide].chunks_exact(each).enumerate() {
                    to(r * wide + i, read(kind, normal, one));
                }
            }
        };
        let mut all = match of.get("bufferView") {
            Some(view) => {
                let offset = whole(of, "byteOffset").unwrap_or(0);
                let (bytes, step) = self.rows(view.as_u64().map(|v| v as usize), offset, row as u64, many)?;
                let mut all = Vec::with_capacity(many as usize * wide);
                into(&bytes, step, &mut |_, x| all.push(x));
                all
            }
            None => {
                ensure!(
                    many.saturating_mul(wide as u64) <= MOST_NOTHING,
                    "it is damaged: a list of numbers is too long"
                );
                vec![T::default(); many as usize * wide]
            }
        };
        // some of them are others
        if let Some(sparse) = of.get("sparse") {
            let many = whole(sparse, "count").unwrap_or(0);
            let none = &Value::Null;
            let [which, values] = ["indices", "values"].map(|what| sparse.get(what).unwrap_or(none));
            let place = |of: &Value| (index(of, "bufferView"), whole(of, "byteOffset").unwrap_or(0));
            let kind = whole(which, "componentType").unwrap_or(0);
            let size = long(kind)?;
            let (view, offset) = place(which);
            let (bytes, step) = self.rows(view, offset, size as u64, many)?;
            let rows: Vec<usize> = bytes.chunks(step).map(|one| int(kind, &one[..size]) as usize).collect();
            let (view, offset) = place(values);
            let (bytes, step) = self.rows(view, offset, row as u64, many)?;
            ensure!(
                rows.iter().all(|r| *r < all.len() / wide),
                "it is damaged: a list of numbers is too short"
            );
            into(&bytes, step, &mut |i, x| all[rows[i / wide] * wide + i % wide] = x);
        }
        Ok(all)
    }

    fn floats(&self, accessor: usize, wide: usize) -> Result<Vec<f32>> {
        self.all(accessor, wide, |kind, normal, bytes| {
            if kind == 5126 {
                return f32::from_le_bytes(bytes.try_into().expect("four of them"));
            }
            let x = int(kind, bytes);
            let most = match kind {
                _ if !normal => return x as f32,
                5120 => i64::from(i8::MAX),
                5121 => i64::from(u8::MAX),
                5122 => i64::from(i16::MAX),
                _ => i64::from(u16::MAX),
            };
            (x as f32 / most as f32).max(-1.0)
        })
    }

    fn threes(&self, accessor: usize, many: usize) -> Result<Vec<[f32; 3]>> {
        let all = self.floats(accessor, 3)?;
        let all = all.as_chunks::<3>().0.to_vec();
        ensure!(
            all.len() == many,
            "it is damaged: its points have other numbers than they should"
        );
        Ok(all)
    }

    // What it looks like

    /// Where each thing stands.
    pub fn places(&self, things: &[Thing], seconds: f64) -> Vec<Place> {
        let mut all = Vec::with_capacity(things.len());
        for (thing, node) in things.iter().zip(&self.nodes) {
            let now = |i: usize| node.tracks[i].as_ref().map(|track: &Track| track.at(seconds));
            let three = |i: usize, without: V3| now(i).map_or(without, |v| [v[0], v[1], v[2]]);
            let turn = now(1).map_or(node.turn, |v| [v[0], v[1], v[2], v[3]]);
            let own = within(&node.place, &placed(three(0, node.at), turn, three(2, node.size)));
            all.push(within(thing.parent.map_or(&UPRIGHT, |p| &all[p]), &own));
        }
        all
    }

    pub fn seconds(&self, frame: f64) -> f64 {
        (frame - self.start) / self.fps
    }

    pub fn read(
        &self,
        model: &Model,
        frame: f64,
        chosen: &[bool],
        own: Option<bool>,
        each: &mut dyn FnMut(Piece) -> Result<()>,
    ) -> Result<()> {
        let seconds = self.seconds(frame);
        // what is seen from itself and hangs on no bones looks the same wherever it stands
        let has_bones = self
            .nodes
            .iter()
            .zip(chosen)
            .any(|(node, is)| *is && node.skin.is_some());
        let places = match own.is_some() && !has_bones {
            true => vec![NONE; self.nodes.len()],
            false => self.places(&model.things, seconds),
        };
        // what has no place in the first mesh of a thing comes behind all others
        for first in [true, false] {
            for (i, node) in self.nodes.iter().enumerate().filter(|(i, _)| chosen[*i]) {
                let Some(parts) = node.mesh.map(|m| &self.meshes[m]) else {
                    continue;
                };
                // seen from itself, or from the world
                let (place, from) = match own {
                    Some(true) => (NONE, places[i]),
                    Some(false) => (UPRIGHT, stands_as(&places[i], false, &UPRIGHT)),
                    None => (places[i], NONE),
                };
                let way = back(&from).unwrap_or(NONE);
                let solid = parts.iter().any(|p| p.form == Form::Faces);
                let bones = node.skin.map(|skin| {
                    let joints = self.skins[skin].joints.iter();
                    joints
                        .map(|(joint, rest)| within(&way, &within(&places[*joint], rest)))
                        .collect::<Vec<_>>()
                });
                let weights = node.weighs.as_ref().map(|track| track.at(seconds));
                let weights = weights.as_ref().unwrap_or(&node.weights);
                for (k, part) in parts.iter().enumerate() {
                    let is_first = if solid { part.form == Form::Faces } else { k == 0 };
                    if is_first == first {
                        let piece = self.piece(part, i, [&place, &way], bones.as_deref(), weights);
                        each(piece.with_context(|| format!("{}", model.things[i].name))?)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn piece(
        &self,
        part: &Part,
        thing: usize,
        [place, way]: [&Place; 2],
        bones: Option<&[Place]>,
        weights: &[f64],
    ) -> Result<Piece> {
        let many = self.many(part.points) as usize;
        ensure!(many < u32::MAX as usize, "it is cut short"); // no file is that long
        let mut points = self.threes(part.points, many)?;
        let mut normals = match part.normals.filter(|_| part.form == Form::Faces) {
            Some(normals) => self.threes(normals, many)?,
            None => vec![],
        };
        for (shape, weight) in part.shapes.iter().zip(weights).filter(|(_, w)| **w != 0.0) {
            for (moved, by) in [&mut points, &mut normals].into_iter().zip(shape) {
                let Some(by) = by.filter(|_| !moved.is_empty()) else {
                    continue;
                };
                for (p, by) in moved.iter_mut().zip(self.threes(by, many)?) {
                    *p = std::array::from_fn(|k| (f64::from(p[k]) + weight * f64::from(by[k])) as f32);
                }
            }
        }

        let mirrored = match bones.filter(|_| !part.joints.is_empty()) {
            Some(bones) => {
                self.bend(part, bones, &mut points, &mut normals)?;
                volume(way) < 0.0
            }
            None => {
                let upright = for_normals(place);
                for p in &mut points {
                    *p = stands(place, p.map(f64::from)).map(|x| x as f32);
                }
                normals
                    .iter_mut()
                    .for_each(|n| *n = unit(turned(&upright, n.map(f64::from))));
                volume(place) < 0.0
            }
        };

        let given: Vec<u32> = match part.corners {
            Some(corners) => self.all(corners, 1, |kind, _, bytes| int(kind, bytes) as u32)?,
            None => (0..many as u32).collect(),
        };
        ensure!(
            given.iter().all(|c| (*c as usize) < many),
            "it is damaged: it names points that are not there"
        );
        let (corners, curves) = joined(part.mode, given, mirrored);
        if part.form == Form::Dots && part.corners.is_some() {
            points = corners.iter().map(|c| points[*c as usize]).collect();
        }
        let uv = match part.uv {
            Some((uv, flat)) => {
                let all = self.floats(uv, 2)?;
                ensure!(
                    all.len() == 2 * many,
                    "it is damaged: it has too few texture coordinates"
                );
                let one = |[u, v]: &[f32; 2]| {
                    let [u, v] = [u, v].map(|x| f64::from(*x));
                    let [x, y] = flat.map(|row| row[0] * u + row[1] * v + row[2]);
                    [x as f32, (1.0 - y) as f32]
                };
                all.as_chunks::<2>().0.iter().map(one).collect()
            }
            None => vec![],
        };
        if part.form != Form::Faces {
            return Ok(Piece {
                thing,
                form: part.form,
                points,
                corners: if part.form == Form::Dots { vec![] } else { corners },
                materials: vec![(curves.len(), part.material)],
                many: curves,
                ..Piece::default()
            });
        }
        let each = || corners.iter().map(|c| *c as usize);
        Ok(Piece {
            thing,
            form: part.form,
            points,
            many: vec![],
            materials: vec![(corners.len() / 3, part.material)],
            normals: if normals.is_empty() {
                vec![]
            } else {
                each().map(|c| normals[c]).collect()
            },
            uv: if uv.is_empty() {
                vec![]
            } else {
                each().map(|c| uv[c]).collect()
            },
            corners,
        })
    }

    /// Takes points and normals along with bones.
    fn bend(&self, part: &Part, bones: &[Place], points: &mut [[f32; 3]], normals: &mut [[f32; 3]]) -> Result<()> {
        let mut by = vec![[[0.0; 4]; 3]; points.len()];
        let mut sums = vec![0.0; points.len()];
        for [joints, weights] in &part.joints {
            let joints = self.all(*joints, 4, |kind, _, bytes| int(kind, bytes) as usize)?;
            let weights = self.floats(*weights, 4)?;
            ensure!(
                [joints.len(), weights.len()] == [4 * points.len(); 2],
                "it is damaged: its points lack their bones"
            );
            for (i, (joint, weight)) in joints.into_iter().zip(weights).enumerate() {
                if weight == 0.0 {
                    continue;
                }
                let bone = bones.get(joint).context("it is damaged: a bone is missing")?;
                let weight = f64::from(weight);
                sums[i / 4] += weight;
                let rows = by[i / 4].as_flattened_mut().iter_mut().zip(bone.as_flattened());
                rows.for_each(|(to, from)| *to += weight * from);
            }
        }
        for (i, (by, sum)) in by.iter_mut().zip(sums).enumerate() {
            if sum > 0.0 {
                by.as_flattened_mut().iter_mut().for_each(|x| *x /= sum);
            }
            points[i] = stands(by, points[i].map(f64::from)).map(|x| x as f32);
            if let Some(n) = normals.get_mut(i) {
                *n = unit(turned(&for_normals(by), n.map(f64::from)));
            }
        }
        Ok(())
    }
}

/// Of little-endian bytes.
fn int(kind: u64, bytes: &[u8]) -> i64 {
    match (kind, bytes) {
        (5120, [a]) => i64::from(*a as i8),
        (5122, [a, b]) => i64::from(i16::from_le_bytes([*a, *b])),
        (_, bytes) => bytes.iter().rev().fold(0, |all, b| all << 8 | i64::from(*b)),
    }
}

/// The corners of triangles, of curves or of dots, and how many each curve has.
fn joined(mode: u64, given: Vec<u32>, mirrored: bool) -> (Vec<u32>, Vec<u32>) {
    let many = given.len();
    let mut triangles: Vec<[u32; 3]> = match mode {
        4 => given.as_chunks::<3>().0.to_vec(),
        5 => (0..many.saturating_sub(2))
            .map(|k| [k, k + 1 + k % 2, k + 2 - k % 2].map(|i| given[i]))
            .collect(),
        6 => (0..many.saturating_sub(2))
            .map(|k| [k + 1, k + 2, 0].map(|i| given[i]))
            .collect(),
        1 => return (given[..many / 2 * 2].to_vec(), vec![2; many / 2]),
        2 if many > 0 => {
            let back = given[0];
            return ([given, vec![back]].concat(), vec![many as u32 + 1]);
        }
        3 if many > 0 => return (given, vec![many as u32]),
        _ => return (given, vec![]),
    };
    if mirrored {
        triangles.iter_mut().for_each(|t| t.swap(0, 2)); // or it would be inside out
    }
    (triangles.into_flattened(), vec![])
}

/// Which texture coordinates the pictures of a material go by, how they lie on them, and whether all lie in that way.
fn flat_map(material: &Value) -> (u64, [[f64; 3]; 2], bool) {
    let surface = material.get("pbrMetallicRoughness").unwrap_or(&Value::Null);
    let pictures = [
        surface.get("baseColorTexture"),
        surface.get("metallicRoughnessTexture"),
        material.get("normalTexture"),
        material.get("emissiveTexture"),
    ];
    let way = |picture: &Value| {
        let moved = extension(picture, "KHR_texture_transform").unwrap_or(&Value::Null);
        let set = whole(moved, "texCoord").or(whole(picture, "texCoord")).unwrap_or(0);
        let [x, y] = numbers(moved, "offset", [0.0; 2]);
        let [wide, high] = numbers(moved, "scale", [1.0; 2]);
        let (sin, cos) = number(moved, "rotation", 0.0).sin_cos();
        (set, [[cos * wide, sin * high, x], [-sin * wide, cos * high, y]])
    };
    let mut ways = pictures.into_iter().flatten().map(way);
    let (set, flat) = ways.next().unwrap_or_else(|| way(&Value::Null));
    (set, flat, ways.all(|other| other == (set, flat)))
}
