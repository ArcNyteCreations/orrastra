// SPDX-License-Identifier: GPL-3.0-or-later
//! Objects that go straight one way until they rest on something. Where that is follows from the shapes, so a job works it out
//! ([`Falling`]), and a command of its own then puts the objects there.

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::Time;
use orrastra_scene::{Matrix, Name, Rotation, STILL, Scene, Setting, V3, Value, minus, turned};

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
}

/// Works out by what each of the groups of a [`Falling`] is moved, in the world. None: there is nothing to rest on.
pub type Drops = dyn Fn(&Desk, &Falling) -> Result<Vec<Option<Matrix>>> + Send + Sync;

const TOWARD: [&str; 4] = ["DOWN", "PLANE", "VIEW", "NEAREST"];

pub(super) fn list() -> Vec<Command> {
    let eye = || {
        let help = |text: &str| format!("{text}, for VIEW. From the menu it is the view you are in");
        vec![
            maybe(Setting {
                help: help("Where one looks from").into(),
                ..three("eye", "Eye", "m", 10.0)
            }),
            maybe(Setting {
                help: help("Which way a view without perspective looks").into(),
                ..three("look", "Look", "", 1.0)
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
    let drop = |id, name, keys, help, more: Vec<Setting>, run| Command {
        words: "fall snap ground surface rest land gravity down face project",
        keys,
        at: Where::View,
        inputs: [vec![objects()], options(), more].concat(),
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Snap", 7), help, Run::Outside(run))
    };
    vec![
        drop(
            "drop_onto_below",
            "Drop onto What Is Below",
            &["End"],
            "Each picked object goes straight down until its shape rests on what is under it, or on the floor",
            vec![],
            |d, s, a| begin(d, s, "drop_onto_below", a),
        ),
        drop(
            "drop_to_floor",
            "Drop to the Floor",
            &["Ctrl+End"],
            "Each picked object goes straight down or up until its lowest spot is on the floor, through all that is between",
            vec![],
            |d, s, a| begin(d, s, "drop_to_floor", a),
        ),
        drop(
            "drop_onto_behind",
            "Drop onto What Is Behind",
            &["Shift+End"],
            "Each picked object goes away from your eye until its shape rests on what is behind it",
            eye(),
            |d, s, a| begin(d, s, "drop_onto_behind", a),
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
            |d, s, a| begin(d, s, "drop_objects", a),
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

/// The commands that need [`Drops`].
pub(crate) fn drops(id: &str) -> bool {
    ["drop_onto_below", "drop_to_floor", "drop_onto_behind", "drop_objects"].contains(&id)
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
pub(crate) fn work_out(desk: &Desk, state: &State, id: &str, args: Args) -> Result<(Option<Args>, Option<String>)> {
    let args = whole(id, args).by_id(state)?;
    let scene = &state.scene;
    let time = args.frame().map_or_else(
        || desk.time(scene),
        |frame| Time {
            frame,
            ..Time::first(scene)
        },
    );
    let all = tops(scene, args.objects(state)?);
    ensure!(!all.is_empty(), "Nothing is picked");
    let with_children = |top: &Name| {
        let mut group = vec![top.clone()];
        let mut i = 0;
        while i < group.len() {
            let children: Vec<Name> = scene.children(&group[i]).cloned().collect();
            group.extend(children);
            i += 1;
        }
        group
    };
    let together = args.is("together") && all.len() > 1;
    let groups = match together {
        true => vec![all.iter().flat_map(with_children).collect()],
        false => all.iter().map(with_children).collect(),
    };
    let falling = Falling {
        scene: scene.clone(),
        time,
        groups,
        args,
    };
    let rests = desk
        .shared
        .drops
        .get()
        .ok_or_else(|| anyhow!("Nothing here can work out where things land"))?(desk, &falling)?;
    let mut places = orrastra_nodes::places(scene, time);
    let (mut ids, mut moves, mut turns) = (vec![], vec![], vec![]);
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
        ids.push(Value::Text(id.clone()));
        moves.push(by.into());
        turns.push(
            if rest.turn == STILL {
                [0.0; 3]
            } else {
                Rotation::of(&rest.turn)
            }
            .into(),
        );
    }
    let said = match (lost, all.len()) {
        (0, _) if ids.is_empty() => Some("It rests there already".into()),
        (0, _) => None,
        (_, 1) => Some("There is nothing it could land on".into()),
        (lost, all) if lost == all => Some("There is nothing they could land on".into()),
        (1, _) => Some("One object has nothing to land on, so it stayed".into()),
        (lost, _) => Some(format!("{lost} objects have nothing to land on, so they stayed")),
    };
    let list = |all: Vec<Value>| Value::List(all.into());
    let args = (!ids.is_empty()).then(|| {
        [("objects", list(ids)), ("moves", list(moves)), ("turns", list(turns))]
            .map(|(name, value)| (name.into(), value))
            .into_iter()
            .collect()
    });
    Ok((args, said))
}

/// What came of a drop, on its way to the scene.
pub(crate) struct Landed {
    pub command: &'static Command,
    pub inputs: Args,
    /// The version of the scene it was worked out for.
    pub over: u64,
    /// It takes the place of the last step, which was the same with other inputs.
    pub adjusts: bool,
    /// The inputs of `put_down`, if anything moves.
    pub moves: Option<Args>,
    pub said: Option<String>,
}

fn begin(desk: &Desk, state: &State, id: &str, args: &Args) -> Result<()> {
    let command = super::command(id).expect("it is one of ours");
    start(desk, state, command, args.clone(), None)
}

/// Has it worked out beside the scene's own thread, which waits for nothing. `before` is the scene without the last step, when that is
/// done over.
pub(crate) fn start(
    desk: &Desk,
    state: &State,
    command: &'static Command,
    inputs: Args,
    before: Option<&State>,
) -> Result<()> {
    let (over, adjusts, from) = (state.version, before.is_some(), before.unwrap_or(state).clone());
    let to = desk.clone();
    let work = move || {
        let found = work_out(&to, &from, command.id, inputs.clone());
        to.used(from);
        to.tell_scene(match found {
            Ok((moves, said)) => Message::Landed(Box::new(Landed {
                command,
                inputs,
                over,
                adjusts,
                moves,
                said,
            })),
            Err(why) => return to.tell(&format!("{why:#}"), true),
        });
    };
    std::thread::Builder::new().name("drop".into()).spawn(work)?;
    Ok(())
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
