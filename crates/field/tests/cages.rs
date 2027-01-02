// SPDX-License-Identifier: GPL-3.0-or-later
//! Cages: solids of points and flat faces, which may go through each other.

#[allow(dead_code)]
mod dice;

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::Arc;

use dice::{Dice, block, shape};
use orrastra_field::{
    Belt, Cage, CageFace, CagePoint, Contour, Eye, Face, Gauge, Kinds, NetMaker, Operation, Parted, Pulled, Raise,
    Seam, Shape, ShapeKind, Standing, Twin, add, cross, dot, long, scale, sub, unit,
};

type P3 = [f64; 3];

/// Every face as triangles, by its flat pieces. Those of a box that was pulled at are convex.
fn triangles(cage: &Cage) -> Vec<[P3; 3]> {
    let flats = cage.faces.iter().flat_map(|f| f.flats());
    let of = |flat: &Vec<u32>| -> Vec<[P3; 3]> {
        let at = |i: usize| cage.points[flat[i] as usize].at;
        (2..flat.len()).map(|i| [at(0), at(i - 1), at(i)]).collect()
    };
    flats.flat_map(of).collect()
}

/// How often the surface goes round a place, by what each triangle fills of what is seen from there.
fn goes_round(all: &[[P3; 3]], p: P3) -> f64 {
    let filled = all.iter().map(|t| {
        let [a, b, c] = t.map(|q| {
            let to = sub(q, p);
            scale(to, 1.0 / long(to))
        });
        2.0 * dot(a, cross(b, c)).atan2(1.0 + dot(a, b) + dot(b, c) + dot(c, a))
    });
    filled.sum::<f64>() / (4.0 * PI)
}

#[test]
fn inside_is_where_the_surface_goes_round() {
    let mut dice = Dice(4);
    let (mut crossed, mut wrong) = (0, vec![]);
    for i in 0..400 {
        let half = [0; 3].map(|_| dice.roll(0.2, 1.0));
        let cage = Arc::new(dice.cage(half, [0.0; 3]));
        let all = triangles(&cage);
        crossed += usize::from(!cage.crossings.is_empty());
        let gauge = Gauge::new(&shape(ShapeKind::Cage(cage)));
        let mut probe = gauge.probe();
        for _ in 0..200 {
            // anywhere, and close to the surface
            let t = all[dice.of(all.len() as u32) as usize];
            let (u, v) = (dice.roll(0.0, 1.0), dice.roll(0.0, 1.0));
            let on = add(
                t[0],
                scale(add(scale(sub(t[1], t[0]), 1.0 - v), scale(sub(t[2], t[0]), v)), u),
            );
            let p = match dice.of(2) {
                0 => dice.place(2.0),
                _ => add(on, dice.place(0.01)),
            };
            let (v, round) = (probe.value(p), goes_round(&all, p));
            if (v < 0.0) != (round.round() != 0.0) && v.abs() > 1e-9 {
                wrong.push(format!("cage {i}: {v} at {p:?}, and round it {round:.3}"));
            }
            // the way to the surface is as long as it says: nothing is nearer, and something is there
            let near = long(probe.normal(p, 1e-7));
            let q = sub(p, scale(probe.normal(p, 1e-7), v));
            if near > 0.5 && probe.value(q).abs() > 1e-5 + 1e-3 * v.abs() {
                let far = probe.value(q);
                wrong.push(format!("cage {i}: {v} at {p:?} leads to {q:?}, where it is {far}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(5)]
    );
    assert!((80..320).contains(&crossed), "{crossed} of them go through themselves");
}

#[test]
fn a_cage_of_a_box_is_the_box() {
    let (points, faces) = Cage::block([0.5, 0.3, 0.2], [0.0; 3]);
    let cage = Gauge::new(&shape(ShapeKind::Cage(Arc::new(Cage::new(points, faces)))));
    let solid = Gauge::new(&shape(ShapeKind::Pulled(block([0.5, 0.3, 0.2]))));
    let (mut a, mut b, mut dice) = (cage.probe(), solid.probe(), Dice(7));
    for _ in 0..2000 {
        let p = dice.place(0.9);
        assert!((a.value(p) - b.value(p)).abs() < 1e-12, "{p:?}");
    }
}

#[test]
fn a_fold_goes_the_way_it_should() {
    for (up, out) in [(0.3, true), (0.3, false), (-0.1, true), (-0.1, false)] {
        let (mut points, mut faces) = Cage::block([0.5; 3], [0.0; 3]);
        points[7].at[2] += up;
        faces.iter_mut().for_each(|face| face.fold(&points, out));
        let folded: Vec<_> = faces.iter().filter(|f| !f.flats.is_empty()).map(|f| &*f.id).collect();
        assert_eq!(folded, ["+z"], "the faces beside it stay flat");
        let top = Gauge::new(&shape(ShapeKind::Cage(Arc::new(Cage::new(points, faces)))));
        // over the middle of the top, which lies on one diagonal or the other
        let hit = top
            .probe()
            .hit([0.0, 0.0, 3.0], [0.0, 0.0, -1.0], 9.0)
            .expect("it is there");
        let lies_on_corner = (hit.at[2] - (0.5 + 0.5 * up)).abs() < 1e-6;
        assert_eq!(lies_on_corner, out == (up > 0.0), "{up} {out}: {:?}", hit.at);
    }
}

/// Every move of the hand makes the surface anew. It took 11 seconds when each triangle was asked about on its own.
#[test]
fn a_large_cage_is_quick() {
    const N: usize = 32;
    let mut dice = Dice(4);
    let (mut ids, mut points, mut faces) = (HashMap::new(), vec![], vec![]);
    for (axis, side, i, k) in (0..6 * N * N).map(|n| (n % 3, n / 3 % 2 * N, n / 6 % N, n / 6 / N)) {
        let mut round = [(i, k), (i + 1, k), (i + 1, k + 1), (i, k + 1)].map(|(u, v)| {
            let mut at = [side; 3];
            (at[(axis + 1) % 3], at[(axis + 2) % 3]) = (u, v);
            *ids.entry(at).or_insert_with(|| {
                let off = dice.place(0.2);
                points.push(CagePoint {
                    id: points.len().to_string().into(),
                    at: [0, 1, 2].map(|j| (at[j] as f64 + off[j]) / N as f64),
                });
                points.len() as u32 - 1
            })
        });
        if side == 0 {
            round.reverse();
        }
        let [a, b, c, d] = round;
        faces.push(CageFace {
            id: faces.len().to_string().into(),
            around: round.into(),
            flats: vec![vec![a, b, c], vec![a, c, d]],
        });
    }
    let began = std::time::Instant::now();
    let cage = Cage::new(points, faces);
    assert!(began.elapsed().as_secs() < 2, "{:?}", began.elapsed()); // 0.1 on a cloud machine
    assert!(cage.crossings.is_empty());
}

/// From a meter away, this way out.
fn looks_at(at: P3, out: P3) -> Eye {
    let right = unit(cross(out, [0.3, 0.1, 1.0]));
    Eye {
        from: add(at, out),
        right: scale(right, 2000.0),
        up: scale(cross(out, right), 2000.0),
        ahead: scale(out, -1.0),
        flat: false,
    }
}

/// A box with loops cut through it, and what of them there is to grab.
#[test]
fn a_loop_cut_gives_edges_and_changes_nothing() {
    let half = [0.5, 0.3, 0.2];
    let (points, faces) = Cage::block(half, [0.0; 3]);
    let mut cut = Parted::new(points, faces);
    // along X twice, then along Y once, across the first two
    for (edge, shares) in [([0, 1], vec![0.25, 0.5]), ([0, 2], vec![0.5])] {
        let belt = Belt::of(&cut.faces, edge).unwrap();
        assert!(belt.closed);
        cut.loops(&belt, &vec![shares; belt.edges.len()]);
    }
    let cage = Arc::new(Cage::new(cut.points, cut.faces));
    assert!(cage.crossings.is_empty());
    // 3 by 2 on two sides, 3 on two and 2 on two
    assert_eq!(cage.faces.len(), 22);
    let cut = shape(ShapeKind::Cage(cage));
    let solid = Gauge::new(&shape(ShapeKind::Pulled(block(half))));
    let gauge = Gauge::new(&cut);
    let (mut a, mut b, mut dice) = (gauge.probe(), solid.probe(), Dice(7));
    for _ in 0..2000 {
        let p = dice.place(0.9);
        assert!((a.value(p) - b.value(p)).abs() < 1e-12, "{p:?}");
    }
    let twin = Arc::new(Twin::new(&cut));
    let maker = NetMaker::new(&twin);
    let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
    assert_eq!([net.faces.len(), net.edges.len(), net.points.len()], [22, 44, 24]);
    assert!(net.faces.iter().all(|f| f.edges.len() == 4 && f.flush.is_empty()));
    let all: f64 = net.faces.iter().map(|f| f.area.unwrap()).sum();
    assert!((all - 2.0 * (1.0 * 0.6 + 1.0 * 0.4 + 0.6 * 0.4)).abs() < 1e-9, "{all}");
    // each is found again by its name, and a pointer finds it too
    for part in net.edges.iter().map(|e| &e.is).chain(net.points.iter().map(|p| &p.is)) {
        let Standing::Here(found) = twin.stands(&part.handle, part.on, part.rest) else {
            panic!("{part:?} is not there");
        };
        assert!(long(sub(found.at, part.at)) < 1e-6, "{part:?}");
        let out = part.out.iter().fold([0.0; 3], |a, b| add(a, *b));
        let eye = looks_at(part.at, scale(out, 1.0 / long(out)));
        let under = twin.under(&eye, [0.0; 2], 8.0, Kinds::ALL);
        assert!(under.iter().any(|u| u.handle == part.handle), "{part:?}: {under:?}");
    }
    // a face alone is bounded by its own four sides
    let face = &net.faces[0].is;
    let rims = twin.rims(&face.handle.of[0], face.rest, face.at, &[]).unwrap().unwrap();
    assert_eq!((rims.all.len(), rims.all[0].points.len()), (1, 4));
}

/// The line of a loop is there only where the solid has its surface: not over a pocket, and not past a bevel. Picked by its middle, it
/// stays picked beside the pocket.
#[test]
fn a_loop_ends_where_a_later_step_took_the_surface() {
    let (points, faces) = Cage::block([0.5; 3], [0.0; 3]);
    let mut cut = Parted::new(points, faces);
    let belt = Belt::of(&cut.faces, [0, 1]).unwrap();
    cut.loops(&belt, &vec![vec![0.5]; belt.edges.len()]);
    let whole = shape(ShapeKind::Cage(Arc::new(Cage::new(cut.points, cut.faces))));
    assert_eq!(whole.partings().len(), 4);
    let pocket = shape(ShapeKind::Pulled(Pulled {
        outline: Contour::Circle,
        at: [0.0, 0.0, 0.5],
        half: [0.2; 2],
        tall: 0.1,
        ..block([1.0; 3])
    }));
    // leaves 0.1 of each side at the edge between +y and +z
    let bevel = shape(ShapeKind::HalfSpace {
        normal: [0.0, -(0.5f64.sqrt()), -(0.5f64.sqrt())],
        offset: -0.9 * 0.5f64.sqrt(),
    });
    let made = shape(ShapeKind::Joined {
        a: whole.clone(),
        b: vec![pocket, bevel],
        how: Operation::Subtract,
        seam: Seam::SHARP,
    });
    let mut ends: Vec<[f64; 2]> = made
        .partings()
        .into_iter()
        .filter(|(_, out)| out[2] > 0.5)
        .map(|(ends, _)| {
            let [a, b] = ends.map(|p| p[1]);
            [a.min(b), a.max(b)]
        })
        .collect();
    ends.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let want = [[-0.5, -0.2], [0.2, 0.4]];
    assert_eq!(ends.len(), 2, "{ends:?}");
    for (is, want) in ends.iter().flatten().zip(want.iter().flatten()) {
        assert!((is - want).abs() < 1e-4, "{ends:?}");
    }
    let under = Twin::new(&whole).under(&looks_at([0.0, 0.0, 0.5], [0.0, 0.0, 1.0]), [0.0; 2], 8.0, Kinds::ALL);
    let edge = under
        .iter()
        .find(|u| u.handle.of.len() == 2)
        .expect("the loop is there");
    let Standing::Here(found) = Twin::new(&made).shows(&edge.handle, edge.on, edge.rest) else {
        panic!("it is lost");
    };
    assert!((found.at[2] - 0.5).abs() < 1e-6 && found.at[1].abs() > 0.2, "{found:?}");
}

/// A file can hold a shape that is the one before it twice, sixty times over. Looking for its lines went through each of them.
#[test]
fn a_shape_made_of_itself_has_its_lines_once() {
    let (points, faces) = Cage::block([0.5; 3], [0.0; 3]);
    let mut cut = Parted::new(points, faces);
    let belt = Belt::of(&cut.faces, [0, 1]).unwrap();
    cut.loops(&belt, &vec![vec![0.5]; belt.edges.len()]);
    let mut made = shape(ShapeKind::Cage(Arc::new(Cage::new(cut.points, cut.faces))));
    for _ in 0..60 {
        made = shape(ShapeKind::Joined {
            a: made.clone(),
            b: vec![made],
            how: Operation::Union,
            seam: Seam::SHARP,
        });
    }
    assert_eq!(made.partings().len(), 4);
}

/// What takes all pieces of a face gets it as it was, and a round hole through the lines between them is one circle.
#[test]
fn pieces_of_a_face_go_as_one() {
    let (points, faces) = Cage::block([0.5, 0.3, 0.2], [0.0; 3]);
    let mut cut = Parted::new(points, faces);
    for edge in [[0, 1], [0, 2]] {
        let belt = Belt::of(&cut.faces, edge).unwrap();
        cut.loops(&belt, &vec![vec![0.5]; belt.edges.len()]);
    }
    let with: Vec<Face> = cut
        .faces
        .iter()
        .filter(|f| f.id.starts_with("+z"))
        .map(|f| Face {
            by: "cage".into(),
            solid: 0,
            side: f.id.to_string(),
            copies: vec![],
        })
        .collect();
    assert_eq!(with.len(), 4);
    let cage = Shape::new(
        ShapeKind::Cage(Arc::new(Cage::new(cut.points, cut.faces))),
        &"cage".into(),
    );
    let drill = Pulled {
        outline: Contour::Circle,
        ..block([0.1, 0.1, 1.0])
    };
    let drill = Shape::new(ShapeKind::Pulled(drill), &"drill".into());
    let made = Shape::new(
        ShapeKind::Joined {
            a: cage,
            b: vec![drill],
            how: Operation::Subtract,
            seam: Seam::SHARP,
        },
        &"cut".into(),
    );
    let on = [0.3, 0.2, 0.2];
    let all = made.rims(&with[0], on, on, &with).unwrap();
    assert_eq!(all.all.len(), 2);
    // the walls beside it have two pieces each
    assert_eq!(all.all[0].points.len(), 8);
    assert!((all.all[1].circle.unwrap().1 - 0.1).abs() < 1e-9);
    // and one of them alone has a quarter of it
    let one = made.rims(&with[0], on, on, &[]).unwrap();
    assert_eq!(one.all.len(), 1);
    assert!(one.all[0].points.len() > 10 && one.all[0].circle.is_none());
}

/// Faces that go out or in one after the other, with a rim and without, each leave just what a prism over the face adds or takes away,
/// however the walls lean. What can't be made so is said, and changes nothing.
#[test]
fn faces_go_out_and_in_as_a_prism_would() {
    let (mut made, mut stopped) = (0, 0);
    for i in 0..1500 {
        let mut dice = Dice(1000 + i);
        // six planes that lean a little, and the corners where they meet
        let planes: Vec<(P3, f64)> = (0..6)
            .map(|k| {
                let mut way = [0; 3].map(|_| if i % 2 == 0 { 0.0 } else { dice.roll(-0.3, 0.3) });
                way[k / 2] = if k % 2 == 0 { 1.0 } else { -1.0 };
                (unit(way), dice.roll(0.3, 0.6))
            })
            .collect();
        let (mut points, faces) = Cage::block([1.0; 3], [0.0; 3]);
        for (n, point) in points.iter_mut().enumerate() {
            let [a, b, c] = [0, 1, 2].map(|k| planes[2 * k + usize::from(n >> k & 1 == 0)]);
            let much = dot(a.0, cross(b.0, c.0));
            let sum = add(
                scale(cross(b.0, c.0), a.1),
                add(scale(cross(c.0, a.0), b.1), scale(cross(a.0, b.0), c.1)),
            );
            point.at = scale(sum, 1.0 / much);
        }
        let mut was = Parted::new(points, faces);
        for turn in 0..5 {
            let face = dice.of(was.faces.len() as u32);
            let old = &was.faces[face as usize];
            let out = unit(old.normal(&was.points));
            let around: Vec<P3> = old.around.iter().map(|p| was.points[*p as usize].at).collect();
            let rim = if dice.of(2) == 0 { 0.0 } else { dice.roll(0.01, 0.1) };
            let rim = rim.min(0.9 * was.room(&[face], true));
            let far = dice.roll(-0.35, 0.35);
            let how = Raise {
                far,
                inset: rim,
                together: true,
            };
            let mut now = was.clone();
            if now.raise(&[face], how).is_none() {
                stopped += 1;
                assert!(far < 0.0);
                continue;
            }
            made += 1;
            let here = format!("{i}, {turn}: {}, rim {rim}, far {far}", old.id);
            let all: HashSet<[u32; 2]> = now.faces.iter().flat_map(|f| f.edges()).collect();
            assert!(all.iter().all(|[a, b]| all.contains(&[*b, *a])), "{here}: a hole");
            assert!(now.faces.iter().all(|f| f.flats.is_empty()), "{here}: folded");
            // how often each goes round a place: where parts overlap, what is taken from one is still filled by the other
            let [before, after] = [&was, &now].map(|one| triangles(&Cage::new(one.points.clone(), one.faces.clone())));
            for _ in 0..100 {
                let p = match dice.of(2) {
                    0 => dice.place(0.9),
                    _ => {
                        let corner = around[dice.of(around.len() as u32) as usize];
                        add(add(corner, scale(out, dice.roll(-0.4, 0.4))), dice.place(0.3))
                    }
                };
                let high = dot(out, sub(p, around[0]));
                // how often the outline goes round it, seen from over the face, and how far its lines are
                let (mut turns, mut off) = (0.0, f64::INFINITY);
                for (k, a) in around.iter().enumerate() {
                    let flat = |q: P3| sub(sub(q, p), scale(out, dot(out, sub(q, p))));
                    let (a, b) = (flat(*a), flat(around[(k + 1) % around.len()]));
                    turns += dot(out, cross(a, b)).atan2(dot(a, b));
                    let side = sub(b, a);
                    let share = (-dot(a, side) / dot(side, side)).clamp(0.0, 1.0);
                    off = off.min(long(add(a, scale(side, share))));
                }
                let is_over = turns > 3.0;
                // a rim has sharp corners where the outline goes in, and not round ones
                let is_corner = around.len() > 4 && rim > 0.0 && is_over && off > rim && off < 1.5 * rim;
                let near = [off - rim, high, high - far].map(f64::abs);
                if near.into_iter().fold(f64::INFINITY, f64::min) < 1e-5 || is_corner {
                    continue;
                }
                let is_within = is_over && off > rim && high * far > 0.0 && high.abs() < far.abs();
                let [then, v] = [&before, &after].map(|all| goes_round(all, p).round());
                let asked = match (is_within, far > 0.0) {
                    (true, true) => then + 1.0,
                    (true, false) => (then - 1.0).max(0.0),
                    _ => then,
                };
                assert!(v == asked, "{here}, at {p:?}: {v} times and not {asked}");
            }
            was = now;
        }
    }
    assert!(made > 5000, "{made} made, {stopped} stopped");
}

/// What goes in on a shape that was worked on before: a strip beside a rim, the side of a knob, and a piece of a side through to the back.
#[test]
fn what_goes_in_ends_where_the_shape_does() {
    let raise = |one: &mut Parted, id: &str, far: f64, inset: f64| {
        let face = one.faces.iter().position(|f| *f.id == *id).unwrap() as u32;
        let together = true;
        one.raise_most(&[face], Raise { far, inset, together })
    };
    let block = || {
        let (points, faces) = Cage::block([0.5, 0.4, 0.3], [0.0; 3]);
        Parted::new(points, faces)
    };
    let find = |one: &Parted, is_it: &dyn Fn(P3) -> bool| -> Arc<str> {
        let at = |p: &u32| one.points[*p as usize].at;
        let all = |f: &&CageFace| f.id.starts_with("+x~") && f.around.iter().map(at).all(is_it);
        one.faces.iter().find(all).unwrap().id.clone()
    };
    // the corner that the strip left is none of the side below it any more, and a rim there has room
    let mut one = block();
    raise(&mut one, "+x", 0.0, 0.05);
    let strip = find(&one, &|p| p[2] < -0.2);
    assert_eq!(raise(&mut one, &strip, -0.1, 0.0), Some(1.0));
    let side = one.faces.iter().position(|f| *f.id == *"-z").unwrap();
    assert_eq!(one.faces[side].around.len(), 4);
    assert!(one.room(&[side as u32], true) > 0.3);
    // a knob 0.2 high goes until nothing is left of it
    let mut one = block();
    raise(&mut one, "+x", 0.3, 0.2);
    let top = find(&one, &|p| p[0] > 0.49 && (p[2] - 0.1).abs() < 1e-9);
    let share = raise(&mut one, &top, -0.25, 0.0).unwrap();
    assert!((share - 0.8).abs() < 1e-3, "{share}");
    // loops all around leave a piece at the back that is just as large
    let mut one = block();
    for edge in [[0, 2], [0, 4]] {
        let belt = Belt::of(&one.faces, edge).unwrap();
        one.loops(&belt, &vec![vec![0.3, 0.7]; belt.edges.len()]);
    }
    let middle = find(&one, &|p| p[0] > 0.49 && p[1].abs() < 0.2 && p[2].abs() < 0.2);
    let share = raise(&mut one, &middle, -1.5, 0.0).unwrap();
    assert!((share - 1.0 / 1.5).abs() < 1e-3, "{share}");
}

/// Faces of a cage of chance, folded and crossing ones too, and several that meet: each goes as far out as was said and the surface stays
/// closed. A rim is as wide as was said along every side.
#[test]
fn faces_that_meet_go_equally_far() {
    let mut dice = Dice(11);
    let mut made = 0;
    for i in 0..400 {
        let cage = if i % 2 == 0 {
            let (points, faces) = Cage::block([0.5, 0.4, 0.3], [0.0; 3]);
            Cage::new(points, faces)
        } else {
            dice.cage([0.5, 0.4, 0.3], [0.0; 3])
        };
        let many = 1 + dice.of(3);
        let picked: Vec<u32> = (0..6).filter(|f| (f + i / 2) % 6 < many).collect();
        let (far, together) = (dice.roll(0.02, 0.3), dice.of(3) > 0);
        let inset = if dice.of(2) == 0 { 0.0 } else { dice.roll(0.01, 0.4) };
        let was = Parted::new(cage.points.clone(), cage.faces.clone());
        let room = was.room(&picked, together);
        let mut now = was.clone();
        let how = Raise { far, inset, together };
        if now.raise(&picked, how).is_none() {
            assert!(i % 2 == 1, "{i}: a box has no face that can't go");
            continue;
        }
        made += 1;
        let all: Vec<[u32; 2]> = now.faces.iter().flat_map(|f| f.edges()).collect();
        assert!(all.iter().all(|[a, b]| all.contains(&[*b, *a])), "{i} has a hole");
        assert!(now.points.iter().flat_map(|p| p.at).all(f64::is_finite));
        if i % 2 == 1 {
            continue;
        }
        let rim = inset.min(room);
        let at = |p: &u32| now.points[*p as usize].at;
        for f in &picked {
            let (old, new) = (&was.faces[*f as usize], &now.faces[*f as usize]);
            let (out, on) = (unit(old.normal(&was.points)), was.points[old.around[0] as usize].at);
            let high = |p: &u32| dot(out, sub(at(p), on));
            assert!(new.around.iter().all(|p| (high(p) - far).abs() < 1e-9), "{i}");
            for [a, b] in old.edges() {
                let other = |g: &u32| was.faces[*g as usize].edges().any(|e| e == [b, a]);
                let is_inner = together && picked.iter().any(other);
                let [a, b] = [a, b].map(|p| was.points[p as usize].at);
                let into = unit(cross(out, sub(b, a)));
                let within = new.around.iter().map(|p| dot(into, sub(at(p), a)));
                let least = within.fold(f64::INFINITY, f64::min);
                // over an edge between two of them they grow into the corner
                let asked = if is_inner { -far } else { rim };
                assert!((least - asked).abs() < 1e-9, "{i}: {least} and not {asked}");
            }
        }
    }
    assert!(made > 300, "{made}");
}
