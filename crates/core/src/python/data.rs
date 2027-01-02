// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbers of a shape for a script: millions of them, so they go through memory both can see and not through the pipe.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_geometry::{Column, ColumnKind, Domain, Geometry, Ids};
use orrastra_nodes::{Data, Measure, Outcome, Results, Time, Want, Wrong, at, camera, places, weight};
use orrastra_scene::{Name, Scene, Value};
use orrastra_store::Block;

use super::Host;
use super::shared::Shared;
use crate::commands::{Args, rulers_on};
use crate::{Desk, Job, Urgency, why_not};

/// Objects whose distances to each other are measured: every one to every other.
const PAIRS: usize = 30;
/// Numbers an AI's script gets at once.
const MOST_WRITTEN: i64 = 200_000;

const DOMAINS: [(&str, Domain); 4] = [
    ("point", Domain::Point),
    ("corner", Domain::Corner),
    ("face", Domain::Face),
    ("object", Domain::Whole),
];

/// The answer to `get_data`: what the memory is called, and how to read it. What turns out to be damaged on the disk is made again
/// first.
pub(crate) fn get_data(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let mut tries = 0;
    loop {
        match read_data(desk, scene, args, host) {
            Err(e) if tries < 3 && desk.engine().mend(&e) => tries += 1,
            did => return did,
        }
    }
}

fn read_data(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let shape = shape(desk, scene, args, host)?;
    let (domain, name) = (args.text("domain"), args.text("attribute"));
    let all = columns(&shape, domain);
    let Some((_, column)) = all.iter().find(|(n, _)| **n == *name) else {
        let have: Vec<&str> = all.iter().map(|(n, _)| &**n).collect();
        let have = if have.is_empty() {
            "nothing".into()
        } else {
            have.join(", ")
        };
        bail!("A {domain} of {} has no {name}. It has {have}", shown(scene, args)?.1);
    };
    let (of, size) = match column.kind {
        ColumnKind::Real(n) => ("f", n),
        ColumnKind::Whole => ("q", 1),
        ColumnKind::Yes => ("?", 1),
        ColumnKind::Text => bail!("{name} holds text, and a script can only read numbers so far"),
    };
    let blocks = column.blocks();
    let rows = shape.rows(kind(domain)).many() as i64;
    if host.is_walled() {
        return written_out(column, rows, size);
    }
    let mut sides = vec![Value::Int(rows)];
    sides.extend((size > 1).then_some(Value::Int(size as i64)));
    let mut name = String::new();
    if rows > 0 {
        let shared = share(desk, host, column.bytes(), blocks)?;
        name = shared.name();
        host.hand(shared);
    }
    let said = [
        ("shared", Value::from(&*name)),
        ("of", of.into()),
        ("shape", Value::List(sides.into())),
    ];
    Ok(Value::Map(said.into_iter().map(|(n, v)| (n.into(), v)).collect()))
}

/// The same for a script of an AI, whose Python can't look into shared memory.
fn written_out(column: &Column, rows: i64, size: usize) -> Result<Value> {
    ensure!(
        rows * size as i64 <= MOST_WRITTEN,
        "It has {rows} rows. A script of an AI gets {MOST_WRITTEN} numbers at once at most; app.measure tells sizes and places"
    );
    let mut all = vec![];
    for block in column.blocks() {
        let bytes = block.read()?;
        match column.kind {
            ColumnKind::Real(_) => {
                let all_of = bytes.as_chunks().0.iter();
                all.extend(all_of.map(|b| Value::from(f64::from(f32::from_ne_bytes(*b)))));
            }
            ColumnKind::Whole => {
                let all_of = bytes.as_chunks().0.iter();
                all.extend(all_of.map(|b| Value::Int(i64::from_ne_bytes(*b))));
            }
            ColumnKind::Yes => all.extend(bytes.iter().map(|b| Value::Bool(*b != 0))),
            ColumnKind::Text => bail!("It holds text, and a script can only read numbers so far"),
        }
    }
    if size > 1 {
        all = all.chunks(size).map(|row| Value::List(row.into())).collect();
    }
    Ok(Value::List(all.into()))
}

/// The answer to `list_data`: how many points, corners and faces there are, and what each of them has.
pub(crate) fn list_data(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let shape = shape(desk, scene, args, host)?;
    let all = DOMAINS.map(|(name, domain)| {
        let size = |c: &Column| match c.kind {
            ColumnKind::Real(1) => "number",
            ColumnKind::Real(_) => "vector",
            ColumnKind::Whole => "whole number",
            ColumnKind::Yes => "yes or no",
            ColumnKind::Text => "text",
        };
        let has = columns(&shape, name).into_iter().map(|(n, c)| (n, size(&c).into()));
        let said = [
            ("count".into(), Value::Int(shape.rows(domain).many() as i64)),
            ("has".into(), Value::Map(has.collect())),
        ];
        (name.into(), Value::Map(said.into_iter().collect()))
    });
    Ok(Value::Map(all.into_iter().collect()))
}

fn kind(domain: &str) -> Domain {
    DOMAINS.iter().find(|d| d.0 == domain).map_or(Domain::Point, |d| d.1)
}

/// What a script can ask for: the attributes, the lasting ids, and how the faces are built.
fn columns(shape: &Geometry, domain: &str) -> Vec<(Name, Column)> {
    let rows = shape.rows(kind(domain));
    let mut all: Vec<_> = rows.attributes.clone();
    if let Ids::Kept(ids) = &rows.ids {
        all.push(("id".into(), ids.clone()));
    }
    match kind(domain) {
        Domain::Corner => all.push(("point".into(), shape.build.point.clone())),
        Domain::Face => {
            all.push(("first_corner".into(), shape.build.start.clone()));
            all.push(("closed".into(), shape.build.closed.clone()));
        }
        _ => {}
    }
    all
}

/// The shape of an object, or what a node gives, worked out now. In its own space: nothing of the object's place is in it.
fn shape(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Arc<Geometry>> {
    let (node, name) = shown(scene, args)?;
    match worked_out(desk, scene, time(scene, args), Want { node, facts: false }, &name, host)? {
        Data::Geometry(shape) => Ok(shape),
        Data::Field(_) => bail!("{name} is a solid without points"),
        _ => bail!("{name} has no points"),
    }
}

/// The boxes of objects in the scene, and how every two of them lie to each other.
pub(crate) fn measure(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let objects = measured(args)?;
    let time = time(scene, args);
    let mut places = places(scene, time);
    let mut boxes: Vec<(Name, [f64; 3], [f64; 3])> = vec![];
    let (mut all, mut each) = (vec![], vec![]);
    let rounded = |x: [f64; 3]| Value::from(x.map(|x| (x * 1e6).round() / 1e6));
    for id in objects {
        let (object, label) = (scene.objects().get(&id), scene.label(&id).clone());
        let object = object.ok_or_else(|| anyhow!("There is no object {id}"))?;
        let own = match object.node() {
            None => None,
            Some(node) => match still(scene, node, time).bounds_here(node) {
                Some((low, high)) => Some([low, high]),
                None => match worked_out(
                    desk,
                    scene,
                    time,
                    Want {
                        node: node.clone(),
                        facts: true,
                    },
                    &label,
                    host,
                )? {
                    Data::Facts(facts) => facts.bounds.map(|b| b.map(|p| p.map(f64::from))),
                    _ => None,
                },
            },
        };
        let mut said = vec![("id", Value::Text(id.clone())), ("label", Value::Text(label))];
        if let Some((own, place)) = own.zip(places.world(&id)) {
            let corner = |i: usize| place.point(std::array::from_fn(|k| own[i >> k & 1][k]));
            let (mut low, mut high) = (corner(0), corner(0));
            for i in 1..8 {
                let c = corner(i);
                low = std::array::from_fn(|k| low[k].min(c[k]));
                high = std::array::from_fn(|k| high[k].max(c[k]));
            }
            said.extend([
                ("low", rounded(low)),
                ("high", rounded(high)),
                ("size", rounded(std::array::from_fn(|k| high[k] - low[k]))),
            ]);
            boxes.push((id, low, high));
        }
        all.push(Value::Map(said.into_iter().map(|(n, v)| (n.into(), v)).collect()));
    }
    for (i, (a, low, high)) in boxes.iter().enumerate().take(PAIRS) {
        for (b, other_low, other_high) in boxes.iter().take(PAIRS).skip(i + 1) {
            let gap: [f64; 3] = std::array::from_fn(|k| (other_low[k] - high[k]).max(low[k] - other_high[k]));
            let far = gap.map(|g| g.max(0.0).powi(2)).iter().sum::<f64>().sqrt();
            let overlap = gap.iter().all(|g| *g < -1e-6);
            let said = [
                ("a", Value::Text(a.clone())),
                ("b", Value::Text(b.clone())),
                ("gap", rounded(gap)), // less than nothing: so far into each other
                ("apart", ((far * 1e6).round() / 1e6).into()),
                ("overlap", overlap.into()),
                ("touching", (far < 1e-6 && !overlap).into()),
            ];
            each.push(Value::Map(said.into_iter().map(|(n, v)| (n.into(), v)).collect()));
        }
    }
    let said = [("objects", all), ("pairs", each)];
    Ok(Value::Map(
        said.into_iter()
            .map(|(n, v)| (n.into(), Value::List(v.into())))
            .collect(),
    ))
}

/// What objects weigh, in kg, and all of them together.
pub(crate) fn weigh(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let time = time(scene, args);
    let mut places = places(scene, time);
    let (mut all, mut whole) = (vec![], 0.0);
    for id in measured(args)? {
        let label = scene.label(&id).clone();
        let bare = scene.objects().get(&id);
        let bare = bare.ok_or_else(|| anyhow!("There is no object {id}"))?;
        let object = (at(time).object)(scene, &id, bare, time);
        let turn = places.world(&id).map(|place| place.turn);
        let weight = weight(scene, &object, || {
            let (node, turn) = object.node().zip(turn).ok_or_else(|| anyhow!("It has no shape"))?;
            let want = Want {
                node: node.clone(),
                facts: false,
            };
            let data = worked_out(desk, scene, time, want, &label, host)?;
            let (key, engine) = (format!("weight for {}", host.who()), desk.engine().clone());
            waited(desk, host, &key, "Weight", move |job| {
                Ok(Arc::new(Measure::of(&data, &turn, &engine.bench(job))?))
            })
        });
        let mut said = vec![("id", Value::Text(id.clone())), ("label", Value::Text(label))];
        match weight {
            Ok(weight) => {
                whole += weight.kilos;
                said.push(("kg", weight.kilos.into()));
                if weight.about {
                    said.push(("about", true.into()));
                }
            }
            Err(why) => said.push(("why", format!("{why:#}").as_str().into())),
        }
        all.push(Value::Map(said.into_iter().map(|(n, v)| (n.into(), v)).collect()));
    }
    let said = [("objects", Value::List(all.into())), ("kg", whole.into())];
    Ok(Value::Map(said.into_iter().map(|(n, v)| (n.into(), v)).collect()))
}

/// The scene with the steps of a shape as they are at this moment, and its assets opened up.
fn still(scene: &Scene, node: &Name, time: Time) -> Scene {
    let opened = scene.with_assets_opened();
    let scene = opened.as_ref().unwrap_or(scene);
    let mut still = scene.clone();
    for id in scene.steps(node, 1000) {
        let step = scene.nodes().get(&id).filter(|n| !scene.driven(n.all()).is_empty());
        if let Some(step) = step {
            still.set_node(&id, (at(time).node)(scene, &id, step, time).into_owned());
        }
    }
    still
}

pub(crate) fn measured(args: &Args) -> Result<Vec<Name>> {
    let all = args.0.get("objects").and_then(Value::list).unwrap_or_default();
    ensure!(!all.is_empty(), "Which objects? Give them as objects=[...]");
    Ok(all.iter().filter_map(|v| Some(v.text()?.into())).collect())
}

/// What a node gives at this moment.
pub(crate) fn worked_out(desk: &Desk, scene: &Scene, time: Time, want: Want, name: &Name, host: &Host) -> Result<Data> {
    static ROUND: AtomicU64 = AtomicU64::new(1);
    let (who, engine) = (host.who(), desk.engine());
    let ask = || {
        let (round, wants) = (ROUND.fetch_add(1, Ordering::Relaxed), vec![want.clone()]);
        engine.want(who, round, scene, time, Urgency::Hand, move |_| wants);
        round
    };
    let mut early = !desk.has_frames();
    let mut round = ask();
    let _over = Over(desk, who, scene, time);
    loop {
        ensure!(!host.stopped(), "Stopped");
        let results = engine.results(who);
        if results.version == round && results.done {
            let outcome = results.all.get(&want).cloned().unwrap_or_default();
            if early && outcome.wrong.is_some() {
                // it may be there, and could not be looked up yet
                early = false;
                desk.wait_for_frames(|| !host.stopped());
                engine.try_again();
                round = ask();
                continue;
            }
            let Some(data) = outcome.data.as_ref().filter(|_| outcome.wrong.is_none()) else {
                bail!(match outcome.wrong {
                    Some(Wrong::Failed(why)) => format!("{name} could not be worked out: {why}"),
                    Some(Wrong::NotYet(kind)) => format!("{name} needs {kind}, which Orrastra can't work out yet"),
                    Some(Wrong::Waits(node)) => format!("{name} could not be worked out, because of {node}"),
                    Some(why @ Wrong::NotMade(_)) => {
                        format!(
                            "{name}: {why}. app.simulate() has it made, and app.simulated_frames(wait=True) waits for it"
                        )
                    }
                    None => format!("{name} has nothing to read"),
                });
            };
            // a script can't see that something is missing, and what it makes of it would pass for whole
            ensure!(outcome.without.is_empty(), "{}", lacks(scene, &results, &outcome, name));
            return Ok(data.first().cloned().unwrap_or(Data::Nothing));
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// Why a shape can't be taken as it is shown: steps are left out of it.
pub(crate) fn lacks(scene: &Scene, results: &Results, outcome: &Outcome, name: &str) -> String {
    let Some(step) = outcome.without.first() else {
        return String::new();
    };
    let (title, why) = (scene.title(step), results.wrong.get(step));
    let why = why.map_or(String::new(), |why| format!(": {}", why_not(scene, why)));
    format!("{name} is without {title}, which is left out{why}. Mend that step or switch it off first")
}

/// Nobody wants it any more: what was worked out may go.
struct Over<'a>(&'a Desk, &'a str, &'a Scene, Time);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        let Over(desk, who, scene, time) = *self;
        desk.engine().want(who, 0, scene, time, Urgency::Hand, |_| vec![]);
    }
}

/// The node that is asked for, and what people call it.
fn shown(scene: &Scene, args: &Args) -> Result<(Name, Name)> {
    if let Some(node) = args.0.text("node") {
        let kind = scene.nodes().get(node).and_then(|n| scene.kind(n));
        return Ok((node.clone(), kind.map_or(node.clone(), |k| k.name.clone())));
    }
    let id = args.0.text("object").ok_or_else(|| anyhow!("Which object?"))?;
    let label = scene.label(id).clone();
    let node = scene.objects().get(id).and_then(|o| o.node().cloned());
    let node = node.ok_or_else(|| anyhow!("{label} has no shape"))?;
    Ok((node, label))
}

/// Stands for all that the numbers of a shape, or the places of all cameras, come from. The same sum: the same numbers.
pub(crate) fn sum(desk: &Desk, scene: &Scene, args: &Args) -> Result<u64> {
    let mut hash = DefaultHasher::new();
    let time = time(scene, args);
    let rulers = ["rulers", "start"].iter().any(|input| args.0.get(input).is_some());
    if rulers {
        args.0.iter().for_each(|(_, given)| given.write_short().hash(&mut hash));
        scene.top("rulers").map(Value::write_short).hash(&mut hash);
    }
    if rulers || args.0.get("objects").is_some() {
        let mut places = places(scene, time);
        for id in if rulers {
            rulers_on(scene, args)
        } else {
            measured(args)?
        } {
            let place = places.world(&id).map(|w| w.value().write_short());
            (&id, scene.label(&id), place).hash(&mut hash);
            let node = scene.objects().get(&id).and_then(|o| o.node().cloned());
            node.map(|node| desk.engine().key(scene, time, &node)).hash(&mut hash);
        }
    } else if !["node", "object"].iter().any(|input| args.0.get(input).is_some()) {
        for one in camera::cameras(scene) {
            let along = camera::carried(scene, one.id, time).value().write_short();
            (one.id, one.object, one.name, along).hash(&mut hash);
            desk.engine().key(scene, time, one.id).hash(&mut hash);
        }
        camera::in_use(scene, time.frame).hash(&mut hash);
        camera::cuts(scene).iter().for_each(|cut| cut.to_bits().hash(&mut hash));
    } else {
        let node = shown(scene, args)?.0;
        desk.engine().key(scene, time, &node).hash(&mut hash);
    }
    Ok(hash.finish())
}

/// The frame that is asked about.
pub(crate) fn time(scene: &Scene, args: &Args) -> Time {
    let first = Time::first(scene);
    Time {
        frame: args.frame().unwrap_or(first.frame),
        ..first
    }
}

/// Puts blocks beside each other into memory that Python can see too. Workers do it, and a stop reaches them.
fn share(desk: &Desk, host: &Host, long: u64, blocks: &[Block]) -> Result<Arc<Shared>> {
    let mut starts = Vec::with_capacity(blocks.len());
    let mut at = 0;
    for block in blocks {
        starts.push(at);
        at += block.len() as u64;
    }
    let blocks = blocks.to_vec();
    let key = format!("numbers for {}", host.who());
    waited(desk, host, &key, "Numbers for a script", move |job| {
        let shared = Arc::new(Shared::new(long).context("There is no room to hand over the numbers")?);
        let all = shared.clone();
        job.share(blocks.len(), move |i| all.write(&blocks[i].read()?, starts[i]))?;
        Ok(shared)
    })
}

/// Has a job do this and waits for it, as long as the script isn't stopped.
pub(crate) fn waited<T: Send + 'static>(
    desk: &Desk,
    host: &Host,
    key: &str,
    name: &'static str,
    work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (to, done) = channel();
    let job = desk
        .jobs()
        .start(key, name, Urgency::Hand, work, move |did| drop(to.send(did)));
    loop {
        match done.recv_timeout(Duration::from_millis(5)) {
            Ok(did) => return did,
            Err(RecvTimeoutError::Timeout) if !host.stopped() => {}
            Err(_) => {
                job.stop();
                bail!("Stopped");
            }
        }
    }
}
