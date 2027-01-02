// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies on a material: layers of other matter with a thickness, from below to above, and finishes, which change how its surface was
//! worked and nothing else. Their form in the file is told in docs/DESIGN.md, "Materials of objects".

use std::sync::LazyLock;

use crate::{Kind, Map, Material, Name, Range, Setting, Value};

const LAYERS: &str = "layers";
const FINISHES: &str = "finishes";

/// The two lists a material has of what lies on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OnTop {
    Layers,
    Finishes,
}

impl OnTop {
    /// What the file calls the list.
    pub fn name(self) -> &'static str {
        match self {
            OnTop::Layers => LAYERS,
            OnTop::Finishes => FINISHES,
        }
    }

    pub fn of(name: &str) -> Option<OnTop> {
        [OnTop::Layers, OnTop::Finishes].into_iter().find(|l| l.name() == name)
    }
}

/// Matter that lies on a material.
#[derive(Clone, Copy, Debug)]
pub struct Layer<'a> {
    /// Empty when the file says none.
    pub id: &'a str,
    /// Its made of, look and finishes count. What lies on that one in turn doesn't.
    pub material: &'a Name,
    /// In meters.
    pub thickness: f64,
    /// How much of the surface it covers, 0 to 1.
    pub coverage: f64,
}

/// How a surface was worked.
#[derive(Clone, Copy, Debug)]
pub struct Finish<'a> {
    pub id: &'a str,
    /// How much of the surface has it, 0 to 1.
    pub amount: f64,
    /// Marks of the tool, as a real relief.
    pub grain: Option<Grain>,
    look: Option<&'a Map>,
}

impl<'a> Finish<'a> {
    /// What it changes of a look in this model, by the names of its settings. None when it has nothing for that.
    pub fn look(&self, model: &str) -> Option<&'a Map> {
        self.look?.map(model)
    }
}

/// Marks that are so high and so wide, in meters. Along an axis of the object they are long, and without one they are as long as wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain {
    pub high: f64,
    pub wide: f64,
    pub along: Option<usize>,
}

/// A finish that is ready to be put on.
pub struct ReadyFinish {
    pub id: &'static str,
    pub name: &'static str,
    /// What it sets, by the name in each model.
    look: &'static [([&'static str; 2], f64)],
    grain: Option<Grain>,
}

const ROUGH: [&str; 2] = ["roughness", "specular_roughness"];
const BRUSHED: [&str; 2] = ["anisotropic", "specular_roughness_anisotropy"];

const fn grain(high: f64, wide: f64, along: Option<usize>) -> Option<Grain> {
    Some(Grain { high, wide, along })
}

pub static READY_FINISHES: [ReadyFinish; 7] = [
    ReadyFinish {
        id: "polished",
        name: "Polished",
        look: &[(ROUGH, 0.04), (BRUSHED, 0.0)],
        grain: None,
    },
    ReadyFinish {
        id: "satin",
        name: "Satin",
        look: &[(ROUGH, 0.35), (BRUSHED, 0.0)],
        grain: None,
    },
    ReadyFinish {
        id: "matte",
        name: "Matte",
        look: &[(ROUGH, 0.75), (BRUSHED, 0.0)],
        grain: None,
    },
    ReadyFinish {
        id: "brushed",
        name: "Brushed",
        look: &[(ROUGH, 0.22), (BRUSHED, 0.6)],
        grain: grain(1.2e-5, 3e-4, Some(0)),
    },
    ReadyFinish {
        id: "blasted",
        name: "Sandblasted",
        look: &[(ROUGH, 0.5), (BRUSHED, 0.0)],
        grain: grain(1.5e-5, 2e-4, None),
    },
    ReadyFinish {
        id: "cast",
        name: "Cast",
        look: &[(ROUGH, 0.55), (BRUSHED, 0.0)],
        grain: grain(1.2e-4, 2.5e-3, None),
    },
    ReadyFinish {
        id: "dusty",
        name: "Dusty",
        look: &[
            (["sheen_weight", "fuzz_weight"], 0.6),
            (["sheen_roughness", "fuzz_roughness"], 0.9),
            (["coat_weight", "coat_weight"], 0.0),
        ],
        grain: None,
    },
];

/// The axes a grain can go along, as the file says them.
const WAYS: [&str; 4] = ["all", "x", "y", "z"];

/// Where a setting of a layer or a finish is in its row. What a finish changes of a look is under the model it is for.
fn inside<'a>(list: OnTop, setting: &'a str, model: &'a str) -> Option<Vec<&'a str>> {
    Some(match (list, setting) {
        (OnTop::Layers, "thickness" | "coverage" | "material") => vec![setting],
        (OnTop::Finishes, "amount") => vec!["where", "amount"],
        (OnTop::Finishes, "high" | "wide" | "along") => vec!["grain", setting],
        (OnTop::Finishes, "roughness") => vec!["look", model, ROUGH[usize::from(model == crate::MODELS[1])]],
        _ => return None,
    })
}

/// `layers.~l1.thickness`: the list, the id of the row and its setting.
fn parted(path: &str) -> Option<(OnTop, &str, &str)> {
    let (list, rest) = path.split_once('.')?;
    let (id, setting) = rest.split_once('.')?;
    Some((OnTop::of(list)?, id, setting))
}

/// What is said of a setting of a layer or a finish, as `layers.~l1.thickness`, whether that is there or not.
pub fn on_top_setting(path: &str) -> Option<&'static Setting> {
    let (list, _, name) = parted(path)?;
    template(list, name)
}

fn template(list: OnTop, setting: &str) -> Option<&'static Setting> {
    let all = match list {
        OnTop::Layers => &SETTINGS[0],
        OnTop::Finishes => &SETTINGS[1],
    };
    all.iter().find(|s| *s.id == *setting)
}

fn put(all: &mut Map, groups: &[&str], value: Value) {
    match groups {
        [] => {}
        [name] => all.set(name, value),
        [group, rest @ ..] => {
            let mut inner = all.map(group).cloned().unwrap_or_default();
            put(&mut inner, rest, value);
            all.set(group, Value::Map(inner));
        }
    }
}

impl Material {
    /// What lies on it, from below to above.
    pub fn layers(&self) -> impl Iterator<Item = Layer<'_>> {
        let number = |row: &Map, name: &str, or: f64| {
            let n = row.get(name).and_then(Value::number).filter(|n| n.is_finite());
            n.unwrap_or(or).max(0.0)
        };
        self.rows(OnTop::Layers).filter_map(move |row| {
            Some(Layer {
                id: row.text("id").map_or("", |id| id),
                material: row.text("material")?,
                thickness: number(row, "thickness", 0.0),
                coverage: number(row, "coverage", 1.0).min(1.0),
            })
        })
    }

    /// How its surface was worked, the last one on top.
    pub fn finishes(&self) -> impl Iterator<Item = Finish<'_>> {
        self.rows(OnTop::Finishes).map(|row| {
            let number = |group: &str, name: &str| row.map(group)?.get(name)?.number().filter(|n| n.is_finite());
            let along = row.map("grain").and_then(|g| g.text("along"));
            let along = along.and_then(|a| WAYS[1..].iter().position(|way| **way == **a));
            let high = number("grain", "high").filter(|h| *h > 0.0);
            Finish {
                id: row.text("id").map_or("", |id| id),
                amount: number("where", "amount").unwrap_or(1.0).clamp(0.0, 1.0),
                grain: high
                    .zip(number("grain", "wide").filter(|w| *w > 0.0))
                    .map(|(high, wide)| Grain { high, wide, along }),
                look: row.map("look"),
            }
        })
    }

    /// The ids of a list from below to above, and what each is called. Of a layer that is the id of its material.
    pub fn on_top(&self, list: OnTop) -> Vec<(&Name, &str)> {
        let called = if list == OnTop::Layers { "material" } else { "label" };
        let rows = self.rows(list);
        rows.filter_map(|row| Some((row.text("id")?, row.text(called).map_or("", |c| c))))
            .collect()
    }

    fn rows(&self, list: OnTop) -> impl Iterator<Item = &Map> {
        let all = self.all().get(list.name()).and_then(Value::list).unwrap_or_default();
        all.iter().filter_map(Value::map)
    }

    fn set_rows(&mut self, list: OnTop, change: impl FnOnce(&mut Vec<Value>)) {
        let mut all = self
            .all()
            .get(list.name())
            .and_then(Value::list)
            .unwrap_or_default()
            .to_vec();
        change(&mut all);
        let all = if all.is_empty() {
            Value::Null
        } else {
            Value::List(all.into())
        };
        self.put_list(list.name(), all);
    }

    /// Lays this much of another material on top of all that lies on it.
    pub fn add_layer(&mut self, id: &str, material: &str, thickness: f64) {
        let mut row = Map::default();
        row.set("id", id.into());
        row.set("material", material.into());
        row.set("thickness", thickness.into());
        row.set("coverage", 1.0.into());
        self.set_rows(OnTop::Layers, |all| all.push(Value::Map(row)));
    }

    /// Works its surface like this, in both models.
    pub fn add_finish(&mut self, id: &str, ready: &ReadyFinish) {
        let mut row = Map::default();
        row.set("id", id.into());
        row.set("label", ready.name.into());
        for (k, model) in crate::MODELS.into_iter().enumerate() {
            ready
                .look
                .iter()
                .for_each(|(names, x)| put(&mut row, &["look", model, names[k]], (*x).into()));
        }
        put(&mut row, &["where", "amount"], 1.0.into());
        if let Some(grain) = ready.grain {
            put(&mut row, &["grain", "high"], grain.high.into());
            put(&mut row, &["grain", "wide"], grain.wide.into());
            put(
                &mut row,
                &["grain", "along"],
                WAYS[grain.along.map_or(0, |k| k + 1)].into(),
            );
        }
        self.set_rows(OnTop::Finishes, |all| all.push(Value::Map(row)));
    }

    /// Takes a layer or a finish away, with what nodes say of it. False: there is none of that id.
    pub fn take_off(&mut self, list: OnTop, id: &str) -> bool {
        let Some(at) = self.place_on_top(list, id) else {
            return false;
        };
        self.set_rows(list, |all| drop(all.remove(at)));
        let start = format!("{}.{id}.", list.name());
        let fed: Vec<Name> = self
            .feeds()
            .map(|(to, ..)| to.clone())
            .filter(|to| to.starts_with(&start))
            .collect();
        fed.iter().for_each(|to| self.feed(to, None));
        true
    }

    /// Moves one so far up, or down below 0. False: it can't go there.
    pub fn move_on_top(&mut self, list: OnTop, id: &str, by: i64) -> bool {
        let Some(at) = self.place_on_top(list, id) else {
            return false;
        };
        let many = self.all().get(list.name()).and_then(Value::list).map_or(0, <[_]>::len);
        let Some(to) = at.checked_add_signed(by as isize).filter(|to| *to < many) else {
            return false;
        };
        self.set_rows(list, |all| {
            let row = all.remove(at);
            all.insert(to, row);
        });
        true
    }

    fn place_on_top(&self, list: OnTop, id: &str) -> Option<usize> {
        let all = self.all().get(list.name())?.list()?;
        all.iter()
            .position(|row| row.map().and_then(|r| r.text("id")).is_some_and(|i| **i == *id))
    }

    /// The setting of something that lies on it, as `layers.~l1.thickness`, when that is there.
    pub fn setting_on_top(&self, path: &str) -> Option<Setting> {
        let (list, id, name) = parted(path)?;
        self.place_on_top(list, id)?;
        Some(Setting {
            id: path.into(),
            ..template(list, name)?.clone()
        })
    }

    /// The settings of one that lies on it, as [`Material::setting_on_top`] has them.
    pub fn settings_on_top(&self, list: OnTop, id: &str) -> Vec<Setting> {
        let all = &SETTINGS[usize::from(list == OnTop::Finishes)];
        let has_grain = list == OnTop::Finishes
            && self
                .finishes()
                .find(|f| *f.id == *id)
                .is_some_and(|f| f.grain.is_some());
        // what it is made of is no number: it stands in the row's head
        let shown = (all.iter()).filter(|s| *s.id != *"material" && (has_grain || !matches!(&*s.id, "wide" | "along")));
        let path = |s: &Setting| format!("{}.{id}.{}", list.name(), s.id);
        shown.filter_map(|s| self.setting_on_top(&path(s))).collect()
    }

    /// What the file says there, or what counts when it says nothing.
    pub(crate) fn value_on_top(&self, path: &str) -> Option<&Value> {
        let (list, id, name) = parted(path)?;
        let all = self.all().get(list.name())?.list()?;
        let row = all.get(self.place_on_top(list, id)?)?.map()?;
        let groups = inside(list, name, self.model())?;
        let (last, groups) = groups.split_last()?;
        let inner = groups.iter().try_fold(row, |all, group| all.map(group));
        let said = inner.and_then(|all| all.get(last));
        said.or_else(|| {
            // a finish that says nothing of it leaves it as it is below
            let below = (list, name) == (OnTop::Finishes, "roughness");
            let of = ["principled.roughness", "openpbr.specular_roughness"];
            below.then(|| self.setting(of[usize::from(self.model() == crate::MODELS[1])]))?
        })
        .or_else(|| Some(&template(list, name)?.default))
    }

    /// False: the path is none of something that lies on it.
    pub(crate) fn set_on_top(&mut self, path: &str, value: &Value) -> bool {
        let Some((list, id, name)) = parted(path) else {
            return false;
        };
        let model = self.model().to_owned();
        if let (Some(at), Some(groups)) = (self.place_on_top(list, id), inside(list, name, &model)) {
            self.set_rows(list, |all| {
                if let Value::Map(row) = &mut all[at] {
                    put(row, &groups, value.clone());
                }
            });
        }
        true
    }
}

static SETTINGS: LazyLock<[Vec<Setting>; 2]> = LazyLock::new(|| {
    let number = |id: &str, name: &str, help: &str, unit: &str, [max, usual, step]: [f64; 3], default: f64| Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: unit.into(),
        kind: Kind::Number(Range {
            min: 0.0,
            max,
            usual: Some([0.0, usual]),
            step,
            decimals: if unit == "m" { 6 } else { 3 },
            whole: false,
        }),
        default: default.into(),
    };
    let share = |id, name, help| number(id, name, help, "", [1.0, 1.0, 0.01], 1.0);
    [
        vec![
            number(
                "thickness",
                "Thickness",
                "How thick it lies. What is worn off or scratched goes through it only when that is deeper. 0 is none of it",
                "m",
                [1.0, 1e-3, 1e-5],
                1e-4,
            ),
            share(
                "coverage",
                "Coverage",
                "How much of the surface it covers. Not how thick it is: half of it is paint on every other spot, and not half as much paint",
            ),
            Setting {
                kind: Kind::Text,
                default: "".into(),
                ..number(
                    "material",
                    "Material",
                    "What it is made of: another material, by its name or id",
                    "",
                    [1.0; 3],
                    0.0,
                )
            },
        ],
        vec![
            share("amount", "Amount", "How much of the surface has this finish"),
            number(
                "roughness",
                "Roughness",
                "0 is a mirror, 1 is dull",
                "",
                [1.0, 1.0, 0.01],
                0.5,
            ),
            number(
                "high",
                "Mark Height",
                "How high the marks of the tool stand. 0 is none",
                "m",
                [0.1, 1e-4, 1e-6],
                0.0,
            ),
            number(
                "wide",
                "Mark Width",
                "How wide each mark is",
                "m",
                [10.0, 1e-3, 1e-5],
                3e-4,
            ),
            Setting {
                kind: Kind::Choice(WAYS.map(Name::from).into()),
                default: WAYS[0].into(),
                ..number(
                    "along",
                    "Marks Go Along",
                    "The axis of the object that the tool went along. All: it left dots and no lines",
                    "",
                    [1.0; 3],
                    0.0,
                )
            },
        ],
    ]
});

#[test]
fn what_lies_on_a_material_is_set_by_its_path() {
    let mut one = Material::new("Painted", crate::matter("steel").unwrap());
    one.add_layer("~l1", "~m2", 1e-4);
    one.add_layer("~l2", "~m3", 2e-4);
    one.add_finish("~f1", READY_FINISHES.iter().find(|f| f.id == "brushed").unwrap());
    one.set("layers.~l2.coverage", 0.5.into());
    one.set("finishes.~f1.roughness", 0.5.into()); // as usual, and written all the same
    one.set("finishes.~f1.amount", 0.25.into());
    let all: Vec<_> = one
        .layers()
        .map(|l| (l.id, &**l.material, l.thickness, l.coverage))
        .collect();
    assert_eq!(all, [("~l1", "~m2", 1e-4, 1.0), ("~l2", "~m3", 2e-4, 0.5)]);
    let finish = one.finishes().next().unwrap();
    assert_eq!((finish.amount, finish.grain.unwrap().along), (0.25, Some(0)));
    assert_eq!(finish.look("principled").unwrap().get("roughness"), Some(&0.5.into()));
    // in the other model it has numbers of its own
    one.set("look.model", "openpbr".into());
    assert_eq!(one.setting("finishes.~f1.roughness"), Some(&0.22.into()));
    one.feed("layers.~l1.coverage", Some(("~n1", "value")));
    assert!(one.move_on_top(OnTop::Layers, "~l1", 1) && !one.move_on_top(OnTop::Layers, "~l1", 1));
    assert_eq!(one.on_top(OnTop::Layers).last().unwrap().1, "~m2");
    assert!(one.take_off(OnTop::Layers, "~l1") && one.feeds().next().is_none());
    assert!(one.setting_on_top("layers.~l1.coverage").is_none());
}
