// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does with a simulation, from playing it to keeping it. It is made in a process beside this one, as in the program.

mod stage;

use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use orrastra_core::{Job, SIMULATE, Urgency, simulate_here};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Name, Node, Object, Scene, Value, Wire};
use stage::{Camera, Stage};

const LAST: i64 = 40;

/// Started once more by itself, this is the process that simulates.
fn main() -> ExitCode {
    if std::env::args().nth(1).is_some_and(|a| a == SIMULATE) {
        return simulate_here();
    }
    playing_begins_once_it_is_known_what_is_simulated();
    a_simulation_is_played_changed_stopped_and_kept();
    playing_goes_on_when_a_simulation_fails();
    ExitCode::SUCCESS
}

/// Two sheets of points that fall through each other and push each other away.
fn scene() -> Scene {
    let mut scene = Scene::new();
    let settings = format!(r#"{{"frame_start": 1, "frame_end": {LAST}}}"#);
    scene.set_top("settings", Value::read(&settings).unwrap());
    for (name, x) in [("a", 0.0), ("b", 0.05)] {
        let id = |part: &str| Name::from(format!("{name} {part}"));
        let mut before: Option<Name> = None;
        for (part, kind, settings) in [
            ("grid", "grid", vec![("rows", 20.into()), ("columns", 20.into())]),
            ("aside", "transform_geometry", vec![("translate", [x, 0.0, 1.0].into())]),
            ("start", "sim_begin", vec![("start", 1.into()), ("substeps", 6.into())]),
            ("push", "push_apart", vec![]),
            ("step", "particle_step", vec![("gravity", [0.0, 0.0, -0.5].into())]),
            ("end", "sim_end", vec![]),
        ] {
            let settings: Map = settings
                .into_iter()
                .map(|(n, v): (&str, Value)| (n.into(), v))
                .collect();
            scene.set_node(&id(part), Node::new(kind, settings, [0.0; 2]));
            if let Some(before) = before.replace(id(part)) {
                scene.add_wire(Wire::new(&before, "geometry", &id(part), "geometry"));
            }
        }
        scene.add_wire(Wire::new(&id("start"), "zone", &id("end"), "zone"));
        scene.set_object(name, Object::new(name, Some(&id("end"))));
    }
    scene
}

/// The height of the first point of the first sheet, as the view gets it.
fn height(s: &Stage, frame: i64) -> Option<f32> {
    let engine = s.window.desk().engine();
    let results = engine.results("view");
    let is_it = results.done && results.version == s.now().version && results.time.frame == frame as f64;
    let (_, outcome) = results
        .all
        .iter()
        .find(|(want, _)| *want.node == *"a end")
        .filter(|_| is_it)?;
    match (&outcome.wrong, outcome.data.as_deref()?) {
        (None, [Data::Geometry(shape), ..]) => Some(shape.points.get("P")?.all::<f32>().unwrap()[2]),
        _ => None,
    }
}

/// On a slow machine it ran ahead of a scene that was just opened, and jumped back.
fn playing_begins_once_it_is_known_what_is_simulated() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("shot.orrastra");
    std::fs::write(&file, scene().write()).unwrap();
    let mut s = Stage::new();
    s.until(|_| true);
    s.window.desk().open_now(&file).unwrap();
    // so slow that nothing is worked out
    let (goes_on, waits) = std::sync::mpsc::channel::<()>();
    let waits = Arc::new(Mutex::new(waits));
    let jobs = s.window.desk().jobs();
    for _ in 0..jobs.threads() + 2 {
        let waits = waits.clone();
        let wait = move |_: &Arc<Job>| {
            let _ = waits.lock().unwrap().recv();
            Ok(())
        };
        jobs.start("", "Wait", Urgency::ALL[0], wait, |_| {});
    }
    s.step(vec![]); // the window takes the scene
    s.window.look().plays = true;
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(400) {
        s.step(vec![]);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(s.window.look().time, Some(1.0));
    drop(goes_on);
    wait(&mut s, "the third frame", |s| {
        s.window.desk().engine().results("view").time.frame >= 3.0
    });
    s.window.desk().close();
}

/// "b" takes in what "a" is at every moment, only "b" is shown, and "a" flies apart after a few frames.
fn playing_goes_on_when_a_simulation_fails() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("shot.orrastra");
    let mut scene = scene();
    for (push, by) in [("a push", 1e9), ("b push", 1.0)] {
        let grows = [("scale".into(), [by; 3].into())].into_iter().collect();
        scene.set_node(push, Node::new("transform_geometry", grows, [0.0; 2]));
    }
    scene.set_node("all", Node::new("merge_geometry", Map::default(), [0.0; 2]));
    scene.add_wire(Wire::new("b push", "geometry", "all", "geometry"));
    scene.add_wire(Wire::new("a end", "geometry", "all", "geometry"));
    scene.set_wires_in("b step", vec![Wire::new("all", "geometry", "b step", "geometry")]);
    scene.remove_object("a");
    std::fs::write(&file, scene.write()).unwrap();
    let mut s = Stage::new();
    s.window.desk().open_now(&file).unwrap();
    s.until(|_| true);
    s.window.look().plays = true;
    wait(&mut s, "the last frame", |s| {
        s.window.desk().engine().results("view").time.frame as i64 >= LAST
    });
    let why = s.window.desk().notice().unwrap().text;
    assert!(why.contains("can't go on"), "{why}");
    s.window.desk().close();
}

#[track_caller]
fn wait(s: &mut Stage, what: &str, is: impl Fn(&Stage) -> bool) {
    let began = Instant::now();
    while !is(s) {
        s.step(vec![]);
        let said = || (s.window.desk().notice().map(|n| n.text), said(s));
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "{what} never came: {:?}",
            said()
        );
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn said(s: &Stage) -> Vec<String> {
    let all = s.tree.iter().flat_map(|t| &t.nodes);
    all.filter_map(|(_, n)| Some(n.label()?.to_owned())).collect()
}

fn frames(s: &Stage) -> Vec<[i64; 2]> {
    let desk = s.window.desk();
    let all = desk.engine().simulations(&desk.now().scene, None);
    desk.frames_of(&all[0].as_ref().unwrap().run).there
}

fn a_simulation_is_played_changed_stopped_and_kept() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("shot.orrastra");
    std::fs::write(&file, scene().write()).unwrap();
    let mut s = Stage::new();
    s.size = [1440.0, 1100.0];
    s.window.desk().open_now(&file).unwrap();
    s.until(|_| true);

    // playing goes as far as it is simulated and on as that comes, and the window keeps its pace meanwhile
    let mut camera = Camera::new(&s);
    s.click_on("Frame All   Home");
    s.window.look().plays = true;
    let (mut longest, mut before) = (Duration::ZERO, 0);
    let shown = |s: &Stage| s.window.desk().engine().results("view").time.frame as i64;
    while before < LAST {
        let began = Instant::now();
        s.step(vec![]);
        longest = longest.max(began.elapsed());
        let now = shown(&s);
        assert!(
            now >= before || frames(&s) == [[1, LAST]],
            "it went from {before} to {now}"
        );
        let there = frames(&s);
        assert!(
            now <= 2 || there.first().is_some_and(|[_, to]| now <= to + 1),
            "{now} is far from {there:?}"
        );
        if before < LAST / 3 && now >= LAST / 3 {
            camera.save(&mut s, "simulation-plays");
            s.began -= Duration::from_millis(1200); // as if that picture took so long that playing is past the last frame
        }
        before = now;
        std::thread::sleep(Duration::from_millis(4));
    }
    println!("the longest picture took {longest:?}");
    assert!(longest < Duration::from_millis(250), "{longest:?}");
    s.window.look().plays = false;
    s.window.look().time = Some(LAST as f64);
    let last = |s: &Stage| height(s, LAST);
    let all = |s: &Stage| frames(s) == [[1, LAST]];
    wait(&mut s, "the last frame", |s| last(s).is_some());
    let first_way = last(&s);

    // another setting never shows what was, and undo finds that again without simulating
    let gravity = |s: &Stage, by: f64| {
        let args = [
            ("node", "a step".into()),
            ("param", "gravity".into()),
            ("value", [0.0, 0.0, by].into()),
        ];
        s.window.desk().run("set_node_param", args);
    };
    // waits until the scene has it, for until then all that is asked is about the way before
    let to_gravity = |s: &mut Stage, by: f64| {
        let version = s.now().version;
        gravity(s, by);
        wait(s, "the setting", |s| s.now().version > version);
    };
    to_gravity(&mut s, -1.0);
    wait(&mut s, "the other way", |s| last(s).is_some());
    let second_way = last(&s);
    assert_ne!(first_way, second_way);
    s.window.desk().run("undo", []);
    wait(&mut s, "what was", |s| last(s) == first_way);

    // stopped in the middle nothing goes on by itself, and then it does where it was
    to_gravity(&mut s, -2.0);
    wait(&mut s, "some frames", |s| {
        frames(s).first().is_some_and(|[_, to]| *to > 3) && s.find("Stop Simulating").is_some()
    });
    // a hand holds the button for a moment, and the text beside it goes on meanwhile
    let button = s.find("Stop Simulating").unwrap().1.middle();
    let at = |s: &Stage| s.window.desk().simulating().now.and_then(|now| now.frame);
    s.go(button);
    s.press();
    let pressed = at(&s);
    wait(&mut s, "the next frame", |s| at(s) != pressed);
    s.step(vec![]);
    s.release();
    wait(&mut s, "the stop", |s| {
        let now = s.window.desk().simulating();
        now.stopped && now.now.is_none()
    });
    let there = frames(&s);
    let began = Instant::now();
    wait(&mut s, "a while", |_| began.elapsed() > Duration::from_millis(700));
    assert!(frames(&s) == there && !all(&s), "{there:?}");
    camera.save(&mut s, "simulation-stopped");
    s.click_on("Simulate");
    wait(&mut s, "the rest", |s| all(s) && last(s).is_some());
    let third_way = last(&s);

    // a bake stays whatever changes, until it is freed
    s.window.desk().run("select", [("objects", "a".into())]);
    s.window.desk().run("select_nodes", [("nodes", "a end".into())]);
    wait(&mut s, "the button", |s| s.find("Bake Simulation").is_some());
    s.until(|_| true);
    s.click_on("Bake Simulation");
    wait(&mut s, "the bake", |s| s.find("Free Bake").is_some());
    to_gravity(&mut s, 3.0);
    s.until(|_| true);
    wait(&mut s, "the bake", |s| last(s) == third_way);
    camera.save(&mut s, "simulation-baked");

    // the frames go where the scene goes
    let there = home.path().join("elsewhere");
    std::fs::create_dir(&there).unwrap();
    let there = there.join("shot.orrastra");
    s.window
        .desk()
        .run("save_scene", [("path", there.to_str().unwrap().into())]);
    s.until(|now| now.file.as_ref() == Some(&there));
    s.window.look().time = Some(1.0);
    s.until(|_| true);
    std::fs::remove_dir_all(file.with_file_name("shot.orrastra.data")).unwrap();
    s.window.look().time = Some(LAST as f64);
    wait(&mut s, "the bake elsewhere", |s| last(s) == third_way);

    s.click_on("Free Bake");
    wait(&mut s, "the newest way", |s| {
        last(s).is_some_and(|now| Some(now) != third_way)
    });
    s.window.desk().close();
}
