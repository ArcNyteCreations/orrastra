// SPDX-License-Identifier: GPL-3.0-or-later
//! Materials in files of USD, as the plain list of nodes that MaterialX files give too. A stage is put together as USD does it: with the
//! files that it takes in, and the variants that are chosen in it.

mod out;

use std::collections::HashMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use openusd::ar::{Asset, DefaultResolver, ResolvedPath, Resolver};
use openusd::pcp::CompositionDiagnostic as Lack;
use openusd::sdf::{AbstractData, Layer, Path as At, copy_spec};
use openusd::usd::{Attribute, Prim, PrimPredicate, Stage, StagePopulationMask};
use openusd::vt::Value;

pub use out::written;

use crate::mtlx::{DEEPEST, From, Input, Recipe, Recipes, Told, has_room};

pub const ENDINGS: [&str; 4] = ["usdz", "usd", "usda", "usdc"];
/// A file is held in memory as a whole.
const MOST_BYTES: u64 = 4 << 30;
/// A city has the material of a window ten thousand times, a mistake in a file more.
const MOST_MATERIALS: usize = 100_000;

pub fn is_usd(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known))
}

/// Files that a stage names are looked for on this computer, and never asked of a server that only the file names: that would tell it who
/// asks.
struct Near {
    files: DefaultResolver,
    /// The server the file itself lies on.
    server: Option<String>,
    /// The folders above the file: where each really lies, and what it is called in the name that the file was opened by. A drive can
    /// stand for a server, and a link for another folder.
    folders: Vec<(PathBuf, PathBuf)>,
}

fn server(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let rest = path.strip_prefix("//")?;
    let rest = match rest.strip_prefix("?/") {
        Some(drive) if drive.as_bytes().get(1) == Some(&b':') => return None,
        Some(long) => long.strip_prefix("UNC/").unwrap_or(long),
        None => rest,
    };
    Some(rest.split('/').next().unwrap_or_default().to_lowercase())
}

/// Windows gives back the whole name of a file as `\\?\C:\a.usd`, which no person writes and few programs take.
fn plain(path: String) -> String {
    match path.strip_prefix(r"\\?\") {
        // a longer one is found only so
        _ if path.len() >= 260 => path,
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_owned(),
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => path,
        },
        None => path,
    }
}

impl Near {
    fn new(path: &str) -> Near {
        let really = |folder: &Path| Some(plain(folder.canonicalize().ok()?.to_str()?.to_owned()).into());
        let folders = Path::new(path).ancestors().skip(1);
        let folders = folders.filter_map(|f| Some((really(f)?, f.to_owned())));
        Near {
            files: DefaultResolver::new(),
            server: server(path),
            folders: folders
                .filter(|(really, said): &(PathBuf, PathBuf)| really != said)
                .collect(),
        }
    }

    /// The name of a file in the way the person named the first one.
    fn as_opened(&self, path: String) -> String {
        let path = plain(path);
        let named = |(really, said): &(PathBuf, PathBuf)| {
            let rest = Path::new(&path).strip_prefix(really).ok()?;
            Some(said.join(rest).to_str()?.to_owned())
        };
        self.folders.iter().find_map(named).unwrap_or(path)
    }

    fn may(&self, path: &str) -> bool {
        !path.contains("://") && (server(path).is_none() || server(path) == self.server)
    }
}

impl Resolver for Near {
    fn create_identifier(&self, path: &str, anchor: Option<&ResolvedPath>) -> String {
        match self.may(path) {
            true => self.as_opened(self.files.create_identifier(path, anchor)),
            false => path.to_owned(),
        }
    }

    fn resolve(&self, path: &str) -> Option<ResolvedPath> {
        let found = self.may(path).then(|| self.files.resolve(path))??;
        Some(match found.to_str() {
            Some(said) => ResolvedPath::new(self.as_opened(said.to_owned())),
            None => found,
        })
    }

    fn resolve_for_new_asset(&self, _: &str) -> Option<ResolvedPath> {
        None // nothing is written
    }

    fn open_asset(&self, path: &ResolvedPath) -> io::Result<Box<dyn Asset>> {
        let refused = |why: &str| Err(io::Error::new(io::ErrorKind::PermissionDenied, why.to_owned()));
        if !self.may(&path.to_string_lossy()) {
            return refused("it lies on a server that only the file names");
        }
        let asset = self.files.open_asset(path)?;
        match asset.size()? <= MOST_BYTES {
            true => Ok(asset),
            false => refused("it is larger than 4 GB"),
        }
    }

    fn is_context_dependent_path(&self, path: &str) -> bool {
        self.files.is_context_dependent_path(path)
    }

    fn in_memory_identifier<'a>(&self, path: &'a str) -> std::borrow::Cow<'a, str> {
        self.files.in_memory_identifier(path)
    }
}

/// The materials of a file. `known`: whether a shader can be shown by its name; of a material with another one its text comes along.
pub fn recipes(path: &Path, known: fn(&str) -> bool) -> Result<Recipes> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let size = std::fs::metadata(path)
        .with_context(|| format!("{name} can't be read"))?
        .len();
    ensure!(size <= MOST_BYTES, "{name} is larger than 4 GB");
    // a broken file must not end more than this
    let read = catch_unwind(AssertUnwindSafe(|| read(path, known)));
    let read = read.unwrap_or_else(|_| bail!("it is broken"));
    read.with_context(|| format!("{name} can't be read as USD"))
}

fn open(path: &str, only: Option<StagePopulationMask>) -> Result<Stage> {
    let mut stage = Stage::builder().resolver(Near::new(path));
    if let Some(only) = only {
        stage = stage.mask(only);
    }
    Ok(stage.open(path)?)
}

fn read(path: &Path, known: fn(&str) -> bool) -> Result<Recipes> {
    let path = path.to_string_lossy();
    let stage = open(&path, None)?;
    let mut all = vec![];
    stage.traverse(PrimPredicate::DEFAULT_PROXIES, |at| {
        let is_one = || stage.prim(at.clone()).ok()?.type_name().ok()?;
        if all.len() < MOST_MATERIALS && is_one().is_some_and(|kind| kind.as_str() == "Material") {
            all.push(at.clone());
        }
    })?;
    let meters = stage.stage_metadata("metersPerUnit")?;
    let meters = meters.and_then(|m| numbers(&m)).and_then(|m| m.first().copied());
    let meters = meters.filter(|m| m.is_finite() && *m > 0.0).unwrap_or(0.01);
    let maker = stage.stage_metadata("documentation")?.and_then(|m| words(&m));
    let mut reads = Reads {
        stage: &stage,
        nodes: vec![],
        known: HashMap::new(),
        unit: unit(meters),
        deep: 0,
        first: 0,
    };
    let mut materials: Vec<Recipe> = vec![];
    let mut seen: HashMap<String, Vec<String>> = HashMap::new();
    let mut wrong: Option<(usize, anyhow::Error)> = None;
    let mut strange = vec![];
    for at in all {
        let material = stage.prim(at.clone())?;
        let before = reads.nodes.len();
        (reads.deep, reads.first) = (0, before);
        let recipe = match reads.material(&material, known) {
            Ok(recipe) => recipe,
            // the others are whole
            Err(why) => {
                reads.forget(before);
                wrong.get_or_insert((0, why)).0 += 1;
                continue;
            }
        };
        // what is there many times, for each thing it is on, is one
        let same = said(&reads.nodes, before, &recipe);
        let alike = seen.entry(recipe.name.to_string()).or_default();
        if alike.contains(&same) {
            reads.forget(before);
            continue;
        }
        alike.push(same);
        if !(recipe.surface).is_some_and(|at| known(&reads.nodes[at].kind)) {
            strange.push((materials.len(), at));
        }
        materials.push(recipe);
    }
    if materials.is_empty()
        && let Some((_, why)) = wrong
    {
        return Err(why);
    }
    // without their text they are still there
    for (at, text) in texts(&path, &strange).unwrap_or_default() {
        materials[at].text = text.into();
    }
    let mut nodes = reads.nodes;
    if maker.is_some_and(|m| m.starts_with("Blender")) {
        // it writes the strength of a glow as it is, where the standard counts a white screen as 1000
        for node in nodes.iter_mut().filter(|n| n.kind == "open_pbr_surface") {
            for input in node.inputs.iter_mut().filter(|i| i.name == "emission_luminance") {
                if let From::Value(said) = &mut input.from
                    && let Ok(much) = said.parse::<f64>()
                {
                    *said = (much * 1000.0).to_string();
                }
            }
        }
    }
    let mut names: Vec<String> = vec![];
    for lack in stage.composition_errors() {
        let (file, there) = match &lack {
            Lack::MalformedLayer { asset_path, .. } => (asset_path, true),
            Lack::UnresolvedLayer { asset_path, .. } => (asset_path, false),
            _ => continue,
        };
        if names.contains(file) {
            continue;
        }
        names.push(file.clone());
        // Pixar's own reader takes files of MaterialX in where a stage names them
        let is_recipe = Path::new(file)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mtlx"));
        if there
            && is_recipe
            && let Ok(more) = Recipes::open(Path::new(file))
        {
            names.pop();
            taken_in(&mut nodes, &mut materials, more, Path::new(file));
        }
    }
    Ok(Recipes {
        nodes,
        materials,
        names,
        meters,
        left_out: wrong.map(|(many, why)| (many, why.to_string())),
    })
}

/// Materials as files of their own, by their numbers. The stage is put together only once for all of them, and only where they lie.
fn texts(path: &str, of: &[(usize, At)]) -> Result<Vec<(usize, String)>> {
    if of.is_empty() {
        return Ok(vec![]);
    }
    let stage = open(
        path,
        Some(StagePopulationMask::new(of.iter().map(|(_, at)| at.clone()))?),
    )?;
    let flat = stage.flatten()?;
    let (flat, root) = (flat.data(), At::abs_root());
    let meters = flat.try_field(&root, "metersPerUnit")?;
    let mut all = vec![];
    for (number, at) in of {
        let Some(from) = whole(flat, at) else { continue };
        let Some(name) = at.name() else { continue };
        let mut alone = Layer::new_anonymous("material");
        let to = root.append_path(name)?;
        alone.edit(|edit| {
            copy_spec(flat, &from, edit.data_mut(), &to)?;
            if let Some(meters) = &meters {
                edit.data_mut()
                    .set_field(&root, "metersPerUnit", meters.clone().into_owned());
            }
            edit.set_default_prim(name)
        })?;
        all.push((*number, alone.export_to_string()?));
    }
    Ok(all)
}

/// Where a thing lies in a flattened stage: what is in an instance is there only once, at the place that the instance names.
fn whole(flat: &dyn AbstractData, at: &At) -> Option<At> {
    let mut at = at.clone();
    for _ in 0..DEEPEST {
        if flat.has_spec(&at) {
            return Some(at);
        }
        let mut above = at.parent()?;
        while !flat.has_spec(&above) {
            above = above.parent()?;
        }
        let Value::ReferenceListOp(named) = flat.try_field(&above, "references").ok()??.into_owned() else {
            return None;
        };
        let once = named.flatten().into_iter().next()?.prim_path;
        at = at.replace_prefix(&above, &once)?;
    }
    None
}

fn taken_in(nodes: &mut Vec<Told>, materials: &mut Vec<Recipe>, more: Recipes, file: &Path) {
    let first = nodes.len();
    for mut node in more.nodes {
        for input in &mut node.inputs {
            match &mut input.from {
                From::Node(at, _) => *at += first,
                // as seen from that file
                From::Value(said) if input.gives == "filename" && !said.is_empty() => {
                    let folder = file.parent().unwrap_or(Path::new(""));
                    *said = folder.join(&*said).to_string_lossy().into_owned();
                }
                From::Value(_) => {}
            }
        }
        nodes.push(node);
    }
    for mut one in more.materials {
        one.surface = one.surface.map(|at| at + first);
        one.displacement = one.displacement.map(|at| at + first);
        materials.push(one);
    }
}

/// What a material is made of, to tell whether two are the same: places are counted from its first node.
fn said(nodes: &[Told], first: usize, of: &Recipe) -> String {
    use std::fmt::Write;
    let mut all = String::new();
    let near = |at: usize| at as i64 - first as i64;
    for node in &nodes[first..] {
        let _ = write!(all, "{} {}", node.kind, node.gives);
        for i in &node.inputs {
            let _ = write!(all, " {} {} {} ", i.name, i.gives, i.space);
            let _ = match &i.from {
                From::Value(said) => write!(all, "{said:?}"),
                From::Node(at, out) => write!(all, "{} {out}", near(*at)),
            };
        }
        all.push('\n');
    }
    let _ = write!(all, "{:?} {:?}", of.surface.map(near), of.displacement.map(near));
    all
}

fn unit(meters: f64) -> &'static str {
    let known = [
        (1.0, "meter"),
        (0.01, "centimeter"),
        (0.001, "millimeter"),
        (0.0254, "inch"),
        (0.3048, "foot"),
    ];
    let same = known.into_iter().find(|(m, _)| (m - meters).abs() < 1e-6 * m);
    same.map_or("", |(_, name)| name)
}

struct Reads<'a> {
    stage: &'a Stage,
    nodes: Vec<Told>,
    known: HashMap<At, usize>,
    unit: &'static str,
    deep: usize,
    /// How many nodes there were before the material that is read now.
    first: usize,
}

impl Reads<'_> {
    fn forget(&mut self, from: usize) {
        self.nodes.truncate(from);
        self.known.retain(|_, at| *at < from);
    }

    fn material(&mut self, material: &Prim, known: fn(&str) -> bool) -> Result<Recipe> {
        let mut outputs = vec![];
        for name in material.authored_property_names()? {
            if let Some(out) = name.as_str().strip_prefix("outputs:") {
                outputs.push(out.to_owned());
            }
        }
        // told in several ways, one for each renderer: that of MaterialX says most, and the plain one is for all
        let of = |what: &str| {
            let mut ways: Vec<&String> = (outputs.iter())
                .filter(|o| o.rsplit(':').next() == Some(what))
                .collect();
            ways.sort_by_key(|way| match way.split(':').next() {
                Some("mtlx") => 0,
                _ if *way == what => 1,
                _ => 2,
            });
            ways.into_iter().map(|way| format!("outputs:{way}")).collect::<Vec<_>>()
        };
        let mut surface = None;
        let mut way = String::new();
        for name in of("surface") {
            let Some((at, _)) = self.source(&material.attribute(name.as_str()))? else {
                continue;
            };
            let Some(at) = at else { continue };
            let is_known = known(&self.nodes[at].kind);
            if is_known || surface.is_none() {
                surface = Some(at);
                way = name.trim_end_matches("surface").to_owned();
            }
            if is_known {
                break;
            }
        }
        // the bumps belong to the same way of telling it
        let mut displacement = None;
        for name in of("displacement") {
            if name.starts_with(&way) && name.matches(':').count() == way.matches(':').count() {
                displacement = self.source(&material.attribute(name.as_str()))?.and_then(|(at, _)| at);
            }
        }
        if displacement == surface {
            displacement = None; // one shader gives both, and says itself how far
        }
        let said = material.metadata::<String>("displayName").ok().flatten();
        let name = said.filter(|s| !s.trim().is_empty());
        let name = name.unwrap_or_else(|| material.path().name().unwrap_or("material").to_owned());
        let volume = (of("volume").iter()).any(|v| {
            v.starts_with(&way) && (material.attribute(v.as_str()).connections()).is_ok_and(|c| !c.is_empty())
        });
        Ok(Recipe {
            name: name.as_str().into(),
            surface,
            displacement,
            left_out: if volume { vec!["volume".into()] } else { vec![] },
            text: "".into(),
        })
    }

    /// What gives an attribute its value when it is wired: a node and its output, or none of them and the attribute that has the value.
    fn source(&mut self, attribute: &Attribute) -> Result<Option<(Option<usize>, String)>> {
        let Some((prim, name)) = self.giver(attribute)? else {
            return Ok(None);
        };
        Ok(Some(match name.strip_prefix("outputs:") {
            Some(out) => {
                let out = if ["out", "result"].contains(&out) { "" } else { out };
                (Some(self.node(&prim)?), out.to_owned())
            }
            None => (None, prim.path().append_property(name.as_str())?.to_string()),
        }))
    }

    /// Follows wires through graphs in graphs, to the output of a shader or to an input with a value.
    fn giver(&self, attribute: &Attribute) -> Result<Option<(Prim, String)>> {
        let mut at = attribute.clone();
        let mut found = None;
        for _ in 0..DEEPEST {
            let Some(next) = at.connections()?.into_iter().next() else {
                return Ok(found);
            };
            let to = self.stage.attribute(next)?;
            let (prim, name) = (to.prim(), to.name().to_owned());
            let kind = prim.type_name()?;
            let Some(kind) = kind.as_ref().map(|k| k.as_str()) else {
                return Ok(found); // it names something that isn't there
            };
            if kind == "Shader" && name.starts_with("outputs:") {
                return Ok(Some((prim, name)));
            }
            if name.starts_with("inputs:") {
                found = Some((prim, name));
            }
            at = to;
        }
        bail!("its nodes go round in a circle")
    }

    /// A file that isn't there by its name alone, as one in many tiles: from the folder of the file that names it.
    fn beside(&self, attribute: &Attribute, said: String) -> String {
        let plain = |path: &str| path.starts_with(['/', '\\']) || path.contains(':') || path.is_empty();
        let sites = attribute.property_stack().unwrap_or_default();
        let by = sites
            .first()
            .map_or(String::new(), |site| site.layer.identifier().to_string());
        match Path::new(&by).parent() {
            Some(folder) if !plain(&said) && in_package(&by).is_none() => {
                folder.join(&said).to_string_lossy().into_owned()
            }
            _ => said,
        }
    }

    fn node(&mut self, prim: &Prim) -> Result<usize> {
        if let Some(at) = self.known.get(prim.path()) {
            return Ok(*at);
        }
        ensure!(self.deep < DEEPEST, "its nodes go round in a circle, or lie too deep");
        has_room(self.nodes.len(), self.first)?;
        self.deep += 1;
        let text = |name: &str| -> Option<String> {
            let value: Value = prim.attribute(name).get().ok()??;
            words(&value)
        };
        // a shader that stands in a file of its own is known by its name there
        let id = text("info:id")
            .or_else(|| text("info:mdl:sourceAsset:subIdentifier"))
            .or_else(|| text("info:sourceAsset:subIdentifier"))
            .unwrap_or_else(|| prim.path().name().unwrap_or_default().to_owned());
        let mut outputs = vec![];
        let mut inputs = vec![];
        for attribute in prim.authored_attributes()? {
            let name = attribute.name().to_owned();
            if name.starts_with("outputs:") {
                outputs.push(attribute.type_name()?.map_or("", |t| gives(t.as_str())));
            }
            let Some(name) = name.strip_prefix("inputs:") else {
                continue;
            };
            let kind = attribute.type_name()?.map_or("", |t| gives(t.as_str()));
            let mut input = Input {
                name: name.to_owned(),
                gives: kind.to_owned(),
                from: From::Value(String::new()),
                channels: String::new(),
                space: space(&attribute),
                unit: match name {
                    "transmission_depth" | "subsurface_radius" | "subsurface_scale" if kind == "float" => {
                        self.unit.into()
                    }
                    _ => String::new(),
                },
            };
            let source = match self.source(&attribute)? {
                Some((Some(at), out)) => {
                    input.from = From::Node(at, out);
                    inputs.push(input);
                    continue;
                }
                Some((None, at)) => {
                    let there = self.stage.attribute(at.as_str())?;
                    if input.space.is_empty() {
                        input.space = space(&there);
                    }
                    there
                }
                None => attribute,
            };
            // what moves stands still as it is at the first moment
            let mut value: Option<Value> = source.get()?;
            if value.is_none()
                && let Some(first) = source.time_sample_times()?.first()
            {
                value = source.get_at(openusd::usd::TimeCode::from(*first))?;
            }
            let Some(mut said) = value.as_ref().and_then(words) else {
                continue;
            };
            if let Some(Value::AssetPath(file)) = &value
                && file.resolved_path().is_none_or(str::is_empty)
            {
                said = self.beside(&source, said);
            }
            input.from = From::Value(said);
            inputs.push(input);
        }
        self.deep -= 1;
        let kind = kind(&id);
        if kind == "UsdUVTexture" {
            // what it does when nothing is said, which is another thing in MaterialX
            for (name, usual) in [("sourceColorSpace", "auto"), ("wrapS", "black"), ("wrapT", "black")] {
                if !inputs.iter().any(|i| i.name == name) {
                    inputs.push(Input {
                        name: name.into(),
                        gives: "string".into(),
                        from: From::Value(usual.into()),
                        channels: String::new(),
                        space: String::new(),
                        unit: String::new(),
                    });
                }
            }
        }
        self.nodes.push(Told {
            gives: match outputs[..] {
                [one] => one.to_owned(),
                _ => "multioutput".to_owned(),
            },
            kind,
            inputs,
        });
        self.known.insert(prim.path().clone(), self.nodes.len() - 1);
        Ok(self.nodes.len() - 1)
    }
}

fn space(attribute: &Attribute) -> String {
    let said = attribute.metadata::<openusd::tf::Token>("colorSpace").ok().flatten();
    said.map_or(String::new(), |t| t.as_str().to_owned())
}

/// What MaterialX calls a type of USD.
fn gives(kind: &str) -> &'static str {
    match kind {
        "float" | "double" | "half" => "float",
        "int" | "uint" | "int64" | "uint64" | "uchar" => "integer",
        "bool" => "boolean",
        "string" | "token" => "string",
        "asset" => "filename",
        _ if kind.ends_with("[]") => "",
        _ if kind.starts_with("color3") => "color3",
        _ if kind.starts_with("color4") => "color4",
        _ if kind.ends_with(['f', 'd', 'h']) || kind.ends_with(['2', '3', '4']) => {
            match kind.trim_end_matches(['f', 'd', 'h']).chars().last() {
                Some('2') => "vector2",
                Some('3') => "vector3",
                Some('4') if !kind.starts_with("matrix") => "vector4",
                _ => "",
            }
        }
        _ => "",
    }
}

/// The node behind the name of its definition: `ND_mix_color3_color3` is `mix`.
fn kind(id: &str) -> String {
    const TYPES: [&str; 22] = [
        "surfaceshader",
        "displacementshader",
        "volumeshader",
        "lightshader",
        "float",
        "color3",
        "color4",
        "vector2",
        "vector3",
        "vector4",
        "integer",
        "boolean",
        "string",
        "filename",
        "matrix33",
        "matrix44",
        "bsdf",
        "edf",
        "vdf",
        "BSDF",
        "EDF",
        "VDF",
    ];
    let Some(name) = id.strip_prefix("ND_") else {
        // USD says with the name what it reads, MaterialX with the type
        return match id.starts_with("UsdPrimvarReader") {
            true => "UsdPrimvarReader".into(),
            false => id.to_owned(),
        };
    };
    let mut parts: Vec<&str> = name.split('_').collect();
    let is_type = |part: &str| {
        TYPES.iter().any(|t| {
            let more = part.strip_prefix(t);
            more.is_some_and(|m| m.len() <= 2 && m.chars().all(|c| c.is_ascii_uppercase()))
        })
    };
    let is_version = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    while let [_, .., last] = parts[..]
        && (is_type(last) || is_version(last))
    {
        parts.pop();
    }
    if let ["logical", rest] = parts[..] {
        return rest.to_owned();
    }
    parts.join("_")
}

fn numbers(value: &Value) -> Option<Vec<f64>> {
    let said = words(value)?;
    said.split(',').map(|x| x.parse().ok()).collect()
}

/// A value as a MaterialX file would say it.
fn words(value: &Value) -> Option<String> {
    fn all<T: std::fmt::Display>(of: impl IntoIterator<Item = T>) -> Option<String> {
        let of: Vec<String> = of.into_iter().map(|x| x.to_string()).collect();
        Some(of.join(","))
    }
    match value {
        Value::Bool(x) => all([x]),
        Value::Uchar(x) => all([x]),
        Value::Int(x) => all([x]),
        Value::Uint(x) => all([x]),
        Value::Int64(x) => all([x]),
        Value::Uint64(x) => all([x]),
        Value::Half(x) => all([x]),
        Value::Float(x) => all([x]),
        Value::Double(x) => all([x]),
        Value::String(x) => Some(x.clone()),
        Value::Token(x) => Some(x.as_str().to_owned()),
        Value::AssetPath(x) => {
            let there = x.resolved_path().filter(|p| !p.is_empty());
            Some(there.unwrap_or_else(|| x.asset_path()).to_owned())
        }
        Value::Vec2h(x) => all([x.x, x.y]),
        Value::Vec2f(x) => all([x.x, x.y]),
        Value::Vec2d(x) => all([x.x, x.y]),
        Value::Vec3h(x) => all([x.x, x.y, x.z]),
        Value::Vec3f(x) => all([x.x, x.y, x.z]),
        Value::Vec3d(x) => all([x.x, x.y, x.z]),
        Value::Vec4h(x) => all([x.x, x.y, x.z, x.w]),
        Value::Vec4f(x) => all([x.x, x.y, x.z, x.w]),
        Value::Vec4d(x) => all([x.x, x.y, x.z, x.w]),
        _ => None,
    }
}

/// A picture that lies in a package, by the name that [`recipes`] gives it: `package.usdz[its name]`.
pub fn in_package(said: &str) -> Option<(&str, &str)> {
    let (package, rest) = said.split_once(".usdz[")?;
    Some((&said[..package.len() + 5], rest.strip_suffix(']')?))
}

pub(crate) fn picture(path: &Path, name: &str) -> Result<Vec<u8>> {
    /// As large as a file of its own may be, and not what a broken one says of itself.
    const MOST: u64 = 2 << 30;
    let mut package = zip::ZipArchive::new(io::BufReader::new(std::fs::File::open(path)?))?;
    let entry = package.by_name(name).map_err(|_| anyhow!("it has no {name}"))?;
    let mut bytes = vec![];
    io::Read::read_to_end(&mut io::Read::take(entry, MOST), &mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows each file seemed to lie on a server named `?`, and none could be read.
    #[test]
    fn a_drive_is_no_server() {
        for (path, on, said) in [
            (r"\\?\C:\a\b.usd", None, r"C:\a\b.usd"),
            (r"C:\a\b.usdz[c.png]", None, r"C:\a\b.usdz[c.png]"),
            ("/a/b.usd", None, "/a/b.usd"),
            (r"\\?\UNC\Far\a\b.usd", Some("far"), r"\\Far\a\b.usd"),
            (r"\\Far\a\b.usd", Some("far"), r"\\Far\a\b.usd"),
            (r"\\?\GLOBALROOT\a", Some("globalroot"), r"\\?\GLOBALROOT\a"),
        ] {
            assert_eq!((server(path).as_deref(), &*plain(path.to_owned())), (on, said));
        }
    }
}
