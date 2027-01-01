// SPDX-License-Identifier: GPL-3.0-or-later
//! What is worked out, when, on how many threads, and what is said when it can't be.

mod works;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail, ensure};
use orrastra_geometry::{Domain, Evaluator, Formula, Ids, ValueKind};
use orrastra_jobs::{Job, Urgency};
use orrastra_nodes::{Call, Data, Given, Key, NodeCode, Reads, Sort, Time, Want, Wrong};
use orrastra_scene::{Frames, Scene, outside};

use works::{Works, bytes, geometry, node, want, wire};

/// Types that have no code of their own yet, put to use as things that take long, fail, or go round.
const MORE: &[NodeCode] = &[
    NodeCode {
        of: "attribute_create",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: slow,
    },
    NodeCode {
        of: "attribute_delete",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |_| bail!("the file is not there"),
    },
    NodeCode {
        of: "attribute_promote",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |_| panic!("a mistake of ours"),
    },
    NodeCode {
        of: "attribute_randomize",
        version: 1,
        reads: &[],
        sort: Sort::Upstream,
        work: three_times,
    },
    NodeCode {
        of: "blast",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |_| bail!("only inside three times"),
    },
    NodeCode {
        of: "text_file",
        version: 1,
        reads: &[Reads::File("file")],
        sort: Sort::Quick,
        work: |call| {
            let long = std::fs::read(call.file("file")?)?.len();
            Ok(vec![Data::Value(Formula::number(long as f64))])
        },
    },
];

static STOPPED: Mutex<Option<Instant>> = Mutex::new(None);

/// Goes on, on all threads, until it is stopped.
fn slow(call: &Call) -> Result<Vec<Data>> {
    let ended = call.bench.job.share(20_000, |_| {
        std::thread::sleep(Duration::from_millis(1));
        Ok(())
    });
    *STOPPED.lock().unwrap() = Some(Instant::now());
    ended?;
    bail!("nobody stopped it")
}

/// Has what comes before it worked out three times, each time with what came of the last given at "start".
fn three_times(call: &Call) -> Result<Vec<Data>> {
    let (mut now, mut key) = (Data::Nothing, Key::of(b"nothing yet"));
    for turn in 0..3u32 {
        let data = if turn == 0 {
            call.upstream()
                .work("geometry", [given("start", key, geometry_of_one(call)?)])?
        } else {
            call.upstream().work("geometry", [given("start", key, now)])?
        };
        now = data.into_iter().next().unwrap_or(Data::Nothing);
        key = Key::of(&turn.to_le_bytes());
    }
    Ok(vec![now])
}

fn given(node: &str, key: Key, data: Data) -> (orrastra_scene::Name, Given) {
    (node.into(), Given { key, data: vec![data] })
}

fn geometry_of_one(call: &Call) -> Result<Data> {
    use orrastra_geometry::{Column, Cuts, Geometry};
    let cuts = Cuts::even(1);
    let place = Column::make(call.bench, &cuts, 3, |_| Ok(vec![0f32; 3]))?;
    Ok(Geometry::points(place, cuts).into())
}

fn big(rows: i64) -> Scene {
    let mut scene = Scene::new();
    let size = [("rows", rows.into()), ("columns", 1000.into())];
    node(&mut scene, "grid", "grid", size);
    node(&mut scene, "here", "value_position", []);
    node(&mut scene, "wave", "value_math", [("operation", "sine".into())]);
    wire(&mut scene, "here.index", "wave.a");
    node(
        &mut scene,
        "moved",
        "value_position_set",
        [("offset", [0.1, 0.2, 0.3].into())],
    );
    wire(&mut scene, "grid.geometry", "moved.geometry");
    wire(&mut scene, "wave.value", "moved.offset");
    node(&mut scene, "sorted", "shape_sort", [("on", "prim".into())]);
    wire(&mut scene, "moved.geometry", "sorted.geometry");
    wire(&mut scene, "wave.value", "sorted.by");
    node(&mut scene, "both", "merge_geometry", []);
    wire(&mut scene, "sorted.geometry", "both.geometry");
    wire(&mut scene, "grid.geometry", "both.geometry");
    scene
}

#[test]
fn as_many_threads_as_there_are_make_the_same() {
    let made = [1, 16].map(|threads| {
        let works = Works::new(threads, 1 << 30, &[]);
        let results = works.work(&big(700), ["both"]);
        bytes(&geometry(&results, "both"))
    });
    assert!(made[0].len() > 50_000_000);
    assert!(made[0] == made[1]);
}

#[test]
fn a_column_may_be_bigger_than_the_memory() {
    const HOLD: u64 = 11 << 20;
    let works = Works::new(4, HOLD, &[]);
    let mut scene = big(4000);
    scene.remove_node("wave");
    let results = works.work(&scene, ["moved"]);
    let made = geometry(&results, "moved");
    let place = made.points.get("P").unwrap();
    assert!(place.bytes() >= 4 * HOLD, "{} bytes", place.bytes());
    let mut last = [0.0; 3];
    for i in 0..place.blocks().len() {
        place
            .block(i, |rows: &[f32]| last.copy_from_slice(&rows[rows.len() - 3..]))
            .unwrap();
    }
    assert_eq!(last, [1.1, 1.2, 0.3]);
    // what the threads work on at a time comes on top
    let most = works.store.budget().peak();
    assert!(most < HOLD + (6 << 20), "held {most} bytes");
}

/// Each says it on its own card, and a node after them says for whom it waits.
#[test]
fn what_fails_says_why() {
    let works = Works::new(4, 1 << 30, MORE);
    let mut scene = Scene::new();
    node(&mut scene, "grid", "grid", []);
    let chain = [
        ("fails", "attribute_delete"),
        ("next", "value_position_set"),
        ("last", "shape_sort"),
    ];
    for ((name, kind), before) in chain.into_iter().zip(["grid", "fails", "next"]) {
        node(&mut scene, name, kind, []);
        wire(&mut scene, &format!("{before}.geometry"), &format!("{name}.geometry"));
    }
    node(&mut scene, "breaks", "attribute_promote", []);
    node(&mut scene, "later", "lightning", []);
    node(&mut scene, "alone", "value_position_set", []);
    node(&mut scene, "ring", "field_transform", []);
    node(&mut scene, "ring2", "field_transform", []);
    wire(&mut scene, "ring.field", "ring2.field");
    wire(&mut scene, "ring2.field", "ring.field");
    let results = works.work(&scene, ["last", "breaks", "later", "alone", "ring", "grid"]);
    let why = |name: &str| results.wrong.get(name).cloned();
    let failed = |text: &str| Some(Wrong::Failed(text.into()));
    assert_eq!(why("fails"), failed("the file is not there"));
    assert_eq!(why("next"), Some(Wrong::Waits("fails".into())));
    assert_eq!(why("last"), Some(Wrong::Waits("fails".into())));
    assert_eq!(why("breaks"), failed("Something in it broke"));
    assert_eq!(why("later"), Some(Wrong::NotYet("Lightning".into())));
    assert_eq!(why("alone"), failed("Nothing is wired into geometry"));
    assert_eq!(why("ring"), failed("Its wires go in a circle"));
    assert_eq!(why("grid"), None);
    // put right, it goes on, and the last good result stays when it goes wrong again
    node(&mut scene, "fails", "value_position_set", []);
    assert!(works.work(&scene, ["last"]).wrong.is_empty());
    node(&mut scene, "fails", "attribute_delete", []);
    let results = works.work(&scene, ["last"]);
    let last = &results.all[&works::want("last")];
    assert!(last.old && last.data.is_some() && last.wrong == Some(Wrong::Waits("fails".into())));
}

#[test]
fn only_what_changed_is_worked_out() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = big(10);
    assert_eq!(works.work(&scene, ["both"]).worked, 6);
    scene.set_node("grid", {
        let mut g = (**scene.nodes().get("grid").unwrap()).clone();
        g.put_at([5.0, 5.0]);
        g
    });
    assert_eq!(works.work(&scene, ["both"]).worked, 0, "a card was moved");
    let before = scene.clone();
    let mut sorted = (**scene.nodes().get("sorted").unwrap()).clone();
    sorted.set("down", true.into());
    scene.set_node("sorted", sorted);
    assert_eq!(works.work(&scene, ["both"]).worked, 2);
    assert_eq!(works.work(&before, ["both"]).worked, 0, "undone: it is all still there");
    // the box and the counts are there without the rest
    let facts = Want {
        node: "both".into(),
        facts: true,
    };
    let results = works.ask(&before, vec![facts.clone()], Urgency::Panel);
    let Some(Data::Facts(facts)) = results.all[&facts].data.as_ref().map(|d| d[0].clone()) else {
        panic!("no facts")
    };
    assert_eq!((facts.points, facts.faces), (20_000, 2 * 9 * 999));
}

/// Two that fail alike have the same key. What hangs on them still says which one it is.
#[test]
fn a_wire_moved_between_two_that_fail_alike_blames_the_new_one() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut unwired = Scene::new();
    node(&mut unwired, "one", "value_position_set", []);
    node(&mut unwired, "other", "value_position_set", []);
    node(&mut unwired, "last", "shape_sort", []);
    for name in ["one", "other", "one"] {
        let mut scene = unwired.clone();
        wire(&mut scene, &format!("{name}.geometry"), "last.geometry");
        let wrong = works.work(&scene, ["last"]).wrong.clone();
        assert_eq!(wrong["last"], Wrong::Waits(name.into()));
        assert!(wrong.contains_key(name) && wrong.len() == 2);
    }
}

/// The wires of a node stay when another type takes its place, and count again once it has that output.
#[test]
fn a_wire_that_led_nowhere_is_seen_again() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "from", "value_number", []);
    node(&mut scene, "sorted", "shape_sort", []);
    wire(&mut scene, "from.geometry", "sorted.geometry");
    assert!(works.work(&scene, ["sorted"]).wrong.contains_key("sorted"));
    node(&mut scene, "from", "grid", []);
    assert_eq!(geometry(&works.work(&scene, ["sorted"]), "sorted").points.many(), 100);
}

#[test]
fn a_muted_node_lets_its_input_through() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = big(10);
    let mut moved = Vec::new();
    for name in ["moved", "both"] {
        let node = scene.nodes().get(name).unwrap();
        moved.push(node.setting("offset").cloned());
        scene.set_node(name, works::muted(node));
    }
    scene.unplug("both", "geometry");
    wire(&mut scene, "moved.geometry", "both.geometry");
    let results = works.work(&scene, ["grid", "both"]);
    assert!(bytes(&geometry(&results, "grid")) == bytes(&geometry(&results, "both")));
}

/// A loop: each turn starts from what the last one made. What does not hang on the turn is made once.
#[test]
fn a_graph_is_worked_out_with_something_given() {
    let works = Works::new(2, 1 << 30, MORE);
    let mut scene = Scene::new();
    node(&mut scene, "start", "blast", []);
    node(
        &mut scene,
        "moved",
        "value_position_set",
        [("offset", [0.0, 0.0, 2.0].into())],
    );
    node(&mut scene, "grid", "grid", []);
    node(&mut scene, "both", "merge_geometry", []);
    node(&mut scene, "turns", "attribute_randomize", []);
    wire(&mut scene, "start.geometry", "moved.geometry");
    wire(&mut scene, "moved.geometry", "both.geometry");
    wire(&mut scene, "grid.geometry", "both.geometry");
    wire(&mut scene, "both.geometry", "turns.geometry");
    let results = works.work(&scene, ["turns"]);
    let made = geometry(&results, "turns");
    let place: Vec<f32> = made.points.get("P").unwrap().all().unwrap();
    assert_eq!(made.points.many(), 301);
    assert_eq!([place[2], place[3 + 2], place[103 * 3 + 2]], [6.0, 4.0, 2.0]);
    let Ids::Kept(ids) = &made.points.ids else {
        panic!("it was joined")
    };
    let mut ids: Vec<i64> = ids.all().unwrap();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 301, "no two points have the same id");
}

/// A busy machine can take longer now and then, so it is tried a few times. One that waited for the work would never fit.
#[test]
fn stopping_is_quick() {
    let took: Vec<_> = (0..5).map(|_| stop_the_slow_one()).collect();
    assert!(took.iter().any(|t| *t < Duration::from_millis(50)), "{took:?}");
}

fn stop_the_slow_one() -> Duration {
    let works = Works::new(2, 1 << 30, MORE);
    let mut scene = Scene::new();
    node(&mut scene, "slow", "attribute_create", []);
    works.want(&scene, vec![works::want("slow")], Urgency::View);
    // a busy machine takes a while to begin it
    let asked = Instant::now();
    let jobs = loop {
        let jobs = works.jobs.now();
        if jobs.iter().any(|j| j.progress().is_some_and(|p| p > 0.0 && p < 1.0)) {
            break jobs;
        }
        assert!(
            asked.elapsed() < Duration::from_secs(10),
            "it doesn't say how far it is"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    let began = Instant::now();
    jobs.iter().for_each(|j| j.stop());
    let results = works.wait();
    assert_eq!(results.wrong["slow"], Wrong::Failed("It was stopped".into()));
    STOPPED.lock().unwrap().unwrap() - began
}

/// What was stopped is tried again when anyone asks, and that is nothing to those who had their answer. What hangs on it says
/// so each time, and is tried again too.
#[test]
fn what_was_stopped_is_tried_again_for_everyone() {
    static STOPS: &[NodeCode] = &[NodeCode {
        of: "attribute_create",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            call.bench.job.stop();
            call.bench.job.check().map(|()| vec![])
        },
    }];
    let works = Works::new(2, 1 << 30, STOPS);
    let mut scene = Scene::new();
    node(&mut scene, "stops", "attribute_create", []);
    node(&mut scene, "sorted", "shape_sort", []);
    wire(&mut scene, "stops.geometry", "sorted.geometry");
    let wants = || vec![works::want("sorted")];
    for turn in 0..4 {
        let results = works.ask(&scene, wants(), Urgency::View);
        assert_eq!(results.wrong["sorted"], Wrong::Waits("stops".into()));
        assert_eq!(results.worked, 2, "turn {turn}");
        let time = Time::first(&scene);
        works.engine.want("other", turn, &scene, time, Urgency::Hand, move |_| {
            vec![works::want("sorted")]
        });
        let began = Instant::now();
        loop {
            let results = works.engine.results("other");
            if results.done && results.version == turn && results.worked == 2 {
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "it never ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// What fails for a reason outside the scene is tried again when anybody asks next. A node that still waited for it then began
/// without it, and said it waited for itself until the next change.
#[test]
fn what_waits_for_something_tried_again_gets_it() {
    static OPEN: AtomicBool = AtomicBool::new(false);
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    static CODES: &[NodeCode] = &[
        NodeCode {
            of: "attribute_create",
            version: 1,
            reads: &[],
            sort: Sort::Rows,
            work: |call| {
                while !OPEN.load(Ordering::Relaxed) {
                    call.bench.job.check()?;
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(vec![Data::Nothing])
            },
        },
        // the drive is away the first time; the second time it takes longer than the other one
        NodeCode {
            of: "attribute_delete",
            version: 1,
            reads: &[],
            sort: Sort::Rows,
            work: |call| {
                if TRIES.fetch_add(1, Ordering::Relaxed) == 0 {
                    return Err(std::io::Error::other("the drive is not there").into());
                }
                while !OPEN.load(Ordering::Relaxed) {
                    call.bench.job.check()?;
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::thread::sleep(Duration::from_millis(100));
                Ok(vec![Data::Nothing])
            },
        },
    ];
    let works = Works::new(3, 1 << 28, CODES);
    let mut scene = Scene::new();
    node(&mut scene, "long", "attribute_create", []);
    node(&mut scene, "reads", "attribute_delete", []);
    node(&mut scene, "both", "merge_geometry", []);
    wire(&mut scene, "long.geometry", "both.geometry");
    wire(&mut scene, "reads.geometry", "both.geometry");
    let until = |what: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !what() {
            assert!(began.elapsed() < Duration::from_secs(20), "it never came");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    works.want(&scene, vec![works::want("both")], Urgency::View);
    // it has failed and that is known: only the long one is left
    until(&|| TRIES.load(Ordering::Relaxed) == 1 && works.jobs.now().len() == 1);
    node(&mut scene, "elsewhere", "grid", []);
    works.want(&scene, vec![works::want("both")], Urgency::View);
    until(&|| TRIES.load(Ordering::Relaxed) == 2);
    OPEN.store(true, Ordering::Relaxed);
    let results = works.wait();
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
}

/// The view and a panel ask for the same version one after the other. What failed for the view must not lose its reason
/// when the panel asks: the object then stayed away, and nothing said why.
#[test]
fn a_reason_stays_when_someone_else_asks() {
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    static CODES: &[NodeCode] = &[NodeCode {
        of: "attribute_delete",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |_| {
            TRIES.fetch_add(1, Ordering::Relaxed);
            Err(std::io::Error::other("the drive is not there").into())
        },
    }];
    let works = Works::new(3, 1 << 28, CODES);
    let mut scene = Scene::new();
    node(&mut scene, "reads", "attribute_delete", []);
    node(&mut scene, "both", "merge_geometry", []);
    wire(&mut scene, "reads.geometry", "both.geometry");
    node(&mut scene, "elsewhere", "grid", []);
    let time = Time::first(&scene);
    let ask = |who: &str, node: &'static str| {
        works
            .engine
            .want(who, 1, &scene, time, Urgency::View, move |_| vec![works::want(node)]);
    };
    let done = |who: &str| {
        let began = Instant::now();
        loop {
            let results = works.engine.results(who);
            if results.done && results.version == 1 {
                return results;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "it never ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    ask("view", "both");
    let began = Instant::now();
    while TRIES.load(Ordering::Relaxed) == 0 || !works.jobs.now().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(20), "it never fails");
        std::thread::sleep(Duration::from_millis(1));
    }
    ask("panel", "elsewhere");
    done("panel");
    let results = done("view");
    assert_eq!(results.wrong.get("both"), Some(&Wrong::Waits("reads".into())));
    assert!(matches!(results.wrong.get("reads"), Some(Wrong::Failed(_))));
}

static BEGAN: AtomicU64 = AtomicU64::new(0);
static LATER: AtomicUsize = AtomicUsize::new(0);

#[test]
fn what_is_under_the_hand_goes_first() {
    let works = Works::new(4, 1 << 30, &[]);
    let start = Instant::now();
    for _ in 0..1000 {
        works.jobs.start(
            "",
            "Later",
            Urgency::Ahead,
            |job| {
                std::thread::sleep(Duration::from_millis(20));
                LATER.fetch_add(1, Ordering::Relaxed);
                job.check()
            },
            |_| {},
        );
    }
    std::thread::sleep(Duration::from_millis(30));
    let mut waits: Vec<Duration> = (0..20)
        .map(|_| {
            let asked = start.elapsed();
            BEGAN.store(0, Ordering::Release);
            works.jobs.start(
                "",
                "Hand",
                Urgency::Hand,
                move |_| {
                    BEGAN.store(start.elapsed().as_nanos() as u64, Ordering::Release);
                    Ok(())
                },
                |_| {},
            );
            while BEGAN.load(Ordering::Acquire) == 0 {
                std::thread::sleep(Duration::from_micros(100));
            }
            Duration::from_nanos(BEGAN.load(Ordering::Acquire)) - asked
        })
        .collect();
    waits.sort();
    assert!(LATER.load(Ordering::Relaxed) < 900);
    println!("waited {:?}, at most {:?}", waits[10], waits[19]);
    assert!(waits[10] < Duration::from_millis(5), "{waits:?}");
}

/// While someone drags, a node that takes longer than the hand from place to place still shows something now and then.
#[test]
fn a_drag_shows_what_is_on_the_way() {
    static STEP: &[NodeCode] = &[NodeCode {
        of: "attribute_create",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(1));
                call.bench.job.check()?;
            }
            ensure!(call.geometry("geometry").is_err());
            geometry_of_one(call).map(|data| vec![data])
        },
    }];
    let works = Works::new(2, 1 << 30, STEP);
    let mut shown = 0;
    let mut scene = Scene::new();
    for i in 0..60 {
        node(
            &mut scene,
            "node",
            "attribute_create",
            [("name", format!("a{i}").as_str().into())],
        );
        works.want(&scene, vec![works::want("node")], Urgency::Hand);
        std::thread::sleep(Duration::from_millis(10));
        let results = works.engine.results("test");
        shown += usize::from(results.all.values().any(|o| o.old && o.data.is_some()));
    }
    assert!(shown > 5, "{shown} of 60"); // none, were each stopped for the next
    let results = works.wait();
    assert!(!results.all[&works::want("node")].old);
}

/// Each move of a drag works out a chain of quick steps anew. No thread is woken for each step, and what earlier moves left
/// goes a little at a time: both took longer than the steps.
#[test]
fn a_long_chain_goes_on_without_a_break() {
    const STEPS: usize = 500;
    const MOVES: usize = 60;
    static JOBS: Mutex<Vec<Arc<Job>>> = Mutex::new(vec![]);
    static TEXT: LazyLock<Arc<str>> = LazyLock::new(|| "made".into());
    static KEPT: Mutex<(usize, usize)> = Mutex::new((0, 0)); // at the last step, and the most that went between two
    static STEP: &[NodeCode] = &[NodeCode {
        of: "attribute_create",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| {
            JOBS.lock().unwrap().push(call.bench.job.clone());
            let kept = Arc::strong_count(&TEXT);
            let mut before = KEPT.lock().unwrap();
            *before = (kept, before.1.max(before.0.saturating_sub(kept)));
            Ok(vec![Data::Text(TEXT.clone())])
        },
    }];
    let works = Works::new(4, 1 << 30, STEP);
    let mut scene = Scene::new();
    for i in 0..STEPS {
        node(&mut scene, &format!("s{i}"), "attribute_create", []);
        if i > 0 {
            wire(&mut scene, &format!("s{}.geometry", i - 1), &format!("s{i}.geometry"));
        }
    }
    for i in 0..MOVES {
        let name = format!("a{i}").as_str().into();
        node(&mut scene, "s0", "attribute_create", [("name", name)]);
        works.work(&scene, [&*format!("s{}", STEPS - 1)]);
        let mut jobs = std::mem::take(&mut *JOBS.lock().unwrap());
        assert_eq!(jobs.len(), STEPS);
        jobs.dedup_by(|a, b| Arc::ptr_eq(a, b));
        assert!(jobs.len() < STEPS / 10, "{} jobs", jobs.len());
    }
    let (kept, most) = *KEPT.lock().unwrap();
    println!("{kept} kept of {}, at most {most} went at once", STEPS * MOVES);
    assert!(kept < STEPS * MOVES * 3 / 4, "{kept} kept");
    assert!(most < 1_000, "{most} went at once");
}

#[test]
fn values_change_kind_on_the_way() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = big(10);
    // a number into a vector goes to all three, a vector into a number is its middle
    node(&mut scene, "v", "value_vector", [("vector", [1.0, 2.0, 6.0].into())]);
    node(&mut scene, "sum", "value_math", [("b", 1.0.into())]);
    wire(&mut scene, "v.value", "sum.a");
    scene.unplug("moved", "offset");
    wire(&mut scene, "sum.value", "moved.offset");
    let results = works.work(&scene, ["moved", "grid"]);
    let place = |name| geometry(&results, name).points.get("P").unwrap().all::<f32>().unwrap();
    let went = place("moved")[1] - place("grid")[1];
    assert!((went - 4.0).abs() < 1e-5, "{went}");
}

#[test]
fn a_formula_reads_what_other_parts_have() {
    let works = Works::new(2, 1 << 30, &[]);
    let made = geometry(&works.work(&big(10), ["grid"]), "grid");
    let bench = works.bench();
    let up = Formula::attribute("N", ValueKind::Vector, [0.0; 3]);
    let faces = made.set(&bench, Domain::Face, &[("up", up)], None).unwrap();
    assert_eq!(
        faces.faces.get("up").unwrap().all::<f32>().unwrap()[..3],
        [0.0, 0.0, 1.0]
    );
}

/// A picture that was painted over, or a numbered one at another frame, must never show the result of the one before.
#[test]
fn a_node_that_reads_a_file_goes_by_what_is_in_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let works = Works::new(2, 1 << 20, MORE);
    let ask = |file: &str, frame: f64| {
        let mut scene = Scene::new();
        node(&mut scene, "a", "text_file", [("file", path(file).as_str().into())]);
        let time = Time { frame, fps: 24.0 };
        let results = works.ask_at(&scene, time, vec![want("a")], Urgency::View);
        let outcome = &results.all[&want("a")];
        assert_eq!(
            outcome.frames == Frames::NONE,
            file.contains('#'),
            "whether the view waits for it while playing"
        );
        match (&outcome.wrong, outcome.data.as_deref()) {
            (None, Some([Data::Value(long)])) => {
                Ok(Evaluator::new(std::slice::from_ref(long), |_| false).run(0, 1, 1, &[])[0][0])
            }
            _ => Err(format!("{:?}", results.wrong)),
        }
    };
    std::fs::write(path("a.txt"), "one").unwrap();
    assert_eq!(ask("a.txt", 0.0), Ok(3.0));
    std::fs::write(path("a.txt"), "three").unwrap();
    assert_eq!(ask("a.txt", 0.0), Ok(5.0));
    std::fs::write(path("b.0002.txt"), "at two").unwrap();
    assert_eq!(ask("b.####.txt", 2.0), Ok(6.0));
    let gone = ask("b.####.txt", 3.0).unwrap_err();
    assert!(gone.contains("b.0003.txt is missing"), "{gone}");
    if cfg!(target_os = "linux") {
        // here a path like a server's leads to an own folder, so it would be read
        let there = format!("/{}", path("a.txt"));
        let waits = ask(&there, 0.0).unwrap_err();
        assert!(waits.contains("not looked at yet"), "{waits}");
        outside::trust(&there);
        assert_eq!(ask(&there, 0.0), Ok(5.0), "worked out again once it may be");
    }
}

/// Films by numbered pictures, tiles, what an EXR file holds, and files that are gone.
#[test]
fn a_picture_can_be_a_film_or_tiles() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let save = |name: &str, x: f32| {
        let dot = image::Rgb([x, x, x]);
        let picture = image::DynamicImage::ImageRgb32F(image::ImageBuffer::from_pixel(1, 1, dot));
        match name.ends_with("exr") {
            true => picture.save(path(name)).unwrap(),
            false => picture.to_rgb8().save(path(name)).unwrap(),
        }
    };
    let works = Works::new(2, 1 << 20, MORE);
    let ask = |file: &str, at: [f64; 3], more: &[(&'static str, orrastra_scene::Value)], frame: f64| {
        let mut scene = Scene::new();
        node(&mut scene, "at", "value_vector", [("vector", at.into())]);
        let settings = [("image", path(file).as_str().into()), ("holds", "data".into())];
        let all = settings.into_iter().chain(more.iter().cloned());
        let all = all.map(|(id, value)| (id.into(), value)).collect();
        scene.set_node("a", orrastra_scene::Node::new("value_image", all, [0.0; 2]));
        scene.add_wire(orrastra_scene::Wire::new("at", "value", "a", "at"));
        let time = Time { frame, fps: 24.0 };
        let results = works.ask_at(&scene, time, vec![want("a")], Urgency::View);
        match (&results.all[&want("a")].wrong, results.all[&want("a")].data.as_deref()) {
            (None, Some([Data::Value(color), _])) => {
                let color = Evaluator::new(std::slice::from_ref(color), |_| false).run(0, 1, 1, &[]);
                Ok([color[0][0], color[0][1], color[0][2]].map(|x| (x * 10.0).round() / 10.0))
            }
            _ => Err(format!("{:?}", results.wrong)),
        }
    };
    let grey = |x: f32| Ok([x; 3]);
    let middle = [0.5, 0.5, 0.0];
    (1..=3).for_each(|n| save(&format!("film.000{n}.png"), n as f32 * 0.2));
    assert_eq!(ask("film.####.png", middle, &[], 2.0), grey(0.4));
    let film = [("frames", 3.into()), ("start", 10.into())];
    let round = [film[0].clone(), film[1].clone(), ("cyclic", true.into())];
    let shifted = [("frames", 2.into()), ("start", 10.into()), ("offset", 1.into())];
    for (more, frame, x) in [
        (&film[..], 1.0, 0.2),
        (&film, 11.0, 0.4),
        (&film, 99.0, 0.6),
        (&round, 13.0, 0.2),
        (&round, 9.0, 0.6),
        (&shifted, 10.0, 0.4),
    ] {
        assert_eq!(
            ask("film.####.png", middle, more, frame),
            grey(x),
            "{more:?} at {frame}"
        );
    }

    save("wall.1001.png", 0.2);
    save("wall.1012.png", 0.8);
    assert_eq!(ask("wall.<UDIM>.png", middle, &[], 1.0), grey(0.2));
    assert_eq!(ask("wall.<UDIM>.png", [1.5, 1.5, 0.0], &[], 1.0), grey(0.8));
    assert_eq!(
        ask("wall.<UDIM>.png", [1.5, 0.5, 0.0], &[], 1.0),
        Ok([1.0, 0.0, 1.0]),
        "pink"
    );
    save("wall.1002.png", 0.4);
    assert_eq!(
        ask("wall.<UDIM>.png", [1.5, 0.5, 0.0], &[], 1.0),
        grey(0.4),
        "a tile that came later"
    );

    save("light.exr", 3.0);
    assert_eq!(ask("light.exr", middle, &[("holds", "colour".into())], 1.0), grey(3.0));
    let gone = ask("none.<UDIM>.png", middle, &[], 1.0).unwrap_err();
    assert!(gone.contains("none.<UDIM>.png"), "{gone}");
}

/// `\textures` begins like a tab, and `\new` like a new line.
#[test]
fn a_windows_path_can_be_put_together_from_texts() {
    let works = Works::new(2, 1 << 20, &[]);
    let said = |pieces: [&str; 2], between: &str| {
        let mut scene = Scene::new();
        node(&mut scene, "whole", "text_join", [("between", between.into())]);
        for (id, text) in ["start", "end"].into_iter().zip(pieces) {
            node(&mut scene, id, "text_text", [("text", text.into())]);
            wire(&mut scene, &format!("{id}.text"), "whole.texts");
        }
        match works.work(&scene, ["whole"]).all[&want("whole")].data.as_deref() {
            Some([Data::Text(text)]) => text.to_string(),
            _ => panic!("no text"),
        }
    };
    let path = r"C:\shots\textures\new\wood.png";
    assert_eq!(said([r"C:\shots", r"\textures\new\wood.png"], ""), path);
    assert_eq!(said([r"C:\shots", r"textures\new\wood.png"], r"\"), path);
    assert_eq!(said([r"one\ttwo", r"\\three"], r"\n"), "one\ttwo\n\\three");
}

/// Otherwise a script, or a scene from somebody else, reads any file with a name in pieces that nobody can take for a path.
#[test]
fn a_name_made_of_pieces_opens_only_what_is_beside_the_scene() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    for made in ["film/maps", "film/.keys"] {
        std::fs::create_dir_all(path(made)).unwrap();
    }
    for made in [
        "film/maps/a.txt",
        "film/.keys/a.txt",
        "film/shot.orrastra",
        "secret.txt",
    ] {
        std::fs::write(path(made), "one").unwrap();
    }
    let works = Works::new(2, 1 << 20, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "start", "text_text", []);
    node(&mut scene, "end", "text_text", []);
    node(&mut scene, "whole", "text_join", [("between", "".into())]);
    node(&mut scene, "a", "text_file", []);
    wire(&mut scene, "start.text", "whole.texts");
    wire(&mut scene, "end.text", "whole.texts");
    wire(&mut scene, "whole.text", "a.file");
    let mut opens = |home: Option<&str>, name: &str, more: Option<&str>| {
        let whole = path(name);
        let (start, end) = whole.split_at(7);
        for (id, text) in [("start", start), ("end", end), ("more", more.unwrap_or_default())] {
            node(&mut scene, id, "text_text", [("text", text.into())]);
        }
        scene.set_home(home.map(path).as_deref().map(Path::new));
        let outcome = works.work(&scene, ["a"]).all[&want("a")].clone();
        if let Some(why) = &outcome.wrong {
            assert!(format!("{why:?}").contains("not in the scene's folder"), "{why:?}");
        }
        outcome.wrong.is_none()
    };
    let film = Some("film");
    assert!(opens(film, "film/maps/a.txt", None));
    assert!(!opens(None, "film/maps/a.txt", None), "the scene has no file yet");
    assert!(opens(film, "film/maps/a.txt", None), "it was saved there");
    for name in [
        "secret.txt",
        "film/../secret.txt",
        "film/.keys/a.txt",
        "film/shot.orrastra",
    ] {
        assert!(!opens(film, name, None), "{name}");
    }
    assert!(
        opens(film, "secret.txt", Some(&path("secret.txt"))),
        "the scene names it in full"
    );
}

/// Both happened to a reviewer: a number from a file asked for 500 GB, and a big file was read whole beside the limit.
#[test]
fn what_a_file_says_does_not_end_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let works = Works::new(2, 1 << 28, &[]);
    let refused = |of: &str, id: &str, name: &str, more: &[(&str, &str)]| {
        let path = folder.path().join(name);
        if !path.exists() {
            std::fs::File::create(&path).unwrap().set_len(400 << 20).unwrap();
        }
        let file = [(id, path.to_str().unwrap())];
        let settings = file.iter().chain(more).map(|(id, x)| ((*id).into(), (*x).into()));
        let mut scene = Scene::new();
        scene.set_node("it", orrastra_scene::Node::new(of, settings.collect(), [0.0; 2]));
        let results = works.ask(&scene, vec![want("it")], Urgency::View);
        results.all[&want("it")].wrong.as_ref().unwrap().to_string()
    };
    assert!(refused("value_image", "image", "big.hdr", &[]).contains("too big"));
    assert!(refused("value_ies", "file", "big.ies", &[]).contains("too big"));
    for size in ["68719476736", "1000", "0", "x"] {
        let why = refused("value_sound", "file", "sound.wav", &[("size", size)]);
        assert!(why.contains("FFT Size"), "{size}: {why}");
    }
}
