// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking many points, edges and faces by a rule. What each rule does is in [`crate::picks`].

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, bail};
use orrastra_field::Shape;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Anchor, Data, Want, places};
use orrastra_scene::{Kind, Map, Name, Range, Scene, Setting, Time, Value};

use super::{Args, Command, Run, Unseen, find_object, maybe, number, one_of, plain, switch, text};
use crate::picks::{self, Among, Body, Item, Known, Made, Rule};
use crate::python::{Host, data::worked_out};
use crate::{Ask, Desk, State};

const SOME: fn(&State) -> Option<&'static str> = |s| {
    s.parts
        .is_empty()
        .then_some("No points, edges or faces are picked. The Shape tool (Tab) picks them")
};
const ON: fn(&State) -> Option<&'static str> = |s| s.picked.is_empty().then_some("Pick an object first");

pub(super) fn list() -> Vec<Command> {
    let rule = |id, name, line, words, help, inputs: Vec<Setting>, refuses, run: Rule| Command {
        words,
        inputs,
        refuses,
        long: true,
        unseen: Unseen::Changed,
        ..plain(id, name, ("Select Parts", line), help, Run::Picks(run))
    };
    let share = |id: &str, name: &str, unit: &str, help: &str, most: f64, usual: f64| Setting {
        unit: unit.into(),
        kind: Kind::Number(Range {
            min: 0.0,
            max: most,
            usual: None,
            step: 1.0,
            decimals: 1,
            whole: false,
        }),
        default: usual.into(),
        ..text(id, name, help)
    };
    let whole = |id: &str, name: &str, help: &str, least: f64, usual: i64| Setting {
        kind: Kind::Number(Range {
            min: least,
            max: 1e6,
            usual: None,
            step: 1.0,
            decimals: 0,
            whole: true,
        }),
        default: Value::Int(usual),
        ..text(id, name, help)
    };
    let angle = |usual| share("angle", "Angle", "°", "No more than this between them", 180.0, usual);
    let size = |usual: f64, help| Setting {
        kind: Kind::Number(Range {
            min: 0.0,
            max: 1e6,
            usual: Some([0.0, 0.1]),
            step: 0.001,
            decimals: 4,
            whole: false,
        }),
        ..share("size", "Size", "m", help, 1e6, usual)
    };
    let axis = || {
        one_of(
            "axis",
            "Axis",
            "Across which plane through the object's origin",
            &["X", "Y", "Z"],
        )
    };
    let kind = || {
        one_of(
            "kind",
            "Kind",
            "Points, edges or faces. Same: as what is picked now, or faces",
            &["SAME", "POINT", "EDGE", "FACE"],
        )
    };
    let part = || {
        maybe(text(
            "part",
            "Part",
            "Where it begins, as app.get_parts() gives it; the active one when left out",
        ))
    };
    let how = || {
        let help = "New: only these. More: these too. Less: without these";
        one_of("how", "How", help, &["new", "more", "less"])
    };
    vec![
        rule(
            "parts_all",
            "All Parts",
            0,
            "everything vertices edges faces",
            "Pick every point, edge or face of the objects that are picked",
            vec![kind()],
            ON,
            picks::all,
        ),
        rule(
            "parts_invert",
            "Invert Parts",
            0,
            "inverse opposite others",
            "Pick the points, edges or faces that are not picked, and leave out those that are",
            vec![kind()],
            ON,
            picks::invert,
        ),
        rule(
            "parts_convert",
            "Turn into Points, Edges, Faces",
            0,
            "convert mode expand contract",
            "Pick the edges of the picked faces, the faces between the picked edges, and so on",
            vec![kind()],
            SOME,
            picks::convert,
        ),
        rule(
            "parts_loop",
            "Loop",
            1,
            "edge loop boundary border rim seam around",
            "Pick the edges in a row with this one, or the edges around the picked faces",
            vec![
                one_of(
                    "way",
                    "Way",
                    "Seam: all around where two solids meet. Face: around the face beside it. Smooth: on as long as it hardly \
                     turns. Automatic: the seam between two solids, around the face of one",
                    &["AUTOMATIC", "SEAM", "FACE", "SMOOTH"],
                ),
                angle(30.0),
                part(),
                maybe(text(
                    "side",
                    "Side",
                    "Which of its two faces it goes around, as app.get_parts() gives it",
                )),
                how(),
            ],
            ON,
            picks::edge_loop,
        ),
        rule(
            "parts_ring",
            "Ring",
            1,
            "edge ring parallel across",
            "Pick the edges across from this one, from face to face, as long as they have four sides",
            vec![part(), how()],
            ON,
            picks::ring,
        ),
        rule(
            "parts_linked",
            "Linked Parts",
            1,
            "connected island flat coplanar shell step feature",
            "Pick all that belongs together with this",
            vec![
                one_of(
                    "by",
                    "By",
                    "Flat: on from face to face as long as it bends no more than the angle. Step: all that the same step made. \
                     Piece: all that hangs together",
                    &["FLAT", "STEP", "PIECE"],
                ),
                angle(1.0),
                part(),
                how(),
            ],
            ON,
            picks::linked,
        ),
        rule(
            "parts_path",
            "Shortest Path",
            1,
            "way between route",
            "Pick the shortest way between the last two that are picked",
            vec![
                switch(
                    "steps",
                    "Fewest Steps",
                    "Goes by how many it passes, not by how far it is",
                ),
                switch("fill", "Fill Between", "All that lies between them"),
                whole("every", "Every", "Only every second or third of them, or so", 1.0, 1),
                part(),
                how(),
            ],
            SOME,
            picks::path,
        ),
        rule(
            "parts_grow",
            "Grow",
            2,
            "more expand",
            "Pick what is right beside the picked parts too",
            vec![],
            SOME,
            picks::grow,
        ),
        rule(
            "parts_shrink",
            "Shrink",
            2,
            "less contract",
            "Leave out the picked parts at the border",
            vec![],
            SOME,
            picks::shrink,
        ),
        rule(
            "parts_similar",
            "Similar Parts",
            3,
            "same like radius length area direction normal",
            "Pick all points, edges or faces that are like those that are picked, on all picked objects",
            vec![
                one_of(
                    "by",
                    "By",
                    "What has to be alike. Automatic: the radius of what is round, else the length or the area, and the step of points. \
                     Step: made by the same one. Sort: by a step of the same sort. Sides: how many edges it has",
                    &[
                        "AUTOMATIC",
                        "RADIUS",
                        "LENGTH",
                        "AREA",
                        "DIRECTION",
                        "ANGLE",
                        "SIDES",
                        "STEP",
                        "SORT",
                    ],
                ),
                share("within", "Within", "%", "How far it may be off", 1000.0, 0.1),
                angle(1.0),
                part(),
                how(),
            ],
            ON,
            picks::similar,
        ),
        rule(
            "parts_by_trait",
            "Parts by Trait...",
            3,
            "sharp concave convex thin sliver loose hidden inside pole ngon side",
            "Pick all sharp edges, thin walls, slivers, loose pieces and more",
            vec![
                one_of(
                    "has",
                    "Has",
                    "Sharp: edges that bend at least by the angle. Inner edge: its faces look at each other. Round: faces that are not \
                     flat. Sides: faces with so many edges. Poles: points with so many edges. Short: edges up to the size. Thin wall: \
                     faces with no more material than the size behind them. Sliver: faces no wider than the size. Loose: pieces apart \
                     from the biggest one. Hollow: the walls of rooms with no way out. Half: what lies on one side of the origin",
                    &[
                        "SHARP",
                        "INNER_EDGE",
                        "OUTER_EDGE",
                        "ROUND",
                        "SIDES",
                        "POLES",
                        "SHORT",
                        "THIN_WALL",
                        "SLIVER",
                        "LOOSE",
                        "HOLLOW",
                        "HALF",
                    ],
                ),
                share("angle", "Angle", "°", "For Sharp: at least this", 180.0, 30.0),
                whole("number", "Number", "For Sides and Poles: how many edges", 0.0, 4),
                size(
                    0.002,
                    "For Short, Thin Wall and Sliver: no more than this. For Half: this near counts as the middle",
                ),
                axis(),
                one_of(
                    "side",
                    "Side",
                    "For Half: which side of the origin",
                    &["PLUS", "MINUS", "MIDDLE"],
                ),
                kind(),
                how(),
            ],
            ON,
            picks::by_trait,
        ),
        rule(
            "parts_every",
            "Every Second",
            4,
            "checker deselect nth alternate",
            "Keep some of the picked parts and leave out the next, in turn, from the active one on",
            vec![
                whole("keep", "Keep", "So many stay", 1.0, 1),
                whole("skip", "Leave Out", "Then so many go", 1.0, 1),
                number("offset", "Offset", "Begins so many later", 0.0),
            ],
            SOME,
            picks::every,
        ),
        rule(
            "parts_mirrored",
            "Mirrored Parts",
            4,
            "symmetry opposite partner other side",
            "Pick what lies on the other side of the origin from the picked parts",
            vec![
                axis(),
                size(0.0005, "No farther than this from where it should be"),
                switch("both", "Both Sides", "What was picked stays picked"),
            ],
            SOME,
            picks::mirrored,
        ),
        rule(
            "parts_random",
            "Random Parts",
            4,
            "chance percent",
            "Pick some by chance: of the picked parts, or of all when none are",
            vec![
                share("percent", "Share", "%", "About so many of them", 100.0, 50.0),
                whole("seed", "Seed", "Another number gives others", 0.0, 0),
                kind(),
            ],
            ON,
            picks::random,
        ),
    ]
}

/// A shape to pick on, before its parts are known.
struct Bare {
    object: Name,
    shape: Arc<Shape>,
    place: orrastra_scene::Matrix,
    label: Name,
    sorts: HashMap<Name, Name>,
}

/// The shapes a rule looks at: of what is picked, and of what it is given.
fn bare(
    state: &State,
    args: &Args,
    time: Time,
    mut data: impl FnMut(&Name, &Name) -> Result<Option<Data>>,
) -> Result<Vec<Bare>> {
    let scene: &Scene = &state.scene;
    let mut ids: Vec<Name> = state.picked.to_vec();
    if let Some(part) = args.0.get("part").filter(|p| **p != Value::Null)
        && let Some(object) = Anchor::read(part)?.object
    {
        let object = find_object(state, &object)?;
        if !ids.contains(&object) {
            ids.push(object);
        }
    }
    let mut places = places(scene, time);
    let mut all = vec![];
    for object in ids {
        let label = scene.label(&object).clone();
        let Some(node) = scene.objects().get(&object).and_then(|o| o.node().cloned()) else {
            continue;
        };
        let Some(Data::Field(shape)) = data(&node, &label)? else {
            continue;
        };
        let steps = scene.steps(&node, 100_000);
        let sort = |id: Name| Some((id.clone(), scene.kind(scene.nodes().get(&id)?)?.name.clone()));
        all.push(Bare {
            shape,
            place: places.world(&object).unwrap_or(orrastra_scene::Matrix::moved([0.0; 3])),
            label,
            sorts: steps.into_iter().filter_map(sort).collect(),
            object,
        });
    }
    if all.is_empty() {
        bail!("Nothing that is picked has points, edges and faces to pick. Only solids have them so far");
    }
    Ok(all)
}

/// Does a rule, and says what is picked then.
fn work_out(
    all: Vec<Bare>,
    parts: &[Anchor],
    rule: Rule,
    args: &Args,
    mut known: impl FnMut(&Arc<Shape>) -> Result<Arc<Known>>,
) -> Result<(Vec<Anchor>, Option<String>)> {
    let body = |b: Bare| {
        Ok(Body {
            known: known(&b.shape)?,
            object: b.object,
            label: b.label,
            place: b.place,
            sorts: b.sorts,
        })
    };
    let bodies = all.into_iter().map(body).collect::<Result<Vec<_>>>()?;
    if let Some(partly) = bodies.iter().find(|b| b.known.net.partly) {
        bail!("{} has too many solids to go through all its parts", partly.label);
    }
    let among = Among::new(bodies, parts);
    let Made { parts, note } = rule(&among, args)?;
    let how = Some(args.text("how")).filter(|how| !how.is_empty()).unwrap_or("new");
    let parts: Vec<Item> = super::select::picked(&among.picked, &parts, how, |i| i);
    Ok((parts.into_iter().map(|i| among.anchor(i)).collect(), note))
}

/// What picks it: a command of its own, which knows the rule, so that its settings can be changed afterwards.
fn picks_it(command: &Command, args: &Args, began: &[Anchor], (parts, note): (Vec<Anchor>, Option<String>)) -> Args {
    let list = |all: &[Anchor]| Value::List(all.iter().map(Anchor::write).collect());
    let mut rule = Map::default();
    rule.set("id", command.id.into());
    rule.set("inputs", Value::Map(args.0.clone()));
    rule.set("began", list(began));
    rule.set("note", note.map_or(Value::Null, |n| n.as_str().into()));
    let given = [("parts", list(&parts)), ("rule", Value::Map(rule))];
    given.into_iter().map(|(name, value)| (name.into(), value)).collect()
}

/// Has a rule worked out beside the window. `began`: what was picked when the rule was first asked.
pub(crate) fn start(
    desk: &Desk,
    state: &State,
    command: &'static Command,
    args: Args,
    began: Arc<[Anchor]>,
) -> Result<()> {
    let Run::Picks(rule) = command.run else {
        bail!("{} picks nothing by a rule", command.name)
    };
    let results = desk.engine().results("view");
    let all = bare(state, &args, desk.time(&state.scene), |node, label| {
        let want = Want {
            node: node.clone(),
            facts: false,
        };
        let known = results.all.get(&want).filter(|known| !known.old);
        let Some(data) = known.and_then(|known| known.data.clone()) else {
            let why = results.wrong.get(node).map(|why| why.to_string());
            bail!(why.unwrap_or_else(|| format!("{label} isn't worked out yet. Show it, and try again in a moment")));
        };
        Ok(data.first().cloned())
    })?;
    let to = desk.clone();
    let nets = desk.nets().clone();
    desk.jobs().start(
        "pick by a rule",
        command.name,
        Urgency::Hand,
        move |job| {
            let made = work_out(all, &began, rule, &args, |shape| nets.of(shape, job))?;
            Ok(picks_it(command, &args, &began, made))
        },
        move |made: Result<Args>| match made {
            Ok(args) => to.ask(Ask {
                id: "select_parts".into(),
                args: args,
                drag: None,
            }),
            Err(why) => to.tell(&format!("{why:#}"), true),
        },
    );
    Ok(())
}

/// The same for a script, which waits for it.
pub(crate) fn now(desk: &Desk, state: &State, command: &'static Command, args: &Args, host: &Host) -> Result<Args> {
    let Run::Picks(rule) = command.run else {
        bail!("{} picks nothing by a rule", command.name)
    };
    let first = Time::first(&state.scene);
    let time = Time {
        frame: args.frame().unwrap_or(first.frame),
        ..first
    };
    let all = bare(state, args, time, |node, label| {
        let want = Want {
            node: node.clone(),
            facts: false,
        };
        worked_out(desk, &state.scene, time, want, label, host).map(Some)
    })?;
    let nets = desk.nets();
    let made = work_out(all, &state.parts, rule, args, |shape| {
        nets.now(shape, || host.stopped())
    })?;
    Ok(picks_it(command, args, &state.parts, made))
}

/// The rule in what [`picks_it`] made.
pub(crate) fn rule_of(args: &Args) -> Option<(&'static Command, Args, Arc<[Anchor]>)> {
    let rule = args.0.get("rule")?.map()?;
    let command = super::command(rule.text("id")?)?;
    let began = rule.get("began")?.list()?.iter().map(|p| Anchor::read(p).ok());
    Some((
        command,
        Args(rule.get("inputs")?.map()?.clone()),
        began.collect::<Option<_>>()?,
    ))
}

/// What a rule wants to be said.
pub(super) fn note_of(args: &Args) -> Option<String> {
    Some(args.0.get("rule")?.map()?.text("note")?.to_string())
}
