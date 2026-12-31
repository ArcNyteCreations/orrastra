// SPDX-License-Identifier: GPL-3.0-or-later
//! The process that simulates is killed, and so is the program that started it. The run goes on, and comes to the same bytes.

use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

use orrastra_core::{Desk, Folders, Going, SIMULATE, Start, simulate_here};
use orrastra_scene::{Map, Name, Node, Scene, Value, Wire};
use orrastra_store::Shelf;

const RUN: &str = env!("CARGO_BIN_EXE_orrastra-run");
const LAST: i64 = 30;

/// Two layers of points in each other, each a simulation of its own, that push each other apart.
fn write_scene(file: &Path, gravity: f64) {
    let mut scene = Scene::new();
    scene.set_top(
        "settings",
        Value::read(&format!(r#"{{"frame_start": 1, "frame_end": {LAST}}}"#)).unwrap(),
    );
    for (name, x) in [("a", 0.0), ("b", 0.05)] {
        let mut add = |part: &str, kind: &str, settings: Vec<(&str, Value)>| {
            let settings: Map = settings.into_iter().map(|(n, v)| (n.into(), v)).collect();
            scene.set_node(&format!("{name} {part}"), Node::new(kind, settings, [0.0; 2]));
        };
        add("grid", "grid", vec![("rows", 28.into()), ("columns", 28.into())]);
        add("aside", "transform_geometry", vec![("translate", [x, 0.0, 1.0].into())]);
        add("start", "sim_begin", vec![("start", 1.into()), ("substeps", 10.into())]);
        add("push", "push_apart", vec![]);
        add("step", "particle_step", vec![("gravity", [0.0, 0.0, gravity].into())]);
        add("end", "sim_end", vec![]);
        for (from, out, to, into) in [
            ("grid", "geometry", "aside", "geometry"),
            ("aside", "geometry", "start", "geometry"),
            ("start", "geometry", "push", "geometry"),
            ("push", "geometry", "step", "geometry"),
            ("step", "geometry", "end", "geometry"),
            ("start", "zone", "end", "zone"),
        ] {
            let id = |part: &str| Name::from(format!("{name} {part}"));
            scene.add_wire(Wire::new(&id(from), out, &id(to), into));
        }
    }
    fs::write(file, scene.write()).unwrap();
}

fn desk(home: &Path, file: &Path) -> Desk {
    let folders = Folders {
        person: home.join("person"),
        local: home.join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    desk.open_now(file).unwrap();
    desk
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(began.elapsed() < Duration::from_secs(120), "{what} never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn kill(process: u32) {
    let number = process.to_string();
    let did = match cfg!(windows) {
        true => Command::new("taskkill").args(["/F", "/PID", &number]).output(),
        false => Command::new("kill").args(["-9", &number]).output(),
    };
    did.unwrap(); // it may have ended by itself just now
}

/// How long ago something was put on the disk that a run can go on from.
fn since_kept(runs: &Path) -> Duration {
    let all = fs::read_dir(runs).unwrap().flatten();
    let newest = all.filter_map(|f| f.metadata().ok()?.modified().ok()).max().unwrap();
    SystemTime::now().duration_since(newest).unwrap_or_default()
}

fn frames(file: &Path) -> Vec<([u8; 32], Vec<u8>)> {
    let shelf = Shelf::new(&file.with_file_name("shot.orrastra.data").join("runs"));
    shelf.look().unwrap();
    let mut keys = shelf.keys();
    keys.sort();
    keys.into_iter().map(|key| (key, shelf.record(&key).unwrap())).collect()
}

/// Started once more by itself, this is the process that simulates.
fn main() -> ExitCode {
    if std::env::args().nth(1).is_some_and(|a| a == SIMULATE) {
        return simulate_here();
    }
    killed_at_any_moment_it_goes_on_with_the_same_bytes();
    a_bake_is_made_whatever_is_done_meanwhile();
    ExitCode::SUCCESS
}

fn killed_at_any_moment_it_goes_on_with_the_same_bytes() {
    let [here, there] = [0, 1].map(|_| tempfile::tempdir().unwrap());
    let [shot, calm] = [&here, &there].map(|home| home.path().join("shot.orrastra"));
    write_scene(&shot, -0.5);
    write_scene(&calm, -0.5);
    // one that nobody disturbs, beside it
    let other = desk(there.path(), &calm);
    other.run("simulate", []);
    let runs = shot.with_file_name("shot.orrastra.data").join("runs");
    let began = Instant::now();
    let mut chance = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let mut wait = || {
        chance = chance
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        Duration::from_millis((chance >> 32) % 900)
    };
    // a quick machine has to have something left for the second half
    let quarter_there = || {
        let shelf = Shelf::new(&runs);
        runs.exists() && shelf.look().is_ok() && shelf.keys().len() >= LAST as usize
    };
    // the program that was started is killed: what it started ends too, once it saved what it had
    for _ in 0..5 {
        if quarter_there() {
            break;
        }
        let mut run = Command::new(RUN)
            .env("ORRASTRA_HOME", here.path())
            .arg(&shot)
            .args(["--code", "app.simulate()\nprint(app.simulated_frames(wait=True))"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let (started, wait) = (Instant::now(), Duration::from_millis(600) + wait());
        while started.elapsed() < wait && !quarter_there() {
            std::thread::sleep(Duration::from_millis(20));
        }
        run.kill().unwrap();
        run.wait().unwrap();
        if runs.exists() {
            assert!(since_kept(&runs) < Duration::from_secs(10));
        }
    }
    // only the process that simulates is killed: another one starts by itself
    let desk = desk(here.path(), &shot);
    desk.run("simulate", []);
    let mut killed: Vec<u32> = vec![];
    while killed.len() < 5 && !all_there(&desk) {
        std::thread::sleep(Duration::from_millis(5));
        let said = || desk.notice().map(|n| n.text);
        assert!(
            began.elapsed() < Duration::from_secs(120),
            "it stands still: {:?}",
            said()
        );
        let at_work = |now: &Going| now.frame.is_some() && !killed.contains(&now.process);
        if let Some(now) = desk.simulating().now.filter(at_work) {
            std::thread::sleep(wait() / 3);
            kill(now.process);
            killed.push(now.process);
            assert!(since_kept(&runs) < Duration::from_secs(10));
        }
    }
    let killed = killed.len();
    println!("killed {killed} times after {:?}", began.elapsed());
    assert!(killed > 2, "it was too quick to be killed");
    until("the last frame", || all_there(&desk));
    until("the end", || desk.simulating().now.is_none());
    desk.close();

    until("the last frame", || all_there(&other));
    until("the end", || other.simulating().now.is_none());
    other.close();
    let (kept, calm) = (frames(&shot), frames(&calm));
    // two simulations, and each frame also under the key that holds when the code gets better
    assert_eq!(calm.len(), 4 * LAST as usize);
    assert!(kept == calm, "{} frames against {}", kept.len(), calm.len());
    a_script_has_damaged_frames_made_again(here.path(), &shot);
}

fn a_script_has_damaged_frames_made_again(home: &Path, shot: &Path) {
    let script = format!(
        "import zlib
def look():
    said, bad = [], 0
    for frame in range(1, {LAST} + 1):
        try:
            said.append(zlib.crc32(app.get_data(node='a end', attribute='P', frame=frame)))
        except Exception:
            bad += 1
    return bad, said
bad, _ = look()
app.simulate()
app.simulated_frames(wait=True)
print(bad, *look())"
    );
    let look = || {
        let mut run = Command::new(RUN);
        let run = run.env("ORRASTRA_HOME", home).arg(shot).args(["--code", &script]);
        let did = run.output().unwrap();
        let said = String::from_utf8_lossy(&did.stdout).trim().to_owned();
        let words = said
            .split_once(' ')
            .map(|(bad, rest)| (bad.parse().ok(), rest.to_owned()));
        words.unwrap_or_else(|| panic!("{said} {}", String::from_utf8_lossy(&did.stderr)))
    };
    let right = look();
    assert_eq!(right.0, Some(0));
    for pack in orrastra_store::packs(&shot.with_file_name("shot.orrastra.data").join("runs")).unwrap() {
        let mut bytes = fs::read(&pack).unwrap();
        let long = bytes.len();
        (1..8).for_each(|i| bytes[long * i / 8] ^= 1);
        fs::write(pack, bytes).unwrap();
    }
    let healed = look();
    println!("{:?} frames were damaged", healed.0);
    assert!(healed.0 > Some(0) && healed.1 == right.1, "{healed:?}");
}

/// Saved under another name while one is made and one waits, and Simulate is chosen too.
fn a_bake_is_made_whatever_is_done_meanwhile() {
    let home = tempfile::tempdir().unwrap();
    let [shot, other] = ["shot", "other"].map(|name| home.path().join(name).with_extension("orrastra"));
    write_scene(&shot, -0.5);
    let mut scene = Scene::read(&fs::read_to_string(&shot).unwrap()).unwrap();
    for id in ["a push", "b push"] {
        // so they are two runs
        scene.set_node(id, Node::new("transform_geometry", Map::default(), [0.0; 2]));
    }
    fs::write(&shot, scene.write()).unwrap();
    let desk = desk(home.path(), &shot);
    desk.run("bake_simulation", []);
    until("one at work", || {
        let all = desk.simulating();
        all.waiting == 1 && all.now.is_some_and(|now| now.frame.is_some())
    });
    desk.run("simulate", []);
    desk.run("save_scene", [("path", other.to_str().unwrap().into())]);
    let baked = |end: &str| desk.now().scene.nodes().get(end).unwrap().all().get("baked").is_some();
    until("the bake", || baked("a end") && baked("b end"));
    assert_eq!(desk.now().file.as_ref(), Some(&other));
    desk.close();
}

fn all_there(desk: &Desk) -> bool {
    let engine = desk.engine();
    let wish = engine.simulations(&desk.now().scene, None).remove(0).unwrap();
    desk.frames_of(&wish.run).there == [[1, LAST]]
}
