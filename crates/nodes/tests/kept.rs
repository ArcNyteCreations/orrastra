// SPDX-License-Identifier: GPL-3.0-or-later
//! Results on the disk: they are there the next time, and nothing that happens to them there gives a wrong result.

mod works;

use std::collections::HashSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use orrastra_geometry::{Column, Domain, Formula};
use orrastra_nodes::{Data, NodeCode, Sort, Want, Wrong};
use orrastra_scene::Scene;
use orrastra_store::{Budget, Drive, Store};

use works::{Works, bytes_of, node, want, wire};

/// A node that takes a second and moves points, one for each test, so each counts its own.
macro_rules! slow {
    ($count:ident, $codes:ident) => {
        static $count: AtomicUsize = AtomicUsize::new(0);
        static $codes: &[NodeCode] = &[
            NodeCode {
                of: "attribute_create",
                version: 1,
                reads: &[],
                sort: Sort::Rows,
                work: |call| {
                    $count.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(1100));
                    let place = Formula::place() * Formula::number(1.5);
                    let moved = call
                        .geometry("geometry")?
                        .set(call.bench, Domain::Point, &[("P", place)], None)?;
                    Ok(vec![moved.into()])
                },
            },
            // and one that reads all there is
            NodeCode {
                of: "attribute_delete",
                version: 1,
                reads: &[],
                sort: Sort::Rows,
                work: |call| {
                    let geometry = call.geometry("geometry")?;
                    geometry.blocks().try_for_each(|block| block.read().map(drop))?;
                    Ok(vec![geometry.into_owned().into()])
                },
            },
        ];
    };
}

fn scene(rows: i64) -> Scene {
    let mut scene = Scene::new();
    let size = [("rows", rows.into()), ("columns", 1000.into())];
    node(&mut scene, "grid", "grid", size);
    node(&mut scene, "slow", "attribute_create", []);
    node(
        &mut scene,
        "last",
        "value_position_set",
        [("offset", [1.0, 2.0, 3.0].into())],
    );
    wire(&mut scene, "grid.geometry", "slow.geometry");
    wire(&mut scene, "slow.geometry", "last.geometry");
    scene
}

/// Waits until something is kept that was not `seen` in the folder before, and all that is kept with it.
fn until_kept(works: &Works, seen: &mut HashSet<Vec<u8>>) {
    let began = Instant::now();
    let keys = || {
        let logs = files(&works.folder, "results")
            .into_iter()
            .filter_map(|log| fs::read(log).ok());
        logs.flat_map(|log| {
            log.as_chunks::<80>()
                .0
                .iter()
                .map(|entry| entry[..32].to_vec())
                .collect::<Vec<_>>()
        })
    };
    while keys().all(|key| seen.contains(&key)) || works.jobs.now().iter().any(|job| &*job.name == "Keeping results") {
        assert!(began.elapsed() < Duration::from_secs(20), "it was never kept");
        std::thread::sleep(Duration::from_millis(10));
    }
    seen.extend(keys());
}

/// As the program does it.
fn close(works: &Works) {
    works.jobs.end();
    works.store.close();
}

fn files(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().map(|e| e.unwrap().path());
    all.filter(|p| p.extension().is_some_and(|e| e == ending)).collect()
}

#[test]
fn a_heavy_scene_is_there_again() {
    slow!(MADE, CODES);
    let folder = tempfile::tempdir().unwrap();
    let start = || Works::in_folder(folder.path(), true, 4, 1 << 30, CODES);
    let scene = scene(300);
    let first = start();
    first.want(&scene, vec![want("last")], orrastra_jobs::Urgency::View);
    let right = bytes_of(&first, "last");
    until_kept(&first, &mut HashSet::new());
    // as it is on the disk when the program breaks at this moment, or the PC goes off
    let broken = tempfile::tempdir().unwrap();
    for entry in fs::read_dir(folder.path()).unwrap() {
        let from = entry.unwrap().path();
        fs::copy(&from, broken.path().join(from.file_name().unwrap())).unwrap();
    }
    close(&first);
    let after = Works::in_folder(broken.path(), true, 4, 1 << 30, CODES);
    after.want(&scene, vec![want("last")], orrastra_jobs::Urgency::View);
    assert!(bytes_of(&after, "last") == right);
    assert_eq!(MADE.load(Ordering::Relaxed), 1);

    // the next time, also for its box and for what comes after it
    let next = start();
    let wants = vec![
        want("last"),
        Want {
            node: "slow".into(),
            facts: true,
        },
    ];
    next.want(&scene, wants, orrastra_jobs::Urgency::View);
    assert!(bytes_of(&next, "last") == right);
    assert_eq!(MADE.load(Ordering::Relaxed), 1, "it was worked out again");
    close(&next);

    // whatever byte is wrong, what comes out is right
    for (turn, step) in [(0, 1009), (1, 1 << 21)] {
        for pack in files(folder.path(), "pack") {
            let mut bytes = fs::read(&pack).unwrap();
            bytes.iter_mut().skip(9 + turn).step_by(step).for_each(|b| *b ^= 4);
            fs::write(&pack, bytes).unwrap();
        }
        let damaged = start();
        damaged.want(&scene, vec![want("last")], orrastra_jobs::Urgency::View);
        assert!(bytes_of(&damaged, "last") == right, "turn {turn}");
        close(&damaged);
    }
    assert!(MADE.load(Ordering::Relaxed) > 1, "nobody noticed");
}

/// Copies, groups, text, and geometry by name: whatever a result has is there the next time.
#[test]
fn nothing_of_a_result_is_left_out() {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    static CODES: &[NodeCode] = &[NodeCode {
        of: "attribute_create",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            MADE.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1100));
            let mut geometry = call.with_copies("geometry")?.clone();
            let cuts = geometry.points.cuts.clone();
            let words = |rows: Range<u64>| Ok(rows.map(|i| "ab".repeat(i as usize % 7).into()).collect());
            geometry.points.set("words", Column::texts(call.bench, &cuts, words)?);
            let odd = Column::make(call.bench, &cuts, 1, |rows| Ok(rows.map(|i| i as u8 % 2).collect()))?;
            geometry.points.set_group("odd", odd);
            let all = vec![
                ("copies".into(), geometry.clone().into()),
                ("nothing".into(), Data::Nothing),
                ("objects".into(), Data::Objects(geometry.into())),
            ];
            Ok(vec![Data::Bundle(all.into())])
        },
    }];
    let folder = tempfile::tempdir().unwrap();
    let start = || Works::in_folder(folder.path(), true, 4, 1 << 30, CODES);
    let mut scene = Scene::new();
    node(&mut scene, "places", "grid", [("rows", 50.into())]);
    node(&mut scene, "box", "box_mesh", []);
    node(&mut scene, "copies", "instance_on_points", []);
    node(&mut scene, "slow", "attribute_create", []);
    wire(&mut scene, "places.geometry", "copies.points");
    wire(&mut scene, "box.geometry", "copies.things");
    wire(&mut scene, "copies.geometry", "slow.geometry");
    let look = |works: &Works| {
        let results = works.work(&scene, ["slow"]);
        let Data::Bundle(all) = &results.all[&want("slow")].data.as_ref().unwrap()[0] else {
            panic!("no bundle")
        };
        let seen = |(name, data): &(Arc<str>, Data)| {
            let (kind, geometry) = match data {
                Data::Geometry(geometry) => ("geometry", geometry),
                Data::Objects(geometry) => ("objects", geometry),
                Data::Nothing => return format!("{name}: nothing"),
                _ => panic!("another kind"),
            };
            let points = &geometry.points;
            let words = points.get("words").unwrap().all_texts().unwrap();
            let odd = points.group("odd").unwrap().all::<u8>().unwrap();
            let names: Vec<_> = points.attributes.iter().map(|(name, _)| name).collect();
            let ids = points.ids.all(points.many()).unwrap();
            let copies = geometry.copies(&works.bench()).unwrap();
            let corners = geometry.things[0].corners.many();
            format!("{name}: {kind} {names:?} {words:?} {odd:?} {ids:?} {copies:?} {corners}")
        };
        all.iter().map(seen).collect::<Vec<_>>()
    };
    let first = start();
    let right = look(&first);
    until_kept(&first, &mut HashSet::new());
    close(&first);
    let next = start();
    assert_eq!(look(&next), right);
    assert_eq!(MADE.load(Ordering::Relaxed), 1, "it was worked out again");
    close(&next);
}

/// Its corners are the same blocks for all three. Once only the one that ran into the damage was made again.
#[test]
fn what_several_share_is_made_again_for_all() {
    slow!(MADE, CODES);
    let folder = tempfile::tempdir().unwrap();
    let start = || Works::in_folder(folder.path(), true, 4, 1 << 30, CODES);
    let mut scene = scene(300);
    for (name, kind, from) in [
        ("other", "attribute_create", "last"),
        ("reads", "attribute_delete", "slow"),
    ] {
        node(&mut scene, name, kind, []);
        wire(&mut scene, &format!("{from}.geometry"), &format!("{name}.geometry"));
    }
    let first = start();
    let mut seen = HashSet::new();
    for name in ["slow", "other"] {
        first.work(&scene, [name]);
        until_kept(&first, &mut seen);
    }
    let right = bytes_of(&first, "other");
    close(&first);

    // in many blocks, but in none of the records, which are small
    for pack in files(folder.path(), "pack") {
        let mut bytes = fs::read(&pack).unwrap();
        let far = bytes.len() / 24;
        bytes.iter_mut().step_by(far).skip(1).for_each(|b| *b ^= 4);
        fs::write(&pack, bytes).unwrap();
    }
    let next = start();
    next.work(&scene, ["slow", "other"]);
    assert_eq!(MADE.load(Ordering::Relaxed), 2, "they were not kept");
    next.work(&scene, ["slow", "other", "reads"]);
    assert!(bytes_of(&next, "other") == right);
    assert!(MADE.load(Ordering::Relaxed) > 2, "nobody noticed");
    close(&next);
}

/// A node that fails goes on showing its last good result. When that is lost on the disk, nothing can make it again: it is
/// no longer shown, where once whoever read it was told again and again that it would come.
#[test]
fn a_last_good_result_that_is_lost_is_no_longer_shown() {
    let works = Works::new(3, 4 << 20, &[]);
    let mut scene = Scene::new();
    node(
        &mut scene,
        "made",
        "grid",
        [("rows", 1000.into()), ("columns", 1000.into())],
    );
    assert!(works.work(&scene, ["made"]).wrong.is_empty());
    node(&mut scene, "made", "shape_sort", []); // nothing is wired into it
    let results = works.work(&scene, ["made"]);
    assert!(results.all[&want("made")].old && results.wrong.contains_key("made"));
    for pack in files(&works.folder, "pack") {
        let mut bytes = fs::read(&pack).unwrap();
        bytes.iter_mut().skip(100).step_by(4096).for_each(|b| *b ^= 4);
        fs::write(&pack, bytes).unwrap();
    }
    let began = Instant::now();
    loop {
        let results = works.wait();
        assert!(results.wrong.contains_key("made"));
        let Some(data) = &results.all[&want("made")].data else {
            break;
        };
        let Some(orrastra_nodes::Data::Geometry(geometry)) = data.first() else {
            panic!("it showed a grid")
        };
        let read = geometry.blocks().try_for_each(|block| block.read().map(drop));
        let lost = read.expect_err("it was damaged, and more than fits in memory");
        assert!(works.engine.mend(&lost), "{lost:#}");
        assert!(began.elapsed() < Duration::from_secs(20), "it stays lost");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// They run at the same time, with so little memory that they count on the disk.
#[test]
fn two_share_the_folder_and_go_on_without_it() {
    slow!(MADE, CODES);
    let folder = tempfile::tempdir().unwrap();
    let start = || Works::in_folder(folder.path(), true, 2, 12 << 20, CODES);
    let (one, other) = (start(), start());
    let mut scene = scene(700);
    let ask = |works: &Works, scene: &Scene| {
        works.want(scene, vec![want("last")], orrastra_jobs::Urgency::View);
        bytes_of(works, "last")
    };
    let mut right = ask(&one, &scene);
    let mut seen = HashSet::new();
    until_kept(&one, &mut seen);
    assert!(ask(&other, &scene) == right);
    assert_eq!(MADE.load(Ordering::Relaxed), 1, "the other one worked it out again");

    for turn in 0..2 {
        fs::remove_dir_all(folder.path()).unwrap();
        std::thread::sleep(Duration::from_millis(1100)); // they look into the folder once a second
        for works in [&one, &other] {
            assert!(ask(works, &scene) == right, "turn {turn}");
        }
        // what is new goes where both find it
        node(
            &mut scene,
            "grid",
            "grid",
            [("rows", (701 + turn).into()), ("columns", 1000.into())],
        );
        let made = MADE.load(Ordering::Relaxed);
        let new = ask(&one, &scene);
        until_kept(&one, &mut seen);
        assert!(new != right && ask(&other, &scene) == new, "turn {turn}");
        assert_eq!(MADE.load(Ordering::Relaxed), made + 1, "turn {turn}");
        right = new;
    }
}

/// It says so, nothing else happens, and once there is room it goes on.
#[test]
fn a_full_disk_is_said_in_words() {
    slow!(MADE, CODES);
    let folder = tempfile::tempdir().unwrap();
    let works = Works::in_folder(folder.path(), true, 2, 12 << 20, CODES);
    let scene = scene(700);
    works.store.limit(12 << 20, 4 << 20).unwrap();
    let results = works.work(&scene, ["last"]);
    let said = |wrong: &Wrong| match wrong {
        Wrong::Failed(why) => why.contains("Orrastra may put 4 MB on the disk"),
        _ => false,
    };
    assert!(results.wrong.values().any(said), "{:?}", results.wrong);
    assert!(works.store.use_now().disk <= 4 << 20);
    works.store.limit(12 << 20, 1 << 40).unwrap();
    assert!(works.work(&scene, ["last"]).wrong.is_empty());
    assert!(MADE.load(Ordering::Relaxed) > 0);
}

/// Results for the next time never take the last of a drive, and a person can see why none are kept.
#[test]
fn nothing_is_kept_on_a_drive_that_is_almost_full() {
    const GB: u64 = 1 << 30;
    let folder = tempfile::tempdir().unwrap();
    let budget = Budget::new(GB);
    let on = |room| Store::new(folder.path().into(), true, &budget, 100 * GB, room);
    let full = on(|_| {
        Some(Drive {
            free: 40 * GB,
            all: 4000 * GB,
        })
    });
    assert!(!full.keeps());
    assert_eq!(full.use_now().short, Some(50 * GB));
    let small = on(|_| {
        Some(Drive {
            free: 14 * GB,
            all: 100 * GB,
        })
    });
    assert!(!small.keeps());
    // less than 15%, and still a lot
    let big = on(|_| {
        Some(Drive {
            free: 500 * GB,
            all: 4000 * GB,
        })
    });
    assert!(big.keeps());
    assert_eq!(big.use_now().short, None);
}
