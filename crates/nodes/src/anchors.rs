// SPDX-License-Identifier: GPL-3.0-or-later
//! What is written down to say *there* on a shape: a point, an edge or a face by its lasting name, and a place on it.

use anyhow::{Context, Result, ensure};
use orrastra_field::{Face, Handle, HandleKind, Which};
use orrastra_scene::{Map, Name, Value};

const KINDS: [(HandleKind, &str); 3] = [
    (HandleKind::Point, "point"),
    (HandleKind::Edge, "edge"),
    (HandleKind::Face, "face"),
];

/// In a file it is `{"object": "...", "kind": "edge", "of": [{"shape": "plate", "face": "+z"}, {"shape": "cut", "face": "+x",
/// "solid": 1, "copies": [["row", 3]]}], "on": 1, "rest": [u, v, w], "at": [x, y, z]}`. What is 0 or empty is left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    /// None inside the object's own steps.
    pub object: Option<Name>,
    pub handle: Handle,
    /// Which part of the name has the solid that `rest` is measured in.
    pub on: usize,
    /// In the own axes of that solid.
    pub rest: [f64; 3],
    /// In the shape's space, when it was written: to show where it was, and for what hangs on it to go along from there.
    pub at: [f64; 3],
    /// Where one meter along the own X, Y and Z of that solid went then. What hangs on it needs them, and what pulls it.
    pub axes: Option<[[f64; 3]; 3]>,
    /// Out of the shape, for a face.
    pub out: Option<[f64; 3]>,
}

impl Anchor {
    /// The same name: the same part, wherever on it.
    pub fn name(&self) -> (&Option<Name>, &Handle) {
        (&self.object, &self.handle)
    }

    /// As [`orrastra_field::Twin::bevels`] takes it.
    pub fn place(&self) -> (&Handle, usize, [f64; 3]) {
        (&self.handle, self.on, self.rest)
    }

    /// Point, edge or face, as a file and a person have it.
    pub fn kind(&self) -> &'static str {
        let kind = KINDS.iter().find(|(kind, _)| *kind == self.handle.kind);
        kind.expect("all of them are there").1
    }

    pub fn write(&self) -> Value {
        let mut all = Map::default();
        if let Some(object) = &self.object {
            all.set("object", Value::Text(object.clone()));
        }
        all.set("kind", self.kind().into());
        all.set("of", Value::List(self.handle.of.iter().map(write_face).collect()));
        if self.on != 0 {
            all.set("on", Value::Int(self.on as i64));
        }
        all.set("rest", self.rest.into());
        all.set("at", self.at.into());
        if let Some(axes) = self.axes {
            all.set("axes", Value::List(axes.map(Value::from).to_vec().into()));
        }
        if let Some(out) = self.out {
            all.set("out", out.into());
        }
        Value::Map(all)
    }

    /// Says what is wrong with it: a script may have written it.
    pub fn read(value: &Value) -> Result<Anchor> {
        let all = value
            .map()
            .context("A part is a map with kind and of, as app.get_parts() gives it")?;
        let word = all.text("kind").map_or("", |k| k);
        let kind = KINDS.iter().find(|(_, name)| *name == word);
        let kind = kind.context("The kind of a part is point, edge or face")?.0;
        let of = all.get("of").and_then(Value::list).unwrap_or_default();
        let mut of = of.iter().map(read_face).collect::<Result<Vec<Face>>>()?;
        let most = [3, 2, 1][kind as usize];
        ensure!(
            (1..=most).contains(&of.len()) && (kind != HandleKind::Point || of.len() > 1),
            "The name of a {word} has {} sides, not {}",
            ["", "1", "1 or 2", "2 or 3"][most],
            of.len()
        );
        let on = all.get("on").and_then(Value::number).unwrap_or_default() as usize;
        let on = of.get(on).context("The on of a part is one of its sides")?.clone();
        of.sort();
        ensure!(
            of.windows(2).all(|s| s[0] != s[1]),
            "The sides of a part are different ones"
        );
        let place = |id: &str| match all.get(id) {
            None => Ok([0.0; 3]),
            Some(value) => value
                .numbers()
                .filter(|v: &[f64; 3]| v.iter().all(|x| x.is_finite()))
                .with_context(|| format!("The {id} of a part is three numbers")),
        };
        let axes = match all.get("axes") {
            None => None,
            Some(axes) => {
                let three: Option<Vec<[f64; 3]>> = axes.list().and_then(|l| l.iter().map(Value::numbers).collect());
                let three = three.and_then(|l| <[[f64; 3]; 3]>::try_from(l).ok());
                Some(
                    three
                        .filter(|v| v.iter().flatten().all(|x| x.is_finite()))
                        .context("The axes of a part are three times three numbers")?,
                )
            }
        };
        Ok(Anchor {
            axes,
            out: all.get("out").map(|_| place("out")).transpose()?,
            object: all.text("object").cloned(),
            on: of.iter().position(|f| *f == on).expect("it is one of them"),
            handle: Handle { kind, of },
            rest: place("rest")?,
            at: place("at")?,
        })
    }
}

fn write_face(face: &Face) -> Value {
    let mut all = Map::default();
    all.set("shape", (&*face.by).into());
    all.set("face", face.side.as_str().into());
    if face.solid != 0 {
        all.set("solid", Value::Int(face.solid.into()));
    }
    if !face.copies.is_empty() {
        let one = |(step, which): &(std::sync::Arc<str>, Which)| {
            let which = match which {
                Which::Copy(id) => Value::Int(*id),
                Which::Every => "every".into(),
            };
            Value::List([(&**step).into(), which].into())
        };
        all.set("copies", Value::List(face.copies.iter().map(one).collect()));
    }
    Value::Map(all)
}

fn read_face(value: &Value) -> Result<Face> {
    let all = value.map();
    let word = |id: &str| all.and_then(|all| all.text(id)).filter(|t| !t.is_empty());
    let (by, side) = word("shape")
        .zip(word("face"))
        .context("A side has the id of its shape and the name of its face")?;
    let copies = all
        .and_then(|all| all.get("copies"))
        .map(|c| c.list().unwrap_or_default());
    let one = |value: &Value| {
        let [Value::Text(step), which] = value.list()? else {
            return None;
        };
        let which = match which {
            Value::Int(id) => Which::Copy(*id),
            Value::Text(word) if **word == *"every" => Which::Every,
            _ => return None,
        };
        Some((step.clone(), which))
    };
    let copies = copies.unwrap_or_default().iter().map(one).collect::<Option<_>>();
    let solid = all.and_then(|all| all.get("solid"));
    let solid = solid.map_or(Some(0), |s| match s {
        Value::Int(i) => u32::try_from(*i).ok(),
        _ => None,
    });
    Ok(Face {
        by: by.clone(),
        solid: solid.context("The solid of a side is a number from 0")?,
        side: side.to_string(),
        copies: copies.context("The copies of a side are pairs: a step, and a number or \"every\"")?,
    })
}
