// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbers of a shape for a script: millions of them, so they go through a file both can see and not through the pipe.

use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_geometry::{Column, ColumnKind, Domain, Geometry, Ids};
use orrastra_nodes::{Data, Time, Want, Wrong};
use orrastra_scene::{Name, Scene, Value};

use super::Host;
use crate::commands::Args;
use crate::{Desk, Urgency};

const DOMAINS: [(&str, Domain); 4] = [
    ("point", Domain::Point),
    ("corner", Domain::Corner),
    ("face", Domain::Face),
    ("object", Domain::Whole),
];

/// The answer to `get_data`: a file, and how to read it.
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
    };
    let blocks = column.blocks();
    let rows = shape.rows(kind(domain)).many() as i64;
    let mut sides = vec![Value::Int(rows)];
    sides.extend((size > 1).then_some(Value::Int(size as i64)));
    let path = if rows == 0 {
        PathBuf::new()
    } else {
        write(column.bytes(), blocks)?
    };
    let said = [
        ("shared file", Value::from(&*path.to_string_lossy())),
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
    let (round, engine) = (ROUND.fetch_add(1, Ordering::Relaxed), desk.engine());
    let wants = vec![want.clone()];
    engine.want(who, round, scene, Time::first(scene), Urgency::Hand, move |_| wants);
    let _over = Over(desk, who, scene);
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
struct Over<'a>(&'a Desk, &'a str, &'a Scene);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        let Over(desk, who, scene) = *self;
        let time = Time::first(scene);
        desk.engine().want(who, 0, scene, time, Urgency::Hand, |_| vec![]);
    }
}

/// The node that is asked for, and what people call it.
fn shown(scene: &Scene, args: &Args) -> Result<(Name, Name)> {
    if let Some(node) = args.0.text("node") {
        let kind = scene.nodes().get(node).and_then(|n| orrastra_scene::kind(&n.kind));
        return Ok((node.clone(), kind.map_or(node.clone(), |k| k.name.clone())));
    }
    let id = args.0.text("object").ok_or_else(|| anyhow!("Which object?"))?;
    let label = scene.label(id).clone();
    let node = scene.objects().get(id).and_then(|o| o.node().cloned());
    let node = node.ok_or_else(|| anyhow!("{label} has no shape"))?;
    Ok((node, label))
}

/// Stands for all that the numbers of a shape come from. The same sum: the same numbers.
pub(crate) fn sum(scene: &Scene, args: &Args) -> Result<u64> {
    let mut hash = DefaultHasher::new();
    scene.top("settings").map(Value::write_short).hash(&mut hash);
    let mut next = vec![shown(scene, args)?.0];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(node) = scene.nodes().get(&id) {
            (&id, Value::Map(node.all().clone()).write_short()).hash(&mut hash);
        }
        for wire in scene.wires_in(&id) {
            (&wire.from, &wire.out, &wire.into).hash(&mut hash);
            next.push(wire.from.clone());
        }
    }
    Ok(hash.finish())
}

/// Writes blocks into a new file only this person can read, in memory where the system has such a place.
fn write(long: u64, blocks: &[orrastra_store::Block]) -> Result<PathBuf> {
    let memory = Path::new("/dev/shm");
    if cfg!(target_os = "linux") && memory.is_dir() {
        // a small one can be full
        if let Ok(path) = write_in(memory, long, blocks) {
            return Ok(path);
        }
    }
    write_in(&std::env::temp_dir(), long, blocks).context("There is no room to hand over the numbers")
}

fn write_in(folder: &Path, long: u64, blocks: &[orrastra_store::Block]) -> Result<PathBuf> {
    clean(folder);
    let mut chance = [0; 16];
    getrandom::fill(&mut chance).map_err(|e| anyhow!("{e}"))?;
    let path = folder.join(format!("orrastra-data-{:032x}", u128::from_le_bytes(chance)));
    let mut how = OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    let file = how.open(&path)?;
    let did = fill(&file, long, blocks);
    if did.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    did.map(|()| path)
}

fn fill(file: &File, long: u64, blocks: &[orrastra_store::Block]) -> Result<()> {
    file.set_len(long)?;
    let mut starts = Vec::with_capacity(blocks.len());
    let mut at = 0;
    for block in blocks {
        starts.push(at);
        at += block.len() as u64;
    }
    let next = AtomicUsize::new(0);
    let some = || -> Result<()> {
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(block) = blocks.get(i) else { return Ok(()) };
            write_at(file, &block.read()?, starts[i])?;
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|s| {
        let all: Vec<_> = (0..threads.min(blocks.len())).map(|_| s.spawn(some)).collect();
        all.into_iter()
            .try_for_each(|t| t.join().map_err(|_| anyhow!("The numbers could not be written"))?)
    })
}

#[cfg(unix)]
fn write_at(file: &File, bytes: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, at)
}

#[cfg(windows)]
fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, bytes, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        (bytes, at) = (&bytes[n..], at + n as u64);
    }
    Ok(())
}

/// Takes away what scripts of days ago left. Windows keeps such a file as long as a script looks at it, and Python can't
/// take it away then.
fn clean(folder: &Path) {
    let day = Duration::from_secs(24 * 60 * 60);
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let ours = file.file_name().to_string_lossy().starts_with("orrastra-data-");
        let old = || {
            let made = file.metadata().and_then(|m| m.modified()).ok()?;
            SystemTime::now().duration_since(made).ok()
        };
        if ours && old().is_some_and(|age| age > day) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}
