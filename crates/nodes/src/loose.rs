// SPDX-License-Identifier: GPL-3.0-or-later
//! The pieces of a solid that nothing holds together, as a cut leaves them, and boxes that tell one from the others.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{Gauge, Mesher, Shape, cross, dot, long, scale, sub};
use orrastra_geometry::Bench;
use orrastra_scene::{Rotation, Turn, standing};

type P3 = [f64; 3];

/// A box: its middle, its size, and how it is turned, in degrees about X, Y and Z.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub center: P3,
    pub size: P3,
    pub rotation: P3,
}

/// One piece, in the space of its shape: it is what of the shape is in `within`, but for what is in `without`.
#[derive(Clone, Debug)]
pub struct Loose {
    pub within: Room,
    pub without: Vec<Room>,
}

/// Cells along the longest side of a shape that is looked through. What is nearer than one of them counts as one piece.
const CELLS: u32 = 200;
/// Each piece becomes an object with a shape of its own.
const MOST: usize = 200;

/// So many of the ways the faces of a piece look are tried for a cut beside it, those of the largest faces.
const WAYS: usize = 200;

/// The ways faces look, about: how much face looks there, and the way of the first of them.
type Ways = HashMap<[i8; 3], (f64, P3)>;

struct Piece {
    spots: Vec<P3>,
    /// The box around them.
    ends: [P3; 2],
    ways: Vec<P3>,
    volume: f64,
}

/// The pieces of a shape, the largest first. The second number is how many more there are that others reach around, so that no flat
/// cut parts them: these stay with those.
pub fn loose(shape: &Arc<Shape>, bench: &Bench) -> Result<(Vec<Loose>, usize)> {
    let gauge = Arc::new(Gauge::new(shape));
    ensure!(!gauge.is_endless(), "it goes on without an end");
    let [low, high] = gauge.whole();
    ensure!((0..3).all(|k| low[k] <= high[k]), "there is nothing in it");
    let cell = sub(high, low).into_iter().fold(0.0, f64::max) / f64::from(CELLS);
    let mesher = Mesher::new([low.map(|x| x - 1.7 * cell), high.map(|x| x + 2.0 * cell)], CELLS)?;
    let made = bench.job.share(mesher.pieces(), move |i| {
        let mut probe = gauge.probe();
        let piece = mesher.piece(i, &mut probe);
        probe.check()?;
        Ok(piece)
    });
    let mesher = Mesher::new([low.map(|x| x - 1.7 * cell), high.map(|x| x + 2.0 * cell)], CELLS)?;
    let mesh = mesher.join(made?, true);
    // what hangs together, by its points
    let mut heads: Vec<u32> = (0..mesh.place.len() as u32).collect();
    let head = |heads: &mut Vec<u32>, mut i: u32| {
        while heads[i as usize] != i {
            heads[i as usize] = heads[heads[i as usize] as usize];
            i = heads[i as usize];
        }
        i
    };
    for face in &mesh.faces {
        let first = head(&mut heads, face[0]);
        for p in &face[1..] {
            let other = head(&mut heads, *p);
            heads[other as usize] = first;
        }
    }
    let mut all: HashMap<u32, (Piece, Ways)> = HashMap::new();
    for i in 0..mesh.place.len() as u32 {
        let of = head(&mut heads, i);
        let new = || {
            let piece = Piece {
                spots: vec![],
                ends: [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
                ways: vec![],
                volume: 0.0,
            };
            (piece, HashMap::new())
        };
        all.entry(of).or_insert_with(new).0.spots.push(mesh.place[i as usize]);
    }
    let corner = |(face, k): (u32, u8)| mesh.faces[face as usize][usize::from(k)];
    for triangle in mesh.triangles() {
        let points = triangle.map(corner);
        let [a, b, c] = points.map(|p| sub(mesh.place[p as usize], low));
        let out = cross(sub(b, a), sub(c, a));
        let much = long(out);
        let of = head(&mut heads, points[0]);
        let Some((piece, seen)) = all.get_mut(&of) else {
            continue;
        };
        piece.volume += dot(a, cross(b, c)) / 6.0;
        if much > 1e-3 * cell * cell {
            let way = scale(out, 1.0 / much);
            let same = seen.entry(way.map(|x| (x * 60.0).round() as i8)).or_insert((0.0, way));
            same.0 += much;
        }
    }
    bench.job.check()?;
    // a hollow inside one is a skin that is inside out, and goes with what is around it
    let solid = all.into_values().filter(|(piece, _)| piece.volume > 0.0);
    let mut pieces: Vec<Piece> = solid
        .map(|(mut piece, ways)| {
            let mut ways: Vec<_> = ways.into_values().collect();
            ways.sort_by(|a, b| b.0.total_cmp(&a.0));
            piece.ways = ways.iter().take(WAYS).map(|w| w.1).collect();
            piece.ends = ends(&piece.spots);
            piece
        })
        .collect();
    pieces.sort_by(|a, b| b.volume.total_cmp(&a.volume));
    ensure!(
        pieces.len() <= MOST,
        "it is in {} pieces, and no more than {MOST} can become objects at once",
        pieces.len()
    );
    let mut caught = 0;
    let mut i = 0;
    while i < pieces.len() {
        bench.job.check()?;
        // one that nothing flat parts from a larger one goes with it
        match (0..i).find(|j| apart(&pieces[*j], &pieces[i]).is_none()) {
            Some(j) => {
                let piece = pieces.remove(i);
                pieces[j].spots.extend(piece.spots);
                pieces[j].ways.extend(piece.ways);
                pieces[j].ends = ends(&pieces[j].spots);
                caught += 1;
                i = 0;
            }
            None => i += 1,
        }
    }
    let whole = 4.0 * long(sub(high, low));
    let rooms = |(i, piece): (usize, &Piece)| {
        let [low, high] = piece.ends;
        let (low, high) = (low.map(|x| x - cell / 2.0), high.map(|x| x + cell / 2.0));
        let within = Room {
            center: std::array::from_fn(|k| (low[k] + high[k]) / 2.0),
            size: sub(high, low),
            rotation: [0.0; 3],
        };
        let reaches = |other: &Piece| {
            let [least, most] = other.ends;
            (0..3).all(|k| least[k] - cell <= high[k] && most[k] + cell >= low[k])
        };
        let mut others: Vec<&Piece> = pieces
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|p| p.1)
            .collect();
        others.retain(|other| reaches(other));
        let mut without = vec![];
        while let Some(other) = others.first() {
            let Some((way, at)) = apart(piece, other) else { break };
            // a box that begins at the plane between them, and goes on past all there is
            let Some(turn): Option<Turn> = standing(way, None) else {
                break;
            };
            let middle = (0..3).map(|k| (low[k] + high[k]) / 2.0 * way[k]).sum::<f64>();
            without.push(Room {
                center: std::array::from_fn(|k| (low[k] + high[k]) / 2.0 + way[k] * (at - middle + whole / 2.0)),
                size: [whole; 3],
                rotation: Rotation::of(&turn),
            });
            others.retain(|other| other.spots.iter().any(|p| dot(*p, way) < at));
        }
        Loose { within, without }
    };
    let made = pieces.iter().enumerate().map(rooms).collect();
    Ok((made, caught))
}

fn ends(spots: &[P3]) -> [P3; 2] {
    let first = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    spots.iter().fold(first, |[low, high], p| {
        [
            std::array::from_fn(|k| low[k].min(p[k])),
            std::array::from_fn(|k| high[k].max(p[k])),
        ]
    })
}

/// A plane between two pieces: its way out toward the second, and how far along that it is. None when they reach into each other.
fn apart(one: &Piece, other: &Piece) -> Option<(P3, f64)> {
    let mut best: Option<(f64, P3, f64)> = None;
    let better = |best: &mut Option<(f64, P3, f64)>, low: f64, high: f64, way: P3| {
        if low - high > best.map_or(0.0, |b| b.0) {
            *best = Some((low - high, way, (low + high) / 2.0));
        }
    };
    // most stand beside each other, which their boxes tell at once
    for k in 0..3 {
        let way = |x: f64| std::array::from_fn(|i| if i == k { x } else { 0.0 });
        better(&mut best, other.ends[0][k], one.ends[1][k], way(1.0));
        better(&mut best, -other.ends[1][k], -one.ends[0][k], way(-1.0));
    }
    if best.is_none() {
        let ways = one.ways.iter().copied().chain(other.ways.iter().map(|w| w.map(|x| -x)));
        for way in ways {
            let high = one.spots.iter().map(|p| dot(*p, way)).fold(f64::NEG_INFINITY, f64::max);
            let mut low = f64::INFINITY;
            for p in &other.spots {
                low = low.min(dot(*p, way));
                if low <= high {
                    break;
                }
            }
            better(&mut best, low, high, way);
        }
    }
    best.map(|(_, way, at)| (way, at))
}
