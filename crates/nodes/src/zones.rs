// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones: a start and an end, and the nodes between them that run once for each piece, or many times. The start only says what
//! the runs are for; the end has what comes before it worked out for each. A node after the start that is looked at by itself
//! shows the first run.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::{Bench, Domain, Geometry};
use std::sync::Arc;

use crate::{Call, Data, Given, NodeCode, Sort};

const MOST: usize = 100_000; // runs of one zone

/// What goes from the start of a zone to its end.
#[derive(Clone)]
pub enum Zone {
    /// A run for each of these.
    Each(Arc<[Arc<Geometry>]>),
    /// So many runs, each with what the one before it made.
    Repeat(usize, Arc<Geometry>),
    /// A process of its own runs it: see [`crate::world`].
    Simulation,
}

pub(crate) const CODES: &[NodeCode] = &[
    NodeCode {
        of: "foreach_begin",
        version: 1,
        reads: &[],
        sort: Sort::Whole(|call| match call.word("over") {
            "copy" | "object" => Ok(0),
            _ => Ok(call.geometries("geometry").next().map_or(0, |g| g.pieces_need())),
        }),
        work: |call| {
            let pieces = pieces(call)?;
            let first = pieces.first().cloned().unwrap_or_else(|| Geometry::empty().into());
            let zone = Data::Zone(Zone::Each(pieces.into()));
            Ok(vec![Data::Geometry(first), Data::Nothing, zone])
        },
    },
    NodeCode {
        of: "foreach_end",
        version: 1,
        reads: &[],
        sort: Sort::Upstream,
        work: |call| {
            let Some((start, Zone::Each(pieces))) = zone(call)? else {
                bail!("Its start is not a For Each. Wire the zone of a For Each into it");
            };
            let given = pieces.iter().map(|piece| Given::geometry(piece, 3)).collect();
            let made = call.upstream().each("piece", &start, given)?;
            let made: Vec<Geometry> = made.into_iter().flatten().filter_map(geometry).collect();
            Ok(vec![Geometry::joined(call.bench, &made)?.into(), Data::Nothing])
        },
    },
    NodeCode {
        of: "repeat_begin",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| {
            let geometry = call.geometries("geometry").next().cloned();
            let geometry = geometry.unwrap_or_else(|| Geometry::empty().into());
            let zone = Data::Zone(Zone::Repeat(call.number("iterations") as usize, geometry.clone()));
            Ok(vec![Data::Geometry(geometry), Data::Nothing, zone])
        },
    },
    NodeCode {
        of: "repeat_end",
        version: 1,
        reads: &[],
        sort: Sort::Upstream,
        work: |call| {
            let Some((start, Zone::Repeat(times, mut geometry))) = zone(call)? else {
                bail!("Its start is not a Repeat. Wire the zone of a Repeat into it");
            };
            for _ in 0..times {
                let given = Given::geometry(&geometry, 3);
                let made = call.upstream().work("geometry", [(start.clone(), given)])?;
                match made.into_iter().next() {
                    Some(Data::Geometry(made)) => geometry = made,
                    _ => break, // nothing is wired in, so every run ends as it began
                }
            }
            Ok(vec![Data::Geometry(geometry), Data::Nothing])
        },
    },
];

fn geometry(data: Data) -> Option<Geometry> {
    match data {
        Data::Geometry(geometry) => Some(Geometry::clone(&geometry)),
        _ => None,
    }
}

/// The start of the zone this node ends, and what it said.
fn zone(call: &Call) -> Result<Option<(orrastra_scene::Name, Zone)>> {
    let upstream = call.upstream();
    let start = upstream.from("zone").ok_or_else(|| {
        anyhow!("It has no start. Wire the zone of a start into it, or add both together with Loops in the Add menu")
    })?;
    Ok(match upstream.work("zone", [])?.into_iter().next() {
        Some(Data::Zone(zone)) => Some((start, zone)),
        _ => None,
    })
}

fn few_enough(many: usize) -> Result<()> {
    ensure!(
        many <= MOST,
        "It would run {many} times, and {MOST} is the most. Use fewer copies or bigger pieces"
    );
    Ok(())
}

fn pieces(call: &Call) -> Result<Vec<Arc<Geometry>>> {
    let geometry = match call.geometries("geometry").next() {
        Some(geometry) => geometry.clone(),
        None => Geometry::empty().into(),
    };
    let bench: &Bench = call.bench;
    let over = call.word("over");
    let every = |domain| (0..geometry.rows(domain).many() as i64).collect::<Vec<i64>>();
    let attribute = call.word("attribute").trim();
    let (domain, labels) = match over {
        "copy" => {
            let many = call.number("copies") as usize;
            few_enough(many)?;
            return Ok(vec![geometry; many]);
        }
        "object" => return Ok(vec![]), // nothing that is wired in holds objects yet
        "point" => (Domain::Point, every(Domain::Point)),
        "primitive" => (Domain::Face, every(Domain::Face)),
        _ if attribute.is_empty() => (Domain::Point, geometry.parts()?),
        _ => {
            if let Some(labels) = geometry.values(Domain::Face, attribute)? {
                (Domain::Face, labels)
            } else if let Some(labels) = geometry.values(Domain::Point, attribute)? {
                (Domain::Point, labels)
            } else {
                bail!(
                    "No face or point has an attribute {attribute:?} to split by. Leave it empty to split by connected parts"
                );
            }
        }
    };
    let many = labels.iter().collect::<std::collections::HashSet<_>>().len();
    few_enough(many)?;
    let pieces = geometry.pieces(bench, domain, &labels)?;
    Ok(pieces.into_iter().map(Arc::new).collect())
}
