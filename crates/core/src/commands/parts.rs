// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking many points, edges and faces by a rule. What each rule does is in [`crate::picks`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use orrastra_field::Shape;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Anchor, Data, Want, places};
use orrastra_scene::{Kind, Name, Range, Scene, Setting, Time, Value};

use super::select::exact;
use super::{Args, Command, Run, Unseen, Where, find_object, maybe, number, one_of, plain, switch, text};
use crate::desk::{ByRule, Under};
use crate::picks::{self, Among, Body, Item, Known, Made, Rule};
use crate::python::{Host, data::worked_out};
use crate::{Desk, Edit, PickParts, State};

const NONE: &str = "No points, edges or faces are picked. The Shape tool (Tab) picks them";
const SOME: fn(&State) -> Option<&'static str> = |s| s.parts.is_empty().then_some(NONE);
const ON: fn(&State) -> Option<&'static str> = |s| s.picked.is_empty().then_some("Pick an object first");

pub(super) fn list() -> Vec<Command> {
    let keys = |id: &str| -> &'static [&'static str] {
        match id {
            "parts_grow" => &["Ctrl+Num +", "Ctrl+="],
            "parts_shrink" => &["Ctrl+-"],
            _ => &[],
        }
    };
    let rule = |id, name, line: u8, words, help, inputs: Vec<Setting>, refuses, run: Rule| Command {
        keys: keys(id),
        at: Where::View,
        words,
        inputs,
        refuses,
        long: true,
        unseen: Unseen::Changed,
        ..plain(id, name, ("Select", line + 6), help, Run::Picks(run))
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
    let mut all = vec![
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
    ];
    all.extend([
        rule(
            HIDE_OTHERS,
            "Hide Other Parts",
            5,
            "isolate only invisible",
            "Take all points, edges and faces out of the way that are not picked, and not on what is",
            vec![],
            SOME,
            picks::others,
        ),
        Command {
            words: "invisible isolate only out of the way",
            inputs: vec![maybe(text(
                "parts",
                "Parts",
                "Which, as app.get_parts() gives them; what is picked when left out",
            ))],
            long: true,
            unseen: Unseen::Changed,
            ..plain(
                "hide_parts",
                "Hide Parts",
                ("Select", 11),
                "Take the picked points, edges and faces out of the way: they no longer light up and nothing picks them",
                Run::Change(hide),
            )
        },
        Command {
            words: "reveal unhide visible",
            refuses: |s| {
                let all = hidden_as_written(&s.scene);
                let none = !all.iter().any(|part| Anchor::read(part).is_ok());
                none.then_some("No points, edges or faces are hidden")
            },
            long: true,
            unseen: Unseen::Changed,
            ..plain(
                "show_parts",
                "Show Hidden Parts",
                ("Select", 11),
                "Bring back all points, edges and faces that were hidden, and pick them",
                Run::Change(show),
            )
        },
    ]);
    all
}

/// Its rule finds what is hidden, not what is picked.
pub(crate) const HIDE_OTHERS: &str = "hide_other_parts";

/// Where a scene keeps which parts are hidden.
const HIDDEN: &str = "hidden_parts";

/// The points, edges and faces that were taken out of the way.
pub fn hidden_parts(scene: &Scene) -> Vec<Anchor> {
    read_hidden(&hidden_as_written(scene))
}

/// The same as the scene has it. As long as this is the same list, nothing was hidden or shown.
pub fn hidden_as_written(scene: &Scene) -> Arc<[Value]> {
    match scene.top(HIDDEN) {
        Some(Value::List(all)) => all.clone(),
        _ => Arc::new([]),
    }
}

/// Without what this version doesn't know: that only stays in the file.
pub fn read_hidden(all: &[Value]) -> Vec<Anchor> {
    all.iter().filter_map(|part| Anchor::read(part).ok()).collect()
}

/// Has them go by other names.
pub(super) fn change_hidden(edit: &mut Edit, new: impl Fn(&Value) -> Option<Value>) {
    let all = hidden_as_written(&edit.state.scene);
    if all.iter().any(|part| new(part).is_some()) {
        let all = all.iter().map(|part| new(part).unwrap_or_else(|| part.clone()));
        let all = Value::List(all.collect());
        edit.scene().set_top(HIDDEN, all);
    }
}

fn hide(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut all = hidden_as_written(&edit.state.scene).to_vec();
    let new: Vec<Anchor> = match args.0.get("parts").and_then(Value::list) {
        Some(given) => given.iter().map(Anchor::read).collect::<Result<_>>()?,
        None => edit.state.parts.to_vec(),
    };
    if new.is_empty() {
        let given = args.0.get("parts").is_some_and(|p| *p != Value::Null);
        bail!(if given { "There is nothing else to hide" } else { NONE });
    }
    let many = new.len();
    let gone: HashSet<_> = new.iter().map(exact).collect();
    let stay = edit.state.parts.iter().filter(|p| !gone.contains(&exact(p)));
    let stay: Arc<[Anchor]> = stay.cloned().collect();
    all.extend(new.iter().map(Anchor::write));
    edit.bytes += 300 * all.len();
    edit.scene().set_top(HIDDEN, Value::List(all.into()));
    edit.state.parts = stay;
    edit.say(match many {
        1 => "One part is hidden. Show Hidden Parts brings it back".into(),
        _ => format!("{many} parts are hidden. Show Hidden Parts brings them back"),
    });
    Ok(())
}

fn show(edit: &mut Edit, _: &Args) -> Result<()> {
    let written = hidden_as_written(&edit.state.scene);
    let all = read_hidden(&written);
    let unknown: Vec<Value> = written.iter().filter(|p| Anchor::read(p).is_err()).cloned().collect();
    match unknown.is_empty() {
        true => _ = edit.scene().take_top(HIDDEN),
        false => edit.scene().set_top(HIDDEN, Value::List(unknown.into())),
    }
    let there = |p: &Anchor| {
        p.object
            .as_ref()
            .is_some_and(|o| edit.state.scene.objects().get(o).is_some())
    };
    let all: Vec<Anchor> = all.into_iter().filter(there).collect();
    let mut on = edit.state.picked.to_vec();
    for object in all.iter().filter_map(|p| p.object.as_ref()) {
        if !on.contains(object) {
            on.push(object.clone());
        }
    }
    edit.pick(on);
    edit.state.parts = all.into();
    Ok(())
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
    hidden: &[Anchor],
    rule: Rule,
    args: &Args,
    known: impl FnMut(&Arc<Shape>) -> Result<Arc<Known>>,
) -> Result<(Vec<Anchor>, Option<String>)> {
    let among = among(all, parts, hidden, known)?;
    let Made { parts, note } = rule(&among, args)?;
    let how = Some(args.text("how")).filter(|how| !how.is_empty()).unwrap_or("new");
    let parts: Vec<Item> = super::select::picked(&among.picked, &parts, how, |i| i);
    let shown = parts.into_iter().filter(|i| among.shows(i));
    Ok((shown.map(|i| among.anchor(i)).collect(), note))
}

/// All points, edges and faces of these, and which of them are picked.
fn among(
    all: Vec<Bare>,
    parts: &[Anchor],
    hidden: &[Anchor],
    mut known: impl FnMut(&Arc<Shape>) -> Result<Arc<Known>>,
) -> Result<Among> {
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
    Ok(Among::new(bodies, parts, hidden))
}

/// Parts as an input of a command.
pub(crate) fn these(parts: &[Anchor]) -> Args {
    let list = Value::List(parts.iter().map(Anchor::write).collect());
    [("parts".into(), list)].into_iter().collect()
}

/// The solids that are picked as the view has them, and where they stand.
pub(super) fn shapes(desk: &Desk, state: &State) -> Result<Vec<(Name, Arc<Shape>, orrastra_scene::Matrix)>> {
    let all = in_view(desk, state, &Args::default())?;
    Ok(all.into_iter().map(|b| (b.object, b.shape, b.place)).collect())
}

/// The shapes a rule looks at, as the view has them.
fn in_view(desk: &Desk, state: &State, args: &Args) -> Result<Vec<Bare>> {
    let results = desk.engine().results("view");
    bare(state, args, desk.time(&state.scene), |node, label| {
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
    })
}

/// Whether the view has the shapes of this very scene, and not still those of before the last change. A step that stays last, as a mirror
/// does, has the same name before and after.
fn is_shown(desk: &Desk, state: &State, time: Time) -> bool {
    let results = desk.engine().results("view");
    if results.version == 0 || results.done && results.scene.stamp() == state.scene.stamp() {
        return true; // nothing better comes
    }
    picked_nodes(state).all(|node| {
        let want = Want {
            node: node.clone(),
            facts: false,
        };
        let known = results
            .all
            .get(&want)
            .is_some_and(|known| !known.old && known.data.is_some());
        let key = |scene: &Scene| desk.engine().key(scene, time, &node);
        known && key(&results.scene) == key(&state.scene)
    })
}

/// The nodes that the picked objects are made by.
fn picked_nodes(state: &State) -> impl Iterator<Item = Name> + '_ {
    let node = |object: &Name| state.scene.objects().get(object).and_then(|o| o.node().cloned());
    state.picked.iter().filter_map(node)
}

/// Whether what is picked was changed or taken back since, so that the view never gets to the shapes of this state.
fn is_past(desk: &Desk, state: &State, time: Time) -> bool {
    let now = desk.now();
    let key = |scene: &Scene, node: &Name| desk.engine().key(scene, time, node);
    !desk.behind() && picked_nodes(state).any(|node| key(&now.scene, &node) != key(&state.scene, &node))
}

/// How long it waits for shapes that are still being worked out.
const PATIENCE: Duration = Duration::from_secs(20);

/// Looks at the faces that are picked, in a job, as soon as the view has the shapes of this state.
pub(super) fn look(
    desk: &Desk,
    state: &State,
    args: &Args,
    name: &'static str,
    does: impl FnOnce(&Among) -> Result<()> + Send + 'static,
) -> Result<()> {
    look_from(desk, state.clone(), args.clone(), name, Instant::now(), does);
    Ok(())
}

fn look_from<F>(desk: &Desk, state: State, args: Args, name: &'static str, began: Instant, does: F)
where
    F: FnOnce(&Among) -> Result<()> + Send + 'static,
{
    let (here, tell, time) = (desk.clone(), desk.clone(), desk.time(&state.scene));
    desk.jobs().start(
        "",
        name,
        Urgency::Hand,
        move |job| {
            if !is_shown(&here, &state, time) {
                if is_past(&here, &state, time) {
                    bail!("The part was changed before {name} could look at it. Do it again");
                }
                if began.elapsed() > PATIENCE {
                    bail!("The part isn't worked out yet. Try {name} again in a moment");
                }
                std::thread::sleep(Duration::from_millis(3));
                return Ok(Some((state, args, does))); // the worker may be needed for those shapes
            }
            let all = in_view(&here, &state, &args)?;
            let (nets, hidden) = (here.nets(), hidden_parts(&state.scene));
            does(&among(all, &state.parts, &hidden, |shape| nets.of(shape, job))?)?;
            Ok(None)
        },
        move |done| match done {
            Ok(None) => {}
            Ok(Some((state, args, does))) => look_from(&tell, state, args, name, began, does),
            Err(why) => tell.tell(&format!("{why:#}"), true),
        },
    );
}

/// Has a rule worked out beside the window. `began`: what was picked when the rule was first asked.
pub(crate) fn start(
    desk: &Desk,
    state: &Arc<State>,
    command: &'static Command,
    args: Args,
    began: Arc<[Anchor]>,
    under: Under,
) -> Result<()> {
    let Run::Picks(rule) = command.run else {
        bail!("{} picks nothing by a rule", command.name)
    };
    let all = in_view(desk, state, &args)?;
    let hidden = hidden_parts(&state.scene);
    let (to, tell, from) = (desk.clone(), desk.clone(), state.clone());
    let nets = desk.nets().clone();
    desk.jobs().start(
        "", // one after the other: the next goes on from what this one finds
        command.name,
        Urgency::Hand,
        move |job| {
            let (parts, note) = work_out(all, &began, &hidden, rule, &args, |shape| nets.of(shape, job))?;
            // the objects stay picked, as a rule goes over several of them
            let mut what = PickParts::new(parts.into(), "new", true, from);
            (what.note, what.rule) = (
                note,
                Some(ByRule {
                    command,
                    args,
                    began,
                    number: under.1,
                }),
            );
            to.pick(what);
            drop(under);
            Ok(())
        },
        move |done| match done {
            Ok(()) => {}
            Err(why) => tell.tell(&format!("{why:#}"), true),
        },
    );
    Ok(())
}

/// The same for a script, which waits for it.
pub(crate) fn now(
    desk: &Desk,
    state: &State,
    command: &'static Command,
    args: &Args,
    host: &Host,
) -> Result<(Args, Option<String>)> {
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
    let (parts, note) = work_out(all, &state.parts, &hidden_parts(&state.scene), rule, args, |shape| {
        nets.now(shape, || host.stopped())
    })?;
    let mut args = these(&parts);
    if command.id != HIDE_OTHERS {
        args.0.set("stay", true.into()); // a rule goes over several objects
    }
    Ok((args, note))
}
