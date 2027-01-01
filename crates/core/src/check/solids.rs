// SPDX-License-Identifier: GPL-3.0-or-later
//! What is likely wrong with one solid.

use std::collections::HashMap;

use orrastra_field::HandleKind;
use orrastra_scene::{V3, minus};

use super::{Fault, FaultKind, LINES, around, middle};
use crate::picks::{Among, Item, Thin, long};

/// A face with little behind it, and the face there.
pub struct Wall {
    face: Item,
    other: Option<Item>,
    thin: Thin,
}

pub fn wall(among: &Among, face: Item, limit: f64) -> Option<Wall> {
    let thin = among.thin(face, limit)?;
    let twin = &among.bodies[face.body].known.twin;
    let end = twin.through(thin.at, thin.out.map(|x| -x));
    let other = end.and_then(|end| {
        let anchor = orrastra_nodes::Anchor {
            object: Some(among.bodies[face.body].object.clone()),
            handle: end.handle,
            on: end.on,
            rest: end.rest,
            at: end.at,
            axes: None,
            out: None,
        };
        among.find(&anchor)
    });
    Some(Wall { face, other, thin })
}

/// Both sides of a wall are one fault, where it is thinnest.
pub fn two_sides(among: &Among, mut walls: Vec<Wall>) -> Vec<Fault> {
    walls.sort_by(|a, b| a.thin.thick.total_cmp(&b.thin.thick));
    let mut told: HashMap<Item, Item> = HashMap::new();
    let mut faults = vec![];
    for wall in walls {
        // the other side was told of already, with this one
        if told.get(&wall.face).is_some_and(|by| wall.other == Some(*by)) {
            continue;
        }
        let place = among.bodies[wall.face.body].place;
        let faces: Vec<Item> = [Some(wall.face), wall.other].into_iter().flatten().collect();
        if let Some(other) = wall.other {
            told.insert(other, wall.face);
        }
        let ends = [place.point(wall.thin.at), place.point(wall.thin.end)];
        let mut lines = vec![ends];
        lines.extend(border(among, &faces));
        let bounds = around(ends, 12.0 * wall.thin.thick);
        faults.push(Fault {
            size: Some(wall.thin.thick),
            ..of_faces(among, FaultKind::ThinWall, &faces, lines, bounds)
        });
    }
    faults
}

/// Slivers, loose pieces and rooms with no way out.
pub fn whole(among: &Among, body: usize, sliver: f64) -> Vec<Fault> {
    let mut faults = vec![];
    let faces = among.all(HandleKind::Face).filter(|f| f.body == body);
    for face in faces {
        let Some(wide) = among.wide(face).filter(|w| *w <= sliver) else {
            continue;
        };
        let lines = border(among, &[face]);
        let bounds = around(lines.iter().flatten().copied(), 4.0 * wide);
        faults.push(Fault {
            size: Some(wide),
            ..of_faces(among, FaultKind::Sliver, &[face], lines, bounds)
        });
    }
    let (rooms, mut solid): (Vec<_>, Vec<_>) = among.pieces(body).into_iter().partition(|p| among.is_hollow(p));
    solid.sort_by(|p, q| among.size(q).total_cmp(&among.size(p)));
    let loose = solid.into_iter().skip(1).map(|p| (FaultKind::Loose, p));
    for (kind, piece) in loose.chain(rooms.into_iter().map(|p| (FaultKind::Room, p))) {
        let place = among.bodies[body].place;
        let lines = border(among, &piece);
        let spots = among.spots(&piece).into_iter().map(|s| place.point(s[0]));
        let mut bounds = around(lines.iter().flatten().copied().chain(spots), 0.0);
        let size = long(minus(bounds[1], bounds[0]));
        // a ball has no edges, and its places don't reach all around
        bounds = around(bounds, 0.15 * size);
        faults.push(Fault {
            size: Some(size),
            ..of_faces(among, kind, &piece, lines, bounds)
        });
    }
    faults
}

fn of_faces(among: &Among, kind: FaultKind, faces: &[Item], lines: Vec<[V3; 2]>, bounds: [V3; 2]) -> Fault {
    Fault {
        kind,
        objects: vec![among.bodies[faces[0].body].object.clone()],
        parts: faces.iter().map(|f| among.anchor(*f)).collect(),
        size: None,
        many: faces.len(),
        at: middle(bounds),
        bounds,
        lines: lines.into(),
    }
}

/// The edges around these faces, in the world.
fn border(among: &Among, faces: &[Item]) -> Vec<[V3; 2]> {
    let mut lines = vec![];
    for face in faces {
        let place = among.bodies[face.body].place;
        for edge in among.edges(*face) {
            let line = &among.net(*face).edges[edge as usize].line;
            lines.extend(line.windows(2).map(|w| [place.point(w[0]), place.point(w[1])]));
            if lines.len() > LINES {
                lines.truncate(LINES);
                return lines;
            }
        }
    }
    lines
}
