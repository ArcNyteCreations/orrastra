// SPDX-License-Identifier: GPL-3.0-or-later
//! MaterialX: materials told by nodes that stand in files of text. What comes out is a plain list of nodes, where graphs in graphs and
//! nodes that the file makes up itself are laid out already. What a node does is not known here.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node as Xml, NodeId, ParsingOptions};

/// A file that is larger is none that people or programs write.
const MOST_BYTES: u64 = 32 << 20;
/// A short file can name nodes of its own in nodes of its own, and lay out more than any computer holds: how many one material may have,
/// and all of a file.
pub(crate) const MOST_NODES: usize = 20_000;
pub(crate) const MOST_IN_ALL: usize = 500_000;
pub(crate) const DEEPEST: usize = 100;

pub struct Recipes {
    pub nodes: Vec<Told>,
    pub materials: Vec<Recipe>,
    /// Other files it takes things from, that are not read.
    pub names: Vec<String>,
    /// How long a length of 1 is that says no unit.
    pub meters: f64,
    /// How many materials were left out, and why the first was.
    pub left_out: Option<(usize, String)>,
}

/// One material, by the places of its nodes in the list.
pub struct Recipe {
    pub name: Arc<str>,
    pub surface: Option<usize>,
    pub displacement: Option<usize>,
    /// What the material says beside these, in the words of the file.
    pub left_out: Vec<String>,
    /// As the file has it, to be kept with a material that nobody here can show as it is meant.
    pub text: Arc<str>,
}

/// A node as a file tells it.
#[derive(Clone, Debug)]
pub struct Told {
    pub kind: String,
    /// What it gives: `float`, `color3` and so on.
    pub gives: String,
    pub inputs: Vec<Input>,
}

#[derive(Clone, Debug)]
pub struct Input {
    pub name: String,
    pub gives: String,
    pub from: From,
    /// Which of its parts, where an older file picks some: `r`, `rgb`.
    pub channels: String,
    /// The color space that holds there.
    pub space: String,
    pub unit: String,
}

#[derive(Clone, Debug)]
pub enum From {
    /// As the file writes it. A file name has what the file puts before all of them.
    Value(String),
    /// An output of the node at this place. An empty name is its only one.
    Node(usize, String),
}

impl Told {
    pub fn input(&self, name: &str) -> Option<&Input> {
        self.inputs.iter().find(|i| i.name == name)
    }
}

impl Recipes {
    pub fn open(path: &Path) -> Result<Recipes> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let size = std::fs::metadata(path)
            .with_context(|| format!("{name} can't be read"))?
            .len();
        ensure!(size <= MOST_BYTES, "{name} is too large for a MaterialX file");
        let text = std::fs::read_to_string(path).with_context(|| format!("{name} can't be read"))?;
        Recipes::read(&text).with_context(|| format!("{name} can't be read as MaterialX"))
    }

    pub fn read(text: &str) -> Result<Recipes> {
        let options = ParsingOptions {
            nodes_limit: 2_000_000,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(text, options)?;
        let root = document.root_element();
        ensure!(root.has_tag_name("materialx"), "it is another kind of XML");
        // looked up for each wire: a walk through all of a large file each time would take minutes
        let mut names = HashMap::new();
        for e in root
            .descendants()
            .filter(|e| e.is_element() && !e.has_tag_name("input"))
        {
            if let (Some(inside), Some(name)) = (e.parent(), e.attribute("name")) {
                names.entry((inside.id(), name)).or_insert(e);
            }
        }
        let mut reads = Reads {
            root,
            names,
            defined: root.children().filter(|e| e.has_tag_name("nodedef")).collect(),
            nodes: vec![],
            known: HashMap::new(),
            insides: 0,
            first: (0, 0),
        };
        let mut materials = vec![];
        let mut wrong: Option<(usize, anyhow::Error)> = None;
        let whole: Arc<str> = text.into();
        let ours = |kind: &'static str| root.children().filter(move |e| e.attribute("type") == Some(kind));
        for material in ours("material").filter(|e| e.is_element()) {
            let mut made = Recipe {
                name: material.attribute("name").unwrap_or("material").into(),
                surface: None,
                displacement: None,
                left_out: vec![],
                text: whole.clone(),
            };
            reads.first = (reads.nodes.len(), reads.insides);
            let mut all = || -> Result<()> {
                for input in inputs(material) {
                    let name = input.attribute("name").unwrap_or_default();
                    let node = match reads.input(input, &Scope::top())?.from {
                        From::Node(at, _) => Some(at),
                        From::Value(_) => None,
                    };
                    match name {
                        "surfaceshader" => made.surface = node,
                        "displacementshader" => made.displacement = node,
                        _ if node.is_some() => made.left_out.push(name.to_owned()),
                        _ => {}
                    }
                }
                Ok(())
            };
            // the others are whole
            if let Err(why) = all() {
                reads.forget();
                wrong.get_or_insert((0, why)).0 += 1;
                continue;
            }
            materials.push(made);
        }
        if materials.is_empty()
            && let Some((_, why)) = wrong
        {
            return Err(why);
        }
        if materials.is_empty() {
            for shader in ours("surfaceshader").filter(|e| e.is_element()) {
                reads.first = (reads.nodes.len(), reads.insides);
                let at = reads.node(shader, &Scope::top())?;
                materials.push(Recipe {
                    name: shader.attribute("name").unwrap_or("material").into(),
                    surface: Some(at),
                    displacement: None,
                    left_out: vec![],
                    text: whole.clone(),
                });
            }
        }
        Ok(Recipes {
            nodes: reads.nodes,
            materials,
            names: (root.children().filter(|e| e.tag_name().name() == "include"))
                .filter_map(|e| e.attribute("href").map(str::to_owned))
                .collect(),
            meters: 1.0,
            left_out: wrong.map(|(many, why)| (many, why.to_string())),
        })
    }
}

/// What the inputs of a graph are, where it stands for a node. Each time such a node is laid out it is another one.
#[derive(Clone)]
struct Scope {
    number: usize,
    given: Arc<HashMap<String, Input>>,
    deep: usize,
}

impl Scope {
    fn top() -> Scope {
        Scope {
            number: 0,
            given: Arc::default(),
            deep: 0,
        }
    }

    fn deeper(&self) -> Result<Scope> {
        ensure!(
            self.deep < DEEPEST,
            "its nodes go round in a circle, or more than 100 of them lie behind each other"
        );
        Ok(Scope {
            deep: self.deep + 1,
            ..self.clone()
        })
    }
}

struct Reads<'a> {
    root: Xml<'a, 'a>,
    /// By what they are in.
    names: HashMap<(NodeId, &'a str), Xml<'a, 'a>>,
    defined: Vec<Xml<'a, 'a>>,
    nodes: Vec<Told>,
    /// Where a node is, once it was laid out in a scope.
    known: HashMap<(NodeId, usize), usize>,
    insides: usize,
    /// How many there were of both before the material that is read now.
    first: (usize, usize),
}

/// Whether there may be one more, where there are `now` and were `first` before this material.
pub(crate) fn has_room(now: usize, first: usize) -> Result<()> {
    ensure!(now - first < MOST_NODES, "it has too many nodes");
    ensure!(
        now < MOST_IN_ALL,
        "all materials of the file together have too many nodes"
    );
    Ok(())
}

fn inputs<'a>(of: Xml<'a, 'a>) -> impl Iterator<Item = Xml<'a, 'a>> {
    // older files call them parameters
    of.children()
        .filter(|e| e.has_tag_name("input") || e.has_tag_name("parameter"))
}

/// What holds for all inside of it, said by the nearest.
fn holds<'a>(at: Xml<'a, 'a>, name: &str) -> &'a str {
    at.ancestors().find_map(|e| e.attribute(name)).unwrap_or_default()
}

impl<'a> Reads<'a> {
    /// Takes away what there is of the material that is read now.
    fn forget(&mut self) {
        let first = self.first.0;
        self.nodes.truncate(first);
        self.known.retain(|_, at| *at < first);
    }

    fn named(&self, inside: Xml<'a, 'a>, name: &'a str) -> Option<Xml<'a, 'a>> {
        self.names.get(&(inside.id(), name)).copied()
    }

    fn input(&mut self, e: Xml<'a, 'a>, scope: &Scope) -> Result<Input> {
        let scope = scope.deeper()?;
        let text = |name: &str| e.attribute(name).unwrap_or_default().to_owned();
        let gives = text("type");
        let mut made = Input {
            name: text("name"),
            from: From::Value(text("value")),
            channels: text("channels"),
            space: holds(e, "colorspace").to_owned(),
            unit: text("unit"),
            gives,
        };
        if let From::Value(file) = &mut made.from
            && made.gives == "filename"
            && !file.is_empty()
        {
            *file = format!("{}{file}", holds(e, "fileprefix"));
        }
        let inside = e.parent_element().and_then(|node| match e.has_tag_name("output") {
            true => Some(node),
            false => node.parent_element(),
        });
        let inside = inside.unwrap_or(self.root);
        let take = |made: &mut Input, other: Input| {
            made.from = other.from;
            made.space = other.space;
            if !other.unit.is_empty() {
                made.unit = other.unit;
            }
            if made.channels.is_empty() {
                made.channels = other.channels;
            }
        };
        if let Some(name) = e.attribute("interfacename") {
            if let Some(given) = scope.given.get(name) {
                take(&mut made, given.clone());
                return Ok(made);
            }
            // a graph that stands for itself has its inputs beside its nodes, wired to what is around it
            let own = inputs(inside).find(|i| i.attribute("name") == Some(name));
            if let Some(own) = own {
                let other = self.input(
                    own,
                    &Scope {
                        number: 0,
                        given: Arc::default(),
                        ..scope
                    },
                )?;
                take(&mut made, other);
            }
            return Ok(made);
        }
        if let Some(name) = e.attribute("nodegraph") {
            let Some(graph) = self.named(self.root, name).filter(|g| g.has_tag_name("nodegraph")) else {
                return Ok(made);
            };
            let out = output(graph, e.attribute("output"));
            if let Some(out) = out {
                let other = self.input(
                    out,
                    &Scope {
                        number: 0,
                        given: Arc::default(),
                        ..scope
                    },
                )?;
                take(&mut made, other);
            }
            return Ok(made);
        }
        let wanted = e.attribute("output").unwrap_or_default();
        let Some(name) = e.attribute("nodename") else {
            if !wanted.is_empty()
                && let Some(out) = self.named(self.root, wanted).filter(|o| o.has_tag_name("output"))
            {
                let other = self.input(out, &scope)?;
                take(&mut made, other);
            }
            return Ok(made);
        };
        let Some(node) = self.named(inside, name) else {
            return Ok(made);
        };
        if let Some(inner) = self.laid_out(node, &scope, wanted)? {
            take(&mut made, inner);
            return Ok(made);
        }
        made.from = From::Node(self.node(node, &scope)?, wanted.to_owned());
        Ok(made)
    }

    /// What an output of a node is that the file makes up itself, out of a graph of others.
    fn laid_out(&mut self, node: Xml<'a, 'a>, scope: &Scope, out: &str) -> Result<Option<Input>> {
        let kind = node.tag_name().name();
        if kind == "nodegraph" {
            let Some(out) = output(node, Some(out).filter(|o| !o.is_empty())) else {
                return Ok(None);
            };
            return Ok(Some(self.input(out, scope)?));
        }
        let gives = node.attribute("type").unwrap_or_default();
        let defines = |d: &Xml| {
            d.has_tag_name("nodedef")
                && d.attribute("node") == Some(kind)
                && (d.attribute("type").or_else(|| output(*d, None)?.attribute("type"))).is_none_or(|t| t == gives)
        };
        let Some(defined) = self.defined.iter().copied().find(defines) else {
            return Ok(None);
        };
        let Some(name) = defined.attribute("name") else {
            return Ok(None);
        };
        let graph = self.root.children().find(|g| {
            g.has_tag_name("nodegraph") && g.attribute("nodedef") == Some(name)
                || g.has_tag_name("implementation")
                    && g.attribute("nodedef") == Some(name)
                    && g.has_attribute("nodegraph")
        });
        let graph = match graph {
            Some(g) if g.has_tag_name("implementation") => {
                self.named(self.root, g.attribute("nodegraph").unwrap_or_default())
            }
            other => other,
        };
        let Some(out) = graph.and_then(|g| output(g, Some(out).filter(|o| !o.is_empty()))) else {
            return Ok(None);
        };
        let mut given = HashMap::new();
        for usual in inputs(defined).chain(inputs(node)) {
            let made = self.input(usual, scope)?;
            given.insert(made.name.clone(), made);
        }
        self.insides += 1;
        has_room(self.insides, self.first.1)?;
        let inner = Scope {
            number: self.insides,
            given: Arc::new(given),
            deep: scope.deep,
        };
        Ok(Some(self.input(out, &inner)?))
    }

    fn node(&mut self, e: Xml<'a, 'a>, scope: &Scope) -> Result<usize> {
        if let Some(at) = self.known.get(&(e.id(), scope.number)) {
            return Ok(*at);
        }
        let mut all = vec![];
        for input in inputs(e) {
            all.push(self.input(input, scope)?);
        }
        has_room(self.nodes.len(), self.first.0)?;
        self.nodes.push(Told {
            kind: e.tag_name().name().to_owned(),
            gives: e.attribute("type").unwrap_or_default().to_owned(),
            inputs: all,
        });
        self.known.insert((e.id(), scope.number), self.nodes.len() - 1);
        Ok(self.nodes.len() - 1)
    }
}

/// The output of that name, or the first.
fn output<'a>(of: Xml<'a, 'a>, name: Option<&str>) -> Option<Xml<'a, 'a>> {
    let mut all = of.children().filter(|e| e.has_tag_name("output"));
    match name {
        Some(name) => all.find(|o| o.attribute("name") == Some(name)),
        None => all.next(),
    }
}

/// What an input of a shader that is written says.
pub enum Says {
    Numbers(Vec<f32>),
    /// A picture beside the file. `screen`: its colors are as screens have them. `times`: what is white in it counts so much.
    Picture {
        file: String,
        screen: bool,
        times: f32,
    },
}

pub struct Wrote<'a> {
    pub input: &'a str,
    pub gives: &'static str,
    pub of: Says,
}

/// A name that files take.
pub(crate) fn plain(name: &str) -> String {
    let plain: String = (name.chars())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    match plain.chars().next() {
        Some(first) if first.is_ascii_alphabetic() => plain,
        _ => format!("M_{plain}"),
    }
}

/// A file with one material, an OpenPBR surface of these numbers. What they don't say is as the standard has it. `more`: inputs that go
/// along as they are, each by its name, type, value and unit.
pub fn written(name: &str, all: &[Wrote], thin: bool, more: &[[String; 4]]) -> String {
    let plain = plain(name);
    let quoted = |text: &str| {
        let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        text.replace('"', "&quot;")
    };
    let said = |all: &[f32]| all.iter().map(f32::to_string).collect::<Vec<_>>().join(", ");
    let (mut graph, mut outs, mut inputs) = (String::new(), String::new(), String::new());
    for Wrote { input, gives, of } in all {
        match of {
            Says::Numbers(all) => {
                let unit = match *input {
                    "transmission_depth" => " unittype=\"distance\" unit=\"meter\"",
                    _ => "",
                };
                inputs += &format!(
                    "    <input name=\"{input}\" type=\"{gives}\" value=\"{}\"{unit} />\n",
                    said(all)
                );
            }
            Says::Picture { file, screen, times } => {
                let space = if *screen { " colorspace=\"srgb_texture\"" } else { "" };
                let mut last = format!("{input}_image");
                graph += &format!(
                    "    <image name=\"{last}\" type=\"{gives}\">\n      <input name=\"file\" type=\"filename\" value=\"{}\"{space} />\n    </image>\n",
                    quoted(file)
                );
                if *gives == "vector3" {
                    graph += &format!(
                        "    <normalmap name=\"{input}_map\" type=\"vector3\">\n      <input name=\"in\" type=\"vector3\" nodename=\"{last}\" />\n    </normalmap>\n"
                    );
                    last = format!("{input}_map");
                } else if *times != 1.0 {
                    graph += &format!(
                        "    <multiply name=\"{input}_times\" type=\"{gives}\">\n      <input name=\"in1\" type=\"{gives}\" nodename=\"{last}\" />\n      <input name=\"in2\" type=\"float\" value=\"{times}\" />\n    </multiply>\n"
                    );
                    last = format!("{input}_times");
                }
                outs += &format!("    <output name=\"{input}_out\" type=\"{gives}\" nodename=\"{last}\" />\n");
                inputs += &format!(
                    "    <input name=\"{input}\" type=\"{gives}\" nodegraph=\"NG_{plain}\" output=\"{input}_out\" />\n"
                );
            }
        }
    }
    if thin {
        inputs += "    <input name=\"geometry_thin_walled\" type=\"boolean\" value=\"true\" />\n";
    }
    for [name, gives, value, unit] in more {
        let unit = match unit.is_empty() {
            true => String::new(),
            false => format!(" unittype=\"distance\" unit=\"{}\"", quoted(unit)),
        };
        inputs += &format!(
            "    <input name=\"{}\" type=\"{}\" value=\"{}\"{unit} />\n",
            quoted(name),
            quoted(gives),
            quoted(value)
        );
    }
    let graph = match graph.is_empty() {
        true => graph,
        false => format!("  <nodegraph name=\"NG_{plain}\">\n{graph}{outs}  </nodegraph>\n"),
    };
    format!(
        "<?xml version=\"1.0\"?>\n<materialx version=\"1.39\" colorspace=\"lin_rec709\">\n{graph}  <open_pbr_surface name=\"SR_{plain}\" type=\"surfaceshader\">\n{inputs}  </open_pbr_surface>\n  <surfacematerial name=\"{plain}\" type=\"material\">\n    <input name=\"surfaceshader\" type=\"surfaceshader\" nodename=\"SR_{plain}\" />\n  </surfacematerial>\n</materialx>\n"
    )
}

/// A few lines that lay out more nodes than any computer holds, nodes that go round in a circle, and names of nothing.
#[test]
fn an_odd_file_ends() {
    let mut text = String::from("<materialx>");
    for i in 0..40 {
        let inner = i + 1;
        text += &format!(
            r#"<nodedef name="D{i}" node="n{i}"><output name="out" type="float"/></nodedef><nodegraph name="G{i}" nodedef="D{i}">
            <n{inner} name="a" type="float"/><n{inner} name="b" type="float"/><add name="s" type="float"><input name="in1" type="float" nodename="a"/>
            <input name="in2" type="float" nodename="b"/></add><output name="out" type="float" nodename="s"/></nodegraph>"#
        );
    }
    let ends = |wired: &str| {
        let text = format!(
            r#"{text}<n0 name="first" type="float"/><add name="x" type="float"><input name="in1" type="float" nodename="x"/></add>
            <shader name="s" type="surfaceshader"><input name="a" type="float" {wired}/></shader></materialx>"#
        );
        Recipes::read(&text)
    };
    let many = ends(r#"nodename="first""#).err().unwrap();
    assert!(many.to_string().contains("too many nodes"), "{many}");
    let round = ends(r#"nodename="x""#).err().unwrap();
    assert!(round.to_string().contains("circle"), "{round}");
    assert_eq!(ends(r#"nodename="nobody""#).unwrap().nodes.len(), 1);
    assert!(Recipes::read("<svg/>").is_err() && Recipes::read("<materialx").is_err());
}
