// SPDX-License-Identifier: GPL-3.0-or-later
//! Objects that go straight one way until they rest on something. Where that is follows from the shapes, so a job works it out
//! ([`Falling`]), and a command of its own then puts the objects there. Objects in line ([`super::lines`]) go the same way.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::Time;
use orrastra_scene::{Matrix, Name, Rotation, STILL, Scene, Setting, V3, Value, minus, turned};

use super::lines;
use super::places::{say_held, tops, turn_and_shift};
use super::{Args, Command, PICKED, Run, Where, maybe, objects, one_of, plain, switch, text, three};
use crate::desk::Message;
use crate::{Desk, Edit, State};

/// What is to be worked out: where these come to rest.
pub struct Falling {
    pub scene: Scene,
    pub time: Time,
    /// What each goes as one with: it, and all that hangs on it.
    pub groups: Vec<Vec<Name>>,
    /// The inputs of the command `drop_objects`.
    pub args: Args,
    pub given_up: Arc<GivenUp>,
}

/// Whether nobody waits for it any more.
pub type GivenUp = dyn Fn() -> bool + Send + Sync;

/// Works out by the finished shapes where things land and where they end.
pub trait FinishedShapes: Send + Sync {
    /// By what each of the groups is moved, in the world. None: there is nothing to rest on.
    fn rests(&self, desk: &Desk, falling: &Falling) -> Result<Vec<Option<Matrix>>>;

    /// How far each of the groups reaches along each of these ways, one group after the other: the most that any spot of it has along the
    /// way, seen from the middle of the world. What has no shape reaches to its origin.
    fn ends(&self, desk: &Desk, falling: &Falling, ways: &[V3]) -> Result<Vec<f64>>;
}

const TOWARD: [&str; 4] = ["DOWN", "PLANE", "VIEW", "NEAREST"];

pub(super) fn list() -> Vec<Command> {
    let eye = || {
        let help = |text: &str| format!("{text}, for VIEW. From the menu it is the view you are in");
        vec![
            maybe(Setting {
                help: help("Where one looks from").into(),
                ..three("seen_from", "Seen From", "m", 10.0)
            }),
            maybe(Setting {
                help: help("Which way a view without perspective looks").into(),
                ..three("seen_along", "Seen Along", "", 1.0)
            }),
        ]
    };
    let options = || {
        vec![
            switch(
                "together",
                "Together",
                "Keep the objects as they are beside each other: they go as one",
            ),
            switch(
                "align",
                "Align to Surface",
                "Turn each so that its own Z stands square on what it lands on",
            ),
        ]
    };
    let drop = |id, name, keys, help, more: Vec<Setting>| Command {
        words: "fall snap ground surface rest land gravity down face project",
        keys,
        at: Where::View,
        inputs: [vec![objects()], options(), more].concat(),
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Snap", 7), help, Run::Outside(|_, _, _| Ok(())))
    };
    vec![
        drop(
            "drop_onto_below",
            "Drop onto What Is Below",
            &["End"],
            "Each picked object goes straight down until its shape rests on what is under it, or on the floor",
            vec![],
        ),
        drop(
            "drop_to_floor",
            "Drop to the Floor",
            &["Ctrl+End"],
            "Each picked object goes straight down or up until its lowest spot is on the floor, through all that is between",
            vec![],
        ),
        drop(
            "drop_onto_behind",
            "Drop onto What Is Behind",
            &["Shift+End"],
            "Each picked object goes away from your eye until its shape rests on what is behind it",
            eye(),
        ),
        drop(
            "drop_objects",
            "Drop...",
            &[],
            "The picked objects go one way until they rest on something, as you set it here",
            [
                vec![
                    one_of(
                        "toward",
                        "Toward",
                        "Straight down, square to the work plane, away from your eye, or each to the surface nearest to its origin",
                        &TOWARD,
                    ),
                    switch("only_floor", "Only the Floor", "Go through all other objects, to the floor or the work plane"),
                ],
                eye(),
            ]
            .concat(),
        ),
        Command {
            menu: None,
            inputs: vec![
                objects(),
                text("moves", "Moves", "How far each goes: a list with three numbers for each object, in meters"),
                maybe(text(
                    "turns",
                    "Turns",
                    "Before that each turns about its own origin: a list with degrees about X, Y and Z of the world for each",
                )),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "put_down",
                "Drop",
                ("", 0),
                "Moves each object by its own way, as a drop worked it out",
                Run::Change(put_down),
            )
        },
    ]
}

/// The commands that need [`FinishedShapes`]: the drops, and those that put things in line.
pub(crate) fn drops(id: &str) -> bool {
    let drops = ["drop_onto_below", "drop_to_floor", "drop_onto_behind", "drop_objects"];
    drops.contains(&id) || lines::has(id)
}

/// An object and all that hangs on it.
pub(super) fn family(scene: &Scene, top: &Name) -> Vec<Name> {
    let mut group = vec![top.clone()];
    let mut i = 0;
    while i < group.len() {
        let children: Vec<Name> = scene.children(&group[i]).cloned().collect();
        group.extend(children);
        i += 1;
    }
    group
}

/// The same with the inputs of `drop_objects`.
fn whole(id: &str, mut args: Args) -> Args {
    let (toward, only_floor) = match id {
        "drop_onto_below" => ("DOWN", false),
        "drop_to_floor" => ("DOWN", true),
        "drop_onto_behind" => ("VIEW", false),
        _ => return args,
    };
    args.0.set("toward", toward.into());
    args.0.set("only_floor", only_floor.into());
    args
}

/// Works out where they come to rest, which takes a while, and gives the inputs of `put_down`, and what there is to say. None when nothing
/// has to be done.
pub(crate) fn work_out(
    desk: &Desk,
    state: &State,
    id: &str,
    args: Args,
    given_up: Arc<GivenUp>,
) -> Result<(Option<Args>, Option<String>)> {
    let args = whole(id, args).by_id(state)?;
    let scene = &state.scene;
    let time = args.frame().map_or_else(
        || desk.time(scene),
        |frame| Time {
            frame,
            ..Time::first(scene)
        },
    );
    if lines::has(id) {
        let moves = lines::work_out(desk, state, id, &args, time, given_up)?;
        let moves = moves.into_iter().filter(|(_, by)| *by != [0.0; 3]);
        let args = moved(moves.map(|(id, by)| (id, by, [0.0; 3])), time);
        let said = args.is_none().then(|| "They stand like that already".into());
        return Ok((args, said));
    }
    let all = tops(scene, args.objects(state)?);
    ensure!(!all.is_empty(), "Nothing is picked");
    let together = args.is("together") && all.len() > 1;
    let groups = match together {
        true => vec![all.iter().flat_map(|id| family(scene, id)).collect()],
        false => all.iter().map(|id| family(scene, id)).collect(),
    };
    let falling = Falling {
        scene: scene.clone(),
        time,
        groups,
        args,
        given_up,
    };
    let rests = desk.finished()?.rests(desk, &falling)?;
    let mut places = orrastra_nodes::places(scene, time);
    let mut moves = vec![];
    let mut lost = 0;
    for (i, id) in all.iter().enumerate() {
        let Some(rest) = rests.get(if together { 0 } else { i }).copied().flatten() else {
            lost += 1;
            continue;
        };
        if rest == Matrix::NONE {
            continue;
        }
        let at = places.frame(id).map_or([0.0; 3], |f| f.at);
        let by = if rest.turn == STILL {
            rest.at
        } else {
            minus(rest.point(at), at)
        };
        let turn = if rest.turn == STILL {
            [0.0; 3]
        } else {
            Rotation::of(&rest.turn)
        };
        moves.push((id.clone(), by, turn));
    }
    let said = match (lost, all.len()) {
        (0, _) if moves.is_empty() => Some("It rests there already".into()),
        (0, _) => None,
        (_, 1) => Some("There is nothing it could land on".into()),
        (lost, all) if lost == all => Some("There is nothing they could land on".into()),
        (1, _) => Some("One object has nothing to land on, so it stayed".into()),
        (lost, _) => Some(format!("{lost} objects have nothing to land on, so they stayed")),
    };
    Ok((moved(moves, time), said))
}

/// The inputs of `put_down` for objects that go so far, and turn by so much before. None when there are none.
fn moved(all: impl IntoIterator<Item = (Name, V3, V3)>, time: Time) -> Option<Args> {
    let (mut ids, mut moves, mut turns) = (vec![], vec![], vec![]);
    for (id, by, turn) in all {
        ids.push(Value::Text(id));
        moves.push(by.into());
        turns.push(turn.into());
    }
    let list = |all: Vec<Value>| Value::List(all.into());
    (!ids.is_empty()).then(|| {
        let found = [
            ("objects", list(ids)),
            ("moves", list(moves)),
            ("turns", list(turns)),
            // where they were looked at, for those that are elsewhere at another frame
            ("frame", time.frame.into()),
        ];
        found.map(|(name, value)| (name.into(), value)).into_iter().collect()
    })
}

/// A drop whose end is being worked out.
#[derive(Clone)]
pub(crate) struct Underway {
    pub command: &'static Command,
    pub inputs: Args,
    /// The version of the scene it is worked out for.
    pub over: u64,
    /// It takes the place of the last step, which was the same with other inputs.
    pub adjusts: bool,
    /// Its own, so this also tells one from another.
    pub given_up: Arc<AtomicBool>,
}

impl Underway {
    /// What comes of it is let fall then.
    pub fn give_up(self) {
        self.given_up.store(true, Ordering::Relaxed);
    }
}

/// What came of a drop, on its way to the scene.
pub(crate) struct Landed {
    pub of: Underway,
    /// The inputs of `put_down`, if anything moves, and what there is to say.
    pub found: Result<(Option<Args>, Option<String>)>,
}

/// Has it worked out beside the scene's own thread, which waits for nothing. `before` is the scene without the last step, when that is
/// done over.
pub(crate) fn start(
    desk: &Desk,
    state: &State,
    command: &'static Command,
    inputs: Args,
    before: Option<&State>,
) -> Result<Underway> {
    lines::check(command.id, &inputs)?;
    let underway = Underway {
        command,
        inputs,
        over: state.version,
        adjusts: before.is_some(),
        given_up: Arc::default(),
    };
    let (from, to, of) = (before.unwrap_or(state).clone(), desk.clone(), underway.clone());
    let work = move || {
        let mark = of.given_up.clone();
        let given_up = Arc::new(move || mark.load(Ordering::Relaxed));
        let work = || work_out(&to, &from, of.command.id, of.inputs.clone(), given_up);
        // the scene's thread always hears of it, or no other drop would ever begin
        let found = catch_unwind(AssertUnwindSafe(work));
        let found = found.unwrap_or_else(|_| Err(anyhow!("Where they land could not be worked out")));
        to.used(from);
        to.tell_scene(Message::Landed(Box::new(Landed { of, found })));
    };
    std::thread::Builder::new().name("drop".into()).spawn(work)?;
    Ok(underway)
}

fn put_down(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let list = |name| {
        let given = args.0.get(name).and_then(Value::list);
        given.and_then(|all| all.iter().map(Value::numbers).collect::<Option<Vec<V3>>>())
    };
    let fits = |list: Option<Vec<V3>>| {
        let list = list.filter(|list| list.len() == all.len());
        list.ok_or_else(|| anyhow!("Each object needs three numbers, like [[0, 0, -1.5]]"))
    };
    let moves = fits(list("moves"))?;
    let turns = match args.0.get("turns") {
        None | Some(Value::Null) => vec![[0.0; 3]; all.len()],
        _ => fits(list("turns"))?,
    };
    let mut held = 0;
    for ((id, by), turn) in all.iter().zip(moves).zip(turns) {
        held += usize::from(turn_and_shift(edit, id, &turned(turn), by)?);
    }
    say_held(edit, held);
    Ok(())
}
