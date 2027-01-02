// SPDX-License-Identifier: GPL-3.0-or-later
//! FBX, as numbers or as text, and OBJ with its .mtl files. Both are read by ufbx, which takes a file in as a whole: what it says is
//! kept, the numbers can be let go and are read again when they are wanted.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File as Disk;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, anyhow, ensure};
use ufbx::{ErrorType, FileFormat, LoadOpts, MaterialMap, OpenFileCb, OpenFileType, SceneRoot, Stream, WrapMode};

use crate::place::{NONE, Place, back, for_normals, stands, turned, unit, volume, within};
use crate::{
    Channel, Form, Lies, MOST_FRAMES, Material, Model, Names, Outside, Piece, SeeThrough, Shown, Size, Thing,
    in_folder, stands_as,
};

/// A small file may take this much memory, a larger one so many times its size. What takes more was made to fill the memory.
const ENOUGH: usize = 1 << 30;
const TIMES: usize = 40;

pub(crate) struct File {
    path: PathBuf,
    fps: f64,
    held: Mutex<Held>,
    /// How much that is.
    bytes: AtomicU64,
}

#[derive(Default)]
struct Held {
    all: Option<Arc<Whole>>,
    /// As it is at a moment. Several often want the same one.
    moment: Option<(f64, Arc<SceneRoot>)>,
}

/// A file as it was read.
struct Whole {
    scene: SceneRoot,
    /// See [`along`].
    along: Vec<usize>,
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn is_obj(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj"))
}

/// The files beside one that it asked for.
#[derive(Default)]
struct Beside {
    all: Vec<PathBuf>,
    /// There was one outside its folder. That was not looked at.
    strayed: bool,
}

fn load(path: &Path, numbers: bool) -> Result<(SceneRoot, Beside)> {
    let file = Disk::open(path)?;
    let long = file.metadata()?.len();
    ensure!(long > 0, "it is empty");
    let most = usize::try_from(long)
        .unwrap_or(usize::MAX)
        .saturating_mul(TIMES)
        .max(ENOUGH);
    let beside = RefCell::new(Beside::default());
    // a file is asked only for what lies in its own folder: a name can also be that of a strange server
    let open = |_: &str, about: &ufbx::OpenFileInfo| {
        if about.type_ != OpenFileType::ObjMtl {
            return None;
        }
        let mut beside = beside.borrow_mut();
        let Ok(at) = in_folder(path, &String::from_utf8_lossy(&about.original_filename)) else {
            beside.strayed = true;
            return None;
        };
        beside.all.push(at.clone());
        at.is_file().then(|| Disk::open(&at).ok().map(Stream::File))?
    };
    let mut said = LoadOpts {
        ignore_geometry: !numbers,
        ignore_animation: !numbers,
        evaluate_skinning: numbers,
        load_external_files: true,
        ignore_missing_external_files: true,
        use_blender_pbr_material: true,
        generate_missing_normals: true,
        filename: path.to_string_lossy().into_owned().into(),
        file_size_estimate: long,
        open_file_cb: OpenFileCb::Ref(&open),
        file_format: if is_obj(path) { FileFormat::Obj } else { FileFormat::Fbx },
        target_axes: ufbx::axes_right_handed_z_up(),
        target_unit_meters: 1.0,
        obj_axes: ufbx::axes_right_handed_y_up(),
        obj_unit_meters: 1.0,
        ..LoadOpts::default()
    };
    said.temp_allocator.memory_limit = most;
    said.result_allocator.memory_limit = most;
    let scene = ufbx::load_stream(Stream::File(file), said).map_err(|e| wrong(&e, path))?;
    Ok((scene, beside.into_inner()))
}

fn wrong(e: &ufbx::Error, path: &Path) -> anyhow::Error {
    let kind = if is_obj(path) { "OBJ" } else { "FBX" };
    match e.type_ {
        ErrorType::EmptyFile => anyhow!("it is empty"),
        ErrorType::TruncatedFile | ErrorType::Io => anyhow!("it is cut short"),
        ErrorType::UnrecognizedFileFormat => anyhow!("it is no {kind} file"),
        ErrorType::UnsupportedVersion => anyhow!("it is from a version of {kind} that is too old"),
        ErrorType::OutOfMemory => anyhow!("there is too little memory for it"),
        ErrorType::MemoryLimit | ErrorType::AllocationLimit => {
            anyhow!("it is damaged: it says it holds far more than a file of its size can")
        }
        _ => anyhow!("it is damaged"),
    }
}

pub(crate) fn open(path: &Path, fps: f64) -> Result<Model> {
    let (scene, beside) = load(path, true)?;
    let mut left = Left::default();
    left.look(&scene);
    for file in beside.all.iter().filter(|file| !file.is_file()) {
        left.others
            .insert(format!("its materials, as {} is missing beside it", file_name(file)));
    }
    if beside.strayed {
        left.others
            .insert("its materials, as they are outside its folder".to_owned());
    }
    let (along, others) = along(&scene);
    left.count("other movement", "other movements", others);
    let moving = Moving::of(&scene, &along);
    let frames = moving.frames(fps.max(1e-6))?;
    let things = things(path, &scene, &moving, &mut left);
    let materials = scene.materials.iter().scan(Names::default(), |known, m| {
        Some(material(path, &scene, m, known, &mut left))
    });
    let materials = materials.collect();
    let mut files = vec![path.to_path_buf()];
    files.extend(beside.all);
    let at_first = match frames[1] > frames[0] {
        true => Some(moment(path, &scene, &along, frames[0] / fps.max(1e-6), false)?),
        false => None,
    };
    let (first, upright) = places(at_first.as_ref().unwrap_or(&scene));
    drop(at_first);
    let bytes = bytes(&scene);
    let file = File {
        bytes: bytes.into(),
        path: path.to_path_buf(),
        fps: fps.max(1e-6),
        held: Held {
            all: Some(Arc::new(Whole { scene, along })),
            moment: None,
        }
        .into(),
    };
    let model = Model {
        things,
        materials,
        left_out: left.said(),
        files,
        frames,
        file: crate::File::Fbx(file),
        own_names: HashMap::new(),
    };
    Ok(model.settle(&first, &upright))
}

/// Its nodes, parents first. The first one of the file is no thing: it only says which way is up.
fn things(path: &Path, scene: &SceneRoot, moving: &Moving, left: &mut Left) -> Vec<Thing> {
    let (mut things, mut known) = (Vec::<Thing>::new(), Names::default());
    // of several forms of one thing, made for different distances, the first is the finest
    let mut coarse = HashSet::new();
    for node in scene
        .nodes
        .iter()
        .filter(|n| n.attrib_type == ufbx::ElementType::LodGroup)
    {
        coarse.extend(node.children.iter().skip(1).map(|child| child.element.typed_id));
    }
    let (mut hidden, mut others) = (0, 0);
    for (i, node) in scene.nodes.iter().enumerate().skip(1) {
        let parent = node
            .parent
            .as_ref()
            .and_then(|p| (p.element.typed_id as usize).checked_sub(1));
        let parent = parent.filter(|p| *p + 1 < i);
        let over = parent.map(|p| &things[p]);
        let is_coarse = coarse.contains(&node.element.typed_id);
        let spare = !node.visible || is_coarse;
        if spare {
            *if is_coarse { &mut others } else { &mut hidden } += 1;
        }
        let mut size = Size::default();
        if let Some(mesh) = &node.mesh {
            size = Size {
                // a line or a dot has points of its own
                points: (mesh.num_vertices + 2 * mesh.num_line_faces + mesh.num_point_faces) as u64,
                corners: mesh.num_indices as u64,
                faces: mesh.num_faces as u64,
            };
        } else if let Some(line) = line_of(node) {
            size = Size {
                points: line.control_points.len() as u64,
                corners: line.point_indices.len() as u64,
                faces: line.segments.len() as u64,
            };
        }
        let name = match node.element.name.trim() {
            "" if is_obj(path) => path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            "" => format!("node_{i}"),
            name => name.to_owned(),
        };
        things.push(Thing {
            own_name: known.free(&name),
            bends: false,
            plain: false,
            name: name.into(),
            parent,
            moves: over.is_some_and(|p| p.moves) || moving.nodes.contains(&node.element.typed_id),
            spare: over.is_some_and(|p| p.spare) || spare,
            size,
        });
    }
    // what is bent goes where its bones go
    for (i, node) in scene.nodes.iter().enumerate().skip(1) {
        let Some(mesh) = &node.mesh else { continue };
        let bones = mesh.skin_deformers.iter().flat_map(|skin| skin.clusters.iter());
        let bones = bones.filter_map(|c| (c.bone_node.as_ref()?.element.typed_id as usize).checked_sub(1));
        let bent = bones.into_iter().any(|bone| things.get(bone).is_some_and(|t| t.moves));
        let channels = mesh.blend_deformers.iter().flat_map(|all| all.channels.iter());
        let shaped = channels
            .into_iter()
            .any(|c| moving.channels.contains(&c.element.typed_id));
        // seen from itself it changes with its own place too: bones take it to where they are in the world
        let is_held = !mesh.skin_deformers.is_empty() && things[i - 1].moves;
        things[i - 1].bends = bent || shaped || is_held;
        things[i - 1].moves |= bent || shaped;
    }
    left.count("hidden thing", "hidden things", hidden);
    left.count(
        "coarser form for greater distances",
        "coarser forms for greater distances",
        others,
    );
    things
}

fn line_of(node: &ufbx::Node) -> Option<&ufbx::LineCurve> {
    ufbx::as_line_curve(node.attrib.as_ref()?)
}

enum Moment {
    Still(Arc<Whole>),
    At(Arc<SceneRoot>),
}

/// The movements that go along with the one a file means: they leave alone what it moves, or move it just so. Some programs write one
/// for each object, with what is the same each time. Also how many there are besides.
fn along(scene: &SceneRoot) -> (Vec<usize>, usize) {
    let of = |layers: &ufbx::RefList<ufbx::AnimLayer>| layers.iter().map(|l| l.element.typed_id).collect::<Vec<_>>();
    let first = of(&scene.anim.layers);
    let (mut all, mut left, mut taken) = (vec![], 0, HashMap::new());
    taken.extend(curves(&scene.anim));
    for (i, stack) in scene.anim_stacks.iter().enumerate() {
        if of(&stack.layers) == first {
            continue;
        }
        let own: Vec<_> = curves(&stack.anim).collect();
        if own
            .iter()
            .any(|(what, how)| taken.get(what).is_some_and(|other| other != how))
        {
            left += 1;
        } else {
            taken.extend(own);
            all.push(i);
        }
    }
    (all, left)
}

/// What a movement says of what, as far as it can be told apart by.
type Curve = Option<(usize, [f64; 4])>;

fn curves(anim: &ufbx::Anim) -> impl Iterator<Item = ((u32, &str), [Curve; 3])> {
    let about = |c: &ufbx::AnimCurve| (c.keyframes.len(), [c.min_time, c.max_time, c.min_value, c.max_value]);
    let props = anim.layers.iter().flat_map(|layer| layer.anim_props.iter());
    props.map(move |p| {
        let curves = p.anim_value.curves.each_ref().map(|c| c.as_ref().map(|c| about(c)));
        ((p.element.element_id, &*p.prop_name), curves)
    })
}

/// All that moves in it.
fn anims<'a>(scene: &'a SceneRoot, along: &'a [usize]) -> impl Iterator<Item = &'a ufbx::Anim> {
    let more = along
        .iter()
        .filter_map(|i| scene.anim_stacks.get(*i).map(|stack| &*stack.anim));
    std::iter::once(&*scene.anim).chain(more)
}

/// A file as it is at a moment.
fn moment(path: &Path, scene: &SceneRoot, along: &[usize], seconds: f64, bent: bool) -> Result<SceneRoot> {
    let how = ufbx::EvaluateOpts {
        evaluate_skinning: bent,
        ..ufbx::EvaluateOpts::default()
    };
    if along.is_empty() {
        return ufbx::evaluate_scene(scene, &scene.anim, seconds, how).map_err(|e| wrong(&e, path));
    }
    // Movements can't be laid over each other, as one would add itself to the other. So what the others say goes in by itself.
    let (mut places, mut shapes) = (vec![], vec![]);
    for anim in anims(scene, along).skip(1) {
        let mut own = Moving::default();
        own.take(anim);
        for node in own.nodes.iter().filter_map(|n| scene.nodes.get(*n as usize)) {
            let transform = ufbx::evaluate_transform(anim, node, seconds);
            places.push(ufbx::TransformOverride {
                node_id: node.element.typed_id,
                transform,
            });
        }
        for channel in own
            .channels
            .iter()
            .filter_map(|c| scene.blend_channels.get(*c as usize))
        {
            shapes.push(ufbx::PropOverrideDesc {
                element_id: channel.element.element_id,
                prop_name: "DeformPercent".into(),
                value: ufbx::Vec4 {
                    x: 100.0 * ufbx::evaluate_blend_weight(anim, channel, seconds),
                    ..ufbx::Vec4::default()
                },
                ..ufbx::PropOverrideDesc::default()
            });
        }
    }
    places.sort_by_key(|p| p.node_id);
    places.dedup_by_key(|p| p.node_id);
    shapes.sort_by_key(|s| s.element_id);
    shapes.dedup_by_key(|s| s.element_id);
    let layers: Vec<u32> = scene.anim.layers.iter().map(|l| l.element.typed_id).collect();
    let anim = ufbx::AnimOpts {
        layer_ids: layers.into(),
        transform_overrides: places.into(),
        prop_overrides: shapes.into(),
        ..ufbx::AnimOpts::default()
    };
    let anim = ufbx::create_anim(scene, anim).map_err(|e| wrong(&e, path))?;
    ufbx::evaluate_scene(scene, &anim, seconds, how).map_err(|e| wrong(&e, path))
}

/// What the movements of a file move.
#[derive(Default)]
struct Moving {
    nodes: HashSet<u32>,
    channels: HashSet<u32>,
    /// From when to when.
    seconds: Option<[f64; 2]>,
}

impl Moving {
    fn of(scene: &SceneRoot, along: &[usize]) -> Moving {
        let mut all = Moving::default();
        anims(scene, along).for_each(|anim| all.take(anim));
        all
    }

    fn take(&mut self, anim: &ufbx::Anim) {
        let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
        for prop in anim.layers.iter().flat_map(|layer| layer.anim_props.iter()) {
            let moves = |c: &&ufbx::Ref<ufbx::AnimCurve>| {
                let bends = |k: &ufbx::Keyframe| k.left.dy != 0.0 || k.right.dy != 0.0;
                c.keyframes.len() > 1 && (c.min_value != c.max_value || c.keyframes.iter().any(bends))
            };
            let mut curves = prop.anim_value.curves.iter().flatten().filter(moves).peekable();
            if curves.peek().is_none() {
                continue;
            }
            match prop.element.type_ {
                ufbx::ElementType::Node => self.nodes.insert(prop.element.typed_id),
                ufbx::ElementType::BlendChannel => self.channels.insert(prop.element.typed_id),
                _ => continue,
            };
            for curve in curves {
                (from, to) = (from.min(curve.min_time), to.max(curve.max_time));
            }
        }
        if from > to {
            return;
        }
        if anim.time_end > anim.time_begin {
            (from, to) = (anim.time_begin, anim.time_end);
        }
        let [first, last] = self.seconds.unwrap_or([from, to]);
        self.seconds = Some([first.min(from), last.max(to)]);
    }

    /// The frames from the first to the last.
    fn frames(&self, fps: f64) -> Result<[f64; 2]> {
        let Some([from, to]) = self.seconds else {
            return Ok([0.0; 2]);
        };
        let first = (from * fps + 1e-3).floor();
        let last = (to * fps - 1e-3).ceil().max(first);
        ensure!(
            first.abs() < 1e9 && last - first < MOST_FRAMES,
            "its movement is {} frames long, and at most {MOST_FRAMES} can be read",
            last - first + 1.0
        );
        Ok([first, last])
    }
}

/// What of a file nobody gets to see.
#[derive(Default)]
struct Left {
    counted: Vec<String>,
    others: BTreeSet<String>,
}

impl Left {
    fn count(&mut self, one: &str, all: &str, many: usize) {
        if many > 0 {
            self.counted
                .push(format!("{many} {}", if many == 1 { one } else { all }));
        }
    }

    fn look(&mut self, scene: &SceneRoot) {
        self.count("camera", "cameras", scene.cameras.len());
        self.count("light", "lights", scene.lights.len());
        let bent = scene.nurbs_curves.len() + scene.nurbs_surfaces.len() + scene.nurbs_trim_surfaces.len();
        self.count("NURBS curve or surface", "NURBS curves and surfaces", bent);
        let mut is = |what: &str, is: bool| {
            if is {
                self.others.insert(what.to_owned());
            }
        };
        is(
            "the colors of its points",
            scene.meshes.iter().any(|m| m.vertex_color.exists),
        );
        is(
            "texture coordinates beside the first ones",
            scene.meshes.iter().any(|m| m.uv_sets.len() > 1),
        );
        let rounder = |m: &ufbx::Mesh| {
            let levels = m.subdivision_preview_levels.max(m.subdivision_render_levels);
            levels > 0 && m.subdivision_display_mode != ufbx::SubdivisionDisplayMode::Disabled
        };
        is(
            "the subdivision that rounds its faces",
            scene.meshes.iter().any(|m| rounder(m)),
        );
        is("movements kept in files beside it", !scene.cache_deformers.is_empty());
        is(
            "pictures laid over each other, of which one is shown",
            scene.textures.iter().any(|t| t.layers.len() > 1),
        );
        use ufbx::WarningType::{IndexClamped, MissingGeometryData, TruncatedArray};
        let odd = |w: &ufbx::Warning| [IndexClamped, MissingGeometryData, TruncatedArray].contains(&w.type_);
        // in an OBJ it is no damage that a line has no normals
        let is_fbx = scene.metadata.file_format == FileFormat::Fbx;
        is(
            "parts of it that are damaged",
            is_fbx && scene.metadata.warnings.iter().any(odd),
        );
    }

    fn said(self) -> Vec<String> {
        self.counted.into_iter().chain(self.others).collect()
    }
}

// What it looks like

fn material(path: &Path, scene: &SceneRoot, m: &ufbx::Material, known: &mut Names, left: &mut Left) -> Material {
    let pbr = &m.pbr;
    let number = |of: &MaterialMap, without: f64| {
        let is = of.has_value && !of.feature_disabled && of.value_vec4.x.is_finite();
        if is { of.value_vec4.x } else { without }
    };
    let color = |of: &MaterialMap, without: f64| match of.has_value {
        true => [of.value_vec4.x, of.value_vec4.y, of.value_vec4.z],
        false => [without; 3],
    };
    let mut shown = |of: &MaterialMap, channel: Channel| {
        let texture = of
            .texture
            .as_ref()
            .filter(|_| of.texture_enabled && !of.feature_disabled)?;
        shown(path, scene, texture, channel, left)
    };
    // a picture stands in place of the number, which many programs leave at 0 then
    let or_1 = |x: f64, picture: &Option<Shown>| if picture.is_some() { 1.0 } else { x };

    let color_picture = shown(&pbr.base_color, Channel::All);
    let base = color(&pbr.base_color, 0.8).map(|x| or_1(x * number(&pbr.base_factor, 1.0), &color_picture));
    let smooth = m.features.roughness_as_glossiness.enabled;
    let mut rough_picture = shown(&pbr.roughness, Channel::Red);
    let glossy = smooth || rough_picture.is_none();
    if let Some(gloss) = shown(&pbr.glossiness, Channel::Red).filter(|_| rough_picture.is_none()) {
        rough_picture = Some(gloss);
    }
    // the shine of old materials is no picture of roughness
    let is_new = m.features.pbr.enabled || m.shader_type == ufbx::ShaderType::BlenderPhong;
    let rough_picture = rough_picture.filter(|_| is_new);
    let upside_down = glossy && rough_picture.is_some();
    let metal_picture = shown(&pbr.metalness, Channel::Red);

    let [normal_picture, height_picture] = {
        let normal = shown(&m.fbx.normal_map, Channel::All).or_else(|| shown(&pbr.normal_map, Channel::All));
        let bump = shown(&m.fbx.bump, Channel::All);
        // what is given as bumps is most often a picture of normals, as most programs write no other
        let is_height = |of: &Shown| {
            let name = of
                .inside
                .as_deref()
                .map_or_else(|| file_name(&of.file), str::to_owned)
                .to_lowercase();
            ["height", "bump", "disp"].iter().any(|word| name.contains(word))
        };
        match (normal, bump) {
            (Some(normal), Some(bump)) if normal != bump => [Some(normal), Some(bump).filter(is_height)],
            (one, other) => match one.or(other) {
                Some(one) if is_height(&one) => [None, Some(one)],
                one => [one, None],
            },
        }
    };

    let opacity_picture = shown(&pbr.opacity, Channel::Red).or_else(|| shown(&m.fbx.transparency_color, Channel::Red));
    // a picture that gives the color too has it in its alpha
    let of_color = |one: &Shown| {
        color_picture
            .as_ref()
            .is_some_and(|c| c.file == one.file && c.inside == one.inside)
    };
    let opacity_picture = opacity_picture.map(|one| match of_color(&one) {
        true => Shown {
            channel: Channel::Alpha,
            ..one
        },
        false => one,
    });
    let old = m.shader_type == ufbx::ShaderType::FbxLambert || m.shader_type == ufbx::ShaderType::FbxPhong;
    let mut opacity = match old {
        true => {
            let [r, g, b] = color(&m.fbx.transparency_color, 0.0);
            1.0 - number(&m.fbx.transparency_factor, 1.0) * (r + g + b) / 3.0
        }
        false => number(&pbr.opacity, 1.0),
    };
    // nobody makes what can't be seen, but some programs write it so
    if opacity_picture.is_some() || opacity <= 0.0 || !opacity.is_finite() {
        opacity = 1.0;
    }

    let glow_picture = shown(&pbr.emission_color, Channel::All);
    let glow = color(&pbr.emission_color, 0.0).map(|x| or_1(x, &glow_picture));
    let brighter = glow.into_iter().fold(1.0, f64::max); // what a color can't hold
    Material {
        name: known.free(
            Some(m.element.name.trim())
                .filter(|n| !n.is_empty())
                .unwrap_or("material"),
        ),
        color: base.map(|x| x as f32),
        opacity,
        see_through: match opacity_picture.is_some() || opacity < 1.0 {
            true => SeeThrough::Mixed,
            false => SeeThrough::No,
        },
        metallic: or_1(number(&pbr.metalness, 0.0), &metal_picture),
        roughness: match () {
            () if rough_picture.is_some() => 1.0,
            () if smooth && pbr.glossiness.has_value => 1.0 - number(&pbr.glossiness, 0.5),
            () => number(&pbr.roughness, 0.5),
        },
        ior: Some(number(&pbr.specular_ior, 1.5)).filter(|x| *x > 1.0).unwrap_or(1.5),
        clear: if old {
            0.0
        } else {
            number(&pbr.transmission_factor, 0.0)
        },
        coat: number(&pbr.coat_factor, 0.0),
        coat_roughness: number(&pbr.coat_roughness, 0.0),
        glow: glow.map(|x| (x / brighter) as f32),
        glow_strength: brighter * number(&pbr.emission_factor, 1.0),
        bump: 1.0,
        color_picture,
        rough_picture,
        upside_down,
        metal_picture,
        opacity_picture,
        normal_picture,
        height_picture,
        glow_picture,
        ..Material::default()
    }
}

fn bytes(scene: &SceneRoot) -> u64 {
    scene.metadata.result_memory_used as u64
}

/// The picture of a texture, wherever it lies.
fn shown(path: &Path, scene: &SceneRoot, of: &ufbx::Texture, channel: Channel, left: &mut Left) -> Option<Shown> {
    let Some(texture) = of.file_textures.first() else {
        left.others.insert("pictures that are made by nodes".to_owned());
        return None;
    };
    let at = texture.file_index as usize;
    let outside = match texture.wrap_u {
        WrapMode::Repeat => Outside::Repeat,
        WrapMode::Clamp => Outside::Hold,
    };
    let is_inside = scene.texture_files.get(at).is_some_and(|f| !f.content.is_empty())
        || texture.video.as_ref().is_some_and(|v| !v.content.is_empty());
    if is_inside {
        let inside = pictures(scene).get(at).cloned();
        return Some(Shown {
            file: path.into(),
            inside,
            outside,
            channel,
            lies: Lies::default(),
            lies_alone: Lies::default(),
        });
    }
    let file = lies(
        path,
        [
            &*texture.relative_filename,
            &*texture.filename,
            &*texture.absolute_filename,
        ],
    )?;
    Some(Shown {
        file,
        inside: None,
        outside,
        channel,
        lies: Lies::default(),
        lies_alone: Lies::default(),
    })
}

/// Where a picture lies that a model names, most often by where it was on another computer. Looked for in the folder of the model, in
/// those that programs make for pictures, and in one of these beside the folder; only the name is the file's own.
fn lies(model: &Path, said: [&str; 3]) -> Option<PathBuf> {
    let inside = said.iter().filter(|s| !s.trim().is_empty());
    let mut all: Vec<PathBuf> = inside.clone().filter_map(|s| in_folder(model, s).ok()).collect();
    let name = inside
        .clone()
        .next()?
        .rsplit(['/', '\\'])
        .next()
        .filter(|n| !["", ".", ".."].contains(n))?;
    let first = in_folder(model, name).ok()?;
    let folder = model.parent().unwrap_or(Path::new(""));
    all.push(first.clone());
    let own = format!("{}.fbm", model.file_stem().unwrap_or_default().to_string_lossy());
    for known in [&*own, "textures", "Textures", "tex", "maps", "images"] {
        all.push(folder.join(known).join(name));
    }
    for known in ["textures", "Textures"] {
        all.extend(folder.parent().map(|over| over.join(known).join(name)));
    }
    Some(all.into_iter().find(|at| at.is_file()).unwrap_or(first))
}

/// What the pictures of a file are called, each otherwise, also those that lie elsewhere.
fn pictures(scene: &SceneRoot) -> Vec<Arc<str>> {
    let mut known = Names::default();
    let all = scene.texture_files.iter().map(|file| {
        let name = [&file.relative_filename, &file.filename, &file.absolute_filename];
        let name = name.into_iter().find(|n| !n.trim().is_empty()).map_or("", |n| n);
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
        known.free(if name.is_empty() { "picture" } else { name })
    });
    all.collect()
}

pub(crate) fn picture(path: &Path, name: &str) -> Result<Vec<u8>> {
    let (scene, _) = load(path, false)?;
    let names = pictures(&scene);
    let has = |i: &usize| scene.texture_files.get(*i).is_some_and(|f| !f.content.is_empty());
    let at = match name.trim() {
        "" => (0..names.len()).find(has).context("there is no picture in it")?,
        name => (0..names.len())
            .find(|i| *names[*i] == *name && has(i))
            .with_context(|| format!("there is no picture {name} in it any more"))?,
    };
    Ok(scene.texture_files[at].content.to_vec())
}

fn place(m: &ufbx::Matrix) -> Place {
    [
        [m.m00, m.m01, m.m02, m.m03],
        [m.m10, m.m11, m.m12, m.m13],
        [m.m20, m.m21, m.m22, m.m23],
    ]
}

/// Where each thing stands in the world, and the way of the file to ours.
fn places(scene: &SceneRoot) -> (Vec<Place>, Place) {
    let all = scene.nodes.iter().skip(1).map(|node| place(&node.node_to_world));
    (all.collect(), place(&scene.root_node.node_to_world))
}

fn three(v: &ufbx::Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

impl File {
    /// The bytes it keeps in memory. Never waits.
    pub fn held(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// Nothing happens while somebody reads it.
    pub fn let_go(&self) {
        if let Ok(mut held) = self.held.try_lock() {
            *held = Held::default();
            self.bytes.store(0, Ordering::Relaxed);
        }
    }

    /// As it is at a moment, or as it lies there when nothing moves.
    fn whole(&self, held: &mut Held) -> Result<Arc<Whole>> {
        let all = match &held.all {
            Some(all) => all.clone(),
            None => {
                let scene = load(&self.path, true)?.0;
                let along = along(&scene).0;
                let all = Arc::new(Whole { scene, along });
                held.all.insert(all).clone()
            }
        };
        let moment = held.moment.as_ref().map_or(0, |(_, scene)| bytes(scene));
        self.bytes.store(bytes(&all.scene) + moment, Ordering::Relaxed);
        Ok(all)
    }

    fn at(&self, seconds: Option<f64>) -> Result<Moment> {
        // whoever wants the same waits for it here
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let all = self.whole(&mut held)?;
        let Some(seconds) = seconds else {
            return Ok(Moment::Still(all));
        };
        if let Some((_, scene)) = held.moment.as_ref().filter(|(at, _)| *at == seconds) {
            return Ok(Moment::At(scene.clone()));
        }
        held.moment = None;
        let scene = moment(&self.path, &all.scene, &all.along, seconds, true)?;
        let scene = Arc::new(scene);
        self.bytes.store(bytes(&all.scene) + bytes(&scene), Ordering::Relaxed);
        held.moment = Some((seconds, scene.clone()));
        Ok(Moment::At(scene))
    }

    /// Where each thing stands in the world, and the way of the file to ours. Nothing is bent for it.
    pub fn places(&self, model: &Model, frame: f64) -> Result<(Vec<Place>, Place)> {
        let all = self.whole(&mut self.held.lock().unwrap_or_else(PoisonError::into_inner))?;
        let found = match model.frames[1] > model.frames[0] {
            true => places(&moment(&self.path, &all.scene, &all.along, frame / self.fps, false)?),
            false => places(&all.scene),
        };
        ensure!(found.0.len() == model.things.len(), "it was changed just now");
        Ok(found)
    }

    pub fn read(
        &self,
        model: &Model,
        frame: f64,
        chosen: &[bool],
        own: Option<bool>,
        each: &mut dyn FnMut(Piece) -> Result<()>,
    ) -> Result<()> {
        let moves = model.frames[1] > model.frames[0];
        let scene = self.at(moves.then_some(frame / self.fps))?;
        let scene = match &scene {
            Moment::Still(all) => &all.scene,
            Moment::At(scene) => scene,
        };
        let is_same = scene.nodes.len() == model.things.len() + 1 && scene.materials.len() == model.materials.len();
        ensure!(is_same, "it was changed just now");
        let upright = place(&scene.root_node.node_to_world);
        for (i, node) in scene.nodes.iter().skip(1).enumerate().filter(|(i, _)| chosen[*i]) {
            let about = || model.things[i].name.to_string();
            // for points that are at home in the thing, and for those that bones have put into the world
            let in_node = place(&node.geometry_to_node);
            let ways = match own {
                Some(true) => [in_node, place(&node.node_to_world)],
                Some(false) => [
                    within(&upright, &in_node),
                    stands_as(&place(&node.node_to_world), false, &upright),
                ],
                None => [place(&node.geometry_to_world), NONE],
            };
            let ways = [ways[0], back(&ways[1]).unwrap_or(NONE)];
            if let Some(mesh) = &node.mesh {
                of_mesh(i, ways, mesh, &node.materials, each).with_context(about)?;
            } else if let Some(line) = line_of(node) {
                let many: Vec<u32> = line.segments.iter().map(|s| s.num_indices).collect();
                let corners = line.segments.iter().map(|s| {
                    let from = s.index_begin as usize;
                    line.point_indices
                        .get(from..from + s.num_indices as usize)
                        .context(IS_DAMAGED)
                });
                let corners = corners.collect::<Result<Vec<_>>>()?.concat();
                let points: Vec<_> = line
                    .control_points
                    .iter()
                    .map(|p| stands(&ways[0], three(p)).map(|x| x as f32))
                    .collect();
                ensure!(corners.iter().all(|c| (*c as usize) < points.len()), IS_DAMAGED);
                each(Piece {
                    thing: i,
                    form: Form::Curves,
                    points,
                    corners,
                    materials: vec![(many.len(), None)],
                    many,
                    ..Piece::default()
                })?;
            }
        }
        Ok(())
    }
}

const IS_DAMAGED: &str = "it is damaged: it names points that are not there";

fn of_mesh(
    thing: usize,
    [own, from]: [Place; 2],
    mesh: &ufbx::Mesh,
    materials: &ufbx::RefList<ufbx::Material>,
    each: &mut dyn FnMut(Piece) -> Result<()>,
) -> Result<()> {
    // bones and shapes have taken the points along already, and bones as far as into the world
    let way = if mesh.skinned_is_local { own } else { from };
    let bone = mesh.skin_deformers.first().and_then(|skin| skin.clusters.first());
    let whole = match bone.filter(|_| !mesh.skinned_is_local) {
        Some(bone) => within(&from, &place(&bone.geometry_to_world)),
        None => own,
    };
    let mirrored = volume(&whole) < 0.0;
    let at = &mesh.skinned_position;
    let points: Vec<[f32; 3]> = at
        .values
        .iter()
        .map(|p| stands(&way, three(p)).map(|x| x as f32))
        .collect();
    let all = at.indices.len();
    ensure!(
        points.len() < u32::MAX as usize && at.indices.iter().all(|c| (*c as usize) < points.len()),
        IS_DAMAGED
    );

    let upright = for_normals(&way);
    let normal = &mesh.skinned_normal;
    // at a mirrored place the corners are turned around, and generated ones looked at them as they were
    let normals: Vec<[f32; 3]> = normal.values.iter().map(|n| unit(turned(&upright, three(n)))).collect();
    let has_normals =
        normal.exists && normal.indices.len() == all && normal.indices.iter().all(|n| (*n as usize) < normals.len());

    let mut made = Piece {
        thing,
        form: Form::Faces,
        ..Piece::default()
    };
    let (mut lines, mut dots) = (vec![], vec![]);
    let mut flats = HashMap::new();
    for part in mesh.material_parts.iter() {
        let material = [materials, &mesh.materials]
            .into_iter()
            .find_map(|all| all.get(part.index as usize));
        let (uv, flat) = flat_map(mesh, material.map(|m| &**m));
        let uv = uv.filter(|uv| {
            uv.exists && uv.indices.len() == all && uv.indices.iter().all(|i| (*i as usize) < uv.values.len())
        });
        flats.insert(part.index, uv.is_some());
        let material = material.map(|m| m.element.typed_id as usize);
        let before = made.many.len();
        for face in part.face_indices.iter() {
            let face = mesh.faces.get(*face as usize).context(IS_DAMAGED)?;
            let (from, many) = (face.index_begin as usize, face.num_indices as usize);
            ensure!(from + many <= all, IS_DAMAGED);
            match many {
                0 => continue,
                1 => dots.push((at.indices[from], material)),
                2 => lines.push(([at.indices[from], at.indices[from + 1]], material)),
                _ => {
                    made.many.push(many as u32);
                    for k in 0..many {
                        let c = from + if mirrored { many - 1 - k } else { k };
                        made.corners.push(at.indices[c]);
                        if has_normals {
                            made.normals.push(normals[normal.indices[c] as usize]);
                        }
                        made.uv.push(uv.map_or([0.0; 2], |uv| {
                            let p = &uv.values[uv.indices[c] as usize];
                            flat.map(|row| (row[0] * p.x + row[1] * p.y + row[2]) as f32)
                        }));
                    }
                }
            }
        }
        if made.many.len() > before {
            made.materials.push((made.many.len() - before, material));
        }
    }
    if !flats.values().any(|has| *has) {
        made.uv = vec![];
    }
    if made.many.iter().all(|many| *many == 3) {
        made.many = vec![];
    }

    let of = |c: u32| points[c as usize];
    let lines = (!lines.is_empty()).then(|| Piece {
        thing,
        form: Form::Curves,
        points: lines.iter().flat_map(|(ends, _)| ends.map(of)).collect(),
        corners: (0..2 * lines.len() as u32).collect(),
        many: vec![2; lines.len()],
        materials: lines.iter().map(|(_, material)| (1, *material)).collect(),
        ..Piece::default()
    });
    let dots = (!dots.is_empty()).then(|| Piece {
        thing,
        form: Form::Dots,
        points: dots.iter().map(|(p, _)| of(*p)).collect(),
        ..Piece::default()
    });
    if !made.corners.is_empty() {
        made.points = points;
        each(made)?;
    }
    for piece in [lines, dots].into_iter().flatten() {
        each(piece)?;
    }
    Ok(())
}

/// The texture coordinates that the first picture of a material goes by, and how it lies on them.
fn flat_map<'a>(
    mesh: &'a ufbx::Mesh,
    material: Option<&ufbx::Material>,
) -> (Option<&'a ufbx::VertexVec2>, [[f64; 3]; 2]) {
    let same = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let pictures = material.map(|m| {
        [
            &m.pbr.base_color,
            &m.pbr.roughness,
            &m.pbr.normal_map,
            &m.pbr.emission_color,
        ]
    });
    let texture = pictures.into_iter().flatten().find_map(|map| map.texture.as_ref());
    let texture = texture.and_then(|t| t.file_textures.first());
    let set = texture.and_then(|t| mesh.uv_sets.iter().find(|set| *set.name == *t.uv_set));
    let uv = set.or(mesh.uv_sets.first()).map(|set| &set.vertex_uv);
    let flat = match texture.filter(|t| t.has_uv_transform) {
        Some(t) => {
            let [x, y, _] = place(&t.uv_to_texture);
            [x, y].map(|row| [row[0], row[1], row[3]])
        }
        None => same,
    };
    (uv, flat)
}
