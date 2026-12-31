// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbers of a shape for a script: millions of them, so they go through memory both can see and not through the pipe.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_geometry::{Column, ColumnKind, Domain, Geometry, Ids};
use orrastra_nodes::{Data, Time, Want, Wrong};
use orrastra_scene::{Name, Scene, Value};
use orrastra_store::Block;

use super::Host;
use super::shared::Shared;
use crate::commands::Args;
use crate::{Desk, Urgency};

const DOMAINS: [(&str, Domain); 4] = [
    ("point", Domain::Point),
    ("corner", Domain::Corner),
    ("face", Domain::Face),
    ("object", Domain::Whole),
];

/// The answer to `get_data`: what the memory is called, and how to read it.
pub(crate) fn get_data(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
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
    static ROUND: AtomicU64 = AtomicU64::new(1);
    let (node, name) = shown(scene, args)?;
    let want = Want {
        node: node.clone(),
        facts: false,
    };
    let who = host.who();
    let (round, engine, time) = (ROUND.fetch_add(1, Ordering::Relaxed), desk.engine(), time(scene, args));
    let wants = vec![want.clone()];
    engine.want(who, round, scene, time, Urgency::Hand, move |_| wants);
    let _over = Over(desk, who, scene, time);
    loop {
        ensure!(!host.stopped(), "Stopped");
        let results = engine.results(who);
        if results.version == round && results.done {
            let outcome = results.all.get(&want).cloned().unwrap_or_default();
            let Some(data) = outcome.data.filter(|_| outcome.wrong.is_none()) else {
                bail!(match outcome.wrong {
                    Some(Wrong::Failed(why)) => format!("{name} could not be worked out: {why}"),
                    Some(Wrong::NotYet(kind)) => format!("{name} needs {kind}, which Orrastra can't work out yet"),
                    Some(Wrong::Waits(node)) => format!("{name} could not be worked out, because of {node}"),
                    Some(why @ Wrong::NotMade(_)) => {
                        format!("{name}: {why}. app.simulate() has it made, and app.simulated_frames(wait=True) waits for it")
                    }
                    None => format!("{name} has nothing to read"),
                });
            };
            return match data.first() {
                Some(Data::Geometry(shape)) => Ok(shape.clone()),
                Some(Data::Field(_)) => bail!("{name} is a solid without points"),
                _ => bail!("{name} has no points"),
            };
        }
        std::thread::sleep(Duration::from_micros(200));
    }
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

/// Stands for all that the numbers of a shape come from. The same sum: the same numbers.
pub(crate) fn sum(desk: &Desk, scene: &Scene, args: &Args) -> Result<u64> {
    let mut hash = DefaultHasher::new();
    let node = shown(scene, args)?.0;
    desk.engine().key(scene, time(scene, args), &node).hash(&mut hash);
    Ok(hash.finish())
}

/// The frame that is asked about.
fn time(scene: &Scene, args: &Args) -> Time {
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
    let (to, done) = channel();
    let job = desk.jobs().start(
        &format!("numbers for {}", host.who()),
        "Numbers for a script",
        Urgency::Hand,
        move |job| {
            let shared = Arc::new(Shared::new(long).context("There is no room to hand over the numbers")?);
            let all = shared.clone();
            job.share(blocks.len(), move |i| all.write(&blocks[i].read()?, starts[i]))?;
            Ok(shared)
        },
        move |did| drop(to.send(did)),
    );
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
