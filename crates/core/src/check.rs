// SPDX-License-Identifier: GPL-3.0-or-later
//! Looks through shapes for what is likely wrong with them: thin walls, slivers, loose pieces and closed rooms in solids; holes,
//! faces that look the wrong way and the like in meshes; and which objects reach into each other. Long work, for a job.

mod meshes;
mod pairs;
mod solids;

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::Shape;
use orrastra_geometry::{Bench, Held};
use orrastra_jobs::Job;
use orrastra_nodes::{Anchor, Data, Engine};
use orrastra_scene::{Matrix, Name, V3};

use crate::State;
use crate::picks::{Among, Body, Known, Nets, On};

/// Of each kind so many are listed.
const MOST: usize = 100;
/// So many lines show where one fault is.
const LINES: usize = 1000;
/// With more objects than this, those that reach into each other are not looked for.
const OBJECTS: usize = 200;

/// What is still all right, in meters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// A wall no thicker than this is a fault.
    pub wall: f64,
    /// A flat face no wider than this is one.
    pub sliver: f64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            wall: 0.001,
            sliver: 0.0001,
        }
    }
}

/// What can be wrong. The worst first: a list goes by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FaultKind {
    /// Two objects are in one place.
    Overlap,
    /// An edge of a mesh with a face on one side only.
    Hole,
    /// An edge of a mesh with more than two faces.
    ManyFaces,
    /// Faces of a mesh that look the other way than those around them, or into it.
    Flipped,
    /// A face of a mesh without an area.
    NoArea,
    ThinWall,
    Sliver,
    /// A piece apart from the biggest one.
    Loose,
    /// A room with no way out.
    Room,
    /// Nothing wrong: how far the two objects are apart.
    Gap,
}

impl FaultKind {
    /// What scripts call it.
    pub fn word(self) -> &'static str {
        match self {
            FaultKind::Overlap => "overlap",
            FaultKind::Hole => "hole",
            FaultKind::ManyFaces => "many faces",
            FaultKind::Flipped => "flipped",
            FaultKind::NoArea => "no area",
            FaultKind::ThinWall => "thin wall",
            FaultKind::Sliver => "sliver",
            FaultKind::Loose => "loose piece",
            FaultKind::Room => "closed room",
            FaultKind::Gap => "gap",
        }
    }

    /// What it is, and what helps.
    pub fn help(self) -> &'static str {
        match self {
            FaultKind::Overlap => "These two objects reach into each other, so deep at the deepest",
            FaultKind::Hole => "The mesh is open here: these edges have a face on one side only",
            FaultKind::ManyFaces => "More than two faces share these edges, so what is inside can't be told",
            FaultKind::Flipped => "These faces look the wrong way: into the mesh, or against those around them",
            FaultKind::NoArea => "The corners of this face lie on one line or in one place",
            FaultKind::ThinWall => {
                "There is no more material than this between the two sides. Pull one of them, or change its step"
            }
            FaultKind::Sliver => {
                "A face this narrow is often left over where two cuts nearly meet. Move one of them a little"
            }
            FaultKind::Loose => "This piece doesn't touch the biggest one, such as a crumb that a cut left behind",
            FaultKind::Room => "This room inside has no way out, so nobody sees it and nothing gets out of it",
            FaultKind::Gap => "This is as near as they come to each other",
        }
    }
}

/// One thing the check found, in the world and in meters.
#[derive(Clone, Debug)]
pub struct Fault {
    pub kind: FaultKind,
    /// One, or the two it is between.
    pub objects: Vec<Name>,
    /// The faces it is about. A mesh has none that can be picked.
    pub parts: Vec<Anchor>,
    /// How thick, wide, deep or far apart.
    pub size: Option<f64>,
    /// How many edges or faces of a mesh.
    pub many: usize,
    pub at: V3,
    /// What to look at to see it.
    pub bounds: [V3; 2],
    pub lines: Arc<[[V3; 2]]>,
}

/// A shape to check, where it stands.
#[derive(Clone)]
pub struct Checked {
    pub object: Name,
    pub label: Name,
    pub data: Data,
    pub place: Matrix,
}

/// What a check found.
#[derive(Clone)]
pub struct Report {
    /// The worst first.
    pub faults: Vec<Fault>,
    pub limits: Limits,
    /// What was looked at.
    pub shapes: Vec<Checked>,
    /// What was not looked at, or not listed, in words.
    pub notes: Vec<String>,
    /// To pick the parts that were found.
    pub on: On,
    pub from: Arc<State>,
}

/// What one piece of the work found.
#[derive(Default)]
struct Piece {
    faults: Vec<Fault>,
    notes: Vec<String>,
    walls: Vec<solids::Wall>,
}

enum Todo {
    /// How thick it is behind these faces.
    Walls(Vec<crate::picks::Item>),
    /// What a whole solid shows.
    Solid(usize),
    Mesh(usize),
    Pair(usize, usize),
}

/// Does all of it, on every thread that is free.
pub fn check(
    shapes: Vec<Checked>,
    limits: Limits,
    nets: &Nets,
    engine: &Engine,
    from: Arc<State>,
    job: &Arc<Job>,
) -> Result<Report> {
    let (mut bodies, mut notes) = (vec![], vec![]);
    let mut solid: Vec<Arc<Shape>> = vec![];
    let mut meshes: Vec<usize> = vec![];
    for (i, one) in shapes.iter().enumerate() {
        match &one.data {
            Data::Field(shape) => {
                let known: Arc<Known> = nets.of(shape, job)?;
                if known.net.partly {
                    notes.push(format!("{} has too many solids to go through all its parts", one.label));
                }
                solid.push(shape.clone());
                bodies.push(Body {
                    object: one.object.clone(),
                    label: one.label.clone(),
                    known,
                    place: one.place,
                    sorts: HashMap::new(),
                });
            }
            Data::Geometry(_) => meshes.push(i),
            _ => {}
        }
    }
    let on: On = bodies.iter().map(|b| (b.object.clone(), b.known.clone())).collect();
    let among = Arc::new(Among::new(bodies, &[], &[]));
    let mut todo = vec![];
    let faces: Vec<_> = among.all(orrastra_field::HandleKind::Face).collect();
    todo.extend(faces.chunks(8).map(|f| Todo::Walls(f.to_vec())));
    todo.extend((0..among.bodies.len()).map(Todo::Solid));
    todo.extend(meshes.iter().map(|i| Todo::Mesh(*i)));
    if among.bodies.len() <= OBJECTS {
        todo.extend(pairs::near(&among).into_iter().map(|[a, b]| Todo::Pair(a, b)));
    } else {
        notes.push(format!(
            "Whether objects reach into each other is looked for among no more than {OBJECTS}"
        ));
    }
    if !meshes.is_empty() && shapes.len() > 1 {
        notes.push("Whether meshes reach into something is not looked for yet".into());
    }
    let bench = engine.bench(job);
    let (all, given) = (among.clone(), shapes.clone());
    let pieces = job.share(todo.len(), move |i| piece(&todo[i], &all, &given, limits, &bench))?;
    let (mut faults, mut walls) = (vec![], vec![]);
    for piece in pieces {
        faults.extend(piece.faults);
        notes.extend(piece.notes);
        walls.extend(piece.walls);
    }
    faults.extend(solids::two_sides(&among, walls));
    faults.sort_by(|a, b| {
        let size = |f: &Fault| f.size.unwrap_or(f64::MAX);
        let deep = |f: &Fault| {
            if f.kind == FaultKind::Overlap {
                -size(f)
            } else {
                size(f)
            }
        };
        a.kind
            .cmp(&b.kind)
            .then(deep(a).total_cmp(&deep(b)))
            .then(b.many.cmp(&a.many))
    });
    let mut listed: HashMap<FaultKind, usize> = HashMap::new();
    faults.retain(|f| {
        let many = listed.entry(f.kind).or_default();
        *many += 1;
        *many <= MOST
    });
    let mut listed: Vec<_> = listed.into_iter().filter(|(_, many)| *many > MOST).collect();
    listed.sort_unstable();
    notes.extend(
        listed
            .into_iter()
            .map(|(kind, many)| format!("{} more of the kind \"{}\" are not listed", many - MOST, kind.word())),
    );
    Ok(Report {
        faults,
        limits,
        shapes,
        notes,
        on,
        from,
    })
}

fn piece(todo: &Todo, among: &Among, shapes: &[Checked], limits: Limits, bench: &Bench) -> Result<Piece> {
    let mut found = Piece::default();
    match todo {
        Todo::Walls(faces) => {
            for face in faces {
                bench.job.check()?;
                found.walls.extend(solids::wall(among, *face, limits.wall));
            }
        }
        Todo::Solid(body) => found.faults = solids::whole(among, *body, limits.sliver),
        Todo::Pair(a, b) => found.faults.extend(pairs::pair(among, [*a, *b], &bench.job)?),
        Todo::Mesh(i) => {
            let one = &shapes[*i];
            let Data::Geometry(geometry) = &one.data else {
                return Ok(found);
            };
            let geometry = geometry.real(bench)?;
            bench.needs(geometry.held_needs(8))?;
            let held: Held = geometry.held(bench)?;
            found.faults = meshes::faults(&held, one, &bench.job)?;
        }
    }
    Ok(found)
}

/// The box around places, grown so that what is right at its border shows too.
fn around(places: impl IntoIterator<Item = V3>, by: f64) -> [V3; 2] {
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in places {
        low = std::array::from_fn(|k| low[k].min(p[k]));
        high = std::array::from_fn(|k| high[k].max(p[k]));
    }
    [low.map(|x| x - by), high.map(|x| x + by)]
}

fn middle([low, high]: [V3; 2]) -> V3 {
    std::array::from_fn(|k| 0.5 * (low[k] + high[k]))
}
