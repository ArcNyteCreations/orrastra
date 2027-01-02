// SPDX-License-Identifier: GPL-3.0-or-later
//! Materials that a file tells by nodes of its own, in ours.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Result, anyhow, ensure};
use orrastra_exchange::mtlx::{From, Input, Recipe, Recipes};
use orrastra_exchange::usd;
use orrastra_nodes::{in_light, is_for_the_eye};
use orrastra_scene::{DISPLACEMENT, FROM_FILE, Map, Material, NORMAL, Name, Value, material_setting, matter, outside};

use super::their_materials::near;
use crate::Edit;
use crate::edit::checked;

/// What a white screen gives, as the OpenPBR standard counts light.
const NITS: f64 = 1000.0;
/// A file that wasn't understood is kept with the scene, unless it is larger.
const KEPT: usize = 256 << 10;
/// How many steps a file may be deep: each is a call in a call here.
const DEEPEST: usize = 400;
const UV: [&str; 10] = [
    "uv",
    "st",
    "UVMap",
    "UV0",
    "map1",
    "UVSet0",
    "TEXCOORD_0",
    "uv0",
    "UVW",
    "st0",
];

/// A number, a color or a vector: as it is, or by a node of ours.
#[derive(Clone, Debug)]
enum Gives {
    Fixed(Vec<f64>),
    /// Which of the nodes, which output, and how many numbers it has.
    Node(usize, &'static str, usize),
}
use Gives::{Fixed, Node};

impl Gives {
    fn size(&self) -> usize {
        match self {
            Fixed(all) => all.len(),
            Node(.., size) => *size,
        }
    }

    fn is(&self, x: f64) -> bool {
        matches!(self, Fixed(all) if all.iter().all(|y| *y == x))
    }

    fn number(&self) -> Option<f64> {
        match self {
            Fixed(all) => all.first().copied(),
            Node(..) => None,
        }
    }
}

fn one(x: f64) -> Gives {
    Fixed(vec![x])
}

/// Three numbers: one alone counts for all of them, and what is missing is 0.
fn three(all: &[f64]) -> [f64; 3] {
    match all {
        [x] => [*x; 3],
        all => std::array::from_fn(|k| all.get(k).copied().unwrap_or(0.0)),
    }
}

/// One of our nodes, before it is made.
struct Ours {
    kind: &'static str,
    set: Vec<(&'static str, Value)>,
    wires: Vec<(&'static str, usize, &'static str)>,
}

struct Turns<'a> {
    of: &'a Recipes,
    folder: &'a Path,
    nodes: Vec<Ours>,
    /// What an output of a node of the file became: its numbers, and what is seen through.
    known: HashMap<(usize, String), Option<(Gives, Gives)>>,
    lost: Vec<String>,
    deep: usize,
}

/// Whether the numbers of a shader can be shown by what they mean, and not by a guess.
pub(super) fn known(shader: &str) -> bool {
    [
        "open_pbr_surface",
        "standard_surface",
        "gltf_pbr",
        "UsdPreviewSurface",
        "surface_unlit",
    ]
    .contains(&shader)
}

/// What a file says of a material, for [`made`].
pub(super) fn described(all: &Recipes, of: &Recipe, file: &Path) -> (Name, Value) {
    let mut turns = Turns {
        of: all,
        folder: file.parent().unwrap_or(Path::new("")),
        nodes: vec![],
        known: HashMap::new(),
        lost: vec![],
        deep: 0,
    };
    let mut made = Shown::default();
    let surface = of.surface.map(|at| &all.nodes[at]);
    let understood = surface.is_some_and(|shader| {
        let kind = shader.kind.as_str();
        match kind {
            "open_pbr_surface" => turns.open_pbr(shader, &mut made),
            "standard_surface" => turns.standard(shader, &mut made),
            "gltf_pbr" => turns.gltf(shader, &mut made),
            "UsdPreviewSurface" => turns.preview(shader, &mut made),
            "surface_unlit" => turns.unlit(shader, &mut made),
            _ => turns.guessed(shader, &mut made),
        }
        !["surface", ""].contains(&kind) && made.understood
    });
    if let Some(at) = of.displacement {
        turns.displaced(&all.nodes[at], &mut made);
    }
    turns.lost.extend(of.left_out.iter().map(|name| format!("its {name}")));
    let mut out = Map::default();
    out.set("model", made.model.into());
    out.set("look", Value::Map(made.look));
    let wire = |(at, name): (usize, &str)| Value::List([(at as f64).into(), name.into()].into());
    let feeds: Map = (made.feeds.into_iter())
        .map(|(to, at, name)| (to, wire((at, name))))
        .collect();
    out.set("feeds", Value::Map(feeds));
    let nodes = turns.nodes.iter().map(|n| {
        let mut one = Map::default();
        one.set("type", n.kind.into());
        one.set(
            "set",
            Value::Map(n.set.iter().map(|(name, v)| ((*name).into(), v.clone())).collect()),
        );
        let wires = n.wires.iter().map(|(into, at, out)| ((*into).into(), wire((*at, out))));
        one.set("in", Value::Map(wires.collect()));
        Value::Map(one)
    });
    out.set("nodes", Value::List(nodes.collect()));
    let mut lost = turns.lost;
    let mut seen = std::collections::HashSet::new();
    lost.retain(|l| seen.insert(l.clone()));
    let mut kept = made.kept;
    if !understood && !of.text.is_empty() && of.text.len() <= KEPT {
        let kind = if usd::is_usd(file) { "usd" } else { "mtlx" };
        kept.set(kind, (*of.text).into());
    }
    if !kept.is_empty() {
        out.set("kept", Value::Map(kept));
    }
    if !lost.is_empty() {
        out.set("lost", Value::List(lost.iter().map(|l| l.as_str().into()).collect()));
    }
    ((&*of.name).into(), Value::Map(out))
}

/// How the material looks in the end.
struct Shown {
    model: &'static str,
    look: Map,
    feeds: Vec<(Name, usize, &'static str)>,
    kept: Map,
    understood: bool,
}

impl Default for Shown {
    fn default() -> Shown {
        Shown {
            model: "openpbr",
            look: Map::default(),
            feeds: vec![],
            kept: Map::default(),
            understood: true,
        }
    }
}

impl Shown {
    fn put(&mut self, name: &str, gives: Gives) {
        let id = format!("{}.{name}", self.model);
        match gives {
            Node(at, out, _) => self.feeds.push((id.into(), at, out)),
            Fixed(all) => {
                let is_color = material_setting(&id).is_some_and(|s| s.default.list().is_some());
                let value = match is_color {
                    true => three(&all).into(),
                    false => all.first().copied().unwrap_or(0.0).into(),
                };
                self.look.set(name, value);
            }
        }
    }
}

type Shader = orrastra_exchange::mtlx::Told;

impl Turns<'_> {
    // What files say

    fn fixed(&mut self, input: &Input, said: &str) -> Gives {
        match said.trim() {
            "true" => return one(1.0),
            "false" => return one(0.0),
            _ => {}
        }
        let all = said
            .split(',')
            .map(|x| x.trim().parse().ok().filter(|x: &f64| x.is_finite()));
        let all: Option<Vec<f64>> = all.collect();
        let mut all = all.unwrap_or_else(|| vec![0.0]);
        if input.gives.starts_with("color") && all.len() >= 3 {
            let light = in_light(self.holds(&input.space), three(&all).map(|x| x as f32));
            if !["", "lin_rec709", "none"].contains(&&*input.space) {
                all.splice(..3, light.map(f64::from));
            }
        }
        // what a length is counted in: here it is meters
        let by = match &*input.unit {
            "nanometer" => 1e-9,
            "micron" | "micrometer" => 1e-6,
            "millimeter" => 1e-3,
            "centimeter" => 1e-2,
            "kilometer" => 1e3,
            "inch" => 0.0254,
            "foot" => 0.3048,
            "yard" => 0.9144,
            "mile" => 1609.344,
            "radian" => 1f64.to_degrees(),
            _ => 1.0,
        };
        all.iter_mut().for_each(|x| *x *= by);
        Fixed(all)
    }

    /// The name that Image Texture has for a color space.
    fn holds(&mut self, space: &str) -> &'static str {
        match space {
            "" | "none" | "raw" | "data" | "lin_rec709" | "lin_rec709_scene" | "lin_srgb" => "linear",
            "srgb_texture" | "srgb_rec709_scene" | "sRGB" => "colour",
            "acescg" | "ACEScg" | "lin_ap1" | "lin_ap1_scene" => "ACEScg",
            "aces2065_1" | "lin_ap0" | "lin_ap0_scene" => "ACES2065-1",
            "lin_rec2020" | "lin_rec2020_scene" => "Rec.2020",
            "srgb_displayp3" | "srgb_p3d65_scene" => "Display P3",
            other => {
                self.lost
                    .push(format!("the color space {other}: its colors are read as sRGB"));
                "colour"
            }
        }
    }

    /// The numbers that come into a node there, and what is seen through.
    fn both(&mut self, node: &Shader, name: &str) -> Option<(Gives, Gives)> {
        let input = node.input(name)?;
        let (gives, alpha) = match &input.from {
            From::Value(said) if said.is_empty() => return None,
            From::Value(said) => {
                let all = self.fixed(input, said);
                match &all {
                    Fixed(x) if x.len() == 4 => (Fixed(x[..3].to_vec()), one(x[3])),
                    _ => (all, one(1.0)),
                }
            }
            From::Node(at, out) => self.out(*at, out)?,
        };
        let whole = |c| ["rgb", "xyz", "rgba", "xyzw", ""].contains(&c);
        if whole(&*input.channels) {
            return Some((gives, alpha));
        }
        let parts: Vec<Gives> = (input.channels.chars()).map(|c| self.part(&gives, &alpha, c)).collect();
        Some((self.joined(&parts), one(1.0)))
    }

    fn get(&mut self, node: &Shader, name: &str) -> Option<Gives> {
        Some(self.both(node, name)?.0)
    }

    fn or(&mut self, node: &Shader, name: &str, usual: &[f64]) -> Gives {
        self.get(node, name).unwrap_or_else(|| Fixed(usual.to_vec()))
    }

    fn text(&self, node: &Shader, name: &str) -> String {
        match node.input(name).map(|i| &i.from) {
            Some(From::Value(said)) => said.clone(),
            _ => String::new(),
        }
    }

    // Our nodes

    /// One more node. What is fixed is set on it, the rest is wired.
    fn add(&mut self, kind: &'static str, set: &[(&'static str, Value)], wires: &[(&'static str, &Gives)]) -> usize {
        let mut node = Ours {
            kind,
            set: set.to_vec(),
            wires: vec![],
        };
        for (into, from) in wires {
            match from {
                Node(at, out, _) => node.wires.push((into, *at, out)),
                Fixed(all) => {
                    let wide = ["value_vector_math", "value_mix", "value_mapping", "value_switch"].contains(&kind);
                    let wide = wide && !["factor", "switch"].contains(into)
                        || kind == "value_rotate_vector" && *into != "angle";
                    let value: Value = match wide {
                        true => three(all).into(),
                        false => all.first().copied().unwrap_or(0.0).into(),
                    };
                    let name = match (kind, *into) {
                        ("value_mix", "a") => "colour_a",
                        ("value_mix", "b") => "colour_b",
                        (_, same) => same,
                    };
                    node.set.push((name, value));
                }
            }
        }
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn math(&mut self, how: &'static str, all: &[&Gives]) -> Gives {
        if let Some(fixed) = worked_out(how, all) {
            return Fixed(fixed);
        }
        let size = all.iter().map(|g| g.size()).max().unwrap_or(1);
        let kind = if size == 1 { "value_math" } else { "value_vector_math" };
        let names = ["a", "b", "c"];
        let wires: Vec<_> = names.into_iter().zip(all.iter().copied()).collect();
        // one number beside a vector counts for each of its three
        Node(self.add(kind, &[("operation", how.into())], &wires), "value", size)
    }

    fn times(&mut self, a: &Gives, b: &Gives) -> Gives {
        match () {
            () if a.is(1.0) && b.size() >= a.size() => b.clone(),
            () if b.is(1.0) && a.size() >= b.size() => a.clone(),
            () => self.math("multiply", &[a, b]),
        }
    }

    fn plus(&mut self, a: &Gives, b: &Gives) -> Gives {
        match () {
            () if a.is(0.0) && b.size() >= a.size() => b.clone(),
            () if b.is(0.0) && a.size() >= b.size() => a.clone(),
            () => self.math("add", &[a, b]),
        }
    }

    fn less(&mut self, a: &Gives, b: &Gives) -> Gives {
        match b.is(0.0) && a.size() >= b.size() {
            true => a.clone(),
            false => self.math("subtract", &[a, b]),
        }
    }

    /// From `a` at 0 to `b` at 1, and on.
    fn mixed(&mut self, a: &Gives, b: &Gives, by: &Gives) -> Gives {
        match () {
            () if by.is(0.0) => a.clone(),
            () if by.is(1.0) => b.clone(),
            () if a.size().max(b.size()) > 1 && by.size() == 1 => {
                let set = [("clamp_factor", false.into())];
                Node(
                    self.add("value_mix", &set, &[("factor", by), ("a", a), ("b", b)]),
                    "value",
                    3,
                )
            }
            () => {
                let far = self.less(b, a);
                let way = self.times(&far, by);
                self.plus(&way, a)
            }
        }
    }

    fn part(&mut self, of: &Gives, alpha: &Gives, which: char) -> Gives {
        let k = match which {
            'r' | 'x' | '0' => 0,
            'g' | 'y' | '1' => 1,
            'b' | 'z' | '2' => 2,
            'a' | 'w' | '3' => return alpha.clone(),
            _ => return one(0.0),
        };
        match of {
            _ if of.size() == 1 => of.clone(),
            Fixed(all) => one(all.get(k).copied().unwrap_or(0.0)),
            Node(at, out, _) => {
                let same =
                    |n: &Ours| n.kind == "value_separate" && n.set.is_empty() && n.wires == [("value", *at, *out)];
                let parts = self.nodes.iter().position(same);
                let parts = parts.unwrap_or_else(|| self.add("value_separate", &[], &[("value", of)]));
                Node(parts, ["x", "y", "z"][k], 1)
            }
        }
    }

    fn joined(&mut self, parts: &[Gives]) -> Gives {
        if let [one] = parts {
            return one.clone();
        }
        let fixed: Option<Vec<f64>> = parts.iter().map(Gives::number).collect();
        if let Some(mut all) = fixed {
            all.truncate(3);
            return Fixed(all);
        }
        let wires: Vec<_> = ["x", "y", "z"].into_iter().zip(parts).collect();
        Node(self.add("value_combine", &[], &wires), "value", 3)
    }

    fn average(&mut self, of: &Gives) -> Gives {
        match of.size() {
            1 => of.clone(),
            _ => self.math("dot", &[of, &Fixed(vec![1.0 / 3.0; 3])]),
        }
    }

    fn uv(&mut self) -> Gives {
        self.place("uv")
    }

    fn place(&mut self, out: &'static str) -> Gives {
        let known = self.nodes.iter().position(|n| n.kind == "look_place");
        Node(known.unwrap_or_else(|| self.add("look_place", &[], &[])), out, 3)
    }

    /// Where a picture is looked at: turned to the right by degrees, as MaterialX has it.
    fn turned(&mut self, uv: &Gives, by: &Gives) -> Gives {
        match by.is(0.0) {
            true => uv.clone(),
            false => {
                let back = self.times(by, &one(-1.0));
                Node(
                    self.add("value_rotate_vector", &[], &[("vector", uv), ("angle", &back)]),
                    "value",
                    3,
                )
            }
        }
    }

    fn place2d(&mut self, uv: &Gives, [pivot, scale, offset]: [&Gives; 3], turn: &Gives, scale_first: bool) -> Gives {
        let mut at = self.less(uv, pivot);
        let over = flat(scale, 1.0);
        let scaled = |me: &mut Self, at: Gives| match over.is(1.0) {
            true => at,
            false => me.math("divide", &[&at, &over]),
        };
        if scale_first {
            at = scaled(self, at);
            at = self.turned(&at, turn);
            at = self.less(&at, offset);
        } else {
            at = self.less(&at, offset);
            at = self.turned(&at, turn);
            at = scaled(self, at);
        }
        self.plus(&at, pivot)
    }

    /// A picture, looked at there. None where the file names none.
    fn picture(
        &mut self,
        node: &Shader,
        at: Option<Gives>,
        wraps: [&str; 2],
        kind: &'static str,
    ) -> Option<(Gives, Gives)> {
        let input = node.input("file")?;
        let From::Value(file) = &input.from else { return None };
        if file.is_empty() {
            return None;
        }
        // a picture in a package has no place of its own
        let packed = usd::in_package(file);
        let Some(path) = picture_path(self.folder, packed.map_or(file, |(package, _)| package)) else {
            self.lost.push(format!(
                "its picture {}: the file says no place beside it",
                outside::file_name(file)
            ));
            return None;
        };
        let space = node
            .input("sourceColorSpace")
            .map(|_| self.text(node, "sourceColorSpace"));
        let mut space = match space.as_deref() {
            Some("auto") if input.space.is_empty() => {
                // one of many tiles speaks for all
                let first = outside::tiles(&path).into_iter().next();
                let at = first.map_or_else(|| path.clone().into(), |(_, tile)| tile);
                let is_color = is_for_the_eye(&at, packed.map_or("", |(_, name)| name));
                if is_color.unwrap_or(true) { "sRGB" } else { "raw" }.into()
            }
            None | Some("auto" | "") => input.space.clone(),
            Some(said) => said.to_owned(),
        };
        space = space.trim().to_owned();
        let space = space.as_str();
        // one with several outputs says by its color space alone what it holds, and that of USD does always
        let has_color = node.kind == "gltf_colorimage" || !["", "lin_rec709", "raw", "none"].contains(&space);
        let is_color = match &*node.kind {
            "UsdUVTexture" => has_color,
            _ => node.gives.starts_with("color") || node.gives == "multioutput" && has_color,
        };
        let holds = if is_color { self.holds(space) } else { "data" };
        let wraps = wraps.map(|name| self.text(node, name));
        if !wraps[1].is_empty() && wraps[0] != wraps[1] {
            self.lost.push("that a picture ends otherwise above than beside".into());
        }
        let outside = match &*wraps[0] {
            "clamp" => "hold the edge",
            "mirror" => "mirror",
            "constant" | "black" | "useMetadata" => "nothing outside",
            _ => "repeat",
        };
        let mut set = vec![
            ("image", path.as_str().into()),
            ("holds", holds.into()),
            ("outside", outside.into()),
            ("alpha", "channel packed".into()),
        ];
        if let Some((_, name)) = packed {
            set.push(("inside", name.into()));
        }
        match &*self.text(node, "filtertype") {
            "closest" => set.push(("smooth", false.into())),
            "cubic" => set.push(("cubic", true.into())),
            _ => {}
        }
        if kind == "box" {
            set.push(("projection", "box".into()));
        }
        let wires: Vec<_> = at.iter().map(|at| ("at", at)).collect();
        let made = self.add("value_image", &set, &wires);
        Some((Node(made, "colour", 3), Node(made, "alpha", 1)))
    }

    /// What an output of a node of the file is in ours, and what is seen through. None where nobody here knows such a node, and it has
    /// nothing that could go on in its place.
    fn out(&mut self, at: usize, out: &str) -> Option<(Gives, Gives)> {
        if let Some(known) = self.known.get(&(at, out.to_owned())) {
            return known.clone();
        }
        if self.deep > DEEPEST {
            self.lost.push("nodes that lie deeper than can be followed".into());
            return None;
        }
        self.deep += 1;
        let node = &self.of.nodes[at];
        let made = self.by_kind(node, out);
        self.deep -= 1;
        // an old file asks for a color where a picture has one channel
        let made = made.map(|(gives, alpha)| match (&*node.gives, gives.size()) {
            ("float", 2..) => (self.part(&gives, &alpha, 'x'), alpha),
            _ => (gives, alpha),
        });
        // also that nothing came of it: whoever asks in several ways would ask all before it again each time
        self.known.insert((at, out.to_owned()), made.clone());
        made
    }

    fn by_kind(&mut self, n: &Shader, out: &str) -> Option<(Gives, Gives)> {
        let open = |gives| Some((gives, one(1.0)));
        let wide = match &*n.gives {
            "float" | "integer" | "boolean" => 1,
            _ => 3,
        };
        let input = |me: &mut Self, name: &str, usual: f64| {
            let given = me.get(n, name);
            given.unwrap_or_else(|| Fixed(vec![usual; wide]))
        };
        // what can be seen through goes the same way as the color
        let both = |me: &mut Self, name: &str| me.both(n, name).unwrap_or_else(|| (Fixed(vec![0.0; wide]), one(1.0)));
        let uv = |me: &mut Self| me.get(n, "texcoord").unwrap_or_else(|| me.uv());
        match &*n.kind {
            "constant" => Some(both(self, "value")),
            "dot" | "convert" => {
                let (gives, alpha) = both(self, "in");
                let gives = match gives {
                    Fixed(all) if all.len() < wide => Fixed(three(&all).to_vec()),
                    Node(..) if gives.size() < wide => self.joined(&[gives.clone(), gives.clone(), gives]),
                    other if wide == 1 => self.part(&other, &alpha, 'x'),
                    other => other,
                };
                Some((gives, alpha))
            }
            "add" | "subtract" | "multiply" | "divide" | "min" | "max" | "power" | "safepower" | "modulo" => {
                let usual = if ["multiply", "divide", "power", "safepower", "modulo"].contains(&&*n.kind) {
                    1.0
                } else {
                    0.0
                };
                let (a, alpha) = both(self, "in1");
                let (b, other) = self.both(n, "in2").unwrap_or_else(|| (one(usual), one(usual)));
                let gives = match &*n.kind {
                    "add" => self.plus(&a, &b),
                    "subtract" => self.less(&a, &b),
                    "multiply" => self.times(&a, &b),
                    "min" => self.math("minimum", &[&a, &b]),
                    "max" => self.math("maximum", &[&a, &b]),
                    "power" | "safepower" => self.math("power", &[&a, &b]),
                    "modulo" if wide == 1 => self.math("floored_modulo", &[&a, &b]),
                    same => self.math(if same == "modulo" { "modulo" } else { "divide" }, &[&a, &b]),
                };
                let alpha = match &*n.kind {
                    "multiply" if n.gives == "color4" => self.times(&alpha, &other),
                    _ => alpha,
                };
                Some((gives, alpha))
            }
            "absval" | "floor" | "ceil" | "round" | "sign" | "sin" | "cos" | "tan" | "asin" | "acos" | "sqrt"
            | "exp" | "ln" | "fract" | "fraction" => {
                let a = input(self, "in", 0.0);
                let how = match &*n.kind {
                    "absval" => "absolute",
                    "sin" => "sine",
                    "cos" => "cosine",
                    "tan" => "tangent",
                    "asin" => "arcsine",
                    "acos" => "arccosine",
                    "sqrt" => "square_root",
                    "exp" => "exponent",
                    "ln" => "logarithm",
                    "floor" => "floor",
                    "ceil" => "ceil",
                    "round" => "round",
                    "sign" => "sign",
                    _ => "fraction",
                };
                match how {
                    "logarithm" => open(self.math(how, &[&a, &one(std::f64::consts::E)])),
                    _ => open(self.math(how, &[&a])),
                }
            }
            "atan2" => {
                let (y, x) = (input(self, "iny", 0.0), input(self, "inx", 1.0));
                open(self.math("arctan2", &[&y, &x]))
            }
            "invert" => {
                let (amount, (a, alpha)) = (input(self, "amount", 1.0), both(self, "in"));
                Some((self.less(&amount, &a), alpha))
            }
            "clamp" => {
                let (a, alpha) = both(self, "in");
                let (low, high) = (input(self, "low", 0.0), input(self, "high", 1.0));
                let a = self.math("maximum", &[&a, &low]);
                Some((self.math("minimum", &[&a, &high]), alpha))
            }
            "remap" | "range" | "smoothstep" => {
                let (a, alpha) = both(self, "in");
                let names = if n.kind == "smoothstep" {
                    ["low", "high"]
                } else {
                    ["inlow", "inhigh"]
                };
                let [low, high] = [(names[0], 0.0), (names[1], 1.0)].map(|(name, x)| input(self, name, x));
                let (far, all) = (self.less(&a, &low), self.less(&high, &low));
                let mut at = if all.is(1.0) {
                    far
                } else {
                    self.math("divide", &[&far, &all])
                };
                if n.kind == "smoothstep" {
                    at = self.math("minimum", &[&at, &one(1.0)]);
                    at = self.math("maximum", &[&at, &one(0.0)]);
                    let slope = self.times(&at, &one(-2.0));
                    let slope = self.plus(&slope, &one(3.0));
                    let twice = self.times(&at, &at);
                    return Some((self.times(&twice, &slope), alpha));
                }
                let gamma = input(self, "gamma", 1.0);
                if n.kind == "range" && !gamma.is(1.0) {
                    let (by, size) = (self.math("divide", &[&one(1.0), &gamma]), self.math("absolute", &[&at]));
                    let (size, sign) = (self.math("power", &[&size, &by]), self.math("sign", &[&at]));
                    at = self.times(&size, &sign);
                }
                let (from, to) = (input(self, "outlow", 0.0), input(self, "outhigh", 1.0));
                let mut made = self.mixed(&from, &to, &at);
                if n.kind == "range" && self.text(n, "doclamp") == "true" {
                    let (least, most) = (self.math("minimum", &[&from, &to]), self.math("maximum", &[&from, &to]));
                    made = self.math("maximum", &[&made, &least]);
                    made = self.math("minimum", &[&made, &most]);
                }
                Some((made, alpha))
            }
            "mix" => {
                let ((b, under), (f, over)) = (both(self, "bg"), both(self, "fg"));
                let by = self.or(n, "mix", &[0.0]);
                let much = self.part(&by, &one(1.0), 'x');
                Some((self.mixed(&b, &f, &by), self.mixed(&under, &over, &much)))
            }
            "contrast" => {
                let ((a, alpha), by, middle) =
                    (both(self, "in"), input(self, "amount", 1.0), input(self, "pivot", 0.5));
                let far = self.less(&a, &middle);
                let far = self.times(&far, &by);
                Some((self.plus(&far, &middle), alpha))
            }
            "luminance" | "saturate" => {
                let (a, alpha) = both(self, "in");
                let by = self.or(n, "lumacoeffs", &[0.272_228_7, 0.674_081_8, 0.053_689_5]);
                let gray = self.math("dot", &[&a, &by]);
                let gray = self.joined(&[gray.clone(), gray.clone(), gray]);
                if n.kind == "luminance" {
                    return Some((gray, alpha));
                }
                let much = self.or(n, "amount", &[1.0]);
                Some((self.mixed(&gray, &a, &much), alpha))
            }
            "hsvadjust" => {
                let ((a, alpha), by) = (both(self, "in"), self.or(n, "amount", &[0.0, 1.0, 1.0]));
                let hsv = self.colors("value_separate", &a);
                let [h, s, v] = ['x', 'y', 'z'].map(|k| self.part(&by, &one(1.0), k));
                let (h, s, v) = (self.plus(&hsv[0], &h), self.times(&hsv[1], &s), self.times(&hsv[2], &v));
                let h = self.math("fraction", &[&h]); // once round is where it was
                let made = self.add(
                    "value_combine",
                    &[("as", "hsv".into())],
                    &[("x", &h), ("y", &s), ("z", &v)],
                );
                Some((Node(made, "value", 3), alpha))
            }
            "rgbtohsv" => {
                let (a, alpha) = both(self, "in");
                let hsv = self.colors("value_separate", &a);
                Some((self.joined(&hsv), alpha))
            }
            "hsvtorgb" => {
                let (a, alpha) = both(self, "in");
                let [h, s, v] = ['x', 'y', 'z'].map(|k| self.part(&a, &one(1.0), k));
                let made = self.add(
                    "value_combine",
                    &[("as", "hsv".into())],
                    &[("x", &h), ("y", &s), ("z", &v)],
                );
                Some((Node(made, "value", 3), alpha))
            }
            "combine2" | "combine3" | "combine4" => {
                let all = [input(self, "in1", 0.0), input(self, "in2", 0.0)];
                if all[0].size() == 3 && n.kind == "combine2" {
                    return Some((all[0].clone(), all[1].clone())); // a color and its alpha
                }
                let mut parts = all.map(|g| self.part(&g, &one(1.0), 'x')).to_vec();
                let third = self.or(n, "in3", &[0.0]);
                parts.push(third);
                let alpha = self.or(n, "in4", &[1.0]);
                Some((self.joined(&parts), alpha))
            }
            "separate2" | "separate3" | "separate4" => {
                let (a, alpha) = both(self, "in");
                let which = match out {
                    "outr" | "outx" | "" => 'x',
                    "outg" | "outy" => 'y',
                    "outb" | "outz" => 'z',
                    _ => 'a',
                };
                open(self.part(&a, &alpha, which))
            }
            "extract" => {
                let (a, alpha) = both(self, "in");
                let which = self.text(n, "index").trim().chars().next().unwrap_or('0');
                open(self.part(&a, &alpha, which))
            }
            "swizzle" => {
                let (a, alpha) = both(self, "in");
                let parts: Vec<Gives> = (self.text(n, "channels").chars())
                    .map(|c| match c {
                        '1' => one(1.0),
                        '0' => one(0.0),
                        c => self.part(&a, &alpha, c),
                    })
                    .collect();
                let through = parts.get(3).cloned().unwrap_or(one(1.0));
                (!parts.is_empty()).then(|| (self.joined(&parts), through))
            }
            "dotproduct" => {
                let (a, b) = (self.or(n, "in1", &[0.0; 3]), self.or(n, "in2", &[0.0; 3]));
                open(self.math("dot", &[&a, &b]))
            }
            "crossproduct" => {
                let (a, b) = (self.or(n, "in1", &[0.0; 3]), self.or(n, "in2", &[0.0; 3]));
                open(self.math("cross", &[&a, &b]))
            }
            "magnitude" | "normalize" => {
                let a = self.or(n, "in", &[0.0; 3]);
                open(self.math(if n.kind == "magnitude" { "length" } else { "normalize" }, &[&a]))
            }
            "ifgreater" | "ifgreatereq" | "ifequal" => {
                let (x, y) = (self.or(n, "value1", &[1.0]), self.or(n, "value2", &[0.0]));
                let ((a, yes), (b, no)) = (both(self, "in1"), both(self, "in2"));
                let (first, second) = match &*n.kind {
                    // it is as much or more where it isn't less
                    "ifgreatereq" => (self.math("less_than", &[&x, &y]), false),
                    "ifgreater" => (self.math("greater_than", &[&x, &y]), true),
                    _ => (self.math("compare", &[&x, &y, &one(1e-6)]), true),
                };
                let ((a, yes), (b, no)) = if second {
                    ((a, yes), (b, no))
                } else {
                    ((b, no), (a, yes))
                };
                Some((self.mixed(&b, &a, &first), self.mixed(&no, &yes, &first)))
            }
            "switch" => {
                let which = self.or(n, "which", &[0.0]);
                if let Some(which) = which.number() {
                    return Some(both(self, &format!("in{}", which.clamp(0.0, 99.0) as usize + 1)));
                }
                let (mut all, mut through) = both(self, "in1");
                let last = (2..=10).rev().find(|k| n.input(&format!("in{k}")).is_some());
                for k in 2..=last.unwrap_or(1) {
                    let (next, seen) = both(self, &format!("in{k}"));
                    let before = self.math("less_than", &[&which, &one(f64::from(k) - 1.0)]);
                    all = self.mixed(&next, &all, &before);
                    through = self.mixed(&seen, &through, &before);
                }
                Some((all, through))
            }
            "ramplr" | "ramptb" | "splitlr" | "splittb" | "ramp4" => {
                let at = uv(self);
                let share = |me: &mut Self, k: char| {
                    let x = me.part(&at, &one(1.0), k);
                    let x = me.math("minimum", &[&x, &one(1.0)]);
                    me.math("maximum", &[&x, &one(0.0)])
                };
                if n.kind == "ramp4" {
                    let all = ["valuetl", "valuetr", "valuebl", "valuebr"].map(|name| input(self, name, 0.0));
                    let (x, y) = (share(self, 'x'), share(self, 'y'));
                    let (top, bottom) = (self.mixed(&all[0], &all[1], &x), self.mixed(&all[2], &all[3], &x));
                    return open(self.mixed(&bottom, &top, &y)); // 0 is below
                }
                let (names, k) = match n.kind.ends_with("lr") {
                    true => (["valuel", "valuer"], 'x'),
                    false => (["valueb", "valuet"], 'y'),
                };
                let [a, b] = names.map(|name| input(self, name, 0.0));
                if n.kind.starts_with("ramp") {
                    let by = share(self, k);
                    return open(self.mixed(&a, &b, &by));
                }
                let (x, middle) = (self.part(&at, &one(1.0), k), self.or(n, "center", &[0.5]));
                let first = self.math("less_than", &[&x, &middle]);
                open(self.mixed(&b, &a, &first))
            }
            "checkerboard" => {
                let (mut at, by, away) = (
                    uv(self),
                    self.or(n, "uvtiling", &[8.0, 8.0]),
                    self.or(n, "uvoffset", &[0.0; 2]),
                );
                at = self.times(&at, &flat(&by, 1.0));
                at = self.less(&at, &away);
                let at = self.math("floor", &[&at]);
                let (x, y) = (self.part(&at, &one(1.0), 'x'), self.part(&at, &one(1.0), 'y'));
                let sum = self.plus(&x, &y);
                let odd = self.math("floored_modulo", &[&sum, &one(2.0)]);
                let (a, b) = (self.or(n, "color1", &[1.0; 3]), self.or(n, "color2", &[0.0; 3]));
                open(self.mixed(&b, &a, &odd))
            }
            "noise2d" | "noise3d" | "fractal2d" | "fractal3d" | "cellnoise2d" | "cellnoise3d" | "worleynoise2d"
            | "worleynoise3d" => {
                self.lost
                    .push("the very pattern of its noise: it is one of the same kind".into());
                let at = match n.kind.contains("2d") {
                    true => uv(self),
                    false => self.get(n, "position").unwrap_or_else(|| self.place("object")),
                };
                let (node, name, out) = match &*n.kind {
                    "cellnoise2d" | "cellnoise3d" => ("value_white_noise", "at", "value"),
                    "worleynoise2d" | "worleynoise3d" => ("value_voronoi", "at", "distance"),
                    _ if wide == 1 => ("value_noise", "at", "value"),
                    _ => ("value_noise", "at", "colour"),
                };
                if node == "value_white_noise" {
                    let at = self.math("floor", &[&at]);
                    return open(Node(self.add(node, &[], &[(name, &at)]), out, 1));
                }
                let mut set: Vec<(&'static str, Value)> = vec![("scale", 1.0.into())];
                if node == "value_voronoi" {
                    set.push((
                        "randomness",
                        self.or(n, "jitter", &[1.0]).number().unwrap_or(1.0).into(),
                    ));
                    return open(Node(self.add(node, &set, &[(name, &at)]), out, 1));
                }
                set.push(("normalize", false.into()));
                let mut wires = vec![(name, at)];
                if n.kind.starts_with("fractal") {
                    let octaves = self.or(n, "octaves", &[3.0]).number().unwrap_or(3.0);
                    set.push(("detail", (octaves - 1.0).clamp(0.0, 15.0).into()));
                    wires.push(("lacunarity", self.or(n, "lacunarity", &[2.0])));
                    wires.push(("roughness", self.or(n, "diminish", &[0.5])));
                } else {
                    set.push(("detail", 0.0.into()));
                }
                let wires: Vec<_> = wires.iter().map(|(name, g)| (*name, g)).collect();
                let made = Node(self.add(node, &set, &wires), out, wide);
                let (by, middle) = (self.or(n, "amplitude", &[1.0]), self.or(n, "pivot", &[0.0]));
                let made = self.times(&made, &by);
                open(self.plus(&made, &middle))
            }
            "image" => {
                let at = self.get(n, "texcoord");
                let found = self.picture(n, at, ["uaddressmode", "vaddressmode"], "");
                found.or_else(|| self.both(n, "default"))
            }
            "tiledimage" | "hextiledimage" | "triplanarprojection" => {
                if n.kind != "tiledimage" {
                    self.lost
                        .push("how its pictures are laid side by side without a seam".into());
                }
                let (by, away) = match &*n.kind {
                    "hextiledimage" => (self.get(n, "tiling"), None),
                    _ => (self.get(n, "uvtiling"), self.get(n, "uvoffset")),
                };
                let real = [self.get(n, "realworldtilesize"), self.get(n, "realworldimagesize")];
                let mut at = self.get(n, "texcoord");
                if by.is_some() || away.is_some() || real.iter().any(Option::is_some) {
                    let mut uv = at.take().unwrap_or_else(|| self.uv());
                    if let Some(by) = by {
                        uv = self.times(&uv, &flat(&by, 1.0));
                    }
                    if let Some(away) = away {
                        uv = self.less(&uv, &away);
                    }
                    let [tile, image] = real.map(|r| r.map_or(one(1.0), |r| flat(&r, 1.0)));
                    if !image.is(1.0) {
                        uv = self.math("divide", &[&uv, &image]);
                    }
                    at = Some(self.times(&uv, &tile));
                }
                let found = self.picture(n, at, ["uaddressmode", "vaddressmode"], "");
                found.or_else(|| self.both(n, "default"))
            }
            "gltf_image" | "gltf_colorimage" | "gltf_normalmap" | "gltf_iridescence_thickness" => {
                let mut at = self.get(n, "texcoord");
                let scale = self.get(n, "scale");
                let (turn, offset) = (self.get(n, "rotate"), self.get(n, "offset"));
                if scale.is_some() || turn.is_some() || offset.is_some() {
                    let uv = at.take().unwrap_or_else(|| self.uv());
                    let scale = scale.map_or(one(1.0), |s| flat(&s, 1.0));
                    let scale = self.math("divide", &[&one(1.0), &scale]);
                    let turn = self.times(&turn.unwrap_or(one(0.0)), &one(-1.0));
                    let offset = self.times(&offset.unwrap_or(Fixed(vec![0.0; 3])), &Fixed(vec![-1.0, 1.0, 0.0]));
                    let pivot = self.or(n, "pivot", &[0.0, 1.0]);
                    let usual = if n.gives == "color4" { 1.0 } else { 0.0 };
                    let first = self.or(n, "operationorder", &[usual]).is(0.0);
                    at = Some(self.place2d(&uv, [&pivot, &scale, &offset], &turn, first));
                }
                let found = self.picture(n, at, ["uaddressmode", "vaddressmode"], "");
                let (mut gives, mut alpha) = found.or_else(|| self.both(n, "default"))?;
                match &*n.kind {
                    "gltf_normalmap" => {
                        let made = self.add("look_normal_map", &[], &[("colour", &gives)]);
                        return open(Node(made, "normal", 3));
                    }
                    "gltf_iridescence_thickness" => {
                        let (low, high) = (
                            self.or(n, "thicknessMin", &[100.0]),
                            self.or(n, "thicknessMax", &[400.0]),
                        );
                        let by = self.part(&gives, &alpha, 'y');
                        return open(self.mixed(&low, &high, &by));
                    }
                    _ => {}
                }
                for name in ["factor", "color", "geomcolor"] {
                    if let Some((by, much)) = self.both(n, name) {
                        gives = self.times(&gives, &by);
                        alpha = self.times(&alpha, &much);
                    }
                }
                match (&*n.kind, out) {
                    ("gltf_colorimage", "outa") => open(alpha),
                    _ => Some((gives, alpha)),
                }
            }
            "UsdUVTexture" => {
                let at = self.get(n, "st");
                let found = self.picture(n, at, ["wrapS", "wrapT"], "");
                let (mut gives, mut alpha) = found.or_else(|| self.both(n, "fallback"))?;
                if let Some((by, much)) = self.both(n, "scale") {
                    gives = self.times(&gives, &by);
                    alpha = self.times(&alpha, &much);
                }
                if let Some((more, less)) = self.both(n, "bias") {
                    gives = self.plus(&gives, &more);
                    let less = if less.is(1.0) && n.input("bias").is_none() {
                        one(0.0)
                    } else {
                        less
                    };
                    alpha = self.plus(&alpha, &less);
                }
                match out {
                    "r" => open(self.part(&gives, &alpha, 'x')),
                    "g" => open(self.part(&gives, &alpha, 'y')),
                    "b" => open(self.part(&gives, &alpha, 'z')),
                    "a" => open(alpha),
                    _ => Some((gives, alpha)),
                }
            }
            "place2d" => {
                let at = uv(self);
                let zero = Fixed(vec![0.0; 3]);
                let (pivot, offset) = (self.or(n, "pivot", &[0.0; 2]), self.get(n, "offset").unwrap_or(zero));
                let (scale, turn) = (self.or(n, "scale", &[1.0, 1.0]), self.or(n, "rotate", &[0.0]));
                let first = self.or(n, "operationorder", &[0.0]).is(0.0);
                open(self.place2d(&at, [&pivot, &scale, &offset], &turn, first))
            }
            "UsdTransform2d" => {
                let at = self.get(n, "in").unwrap_or_else(|| self.uv());
                let scale = self.or(n, "scale", &[1.0, 1.0]);
                let at = self.times(&at, &flat(&scale, 1.0));
                // counted the other way round than MaterialX turns
                let turn = self.or(n, "rotation", &[0.0]);
                let turn = self.times(&turn, &one(-1.0));
                let at = self.turned(&at, &turn);
                let away = self.or(n, "translation", &[0.0; 2]);
                open(self.plus(&at, &away))
            }
            "rotate2d" => {
                let (at, turn) = (self.or(n, "in", &[0.0; 2]), self.or(n, "amount", &[0.0]));
                open(self.turned(&at, &turn))
            }
            "rotate3d" => {
                let (at, turn) = (self.or(n, "in", &[0.0; 3]), self.or(n, "amount", &[0.0]));
                let axis = self.or(n, "axis", &[0.0, 1.0, 0.0]);
                if turn.is(0.0) {
                    return open(at);
                }
                let turn = self.times(&turn, &one(-1.0));
                let wires = [("vector", &at), ("axis", &axis), ("angle", &turn)];
                open(Node(self.add("value_rotate_vector", &[], &wires), "value", 3))
            }
            "texcoord" => open(self.uv()),
            "position" => match &*self.text(n, "space") {
                "world" => {
                    let made = self.add("value_position", &[], &[]);
                    open(Node(made, "position", 3))
                }
                _ => open(self.place("object")),
            },
            "normal" => match &*self.text(n, "space") {
                "world" => {
                    let made = self.add("value_position", &[], &[]);
                    open(Node(made, "normal", 3))
                }
                _ => open(self.place("normal")),
            },
            "tangent" => {
                let made = self.add("look_face", &[], &[]);
                open(Node(made, "tangent", 3))
            }
            "geomcolor" => {
                let made = self.add("value_attribute", &[("name", "Cd".into())], &[]);
                Some((Node(made, "colour", 3), Node(made, "alpha", 1)))
            }
            "geompropvalue" | "UsdPrimvarReader" | "geompropvalueuniform" => {
                let name = match n.input("geomprop") {
                    Some(_) => self.text(n, "geomprop"),
                    None => self.text(n, "varname"),
                };
                if n.gives == "vector2" || UV.contains(&&*name) {
                    if !UV.contains(&&*name) && !name.is_empty() {
                        self.lost
                            .push(format!("that it goes by the UV map {name}: it goes by the first"));
                    }
                    return open(self.uv());
                }
                let ours = match &*name {
                    "displayColor" | "color" | "Col" => "Cd",
                    same => same,
                };
                let usual = self.or(
                    n,
                    if n.input("default").is_some() {
                        "default"
                    } else {
                        "fallback"
                    },
                    &[0.0; 3],
                );
                let missing = three(&match usual {
                    Fixed(all) => all,
                    Node(..) => vec![0.0],
                });
                let made = self.add(
                    "value_attribute",
                    &[("name", ours.into()), ("missing", missing.into())],
                    &[],
                );
                let (out, size) = match &*n.gives {
                    "float" | "integer" => ("number", 1),
                    g if g.starts_with("color") => ("colour", 3),
                    _ => ("vector", 3),
                };
                Some((Node(made, out, size), Node(made, "alpha", 1)))
            }
            "normalmap" => {
                let by = self.or(n, "scale", &[1.0]);
                let by = self.part(&by, &one(1.0), 'x');
                // out of a height in between, which is a bump here
                if let Some(From::Node(at, _)) = n.input("in").map(|i| &i.from)
                    && self.of.nodes[*at].kind == "heighttonormal"
                {
                    let under = self.of.nodes[*at].clone();
                    return Some((self.bump(&under, "in", by), one(1.0)));
                }
                let space = self.text(n, "space");
                let space = if space == "object" { "object" } else { "tangent" };
                let color = self.or(n, "in", &[0.5, 0.5, 1.0]);
                if let Fixed(_) = &color {
                    return None; // the same everywhere, so it faces as its faces do
                }
                let made = self.add(
                    "look_normal_map",
                    &[("space", space.into())],
                    &[("colour", &color), ("strength", &by)],
                );
                open(Node(made, "normal", 3))
            }
            "bump" => {
                let by = self.or(n, "scale", &[1.0]);
                open(self.bump(n, "height", by))
            }
            _ => {
                self.lost.push(format!("its node {}, which is not known here", n.kind));
                // what goes into it goes on instead
                ["in", "in1", "fg", "bg", "value", "default"]
                    .into_iter()
                    .find_map(|name| self.both(n, name))
            }
        }
    }

    /// Hue, saturation and brightness.
    fn colors(&mut self, kind: &'static str, of: &Gives) -> [Gives; 3] {
        let at = match of {
            Node(..) => self.add(kind, &[("as", "hsv".into())], &[("value", of)]),
            Fixed(all) => {
                let color = self.add("value_colour", &[("colour", three(all).into())], &[]);
                self.add(kind, &[("as", "hsv".into())], &[("value", &Node(color, "value", 3))])
            }
        };
        ["x", "y", "z"].map(|out| Node(at, out, 1))
    }

    /// Bumps of a height. MaterialX has it go a sixteenth as far as the picture is wide, for one that lies on a square of one meter.
    fn bump(&mut self, node: &Shader, name: &str, by: Gives) -> Gives {
        let height = self.or(node, name, &[0.0]);
        let more = self.or(node, "scale", &[1.0]);
        let by = if name == "height" { by } else { self.times(&by, &more) };
        let far = self.times(&by, &one(1.0 / 16.0));
        Node(
            self.add(
                "look_bump",
                &[("strength", 1.0.into())],
                &[("height", &height), ("distance", &far)],
            ),
            "normal",
            3,
        )
    }

    // What shaders become

    /// Each number under its name here, where the file says it.
    fn same(&mut self, shader: &Shader, made: &mut Shown, all: &[(&str, &str, &[f64])]) {
        for (theirs, ours, usual) in all {
            let gives = self.or(shader, theirs, usual);
            let single =
                material_setting(&format!("{}.{ours}", made.model)).is_some_and(|s| s.default.list().is_none());
            let gives = if single { self.average(&gives) } else { gives };
            made.put(ours, gives);
        }
    }

    /// What isn't shown, where the file says more of it than nothing: in words, and as the file has it.
    fn not_shown(&mut self, shader: &Shader, made: &mut Shown, all: &[(&str, f64, &str)]) {
        for (name, nothing, said) in all {
            let Some(input) = shader.input(name) else { continue };
            let (is_node, value) = match &input.from {
                From::Value(said) => (false, said.clone()),
                From::Node(..) => (true, String::new()),
            };
            if let From::Node(at, _) = input.from
                && ["normal", "tangent", "bitangent"].contains(&&*self.plain(at).kind)
            {
                continue; // as it is anyway
            }
            let gives = self.get(shader, name);
            if !is_node && gives.is_none_or(|g| g.is(*nothing)) {
                continue;
            }
            if !said.is_empty() {
                self.lost.push((*said).to_owned());
            }
            if !is_node {
                let mut kept = made.kept.map("inputs").cloned().unwrap_or_default();
                let mut one = Map::default();
                one.set("type", input.gives.as_str().into());
                one.set("value", value.as_str().into());
                if !input.unit.is_empty() {
                    one.set("unit", input.unit.as_str().into());
                }
                kept.set(name, Value::Map(one));
                made.kept.set("inputs", Value::Map(kept));
            }
        }
    }

    /// The node that says it, where one only makes it one long again.
    fn plain(&self, at: usize) -> &Shader {
        let node = &self.of.nodes[at];
        match node.input("in").map(|i| &i.from) {
            Some(From::Node(from, _)) if node.kind == "normalize" => &self.of.nodes[*from],
            _ => node,
        }
    }

    fn faces(&mut self, shader: &Shader, made: &mut Shown, name: &str) {
        let Some(From::Node(at, _)) = shader.input(name).map(|i| &i.from) else {
            return;
        };
        let plain = ["normal", "tangent"].contains(&&*self.plain(*at).kind);
        if plain {
            return;
        }
        if let Some(Node(at, out, _)) = self.get(shader, name) {
            made.feeds.push((NORMAL.into(), at, out));
        }
    }

    fn open_pbr(&mut self, shader: &Shader, made: &mut Shown) {
        let (one, white, gray): (&[f64], &[f64], &[f64]) = (&[1.0], &[1.0; 3], &[0.8; 3]);
        let none: &[f64] = &[0.0];
        let same = |name: &'static str, usual| (name, name, usual);
        self.same(
            shader,
            made,
            &[
                same("base_weight", one),
                same("base_color", gray),
                same("base_diffuse_roughness", none),
                same("base_metalness", none),
                same("specular_weight", one),
                same("specular_color", white),
                same("specular_roughness", &[0.3]),
                same("specular_ior", &[1.5]),
                same("specular_roughness_anisotropy", none),
                same("transmission_weight", none),
                same("transmission_color", white),
                same("transmission_dispersion_scale", none),
                same("transmission_dispersion_abbe_number", &[20.0]),
                same("subsurface_weight", none),
                same("subsurface_color", gray),
                same("subsurface_radius", one),
                same("subsurface_radius_scale", &[1.0, 0.5, 0.25]),
                same("subsurface_scatter_anisotropy", none),
                same("fuzz_weight", none),
                same("fuzz_color", white),
                same("fuzz_roughness", &[0.5]),
                same("coat_weight", none),
                same("coat_color", white),
                same("coat_roughness", none),
                same("coat_roughness_anisotropy", none),
                same("coat_ior", &[1.6]),
                same("coat_darkening", one),
                same("thin_film_weight", none),
                same("thin_film_ior", &[1.4]),
                same("emission_luminance", none),
                same("emission_color", white),
                same("geometry_opacity", one),
            ],
        );
        let film = shader.input("thin_film_thickness").is_some_and(|i| !i.unit.is_empty());
        let thick = self.or(shader, "thin_film_thickness", if film { &[0.5e-6] } else { &[0.5] });
        let thick = self.times(&thick, &Fixed(vec![if film { 1e6 } else { 1.0 }]));
        made.put("thin_film_thickness", thick);
        let thin = self.text(shader, "geometry_thin_walled") == "true";
        made.look.set("geometry_thin_walled", thin.into());
        self.faces(shader, made, "geometry_normal");
        self.deep(shader, made);
        self.spread(shader, "subsurface_weight", "subsurface_radius", thin);
        self.not_shown(
            shader,
            made,
            &[
                ("geometry_coat_normal", 0.0, "the bumps of its coat alone"),
                ("geometry_tangent", 0.0, "which way it is brushed"),
                ("geometry_coat_tangent", 0.0, "which way its coat is brushed"),
            ],
        );
    }

    /// The color of its glass that comes from the way through it. The engine follows light there by fixed numbers.
    fn deep(&mut self, shader: &Shader, made: &mut Shown) {
        let none: &[f64] = &[0.0];
        let depth = self.or(shader, "transmission_depth", none);
        if depth.is(0.0) {
            return;
        }
        let color = self.or(shader, "transmission_color", &[1.0; 3]);
        let scatter = self.or(shader, "transmission_scatter", none);
        let leans = self.or(shader, "transmission_scatter_anisotropy", none);
        let all = [&depth, &color, &scatter, &leans];
        if all.iter().all(|x| matches!(x, Fixed(_))) {
            made.put("transmission_depth", depth);
            made.put("transmission_scatter", scatter);
            made.put("transmission_scatter_anisotropy", leans);
            return;
        }
        self.not_shown(
            shader,
            made,
            &[
                (
                    "transmission_depth",
                    0.0,
                    "that its glass deepens its color with thickness",
                ),
                ("transmission_scatter", 0.0, "the milk in its glass"),
            ],
        );
    }

    /// Light under its surface goes as far as a length says, and many files don't say what they count that in.
    fn spread(&mut self, shader: &Shader, much: &str, length: &str, thin: bool) {
        let is_there = self.get(shader, much).is_some_and(|m| !m.is(0.0));
        if !thin && is_there && shader.input(length).is_none_or(|i| i.unit.is_empty()) {
            self.lost
                .push("in which unit its file says how far light goes under its surface: it is taken as meters".into());
        }
    }

    /// Autodesk's Standard Surface. Most is as in the translation that comes with MaterialX.
    fn standard(&mut self, shader: &Shader, made: &mut Shown) {
        let (white, none): (&[f64], &[f64]) = (&[1.0; 3], &[0.0]);
        self.same(
            shader,
            made,
            &[
                ("base", "base_weight", &[0.8]),
                ("base_color", "base_color", white),
                ("diffuse_roughness", "base_diffuse_roughness", none),
                ("metalness", "base_metalness", none),
                ("specular_color", "specular_color", white),
                ("specular_IOR", "specular_ior", &[1.5]),
                ("transmission", "transmission_weight", none),
                ("transmission_color", "transmission_color", white),
                ("subsurface", "subsurface_weight", none),
                ("subsurface_color", "subsurface_color", white),
                ("subsurface_radius", "subsurface_radius_scale", white),
                ("subsurface_scale", "subsurface_radius", &[1.0]),
                ("subsurface_anisotropy", "subsurface_scatter_anisotropy", none),
                ("sheen", "fuzz_weight", none),
                ("sheen_color", "fuzz_color", white),
                ("coat", "coat_weight", none),
                ("coat_color", "coat_color", white),
                ("coat_roughness", "coat_roughness", &[0.1]),
                ("coat_IOR", "coat_ior", &[1.5]),
                ("thin_film_IOR", "thin_film_ior", &[1.5]),
                ("emission_color", "emission_color", white),
                ("opacity", "geometry_opacity", white),
            ],
        );
        // there its weight leaves metal alone
        let (metal, shine) = (self.or(shader, "metalness", none), self.or(shader, "specular", &[1.0]));
        let shine = self.mixed(&shine, &one(1.0), &metal);
        made.put("specular_weight", shine);
        let rough = self.or(shader, "sheen_roughness", &[0.3]);
        let rough = self.math("power", &[&rough, &one(0.4)]);
        made.put("fuzz_roughness", rough);
        made.put("coat_darkening", one(0.0));
        let glow = self.or(shader, "emission", none);
        let glow = self.times(&glow, &one(NITS));
        made.put("emission_luminance", glow);
        let film = self.or(shader, "thin_film_thickness", none);
        let has_film = match film.number() {
            Some(x) => f64::from(x > 0.0),
            None => 1.0,
        };
        made.put("thin_film_weight", one(has_film));
        if has_film > 0.0 {
            let thick = self.times(&film, &one(1e-3));
            made.put("thin_film_thickness", thick);
        }
        // as far stretched as there, but for Blender's and its way of counting
        for (rough, far, ours, stretch, usual) in [
            (
                "specular_roughness",
                "specular_anisotropy",
                "specular_roughness",
                "specular_roughness_anisotropy",
                0.2,
            ),
            (
                "coat_roughness",
                "coat_anisotropy",
                "coat_roughness",
                "coat_roughness_anisotropy",
                0.1,
            ),
        ] {
            let (rough, far) = (self.or(shader, rough, &[usual]), self.or(shader, far, none));
            let far = self.times(&far, &one(0.9));
            if let Some(x) = far.number() {
                let less = (1.0 - x).clamp(0.1, 1.0);
                let both = (2.0 * less / (less * less + 1.0)).powf(0.25);
                let rough = self.times(&rough, &one(1.0 / both));
                made.put(ours, rough);
            } else {
                made.put(ours, rough);
            }
            made.put(stretch, far);
        }
        let thin = self.text(shader, "thin_walled") == "true";
        made.look.set("geometry_thin_walled", thin.into());
        self.faces(shader, made, "normal");
        self.deep(shader, made);
        self.spread(shader, "subsurface", "subsurface_scale", thin);
        // there it is an Abbe number, and 0 is none
        let splits = self.or(shader, "transmission_dispersion", none);
        if !splits.is(0.0) {
            made.put("transmission_dispersion_scale", one(1.0));
            made.put("transmission_dispersion_abbe_number", splits);
        }
        self.not_shown(
            shader,
            made,
            &[
                ("specular_rotation", 0.0, "which way it is brushed"),
                ("coat_rotation", 0.0, "which way its coat is brushed"),
                ("coat_affect_color", 0.0, "that its coat deepens the color below"),
                (
                    "coat_affect_roughness",
                    0.0,
                    "that its coat makes what is below rougher",
                ),
                ("coat_normal", 0.0, "the bumps of its coat alone"),
                ("tangent", 0.0, ""),
                ("transmission_extra_roughness", 0.0, "that its glass is rougher inside"),
            ],
        );
    }

    fn gltf(&mut self, shader: &Shader, made: &mut Shown) {
        made.model = "principled";
        let (white, none): (&[f64], &[f64]) = (&[1.0; 3], &[0.0]);
        self.same(
            shader,
            made,
            &[
                ("base_color", "base_color", white),
                ("metallic", "metallic", &[1.0]),
                ("roughness", "roughness", &[1.0]),
                ("transmission", "transmission_weight", none),
                ("specular_color", "specular_tint", white),
                ("ior", "ior", &[1.5]),
                ("sheen_color", "sheen_tint", none),
                ("sheen_roughness", "sheen_roughness", none),
                ("clearcoat", "coat_weight", none),
                ("clearcoat_roughness", "coat_roughness", none),
                ("iridescence_ior", "thin_film_ior", &[1.3]),
                ("emissive", "emission_color", none),
                ("emissive_strength", "emission_strength", &[1.0]),
            ],
        );
        let sheen = self.or(shader, "sheen_color", none);
        made.put("sheen_weight", one(f64::from(!sheen.is(0.0))));
        let shine = self.or(shader, "specular", &[1.0]);
        let shine = self.times(&shine, &one(0.5));
        made.put("specular_ior_level", shine);
        let film = self.or(shader, "iridescence", none);
        if !film.is(0.0) {
            let thick = self.or(shader, "iridescence_thickness", &[100.0]);
            made.put("thin_film_thickness", thick);
        }
        let (mode, alpha) = (self.or(shader, "alpha_mode", none), self.or(shader, "alpha", &[1.0]));
        let alpha = match mode.number() {
            Some(1.0) => {
                let least = self.or(shader, "alpha_cutoff", &[0.5]);
                self.math("greater_than", &[&alpha, &least])
            }
            Some(2.0) => alpha,
            _ => one(1.0),
        };
        made.put("alpha", alpha);
        let thick = self.or(shader, "thickness", none);
        made.look.set("thin_wall", thick.is(0.0).into());
        let clear = self.or(shader, "transmission", none);
        let much = clear.number().is_some_and(|x| x > 0.89);
        let clear = !thick.is(0.0) && !clear.is(0.0);
        // as it is with a file of glTF
        let (color, base) = (
            self.or(shader, "attenuation_color", white),
            self.or(shader, "base_color", white),
        );
        let far = self.or(shader, "attenuation_distance", none);
        let fixed = [&far, &color, &base].iter().all(|x| matches!(x, Fixed(_)));
        let deep = clear && much && fixed && !far.is(0.0) && !color.is(1.0);
        if deep {
            let color = self.times(&base, &color);
            made.put("base_color", color);
            made.put("transmission_depth", far);
        }
        if clear {
            let splits = self.or(shader, "dispersion", none);
            made.put("transmission_dispersion_scale", splits);
        }
        let coated = matches!(shader.input("clearcoat_normal").map(|i| &i.from), Some(From::Node(..)));
        self.faces(shader, made, "normal");
        self.not_shown(
            shader,
            made,
            &[
                ("anisotropy_strength", 0.0, "that it is brushed"),
                (
                    "clearcoat_normal",
                    1.0,
                    if coated { "the bumps of its coat alone" } else { "" },
                ),
                ("occlusion", 1.0, ""),
            ],
        );
        if clear && !deep {
            self.not_shown(
                shader,
                made,
                &[
                    (
                        "attenuation_color",
                        1.0,
                        "that its glass deepens its color with thickness",
                    ),
                    ("attenuation_distance", 0.0, ""),
                ],
            );
        }
    }

    fn preview(&mut self, shader: &Shader, made: &mut Shown) {
        made.model = "principled";
        let none: &[f64] = &[0.0];
        self.same(
            shader,
            made,
            &[
                ("diffuseColor", "base_color", &[0.18; 3]),
                ("emissiveColor", "emission_color", &[0.0; 3]),
                ("metallic", "metallic", none),
                ("roughness", "roughness", &[0.5]),
                ("clearcoat", "coat_weight", none),
                ("clearcoatRoughness", "coat_roughness", &[0.01]),
                ("ior", "ior", &[1.5]),
            ],
        );
        made.put("emission_strength", one(1.0));
        if self.or(shader, "useSpecularWorkflow", none).is(1.0) {
            // its color is how much comes back straight on, which an IOR of 1.5 has at 0.04
            made.put("metallic", one(0.0));
            let shine = self.or(shader, "specularColor", &[0.0; 3]);
            let much = self.average(&shine);
            match (&shine, much.number()) {
                (Fixed(all), Some(much)) if much > 0.0 => {
                    let root = much.clamp(0.0, 0.99).sqrt();
                    made.put("ior", one((1.0 + root) / (1.0 - root)));
                    made.put(
                        "specular_tint",
                        Fixed(all.iter().map(|x| (x / much).min(1.0)).collect()),
                    );
                }
                (Fixed(_), _) => made.put("specular_ior_level", one(0.0)),
                _ => self.lost.push("the picture of its shine".into()),
            }
        }
        let alpha = self.or(shader, "opacity", &[1.0]);
        let least = self.or(shader, "opacityThreshold", none);
        let alpha = match least.is(0.0) {
            true => alpha,
            false => {
                let less = self.math("less_than", &[&alpha, &least]);
                self.less(&one(1.0), &less)
            }
        };
        made.put("alpha", alpha);
        // from -1 to 1, and not from 0 to 1 as a picture has it
        // the usual way to write one: as it is in the picture, stretched from -1 to 1
        let plain = match shader.input("normal").map(|i| &i.from) {
            Some(From::Node(at, out)) if ["rgb", ""].contains(&&**out) => {
                let node = &self.of.nodes[*at];
                let is = |me: &mut Self, name: &str, x| me.get(node, name).is_some_and(|g| g.is(x));
                (node.kind == "UsdUVTexture" && is(self, "scale", 2.0) && is(self, "bias", -1.0)).then_some(node)
            }
            _ => None,
        };
        let plain = plain.and_then(|node| {
            let at = self.get(node, "st");
            self.picture(node, at, ["wrapS", "wrapT"], "")
        });
        if let Some((color, _)) = plain {
            let at = self.add("look_normal_map", &[], &[("colour", &color)]);
            made.feeds.push((NORMAL.into(), at, "normal"));
        } else if let Some(way @ Node(..)) = self.get(shader, "normal") {
            let from = shader.input("normal").map(|i| &i.from);
            let ready = matches!(from, Some(From::Node(at, _)) if self.of.nodes[*at].kind.ends_with("normalmap"));
            let normal = match ready {
                true => way,
                false => {
                    let half = self.times(&way, &one(0.5));
                    let color = self.plus(&half, &one(0.5));
                    Node(self.add("look_normal_map", &[], &[("colour", &color)]), "normal", 3)
                }
            };
            if let Node(at, out, _) = normal {
                made.feeds.push((NORMAL.into(), at, out));
            }
        }
        let height = self.or(shader, "displacement", none);
        if !height.is(0.0) {
            self.moved(height, one(1.0), made);
        }
    }

    fn unlit(&mut self, shader: &Shader, made: &mut Shown) {
        made.model = "principled";
        made.put("base_color", Fixed(vec![0.0; 3]));
        made.put("specular_ior_level", one(0.0));
        let all: [(&str, &str, &[f64]); 3] = [
            ("emission_color", "emission_color", &[1.0; 3]),
            ("emission", "emission_strength", &[1.0]),
            ("opacity", "alpha", &[1.0]),
        ];
        self.same(shader, made, &all);
        self.not_shown(shader, made, &[("transmission", 0.0, "that light goes through it")]);
    }

    /// A shader that nobody here knows: by the names of its inputs.
    fn guessed(&mut self, shader: &Shader, made: &mut Shown) {
        made.model = "principled";
        made.understood = false;
        let names: [(&str, &[&str]); 6] = [
            (
                "base_color",
                &[
                    "base_color",
                    "baseColor",
                    "diffuse_color",
                    "diffuseColor",
                    "color",
                    "albedo",
                    "diffuse",
                ],
            ),
            (
                "roughness",
                &[
                    "roughness",
                    "specular_roughness",
                    "specularRoughness",
                    "diffuse_roughness",
                ],
            ),
            ("metallic", &["metallic", "metalness", "base_metalness"]),
            ("ior", &["ior", "IOR", "specular_ior"]),
            (
                "transmission_weight",
                &["transmission", "transmission_weight", "specTrans"],
            ),
            ("alpha", &["opacity", "alpha"]),
        ];
        let mut found = vec![];
        for (ours, theirs) in names {
            let Some((name, gives)) = theirs.iter().find_map(|name| Some((name, self.get(shader, name)?))) else {
                continue;
            };
            let gives = if ours == "base_color" {
                gives
            } else {
                self.average(&gives)
            };
            made.put(ours, gives);
            found.push(*name);
        }
        let by = match found.is_empty() {
            true => "and nothing it says could be guessed".to_owned(),
            false => format!("so it is shown by its {} alone", found.join(", ")),
        };
        self.lost
            .push(format!("its shader {}, which is not known here, {by}", shader.kind));
    }

    fn displaced(&mut self, node: &Shader, made: &mut Shown) {
        if node.kind != "displacement" {
            self.lost.push("that its surface moves".into());
            return;
        }
        let Some(far) = self.get(node, "displacement").filter(|f| !f.is(0.0)) else {
            return;
        };
        let by = self.or(node, "scale", &[1.0]);
        if far.size() > 1 {
            self.lost.push("that its surface moves sideways".into());
            return;
        }
        self.moved(far, by, made);
    }

    fn moved(&mut self, far: Gives, by: Gives, made: &mut Shown) {
        // a length that says no unit has that of the file
        let by = self.times(&by, &one(self.of.meters));
        let set = [("middle", 0.0.into())];
        let at = self.add("look_displace", &set, &[("height", &far), ("scale", &by)]);
        made.feeds.push((DISPLACEMENT.into(), at, "move"));
    }
}

/// Two numbers for across and down, with something for the third.
fn flat(of: &Gives, third: f64) -> Gives {
    match of {
        Fixed(all) => match &all[..] {
            [x] => Fixed(vec![*x; 3]),
            [x, y, ..] => Fixed(vec![*x, *y, third]),
            [] => Fixed(vec![third; 3]),
        },
        same => same.clone(),
    }
}

/// What comes out where all is fixed already.
fn worked_out(how: &str, all: &[&Gives]) -> Option<Vec<f64>> {
    let size = all.iter().map(|g| g.size()).max()?;
    let fixed = |g: &&Gives| match g {
        Fixed(all) if all.len() == 1 => Some(vec![all[0]; size]),
        Fixed(all) => Some(all.clone()),
        Node(..) => None,
    };
    let all: Option<Vec<Vec<f64>>> = all.iter().map(fixed).collect();
    let all = all?;
    let (a, b) = (&all[0], all.get(1));
    if how == "dot" {
        return Some(vec![a.iter().zip(b?).map(|(x, y)| x * y).sum()]);
    }
    let by = |f: fn(f64, f64) -> f64| Some(a.iter().zip(b?).map(|(x, y)| f(*x, *y)).collect::<Vec<f64>>());
    let made = match how {
        "add" => by(|x, y| x + y),
        "subtract" => by(|x, y| x - y),
        "multiply" => by(|x, y| x * y),
        "divide" => by(|x, y| if y == 0.0 { 0.0 } else { x / y }),
        "power" => by(f64::powf),
        "minimum" => by(f64::min),
        "maximum" => by(f64::max),
        "greater_than" => by(|x, y| f64::from(x > y)),
        "less_than" => by(|x, y| f64::from(x < y)),
        "floored_modulo" => by(f64::rem_euclid),
        "compare" => by(|x, y| f64::from((x - y).abs() < 1e-6)),
        "absolute" => Some(a.iter().map(|x| x.abs()).collect()),
        "floor" => Some(a.iter().map(|x| x.floor()).collect()),
        "sign" => Some(a.iter().map(|x| if *x == 0.0 { 0.0 } else { x.signum() }).collect()),
        "sine" => Some(a.iter().map(|x| x.sin()).collect()),
        "cosine" => Some(a.iter().map(|x| x.cos()).collect()),
        "square_root" => Some(a.iter().map(|x| x.max(0.0).sqrt()).collect()),
        _ => None,
    }?;
    made.iter().all(|x| x.is_finite()).then_some(made)
}

/// Where a picture lies that the file names: from its own folder, or beside it by its name when the file says a place on another
/// computer. None for a place on a server, which a file may not have asked.
fn picture_path(folder: &Path, said: &str) -> Option<String> {
    let said = said.trim().replace('\\', "/");
    let said = said
        .strip_prefix("file://")
        .unwrap_or(&said)
        .replace("<UVTILE>", "<UDIM>");
    let name = outside::file_name(&said);
    if name.is_empty() || said.contains("://") {
        return None;
    }
    let full = outside::is_full(&said) || said.starts_with('/') || outside::server(&said).is_some();
    let first = if full { folder.join(name) } else { folder.join(&said) };
    let mut all = vec![];
    if full && outside::server(&said).is_none() {
        all.push(Path::new(&said).to_path_buf()); // it may be on this one after all
    }
    all.push(first.clone());
    all.extend(["textures", "Textures", "maps", "images"].map(|known| folder.join(known).join(name)));
    all.push(folder.join(name));
    let is_there = |at: &Path| at.is_file() || !outside::tiles(&at.to_string_lossy()).is_empty();
    let found = all.into_iter().find(|at| is_there(at)).unwrap_or(first);
    // without the steps back in the middle, or two scenes name one picture in two ways
    let mut plain = std::path::PathBuf::new();
    for part in found.components() {
        match part {
            std::path::Component::ParentDir => drop(plain.pop()),
            std::path::Component::CurDir => {}
            part => plain.push(part),
        }
    }
    Some(plain.to_string_lossy().into_owned())
}

/// Makes a material of the scene from what [`described`] found.
pub(super) fn made(edit: &mut Edit, name: &str, of: &Map, file: &str) -> Result<Name> {
    let model = of.text("model").map_or("principled", |m| m);
    let none = Map::default();
    let (look, feeds) = (of.map("look").unwrap_or(&none), of.map("feeds").unwrap_or(&none));
    let high = |names: [&str; 2]| {
        names
            .iter()
            .any(|n| look.get(n).and_then(Value::number).is_some_and(|x| x > 0.5))
    };
    let stuff = match () {
        () if look
            .get("transmission_weight")
            .and_then(Value::number)
            .is_some_and(|x| x > 0.5) =>
        {
            "glass"
        }
        () if high(["metallic", "base_metalness"]) => "steel",
        () => "plastic",
    };
    let label = edit.state.scene.free_material_label(name);
    let mut made = Material::new(&label, matter(stuff).expect("it is in the table"));
    made.set("look.model", model.into());
    // nothing that steel or glass have by themselves
    for (_, all) in orrastra_scene::material_settings(model) {
        for s in all.iter().filter(|s| s.id.starts_with(model)) {
            made.set(&s.id, s.default.clone());
        }
    }
    for (name, value) in look.iter() {
        let id = format!("{model}.{name}");
        let setting = material_setting(&id).ok_or_else(|| anyhow!("A material has no setting {id}"))?;
        made.set(&id, checked(setting, setting.nearest(value.clone()))?);
    }
    let mut told = Map::default();
    for what in ["lost", "kept"] {
        if let Some(said) = of.get(what) {
            told.set(what, said.clone());
        }
    }
    if !told.is_empty() {
        let mut all = Map::default();
        all.set("file", file.into());
        all.set("name", name.into());
        told.iter().for_each(|(what, said)| all.set(what, said.clone()));
        made.set(FROM_FILE, Value::Map(all));
    }

    let wire = |v: &Value| -> Option<(usize, Name)> {
        let [at, out] = v.list()? else { return None };
        Some((at.number()? as usize, out.text()?.into()))
    };
    let nodes: Vec<&Map> = of
        .get("nodes")
        .and_then(Value::list)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::map)
        .collect();
    let wires = |node: &Map| -> Vec<(Name, (usize, Name))> {
        let all = node.map("in").into_iter().flat_map(Map::iter);
        all.filter_map(|(into, from)| Some((into.clone(), wire(from)?)))
            .collect()
    };
    // only what gives something, each to the left of what it gives to
    let mut column = vec![None::<usize>; nodes.len()];
    for (_, from) in feeds.iter() {
        if let Some((at, _)) = wire(from) {
            ensure!(at < nodes.len(), "The file names a node that is not there");
            column[at] = Some(0);
        }
    }
    for at in (0..nodes.len()).rev() {
        let Some(mine) = column[at] else { continue };
        for (_, (from, _)) in wires(nodes[at]) {
            ensure!(from < at, "The nodes of the file go round in a circle");
            column[from] = Some(column[from].unwrap_or(0).max(mine + 1));
        }
    }
    let top = edit.state.scene.nodes().len() as f64 * 62.0;
    let mut rows: HashMap<usize, f64> = HashMap::new();
    let mut ids: Vec<Option<Name>> = vec![None; nodes.len()];
    let picked = edit.state.nodes.clone();
    for (at, node) in nodes.iter().enumerate() {
        let Some(column) = column[at] else { continue };
        let row = rows.entry(column).or_insert(0.0);
        let kind = node.text("type").map_or("", |t| t);
        let id = edit.add_node(kind, [-280.0 * (column as f64 + 1.0), top + *row])?;
        *row += 186.0;
        for (name, value) in node.map("set").into_iter().flat_map(Map::iter) {
            near(edit, &id, name, value.clone())?;
        }
        for (into, (from, out)) in wires(node) {
            let from = ids[from]
                .clone()
                .ok_or_else(|| anyhow!("A node of the file is missing"))?;
            edit.connect(&from, &out, &id, &into)?;
        }
        ids[at] = Some(id);
    }
    edit.state.nodes = picked;
    for (to, from) in feeds.iter() {
        if let Some((at, out)) = wire(from)
            && let Some(node) = &ids[at]
        {
            made.feed(to, Some((node, &out)));
        }
    }
    if feeds.get(DISPLACEMENT).is_some() {
        made.set("displacement_method", "both".into());
    }
    let id = edit.id()?;
    edit.put_material(&id, made);
    Ok(id)
}

/// Each node of the cases in tests/materialx gives what MaterialX's own shaders give: values.py beside them asks those.
#[test]
fn a_node_gives_what_materialx_gives() {
    use std::sync::mpsc::channel;
    use std::time::Duration;
    let desk = crate::Desk::open(|| {});
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/materialx/values.mtlx");
    desk.run("import_materials_of", [("path", file.into())]);
    let all: Vec<&str> = include_str!("../../tests/materialx/values.txt").lines().collect();
    let mut off = vec![];
    for of in all.chunks(6) {
        let name = of[0].split('\t').next().unwrap();
        let mut tries = 0;
        let (state, id) = loop {
            let state = desk.now();
            if let Some((id, _)) = state.scene.material_said(name) {
                let id = id.clone();
                break (state, id);
            }
            tries += 1;
            assert!(tries < 2000, "{name}: {:?}", desk.notice().map(|n| n.text.clone()));
            std::thread::sleep(Duration::from_millis(5));
        };
        let (tell, told) = channel();
        super::material_out::leave(
            &desk,
            &state,
            &id,
            crate::MaterialFile::Gltf,
            move |desk, leaving, job| {
                let mut made = vec![];
                crate::sheets::lay(
                    &desk.engine().bench(job),
                    [64; 2],
                    &[leaving?.what.color()],
                    |_, rows| {
                        made.extend_from_slice(&rows[0]);
                        Ok(())
                    },
                )?;
                Ok(tell.send(made)?)
            },
        );
        let ours = told.recv_timeout(Duration::from_secs(20));
        let ours = ours.unwrap_or_else(|_| panic!("{name}: {:?}", desk.notice().map(|n| n.text.clone())));
        for line in of {
            let [_, spot, theirs] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!()
            };
            let read = |all: &str| -> Vec<f32> { all.split(' ').map(|x| x.parse().unwrap()).collect() };
            let (spot, theirs) = (read(spot), read(theirs));
            // theirs goes up, ours down
            let at = (63 - spot[1] as usize) * 64 + spot[0] as usize;
            let wide = ours.len() / 4096;
            let ours: Vec<f32> = (0..3).map(|k| ours[at * wide + k % wide]).collect();
            // a card mixes the dots of a picture in 256 steps
            let limit = if name.contains("image") || name.contains("Texture") {
                0.005
            } else {
                0.001
            };
            if ours.iter().zip(&theirs).any(|(a, b)| (a - b.max(0.0)).abs() > limit) {
                off.push(format!("{name} at {spot:?}: {ours:.4?}, MaterialX {theirs:.4?}"));
            }
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}
