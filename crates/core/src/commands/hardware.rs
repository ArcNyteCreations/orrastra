// SPDX-License-Identifier: GPL-3.0-or-later
//! Holes, screws and rivets on a face, one or many of them in one step.

use anyhow::{Result, anyhow, ensure};
use orrastra_field::outline::{LinePoint, along, side};
use orrastra_nodes::Anchor;
use orrastra_scene::{Kind, Map, Matrix, Name, Range, Rotation, Setting, Turn, V3, Value, kind, turned};

use super::nodes::STEP;
use super::steps::put_on;
use super::{Args, Command, PICKED, Run, maybe, new, number, objects, plain, switch, three};
use crate::picks::{Among, Item};
use crate::{Ask, Edit};

/// The type of node.
const KIND: &str = "hardware";

/// What can be said about them anywhere: not where they are.
fn looks() -> Vec<Setting> {
    let own = kind(KIND).expect("it is in the list");
    let place = ["center", "rotation", "on", "stays"];
    let all = own.settings.iter().filter(|s| !place.contains(&&*s.id));
    all.cloned().collect()
}

pub(super) fn list() -> Vec<Command> {
    let on = Setting {
        help: "The face they are in, as app.get_parts() gives it: they go along with it. With none they stay".into(),
        ..kind(KIND).and_then(|k| k.setting("on")).expect("it has one").clone()
    };
    let puts = Command {
        words: "bolt screw rivet nut fastener drill bore counterbore countersink thread kitops insert vent grille louvre panel handle plug hatch",
        inputs: [objects()]
            .into_iter()
            .chain([
                maybe(Setting {
                    help: "In the world. Left out: in the middle of the side that the Z axis of Rotation comes out of".into(),
                    ..three("location", "Location", "m", 10.0)
                }),
                three("rotation", "Rotation", "°", 180.0),
                on,
                super::mirrored::one_side(),
            ])
            .chain([Setting {
                default: true.into(),
                ..switch(
                    "centered",
                    "From the Middle",
                    "Of a vent, a panel or a handle: the location is its middle. Off: it is one corner, and Span goes on from there",
                )
            }])
            .chain(looks().into_iter().map(|mut s| {
                // what is drawn to the left or down
                if let ("span", Kind::Numbers(range)) = (&*s.id, &mut s.kind) {
                    *range = Range { min: -range.max, ..*range };
                }
                s
            }))
            .chain([new()])
            .collect(),
        refuses: PICKED,
        ..plain(
            "put_hardware",
            "Hole, Screw, Vent or Panel...",
            ("Object", 4),
            "Put a hole, or a screw or rivet with its hole, into a face, as large as the standards say; or a vent, a panel or a handle. \
             It stays a step: change its size there, and all of it changes along",
            Run::Change(put),
        )
    };
    let meters = |id, name, help, usual| Setting {
        unit: "m".into(),
        ..number(id, name, help, usual)
    };
    let edges = Command {
        words: "bolt screw rivet spacing border flange ring panel kitops",
        inputs: [
            meters("inset", "Inside by", "How far they lie from the edges", 0.015),
            meters(
                "spacing",
                "Spacing",
                "About how far one is from the next. There is one at each corner, and the others share the way between",
                0.05,
            ),
        ]
        .into_iter()
        .chain([super::face_lines::holes_too()])
        .chain(
            looks()
                .into_iter()
                // a vent or a panel is drawn as large as it is to be, one by one
                .filter(|s| {
                    ![
                        "places", "span", "high", "corner", "slots", "slot", "slant", "held", "bar",
                    ]
                    .contains(&&*s.id)
                })
                .map(|s| match &*s.id {
                    "what" => Setting {
                        kind: Kind::Choice(["hole", "screw", "rivet"].map(Name::from).to_vec()),
                        help: "hole: only the hole. screw and rivet: put in with their hole, and both go by Size"
                            .into(),
                        default: "screw".into(),
                        ..s
                    },
                    _ => s,
                }),
        )
        .collect(),
        refuses: |s| {
            let fits = |p: &Anchor| p.handle.kind != orrastra_field::HandleKind::Point;
            (!s.parts.iter().any(fits)).then_some("Pick a flat face first, or some of its edges")
        },
        ..plain(
            "hardware_along_edges",
            "Screws along Edges...",
            ("Object", 4),
            "Put holes, screws or rivets just inside the edges of a face: round the outside of it when the face is picked, along those \
             edges when edges are. A round edge gets a ring of them. All of them are one step",
            Run::Outside(|desk, state, args| {
                let [inset, spacing] = ["inset", "spacing"].map(|name| args.number(name));
                ensure!(inset > 0.0, "They have to lie inside of the edges");
                ensure!(spacing > 0.0, "The spacing has to be above 0");
                let (tell, args) = (desk.clone(), args.clone());
                super::parts::look(desk, state, &args.clone(), "Screws along Edges", move |among| {
                    let asks: Vec<_> =
                        super::face_lines::along(among, inset, None, args.0.get("holes") == Some(&true.into()))?
                            .into_iter()
                            .map(|(face, lines, plane)| ask(among, face, &lines, plane, spacing, &args))
                            .collect::<Result<_>>()?;
                    asks.into_iter().for_each(|ask| tell.ask(ask));
                    Ok(())
                })
            }),
        )
    };
    vec![puts, edges]
}

fn put(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = args.0.get("on").and_then(Value::list).and_then(<[_]>::first);
    let on = on.map(Anchor::read).transpose()?;
    let object = match on.as_ref().and_then(|a| a.object.clone()) {
        Some(object) => object,
        None => args
            .objects(&edit.state)?
            .first()
            .cloned()
            .ok_or_else(|| anyhow!("Pick the object they go into"))?,
    };
    let Some(shape) = edit.object(&object)?.node().cloned() else {
        anyhow::bail!("{} has no shape", edit.label(&object));
    };
    let turn = turned(args.three("rotation"));
    let mut at = match (args.0.get("location").and_then(Value::numbers), &on) {
        (Some(at), _) => at,
        (None, Some(on)) => edit.world(&object).point(on.at),
        (None, None) => over(edit, &object, &shape, &turn),
    };
    let span: [f64; 2] = args.0.get("span").and_then(Value::numbers).unwrap_or([0.1, 0.07]);
    if args.0.get("centered") == Some(&false.into()) {
        at = Matrix { turn, at }.point([0.5 * span[0], 0.5 * span[1], 0.0]);
    }
    let super::cut::Stands { all, size, side, under } =
        super::cut::stands(edit, &object, at, &turn, on.as_ref(), args.is("one_side"))?;
    let [x, y] = edit.place(&shape);
    let node = edit.add_node(KIND, [x + STEP, y])?;
    let mut one = edit.node(&node)?;
    for setting in looks() {
        let Some(value) = args.0.get(&setting.id) else { continue };
        let value = match &*setting.id {
            // it is as large in the world as its numbers say
            "scale" => (args.number("scale") / size).into(),
            "span" => {
                ensure!(span.iter().all(|x| x.abs() > 1e-6), "It has no size");
                span.map(f64::abs).into()
            }
            "turn" => (side * args.number("turn")).into(),
            "places" if !args.text("places").trim().is_empty() => match (read(args.text("places"))?, side < 0.0) {
                (_, false) => value.clone(),
                (all, true) => written(all.into_iter().map(|[x, y]| [-x, y])),
            },
            _ => value.clone(),
        };
        one.set(&setting.id, value);
    }
    if args.0.get("scale").is_none() {
        one.set("scale", (1.0 / size).into());
    }
    all.iter().for_each(|(name, value)| one.set(name, value.clone()));
    edit.put_node(&node, one);
    put_on(edit, &object, &node, &node)?;
    under.put(edit, &node, &object)?;
    edit.state.nodes = [node].into();
    Ok(())
}

/// When nobody says where: in the middle of the side of the object that looks the way they do.
fn over(edit: &Edit, object: &Name, shape: &Name, turn: &Turn) -> V3 {
    let world = edit.world(object);
    let Some((low, high)) = edit.state.scene.bounds(shape) else {
        return world.at;
    };
    let out = turn.map(|row| row[2]);
    let along = |p: V3| (0..3).map(|k| out[k] * p[k]).sum::<f64>();
    let middle = world.point([0, 1, 2].map(|k| 0.5 * (low[k] + high[k])));
    let corners = (0..8).map(|i| world.point([0, 1, 2].map(|k| if i >> k & 1 == 0 { low[k] } else { high[k] })));
    let far = corners.map(along).fold(f64::MIN, f64::max) - along(middle);
    [0, 1, 2].map(|k| middle[k] + far * out[k])
}

fn read(places: &str) -> Result<Vec<[f64; 2]>> {
    let all = Value::read(places)?;
    let all: Option<Vec<[f64; 2]>> = all.list().unwrap_or_default().iter().map(Value::numbers::<2>).collect();
    all.ok_or_else(|| {
        anyhow!(
            "Places are a list of points on the face, two numbers each: [[x, y], ...]. Where the face is, Location says"
        )
    })
}

pub(super) fn mirrored(places: &str) -> Result<Value> {
    Ok(written(read(places)?.into_iter().map(|[x, y]| [-x, y])))
}

fn written(places: impl Iterator<Item = [f64; 2]>) -> Value {
    let neat = |x: f64| (x * 1e7).round() / 1e7;
    let all: Vec<Value> = places.map(|p| p.map(neat).into()).collect();
    Value::List(all.into()).write_short().as_str().into()
}

fn ask(
    among: &Among,
    face: Item,
    lines: &[Vec<LinePoint>],
    plane: [[f64; 3]; 4],
    spacing: f64,
    args: &Args,
) -> Result<Ask> {
    const MOST: usize = 10_000;
    let mut places = vec![];
    for line in lines {
        spread(line, spacing, MOST, &mut places)?;
    }
    let [at, right, up, out] = plane;
    let on = among.anchor(face);
    let object: Name = on.object.clone().unwrap_or_default();
    let mut all: Map = looks()
        .iter()
        .filter_map(|s| Some((s.id.clone(), args.0.get(&s.id)?.clone())))
        .collect();
    let turn = std::array::from_fn(|i| [right[i], up[i], out[i]]);
    all.set("objects", Value::List([Value::Text(object)].into()));
    all.set("location", at.into());
    all.set("rotation", Rotation::of(&turn).into());
    all.set("places", written(places.into_iter()));
    all.set("on", Value::List([on.write()].into()));
    Ok(Ask {
        id: "put_hardware".into(),
        args: Args(all),
        drag: None,
    })
}

/// Places along a line, one at each corner and the others evenly between. A line that ends where it began is closed.
fn spread(line: &[LinePoint], spacing: f64, most: usize, places: &mut Vec<[f64; 2]>) -> Result<()> {
    let n = line.len() - 1;
    let closed = [line[0][0], line[0][1]] == [line[n][0], line[n][1]];
    let way = |i: usize, t: f64| {
        let (ends, bend) = side(line, i);
        along(ends, bend, t)[1]
    };
    // where it turns by more than this is a corner
    let least = 20f64.to_radians().cos();
    let turns = |i: usize| {
        let before = if i == 0 { n - 1 } else { i - 1 };
        let (a, b) = (way(before, 1.0), way(i % n, 0.0));
        (a[0] * b[0] + a[1] * b[1]) < least * a[0].hypot(a[1]) * b[0].hypot(b[1])
    };
    let corners: Vec<usize> = (0..n)
        .filter(|i| if *i == 0 && !closed { true } else { turns(*i) })
        .collect();
    let first = corners.first().copied().unwrap_or(0);
    let mut runs: Vec<Vec<[f64; 2]>> = vec![];
    for k in 0..n {
        let i = (first + k) % n;
        if k == 0 || corners.contains(&i) {
            runs.push(vec![]);
        }
        let (ends, bend) = side(line, i);
        let parts = if bend == 0.0 { 1 } else { 64 };
        let run = runs.last_mut().expect("there is one");
        run.extend((0..=parts).map(|t| along(ends, bend, f64::from(t) / f64::from(parts))[0]));
    }
    let last = runs.len() - 1;
    for (k, run) in runs.iter().enumerate() {
        let far = |two: &[[f64; 2]]| (two[1][0] - two[0][0]).hypot(two[1][1] - two[0][1]);
        let long: f64 = run.windows(2).map(far).sum();
        let many = (long / spacing).round().max(1.0);
        ensure!(
            places.len() as f64 + many <= most as f64,
            "That would be more than {most}. Make the spacing larger"
        );
        // the end of a run is the beginning of the next
        let many = many as usize;
        let all = if k == last && !closed { many + 1 } else { many };
        for i in 0..all {
            let mut left = long * i as f64 / many as f64;
            let two = run
                .windows(2)
                .find(|two| {
                    let on = left <= far(two) * (1.0 + 1e-9);
                    if !on {
                        left -= far(two);
                    }
                    on
                })
                .unwrap_or(&run[run.len() - 2..]);
            let t = (left / far(two).max(1e-300)).clamp(0.0, 1.0);
            places.push([0, 1].map(|k| two[0][k] + t * (two[1][k] - two[0][k])));
        }
    }
    Ok(())
}
