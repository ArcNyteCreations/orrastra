// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulations: which frames count for a scene, that a run goes on as if it was never stopped, and that what touches each other
//! does so on one clock. The process that makes them beside the window is tried in `app/tests/simulated`.

mod works;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicI64, Ordering};

use orrastra_geometry::{Bits, Column, Cuts, Domain, Formula, Geometry, ValueKind};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, NodeCode, Reads, Sort, Time, Want, Wrong};
use orrastra_scene::{Action, Scene, Value};

use works::{Works, asset, bytes, node, want, wire, with_assets};

/// Points that fall and push each other, more of them at every pass.
fn falling(scene: &mut Scene, name: &str, x: f64, first: i64, substeps: i64, push: bool) {
    let id = |part: &str| format!("{name} {part}");
    let size = [("rows", 6.into()), ("columns", 6.into())];
    node(scene, &id("grid"), "grid", size);
    node(
        scene,
        &id("aside"),
        "transform_geometry",
        [("translate", [x, 0.0, 1.0].into())],
    );
    node(
        scene,
        &id("start"),
        "sim_begin",
        [("start", first.into()), ("substeps", substeps.into())],
    );
    node(
        scene,
        &id("push"),
        if push { "push_apart" } else { "transform_geometry" },
        [],
    );
    node(
        scene,
        &id("step"),
        "particle_step",
        [("gravity", [0.0, 0.0, -0.5].into())],
    );
    node(scene, &id("end"), "sim_end", []);
    for (from, to) in [
        ("grid.geometry", "aside.geometry"),
        ("aside.geometry", "start.geometry"),
        ("start.geometry", "push.geometry"),
        ("push.geometry", "step.geometry"),
        ("step.geometry", "end.geometry"),
        ("start.zone", "end.zone"),
    ] {
        wire(scene, &format!("{name} {from}"), &format!("{name} {to}"));
    }
}

fn unwire(scene: &mut Scene, node: &str, input: &str) {
    let stay = scene.wires_in(node).filter(|w| *w.into != *input);
    let stay = stay.map(|w| (**w).clone()).collect();
    scene.set_wires_in(node, stay);
}

fn frame(works: &Works, scene: &Scene, node: &str, frame: f64) -> Result<std::sync::Arc<Geometry>, Wrong> {
    let time = Time {
        frame,
        fps: scene.fps(),
    };
    let results = works.ask_at(scene, time, vec![want(node)], Urgency::View);
    let outcome = &results.all[&want(node)];
    match works::refused(&results, node) {
        Some(why) => Err(why.clone()),
        None => match &outcome.data.as_ref().unwrap()[0] {
            Data::Geometry(geometry) => Ok(geometry.clone()),
            _ => panic!("no geometry"),
        },
    }
}

/// All there is of these frames.
fn film(works: &Works, scene: &Scene, node: &str, frames: impl Iterator<Item = i64>) -> Vec<Vec<u8>> {
    frames
        .map(|f| bytes(&frame(works, scene, node, f as f64).unwrap()))
        .collect()
}

fn two(push: bool) -> Scene {
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 2, push);
    falling(&mut scene, "b", 0.3, 0, 2, push);
    scene
}

#[test]
fn two_that_touch_share_one_world() {
    let works = Works::new(4, 1 << 30, &[]);
    let scene = two(true);
    // before it begins it is what comes in, and what is not made yet says so
    assert_eq!(frame(&works, &scene, "a end", 0.0).unwrap().points.many(), 36);
    assert!(matches!(frame(&works, &scene, "a end", 9.0), Err(Wrong::NotMade(what)) if &*what == "Frame 9"));
    assert_eq!(works.engine.runs().wishes()[0].frame, 9);
    assert_eq!(
        works.simulate(&scene, "b end", 12).unwrap(),
        (0..=12).collect::<Vec<_>>()
    );
    works.engine.try_again();
    works.wait();
    // both are there: what one gives the other gets
    let bench = works.bench();
    let speed = |scene: &Scene, node: &str| -> [f64; 3] {
        let made = frame(&works, scene, node, 12.0).unwrap();
        let v = Formula::attribute("v", ValueKind::Vector, [0.0; 3]);
        let all = made
            .numbers(&bench, Domain::Point, [0, 1, 2].map(|k| v.pick(k)))
            .unwrap();
        all.map(|all| all.into_iter().map(f64::from).sum())
    };
    let (a, b) = (speed(&scene, "a end"), speed(&scene, "b end"));
    println!("{a:?} {b:?}");
    assert!(a[0] < -1.0, "a is pushed away from b");
    assert!((a[0] + b[0]).abs() < 1e-3 && (a[1] + b[1]).abs() < 1e-3);
    assert!(
        (a[2] + b[2] + 72.0 * 0.5 * 0.5).abs() < 1e-3,
        "only gravity makes speed: 12 frames are half a second"
    );

    // One that touches nobody changes nothing of theirs, and lacks its own frames.
    let before = film(&works, &scene, "a end", 1..=12);
    let mut more = scene.clone();
    falling(&mut more, "c", 0.1, 0, 3, false);
    assert_eq!(film(&works, &more, "a end", 1..=12), before);
    assert!(frame(&works, &more, "c end", 1.0).is_err());
    // one that feels them does
    falling(&mut more, "c", 0.1, 4, 3, true);
    assert!(frame(&works, &more, "a end", 1.0).is_err());
    works.simulate(&more, "a end", 12).unwrap();
    assert_ne!(film(&works, &more, "a end", 12..=12), before[11..]);
    // without either, the old frames are there again
    assert_eq!(film(&works, &scene, "a end", 1..=12), before);
}

/// Playing goes no further than the frames that are there, so for no moment may it look as if there were no simulation.
/// What stands behind one output hangs on nothing else in the asset: not on another simulation, nor on what is wrong or not made
/// there.
#[test]
fn each_output_of_an_asset_goes_by_itself() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut flat = Scene::new();
    falling(&mut flat, "a", 0.0, 0, 2, true);
    falling(&mut flat, "b", 0.3, 0, 3, false);
    falling(&mut flat, "c", 0.6, 0, 1, false);
    let mut inner = Scene::new();
    falling(&mut inner, "c", 0.6, 0, 1, false);
    unwire(&mut inner, "c aside", "geometry");
    inner.remove_node("c grid");
    let mut outer = flat.clone();
    for id in ["a step", "b step"] {
        inner.set_node(id, (**flat.nodes().get(id).unwrap()).clone());
        outer.remove_node(id);
    }
    node(&mut inner, "bad", "transform_geometry", []);
    let ins = ["a step.geometry", "b step.geometry", "c aside.geometry"];
    let outs = [
        "c aside.geometry",
        "a step.geometry",
        "b step.geometry",
        "bad.geometry",
        "c end.geometry",
    ];
    let parts = asset("parts", &inner, &ins, &outs, "a step.gravity");
    let mut scene = with_assets(outer, &[("parts", parts)]);
    node(&mut scene, "it", "asset.parts", []);
    unwire(&mut scene, "a end", "geometry");
    unwire(&mut scene, "b end", "geometry");
    for (from, to) in [
        ("a push.geometry", "it.geometry"),
        ("b push.geometry", "it.geometry 2"),
        ("c grid.geometry", "it.geometry 3"),
        ("it.geometry 2", "a end.geometry"),
        ("it.geometry 3", "b end.geometry"),
    ] {
        wire(&mut scene, from, to);
    }
    // what an object shows of it is there before anything is simulated
    assert!(film(&works, &scene, "it", 5..=5) == film(&works, &flat, "c aside", 5..=5));
    for end in ["a end", "b end"] {
        for scene in [&flat, &scene] {
            works.simulate(scene, end, 5).unwrap();
        }
        works.engine.try_again();
        assert!(
            film(&works, &scene, end, 0..=5) == film(&works, &flat, end, 0..=5),
            "{end}"
        );
    }
    // and what the asset itself gives there comes once it is made
    let made = |works: &Works| {
        let time = Time { frame: 5.0, fps: 24.0 };
        let wants = [false, true].map(|facts| Want { facts, ..want("it") });
        let results = works.ask_at(&scene, time, wants.to_vec(), Urgency::View);
        wants.map(|want| !matches!(results.all[&want].data.as_deref(), Some([.., Data::Lost(_)])))
    };
    assert_eq!(made(&works), [false; 2]);
    works.simulate(&scene, "it/c end", 5).unwrap();
    works.engine.try_again();
    assert_eq!(made(&works), [true; 2]);
}

#[test]
fn which_simulations_there_are_is_known_at_any_moment() {
    let works = Works::new(2, 1 << 28, &[]);
    let scene = two(true);
    let _ = frame(&works, &scene, "a end", 0.0); // where nothing has to be simulated yet
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|all| {
        let asks = all.spawn(|| {
            for i in 0..300 {
                let _ = frame(&works, &scene, "a end", f64::from(i % 20));
            }
            over.store(true, Ordering::Relaxed);
        });
        let (mut asked, mut none) = (0, 0);
        while !over.load(Ordering::Relaxed) && !asks.is_finished() {
            asked += 1;
            none += usize::from(works.engine.runs_of("test").is_empty());
        }
        assert_eq!(none, 0, "of {asked}");
    });
}

#[test]
fn a_changed_setting_never_shows_an_old_frame() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 2, true);
    let keyed = |scene: &mut Scene, last: f64| {
        let mut action = Action::new("Keys");
        let keys = [[0.0, 0.1], [10.0, 0.1], [20.0, last]].map(|k| Value::List(k.map(Value::from).into()));
        action.set_channel(
            "drag",
            Some(Value::Map(
                [("keys".into(), Value::List(keys.into()))].into_iter().collect(),
            )),
        );
        scene.set_action("a step", Some(action));
        let mut node = (**scene.nodes().get("a step").unwrap()).clone();
        node.put("action", "a step".into());
        scene.set_node("a step", node);
    };
    keyed(&mut scene, 0.5);
    works.simulate(&scene, "a end", 20).unwrap();
    let before = film(&works, &scene, "a end", 1..=20);
    let mut other = scene.clone();
    keyed(&mut other, 3.0);
    // those before the change stay, and only the rest is made
    assert_eq!(film(&works, &other, "a end", 1..=10), before[..10]);
    assert!(frame(&works, &other, "a end", 11.0).is_err());
    assert_eq!(
        works.simulate(&other, "a end", 20).unwrap(),
        (11..=20).collect::<Vec<_>>()
    );
    assert_ne!(film(&works, &other, "a end", 11..=11), before[10..11]);
    for (part, setting, value) in [
        ("a push", "strength", Value::from(3.0)),
        ("a grid", "rows", 7.into()),
        ("a start", "substeps", 3.into()),
        ("a start", "start", 2.into()),
    ] {
        let mut other = scene.clone();
        let mut node = (**other.nodes().get(part).unwrap()).clone();
        node.set(setting, value);
        other.set_node(part, node);
        assert!(frame(&works, &other, "a end", 5.0).is_err(), "{part} {setting}");
    }
    assert_eq!(film(&works, &scene, "a end", 1..=20), before, "undo has them all again");
}

static LEFT: AtomicI64 = AtomicI64::new(i64::MAX);

/// Nodes that a test puts into a simulation.
const MORE: &[NodeCode] = &[
    // ends the job after so many passes, wherever it is then
    NodeCode {
        of: "library_model",
        version: 1,
        reads: &[Reads::World],
        sort: Sort::Rows,
        work: |call| {
            if LEFT.fetch_sub(1, Ordering::Relaxed) == 0 {
                call.bench.job.stop();
            }
            Ok(vec![Geometry::empty().into()])
        },
    },
    thins(1),
];

/// Takes away points: which ones hangs on their ids.
const fn thins(version: u32) -> NodeCode {
    NodeCode {
        of: "curves_noise",
        version,
        reads: &[Reads::World],
        sort: Sort::Rows,
        work: |call| {
            let geometry = call.geometries("geometry").next().unwrap();
            let ids = call.step().ids_before(geometry)?;
            let height = geometry.numbers(call.bench, Domain::Point, [Formula::place().pick(2)])?;
            let stay = ids
                .iter()
                .zip(&height[0])
                .map(|(id, z)| id.rem_euclid(5) > 0 || *z > 0.8);
            Ok(vec![geometry.kept(call.bench, Domain::Point, Bits::of(stay))?.into()])
        },
    }
}

/// Two that push each other, where points come and go at every pass and one has more substeps than the other.
fn lively(stops: bool) -> Scene {
    let mut scene = two(true);
    falling(&mut scene, "b", 0.3, 3, 3, true);
    node(&mut scene, "new", "grid", [("rows", 2.into()), ("columns", 3.into())]);
    node(
        &mut scene,
        "stop",
        if stops { "library_model" } else { "sim_begin" },
        [],
    );
    node(&mut scene, "a gone", "curves_noise", []);
    node(&mut scene, "a more", "merge_geometry", []);
    for from in ["a step.geometry", "new.geometry", "stop.geometry"] {
        wire(&mut scene, from, "a more.geometry");
    }
    wire(&mut scene, "a more.geometry", "a gone.geometry");
    node(&mut scene, "a end", "sim_end", []);
    unwire(&mut scene, "a end", "geometry");
    wire(&mut scene, "a gone.geometry", "a end.geometry");
    scene
}

#[test]
fn a_run_that_was_stopped_goes_on_as_if_it_never_was() {
    let scene = lively(true);
    let whole = Works::new(4, 1 << 30, MORE);
    whole.simulate(&scene, "a end", 16).unwrap();
    let film = |works: &Works| {
        [
            film(works, &scene, "a end", 1..=16),
            film(works, &scene, "b end", 1..=16),
        ]
    };
    let right = film(&whole);
    let ids = |frame_at: f64| {
        let made = frame(&whole, &scene, "a end", frame_at).unwrap();
        made.points.ids.all(made.points.many()).unwrap()
    };
    let (early, late) = (ids(4.0), ids(16.0));
    assert_eq!(
        late.iter().collect::<BTreeSet<_>>().len(),
        late.len(),
        "each its own id"
    );
    let stayed = early.iter().filter(|id| late.contains(id)).count();
    println!("{stayed} of {} stay, {} new", early.len(), late.len() - stayed);
    assert!(
        stayed > 20 && stayed < early.len() && late.len() > stayed,
        "they stay who they are"
    );

    // stopped again and again, in the middle of a frame too, with other threads and little memory
    let folder = tempfile::tempdir().unwrap();
    let (mut stops, mut did) = (0, 0);
    for (i, passes) in [3, 0, 7, 1, 2, 5, 1, 2, 4, 6, 100].into_iter().enumerate() {
        LEFT.store(passes, Ordering::Relaxed);
        let works = Works::in_folder(folder.path(), true, 1 + i % 4, [1 << 30, 64 << 10][i % 2], MORE);
        stops += i64::from(works.simulate(&scene, "a end", 16).is_err());
        did += passes - LEFT.load(Ordering::Relaxed);
    }
    LEFT.store(i64::MAX, Ordering::Relaxed);
    println!("{stops} stops, {did} passes");
    assert!(
        stops > 6 && did <= 32 + stops,
        "it goes on, and does not begin anew each time"
    );
    let again = Works::in_folder(folder.path(), true, 2, 1 << 30, MORE);
    assert_eq!(film(&again), right);
    // the cache may go, but the frames stay
    again.store.clear().unwrap();
    drop(again);
    let again = Works::in_folder(folder.path(), true, 2, 1 << 30, MORE);
    assert_eq!(film(&again), right);
    drop(again);

    // a damaged file costs what is in the damaged place, and that is made anew
    let packs = orrastra_store::packs(&folder.path().join("runs")).unwrap();
    for pack in &packs {
        let mut bytes = std::fs::read(pack).unwrap();
        let at = bytes.len() / 2;
        bytes[at] ^= 1;
        std::fs::write(pack, bytes).unwrap();
    }
    let again = Works::in_folder(folder.path(), true, 2, 1 << 30, MORE);
    let mut tries = 0;
    let healed = loop {
        tries += 1;
        assert!(tries < 100);
        let one = |(end, f): (&str, i64)| {
            frame(&again, &scene, end, f as f64).map(|g| {
                let all: anyhow::Result<Vec<_>> = g.blocks().map(|b| Ok(b.read()?.to_vec())).collect();
                all.map(|all| all.concat())
            })
        };
        let all = ["a end", "b end"].map(|end| (1..=16).map(|f| one((end, f))).collect::<Vec<_>>());
        if all.iter().flatten().all(|one| matches!(one, Ok(Ok(_)))) {
            break all.map(|all| all.into_iter().map(|one| one.unwrap().unwrap()).collect::<Vec<_>>());
        }
        for e in all.iter().flatten().filter_map(|one| one.as_ref().ok()?.as_ref().err()) {
            again.engine.mend(e);
        }
        again.simulate(&scene, "a end", 16).unwrap();
        again.engine.try_again();
    };
    println!("healed after {tries} rounds");
    assert!(healed == right);
}

/// A power cut can take the last frame and leave the state right behind it.
#[test]
fn a_lost_last_frame_is_made_anew() {
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 2, true);
    let folder = tempfile::tempdir().unwrap();
    let open = || Works::in_folder(folder.path(), true, 2, 1 << 30, &[]);
    let works = open();
    works.simulate(&scene, "a end", 8).unwrap();
    let right = film(&works, &scene, "a end", 1..=8);
    drop(works);
    let is_log = |f: &std::path::PathBuf| f.extension().is_some_and(|e| e == "kept");
    let files = || {
        std::fs::read_dir(folder.path().join("runs"))
            .unwrap()
            .map(|f| f.unwrap().path())
    };
    assert!(files().any(|f| f.file_name().unwrap().to_string_lossy().starts_with("8-2-")));
    for log in files().filter(is_log) {
        let bytes = std::fs::read(&log).unwrap();
        std::fs::write(&log, &bytes[..bytes.len() - 2 * 80]).unwrap(); // it stands there under two keys
    }
    let works = open();
    assert!(frame(&works, &scene, "a end", 7.0).is_ok() && frame(&works, &scene, "a end", 8.0).is_err());
    works.simulate(&scene, "a end", 8).unwrap();
    works.engine.try_again();
    assert_eq!(film(&works, &scene, "a end", 1..=8), right);
}

/// What a run goes on from leans on blocks that lie elsewhere. Wherever the damage is, it goes on from an earlier place.
#[test]
fn a_damaged_place_to_go_on_from_stops_no_run() {
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 2, true);
    let right = {
        let works = Works::new(2, 1 << 30, &[]);
        works.simulate(&scene, "a end", 6).unwrap();
        film(&works, &scene, "a end", 1..=6)
    };
    for part in 0..16 {
        let folder = tempfile::tempdir().unwrap();
        let open = || Works::in_folder(folder.path(), true, 2, 1 << 30, &[]);
        open().simulate(&scene, "a end", 4).unwrap();
        for pack in orrastra_store::packs(&folder.path().join("runs")).unwrap() {
            let mut bytes = std::fs::read(&pack).unwrap();
            let at = bytes.len() * (2 * part + 1) / 32;
            bytes[at] ^= 1;
            std::fs::write(pack, bytes).unwrap();
        }
        let works = open();
        works.simulate(&scene, "a end", 6).unwrap();
        works.engine.try_again();
        assert_eq!(film(&works, &scene, "a end", 5..=6), right[4..], "{part}");
    }
}

/// The files of a stranger's scene are read as soon as it opens.
#[test]
fn a_made_up_file_does_not_end_the_program() {
    let works = Works::new(2, 1 << 28, &[]);
    let mut one = vec![];
    Geometry::empty().write(&mut one);
    let with_a_thing = [&one[..one.len() - 8], &1u64.to_le_bytes()[..]].concat();
    let nested = |levels: usize| [with_a_thing.repeat(levels), one.clone()].concat();
    assert!(Geometry::read(&mut &nested(20)[..], &works.store).is_some());
    assert!(Geometry::read(&mut &nested(100_000)[..], &works.store).is_none());
}

/// What the solvers to come write down, made up: from which thing a particle came and its seed, a joint of some kind between two
/// lasting ids that can break, and a layer that wear adds to, apart from the paint a person put on.
const TO_COME: &[NodeCode] = &[NodeCode {
    of: "curves_noise",
    version: 1,
    reads: &[Reads::World],
    sort: Sort::Rows,
    work: |call| {
        let mut geometry = (**call.geometries("geometry").next().unwrap()).clone();
        let (cuts, many) = (geometry.points.cuts.clone(), geometry.points.many() as usize);
        let ids = call.step().ids_before(&geometry)?;
        let kept = |name: &str| geometry.points.get(name).map(|column| column.all::<i64>()).transpose();
        let column = |all: Vec<i64>| Column::from_vec(call.bench, &cuts, 1, all);
        let mut new = vec![];
        if kept("joint_kind")?.is_none() {
            let next = |step: usize| ids.iter().cycle().skip(step).take(many).copied().collect();
            new.push(("from", column(vec![7_000_000_000_000; many])?));
            new.push(("seed", column(ids.iter().map(|id| id ^ 42).collect())?));
            new.push(("joint_kind", column((0..many as i64).map(|i| i % 3).collect())?));
            new.push(("joint_a", column(next(0))?));
            new.push(("joint_b", column(next(1))?));
            new.push(("paint", column(vec![5; many])?));
        }
        let wear = kept("wear")?.unwrap_or_else(|| vec![0; many]);
        new.push((
            "wear",
            column(wear.iter().zip(0..).map(|(wear, i)| wear + i % 2).collect())?,
        ));
        new.into_iter()
            .for_each(|(name, column)| geometry.points.set(name, column));
        Ok(vec![geometry.into()])
    },
}];

#[test]
fn what_solvers_to_come_write_down_has_a_place() {
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 2, true);
    node(&mut scene, "a push", "curves_noise", []);
    let folder = tempfile::tempdir().unwrap();
    for until in [3, 8] {
        let works = Works::in_folder(folder.path(), true, 2, 1 << 30, TO_COME);
        works.simulate(&scene, "a end", until).unwrap();
    }
    let works = Works::in_folder(folder.path(), true, 2, 1 << 30, TO_COME);
    let shown = frame(&works, &scene, "a end", 8.0).unwrap();
    let ids = shown.points.ids.all(36).unwrap();
    let column = |name: &str| shown.points.get(name).unwrap().all::<i64>().unwrap();
    assert_eq!(column("from"), [7_000_000_000_000; 36]);
    assert!(column("seed").iter().zip(&ids).all(|(seed, id)| *seed == id ^ 42));
    assert_eq!(column("joint_kind")[..4], [0, 1, 2, 0]);
    assert!(
        column("joint_a") == ids && column("joint_b")[..35] == ids[1..],
        "each joint still finds its two"
    );
    // sixteen passes wore half of them, and nobody touched the paint
    assert_eq!(
        (column("wear")[..4].to_vec(), column("paint")),
        (vec![0, 16, 0, 16], vec![5; 36])
    );
}

#[test]
fn what_can_not_run_says_why() {
    let works = Works::new(2, 1 << 30, &[]);
    let why = |scene: &Scene, node: &str| match frame(&works, scene, node, 5.0) {
        Err(Wrong::Failed(why)) => {
            println!("{why}");
            why.to_string()
        }
        other => panic!("{:?}", other.map(|_| ())),
    };
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 1, false);
    // before 0 it begins, and a frame is asked for that no number of frames reaches
    let mut early = Scene::new();
    falling(&mut early, "a", 0.0, -1, 1, false);
    assert!(matches!(frame(&works, &early, "a end", 1e19), Err(Wrong::Failed(why)) if why.contains("is the most")));
    // it flies apart
    let mut wild = scene.clone();
    node(
        &mut wild,
        "a step",
        "particle_step",
        [("gravity", [0.0, 0.0, 100.0].into())],
    );
    node(
        &mut wild,
        "a push",
        "transform_geometry",
        [("scale", [1e9, 1e9, 1e9].into())],
    );
    let e = format!("{:#}", works.simulate(&wild, "a end", 20).unwrap_err());
    println!("{e}");
    assert!(e.contains("Simulation End, frame 4") && e.contains("Step Particles"));
    assert!(frame(&works, &wild, "a end", 2.0).is_ok(), "the good ones stay");

    let mut around = scene.clone();
    node(&mut around, "a loop", "repeat_begin", []);
    node(&mut around, "a done", "repeat_end", []);
    unwire(&mut around, "a start", "geometry");
    for (from, to) in [
        ("a aside.geometry", "a loop.geometry"),
        ("a loop.geometry", "a start.geometry"),
        ("a end.geometry", "a done.geometry"),
        ("a loop.zone", "a done.zone"),
    ] {
        wire(&mut around, from, to);
    }
    assert!(why(&around, "a done").contains("inside a For Each"));

    let mut loose = scene.clone();
    unwire(&mut loose, "a end", "zone");
    assert!(why(&loose, "a end").contains("has no start"));
    let mut left_out = scene.clone();
    left_out.set_node("a start", works::muted(left_out.nodes().get("a start").unwrap()));
    assert!(why(&left_out, "a end").contains("left out"));

    // one runs on what another gives, but not both ways when they feel each other
    let mut chained = two(false);
    unwire(&mut chained, "b start", "geometry");
    wire(&mut chained, "a end.geometry", "b start.geometry");
    let mut both = chained.clone();
    node(&mut both, "a push", "push_apart", []);
    node(&mut both, "b push", "push_apart", []);
    assert!(why(&both, "b end").contains("needs no wire"));
    unwire(&mut chained, "b step", "geometry");
    node(&mut chained, "all", "merge_geometry", []);
    for (from, to) in [
        ("b push.geometry", "all.geometry"),
        ("a end.geometry", "all.geometry"),
        ("all.geometry", "b step.geometry"),
    ] {
        wire(&mut chained, from, to);
    }
    works.simulate(&chained, "b end", 3).unwrap();
    assert_eq!(frame(&works, &chained, "b end", 3.0).unwrap().points.many(), 36 * 7);
}

/// The same as [`MORE`], from an Orrastra whose nodes go another way.
const LATER: &[NodeCode] = &[thins(2)];

#[test]
fn a_bake_stays_whatever_changes() {
    let folder = tempfile::tempdir().unwrap();
    let works = Works::in_folder(folder.path(), true, 4, 1 << 30, MORE);
    let mut scene = lively(false);
    let ends = |f: f64, works: &Works, scene: &Scene| {
        ["a end", "b end"].map(|end| frame(works, scene, end, f).map(|g| bytes(&g)))
    };
    let run = |works: &Works, scene: &Scene| {
        let _ = frame(works, scene, "a end", 4.0);
        let run = works.engine.runs_of("test").remove(0);
        assert_eq!((run.first, run.last()), (0, 20));
        run
    };
    scene.set_top(
        "settings",
        Value::read(r#"{"fps": 24.0, "frame_start": 0, "frame_end": 20}"#).unwrap(),
    );
    works.simulate(&scene, "a end", 9).unwrap();
    let runs = works.engine.runs();
    let now = run(&works, &scene);
    assert_eq!(runs.frames(&works.store, &now, None).there, [[0, 9]]);
    assert!(
        runs.bake_all(&works.store, &now, None).is_err(),
        "not all of it is there"
    );
    works.simulate(&scene, "a end", 20).unwrap();
    let right = ends(9.0, &works, &scene);
    let mut baked = scene.clone();
    let mut bakes = vec![];
    for (end, id) in runs.bake_all(&works.store, &now, None).unwrap() {
        bakes.push(id);
        let mut node = (**scene.nodes().get(&end).unwrap()).clone();
        node.keep("baked", Some(id.to_string().as_str().into()));
        baked.set_node(&end, node);
    }
    node(&mut baked, "a push", "push_apart", [("strength", 55.into())]);
    assert_eq!(ends(9.0, &works, &baked), right);
    assert_eq!(
        ends(99.0, &works, &baked),
        ends(20.0, &works, &baked),
        "behind its end it stands still"
    );

    // another code of a node: what the older one made still plays, and is marked
    drop(works);
    let works = Works::in_folder(folder.path(), true, 4, 1 << 30, LATER);
    assert_eq!(ends(9.0, &works, &scene), right);
    assert_eq!(ends(9.0, &works, &baked), right);
    let runs = works.engine.runs();
    let now = run(&works, &scene);
    let older = runs.known_plain(&now);
    let frames = runs.frames(&works.store, &now, older.as_ref());
    assert_eq!((frames.there, frames.older), (vec![[0, 20]], true));

    // deleting leaves the bake and nothing else
    works.simulate(&scene, "a end", 3).unwrap();
    let shelf = works.store.shelf().unwrap();
    let before = shelf.bytes();
    runs.delete(&works.store, |id| bakes.contains(id)).unwrap();
    assert!(shelf.bytes() < before);
    drop((works, shelf));
    let works = Works::in_folder(folder.path(), true, 4, 1 << 30, LATER);
    works.store.clear().unwrap();
    assert_eq!(ends(9.0, &works, &baked), right);
    works.engine.runs().delete(&works.store, |_| false).unwrap();
    assert_eq!(works.store.shelf().unwrap().keys().len(), 0);
}

/// Two nodes that never change, so old runs count for ever: five points, and what moves them on faster and faster by what no frame
/// shows.
const FIXED: &[NodeCode] = &[
    NodeCode {
        of: "library_model",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            let cuts = Cuts::even(5);
            let place = (0..15).map(|i| i as f32).collect();
            Ok(vec![
                Geometry::points(Column::from_vec(call.bench, &cuts, 3, place)?, cuts).into(),
            ])
        },
    },
    NodeCode {
        of: "curves_noise",
        version: 1,
        reads: &[Reads::World],
        sort: Sort::Rows,
        work: |call| {
            let geometry = call.geometries("geometry").next().unwrap();
            let before = call.carried().unwrap_or(geometry);
            let place = Formula::place();
            let more = |of: &Geometry, by: f64| of.set(call.bench, Domain::Point, &[("P", place.clone() * by)], None);
            let far = before.numbers(call.bench, Domain::Point, [place.pick(2)])?[0][4];
            Ok(vec![more(geometry, f64::from(far))?.into(), more(before, 0.5)?.into()])
        },
    },
];

/// Runs that were written in every form there ever was, in `tests/runs`. Nights of somebody's work hang on it. Who changes what is
/// written down adds a folder and never changes one: name it here, then `ORRASTRA_WRITE=1 cargo test -p orrastra-nodes --test
/// simulations`.
#[test]
fn old_runs_open() {
    let mut scene = Scene::new();
    falling(&mut scene, "a", 0.0, 0, 2, true);
    node(&mut scene, "a aside", "library_model", []);
    node(&mut scene, "a push", "curves_noise", []);
    node(&mut scene, "a step", "sim_begin", []);
    let all = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/runs");
    let newest = all.join("1");
    let anew = Works::new(1, 1 << 30, FIXED);
    anew.simulate(&scene, "a end", 3).unwrap();
    if !newest.exists() && std::env::var_os("ORRASTRA_WRITE").is_some() {
        anew.store.shelf().unwrap().hand_to(&newest, || Ok(())).unwrap();
    }
    anew.simulate(&scene, "a end", 4).unwrap();
    for form in std::fs::read_dir(all).unwrap() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("runs")).unwrap();
        for file in std::fs::read_dir(form.unwrap().path()).unwrap().map(|e| e.unwrap()) {
            std::fs::copy(file.path(), folder.path().join("runs").join(file.file_name())).unwrap();
        }
        let works = Works::in_folder(folder.path(), true, 1, 1 << 30, FIXED);
        let there = film(&works, &scene, "a end", 1..=3);
        assert_eq!(
            works.simulate(&scene, "a end", 4).unwrap(),
            [4],
            "it goes on from the state"
        );
        assert_eq!(film(&anew, &scene, "a end", 1..=3), there);
        assert_eq!(
            film(&anew, &scene, "a end", 4..=4),
            film(&works, &scene, "a end", 4..=4)
        );
    }
}

#[test]
fn particles_step_as_in_the_old_app() {
    let works = Works::new(1, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "box", "box_mesh", []);
    node(&mut scene, "step", "particle_step", []);
    wire(&mut scene, "box.geometry", "step.geometry");
    let made = frame(&works, &scene, "step", 5.0).unwrap();
    let place = made.points.get("P").unwrap().all::<f32>().unwrap();
    assert!((place[2] + 0.5170313).abs() < 1e-6); // node-results.jsonl
}

/// Its frames lie beside the other scene. What it begins with is shown, and then a box, which starts nothing here.
#[test]
fn a_simulation_in_a_linked_scene_stands_as_a_box() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("fall.orrastra");
    let mut fall = two(true);
    fall.set_object("a", orrastra_scene::Object::new("a", Some("a end")));
    orrastra_scene::save(&fall, &path, orrastra_scene::How::default()).unwrap();
    let mut scene = Scene::new();
    node(
        &mut scene,
        "link",
        "linked_scene",
        [("path", path.to_str().unwrap().into())],
    );
    let works = Works::new(4, 1 << 30, &[]);
    for (at, lost) in [(12.0, true), (0.0, false), (5.0, true)] {
        let here = frame(&works, &scene, "link", at).unwrap();
        assert_eq!(here.things[0].whole.get("lost").is_some(), lost, "{at}");
    }
    assert!(works.engine.runs().wishes().is_empty());
}
