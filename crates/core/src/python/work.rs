// SPDX-License-Identifier: GPL-3.0-or-later
//! What a script does, on a version of the scene of its own. The scene in the window gets all of it at once, at the end.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Name, Scene, Stamp, Value};

use super::host::{Said, Turn};
use super::log::LineKind;
use super::{CONSOLE, sum};
use crate::addons::function;
use crate::ai::Watch;
use crate::commands::{Args, Command, HIDE_OTHERS, Run, drops, pick_now, renders, unknown};
use crate::desk::{Asked, OnDisk, Put, answer, number, open_any};
use crate::finals::Act;
use crate::{Desk, Edit, Stage, State, Who, command};

/// Tools and questions one script may use. All of them are kept until it ends, in case they have to be done again on a
/// newer scene.
const MOST: u64 = 2_000_000;
/// How far a script can undo itself.
const STEPS: usize = 1000;

pub(crate) struct Work {
    desk: Desk,
    from: Arc<State>,
    edit: Edit,
    asked: Asked,
    /// Before each change: the state, and how many tools and questions there were.
    before: VecDeque<(Edit, usize, usize)>,
    /// It went on to another scene, from this file.
    opened: bool,
    /// The files it wrote, which no undo takes back.
    wrote: Vec<PathBuf>,
    /// The renders it started.
    renders: Vec<Name>,
    /// It runs because something happened. Then it may not make that happen again.
    event: bool,
    who: Who,
    /// The line over what it prints, until that is there.
    head: Option<String>,
    tools: u64,
    /// Bytes it gave to tools in all.
    given: usize,
    idle: HashSet<Name>,
    /// Looks at what a script of an AI does.
    watch: Option<Watch>,
}

impl Work {
    pub fn new(desk: &Desk, who: Who, event: bool) -> Work {
        let from = desk.now();
        let mut edit = Edit::new(State::clone(&from));
        edit.frame = desk.frame();
        Work {
            desk: desk.clone(),
            edit,
            asked: Asked {
                picked: from.all_picked(),
                collections: from.collections.clone(),
                commands: vec![],
                questions: vec![],
            },
            from,
            before: VecDeque::new(),
            opened: false,
            wrote: vec![],
            renders: vec![],
            event,
            who,
            head: None,
            tools: 0,
            given: 0,
            idle: HashSet::new(),
            watch: None,
        }
    }

    pub fn of_ai(desk: &Desk, watch: Watch) -> Work {
        Work {
            watch: Some(watch),
            ..Work::new(desk, Who::Script, false)
        }
    }

    /// What it began with and what it made of that, once nothing in it can reach further than it may.
    pub fn scenes(&mut self) -> Result<(Scene, Scene)> {
        if let Some(watch) = &mut self.watch {
            watch.look(&self.desk, &self.edit.state.scene)?;
        }
        Ok((self.from.scene.clone(), self.edit.state.scene.clone()))
    }

    /// What it did, by the names of the tools it used.
    pub fn label(&self) -> Name {
        let mut names: Vec<&str> = vec![];
        for (id, _) in &self.asked.commands {
            let name = command(id).map_or(&**id, |c| c.name.trim_end_matches("..."));
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let more = names.len().saturating_sub(3);
        names.truncate(3);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        format!("{}{more}", names.join(", ")).into()
    }

    /// What it prints, and what there is to say about it. For an AI that is part of the answer, for people it is in the output.
    fn print(&mut self, text: &str, kind: LineKind) {
        match &self.watch {
            Some(watch) if kind == LineKind::Note => watch.print(&format!("{text}\n")),
            Some(watch) => watch.print(text),
            None if kind == LineKind::Note => self.desk.python().say(&self.desk, text, kind),
            None => {
                self.say_head();
                self.desk.python().print(&self.desk, text, kind);
            }
        }
    }

    /// Stops what it started to render and isn't done: a person who stops a script means all that it does.
    pub fn stop_renders(&self) {
        let all = self.desk.finals();
        let going = |id: &Name| all.iter().any(|f| f.of.id == *id && f.now.stage != Stage::Done);
        for id in self.renders.iter().filter(|id| going(id)) {
            self.desk.do_with_final(id, Act::Stop);
        }
    }

    /// Has a Python do something, and does what that asks for. An error is why it failed, in words.
    pub fn run(&mut self, turn: &Turn, what: Map) -> Result<Option<Map>> {
        turn.talk(what, &mut |said| {
            if let Some(text) = said.text("print") {
                self.print(text, LineKind::Printed);
            } else if let Some(text) = said.text("bad") {
                self.print(text, LineKind::Bad);
            } else if let Some(done) = said.get("progress").and_then(Value::numbers) {
                turn.host().show(|r| {
                    r.progress = Some(done);
                    r.text = said.text("text").cloned().unwrap_or_default();
                });
            } else if let (Some(id), Some(args)) = (said.text("call"), said.map("args")) {
                turn.host().show(|r| r.tools += 1);
                return Ok(Said::Answer(self.call(turn, id, &Args(args.clone()))));
            } else if let Some(at) = said.text("begin").filter(|_| self.watch.is_none()) {
                let name = turn.host().running().map(|r| r.name).unwrap_or_default();
                self.head = (*name != *CONSOLE).then(|| format!("{name}   {at}"));
                if self.who == Who::Script {
                    self.say_head();
                }
            }
            Ok(Said::Heard)
        })
    }

    /// An add-on is only in the log when it has something to say.
    pub fn say_head(&mut self) {
        if let Some(head) = self.head.take() {
            self.desk.python().say(&self.desk, &head, LineKind::Begin);
        }
    }

    /// One tool or question of a script.
    fn call(&mut self, turn: &Turn, id: &Name, args: &Args) -> Result<Value> {
        self.tools += 1;
        let most = if self.watch.is_some() { crate::ai::MOST } else { MOST };
        ensure!(
            self.tools <= most,
            "A script may use {most} tools at most, and this one wants more. Most tools take many objects at once"
        );
        let command = command(id).ok_or_else(|| unknown(id))?;
        if let Some(watch) = &mut self.watch {
            args.0.iter().for_each(|(_, value)| self.given += bytes(value));
            ensure!(
                self.given <= crate::ai::GIVEN,
                "This script gives its tools more than it may, {} MB in all",
                crate::ai::GIVEN >> 20
            );
            watch.may(&self.desk, command, args)?;
        }
        let began = Instant::now();
        let said = self.call_it(turn, command, id, args);
        self.desk.has_run(command.id, began.elapsed());
        said
    }

    fn call_it(&mut self, turn: &Turn, command: &'static Command, id: &Name, args: &Args) -> Result<Value> {
        match command.run {
            Run::Answer(_) => {
                let args = &args.clone().at(self.edit.frame);
                let said = answer(&self.edit.state, command.id, args)?;
                self.asked
                    .questions
                    .push((self.asked.commands.len(), id.clone(), args.clone(), number(&said)));
                Ok(said)
            }
            Run::Data(read) => {
                if let Some(watch) = &mut self.watch {
                    watch.look(&self.desk, &self.edit.state.scene)?; // working it out reads the files it names
                }
                let args = command.inputs(&self.edit.state, args)?.at(self.edit.frame);
                let scene = &self.edit.state.scene;
                let said = read(&self.desk, scene, &args, turn.host())?;
                if ["simulated_frames", "renders"].contains(&command.id) {
                    return Ok(said); // it is about what is on the disk, and that is another any moment
                }
                self.asked.questions.push((
                    self.asked.commands.len(),
                    id.clone(),
                    args.clone(),
                    sum(&self.desk, scene, &args)?,
                ));
                Ok(said)
            }
            Run::Change(_) => self.change(command, args),
            Run::Picks(_) => {
                let args = command.inputs(&self.edit.state, args)?.at(self.edit.frame);
                let (made, note) = pick_now(&self.desk, &self.edit.state, command, &args, turn.host())?;
                let id = if command.id == HIDE_OTHERS {
                    "hide_parts"
                } else {
                    "select_parts"
                };
                let said = self.change(crate::command(id).expect("it is one of ours"), &made)?;
                note.iter().for_each(|note| self.print(note, LineKind::Note));
                Ok(said)
            }
            Run::Addon(addon) => {
                let args = command.inputs(&self.edit.state, args)?;
                let host = self.desk.addons().host(addon)?;
                let turn = host.take(command.name);
                let turn = turn.ok_or_else(|| anyhow!("{} is busy with something else", command.name))?;
                let what = self
                    .desk
                    .addons()
                    .asks(addon, function(addon, command.id), args.0, false)?;
                let failed = self.run(&turn, what)?;
                failed.map_or(Ok(Value::Null), |why| {
                    Err(anyhow!("{}", why.text("say").cloned().unwrap_or_default()))
                })
            }
            Run::Window(_) => {
                ensure!(
                    !matches!(command.id, "quit" | "run_trial" | "search" | "undo_history"),
                    "{} is for people, not for scripts",
                    command.name
                );
                self.desk.ask_window(command, command.fill(args)?)?;
                Ok(Value::Null)
            }
            Run::Outside(_) => self.outside(turn, command, args),
        }
    }

    fn change(&mut self, command: &'static Command, args: &Args) -> Result<Value> {
        let args = command.ready(args).at(self.edit.frame);
        let mut next = Edit::new(self.edit.state.clone());
        crate::change(&mut next, command.id, &args)?;
        let things = |state: &State| state.scene.objects().len() + state.scene.nodes().len();
        ensure!(
            self.watch.is_none() || things(&next.state) <= things(&self.from) + crate::ai::THINGS,
            "An AI's script may add {} objects and nodes at most, and this one wants more",
            crate::ai::THINGS
        );
        let picked = self.edit.state.all_picked() != next.state.all_picked();
        if !next.changed && !picked && self.idle.insert(command.id.into()) {
            let text = format!("app.{} changed nothing", command.id);
            self.print(&text, LineKind::Note);
        }
        let given = given(&next.state, &next.made, picked);
        let mut saved = self.edit.saved.take();
        saved.iter_mut().for_each(|s| s.newest &= !next.changed);
        next.changed |= self.edit.changed;
        next.bytes += self.edit.bytes;
        next.frame = self.edit.frame;
        next.saved = saved;
        let old = std::mem::replace(&mut self.edit, next);
        self.before
            .push_back((old, self.asked.commands.len(), self.asked.questions.len()));
        if self.before.len() > STEPS {
            self.before.pop_front();
        }
        self.asked.commands.push((command.id.into(), args));
        Ok(given)
    }

    /// What reaches outside the scene. A script waits until it is done, and gets to know when it fails.
    fn outside(&mut self, turn: &Turn, command: &'static Command, args: &Args) -> Result<Value> {
        let args = command.fill(args)?;
        let file = matches!(
            command.id,
            "save" | "save_scene" | "load_scene" | "new_scene" | "open_practice" | "open_panel" | "open_forest"
        );
        ensure!(
            !(file && self.event),
            "What runs by itself can't open or save scenes, or it would start itself again"
        );
        let state = &self.edit.state;
        if let Some(mut wishes) = renders::wishes(&self.desk, state, command.id, &args)? {
            ensure!(
                !self.event,
                "What runs by itself can't start a render, or it would start itself again"
            );
            for wish in wishes.iter_mut().filter(|w| w.still) {
                wish.frame = wish.frame.or(self.edit.frame);
            }
            let started = self.desk.render_now(state, &wishes)?;
            self.renders.extend(started);
            return Ok(Value::Null);
        }
        match command.id {
            "undo" => {
                let last = self.before.pop_back();
                let (old, commands, questions) =
                    last.ok_or_else(|| anyhow!("There is nothing of this script to undo"))?;
                self.edit = old;
                self.asked.commands.truncate(commands);
                self.asked.questions.truncate(questions);
            }
            id if drops::drops(id) => {
                let args = args.at(self.edit.frame);
                let host = turn.host().clone();
                // where things land hangs on everything there is, so it counts as read
                let (at, over) = (self.asked.commands.len(), self.edit.state.version);
                self.asked.questions.push((at, id.into(), args.clone(), over));
                let (moves, said) =
                    drops::work_out(&self.desk, &self.edit.state, id, args, Arc::new(move || host.stopped()))?;
                if let Some(said) = said {
                    self.print(&said, LineKind::Note);
                }
                let put = crate::command("put_down").expect("it is one of ours");
                return moves.map_or(Ok(Value::Null), |moves| self.change(put, &moves));
            }
            "save" => {
                let path = self.edit.state.file.clone();
                self.save(path.ok_or_else(|| anyhow!("This scene has no file yet. Use app.save_scene(path=...)"))?)?;
            }
            "save_scene" => {
                let mut path = self.path(args.text("path"))?;
                if path.extension().is_none() {
                    path.set_extension("orrastra");
                }
                self.save(path)?;
            }
            "load_scene" => {
                let path = self.path(args.text("path"))?;
                self.desk.after_saves(|| Ok(()))?;
                let (scene, path, stamp) = open_any(&path, |_| Ok(()))?;
                self.go_to(scene, Some((path, stamp)))?;
            }
            "new_scene" => self.go_to(Scene::new(), None)?,
            "open_practice" => self.go_to(crate::hall(), None)?,
            "open_forest" => self.go_to(crate::commands::files::forest(&args), None)?,
            "open_panel" => self.go_to(crate::panel(args.number("cuts") as usize, args.is("crowded")), None)?,
            "simulate" | "stop_simulating" | "bake_simulation" => {
                ensure!(
                    !self.opened,
                    "Only the scene that is open can be simulated, and this script opened another one itself"
                );
                let (scene, nodes) = (self.edit.state.scene.clone(), args.given("nodes")?);
                let simulations = &self.desk.shared.simulations;
                if command.id == "stop_simulating" {
                    simulations.stop();
                    return Ok(Value::Null);
                }
                simulations.simulate(scene.clone(), nodes.clone(), false);
                if command.id == "bake_simulation" {
                    ensure!(simulations.wait(|| !turn.host().stopped()), "Stopped");
                    let bakes = self.desk.bake(&scene, nodes.as_deref())?;
                    let keep = crate::command("keep_bakes").expect("it is one of ours");
                    self.change(keep, &[("bakes".into(), bakes)].into_iter().collect())?;
                }
            }
            "pause_render" | "resume_render" | "stop_render" | "render_sooner" | "remove_render" => {
                if let Run::Outside(run) = command.run {
                    run(&self.desk, &self.edit.state, &args)?;
                }
            }
            _ => bail!("{} is for the window, not for scripts", command.name),
        }
        Ok(Value::Null)
    }

    /// A path as a script writes it: from the scene's folder on, when it is not a whole one.
    fn path(&self, text: &str) -> Result<PathBuf> {
        ensure!(!text.is_empty(), "Which file? Give it as path=...");
        let beside = self.edit.state.file.as_deref().and_then(Path::parent);
        Ok(match beside {
            Some(folder) => folder.join(text),
            None => std::path::absolute(text)?,
        })
    }

    fn save(&mut self, path: PathBuf) -> Result<()> {
        let state = &mut self.edit.state;
        // what the window keeps is about the scene the person has open, not about one this script opened
        let scene = if self.opened {
            state.scene.clone()
        } else {
            self.desk.whole(state)
        };
        if let Some(mine) = self
            .edit
            .saved
            .as_ref()
            .filter(|s| self.opened && s.path.as_ref() == Some(&path))
            && let Some(stamp) = &mine.stamp
        {
            ensure!(
                !path.exists() || stamp.still(&path)?,
                "Someone else changed {} since this script opened it",
                path.display()
            );
        }
        let opened = (!self.opened).then_some(state.opened);
        let (turn, wrote) = self.desk.write_file(&scene, &path, state.source(), opened)?;
        state.file = Some(path.clone());
        self.edit.saved = Some(OnDisk {
            path: Some(path.clone()),
            turn,
            stamp: wrote.stamp,
            newest: true,
        });
        self.wrote.push(path);
        Ok(())
    }

    fn go_to(&mut self, scene: Scene, file: Option<(PathBuf, Option<Stamp>)>) -> Result<()> {
        ensure!(
            self.opened || !self.from.changed() || self.edit.saved.as_ref().is_some_and(|s| s.newest),
            "The open scene has changes that are not saved. Save them first, with app.save() or by hand"
        );
        let (file, stamp) = file.unzip();
        let mut edit = Edit::new(State::clone(&self.from));
        edit.frame = self.edit.frame;
        *edit.scene() = scene;
        edit.pick(vec![]);
        edit.state.collections = Default::default();
        edit.saved = Some(OnDisk {
            path: file.clone(),
            turn: 0,
            stamp: stamp.flatten(),
            newest: true,
        });
        (edit.state.file, edit.state.beside, edit.state.older) = (file, None, false);
        self.edit = edit;
        self.opened = true;
        self.asked.commands.clear();
        self.asked.questions.clear();
        self.before.clear();
        Ok(())
    }

    /// Puts all it did into the window's scene, as one step.
    pub fn put(self, name: &str, who: Who) -> Result<()> {
        if self.opened {
            let state = self.edit.state;
            let (stamp, saved) = self.edit.saved.map_or((None, false), |s| (s.stamp, s.newest));
            let put = Put {
                file: state.file,
                stamp,
                saved,
                ..Put::new(state.scene)
            };
            self.desk.put(put, self.from.version);
        } else if !self.asked.commands.is_empty() || self.edit.saved.is_some() {
            self.desk.put_script(self.from, self.edit, self.asked, name, who)?;
        }
        Ok(())
    }

    /// The files it saved, for the log.
    pub fn wrote(&self) -> Option<String> {
        let mut all: Vec<_> = self.wrote.iter().map(|p| p.display().to_string()).collect();
        all.dedup();
        let more = all.len().saturating_sub(10);
        all.truncate(10);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        (!all.is_empty()).then(|| format!("{}{more}", all.join(", ")))
    }
}

/// About what a value takes in memory.
fn bytes(value: &Value) -> usize {
    let inside = match value {
        Value::Text(text) => text.len(),
        Value::List(all) => all.iter().map(bytes).sum(),
        Value::Map(all) => all
            .iter()
            .map(|(name, v)| size_of::<Name>() + name.len() + bytes(v))
            .sum(),
        _ => 0,
    };
    size_of::<Value>() + inside
}

/// What a tool gives back to a script: the id of what it made or picked, or a list when it is more than one.
pub(crate) fn given(state: &State, made: &[Name], picked: bool) -> Value {
    let scene = &state.scene;
    let of = |known: &dyn Fn(&Name) -> bool| -> Vec<&Name> { made.iter().filter(|id| known(id)).collect() };
    let sorts = [
        of(&|id| scene.objects().get(id).is_some()),
        of(&|id| scene.nodes().get(id).is_some()),
        of(&|id| scene.collections().get(id).is_some()),
        of(&|id| scene.materials().get(id).is_some()),
    ];
    let all: Vec<&Name> = match sorts.into_iter().find(|all| !all.is_empty()) {
        Some(all) => all,
        None if picked => state.picked.iter().collect(),
        None => vec![],
    };
    match all[..] {
        [] => Value::Null,
        [one] => Value::Text(one.clone()),
        _ => Value::List(all.into_iter().map(|id| Value::Text(id.clone())).collect()),
    }
}
