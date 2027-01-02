// SPDX-License-Identifier: GPL-3.0-or-later
//! Add a Section: a ring round a part is moved, sized or turned, and the shape flows through it.

use anyhow::{Context, Result, ensure};
use orrastra_field::FlowSection;
use orrastra_nodes::{AddedSection, all_sections, read_sections, write_sections};
use orrastra_scene::{Kind, Name, Range, Setting, Value};

use super::nodes::STEP;
use super::steps::{put_on, shape_of};
use super::{Args, Command, Run, Where, maybe, new, number, one_of, plain, switch, text, three};
use crate::{Edit, State};

/// The type of the step.
const FLOW: &str = "flow";
pub const AXES: [&str; 3] = ["x", "y", "z"];
/// So near to a section, as a part of the whole length, that one is meant.
const SAME: f64 = 1e-3;
/// The smallest a section gets, in times its size.
const LEAST: f64 = 0.01;

pub(super) fn list() -> Vec<Command> {
    let object = || maybe(text("object", "Object", "The active one when left out"));
    let axis = || {
        one_of(
            "axis",
            "Axis",
            "The axis of the shape that the ring goes round",
            &["z", "x", "y"],
        )
    };
    let meters = |id: &str, name: &str, usual: f64, help: &str| Setting {
        unit: "m".into(),
        kind: Kind::Number(Range {
            min: -1e9,
            max: 1e9,
            usual: Some([-1.0, 1.0]),
            step: 0.001,
            decimals: 4,
            whole: false,
        }),
        ..number(id, name, help, usual)
    };
    let times = Setting {
        help: "How many times as large across the axis: the next two axes after it. The third number does nothing"
            .into(),
        default: [1.0; 3].into(),
        ..three("size", "Size", "", 3.0)
    };
    let moved = Setting {
        help: "How far to the side, along the next two axes".into(),
        default: [0.0; 2].into(),
        ..three("moved", "Move", "m", 1.0)
    };
    vec![
        Command {
            keys: &["Ctrl+Alt+R"],
            at: Where::View,
            words: "loft ring loop edge cross profile bulge swell waist taper organic flow insert scale thickness",
            inputs: vec![
                object(),
                axis(),
                meters("at", "Height", 0.0, "Where on the axis, in the space of the shape"),
                Setting {
                    help: "A place on the line that the first section keeps its middle on, in the space of the shape"
                        .into(),
                    ..three("middle", "Middle", "m", 10.0)
                },
                Setting {
                    help: "The lowest and the highest place of the shape on the axis. Both 0 where they aren't known"
                        .into(),
                    default: [0.0; 2].into(),
                    ..three("ends", "", "m", 10.0)
                },
                times,
                meters("slide", "Slide", 0.0, "How far along the axis it goes"),
                moved,
                Setting {
                    unit: "°".into(),
                    ..number("turn", "Turn", "Round the axis", 0.0)
                },
                meters(
                    "reach",
                    "Reach",
                    0.0,
                    "How far to both sides the shape follows. 0: up to the next section or the end",
                ),
                new(),
            ],
            ..plain(
                "add_section",
                "Add a Section",
                ("Object", 4),
                "Move, size or turn a ring round a part, and the shape flows through it, without segments. Near a section that is there already \
                 it changes that one",
                Run::Change(add_section),
            )
        },
        Command {
            at: Where::View,
            inputs: vec![
                object(),
                meters("at", "Height", 0.0, "Where on the axis it is"),
                switch("all", "All", "All sections of the last step"),
            ],
            ..plain(
                "remove_section",
                "Remove a Section",
                ("Object", 4),
                "Take away the section nearest to this height. The shape flows through those that are left",
                Run::Change(remove_section),
            )
        },
    ]
}

/// The sections that the last step of an object has.
#[derive(Clone, Debug)]
pub struct HasSections {
    pub step: Name,
    pub axis: usize,
    /// By height, in the space of the shape.
    pub all: Vec<AddedSection>,
}

/// See [`HasSections`]. None when its last step is another one.
pub fn sections_of(state: &State, object: &Name) -> Option<HasSections> {
    let step = state.scene.objects().get(object)?.node()?.clone();
    let node = state.scene.nodes().get(&step).filter(|n| *n.kind == *FLOW)?;
    let axis = node.setting("axis").and_then(Value::text).unwrap_or("z");
    Some(HasSections {
        axis: AXES.iter().position(|a| *a == axis)?,
        all: read_sections(node.setting("sections").and_then(Value::text).unwrap_or_default()).ok()?,
        step,
    })
}

fn add_section(edit: &mut Edit, args: &Args) -> Result<()> {
    let (object, shape) = shape_of(edit, args)?;
    let axis = AXES.iter().position(|a| *a == args.text("axis")).unwrap_or(2);
    let (at, reach) = (args.number("at"), args.number("reach"));
    let numbers = |name: &str| args.0.get(name).and_then(Value::numbers::<3>);
    let [w, h, _] = numbers("size").unwrap_or([1.0; 3]);
    let moved = args.0.get("moved").and_then(Value::numbers::<2>).unwrap_or_default();
    ensure!(reach >= 0.0, "A reach can't be below 0");
    let has = sections_of(&edit.state, &object).filter(|has| has.axis == axis);
    let step = match &has {
        Some(has) => has.step.clone(),
        None => {
            let [x, y] = edit.place(&shape);
            let node = edit.add_node(FLOW, [x + STEP, y])?;
            put_on(edit, &object, &node, &node)?;
            let mut made = edit.node(&node)?;
            made.set("axis", AXES[axis].into());
            made.set("middle", numbers("middle").unwrap_or_default().into());
            edit.put_node(&node, made);
            node
        }
    };
    let mut all = has.map(|has| has.all).unwrap_or_default();
    let node = edit.node(&step)?;
    let title = edit.state.scene.title(&step);
    ensure!(
        !node.locked("sections"),
        "{title} is locked. Right-click it to unlock it"
    );
    let before = edit
        .state
        .scene
        .wires_in(&step)
        .find(|w| *w.into == *"field")
        .map(|w| w.from.clone());
    let bounds = before.and_then(|b| edit.state.scene.bounds(&b));
    let ends = args
        .0
        .get("ends")
        .and_then(Value::numbers::<2>)
        .filter(|[low, high]| low < high);
    let ends = ends.or(bounds.map(|(low, high)| [low[axis], high[axis]]));
    let [low, high] = ends.unwrap_or([f64::NEG_INFINITY, f64::INFINITY]);
    let long = if high > low && (high - low).is_finite() {
        high - low
    } else {
        1.0
    };
    let at = at.clamp(low, high);
    let near = nearest(&all, at).filter(|i| (all[*i].section.at - at).abs() <= SAME * long);
    let i = near.unwrap_or_else(|| {
        // it begins as the shape is there now
        let section = match all.is_empty() || !(high - low).is_finite() {
            true => FlowSection {
                at,
                moved: [0.0; 2],
                size: [1.0; 2],
                turn: 0.0,
            },
            false => {
                let square = node.setting("ends").and_then(Value::text) == Some("square");
                FlowSection::between(&all_sections(&all, [low, high]), [square; 2], at)
            }
        };
        let reach = f64::MAX;
        all.push(AddedSection { section, reach });
        all.len() - 1
    });
    let of = &mut all[i];
    let section = &mut of.section;
    section.at = (section.at + args.number("slide")).clamp(low, high);
    section.size = [section.size[0] * w, section.size[1] * h].map(|x| x.abs().max(LEAST));
    section.moved = [section.moved[0] + moved[0], section.moved[1] + moved[1]];
    section.turn += args.number("turn").to_radians();
    if reach > 0.0 {
        of.reach = if reach >= long { f64::MAX } else { reach };
    }
    all.sort_by(|a, b| a.section.at.total_cmp(&b.section.at));
    put(edit, &step, &all)
}

fn nearest(all: &[AddedSection], at: f64) -> Option<usize> {
    let far = |i: &usize| (all[*i].section.at - at).abs();
    (0..all.len()).min_by(|a, b| far(a).total_cmp(&far(b)))
}

fn put(edit: &mut Edit, step: &Name, all: &[AddedSection]) -> Result<()> {
    let mut node = edit.node(step)?;
    node.set("sections", Value::Text(write_sections(all).into()));
    edit.put_node(step, node);
    Ok(())
}

fn remove_section(edit: &mut Edit, args: &Args) -> Result<()> {
    let (object, _) = shape_of(edit, args)?;
    let has = sections_of(&edit.state, &object);
    let mut has = has.with_context(|| format!("The last step of {} has no sections", edit.label(&object)))?;
    if args.is("all") {
        has.all.clear();
    } else {
        let i = nearest(&has.all, args.number("at")).context("There is no section left")?;
        has.all.remove(i);
    }
    put(edit, &has.step, &has.all)
}
