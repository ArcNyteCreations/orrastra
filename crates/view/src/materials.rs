// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine makes of a scene's materials, and of the nodes that say how they look.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use orrastra_geometry::{Bench, Formula, ValueKind};
use orrastra_nodes::{self as nodes, Data, Layers, Results, Shader, Want, Wrong};
use orrastra_render::{Column, GlassShadow, Lobe, Look, Material, Mixed, Mixture, NITS, OpenPbr, Principled, Slot};
use orrastra_scene::{
    DISPLACEMENT, MODELS, Material as Kept, NORMAL, Name, Object, SURFACE, Scene, Value, material_setting, matter,
};

use crate::coats::Coats;
use crate::engine::Tells;
use crate::layers::dressed;
use crate::moved::Moves;
use crate::paint;
use crate::parts::Source;
use crate::solid::GRAY;

// What the nodes let pass, the engine takes.
const _: () = assert!(Shader::PARTS_MOST == Mixture::PARTS_MOST);

/// Where a material comes from.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Of {
    /// The scene, by its id. None is the usual one.
    Scene(Option<Name>),
    /// What a shape says it is made of.
    Matter(&'static str),
    /// A Material Output, by its id.
    Output(Name),
}

/// Names of attributes, and how many numbers of each.
pub(crate) type Asks = Arc<BTreeSet<(Arc<str>, usize)>>;

struct Made {
    name: String,
    material: Material,
    asks: Asks,
    /// How it moves faces, and what it looks like on those: without the bumps that stand for this elsewhere.
    moves: Option<(Moves, Material, Asks)>,
    /// It can't be made, and that is told already.
    is_wrong: bool,
    /// By the columns, and whether the faces are moved.
    numbers: Vec<(Vec<Column>, bool, u32)>,
}

/// The topmost layer's node, and which shape the paint lies on where that makes a difference.
type Worn = (Name, usize);

/// Each once, however many things are made of it.
pub(crate) struct Materials<'a> {
    pub all: Vec<Material>,
    /// What can't be drawn as it says, and why, in words.
    pub wrong: BTreeSet<String>,
    /// By what it is, and the paint on it.
    known: HashMap<(Of, Option<Worn>), usize>,
    /// By what shapes and faces say, and the paint on it. None: there is no such material, so it is what the object is.
    said: HashMap<(Name, Option<Worn>), Option<usize>>,
    /// The paint on the object at hand.
    worn: Option<Worn>,
    paints: HashMap<Worn, Option<Layers>>,
    pub coats: Coats,
    old_coats: &'a Coats,
    /// Of each as the scene has it: what else its formulas ask for, and its number for each set of columns that forms have. The first is
    /// for none.
    made: Vec<Made>,
    /// None for a plain view, where a material is no more than its one color: see [`plain_color`].
    results: Option<&'a Results>,
    tells: &'a Tells,
    /// What a color is multiplied by so that the exposure of the scene leaves it as it is.
    gain: f64,
    /// Whether a shape of the scene says where its layers lie.
    is_cut: bool,
}

impl<'a> Materials<'a> {
    /// `coats`: what strokes are known to leave, `old_coats` the same of the last time.
    pub fn new(results: Option<&'a Results>, coats: Coats, old_coats: &'a Coats, tells: &'a Tells) -> Materials<'a> {
        Materials {
            all: vec![],
            wrong: BTreeSet::new(),
            known: HashMap::new(),
            said: HashMap::new(),
            worn: None,
            paints: HashMap::new(),
            coats,
            old_coats,
            made: vec![],
            results,
            tells,
            is_cut: results.is_some_and(|r| r.scene.holds("field_uncut")),
            gain: results.map_or(1.0, |r| (-f64::from(r.scene.grade().exposure)).exp2()),
        }
    }

    /// What a node that no material reads gives, or why not. None in a plain view.
    pub fn given(&self, node: &str, out: &str) -> Result<Option<Data>, String> {
        let given = self.results.map(|results| given(results, node, out)).transpose()?;
        Ok(given.flatten().cloned())
    }

    /// Gets the paint of an object ready, which all that is asked after this has on it. Fails only when the work is to stop.
    pub fn wears(&mut self, object: Option<&Object>, on: &Source, bench: &Bench) -> anyhow::Result<()> {
        self.worn = None;
        let (Some(results), Some(node)) = (self.results, object.and_then(|o| o.paint())) else {
            return Ok(());
        };
        let (node, found) = match self.tells {
            Tells::Mask(mask) => {
                let scene = &results.scene;
                if !scene.steps(node, usize::MAX).contains(mask) {
                    return Ok(());
                }
                (
                    mask,
                    given(results, mask, "mask").map(|data| match data {
                        Some(Data::Value(f)) => Some(Layers::of_mask(f)),
                        _ => None,
                    }),
                )
            }
            _ => (node, layers(results, node).map(Option::<&Layers>::cloned)),
        };
        let layers = match found {
            Ok(Some(layers)) => layers,
            Ok(None) => return Ok(()),
            Err(why) => {
                self.wrong.insert(why);
                return Ok(());
            }
        };
        let has_strokes = layers.has_strokes();
        let worn = (node.clone(), if has_strokes { on.key() } else { 0 });
        if !self.paints.contains_key(&worn) {
            let (coats, old) = (&mut self.coats, self.old_coats);
            let laid = match has_strokes {
                true => layers.on(&mut |strokes| coats.find(old, on, strokes, bench)),
                false => Ok(layers.clone()),
            };
            bench.job.check()?;
            let laid = laid.map_err(|why| {
                let name = object.and_then(Object::label).map_or("Paint", |name| &**name);
                self.wrong.insert(format!("{name}: {why:#}"))
            });
            self.paints.insert(worn.clone(), laid.ok());
        }
        self.worn = Some(worn);
        Ok(())
    }

    /// What its nodes read beside what every surface has, with its bumps or without, as where it moves the surface.
    pub fn asks(&mut self, scene: &Scene, object: Option<&Object>, said: Option<&str>, is_smooth: bool) -> Asks {
        let at = self.known_as(scene, object, said);
        let made = &self.made[at];
        let moved = made.moves.as_ref().filter(|_| is_smooth);
        moved.map_or(&made.asks, |(.., asks)| asks).clone()
    }

    /// How it moves faces, if it does.
    pub fn moves(&mut self, scene: &Scene, object: Option<&Object>, said: Option<&str>) -> Option<Moves> {
        let at = self.known_as(scene, object, said);
        self.made[at].moves.as_ref().map(|(moves, ..)| moves.clone())
    }

    /// What a part of this object is made of, for a form that has these columns. `said`: what its shape says of that part, which counts where
    /// the object names none.
    pub fn with(
        &mut self,
        scene: &Scene,
        object: Option<&Object>,
        said: Option<&str>,
        columns: &[Column],
        is_smooth: bool,
    ) -> u32 {
        let at = self.known_as(scene, object, said);
        let made = &mut self.made[at];
        let known = (made.numbers.iter()).find(|(of, moved, _)| of == columns && *moved == is_smooth);
        if let Some((.., number)) = known {
            return *number;
        }
        let moved = made.moves.as_ref().filter(|_| is_smooth);
        let mut material = moved.map_or(&made.material, |(_, material, _)| material).clone();
        material.reads_columns(columns);
        if !made.is_wrong {
            let lacks = material.lacks();
            let lacks: Vec<_> = lacks
                .iter()
                .map(|n| if **n == *"uv" { "UV map" } else { &**n })
                .collect();
            let lacks = (!lacks.is_empty()).then(|| {
                format!(
                    "it reads {}, which the surface doesn't have. That counts as 0",
                    lacks.join(" and ")
                )
            });
            if let Some(why) = material.wrong().or(lacks) {
                self.wrong.insert(format!("{}: {why}", made.name));
            }
        }
        self.all.push(material);
        let number = self.all.len() as u32 - 1;
        made.numbers.push((columns.to_vec(), is_smooth, number));
        number
    }

    fn known_as(&mut self, scene: &Scene, object: Option<&Object>, said: Option<&str>) -> usize {
        let said = said.filter(|_| !object.is_some_and(|o| scene.has_material(o)));
        let paint = self.worn.clone();
        if let Some(said) = said.filter(|said| !said.is_empty()) {
            let key = (Name::from(said), paint.clone());
            let known = self.said.get(&key).copied();
            let at = known.unwrap_or_else(|| {
                let (of, kept) = match (scene.material_said(said), matter(said)) {
                    (Some((id, material)), _) => (Of::Scene(Some(id.clone())), material.clone()),
                    (None, Some(of)) => (Of::Matter(of.id), Kept::new(of.name, of)),
                    _ => {
                        // `shelf/board`, as the nodes inside an asset are called from outside
                        let asset = said.split_once('/').map(|(asset, _)| asset);
                        if let Some(asset) = asset.filter(|id| scene.nodes().get(id).is_some()) {
                            let title = scene.title(asset);
                            self.wrong.insert(format!(
                                "{title}: the look of the Material Output inside doesn't come out of an asset yet. Put one after it"
                            ));
                        }
                        let shader = scene.output_shader(said)?;
                        let title = scene.title(said);
                        let mut kept = Kept::usual().clone();
                        kept.set("label", title.as_str().into());
                        match shader {
                            Some((node, out)) => kept.feed(SURFACE, Some((node, out))),
                            None => drop(self.wrong.insert(format!("{title}: nothing is wired into its shader"))),
                        }
                        (Of::Output(said.into()), kept)
                    }
                };
                Some(self.index(scene, (of, paint.clone()), || kept))
            });
            self.said.insert(key, at);
            if let Some(at) = at {
                return at;
            }
        }
        let usual = || (None, Kept::usual());
        let (id, material) = object.map_or_else(usual, |o| scene.material_of(o));
        self.index(scene, (Of::Scene(id.cloned()), paint), || material.clone())
    }

    fn index(&mut self, scene: &Scene, of: (Of, Option<Worn>), make: impl FnOnce() -> Kept) -> usize {
        if let Some(at) = self.known.get(&of) {
            return *at;
        }
        let kept = make();
        let paint = of.1.as_ref().and_then(|worn| self.paints.get(worn)?.as_ref());
        let name = kept.label().map_or("A material", |l| l).to_owned();
        let mut told = BTreeSet::new();
        let tells = self.tells;
        let mut painted = |bare: Material| {
            let painted = match tells {
                Tells::Channel(channel) => Some(paint::alone(&bare, paint, *channel)),
                Tells::Mask(_) => Some(paint.map_or_else(|| Material::plain([0.0; 3]), paint::mask)),
                Tells::Plain | Tells::Lit => paint.map(|layers| {
                    let mut made = bare.clone();
                    paint::put_on(&mut made, layers);
                    made
                }),
            };
            let too_much = painted.as_ref().and_then(Material::wrong);
            let too_much = too_much.filter(|_| bare.wrong().is_none());
            let made = painted.filter(|_| too_much.is_none()).unwrap_or(bare);
            told.extend(too_much.map(|why| format!("Paint: {why}")));
            made
        };
        let mut with_nodes = |results| {
            let by = displacement(&kept, results)?;
            let (bumpy, later) = dressed(scene, &kept, by.as_ref(), results, self.gain, self.is_cut)?;
            let bumpy = painted(bumpy);
            let method = kept.setting("displacement_method").and_then(Value::text);
            let moves = match (by, method) {
                (Some(by), Some(method @ ("both" | "displacement"))) => {
                    let (smooth, _) = dressed(scene, &kept, None, results, self.gain, self.is_cut)?;
                    let and_bumps = method == "both";
                    Some((Moves { by, and_bumps }, painted(smooth)))
                }
                _ => None,
            };
            Ok((bumpy, moves, later))
        };
        let all = match self.results {
            Some(results) => with_nodes(results),
            None => {
                let color = plain_top(scene, &kept).unwrap_or(GRAY);
                Ok((painted(Material::plain(color)), None, None))
            }
        };
        let (mut material, moves, wrong, is_wrong) = match all {
            Ok((material, moves, later)) => (material, moves, later, false),
            Err(why) => (Material::cannot(), None, Some(why), true),
        };
        self.wrong.extend(told);
        self.wrong.extend(wrong.iter().map(|why| format!("{name}: {why}")));
        self.made.push(Made {
            name,
            asks: Arc::new(material.asks()),
            material,
            moves: moves.map(|(moves, mut material)| {
                let asks = Arc::new(material.asks());
                (moves, material, asks)
            }),
            is_wrong,
            numbers: vec![],
        });
        self.known.insert(of, self.made.len() - 1);
        self.made.len() - 1
    }
}

/// The paint whose topmost layer this node is, or why it can't be shown: the object is then seen without.
fn layers<'a>(results: &'a Results, node: &str) -> Result<Option<&'a Layers>, String> {
    let scene = &results.scene;
    let kind = scene.nodes().get(node).and_then(|node| scene.kind(node));
    let Some(out) = kind.and_then(|kind| kind.paint()) else {
        return Ok(None);
    };
    match given(results, node, &out.id) {
        Ok(Some(Data::Layers(layers))) => Ok(Some(layers)),
        Ok(_) => Ok(None),
        Err(why) => Err(format!("Paint: {why}")),
    }
}

/// What a node gives, or why not. None where there is no such node: that is as if nothing was wired.
pub(crate) fn given<'a>(results: &'a Results, node: &str, out: &str) -> Result<Option<&'a Data>, String> {
    let scene = &results.scene;
    let Some((id, node)) = scene.nodes().full(node) else {
        return Ok(None);
    };
    let place = scene
        .kind(node)
        .and_then(|kind| kind.outputs.iter().position(|o| *o.id == *out));
    let Some(place) = place else { return Ok(None) };
    let want = Want {
        node: id.clone(),
        facts: false,
    };
    let outcome = results.all.get(&want);
    if let Some(data) = outcome.filter(|o| o.wrong.is_none()).and_then(|o| o.data.as_ref()) {
        return Ok(data.get(place));
    }
    let mut wrong = outcome.and_then(|o| o.wrong.as_ref());
    let mut at = id;
    while let Some(Wrong::Waits(other)) = wrong {
        let Some((deeper, why)) = results.wrong.get_key_value(other).filter(|(name, _)| *name != at) else {
            break;
        };
        (at, wrong) = (deeper, Some(why));
    }
    Err(match wrong {
        Some(why) => format!("its node {} gives nothing: {why}", scene.title(at)),
        None => format!("its node {} is not worked out yet", scene.title(id)),
    })
}

/// The plain color of a material with what lies on it.
fn plain_top(scene: &Scene, kept: &Kept) -> Option<[f32; 3]> {
    let all: Vec<_> = kept.layers().collect();
    let mut worn = kept.setting("worn").and_then(Value::number).unwrap_or(0.0);
    let mut seen = vec![];
    for layer in all.iter().rev() {
        let is_gone = layer.thickness <= worn;
        worn = (worn - layer.thickness).max(0.0);
        let of = scene.materials().get(layer.material).filter(|_| !is_gone);
        let Some(of) = of else { continue };
        let clear = match look(of).look {
            Look::Principled(p) => p.transmission_weight,
            Look::OpenPbr(p) => p.transmission_weight,
        };
        seen.push((
            layer.coverage as f32 * (1.0 - clear.clamp(0.0, 1.0)),
            plain_color(scene, of)?,
        ));
    }
    let own = plain_color(scene, kept)?;
    let over =
        |below: [f32; 3], (much, top): &(f32, [f32; 3])| std::array::from_fn(|k| below[k] + (top[k] - below[k]) * much);
    Some(seen.iter().rev().fold(own, over))
}

/// The color of a material without anything worked out: its own, or that of the node that gives its surface. None where each place has
/// another one.
fn plain_color(scene: &Scene, kept: &Kept) -> Option<[f32; 3]> {
    let Some((id, _)) = kept.fed(SURFACE) else {
        if kept.fed(&format!("{}.base_color", kept.model())).is_some() {
            return None;
        }
        return Some(match look(kept).look {
            Look::Principled(p) => p.base_color,
            Look::OpenPbr(p) => p.base_color.map(|x| x * p.base_weight),
        });
    };
    let node = scene.nodes().get(id)?;
    let kind = scene.kind(node)?;
    let is_wired = scene.wires_in(id).any(|w| *w.into == *"colour" && !w.muted());
    if is_wired || !kind.inputs.iter().any(|i| *i.id == *"colour") {
        return None;
    }
    let usual = || kind.settings.iter().find(|s| *s.id == *"colour").map(|s| &s.default);
    <[f32; 3]>::read(node.setting("colour").or_else(usual)?)
}

/// How far its nodes want the surface to lie elsewhere, in the world.
pub(crate) fn displacement(kept: &Kept, results: &Results) -> Result<Option<Formula>, String> {
    let Some((node, out)) = kept.fed(DISPLACEMENT) else {
        return Ok(None);
    };
    match given(results, node, out)? {
        Some(Data::Value(by)) => Ok(Some(by.to(ValueKind::Vector))),
        Some(Data::Nothing) | None => Ok(None),
        _ => Err("what is wired into its displacement is no vector".into()),
    }
}

/// With what nodes give in place of its numbers. `bumps`: light falls on it as if its surface lay so far elsewhere.
pub(crate) fn by_nodes(
    kept: &Kept,
    bumps: Option<&Formula>,
    results: &Results,
    gain: f64,
) -> Result<(Material, Option<String>), String> {
    let base = look(kept);
    if let Some((node, out)) = kept.fed(SURFACE) {
        match given(results, node, out)? {
            Some(Data::Shader(shader)) => {
                let shader = bumps.map_or_else(|| Shader::clone(shader), |by| shader.moved(by));
                let is_shown = !shader.unseen.by.contains(&"ray_shadow");
                let group = shader.lines.as_ref().map_or(0, |l| l.number.saturating_add(1));
                let made = Material {
                    // one that throws no shadow does so by letting its rays through
                    open_shadows: base.open_shadows || !is_shown,
                    hidden_back: base.hidden_back,
                    hidden_back_shadows: base.hidden_back_shadows,
                    bumps_as_they_are: base.bumps_as_they_are,
                    priority: base.priority,
                    glass_shadow: base.glass_shadow,
                    group,
                    ..shaded(&shader.drawn(gain))
                };
                return Ok((made, later(&shader)));
            }
            Some(Data::Nothing) | None => {}
            _ => return Err("what is wired into its surface is no shader".into()),
        }
    }
    let mut made = base;
    let mut numbers = vec![];
    for (to, node, out) in kept.feeds() {
        // the other model keeps its own, and they count when it does
        let own = to.strip_prefix(kept.model()).and_then(|rest| rest.strip_prefix('.'));
        let Some(name) = own.or_else(|| Some(NORMAL).filter(|n| **to == **n)) else {
            continue;
        };
        match given(results, node, out)? {
            Some(Data::Value(f)) => numbers.push((name.to_owned(), f.clone())),
            Some(Data::Nothing) | None => {}
            _ => return Err(format!("what is wired into {name} is no number")),
        }
    }
    if let Some(by) = bumps {
        let of = |f| nodes::Part {
            much: f,
            lobe: nodes::Lobe::All,
            thin: false,
            // bumps go on top of the way it faces already
            has: (numbers.iter().filter(|(name, _)| name == NORMAL))
                .map(|(_, f)| ("normal", f.clone()))
                .collect(),
        };
        let bent = Shader {
            parts: vec![of(1.0.into())],
            ..Default::default()
        }
        .moved(by);
        let normal = bent
            .parts
            .into_iter()
            .flat_map(|p| p.has)
            .find(|(name, _)| *name == "normal");
        numbers.retain(|(name, _)| name != NORMAL);
        numbers.extend(normal.map(|(name, f)| (name.to_owned(), f)));
    }
    let all: Vec<_> = numbers.iter().map(|(name, f)| (&**name, f)).collect();
    set_all(&mut made, &all);
    Ok((made, None))
}

/// What the picture leaves out of it, in words.
fn later(shader: &Shader) -> Option<String> {
    let unseen = &shader.unseen;
    let all = [
        (unseen.shadow_catcher, "Shadow Catcher"),
        (!unseen.lit_by.trim().is_empty(), "Light Linking"),
        (!unseen.shadows_from.trim().is_empty(), "Shadow Linking"),
    ];
    let named: Vec<_> = all.iter().filter(|(is, _)| *is).map(|(_, name)| *name).collect();
    (!named.is_empty()).then(|| {
        format!(
            "its {} is kept, but the picture doesn't show it yet",
            named.join(" and its ")
        )
    })
}

/// What a wire of a material carries, as the engine has it. One surface alone needs no mixture.
fn shaded(shader: &Shader) -> Material {
    let part = |p: &nodes::Part| {
        let mut made = Material::new(Look::Principled(Principled {
            thin_wall: p.thin,
            ..Default::default()
        }));
        made.lobe = match p.lobe {
            nodes::Lobe::All => Lobe::All,
            nodes::Lobe::Refraction => Lobe::Refraction,
            nodes::Lobe::Toon => Lobe::Toon,
            nodes::Lobe::ToonShine => Lobe::ToonShine,
        };
        let has: Vec<_> = p.has.iter().map(|(name, f)| (*name, f)).collect();
        set_all(&mut made, &has);
        made
    };
    let whole = |f: &Formula| f.everywhere().is_some_and(|all| all.iter().all(|x| *x == 1.0));
    match (&shader.parts[..], &shader.glow, &shader.open) {
        ([one], None, None) if whole(&one.much) => return part(one),
        _ => {}
    }
    // gas alone has no surface, and one that nothing is known of is black, as in Blender
    let only_filled = shader.parts.is_empty() && shader.glow.is_none() && !shader.filling.is_empty();
    let open = shader.open.clone().or_else(|| only_filled.then(|| 1.0.into()));
    let much = |p: &nodes::Part| Mixed {
        much: p.much.clone(),
        of: part(p),
    };
    let mut made = Material::plain([0.0; 3]);
    made.mixture = Some(Mixture {
        parts: shader.parts.iter().map(much).collect(),
        open,
        glow: shader.glow.clone(),
        bend: shader.bend.clone(),
    });
    made
}

/// Sets numbers by their names. What is the same everywhere becomes a plain number.
pub(crate) fn set_all(made: &mut Material, all: &[(&str, &Formula)]) {
    let mut left = vec![];
    for (name, f) in all {
        let plain = f.everywhere().is_some_and(|x| set_plain(&mut made.look, name, &x));
        if !plain {
            left.push((*name, *f));
        }
    }
    let (color, strength) = match &made.look {
        Look::Principled(p) => (p.emission_color, p.emission_strength),
        Look::OpenPbr(p) => (p.emission_color, p.emission_luminance / NITS),
    };
    let mut glow = [None, None];
    for (name, f) in left {
        match name {
            "emission_color" => glow[0] = Some(f.clone()),
            "emission_strength" => glow[1] = Some(f.clone()),
            "emission_luminance" => glow[1] = Some(f / f64::from(NITS)),
            _ => {
                if let Some((slot, size, times)) = slot(&made.look, name) {
                    let f = f.sized(size);
                    made.set(slot, if times == 1.0 { f } else { f * times });
                }
            }
        }
    }
    if glow.iter().any(Option::is_some) {
        let [c, s] = glow;
        let c = c.unwrap_or_else(|| Formula::fixed(&color.map(f64::from), ValueKind::Color));
        let s = s.unwrap_or_else(|| Formula::number(f64::from(strength)));
        made.set(Slot::EMISSION, c.sized(3) * s);
    }
}

/// The place of a number in the engine, how many numbers it is, and what the engine counts it in.
pub(crate) fn slot(look: &Look, name: &str) -> Option<(Slot, usize, f64)> {
    let one = |slot| Some((slot, 1, 1.0));
    let three = |slot| Some((slot, 3, 1.0));
    match (look, name) {
        (_, "normal") => three(Slot::NORMAL),
        (_, "tangent") => three(Slot::TANGENT),
        (_, "base_color") => three(Slot::BASE_COLOR),
        (_, "transmission_weight") => one(Slot::TRANSMISSION),
        (_, "subsurface_weight") => one(Slot::SUBSURFACE),
        (_, "coat_weight") => one(Slot::COAT),
        (_, "coat_roughness") => one(Slot::COAT_ROUGHNESS),
        (_, "coat_ior") => one(Slot::COAT_IOR),
        (_, "thin_film_ior") => one(Slot::THIN_FILM_IOR),
        (Look::Principled(_), _) => match name {
            "metallic" => one(Slot::METALLIC),
            "roughness" => one(Slot::ROUGHNESS),
            "ior" => one(Slot::IOR),
            "alpha" => one(Slot::ALPHA),
            "diffuse_roughness" => one(Slot::DIFFUSE_ROUGHNESS),
            "subsurface_radius" => three(Slot::SUBSURFACE_RADIUS),
            "subsurface_scale" => one(Slot::SUBSURFACE_SCALE),
            "subsurface_anisotropy" => one(Slot::SUBSURFACE_ANISOTROPY),
            "specular_ior_level" => one(Slot::SPECULAR),
            "specular_tint" => three(Slot::SPECULAR_TINT),
            "anisotropic" => one(Slot::ANISOTROPIC),
            "anisotropic_rotation" => one(Slot::ANISOTROPIC_ROTATION),
            "coat_tint" => three(Slot::COAT_TINT),
            "sheen_weight" => one(Slot::SHEEN),
            "sheen_roughness" => one(Slot::SHEEN_ROUGHNESS),
            "sheen_tint" => three(Slot::SHEEN_TINT),
            "thin_film_thickness" => one(Slot::THIN_FILM_THICKNESS),
            _ => None,
        },
        (Look::OpenPbr(_), _) => match name {
            "base_weight" => one(Slot::BASE_WEIGHT),
            "base_metalness" => one(Slot::METALLIC),
            "base_diffuse_roughness" => one(Slot::DIFFUSE_ROUGHNESS),
            "specular_weight" => one(Slot::SPECULAR),
            "specular_color" => three(Slot::SPECULAR_TINT),
            "specular_roughness" => one(Slot::ROUGHNESS),
            "specular_roughness_anisotropy" => one(Slot::ANISOTROPIC),
            "specular_ior" => one(Slot::IOR),
            "transmission_color" => three(Slot::TRANSMISSION_COLOR),
            "subsurface_color" => three(Slot::SUBSURFACE_COLOR),
            "subsurface_radius" => one(Slot::SUBSURFACE_SCALE),
            "subsurface_radius_scale" => three(Slot::SUBSURFACE_RADIUS),
            "subsurface_scatter_anisotropy" => one(Slot::SUBSURFACE_ANISOTROPY),
            "coat_color" => three(Slot::COAT_TINT),
            "coat_roughness_anisotropy" => one(Slot::COAT_ANISOTROPIC),
            "coat_darkening" => one(Slot::COAT_DARKENING),
            "fuzz_weight" => one(Slot::SHEEN),
            "fuzz_color" => three(Slot::SHEEN_TINT),
            "fuzz_roughness" => one(Slot::SHEEN_ROUGHNESS),
            "thin_film_weight" => one(Slot::THIN_FILM),
            "thin_film_thickness" => Some((Slot::THIN_FILM_THICKNESS, 1, 1000.0)),
            "geometry_opacity" => one(Slot::ALPHA),
            _ => None,
        },
    }
}

/// What the engine makes of the numbers of a material. A value that can't be is as if it wasn't there, and so is a model that isn't known.
fn look(material: &Kept) -> Material {
    let known = MODELS.contains(&material.model());
    let shown = if known { material } else { Kept::usual() };
    let look = match shown.model() {
        "openpbr" => Look::OpenPbr(open_pbr(shown)),
        _ => Look::Principled(principled(shown)),
    };
    let is = |name: &str| value(material, name).unwrap_or(false);
    Material {
        open_shadows: value(material, "transparent_shadow").unwrap_or(true),
        hidden_back: is("backface_culling"),
        hidden_back_shadows: is("backface_culling_shadow"),
        bumps_as_they_are: !value(material, "bump_correction").unwrap_or(true),
        priority: value(material, "priority").unwrap_or(0.0_f32) as i32,
        glass_shadow: match material.setting("glass_shadow").and_then(Value::text) {
            Some("straight") => GlassShadow::Straight,
            Some("dark") => GlassShadow::Dark,
            _ => GlassShadow::Caustic,
        },
        ..Material::new(look)
    }
}

trait Read: Sized {
    fn read(value: &Value) -> Option<Self>;

    /// From as many numbers as it is.
    fn plain(all: &[f32]) -> Option<Self>;
}

impl Read for f32 {
    fn read(value: &Value) -> Option<f32> {
        value.number().map(|x| x as f32)
    }

    fn plain(all: &[f32]) -> Option<f32> {
        all.first().copied()
    }
}

impl Read for [f32; 3] {
    fn read(value: &Value) -> Option<[f32; 3]> {
        value.numbers::<3>().map(|all| all.map(|x| x as f32))
    }

    fn plain(all: &[f32]) -> Option<[f32; 3]> {
        all.try_into().ok()
    }
}

impl Read for bool {
    fn read(value: &Value) -> Option<bool> {
        match value {
            Value::Bool(on) => Some(*on),
            _ => None,
        }
    }

    fn plain(_: &[f32]) -> Option<bool> {
        None // a switch can't be different from place to place
    }
}

fn value<T: Read>(material: &Kept, path: &str) -> Option<T> {
    let setting = material_setting(path)?;
    let value = material.setting(path)?;
    let value = if setting.refuses(value).is_some() {
        &setting.default
    } else {
        value
    };
    T::read(value)
}

/// Every number of a look by its name, which is the same in scenes and in the engine.
macro_rules! numbers {
    ($look:ident, $group:literal, $from:ident, $set:ident, $($name:ident)*) => {
        fn $from(from: &Kept) -> $look {
            let usual = $look::default();
            $look { $($name: value(from, concat!($group, ".", stringify!($name))).unwrap_or(usual.$name)),* }
        }

        /// Whether there is one of this name.
        fn $set(look: &mut $look, name: &str, all: &[f32]) -> bool {
            match name {
                $(stringify!($name) => Read::plain(all).map(|x| look.$name = x).is_some(),)*
                _ => false,
            }
        }
    };
}

numbers! { Principled, "principled", principled, set_principled,
    base_color metallic roughness ior alpha thin_wall diffuse_roughness
    subsurface_weight subsurface_radius subsurface_scale subsurface_anisotropy
    specular_ior_level specular_tint anisotropic anisotropic_rotation transmission_weight
    transmission_depth transmission_scatter transmission_scatter_anisotropy
    transmission_dispersion_scale transmission_dispersion_abbe_number
    coat_weight coat_roughness coat_ior coat_tint sheen_weight sheen_roughness sheen_tint
    emission_color emission_strength thin_film_thickness thin_film_ior
}

numbers! { OpenPbr, "openpbr", open_pbr, set_open_pbr,
    base_weight base_color base_metalness base_diffuse_roughness
    specular_weight specular_color specular_roughness specular_roughness_anisotropy specular_ior
    transmission_weight transmission_color transmission_depth transmission_scatter transmission_scatter_anisotropy
    transmission_dispersion_scale transmission_dispersion_abbe_number
    subsurface_weight subsurface_color subsurface_radius subsurface_radius_scale subsurface_scatter_anisotropy
    coat_weight coat_color coat_roughness coat_roughness_anisotropy coat_ior coat_darkening
    fuzz_weight fuzz_color fuzz_roughness thin_film_weight thin_film_thickness thin_film_ior
    emission_luminance emission_color geometry_opacity geometry_thin_walled
}

/// Whether the look has a number of this name.
fn set_plain(look: &mut Look, name: &str, all: &[f32]) -> bool {
    match look {
        Look::Principled(p) => set_principled(p, name, all),
        Look::OpenPbr(p) => set_open_pbr(p, name, all),
    }
}

/// The names, the defaults and their number are the same in scenes and in the engine, so nothing is lost between them.
#[test]
fn a_look_is_the_same_on_both_sides() {
    use orrastra_scene::{Kind, material_settings};
    let drawn_as = |m: &Kept| format!("{:?}", look(m));
    let usual = look(Kept::usual());
    assert_eq!(usual.look, Look::Principled(Principled::default()));
    let mut open = Kept::usual().clone();
    open.set("look.model", "openpbr".into());
    assert_eq!(look(&open).look, Look::OpenPbr(OpenPbr::default()));
    for (model, start) in [("principled", Kept::usual().clone()), ("openpbr", open)] {
        for s in material_settings(model).flat_map(|(_, all)| all) {
            let other: Value = match (&s.kind, &s.default) {
                (Kind::Switch, now) => (*now != Value::Bool(true)).into(),
                (Kind::Color(_), _) => [0.1, 0.2, 0.3].into(),
                _ if &*s.id == "priority" => 7.into(),
                (Kind::Number(range), now) => {
                    let other: f64 = if now.number() == Some(0.25) { 0.5 } else { 0.25 };
                    other.max(range.min).into()
                }
                _ => continue,
            };
            let drawn = ["principled.", "openpbr.", "backface", "transparent", "priority"];
            if !drawn.iter().any(|d| s.id.starts_with(d)) || other == s.default {
                continue;
            }
            let mut changed = start.clone();
            changed.set(&s.id, other);
            assert!(drawn_as(&changed) != drawn_as(&start), "{} does nothing", s.id);
            // and what makes no sense does no harm
            changed.set(&s.id, "nonsense".into());
            assert!(drawn_as(&changed) == drawn_as(&start), "{}", s.id);
        }
    }
}
