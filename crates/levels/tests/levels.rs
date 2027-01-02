// SPDX-License-Identifier: GPL-3.0-or-later
//! Each patch looks like what it stands for, as near as it says, and nothing is lost on the way.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::copies::{NO_TURN, Turn};
use orrastra_geometry::{Bench, Column, ColumnKind, Cuts, Element, Faces, Geometry};
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_levels::{Levels, Maker, MeshKind};
use orrastra_store::{Budget, Store};

/// Does something in a job, with so much memory for all blocks.
fn work<T: Send + 'static>(memory: u64, what: impl FnOnce(&Bench) -> Result<T> + Send + 'static) -> (T, Store) {
    work_in(memory, |bench, _| what(bench))
}

/// The same, with the folder of the store.
fn work_in<T: Send + 'static>(
    memory: u64,
    what: impl FnOnce(&Bench, &Path) -> Result<T> + Send + 'static,
) -> (T, Store) {
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("orrastra-levels-{}-{number}", std::process::id()));
    let budget = Budget::new(memory);
    let store = Store::new(folder.clone(), false, &budget, 1 << 40, |_| None);
    let jobs = Jobs::new(4, &budget);
    let (send, made) = std::sync::mpsc::channel();
    let of = store.clone();
    let work = move |job: &Arc<Job>| {
        let bench = Bench {
            job: job.clone(),
            store: of,
        };
        what(&bench, &folder)
    };
    jobs.start("", "Test", Urgency::View, work, move |made| send.send(made).unwrap());
    (made.recv().unwrap().unwrap(), store)
}

fn column<T: Element>(bench: &Bench, rows: &Cuts, size: usize, all: Vec<T>) -> Column {
    Column::from_vec(bench, rows, size, all).unwrap()
}

fn height(x: f32, y: f32) -> f32 {
    0.3 * (x * 1.7).sin() * (y * 1.3).cos() + 0.02 * (x * 23.0).sin() * (y * 19.0).sin()
}

/// Hills over 10 by 10 meters, as many squares along each side.
fn hills(bench: &Bench, along: u64) -> Geometry {
    land(bench, along, |[x, y]| [x, y, height(x, y)])
}

/// Where a point of a flat land goes.
type Land = fn([f32; 2]) -> [f32; 3];

/// Squares over 10 by 10 meters, with each point where `there` puts it.
fn land(bench: &Bench, along: u64, there: Land) -> Geometry {
    let side = along + 1;
    let points = Cuts::even(side * side);
    let step = 10.0 / along as f32;
    let place = move |i: u64| there([i % side, i / side].map(|i| i as f32 * step));
    let place = Column::make(bench, &points, 3, move |rows| Ok(rows.flat_map(place).collect())).unwrap();
    let (corners, faces) = (Cuts::even(4 * along * along), Cuts::even(along * along));
    let point = move |i: u64| {
        let (face, corner) = (i / 4, i % 4);
        let first = face % along + face / along * side;
        (first + [0, 1, side + 1, side][corner as usize]) as i64
    };
    let build = Faces {
        point: Column::make(bench, &corners, 1, move |rows| Ok(rows.map(point).collect())).unwrap(),
        start: Column::make(bench, &faces, 1, |rows| Ok(rows.map(|i| 4 * i as i64).collect())).unwrap(),
        closed: Column::make(bench, &faces, 1, |rows| Ok(rows.map(|_| 1u8).collect())).unwrap(),
    };
    Geometry::points(place, points).with_faces(build, corners, faces)
}

/// The triangles of a patch as places, without the hem, which hangs below.
fn triangles(levels: &Levels, patch: usize) -> Vec<[[f64; 3]; 3]> {
    let held = levels.read(patch).unwrap();
    let mesh = held.patch.meshes().find(|m| m.kind == MeshKind::Triangles).unwrap();
    let points = held.points(&mesh);
    let place = |i: u32| std::array::from_fn(|k| held.patch.middle[k] + f64::from(points[i as usize].at[k]));
    let own = held.surface(&mesh).as_chunks::<3>().0;
    own.iter().map(|t| t.map(place)).collect()
}

/// The first patch that stands for several others. Those above it are coarser ones of all of it.
fn split(levels: &Levels) -> usize {
    let mut i = 0;
    while levels.patches[i].finer().len() == 1 {
        i = levels.patches[i].finer().start;
    }
    i
}

/// Each patch is as near to a land of so many squares along each side as it says, and all of that land is there.
fn near(levels: &Levels, along: u64, height: fn(f32, f32) -> f32) {
    let mut all = 0;
    let mut patches = vec![0];
    let mut seen = 0;
    while let Some(i) = patches.pop() {
        let patch = &levels.patches[i];
        seen += 1;
        let own = triangles(levels, i);
        assert!(own.len() <= 6000, "{} triangles in one patch", own.len());
        assert_eq!(patch.finer().is_empty(), patch.is_all());
        // its own surface is near the hills everywhere, so nothing is where nothing was
        let mut area = 0.0;
        // the squares themselves are that far from the hills
        let square = 250.0 / (along * along) as f64;
        for t in &own {
            let at: [f64; 3] = std::array::from_fn(|k| t.iter().map(|p| p[k]).sum::<f64>() / 3.0);
            let off = (at[2] - f64::from(height(at[0] as f32, at[1] as f32))).abs();
            let slack = 2.0 * f64::from(patch.error) + square;
            assert!(off <= slack, "patch {i} is {off} away and says {}", patch.error);
            let [a, b, c] = t.map(|p| [p[0], p[1]]);
            area += ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0;
        }
        // and there is no hole in it
        if i == split(levels) {
            assert!((area - 100.0).abs() < 1.0 + 40.0 * f64::from(patch.error), "{area}");
        }
        for finer in patch.finer() {
            assert!(levels.patches[finer].error <= patch.error);
            patches.push(finer);
        }
        if patch.finer().is_empty() {
            all += own.len() as u64;
        }
    }
    assert_eq!((all, seen), (2 * along * along, levels.patches.len()));
}

#[test]
fn a_patch_is_as_near_as_it_says() {
    const ALONG: u64 = 700; // about a million triangles, 15 heaps
    // less memory than all of it needs
    let (levels, _store) = work(24 << 20, |bench| {
        let hills = Arc::new(hills(bench, ALONG));
        Maker::new().make(bench, &hills)
    });
    near(&levels, ALONG, height);
}

/// What hides the gaps beside finer patches ends near its patch, however coarse that is. In a town it stood above the roofs.
#[test]
fn no_hem_sticks_out() {
    let (levels, _store) = work(1 << 30, |bench| {
        // as high as houses, and as steep
        let house = |[x, y]: [f32; 2]| {
            [
                x,
                y,
                if (x * 2.0) as u32 % 2 == (y * 2.0) as u32 % 2 {
                    1.5
                } else {
                    0.0
                },
            ]
        };
        let town = Arc::new(land(bench, 300, house));
        Maker::new().make(bench, &town)
    });
    assert!(levels.patches.iter().any(|patch| patch.hem > 0 && patch.error > 0.2));
    for (i, patch) in levels.patches.iter().enumerate() {
        let held = levels.read(i).unwrap();
        let size = (0..3)
            .map(|k| (patch.high[k] - patch.low[k]).powi(2))
            .sum::<f32>()
            .sqrt();
        for p in held.patch.meshes().flat_map(|mesh| held.points(&mesh)) {
            let out = (0..3).map(|k| (patch.low[k] - p.at[k]).max(p.at[k] - patch.high[k]));
            let out = out.fold(0.0, f32::max);
            assert!(
                out < 0.03 * size,
                "patch {i} of {size} ends {out} outside, and is {} off",
                patch.error
            );
        }
    }
}

/// Copies of copies: each is there once and keeps its id, and what they are copies of is there once too.
#[test]
fn copies_are_a_tree() {
    const MANY: u64 = 200_000;
    let ((levels, again), _store) = work(1 << 30, |bench| {
        let board = Arc::new(hills(bench, 3));
        let house = |many: u64, thing: Arc<Geometry>| {
            let rows = Cuts::even(many);
            let at = move |i: u64| [i % 500, i / 500, i % 7].map(|x| 20.0 * x as f32);
            let place = Column::make(bench, &rows, 3, move |rows| Ok(rows.flat_map(at).collect())).unwrap();
            let turn: Turn = NO_TURN.map(|row| row.map(|x| 0.5 * x));
            let points = Geometry::points(place, rows);
            let turns = vec![turn; many as usize];
            points.standing_for(bench, vec![thing], vec![0; many as usize], &turns)
        };
        let town = Arc::new(house(MANY, Arc::new(house(40, board)?))?);
        let maker = Maker::new();
        let made = maker.make(bench, &town)?;
        // from the disk, as the next start would find it
        drop(maker);
        Ok((made, Maker::new().make(bench, &town)?))
    });
    for levels in [levels, again] {
        let mut ids = vec![];
        for i in 0..levels.patches.len() {
            let held = levels.read(i).unwrap();
            ids.extend_from_slice(held.ids());
            assert_eq!(held.groups().iter().map(|g| g.many).sum::<u32>(), held.patch.copies);
        }
        ids.sort_unstable();
        assert!(ids.iter().copied().eq(0..MANY as i64), "{} copies", ids.len());
        let house = &levels.things[0];
        let root = split(house);
        assert_eq!((house.patches[root].copies, house.things.len()), (40, 1));
        assert_eq!(triangles(&house.things[0], 0).len(), 18);
        assert!(levels.bytes() < 200 * MANY, "{} bytes", levels.bytes());
    }
}

/// A hand that drags changes how copies look, not where they are, so that is remembered. What comes out is the same.
#[test]
fn a_crowd_is_the_same_whatever_was_there_before() {
    const MANY: u64 = 100_000;
    let ([known, anew], _store) = work(1 << 30, |bench| {
        let board = Arc::new(hills(bench, 1));
        let crowd = |long: f64, there: u64| {
            let rows = Cuts::even(MANY);
            let at = |i: u64| [i * 7919 % MANY % 300, i * 7919 % MANY / 300, 0].map(|x| 20.0 * x as f32);
            let place = Column::make(bench, &rows, 3, move |rows| Ok(rows.flat_map(at).collect()))?;
            let which = (0..MANY).map(|i| if i % 5 < there { 0 } else { -1 }).collect();
            let turns: Vec<Turn> = (0..MANY)
                .map(|i| NO_TURN.map(|row| row.map(|x| x * long * (1.0 + (i % 9) as f64))))
                .collect();
            Geometry::points(place, rows)
                .standing_for(bench, vec![board.clone()], which, &turns)
                .map(Arc::new)
        };
        let maker = Maker::new();
        maker.make(bench, &crowd(0.1, 5)?)?;
        let now = crowd(0.2, 3)?;
        Ok([maker.make(bench, &now)?, Maker::new().make(bench, &now)?])
    });
    assert_eq!(
        known.patches.iter().map(|patch| u64::from(patch.copies)).sum::<u64>(),
        MANY / 5 * 3
    );
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&known.patches),
        bytemuck::cast_slice::<_, u8>(&anew.patches)
    );
    for i in 0..known.patches.len() {
        assert_eq!(
            known.read(i).unwrap().bytes[..],
            anew.read(i).unwrap().bytes[..],
            "patch {i}"
        );
    }
}

#[test]
fn lines_and_dots_grow_fewer() {
    const MANY: u64 = 150_000;
    let (levels, _store) = work(1 << 30, |bench| {
        let points = Cuts::even(2 * MANY);
        let at = |i: u64| {
            let t = i as f32 * 1e-4;
            [t.sin() * t, t.cos() * t, 0.1 * t]
        };
        let place = Column::make(bench, &points, 3, move |rows| Ok(rows.flat_map(at).collect())).unwrap();
        // a long curve through the first half, and the rest alone
        let (corners, faces) = (Cuts::even(MANY), Cuts::even(1));
        let build = Faces {
            point: Column::make(bench, &corners, 1, |rows| Ok(rows.map(|i| i as i64).collect())).unwrap(),
            start: column(bench, &faces, 1, vec![0i64]),
            closed: column(bench, &faces, 1, vec![0u8]),
        };
        let all = Geometry::points(place, points).with_faces(build, corners, faces);
        assert_eq!(all.build.closed.kind, ColumnKind::Yes);
        Maker::new().make(bench, &Arc::new(all))
    });
    let mut ends = [0; 2];
    for (i, patch) in levels.patches.iter().enumerate() {
        let held = levels.read(i).unwrap();
        for mesh in patch.meshes() {
            let many = held.corners(&mesh).len() / mesh.kind as usize;
            assert!(many <= 4096, "{many} in one patch");
            if patch.finer().is_empty() {
                ends[mesh.kind as usize - 1] += many as u64;
            }
        }
    }
    assert_eq!(ends, [MANY, MANY - 1]);
    let root = levels.patches[split(&levels)];
    assert!(root.meshes().count() == 2 && root.error < 1.0, "{}", root.error);

    // a face of two points is a line, and was left out where there was nothing else
    let (levels, _store) = work(1 << 30, |bench| {
        let (points, faces) = (Cuts::even(2), Cuts::even(1));
        let place = column(bench, &points, 3, vec![0.0f32, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let build = Faces {
            point: column(bench, &points, 1, vec![0i64, 1]),
            start: column(bench, &faces, 1, vec![0i64]),
            closed: column(bench, &faces, 1, vec![1u8]),
        };
        let all = Geometry::points(place, points.clone()).with_faces(build, points, faces);
        Maker::new().make(bench, &Arc::new(all))
    });
    let kinds = levels.patches[0].meshes().map(|mesh| mesh.kind as usize);
    assert_eq!(kinds.collect::<Vec<_>>(), [2]);
}

/// Whoever asks for all of it in one piece gets each triangle, and no gap where two patches meet: they round their places on their own.
/// So too where squares of a tenth of a millimeter grow to squares of hundreds of meters, in one mesh: none becomes a line or a point.
#[test]
fn the_whole_has_no_gaps() {
    const ALONG: u64 = 150;
    let lands: [(&str, Land); 2] = [
        ("hills", |[x, y]| [x, y, height(x, y)]),
        ("all sizes", |all| {
            let [x, y] = all.map(|x| 5e-4 * ((x - 5.0) * 3.2).sinh());
            [x, y, 0.0]
        }),
    ];
    for (name, there) in lands {
        let (whole, _store) = work(256 << 20, move |bench| {
            let levels = Maker::new().make(bench, &Arc::new(land(bench, ALONG, there)))?;
            assert!(levels.patches.len() > 10);
            levels.whole()
        });
        let [whole] = &whole[..] else { panic!("only triangles") };
        assert_eq!(whole.corners.len() as u64, 6 * ALONG * ALONG, "{name}");
        let place = |i: u32| whole.points[i as usize].at.map(|x| (x + 0.0).to_bits());
        let mut sides = std::collections::HashMap::new();
        for t in whole.corners.as_chunks::<3>().0 {
            for [a, b] in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
                assert_ne!(place(a), place(b), "{name}");
                let side = [place(a).min(place(b)), place(a).max(place(b))];
                *sides.entry(side).or_insert(0) += 1;
            }
        }
        // only the edge of the land has a side with one triangle
        let alone = sides.values().filter(|many| **many == 1).count();
        assert_eq!(alone as u64, 4 * ALONG, "{name}");
    }
}

/// A frame of a simulation: the same faces with their points elsewhere. Its levels are moved, not made anew, and each patch is still
/// as near as it says. What was made of it for a view at rest is as if no other frame had been there.
#[test]
fn moved_levels_are_as_near_as_they_say() {
    const ALONG: u64 = 300;
    fn later(x: f32, y: f32) -> f32 {
        2.0 + 0.8 * (x * 1.1 + 2.0).cos() * (y * 1.6).sin() + 0.03 * (x * 11.0).sin()
    }
    let ([moved, rest, anew], _store) = work(1 << 30, |bench| {
        let maker = Maker::new();
        let was = Arc::new(hills(bench, ALONG));
        let first = maker.soon(bench, &was)?;
        assert!(!first.moved);
        let now = Arc::new(land(bench, ALONG, |[x, y]| [x, y, later(x, y)]));
        let moved = maker.soon(bench, &now)?;
        Ok([moved, maker.make(bench, &now)?, Maker::new().make(bench, &now)?])
    });
    assert!(moved.moved && !rest.moved);
    near(&moved, ALONG, later);
    // coarse ones are still of use: not all of it has to be drawn from far away
    let root = split(&moved);
    assert!(moved.patches[root].error < 1.0, "{}", moved.patches[root].error);
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&rest.patches),
        bytemuck::cast_slice::<_, u8>(&anew.patches)
    );
    for i in 0..rest.patches.len() {
        assert_eq!(
            rest.read(i).unwrap().bytes[..],
            anew.read(i).unwrap().bytes[..],
            "patch {i}"
        );
    }
}

/// Small pieces, some of which stand larger for the others from far away, go where they went.
#[test]
fn a_moved_crowd_of_pieces_is_where_it_went() {
    const MANY: u64 = 20_000;
    let pieces = |bench: &Bench, up: f32| {
        let (points, faces) = (Cuts::even(4 * MANY), Cuts::even(MANY));
        let at = move |i: u64| {
            let (piece, corner) = (i / 4, i % 4);
            let x = (piece % 200) as f32 + 0.3 * (corner % 3 > 0) as u8 as f32;
            [x, (piece / 200) as f32, up + 0.3 * (corner / 2) as f32]
        };
        let build = Faces {
            point: Column::make(bench, &points, 1, |rows| Ok(rows.map(|i| i as i64).collect())).unwrap(),
            start: Column::make(bench, &faces, 1, |rows| Ok(rows.map(|i| 4 * i as i64).collect())).unwrap(),
            closed: Column::make(bench, &faces, 1, |rows| Ok(rows.map(|_| 1u8).collect())).unwrap(),
        };
        let place = Column::make(bench, &points, 3, move |rows| Ok(rows.flat_map(at).collect())).unwrap();
        Arc::new(Geometry::points(place, points.clone()).with_faces(build, points, faces))
    };
    let (levels, _store) = work(1 << 30, move |bench| {
        let (maker, was) = (Maker::new(), pieces(bench, 0.0));
        let _first = maker.make(bench, &was)?;
        maker.soon(bench, &pieces(bench, 50.0))
    });
    assert!(levels.moved && levels.patches.len() > 10);
    for i in 0..levels.patches.len() {
        for at in triangles(&levels, i).as_flattened() {
            // the largest of them are some meters tall
            assert!((49.9..70.0).contains(&at[2]), "patch {i}: {at:?}");
        }
    }
}

/// Nobody makes an earlier frame again, so when the disk lost it, those after it are made without it.
#[test]
fn a_lost_frame_does_not_hold_up_the_next() {
    fn damage(folder: &Path) -> std::io::Result<u64> {
        let mut many = 0;
        for one in std::fs::read_dir(folder)? {
            // of the file itself: Windows lists one that is still open as empty
            let path = one?.path();
            let about = std::fs::metadata(&path)?;
            if about.is_dir() {
                many += damage(&path)?;
            } else {
                let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
                std::io::Write::write_all(&mut file, &vec![7; about.len() as usize])?;
                many += about.len();
            }
        }
        Ok(many)
    }
    let (many, _store) = work_in(300 << 10, |bench, folder| {
        let frame = |i: usize| {
            const UP: [Land; 4] = [
                |[x, y]| [x, y, height(x, y)],
                |[x, y]| [x, y, 1.0 + height(x, y)],
                |[x, y]| [x, y, 2.0 + height(x, y)],
                |[x, y]| [x, y, 3.0 + height(x, y)],
            ];
            Arc::new(land(bench, 130, UP[i]))
        };
        let (maker, was) = (Maker::new(), frame(0));
        let _first = maker.make(bench, &was)?;
        assert!(maker.soon(bench, &frame(1))?.moved);
        // these push the first one out of memory
        let _others = [hills(bench, 200), hills(bench, 210)];
        let many = damage(folder)?;
        for i in [2, 3] {
            // it shares its faces with the lost one. What is found lost of its own is made again, as the nodes do
            let next = (0..20).find_map(|_| maker.soon(bench, &frame(i)).ok());
            let next = next.expect("the lost frame is still asked for");
            near(
                &next,
                130,
                [|x, y| 2.0 + height(x, y), |x, y| 3.0 + height(x, y)][i - 2],
            );
        }
        Ok(many)
    });
    assert!(many > 300 << 10, "only {many} bytes were on the disk");
}

/// Two points in one place are one in a patch. Once they went apart, a patch that was only moved would hold them together.
#[test]
fn points_that_part_are_not_held_together() {
    let two = |bench: &Bench, up: f32, apart: f32| {
        let (points, faces) = (Cuts::even(6), Cuts::even(2));
        let place = [
            [0.0f32, 0.0, up],
            [1.0, 0.0, up],
            [0.0, 1.0, up],
            [1.0, 0.0, up + apart],
            [1.0, 1.0, up + apart],
            [0.0, 1.0, up + apart],
        ];
        let build = Faces {
            point: column(bench, &points, 1, (0..6i64).collect()),
            start: column(bench, &faces, 1, vec![0i64, 3]),
            closed: column(bench, &faces, 1, vec![1u8; 2]),
        };
        let place = column(bench, &points, 3, place.concat());
        Arc::new(Geometry::points(place, points.clone()).with_faces(build, points, faces))
    };
    let ([apart, together], _store) = work(1 << 30, move |bench| {
        let (maker, was) = (Maker::new(), two(bench, 0.0, 0.0));
        let _first = maker.make(bench, &was)?;
        let together = maker.soon(bench, &two(bench, 1.0, 0.0))?;
        Ok([maker.soon(bench, &two(bench, 0.0, 0.5))?, together])
    });
    assert!(!apart.moved && together.moved);
    let tall = apart.bounds().unwrap()[1][2];
    assert!(tall > 0.49, "{tall}");
}
