// SPDX-License-Identifier: GPL-3.0-or-later
//! A step that can't be done is left out: what comes before it goes on as it is, and everything after it knows what is missing.

use std::sync::Arc;

use orrastra_scene::{Name, NodeKind, Value};

use crate::engine::Broke;
use crate::plan::{How, Spec};
use crate::{Anchor, Data, Wrong};

/// What came of a node.
#[derive(Clone)]
pub(crate) struct Came {
    pub data: Arc<[Data]>,
    /// Why this node itself was left out. Then its first output gives what came into it, and the others nothing.
    pub left_out: Option<Wrong>,
    /// All that is missing in it: this node or any before it.
    pub without: Arc<[Left]>,
}

/// A node that could not be worked out, and why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Left {
    pub node: Name,
    pub title: Name,
    pub why: Wrong,
    /// It may do at the next version of the scene as it is, so nothing that lacks it stays.
    pub again: bool,
}

impl From<Arc<[Data]>> for Came {
    fn from(data: Arc<[Data]>) -> Came {
        Came {
            data,
            left_out: None,
            without: Arc::default(),
        }
    }
}

impl std::ops::Deref for Came {
    type Target = [Data];

    fn deref(&self) -> &[Data] {
        &self.data
    }
}

impl Came {
    pub fn is_whole(&self) -> bool {
        self.without.is_empty()
    }

    /// Whether it is to be tried again at the next version of the scene.
    pub fn is_for_now(&self) -> bool {
        self.without.iter().any(|left| left.again)
    }

    /// What an output gives to an input. None when that is not there because something was left out.
    fn gives(&self, out: usize, carries: &str) -> Option<Data> {
        if self.left_out.is_some() && out > 0 {
            return None;
        }
        let data = self.data.get(out).cloned().unwrap_or(Data::Nothing);
        // a step that makes a mesh of a shape was left out, and what follows can't use the shape
        let other = match &data {
            Data::Field(_) => carries == "geometry",
            Data::Geometry(_) => carries == "field",
            _ => false,
        };
        (self.is_whole() || !other).then_some(data)
    }
}

impl Left {
    pub fn of(spec: &Spec, why: Wrong) -> Left {
        Left {
            node: spec.node.clone(),
            title: spec.title.clone(),
            why,
            again: false,
        }
    }
}

/// Puts more into a list, each node once.
pub(crate) fn add(to: &mut Vec<Left>, more: &[Left]) {
    for left in more {
        if !to.iter().any(|known| known.node == left.node) {
            to.push(left.clone());
        }
    }
}

/// The input by which a step gets what it changes. None for a type that makes something from nothing, or no shape, and for the end of a
/// zone: into that comes what one run gives.
pub(crate) fn main_input(kind: &NodeKind) -> Option<usize> {
    if kind.inputs.iter().any(|i| *i.carries == *"zone") {
        return None;
    }
    let gives = &*kind.outputs.first()?.carries;
    let same = kind.inputs.iter().position(|i| *i.carries == *gives);
    match gives {
        "layers" => same,
        // what makes one sort of shape into another gives the one it got
        "field" | "geometry" => same.or_else(|| {
            kind.inputs
                .iter()
                .position(|i| matches!(&*i.carries, "field" | "geometry"))
        }),
        _ => None,
    }
}

/// Works a node out with `work`, which gives what is missing in its data too. `inputs` has one for each of the node's: what came of that
/// node, or what it could not be for.
pub(crate) fn work_out(
    spec: &Spec,
    inputs: &[Result<Came, Left>],
    work: impl FnOnce(&[(usize, Data)]) -> Result<(Vec<Data>, Vec<Left>), Broke>,
) -> Result<Came, Broke> {
    let kind = match &spec.how {
        How::Code { kind, .. } => Some(*kind),
        _ => None,
    };
    let into = |i: usize| kind.and_then(|kind| kind.inputs.get(i));
    let (mut come, mut without, mut gone) = (vec![], vec![], vec![]);
    let mut unfit: Option<(usize, Data)> = None; // a shape where a mesh should be
    for ((to, from, out), came) in spec.inputs.iter().zip(inputs) {
        // an object shows the first output of an asset, whatever is wrong with the others
        let counts = !spec.is_through() || *to == 0;
        let missing = match came {
            Ok(came) => &came.without[..],
            Err(left) => std::slice::from_ref(left),
        };
        add(&mut without, if counts { missing } else { &[] });
        let data = match came {
            Ok(came) => {
                let gives = came.gives(*out, into(*to).map_or("", |i| &i.carries));
                if gives.is_none() && *out == 0 {
                    unfit = unfit.or(came.first().map(|data| (*to, data.clone())));
                }
                gives
            }
            Err(_) => None,
        };
        match data {
            Some(data) => come.push((*to, data)),
            None if spec.keeps_places(*to) => come.push((*to, Data::Lost((&*from.title).into()))),
            None if matches!(spec.how, How::Facts) => come.push((*to, Data::Nothing)),
            None => gone.push((*to, from)),
        }
    }
    let root = |from: &Spec| {
        let first = without.iter().find(|left| left.node == from.node).or(without.first());
        first
            .cloned()
            .unwrap_or_else(|| Left::of(from, Wrong::Waits(from.node.clone())))
    };
    // of several shapes that go into one input the others go on
    let others = |to: usize| {
        let many = into(to).is_some_and(|i| i.many && matches!(&*i.carries, "field" | "geometry"));
        many && come.iter().any(|(into, _)| *into == to)
    };
    let missing = gone.iter().find(|(to, _)| !others(*to)).map(|(_, from)| *from);
    let main = || {
        let at = match &spec.how {
            How::Cannot(_) => spec.inputs.first()?.0,
            _ => main_input(kind?)?,
        };
        let main = come.iter().chain(&unfit).find(|(into, _)| *into == at);
        main.map(|(_, data)| data.clone())
            .filter(|data| !matches!(data, Data::Lost(_) | Data::Nothing))
    };
    let mut again = false;
    let why = match missing {
        Some(from) => match main() {
            Some(_) => Wrong::Waits(from.node.clone()),
            None => return Err(Broke::Before(Some(Box::new(root(from))))),
        },
        None => match hangs_on(spec, &without, true) {
            Some(why) => why,
            None => match work(&come) {
                Ok((data, more)) => {
                    add(&mut without, &more);
                    return Ok(Came {
                        data: data.into(),
                        left_out: None,
                        without: without.into(),
                    });
                }
                Err(Broke::Here(why)) => hangs_on(spec, &without, false).unwrap_or(why),
                Err(Broke::TooMuch(why)) => {
                    again = true;
                    why
                }
                Err(broke) => return Err(broke),
            },
        },
    };
    match main() {
        Some(main) => Ok(instead(spec, main, without, why, again)),
        None if again => Err(Broke::Outside(why)),
        None => Err(Broke::Here(why)),
    }
}

/// What goes on in place of a node that is left out.
pub(crate) fn instead(spec: &Spec, main: Data, mut without: Vec<Left>, why: Wrong, again: bool) -> Came {
    let left = Left {
        again,
        ..Left::of(spec, why.clone())
    };
    add(&mut without, &[left]);
    Came {
        data: [main].into(),
        left_out: Some(why),
        without: without.into(),
    }
}

/// Why a step can't be done when the faces and edges it hangs on are of a step that was left out: `all` of those that one setting names,
/// or any of them.
fn hangs_on(spec: &Spec, without: &[Left], all: bool) -> Option<Wrong> {
    let How::Code {
        kind,
        settings,
        muted: false,
        ..
    } = &spec.how
    else {
        return None;
    };
    if without.is_empty() {
        return None;
    }
    let setting = |id: &str| settings.get(kind.settings.iter().position(|s| *s.id == *id)?);
    let named: Vec<_> = named_parts(setting).collect();
    let of = |part: &Anchor| {
        let mut steps = part.handle.of.iter().flat_map(|face| {
            let copies = face.copies.iter().map(|(step, _)| step);
            std::iter::once(&face.by).chain(copies)
        });
        steps.find_map(|step| without.iter().find(|left| *left.node == **step))
    };
    let mut gone = named.iter().filter_map(|(setting, part)| Some((setting, of(part)?)));
    let (_, left) = gone.find(|(setting, _)| {
        let mut same = named.iter().filter(|(other, _)| other == *setting);
        !all || same.all(|(_, part)| of(part).is_some())
    })?;
    Some(Wrong::Failed(
        format!(
            "It hangs on {}, which is left out. It comes back together with that step",
            left.title
        )
        .into(),
    ))
}

/// The places by which a step hangs on those before it, each with the setting that names it. `setting` gives what one has.
pub fn named_parts<'a>(
    setting: impl Fn(&str) -> Option<&'a Value> + 'a,
) -> impl Iterator<Item = (&'static str, Anchor)> + 'a {
    ["on", "up_to", "faces", "edges"].into_iter().flat_map(move |id| {
        let counts = match id {
            "on" => setting("stays") != Some(&Value::Bool(true)),
            "up_to" => setting("until").and_then(Value::text) == Some("face"),
            _ => true,
        };
        let named = setting(id).filter(|_| counts);
        let named = named.and_then(Value::list).unwrap_or_default();
        named.iter().filter_map(move |v| Some((id, Anchor::read(v).ok()?)))
    })
}
