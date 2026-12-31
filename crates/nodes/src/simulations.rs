// SPDX-License-Identifier: GPL-3.0-or-later
//! The start and end of a simulation, and two small nodes to put between them. Real solvers come in stage 5, by the same way
//! in: a node that reads [`Reads::World`].

use anyhow::{Result, bail};
use orrastra_geometry::near::Points;
use orrastra_geometry::{Bench, Column, Domain, Formula, Geometry, Ids, ValueKind};
use std::collections::HashMap;
use std::sync::Arc;

use crate::world::{END, START};
use crate::{Call, Data, NodeCode, Reads, Sort, Zone};

pub(crate) const CODES: &[NodeCode] = &[
    NodeCode {
        of: START,
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        // before anything moves, and for who looks at a node in between
        work: |call| {
            let geometry = call.geometries("geometry").next().cloned();
            let geometry = Data::Geometry(geometry.unwrap_or_else(|| Geometry::empty().into()));
            let objects = call.all("objects").next().cloned().unwrap_or(Data::Nothing);
            Ok(vec![geometry, objects, Data::Zone(Zone::Simulation)])
        },
    },
    NodeCode {
        of: END,
        version: 1,
        reads: &[],
        sort: Sort::Simulated,
        work: |_| bail!("A simulation is not worked out like other nodes"),
    },
    NodeCode {
        of: "particle_step",
        version: 1,
        reads: &[Reads::Step],
        sort: Sort::Rows,
        work: step_particles,
    },
    NodeCode {
        of: "push_apart",
        version: 1,
        reads: &[Reads::World],
        sort: Sort::Whole(|call| Ok(call.step().world.iter().map(|(_, g)| g.points.many()).sum::<u64>() * 200)),
        work: push_apart,
    },
];

fn step_particles(call: &Call) -> Result<Vec<Data>> {
    let Some(geometry) = call.geometries("geometry").next() else {
        return Ok(vec![Geometry::empty().into()]);
    };
    let seconds = call.step().seconds;
    let speed = Formula::attribute("v", ValueKind::Vector, [0.0; 3]);
    let falls = Formula::vector(call.numbers::<3>("gravity").map(|x| x * seconds));
    let speed = (speed + falls) * libm::exp(-call.number("drag") * seconds);
    let place = Formula::place() + speed.clone() * seconds;
    let mut all = vec![("P", place), ("v", speed)];
    if geometry.points.get("age").is_some() {
        all.push((
            "age",
            Formula::attribute("age", ValueKind::Number, [0.0; 3]) + Formula::number(seconds),
        ));
    }
    Ok(vec![geometry.set(call.bench, Domain::Point, &all, None)?.into()])
}

/// An attribute of the points as threes.
fn read(bench: &Bench, geometry: &Geometry, name: &str) -> Result<Vec<[f64; 3]>> {
    let of = Formula::attribute(name, ValueKind::Vector, [0.0; 3]);
    let [x, y, z] = geometry.numbers(bench, Domain::Point, [0, 1, 2].map(|k| of.pick(k)))?;
    let all = x.into_iter().zip(y).zip(z);
    Ok(all.map(|((x, y), z)| [x, y, z].map(f64::from)).collect())
}

/// Points push each other away, those of every simulation that has such a node. All go by where everybody was a pass before, so
/// what one gives another gets, and no speed comes from nowhere. The push builds up and fades over a while: so it has to be known
/// from pass to pass, and no frame shows it.
fn push_apart(call: &Call) -> Result<Vec<Data>> {
    let Some(geometry) = call.geometries("geometry").next() else {
        return Ok(vec![Geometry::empty().into(), Data::Nothing]);
    };
    let (step, bench) = (call.step(), call.bench);
    let (size, strength, hold) = (call.number("size"), call.number("strength"), call.number("hold"));
    let (mut others, mut own) = (vec![], HashMap::new());
    for (i, (_, one)) in step.world.iter().enumerate() {
        if step.own == Some(i) {
            let ids = one.points.ids.all(one.points.many())?;
            own = ids.into_iter().zip(others.len()..).collect();
        }
        others.extend(read(bench, one, "P")?);
    }
    // each row by the id it had, and where it is among all; one that is new in this pass is not among them yet
    let ids = Arc::new(step.ids_before(geometry)?);
    let from = read(bench, geometry, "P")?.into_iter().zip(ids.iter());
    let from = from.map(|(here, id)| match own.get(id) {
        Some(i) => (others[*i], Some(*i)),
        None => (here, None),
    });
    let from: Vec<([f64; 3], Option<usize>)> = from.collect();
    let mut kept: HashMap<i64, [f64; 3]> = HashMap::new();
    if let Some(before) = call.carried() {
        let rows = before.points.many();
        kept.extend(
            before
                .points
                .ids
                .all(rows)?
                .into_iter()
                .zip(read(bench, before, "push")?),
        );
    }
    let stop = || bench.job.check();
    let near = Arc::new(Points::new(others, &stop)?);
    let (kept, now) = (Arc::new(kept), 1.0 - libm::exp(-step.seconds / hold.max(1e-9)));
    let their_ids = ids.clone();
    let push = Column::make(bench, &geometry.points.cuts, 3, move |rows| {
        let mut all: Vec<f32> = Vec::with_capacity((rows.end - rows.start) as usize * 3);
        for row in rows {
            let ((here, own), id) = (from[row as usize], their_ids[row as usize]);
            let mut found = vec![];
            near.within(here, size, |i| {
                found.extend(Some(i).filter(|_| own != Some(i)));
                true
            });
            found.sort_unstable(); // sums hang on their order
            let mut push = [0.0; 3];
            for i in found {
                let way: [f64; 3] = std::array::from_fn(|k| here[k] - near.place(i)[k]);
                let far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
                if far > 0.0 {
                    let much = strength * (1.0 - far / size) / far;
                    (0..3).for_each(|k| push[k] += way[k] * much);
                }
            }
            let was = kept.get(&id).copied().unwrap_or_default();
            all.extend((0..3).map(|k| (was[k] + (push[k] - was[k]) * now) as f32));
        }
        Ok(all)
    })?;
    // what is kept: the push of each row, under its id
    let mut keeps = Geometry::points(
        geometry.points.get("P").expect("points have a place").clone(),
        geometry.points.cuts.clone(),
    );
    keeps.points.ids = Ids::Kept(Column::from_vec(bench, &geometry.points.cuts, 1, ids.to_vec())?);
    keeps.points.set("push", push.clone());
    let mut new = Geometry::clone(geometry);
    new.points.set("push", push);
    let speed = Formula::attribute("v", ValueKind::Vector, [0.0; 3]);
    let push = Formula::attribute("push", ValueKind::Vector, [0.0; 3]);
    let mut new = new.set(bench, Domain::Point, &[("v", speed + push * step.seconds)], None)?;
    match geometry.points.get("push") {
        Some(own) => new.points.set("push", own.clone()),
        None => new.points.remove("push"),
    }
    Ok(vec![new.into(), Data::Geometry(keeps.into())])
}
