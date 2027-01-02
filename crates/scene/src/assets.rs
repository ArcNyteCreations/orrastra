// SPDX-License-Identifier: GPL-3.0-or-later
//! Assets: types of node that are made of nodes. A scene holds each version of those it uses. To work a scene out, every node of
//! such a type is opened up into the nodes inside it, so nothing further on knows of assets.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use crate::scene::apart;
use crate::{Action, Kind, Map, Name, Node, NodeKind, Scene, Setting, Socket, Value, Wire, kind};

/// What the ids of all such types begin with.
pub const ASSET: &str = "asset.";
pub(crate) const DEEPEST: usize = 32; // assets in assets
const READ_DEEPEST: usize = 200; // far more than can be opened, and far less than the stack has room for
const MOST: usize = 100_000; // nodes one asset may open into
const HOLDS_ITSELF: &str = "It holds itself, so it never ends. Take it out of its own inside";
const TOO_MANY: &str =
    "It opens into more than 100,000 nodes, or has assets in assets more than 32 deep. Make it of fewer";
const TAKEN: &str =
    "A node of this scene has the same id as a node inside it. Copy that node, paste it and delete the old one";

/// One version of an asset.
#[derive(Debug)]
pub struct Asset {
    pub kind: NodeKind,
    pub version: i64,
    pub help: Name,
    /// The nodes inside, by the ids they have there, and the wires between them.
    pub nodes: Vec<(Name, Node)>,
    pub wires: Vec<Wire>,
    /// The keys of the nodes inside.
    actions: HashMap<Name, Action>,
    /// For each input, where inside it goes.
    pub inputs: Vec<Vec<InnerInput>>,
    /// For each output, the node inside and its output.
    pub outputs: Vec<(Name, Name)>,
    /// For each setting, the node inside and its setting that it stands for.
    pub settings: Vec<(Name, Name)>,
    /// How many nodes it opens into.
    opens_into: usize,
}

/// An input of a node inside an asset, which gets what comes into the asset.
#[derive(Debug)]
pub struct InnerInput {
    pub node: Name,
    pub socket: Name,
    /// Its wire's place among all that end in that node, for inputs that take several and go by their order. An old file
    /// doesn't say; then it comes before those from inside.
    pub place: Option<usize>,
}

/// The assets of a scene, by type and version.
pub(crate) type Assets = HashMap<Name, Vec<&'static Asset>>;

/// Reads `graph.assets` of a file. What can't be read stays in the file and is not there.
pub(crate) fn read(all: Option<&Map>) -> Assets {
    let Some(all) = all else { return Assets::new() };
    let mut reader = Reader {
        all,
        done: HashMap::new(),
        deep: 0,
    };
    let mut assets = Assets::new();
    for (id, versions) in all.iter() {
        let Value::Map(versions) = versions else { continue };
        let read = versions.iter().filter_map(|(version, _)| reader.one(id, version));
        let mut read: Vec<_> = read.collect();
        read.sort_by_key(|asset| asset.version);
        assets.insert(id.clone(), read);
    }
    assets
}

struct Reader<'a> {
    all: &'a Map,
    /// By type and version. None for what can't be read, and while it is being read.
    done: HashMap<(Name, Name), Option<&'static Asset>>,
    /// How many are being read now, each inside the one before.
    deep: usize,
}

impl Reader<'_> {
    fn one(&mut self, id: &Name, version: &Name) -> Option<&'static Asset> {
        /// Each different one is read once and kept until the end, a few KB for each time an asset is saved: so a type is a
        /// type, wherever it comes from. By what it says, and the assets in it.
        static KEPT: LazyLock<Mutex<HashMap<String, &'static Asset>>> = LazyLock::new(Mutex::default);
        let name = (id.clone(), version.clone());
        if let Some(done) = self.done.get(&name) {
            return *done;
        }
        self.done.insert(name.clone(), None);
        let all = self.all.map(id)?.map(version)?;
        let mut text = Value::Map(all.clone()).write_short();
        let mut nodes = vec![];
        for (inner, node) in all.map("graph")?.map("nodes")?.iter() {
            let node = Node::read(node.clone()).ok()?;
            let asset = match kind(&node.kind) {
                Some(_) => None,
                None => self.inner(&node),
            };
            if let Some(asset) = asset {
                text.push_str(&format!(" {asset:p}"));
            }
            nodes.push((inner.clone(), node, asset));
        }
        let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        let asset = match kept.get(&text) {
            Some(asset) => asset,
            None => {
                let asset: &'static Asset = Box::leak(Box::new(read_one(all, nodes)?));
                kept.insert(text, asset);
                asset
            }
        };
        self.done.insert(name, Some(asset));
        Some(asset)
    }

    fn inner(&mut self, node: &Node) -> Option<&'static Asset> {
        let versions = self.all.map(&node.kind)?;
        let version = node.version().to_string();
        let own = versions.iter().find(|(v, _)| ***v == *version);
        let (version, _) = own.or(versions.iter().last())?;
        if self.deep == READ_DEEPEST {
            return None;
        }
        self.deep += 1;
        let asset = self.one(&node.kind, version);
        self.deep -= 1;
        asset
    }
}

/// `nodes` are those inside, and what they are of when that is an asset.
fn read_one(all: &Map, nodes: Vec<(Name, Node, Option<&'static Asset>)>) -> Option<Asset> {
    let graph = all.map("graph")?;
    let wires = graph.get("links")?.list()?.iter();
    let wires = wires.filter_map(|wire| match wire {
        Value::Map(all) => Wire::read(all.clone()),
        _ => None,
    });
    let wires = wires.collect();
    let actions = graph.map("actions").into_iter().flat_map(Map::iter);
    let actions = actions.filter_map(|(id, one)| Some((id.clone(), Action::read(one.map()?.clone()))));
    let actions = actions.collect();
    let of = |name| all.get(name).and_then(Value::list).unwrap_or_default().iter();
    let maps = |name| {
        of(name).filter_map(|v| match v {
            Value::Map(m) => Some(m),
            _ => None,
        })
    };
    let pair = |v: &Value| {
        Some((
            Name::from(v.list()?.first()?.text()?),
            Name::from(v.list()?.get(1)?.text()?),
        ))
    };
    let mut asset = Asset {
        kind: NodeKind {
            id: all.text("type")?.clone(),
            name: all.text("label").or(all.text("type"))?.clone(),
            group: "asset".into(),
            inputs: vec![],
            outputs: vec![],
            settings: vec![],
        },
        version: all.get("version")?.number()? as i64,
        help: all.text("help").cloned().unwrap_or_default(),
        nodes: vec![],
        wires,
        actions,
        inputs: vec![],
        outputs: vec![],
        settings: vec![],
        opens_into: nodes.len(),
    };
    for asset_in_it in nodes.iter().filter_map(|(.., asset)| *asset) {
        asset.opens_into = asset.opens_into.saturating_add(asset_in_it.opens_into);
    }
    let socket = |m: &Map| {
        Some(Socket {
            id: m.text("name")?.clone(),
            carries: m.text("type")?.clone(),
            many: false,
        })
    };
    for input in maps("inputs") {
        asset.kind.inputs.push(socket(input)?);
        let to = input.get("to").and_then(Value::list).unwrap_or_default();
        let inner = |v: &Value| {
            let (node, socket) = pair(v)?;
            let place = v.list()?.get(2).and_then(Value::number).map(|n| n as usize);
            Some(InnerInput { node, socket, place })
        };
        asset.inputs.push(to.iter().filter_map(inner).collect());
    }
    for output in maps("outputs") {
        asset.kind.outputs.push(socket(output)?);
        let from = (output.text("node")?.clone(), output.text("socket")?.clone());
        asset.outputs.push(from);
    }
    for shown in maps("params") {
        let (node, setting) = shown.text("target")?.split_once('.')?;
        let Some((_, inside, inner)) = nodes.iter().find(|(id, ..)| **id == *node) else {
            continue;
        };
        let of = kind(&inside.kind).or(inner.map(|a| &a.kind));
        let Some(from) = of.and_then(|k| k.setting(setting)) else {
            continue;
        };
        asset.settings.push((node.into(), setting.into()));
        asset.kind.settings.push(Setting {
            id: shown.text("name")?.clone(),
            name: shown.text("label").unwrap_or(&from.name).clone(),
            default: inside.setting(setting).unwrap_or(&from.default).clone(),
            ..from.clone()
        });
    }
    asset.nodes = nodes.into_iter().map(|(id, node, _)| (id, node)).collect();
    Some(asset)
}

impl Asset {
    /// A node inside as it is in one that was opened: with the settings of `node`, the asset's own, and with its keys beside it.
    /// Those of `node` are in `keys`. `names` says what those inside are called there.
    pub fn inside(
        &self,
        id: &str,
        node: &Node,
        keys: Option<&Action>,
        names: &HashMap<Name, Name>,
    ) -> Option<(Node, Option<Action>)> {
        let one = &self.nodes.iter().find(|(inner, _)| **inner == *id)?.1;
        let own = one.action().and_then(|a| self.actions.get(a));
        // before it gets what is said outside, which names other nodes
        let (mut one, mut own) = (one.with_ids(names), own.map(|own| own.with_ids(names)));
        for ((of, setting), shown) in self.settings.iter().zip(&self.kind.settings) {
            // parts that the asset's own node says nothing of are those that are picked inside, by the names they have there
            let says = !matches!(shown.kind, Kind::Parts) || node.setting(&shown.id).is_some();
            if **of == *id && says {
                one.take_setting(setting, node, &shown.id, &shown.default);
                own = Action::with_setting(own, setting, keys, &shown.id);
            }
        }
        if one.action().is_some() {
            one.set_all("action", Value::Null);
        }
        Some((one, own))
    }

    /// The wires between the nodes inside and those that come in from outside, `came`, where they go. `name` says what a node
    /// inside is called there. Those that end in one node are in their order.
    pub fn wires_inside(&self, came: &[Arc<Wire>], name: impl Fn(&str) -> Name) -> Vec<Wire> {
        let all = self.inputs.iter().flatten();
        let taken: HashSet<_> = all.filter_map(|to| Some((&to.node, to.place?))).collect();
        let mut wires: Vec<(Option<usize>, Wire)> = vec![];
        for (input, to) in self.kind.inputs.iter().zip(&self.inputs) {
            for wire in came.iter().filter(|w| w.into == input.id) {
                for to in to {
                    let inner = name(&to.node);
                    wires.push((to.place, wire.joining((&wire.from, &wire.out), (&inner, &to.socket))));
                }
            }
        }
        // those from inside have the places that are left
        let mut next: HashMap<&Name, usize> = HashMap::new();
        for wire in &self.wires {
            let place = next.entry(&wire.to).or_default();
            while taken.contains(&(&wire.to, *place)) {
                *place += 1;
            }
            wires.push((Some(*place), wire.between(&name(&wire.from), &name(&wire.to))));
            *place += 1;
        }
        wires.sort_by_key(|(place, _)| *place);
        wires.into_iter().map(|(_, wire)| wire).collect()
    }
}

impl Scene {
    /// The version of an asset a node is of.
    pub fn asset(&self, node: &Node) -> Option<&'static Asset> {
        let all = self.assets.get(&node.kind)?;
        let own = all.iter().find(|a| a.version == node.version());
        own.or(all.last()).copied()
    }

    /// Every asset the scene holds, its newest version, by id.
    pub fn assets(&self) -> Vec<&'static Asset> {
        let mut all: Vec<_> = self.assets.values().filter_map(|a| a.last().copied()).collect();
        all.sort_by(|a, b| a.kind.id.cmp(&b.kind.id));
        all
    }

    /// Whether a node of this type is in the scene or in one of its assets.
    pub fn holds(&self, kind: &str) -> bool {
        let is = |node: &Node| *node.kind == *kind;
        self.nodes().iter().any(|(_, node)| is(node)) || {
            let mut all = self.assets.values().flatten();
            all.any(|asset| asset.nodes.iter().any(|(_, node)| is(node)))
        }
    }

    /// What type a node is of: one of ours, or an asset of this scene.
    pub fn kind(&self, node: &Node) -> Option<&'static NodeKind> {
        kind(&node.kind).or_else(|| self.asset(node).map(|a| &a.kind))
    }

    /// The same for the id of a type. Of an asset it is the newest version.
    pub fn kind_of(&self, id: &str) -> Option<&'static NodeKind> {
        kind(id).or_else(|| self.assets.get(id)?.last().map(|a| &a.kind))
    }

    /// The scene with its assets opened up. None when it has none.
    pub fn with_assets_opened(&self) -> Option<Scene> {
        (!self.assets.is_empty()).then(|| opened(self))
    }

    /// The node that gives what comes out of this one, and by which output, the first if none is named: where an asset is opened
    /// up, one inside it.
    pub(crate) fn giver<'a>(&'a self, mut node: &'a Name, mut out: Option<&'a Name>) -> (&'a Name, Option<&'a Name>) {
        while let Some(asset) = self
            .nodes()
            .get(node)
            .and_then(|n| self.asset(n).filter(|_| !n.muted()))
        {
            let place = |out: &Name| asset.kind.outputs.iter().position(|o| o.id == *out);
            let inside = out.map_or(Some(0), place).and_then(|i| asset.outputs.get(i));
            let inside = inside.and_then(|(id, out)| Some((self.nodes().full(&format!("{node}/{id}"))?.0, out)));
            let Some((inner, from)) = inside else { break };
            (node, out) = (inner, Some(from));
        }
        (node, out)
    }
}

/// A scene with every asset opened up. The nodes inside have the id of their asset in front: `shelf/board`. The asset's own node
/// stays, and nothing comes into it.
#[derive(Clone, Default)]
pub struct Opened {
    own: Scene,
    all: Scene,
    /// The nodes that came out of each asset, or why it stays shut.
    inside: HashMap<Name, Result<Vec<Name>, &'static str>>,
}

impl Opened {
    /// As it is without.
    pub fn own(&self) -> &Scene {
        &self.own
    }

    pub fn all(&self) -> &Scene {
        &self.all
    }

    /// Why the nodes inside an asset are not there. One with an asset in it that can't be opened stays shut as a whole.
    pub fn shut(&self, node: &str) -> Option<&'static str> {
        self.inside.get(node)?.as_ref().err().copied()
    }

    /// Goes to another version of the scene. Gives the nodes that are not as they were, or may not be.
    pub fn go_to(&mut self, scene: Scene) -> Vec<Name> {
        let changed = scene.differs(&self.own).into_iter().collect();
        self.go_on(scene, changed)
    }

    /// The same when it is known which nodes may be others.
    pub fn go_on(&mut self, scene: Scene, mut changed: Vec<Name>) -> Vec<Name> {
        if scene.assets.is_empty() && self.inside.is_empty() {
            (self.own, self.all) = (scene.clone(), scene);
            return changed;
        }
        if !Arc::ptr_eq(&scene.assets, &self.own.assets) {
            // another version of an asset is told by its number, but undoing gives a number out again
            let assets = scene.nodes().iter().filter(|(_, n)| n.kind.starts_with(ASSET));
            changed.extend(assets.map(|(id, _)| id.clone()));
        }
        // an id that a node of the scene and one inside an asset both have: look again whenever it may have come or gone
        let ids: Vec<Name> = changed.iter().filter(|id| id.contains('/')).cloned().collect();
        for id in ids {
            let around = id
                .match_indices('/')
                .filter_map(|(i, _)| self.inside.get_key_value(&id[..i]));
            changed.extend(around.map(|(asset, _)| asset.clone()));
        }
        // the nodes as they were, with what changed; the rest of the scene is new
        let mut all = scene.clone();
        (all.nodes, all.wires) = (self.all.nodes.clone(), self.all.wires.clone());
        all.actions = self.all.actions.clone();
        apart(scene.actions.iter(), self.own.actions.iter(), |id| {
            match scene.actions.get(id) {
                Some(action) => all.actions.set(id, action.clone()),
                None => drop(all.actions.remove(id)),
            }
        });
        let away = |all: &mut Scene, inner: &str| {
            all.actions.remove(&format!("/{inner}"));
            all.remove_node(inner);
        };
        let mut more = vec![];
        for id in &changed {
            for inner in self.inside.remove(id).into_iter().flatten().flatten() {
                away(&mut all, &inner);
                more.push(inner);
            }
        }
        for id in &changed {
            all.take_node(&scene, id);
        }
        for id in &changed {
            if let Some(node) = scene.nodes().get(id)
                && !self.inside.contains_key(id)
                && let Some(asset) = scene.asset(node)
            {
                let mut inside = vec![];
                let opened = open(&mut all, id, node, asset, &mut vec![], &mut inside);
                if opened.is_err() {
                    inside.drain(..).for_each(|inner| away(&mut all, &inner));
                }
                more.extend(inside.iter().cloned());
                self.inside.insert(id.clone(), opened.map(|()| inside));
            }
        }
        changed.extend(more);
        // it has other nodes than the scene that it comes from, so it can't have that one's stamp. For the same scene once more it
        // keeps its own, or everything that goes by the stamp would begin anew
        match scene.stamp() == self.own.stamp() {
            true => all.take_stamp(&self.all),
            false => all.new_stamp(),
        }
        all.touched = None;
        (self.own, self.all) = (scene, all);
        changed
    }
}

/// A scene with its assets opened up, for those who only ask where things are. The newest stay here: that is asked at every
/// picture, and going on from one version to the next takes only what changed.
pub(crate) fn opened(scene: &Scene) -> Scene {
    const MANY: usize = 2; // what the window shows, and what is worked out behind it
    static KEPT: Mutex<Vec<Opened>> = Mutex::new(vec![]);
    let kept = || KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let mut one = {
        let mut all = kept();
        if let Some(i) = all.iter().position(|one| one.own.stamp() == scene.stamp()) {
            let one = all.remove(i);
            let opened = one.all.clone();
            all.push(one);
            return opened;
        }
        match all.len() {
            MANY => all.remove(0),
            _ => all.last().cloned().unwrap_or_default(),
        }
    };
    one.go_to(scene.clone()); // nobody else waits for this
    let opened = one.all.clone();
    let mut all = kept();
    if all.len() == MANY {
        all.remove(0);
    }
    all.push(one);
    opened
}

/// Puts in the nodes inside an asset and adds their ids to `inside`. The error says why it can't be opened.
fn open(
    all: &mut Scene,
    id: &str,
    node: &Node,
    asset: &'static Asset,
    around: &mut Vec<&'static str>,
    inside: &mut Vec<Name>,
) -> Result<(), &'static str> {
    if around.contains(&&*asset.kind.id) {
        return Err(HOLDS_ITSELF);
    }
    if around.len() == DEEPEST || inside.len() + asset.opens_into > MOST {
        return Err(TOO_MANY);
    }
    around.push(&asset.kind.id);
    let name = |inner: &str| format!("{id}/{inner}");
    let keys = node.action().and_then(|a| all.actions.get(a)).cloned();
    // where the asset has an expression, the node inside reads what that comes to
    let mut node = node.clone();
    if let Some(said) = node.all.map("expr").filter(|_| !id.contains(['"', '\\'])) {
        let read = |(channel, _): (&Name, &Value)| (channel.clone(), format!("ch(\"{id}.{channel}\")").as_str().into());
        let read = said.iter().map(read).collect();
        node.all.set("expr", Value::Map(read));
    }
    let node = &node;
    let names = asset.nodes.iter().map(|(inner, _)| (inner.clone(), name(inner).into()));
    let names: HashMap<Name, Name> = names.collect();
    for (inner, _) in &asset.nodes {
        let Some((mut one, own)) = asset.inside(inner, node, keys.as_deref(), &names) else {
            continue;
        };
        let inner = names[inner].clone();
        if all.nodes.get(&inner).is_some() {
            return Err(TAKEN);
        }
        if let Some(own) = own {
            let action = format!("/{inner}"); // no id of ours begins like that
            all.actions.set(&action, own);
            one.set_all("action", (*action).into());
        }
        all.nodes.set(&inner, one);
        inside.push(inner);
    }
    let came: Vec<Arc<Wire>> = all.wires_in(id).cloned().collect();
    for wire in asset.wires_inside(&came, |inner| name(inner).into()) {
        all.wires.add(wire);
    }
    for (inner, one) in &asset.nodes {
        if let Some(asset) = all.asset(one) {
            let inner = name(inner);
            if let Some(one) = all.nodes.get(&inner).cloned() {
                open(all, &inner, &one, asset, around, inside)?;
            }
        }
    }
    around.pop();
    Ok(())
}

/// What of a channel's path, `size.x`, comes after the setting it is for. None when it is for another.
fn rest_of<'a>(channel: &'a str, setting: &str) -> Option<&'a str> {
    let rest = channel.strip_prefix(setting)?;
    (rest.is_empty() || rest.starts_with('.')).then_some(rest)
}

impl Node {
    /// Gives a setting the value another node has for `theirs`, and its expression there. Keys are apart, in actions.
    pub fn take_setting(&mut self, name: &str, from: &Node, theirs: &str, without: &Value) {
        self.set(name, from.setting(theirs).unwrap_or(without).clone());
        let (own, given) = (self.all.map("expr"), from.all.map("expr"));
        if own.is_none() && given.is_none() {
            return;
        }
        let stays = own.into_iter().flat_map(Map::iter);
        let stays = stays.filter(|(channel, _)| rest_of(channel, name).is_none());
        let mut new: Map = stays.map(|(c, v)| (c.clone(), v.clone())).collect();
        for (channel, value) in given.into_iter().flat_map(Map::iter) {
            if let Some(part) = rest_of(channel, theirs) {
                new.set(&format!("{name}{part}"), value.clone());
            }
        }
        self.all.set("expr", Value::Map(new));
    }
}

impl Action {
    /// `own` with the keys that another has for the setting `theirs`, for its setting `name`. None when no keys are left.
    pub fn with_setting(own: Option<Action>, name: &str, from: Option<&Action>, theirs: &str) -> Option<Action> {
        if own.is_none() && from.is_none() {
            return None;
        }
        let mut own = own.unwrap_or_default();
        own.change_channels(|path, keys| rest_of(path, name).is_none().then(|| (path.clone(), keys.clone())));
        if let Some(from) = from {
            let mut given = from.clone();
            given
                .change_channels(|path, keys| Some((format!("{name}{}", rest_of(path, theirs)?).into(), keys.clone())));
            own.add(&given);
        }
        (!own.is_empty()).then_some(own)
    }
}
