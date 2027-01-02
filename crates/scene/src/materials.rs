// SPDX-License-Identifier: GPL-3.0-or-later
//! A material: what an object is made of, how that looks, and what lies on it. Objects name it, and one has no more than one. Its
//! form in the file is told in docs/DESIGN.md, "Materials of objects".

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use crate::matter::{MATTER, Matter, matter};
use crate::on_top::OnTop;
use crate::{Kind, Map, Name, Node, NodeKind, Object, Range, Scene, Setting, Value};

/// The two models a look can be in, as files and scripts call them.
pub const MODELS: [&str; 2] = ["principled", "openpbr"];

/// Where a look says which nodes give what.
const NODES: &str = "nodes";
/// What a whole shader feeds: all of the look.
pub const SURFACE: &str = "surface";
/// What a material says of the file it came from, where that says more than is shown: `file`, its `name` there, `lost` in words and
/// `kept` as the file has it.
pub const FROM_FILE: &str = "from_file";
/// What a way feeds by which the surface is moved.
pub const DISPLACEMENT: &str = "displacement";

/// What a way feeds that the surface faces, for the light on it, where no whole shader says it.
pub const NORMAL: &str = "normal";

/// The part of the panel with what lies on a material.
pub const LAYERS_PART: &str = "Layers and Finishes";

/// What the graph says about the material of objects that name none.
const DEFAULT: &str = "default_material";

/// What the file says about a material. What is not known here stays as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    all: Map,
}

impl Material {
    /// One made of this, looking as that does when nothing was done to it.
    pub fn new(label: &str, of: &Matter) -> Material {
        let mut new = Material::default();
        new.all.set("label", label.into());
        new.make_of(of);
        new.look_like(of);
        new
    }

    /// The one objects have when neither they nor the scene say another: plastic, with the look Blender gives a new material.
    pub fn usual() -> &'static Material {
        static USUAL: LazyLock<Material> = LazyLock::new(|| {
            let mut usual = Material::default();
            usual.all.set("label", "Default".into());
            usual.make_of(matter("plastic").expect("it is in the table"));
            usual.set("look.model", MODELS[0].into());
            usual
        });
        &USUAL
    }

    pub(crate) fn read(all: Map) -> Material {
        Material { all }
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    /// What people call it. Never what anything else goes by.
    pub fn label(&self) -> Option<&Name> {
        self.all.text("label")
    }

    /// Whether it stays when what is unused is removed.
    pub fn keep(&self) -> bool {
        self.all.get("keep") == Some(&Value::Bool(true))
    }

    /// In kg/m³.
    pub fn density(&self) -> f64 {
        let written = self.all.map("made_of").and_then(|m| m.get("density")?.number());
        let written = written.filter(|d| d.is_finite() && *d >= 0.0);
        written.or_else(|| Some(self.stuff()?.density)).unwrap_or(1000.0)
    }

    /// The row of our table, when it is one.
    pub fn stuff(&self) -> Option<&'static Matter> {
        matter(self.all.map("made_of")?.text("stuff")?)
    }

    /// The model of its look, as the file says it, which can be one that isn't known here.
    pub fn model(&self) -> &str {
        let model = self.all.map("look").and_then(|l| l.text("model"));
        model.map_or(MODELS[0], |m| m)
    }

    /// The value of a setting by its path, `principled.base_color`: what the file says, or the default.
    pub fn setting(&self, path: &str) -> Option<&Value> {
        self.value_on_top(path)
            .or_else(|| self.written(path))
            .or_else(|| Some(&material_setting(path)?.default))
    }

    fn written(&self, path: &str) -> Option<&Value> {
        match place(path) {
            [None, None] => self.all.get(path),
            [Some(group), None] => self.all.map(group)?.get(last(path)),
            [_, Some(model)] => self.all.map("look")?.map(model)?.get(last(path)),
        }
    }

    pub(crate) fn put_list(&mut self, name: &str, list: Value) {
        self.all.set(name, list);
    }

    /// Sets a value. Of a look the file only says what is not as usual. What a thing is made of and what lies on it is always written.
    pub fn set(&mut self, path: &str, value: Value) {
        if self.set_on_top(path, &value) {
            return;
        }
        let always = path.starts_with("made_of.") || path == "look.model" || path == "label";
        let usual = !always && material_setting(path).is_some_and(|s| s.default == value);
        let value = if usual { Value::Null } else { value };
        if self.written(path).unwrap_or(&Value::Null) == &value {
            return;
        }
        fn into(all: &mut Map, groups: &[&str], name: &str, value: Value) {
            let Some((group, rest)) = groups.split_first() else {
                return all.put(name, value);
            };
            let mut inner = all.map(group).cloned().unwrap_or_default();
            into(&mut inner, rest, name, value);
            all.set(group, Value::Map(inner));
        }
        let groups: Vec<&str> = place(path).into_iter().flatten().collect();
        into(&mut self.all, &groups, last(path), value);
    }

    /// Makes it of something else. How it looks stays.
    pub fn make_of(&mut self, what: &Matter) {
        self.set("made_of.stuff", what.id.into());
        self.set("made_of.density", what.density.into());
    }

    /// Gives it the look of something, in the model it has. What that says nothing about goes back to the default.
    pub fn look_like(&mut self, what: &Matter) {
        let model = MODELS.into_iter().find(|m| *m == self.model()).unwrap_or(MODELS[0]);
        self.set("look.model", model.into());
        let mut look = self.all.map("look").cloned().unwrap_or_default();
        look.take(model);
        self.all.set("look", Value::Map(look));
        let names = match model {
            "openpbr" => [
                "base_color",
                "base_metalness",
                "specular_roughness",
                "specular_ior",
                "transmission_weight",
            ],
            _ => ["base_color", "metallic", "roughness", "ior", "transmission_weight"],
        };
        let numbers = [what.metallic(), what.roughness, what.ior, what.clear].map(Value::from);
        let values = [Value::from(what.color())].into_iter().chain(numbers);
        for (name, value) in names.into_iter().zip(values) {
            self.set(&format!("{model}.{name}"), value);
        }
    }

    /// The outputs of nodes that say how it looks: what each one gives ([`SURFACE`], [`DISPLACEMENT`], [`NORMAL`] or the path of a number), the node and
    /// its output.
    pub fn feeds(&self) -> impl Iterator<Item = (&Name, &str, &str)> {
        let all = self.all.map("look").and_then(|look| look.map(NODES));
        all.into_iter().flat_map(Map::iter).filter_map(|(to, from)| {
            // an old id can have dots in it, an output can't
            let (node, out) = from.text()?.rsplit_once('.')?;
            Some((to, node, out))
        })
    }

    /// The node and the output that give this.
    pub fn fed(&self, to: &str) -> Option<(&str, &str)> {
        self.feeds()
            .find(|(t, ..)| ***t == *to)
            .map(|(_, node, out)| (node, out))
    }

    /// Lets a node give it, or nothing any more.
    pub fn feed(&mut self, to: &str, from: Option<(&str, &str)>) {
        let mut look = self.all.map("look").cloned().unwrap_or_default();
        let mut nodes = look.map(NODES).cloned().unwrap_or_default();
        nodes.set(
            to,
            from.map_or(Value::Null, |(node, out)| format!("{node}.{out}").as_str().into()),
        );
        look.set(
            NODES,
            if nodes.is_empty() {
                Value::Null
            } else {
                Value::Map(nodes)
            },
        );
        self.all.set("look", Value::Map(look));
    }

    /// The same with other ids of nodes.
    pub fn with_nodes(&self, new: &HashMap<Name, Name>) -> Material {
        let mut changed = self.clone();
        for (to, node, out) in self.feeds() {
            if let Some(node) = new.get(node) {
                changed.feed(to, Some((node, out)));
            }
        }
        changed
    }

    /// Whether its look is that of what it is made of, untouched.
    pub fn looks_plain(&self) -> bool {
        let Some(stuff) = self.stuff() else { return false };
        let mut plain = self.clone();
        plain.look_like(stuff);
        plain == *self
    }

    /// What the file it came from says of it and nobody gets to see, in words.
    pub fn not_shown(&self) -> impl Iterator<Item = &str> {
        let lost = self.all.map(FROM_FILE).and_then(|of| of.get("lost")?.list());
        lost.unwrap_or_default().iter().filter_map(Value::text)
    }

    /// The materials its layers are of.
    pub fn layers_of(&self) -> impl Iterator<Item = &Name> {
        self.layers().map(|layer| layer.material)
    }

    /// The same without what lies on it of this material.
    pub fn without_layer(&self, material: &str) -> Material {
        let mut left = self.clone();
        let of = |m: &Material| {
            let found = m.layers().find(|l| **l.material == *material && !l.id.is_empty());
            found.map(|l| l.id.to_owned())
        };
        while let Some(id) = of(&left) {
            left.take_off(OnTop::Layers, &id);
        }
        // one that a hand wrote without an id
        if let Some(layers) = left.all.get(OnTop::Layers.name()).and_then(Value::list) {
            let is = |l: &&Value| {
                l.map()
                    .and_then(|l| l.text("material"))
                    .is_none_or(|m| **m != *material)
            };
            let rest = Value::List(layers.iter().filter(is).cloned().collect());
            left.put_list(OnTop::Layers.name(), rest);
        }
        left
    }

    /// The same with other ids of materials.
    pub(crate) fn with_ids(&self, new: &HashMap<Name, Name>) -> Material {
        let mut all = self.all.clone();
        if let Some(layers) = all.get("layers").and_then(Value::list) {
            let one = |layer: &Value| {
                let mut layer = layer.clone();
                if let Value::Map(l) = &mut layer
                    && let Some(id) = l.text("material").and_then(|m| new.get(m))
                {
                    l.set("material", Value::Text(id.clone()));
                }
                layer
            };
            let layers = Value::List(layers.iter().map(one).collect());
            all.set("layers", layers);
        }
        Material { all }
    }
}

/// The groups of the file a setting is in.
fn place(path: &str) -> [Option<&str>; 2] {
    match path.split_once('.') {
        Some((group @ ("look" | "made_of"), _)) => [Some(group), None],
        Some((model, _)) => [Some("look"), Some(model)],
        None => [None, None],
    }
}

fn last(path: &str) -> &str {
    path.split_once('.').map_or(path, |(_, last)| last)
}

/// The type of node that gives faces a look.
const MATERIAL_OUTPUTS: [&str; 2] = ["look_output", "field_look"];

/// Whether a setting of this type of node has materials by their names in a file.
pub(crate) fn is_slots(kind: Option<&NodeKind>, setting: &str) -> bool {
    kind.and_then(|k| k.setting(setting))
        .is_some_and(|s| matches!(s.kind, Kind::Materials))
}

impl Scene {
    /// The material of an object: the one it names, else the scene's, else [`Material::usual`]. With its id, when the scene has it.
    pub fn material_of(&self, object: &Object) -> (Option<&Name>, &Material) {
        let own = object.material().and_then(|m| self.materials().full(m));
        match own.or_else(|| self.default_material()) {
            Some((id, material)) => (Some(id), material),
            None => (None, Material::usual()),
        }
    }

    /// Whether an object names a material that is there.
    pub fn has_material(&self, object: &Object) -> bool {
        object.material().is_some_and(|m| self.materials().get(m).is_some())
    }

    /// What a face says it is made of: a material by its id, or by its name.
    pub fn material_said(&self, said: &str) -> Option<(&Name, &Material)> {
        let named = || {
            let mut all = self.materials().iter();
            all.find(|(_, m)| m.label().is_some_and(|l| **l == *said))
                .map(|(id, m)| (id, &**m))
        };
        self.materials().full(said).or_else(named)
    }

    /// The materials that a setting of a node names: faces may be made of them.
    pub fn materials_in_nodes(&self) -> BTreeSet<Name> {
        self.materials_in(self.nodes().iter().map(|(_, node)| &**node))
    }

    /// Those that the settings of these nodes name, and of the nodes inside them.
    pub(crate) fn materials_in<'a>(&self, nodes: impl Iterator<Item = &'a Node>) -> BTreeSet<Name> {
        let mut by_word: HashMap<&str, Vec<&Name>> = HashMap::new();
        for (id, material) in self.materials().iter() {
            by_word.entry(id).or_default().push(id);
            if let Some(label) = material.label() {
                by_word.entry(label).or_default().push(id);
            }
        }
        if by_word.is_empty() {
            return BTreeSet::new();
        }
        let mut all = BTreeSet::new();
        let mut look = |node: &Node| {
            // what an attribute is called is no material, and nor is a choice, but for what a shape is made of
            let kind = self.kind(node);
            let can = |id: &str| {
                let is_text = |s: &Setting| matches!(s.kind, Kind::Text);
                id == "material" || *id != *"name" && kind.and_then(|k| k.setting(id)).is_none_or(is_text)
            };
            let settings = node.all().map("params").into_iter().flat_map(Map::iter);
            for (id, value) in settings {
                if let Some(slots) = value.map().filter(|_| is_slots(kind, id)) {
                    let ids = slots.iter().filter_map(|(_, id)| id.text());
                    all.extend(ids.filter_map(|id| self.materials().name(id)).cloned());
                } else if let Some(found) = value.text().filter(|_| can(id)).and_then(|w| by_word.get(w.trim())) {
                    all.extend(found.iter().map(|id| (*id).clone()));
                }
            }
        };
        let (mut inside, mut seen) = (vec![], HashSet::new());
        for node in nodes {
            look(node);
            inside.extend(self.asset(node));
        }
        while let Some(asset) = inside.pop() {
            if seen.insert(std::ptr::from_ref(asset)) {
                for (_, node) in &asset.nodes {
                    look(node);
                    inside.extend(self.asset(node));
                }
            }
        }
        all
    }

    /// What the faces of a geometry say that a Material Output gave its look: the node and the output that are wired into its shader. An
    /// empty one where nothing is, and none where this is no such node.
    pub fn output_shader(&self, node: &str) -> Option<Option<(&Name, &Name)>> {
        let (id, _) = (self.nodes().full(node)).filter(|(_, node)| MATERIAL_OUTPUTS.contains(&&*node.kind))?;
        let mut wires = self.wires_in(id).filter(|w| *w.into == *"shader" && !w.muted());
        Some(wires.next().map(|w| (&w.from, &w.out)))
    }

    /// The nodes that are wired into the shader of a Material Output.
    pub fn output_shaders(&self) -> impl Iterator<Item = &Name> {
        let all = self
            .nodes()
            .iter()
            .filter(|(_, node)| MATERIAL_OUTPUTS.contains(&&*node.kind));
        all.filter_map(|(id, _)| Some(self.output_shader(id)??.0))
    }

    /// What the steps of an object take from files, and the materials that stand for what is made of something there: the node, its
    /// setting and the names in the file with the ids.
    pub fn material_slots(&self, object: &Object) -> Vec<(Name, Name, Map)> {
        // not through thousands of steps: this is asked for while a person looks at it
        let steps = object.node().map_or(vec![], |node| self.steps(node, 200));
        let of = |step: &Name| {
            let node = self.nodes().get(step)?;
            let kind = self.kind(node)?;
            let slots = kind.settings.iter().find(|s| matches!(s.kind, Kind::Materials))?;
            let all = node.setting(&slots.id)?.map().filter(|all| !all.is_empty())?;
            Some((step.clone(), slots.id.clone(), all.clone()))
        };
        steps.iter().filter_map(of).collect()
    }

    /// The material of all objects that name none.
    pub fn default_material(&self) -> Option<(&Name, &Material)> {
        self.materials().full(self.graph.text(DEFAULT)?)
    }

    pub fn set_default_material(&mut self, id: Option<&str>) {
        self.set_graph(DEFAULT, id.map_or(Value::Null, Value::from));
    }

    /// Materials that this node gives something.
    pub fn materials_fed_by<'a>(&'a self, node: &'a str) -> impl Iterator<Item = &'a Name> {
        let all = self.materials().iter();
        all.filter(move |(_, m)| m.feeds().any(|(_, n, _)| n == node))
            .map(|(id, _)| id)
    }

    /// The nodes that say how these materials look, with all they are made from.
    pub fn nodes_of_materials<'a>(&self, all: impl Iterator<Item = &'a Material>) -> BTreeSet<Name> {
        let feeds = all.flat_map(|m| m.feeds().map(|(_, node, _)| node));
        let mut next: Vec<Name> = feeds.filter_map(|n| self.nodes().name(n).cloned()).collect();
        let mut seen = BTreeSet::new();
        while let Some(node) = next.pop() {
            if seen.insert(node.clone()) {
                next.extend(self.wires_in(&node).map(|w| w.from.clone()));
            }
        }
        seen
    }

    /// Whether nodes here give a material the same as others give one of another scene, whatever their ids are and wherever they lie.
    pub(crate) fn fed_alike(&self, ours: &Material, other: &Scene, theirs: &Material) -> bool {
        let mut next = vec![];
        let (a, b): (Vec<_>, Vec<_>) = (ours.feeds().collect(), theirs.feeds().collect());
        let ends = |a: &(&Name, &str, &str), b: &(&Name, &str, &str)| a.0 == b.0 && a.2 == b.2;
        if a.len() != b.len() || !a.iter().zip(&b).all(|(a, b)| ends(a, b)) {
            return false;
        }
        next.extend(a.iter().zip(&b).map(|(a, b)| (Name::from(a.1), Name::from(b.1))));
        let but_place = |node: &Node| {
            let mut all = node.all().clone();
            ["pos", "label", "net", "size", "action"]
                .into_iter()
                .for_each(|name| drop(all.take(name)));
            all
        };
        // its keys count too, not what holds them: that has another id here
        fn keys(of: &Scene, node: &Node) -> Option<Map> {
            let mut all = of.actions().get(node.action()?)?.all().clone();
            drop(all.take("label"));
            Some(all)
        }
        let mut seen = HashSet::new();
        while let Some(pair) = next.pop() {
            if seen.contains(&pair) {
                continue;
            }
            let (a, b) = &pair;
            match (self.nodes().get(a), other.nodes().get(b)) {
                (None, None) => {}
                (Some(x), Some(y)) if but_place(x) == but_place(y) && keys(self, x) == keys(other, y) => {
                    let (x, y): (Vec<_>, Vec<_>) = (self.wires_in(a).collect(), other.wires_in(b).collect());
                    if x.len() != y.len() || !x.iter().zip(&y).all(|(x, y)| x.out == y.out && x.into == y.into) {
                        return false;
                    }
                    next.extend(x.iter().zip(&y).map(|(x, y)| (x.from.clone(), y.from.clone())));
                }
                _ => return false,
            }
            seen.insert(pair);
        }
        true
    }

    /// A name that no material has yet: `Steel`, then `Steel.001`.
    pub fn free_material_label(&self, like: &str) -> String {
        free_label(like, &self.material_labels())
    }

    pub(crate) fn material_labels(&self) -> HashSet<Name> {
        let all = self.materials().iter();
        all.filter_map(|(_, m)| m.label().cloned()).collect()
    }

    /// What nothing uses: materials that no object names, nor a node, nor the scene, nor a layer of one that is used. What is marked with
    /// "keep" stays, with its layers.
    pub fn unused_materials(&self) -> Vec<Name> {
        let in_nodes = self.materials_in_nodes();
        let used = self.materials().iter().filter(|(id, material)| {
            material.keep()
                || in_nodes.contains(*id)
                || self.objects_made_of(id).next().is_some()
                || self.graph.text(DEFAULT) == Some(id)
        });
        let mut next: Vec<&Name> = used.map(|(id, _)| id).collect();
        let mut used = HashSet::new();
        while let Some(id) = next.pop() {
            if let Some((id, material)) = self.materials().full(id)
                && used.insert(id)
            {
                next.extend(material.layers_of());
            }
        }
        let all = self.materials().in_order().into_iter();
        all.map(|(id, _)| id).filter(|id| !used.contains(id)).cloned().collect()
    }
}

/// A name like this one that is not among these.
pub(crate) fn free_label(like: &str, all: &HashSet<Name>) -> String {
    if !all.contains(like) {
        return like.to_owned();
    }
    let stem = crate::stem(like);
    let mut names = (1u64..).map(|i| format!("{stem}.{i:03}"));
    names.find(|n| !all.contains(&**n)).expect("numbers don't end")
}

/// The setting of a material with this path.
pub fn material_setting(path: &str) -> Option<&'static Setting> {
    static BY_ID: LazyLock<HashMap<&str, &Setting>> = LazyLock::new(|| {
        let all = SETTINGS.iter().flat_map(|(_, _, all)| all);
        all.map(|s| (&*s.id, s)).collect()
    });
    BY_ID.get(path).copied()
}

/// The settings to show for a look in this model, by the part of the panel they are in. Only those something reads.
pub fn material_settings(model: &str) -> impl Iterator<Item = (&'static str, &'static [Setting])> {
    let model = MODELS.into_iter().find(|m| *m == model);
    let shown = SETTINGS.iter().filter(move |(of, ..)| of.is_none() || *of == model);
    shown.map(|(_, name, all)| (*name, &**all))
}

type Part = (Option<&'static str>, &'static str, Vec<Setting>);

static SETTINGS: LazyLock<Vec<Part>> = LazyLock::new(|| {
    let setting = |id: &str, name: &str, help: &str, unit: &str, kind, default: Value| Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: unit.into(),
        kind,
        default,
    };
    let range = |[min, max]: [f64; 2], usual, step, decimals| Range {
        min,
        max,
        usual,
        step,
        decimals,
        whole: false,
    };
    let switch = |id, name, help, on: bool| setting(id, name, help, "", Kind::Switch, on.into());
    let part = |id, name, help, default: f64| {
        let kind = Kind::Number(range([0.0, 1.0], Some([0.0, 1.0]), 0.01, 3));
        setting(id, name, help, "", kind, default.into())
    };
    let color = |id, name, help, default: f64| {
        let kind = Kind::Color(range([0.0, 1.0], Some([0.0, 1.0]), 0.01, 3));
        setting(id, name, help, "", kind, [default; 3].into())
    };
    let number = |id, name, help, unit, ends, usual, default: f64| {
        setting(
            id,
            name,
            help,
            unit,
            Kind::Number(range(ends, Some(usual), 0.01, 3)),
            default.into(),
        )
    };
    let three = |id, name, help, default: [f64; 3]| {
        let kind = Kind::Numbers(range([0.0, 1e6], Some([0.0, 1.0]), 0.01, 3));
        setting(id, name, help, "", kind, default.into())
    };
    let ior = |id, name, default| {
        let help = "How strongly light bends on its way in: water 1.33, glass 1.5, diamond 2.42";
        number(id, name, help, "", [1.0, 1000.0], [1.0, 2.5], default)
    };
    let choice =
        |id, name, help, all: Vec<Name>, default: &str| setting(id, name, help, "", Kind::Choice(all), default.into());
    let whole = Kind::Number(Range {
        whole: true,
        ..range([-1000.0, 1000.0], None, 1.0, 0)
    });
    let (blender, open) = (Some(MODELS[0]), Some(MODELS[1]));
    vec![
        (
            None,
            "Made Of",
            vec![
                choice(
                    "made_of.stuff",
                    "Made Of",
                    "What it is through and through. It brings its density",
                    MATTER.iter().map(|m| m.id.into()).collect(),
                    "plastic",
                ),
                number(
                    "made_of.density",
                    "Density",
                    "How much a cubic meter weighs. Water is 1000, wood about 600, steel 7850",
                    "kg/m³",
                    [0.0, 1e6],
                    [0.0, 20000.0],
                    1050.0,
                ),
            ],
        ),
        (
            None,
            "Look",
            vec![choice(
                "look.model",
                "Model",
                "Which numbers the look is told in: Blender's Principled or the OpenPBR standard. Each keeps its own",
                MODELS.map(Name::from).into(),
                MODELS[0],
            )],
        ),
        (
            None,
            LAYERS_PART,
            vec![number(
                "worn",
                "Worn Away",
                "How much has gone from the top. Where that is more than a layer is thick, what is below shows. Let a node say it for scratches and worn edges. Without layers it only dents the surface",
                "m",
                [0.0, 1.0],
                [0.0, 0.001],
                0.0,
            )],
        ),
        (
            blender,
            "Surface",
            vec![
                color("principled.base_color", "Base Color", "", 0.8),
                part(
                    "principled.metallic",
                    "Metallic",
                    "1 is metal, 0 is everything else",
                    0.0,
                ),
                part("principled.roughness", "Roughness", "0 is a mirror, 1 is dull", 0.5),
                ior("principled.ior", "IOR", 1.5),
                part("principled.alpha", "Alpha", "0 isn't there at all", 1.0),
                switch(
                    "principled.thin_wall",
                    "Thin Wall",
                    "A pane, a leaf or a bubble: light goes straight through, and there is no inside",
                    false,
                ),
                part(
                    "principled.diffuse_roughness",
                    "Diffuse Roughness",
                    "Chalk and clay: flatter shading",
                    0.0,
                ),
            ],
        ),
        (
            blender,
            "Subsurface",
            vec![
                part(
                    "principled.subsurface_weight",
                    "Weight",
                    "How much light goes under the surface and comes out elsewhere, as in wax, marble, milk and leaves",
                    0.0,
                ),
                three(
                    "principled.subsurface_radius",
                    "Radius",
                    "How far red, green and blue go under the surface, times the scale",
                    [1.0, 0.2, 0.1],
                ),
                number(
                    "principled.subsurface_scale",
                    "Scale",
                    "How far light goes where the radius is 1. Skin takes about a millimeter, wax and marble up to a few centimeters",
                    "m",
                    [0.0, 1e6],
                    [0.0, 0.1],
                    0.05,
                ),
                number(
                    "principled.subsurface_anisotropy",
                    "Anisotropy",
                    "Where light under the surface goes when it is scattered: 1 on ahead, 0 to all sides, -1 back. Of a thin wall: how much goes on behind it, from none at -1 to all at 1",
                    "",
                    [-1.0, 1.0],
                    [-1.0, 1.0],
                    0.0,
                ),
            ],
        ),
        (
            blender,
            "Specular",
            vec![
                part(
                    "principled.specular_ior_level",
                    "IOR Level",
                    "0.5 leaves the reflection as the IOR says, 0 takes it away",
                    0.5,
                ),
                color("principled.specular_tint", "Tint", "", 1.0),
                part(
                    "principled.anisotropic",
                    "Anisotropic",
                    "Brushed metal: the shine stretches across the grain",
                    0.0,
                ),
                part(
                    "principled.anisotropic_rotation",
                    "Anisotropic Rotation",
                    "1 is a full turn",
                    0.0,
                ),
            ],
        ),
        (
            blender,
            "Transmission",
            vec![
                part("principled.transmission_weight", "Weight", "1 is glass", 0.0),
                number(
                    "principled.transmission_depth",
                    "Depth",
                    "How thick it is where Base Color is what is left of white light. Thicker parts are darker. At 0 it has that color at the surface, however thick it is",
                    "m",
                    [0.0, 1e6],
                    [0.0, 1.0],
                    0.0,
                ),
                color(
                    "principled.transmission_scatter",
                    "Scatter",
                    "With a depth: how much light is scattered on its way through, as in tea, milk glass and ice with air in it",
                    0.0,
                ),
                number(
                    "principled.transmission_scatter_anisotropy",
                    "Scatter Anisotropy",
                    "Where scattered light goes: 1 on ahead, 0 to all sides, -1 back",
                    "",
                    [-1.0, 1.0],
                    [-1.0, 1.0],
                    0.0,
                ),
                number(
                    "principled.transmission_dispersion_scale",
                    "Dispersion Scale",
                    "How much it splits light into its colors, as a prism does. 1 is as the number below says, 0 bends all colors alike and is quicker",
                    "",
                    [0.0, 1e3],
                    [0.0, 1.0],
                    0.0,
                ),
                number(
                    "principled.transmission_dispersion_abbe_number",
                    "Dispersion Abbe Number",
                    "Less splits colors more. Water has 56, window glass 59, diamond 55, flint glass 36",
                    "",
                    [1.0, 1e3],
                    [9.0, 91.0],
                    20.0,
                ),
            ],
        ),
        (
            blender,
            "Coat",
            vec![
                part("principled.coat_weight", "Weight", "A clear varnish over all else", 0.0),
                part("principled.coat_roughness", "Roughness", "", 0.03),
                ior("principled.coat_ior", "IOR", 1.5),
                color("principled.coat_tint", "Tint", "", 1.0),
            ],
        ),
        (
            blender,
            "Sheen",
            vec![
                part("principled.sheen_weight", "Weight", "Dust and velvet", 0.0),
                part("principled.sheen_roughness", "Roughness", "", 0.5),
                color("principled.sheen_tint", "Tint", "", 1.0),
            ],
        ),
        (
            blender,
            "Emission",
            vec![
                color("principled.emission_color", "Color", "", 1.0),
                number(
                    "principled.emission_strength",
                    "Strength",
                    "How much it glows. 1 shows the color as it is",
                    "",
                    [0.0, 1e6],
                    [0.0, 10.0],
                    0.0,
                ),
            ],
        ),
        (
            blender,
            "Thin Film",
            vec![
                number(
                    "principled.thin_film_thickness",
                    "Thickness",
                    "As on a soap bubble or on oil. 0: no film",
                    "nm",
                    [0.0, 1e5],
                    [0.0, 1000.0],
                    0.0,
                ),
                ior("principled.thin_film_ior", "IOR", 1.33),
            ],
        ),
        (
            open,
            "Base",
            vec![
                part("openpbr.base_weight", "Weight", "", 1.0),
                color("openpbr.base_color", "Color", "", 0.8),
                part(
                    "openpbr.base_metalness",
                    "Metalness",
                    "1 is metal, 0 is everything else",
                    0.0,
                ),
                part("openpbr.base_diffuse_roughness", "Diffuse Roughness", "", 0.0),
            ],
        ),
        (
            open,
            "Specular",
            vec![
                number(
                    "openpbr.specular_weight",
                    "Weight",
                    "1 leaves the reflection as the IOR says, 0 takes it away",
                    "",
                    [0.0, 1000.0],
                    [0.0, 1.0],
                    1.0,
                ),
                color("openpbr.specular_color", "Color", "", 1.0),
                part(
                    "openpbr.specular_roughness",
                    "Roughness",
                    "0 is a mirror, 1 is dull",
                    0.3,
                ),
                part("openpbr.specular_roughness_anisotropy", "Anisotropy", "", 0.0),
                ior("openpbr.specular_ior", "IOR", 1.5),
            ],
        ),
        (
            open,
            "Transmission",
            vec![
                part("openpbr.transmission_weight", "Weight", "1 is glass", 0.0),
                color("openpbr.transmission_color", "Color", "", 1.0),
                number(
                    "openpbr.transmission_depth",
                    "Depth",
                    "How thick it is where Color is what is left of white light. Thicker parts are darker. At 0 it has that color at the surface, however thick it is",
                    "m",
                    [0.0, 1e6],
                    [0.0, 1.0],
                    0.0,
                ),
                color(
                    "openpbr.transmission_scatter",
                    "Scatter",
                    "With a depth: how much light is scattered on its way through, as in tea, milk glass and ice with air in it",
                    0.0,
                ),
                number(
                    "openpbr.transmission_scatter_anisotropy",
                    "Scatter Anisotropy",
                    "Where scattered light goes: 1 on ahead, 0 to all sides, -1 back",
                    "",
                    [-1.0, 1.0],
                    [-1.0, 1.0],
                    0.0,
                ),
                number(
                    "openpbr.transmission_dispersion_scale",
                    "Dispersion Scale",
                    "How much it splits light into its colors, as a prism does. 1 is as the number below says, 0 bends all colors alike and is quicker",
                    "",
                    [0.0, 1e3],
                    [0.0, 1.0],
                    0.0,
                ),
                number(
                    "openpbr.transmission_dispersion_abbe_number",
                    "Dispersion Abbe Number",
                    "Less splits colors more. Water has 56, window glass 59, diamond 55, flint glass 36",
                    "",
                    [1.0, 1e3],
                    [9.0, 91.0],
                    20.0,
                ),
            ],
        ),
        (
            open,
            "Subsurface",
            vec![
                part(
                    "openpbr.subsurface_weight",
                    "Weight",
                    "How much light goes under the surface and comes out elsewhere, as in wax, marble, milk and leaves",
                    0.0,
                ),
                color("openpbr.subsurface_color", "Color", "", 0.8),
                number(
                    "openpbr.subsurface_radius",
                    "Radius",
                    "How far light goes under the surface, on the mean, before it is scattered",
                    "m",
                    [0.0, 1e6],
                    [0.0, 1.0],
                    1.0,
                ),
                three(
                    "openpbr.subsurface_radius_scale",
                    "Radius Scale",
                    "How much of that red, green and blue get",
                    [1.0, 0.5, 0.25],
                ),
                number(
                    "openpbr.subsurface_scatter_anisotropy",
                    "Anisotropy",
                    "Where light under the surface goes when it is scattered: 1 on ahead, 0 to all sides, -1 back. Of a thin wall: how much goes on behind it, from none at -1 to all at 1",
                    "",
                    [-1.0, 1.0],
                    [-1.0, 1.0],
                    0.0,
                ),
            ],
        ),
        (
            open,
            "Coat",
            vec![
                part("openpbr.coat_weight", "Weight", "A clear varnish over all else", 0.0),
                color("openpbr.coat_color", "Color", "", 1.0),
                part("openpbr.coat_roughness", "Roughness", "", 0.0),
                part("openpbr.coat_roughness_anisotropy", "Anisotropy", "", 0.0),
                ior("openpbr.coat_ior", "IOR", 1.6),
                part(
                    "openpbr.coat_darkening",
                    "Darkening",
                    "How much the varnish deepens the color below",
                    1.0,
                ),
            ],
        ),
        (
            open,
            "Fuzz",
            vec![
                part("openpbr.fuzz_weight", "Weight", "Dust and velvet", 0.0),
                color("openpbr.fuzz_color", "Color", "", 1.0),
                part("openpbr.fuzz_roughness", "Roughness", "", 0.5),
            ],
        ),
        (
            open,
            "Thin Film",
            vec![
                part(
                    "openpbr.thin_film_weight",
                    "Weight",
                    "As on a soap bubble or on oil",
                    0.0,
                ),
                number(
                    "openpbr.thin_film_thickness",
                    "Thickness",
                    "",
                    "µm",
                    [0.0, 100.0],
                    [0.0, 1.0],
                    0.5,
                ),
                ior("openpbr.thin_film_ior", "IOR", 1.4),
            ],
        ),
        (
            open,
            "Emission",
            vec![
                number(
                    "openpbr.emission_luminance",
                    "Luminance",
                    "How much it glows",
                    "nits",
                    [0.0, 1e9],
                    [0.0, 10000.0],
                    0.0,
                ),
                color("openpbr.emission_color", "Color", "", 1.0),
            ],
        ),
        (
            open,
            "Geometry",
            vec![
                part("openpbr.geometry_opacity", "Opacity", "0 isn't there at all", 1.0),
                switch(
                    "openpbr.geometry_thin_walled",
                    "Thin Walled",
                    "A pane, a leaf or a bubble: light goes straight through, and there is no inside",
                    false,
                ),
            ],
        ),
        (
            None,
            "More",
            vec![
                switch(
                    "transparent_shadow",
                    "Transparent Shadows",
                    "Light goes through its holes. Off: its shadow is that of a solid thing",
                    true,
                ),
                switch(
                    "backface_culling",
                    "Hide Back",
                    "The camera looks through it from behind (Blender's Backface Culling)",
                    false,
                ),
                switch(
                    "backface_culling_shadow",
                    "Hide Back in Shadows",
                    "Light goes through it from behind too",
                    false,
                ),
                switch(
                    "bump_correction",
                    "Bump Map Correction",
                    "Light comes up softly on bumps, without hard black edges between light and shade",
                    true,
                ),
                choice(
                    "displacement_method",
                    "Displacement",
                    "What Displacement does: only change how light falls, move the surface for real, or both. Lines, dots and shapes without an end always show bumps",
                    ["bump", "displacement", "both"].map(Name::from).into(),
                    "bump",
                ),
                choice(
                    "glass_shadow",
                    "Glass Shadow",
                    "How light of lamps comes through glass to what is behind it. Caustic: bent, as in the world, with bright patterns. Straight: an even shadow in the color of the glass, without grain. Dark: not at all",
                    ["caustic", "straight", "dark"].map(Name::from).into(),
                    "caustic",
                ),
                setting(
                    "priority",
                    "Priority",
                    "Where two clear things reach into each other, the one with more counts, as a glass over the drink in it. Of two with the same, the one that bends light more",
                    "",
                    whole,
                    0.into(),
                ),
                switch("keep", "Keep", "Stays when unused things are cleaned up", false),
                setting("note", "Note", "For whoever opens the scene", "", Kind::Text, "".into()),
            ],
        ),
    ]
});

#[test]
fn a_material_says_only_what_is_not_as_usual() {
    let steel = matter("steel").unwrap();
    let mut one = Material::new("Steel", steel);
    assert!(one.looks_plain());
    assert_eq!(one.density(), 7850.0);
    let before = one.clone();
    // the other model has its own numbers, and coming back loses nothing
    one.set("look.model", "openpbr".into());
    one.set("openpbr.coat_weight", 0.5.into());
    one.set("principled.roughness", 0.5.into()); // the default: it goes
    let look = one.all().map("look").unwrap();
    assert!(look.map("principled").unwrap().get("roughness").is_none());
    assert_eq!(one.setting("principled.roughness"), Some(&0.5.into()));
    assert_eq!(one.setting("openpbr.coat_ior"), Some(&1.6.into()));
    one.set("principled.roughness", 0.3.into());
    one.set("look.model", "principled".into());
    one.set("openpbr.coat_weight", 0.0.into());
    for path in ["principled.base_color", "principled.metallic", "principled.roughness"] {
        assert_eq!(one.setting(path), before.setting(path), "{path}");
    }
}
