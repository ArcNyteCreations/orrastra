// SPDX-License-Identifier: GPL-3.0-or-later
//! Nothing a person did is lost, whenever the program ends: it is killed for real here, and brought back.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use orrastra_core::{Ask, Desk, Folders, Session, Start, State};
use orrastra_scene::{Scene, Value};
use orrastra_store::{Budget, Shelf, Store};

const LONG: Duration = Duration::from_secs(30);

fn folders(home: &Path) -> Option<Folders> {
    Some(Folders {
        person: home.join("person"),
        local: home.join("local"),
    })
}

fn open(home: &Path) -> Desk {
    Desk::open_in(folders(home), Start::default(), || {})
}

fn until(desk: &Desk, what: impl Fn(&State) -> bool) -> Arc<State> {
    let began = Instant::now();
    while desk.behind() || !what(&desk.now()) {
        assert!(began.elapsed() < LONG, "it never came; notice: {:?}", desk.notice());
        std::thread::sleep(Duration::from_micros(200));
    }
    desk.now()
}

/// Does a command and waits for it.
fn go<const N: usize>(desk: &Desk, id: &str, args: [(&str, Value); N]) -> Arc<State> {
    desk.run(id, args);
    until(desk, |_| true)
}

fn sessions(desk: &Desk) -> Vec<Session> {
    let (to, from) = channel();
    desk.sessions(move |all| to.send(all).unwrap());
    from.recv_timeout(LONG).unwrap()
}

/// Brings back the newest crashed session.
fn recover(home: &Path) -> (Desk, Arc<State>) {
    let desk = open(home);
    let all = sessions(&desk);
    let one = all
        .iter()
        .find(|s| s.crashed)
        .unwrap_or_else(|| panic!("nothing crashed in {all:?}"));
    let before = desk.now().version;
    desk.recover(&one.folder, before);
    let now = until(&desk, |s| s.version != before);
    (desk, now)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex()[..16].to_owned()
}

/// What the person made, without how it is looked at and when it was saved: only the file has those.
fn text(mut scene: Scene) -> String {
    scene.set_top("window", Value::Null);
    scene.set_top("info", Value::Null);
    scene.write()
}

fn in_file(path: &Path) -> String {
    text(orrastra_scene::open(path, |_| Ok(())).unwrap())
}

/// The scene; and with it what is picked and all there is to undo and redo.
fn sums(desk: &Desk) -> [String; 2] {
    let (state, history) = (desk.now(), desk.history());
    let scene = hash(&text(state.scene.clone()));
    let steps = [&history.done, &history.undone];
    let picked = (&state.picked, &state.active, &state.collections, &state.parts);
    let all = format!("{scene}{picked:?}{steps:?}");
    [scene, hash(&all)]
}

/// Numbers that look like chance and are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// What is killed writes a line this often, whatever else it does.
const PULSE: Duration = Duration::from_millis(20);

/// How much of this time the machine did not even let a line be written that waits for nothing, and what the disk refused meanwhile.
fn held_up(home: &Path, from: u64, to: u64) -> (u64, Vec<String>) {
    let text = fs::read_to_string(home.join("pulse")).unwrap_or_default();
    let whole = text.rsplit_once('\n').map_or("", |t| t.0);
    let all: Vec<(u64, &str)> = whole
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(when, trouble)| (when.parse().unwrap(), trouble))
        .collect();
    let within = all.iter().map(|p| p.0).filter(|when| (from..to).contains(when));
    let times: Vec<u64> = [from].into_iter().chain(within).chain([to]).collect();
    let gaps = times.windows(2).map(|t| t[1].saturating_sub(t[0]));
    let late = gaps.filter(|gap| *gap > 100).map(|gap| gap - PULSE.as_millis() as u64);
    let troubles = all.iter().filter(|p| p.0 >= from && !p.1.is_empty());
    (
        late.sum(),
        troubles
            .map(|p| format!("{} ms before: {}", to.saturating_sub(p.0), p.1))
            .collect(),
    )
}

/// Not a test of its own: what is killed below. It works like a restless person, and writes down when it began each thing and what
/// the scene was after it.
#[test]
fn worker() {
    let Some(home) = std::env::var_os("ORRASTRA_KILLED").map(PathBuf::from) else {
        return;
    };
    let seed: u64 = std::env::var("ORRASTRA_SEED").unwrap().parse().unwrap();
    let mut dice = Dice(seed * 7919 + 1);
    let mut log = fs::File::create(home.join("log")).unwrap();
    let desk = open(&home);
    let mut say = |desk: &Desk, what: &str| {
        let [scene, all] = sums(desk);
        writeln!(log, "{} {scene} {all} {what}", now_ms()).unwrap();
    };
    say(&desk, "began");
    let mut pulse = fs::File::create(home.join("pulse")).unwrap();
    let beside = desk.clone();
    std::thread::spawn(move || {
        loop {
            let trouble = beside.trouble().unwrap_or_default().replace('\n', " ");
            writeln!(pulse, "{} {trouble}", now_ms()).unwrap();
            std::thread::sleep(PULSE);
        }
    });
    let mut drags = 0;
    for file in 0..u32::MAX {
        for _ in 0..40 + dice.roll(80) {
            let x = dice.roll(100) as f64 / 8.0;
            let by = || ("by", Value::from([x, -0.0, 0.1 + x]));
            match dice.roll(23) {
                0..=2 => drop(go(&desk, "add_cube", [])),
                3 => drop(go(&desk, "add_sphere", [])),
                4 => drop(go(&desk, "select_all", [])),
                5 => drop(go(&desk, "undo", [])),
                6 => (0..dice.roll(6)).for_each(|_| drop(go(&desk, "undo", []))),
                7 => drop(go(&desk, "redo", [])),
                8 => drop(go(&desk, "duplicate", [])),
                9 => drop(go(&desk, "delete", [])),
                10 => drop(go(&desk, "parent", [])),
                11 => drop(go(&desk, "rename", [("label", "Ding \"ö\"\n".into())])),
                12 if desk.now().scene.objects().len() < 200 => {
                    let mut code = "for i in range(3):\n    app.add_cube()\n    app.move(by=[i, 0, 0])\n".to_owned();
                    if x > 6.0 {
                        let path = home.join(format!("shot{file}.orrastra"));
                        code += &format!("app.save_scene(path={path:?})\napp.add_cone()\n");
                    }
                    go(&desk, "run_script", [("code", code.as_str().into())]);
                    while desk.python().running().is_some() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                13 => {
                    drags += 1;
                    for i in 0..dice.roll(60) {
                        desk.ask(Ask {
                            id: "move".into(),
                            args: [("by".into(), [i as f64 / 7.0, x, 0.0].into())].into_iter().collect(),
                            drag: Some(drags),
                        });
                        until(&desk, |_| true);
                        say(&desk, "drags");
                        std::thread::sleep(Duration::from_millis(4));
                    }
                }
                14 => {
                    let path = home.join(format!("shot{file}.orrastra"));
                    desk.run("save_scene", [("path", path.to_str().unwrap().into())]);
                    until(&desk, |s| s.file.as_ref() == Some(&path));
                }
                15 => drop(go(&desk, "group", [])),
                16 => drop(go(&desk, "order_objects", [])),
                17 => drop(go(&desk, "hold", [("mark", "good".into())])),
                18 => drop(go(&desk, "fetch", [])),
                19 => drop(go(&desk, "insert_key", [("frame", x.into())])),
                20 => drop(go(&desk, "shift_time", [("by", x.into())])),
                21 => {
                    let side = r#"{"kind": "face", "of": [{"shape": "a", "face": "+x"}], "rest": [0.1, 0.2, 0.3]}"#;
                    let parts = Value::List([Value::read(side).unwrap()].into());
                    drop(go(&desk, "select_parts", [("parts", parts), ("how", "toggle".into())]));
                }
                _ => drop(go(&desk, "move", [by()])),
            }
            say(&desk, "did");
        }
        let (path, opened) = (home.join(format!("shot{file}.orrastra")), desk.now());
        desk.run("save_scene", [("path", path.to_str().unwrap().into())]);
        until(&desk, |s| !s.changed());
        say(&desk, "saved");
        desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
        until(&desk, |s| s.version > opened.version && s.undo.is_none());
        say(&desk, "opened");
    }
}

fn start(home: &Path, seed: u64) -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["worker", "--exact", "--nocapture"])
        .env("ORRASTRA_KILLED", home)
        .env("ORRASTRA_SEED", seed.to_string())
        // for half of them the first whole copy takes long, as that of a big scene does
        .env("ORRASTRA_SLOW_DISK", (seed % 2 * 400).to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Kills it at some moment and compares what comes back with what was there.
fn kill_once(seed: u64) {
    let home = tempfile::tempdir().unwrap();
    let mut child = start(home.path(), seed);
    // some live long enough to lose more than may be lost
    let long = if seed.is_multiple_of(5) { 6000 } else { 0 };
    let wait = Dice(seed * 31 + 5).roll(2500) + 300 + long;
    std::thread::sleep(Duration::from_millis(wait));
    child.kill().unwrap();
    let killed = now_ms();
    child.wait().unwrap();

    let log = fs::read_to_string(home.path().join("log")).unwrap();
    let whole = log.rsplit_once('\n').map_or("", |l| l.0);
    let log: Vec<Vec<&str>> = whole.lines().map(|l| l.split(' ').collect()).collect();
    let time = |line: &[&str]| line[0].parse::<u64>().unwrap();
    let Some(last) = log.last() else {
        return; // it was still starting
    };
    let check = |ended: u64| {
        let lost = killed.saturating_sub(ended);
        let (held, troubles) = held_up(home.path(), ended, killed);
        assert!(
            lost.saturating_sub(held) <= 5000,
            "seed {seed}: {lost} ms are lost, and the machine was held up for {held} of them; the disk refused: {troubles:?}"
        );
    };
    let desk = open(home.path());
    let Some(one) = sessions(&desk).into_iter().find(|s| s.crashed) else {
        // it had just begun, or saved, or opened what it saved
        let all = fs::read_dir(home.path()).unwrap().flatten().map(|f| f.path());
        let saved = all.filter(|p| p.extension().is_some_and(|e| e == "orrastra"));
        let mut known: HashSet<String> = saved.map(|p| hash(&in_file(&p))).collect();
        known.insert(log[0][1].into());
        let there = log.iter().rposition(|l| known.contains(l[1]));
        let ended = there.and_then(|i| log.get(i + 1)).map_or(killed, |l| time(l));
        assert!(there.is_some(), "seed {seed}: the last scene is nowhere");
        check(ended);
        return;
    };
    desk.recover(&one.folder, desk.now().version);
    until(&desk, |s| s.version > 1);
    assert!(!desk.notice().unwrap().bad, "seed {seed}: {:?}", desk.notice());
    let [_, back] = sums(&desk);
    // the last time it was like this, and when that ended
    let ended = match log.iter().rposition(|l| l[2] == back) {
        Some(i) => log.get(i + 1).map_or(killed, |l| time(l)),
        None => {
            // what was being done when it was killed, and not written into the log any more
            assert!(killed < time(last) + 1500, "seed {seed}: what came back never was");
            killed
        }
    };
    check(ended);

    let known: HashSet<&str> = log.iter().map(|l| l[1]).collect();
    let steps = desk.history().done.len();
    assert_eq!(steps, one.steps, "seed {seed}");
    for left in (0..steps).rev() {
        go(&desk, "undo", []);
        assert_eq!(desk.history().done.len(), left, "seed {seed}");
        assert!(known.contains(&*sums(&desk)[0]), "seed {seed}: step {left} never was");
    }
    desk.close();
}

#[test]
fn killed_at_any_moment_it_comes_back() {
    let many: u64 = std::env::var("ORRASTRA_KILLS").map_or(30, |n| n.parse().unwrap());
    let next = std::sync::atomic::AtomicU64::new(1);
    std::thread::scope(|scope| {
        for _ in 0..5 {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if seed > many {
                        return;
                    }
                    kill_once(seed);
                }
            });
        }
    });
}

#[test]
fn every_crashed_session_is_offered_and_goes_on() {
    let home = tempfile::tempdir().unwrap();
    for i in 1..=2 {
        let desk = open(home.path());
        (0..i).for_each(|_| drop(go(&desk, "add_cube", [])));
        assert_eq!(sessions(&desk).len(), i - 1, "one that is open is not offered");
        desk.break_off().unwrap();
    }
    // one that was only looked at leaves nothing
    let idle = open(home.path());
    idle.close();
    let desk = open(home.path());
    let all = sessions(&desk);
    let about: Vec<_> = all.iter().map(|s| (s.crashed, s.objects, s.steps, &*s.name)).collect();
    assert_eq!(about, [(true, 2, 2, "untitled"), (true, 1, 1, "untitled")]);
    let (told, tell) = channel();
    desk.put_away(&all[0].folder, move || told.send(()).unwrap());
    tell.recv_timeout(LONG).unwrap();
    let about: Vec<_> = sessions(&desk).iter().map(|s| (s.crashed, s.objects)).collect();
    assert_eq!(about, [(false, 2), (true, 1)]);
    desk.close();

    // what is brought back goes on in the same session: another crash loses nothing either, nor the undo history
    let (desk, now) = recover(home.path());
    assert!(now.changed());
    go(&desk, "add_sphere", []);
    desk.run("hold", [("mark", "good".into())]);
    go(&desk, "select_all", []);
    go(&desk, "delete", []);
    go(&desk, "undo", []);
    let sum = sums(&desk);
    desk.break_off().unwrap();
    let (desk, now) = recover(home.path());
    assert_eq!(sums(&desk), sum);
    let history = desk.history();
    assert_eq!(
        (history.done.len(), history.undone.len(), history.marks.len()),
        (2, 1, 1)
    );
    assert_eq!(go(&desk, "redo", []).scene.objects().len(), 0);
    go(&desk, "fetch", []);
    assert_eq!(desk.now().scene.write(), now.scene.write());
    assert_eq!(go(&desk, "undo", []).scene.objects().len(), 0, "fetching is a step");

    // closed by hand: not offered, and there for some days
    desk.close();
    let desk = open(home.path());
    let all = sessions(&desk);
    assert_eq!(all.iter().map(|s| s.crashed).collect::<Vec<_>>(), [false, false]);
    desk.close();
}

#[test]
fn undone_steps_come_back_after_a_change_by_mistake() {
    let desk = Desk::open(|| {});
    (0..5).for_each(|_| drop(go(&desk, "add_cube", [])));
    let five = desk.now().scene.write();
    (0..4).for_each(|_| drop(go(&desk, "undo", [])));
    go(&desk, "add_sphere", []);
    assert!(desk.notice().unwrap().text.contains("4 undone steps were dropped"));
    let sphere = desk.now().scene.write();
    go(&desk, "restore_undone", []);
    assert_eq!(desk.history().undone.len(), 4);
    go(&desk, "restore_undone", []);
    assert_eq!(
        go(&desk, "redo", []).scene.write(),
        sphere,
        "the change is not lost either"
    );
    go(&desk, "undo", []);
    go(&desk, "restore_undone", []);
    (0..4).for_each(|_| drop(go(&desk, "redo", [])));
    assert_eq!(desk.now().scene.write(), five);
    go(&desk, "add_cube", []);
    assert_eq!(desk.now().spare, 0);
}

#[test]
fn a_file_that_someone_else_changed_is_not_saved_over() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("shot.orrastra");
    let save = |desk: &Desk| desk.run("save_scene", [("path", path.to_str().unwrap().into())]);
    let open_it = |desk: &Desk| {
        desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
        until(desk, |s| s.file.is_some());
    };
    let mine = open(home.path());
    go(&mine, "add_cube", []);
    save(&mine);
    until(&mine, |s| !s.changed());
    let theirs = open(home.path());
    open_it(&theirs);
    until(&theirs, |_| {
        theirs
            .notice()
            .is_some_and(|n| n.text.contains("open in another Orrastra"))
    });
    go(&theirs, "add_sphere", []);
    // a text so big that it lies beside the file
    let node = go(&theirs, "add_node", [("type", "attribute_create".into())]).nodes[0].clone();
    let big = [
        ("node", (&*node).into()),
        ("param", "text".into()),
        ("value", "a".repeat(70_000).as_str().into()),
    ];
    go(&theirs, "set_node_param", big);
    theirs.run("save", []);
    until(&theirs, |s| !s.changed());
    let their_file = fs::read(&path).unwrap();
    // and a frame they simulated
    let frames = |file: &str| Shelf::new(&home.path().join(file).join("runs"));
    let store = Store::new(home.path().join("cache"), false, &Budget::new(1 << 20), 1 << 20, |_| {
        None
    });
    store.use_shelf(Some(frames("shot.orrastra.data")));
    store.shelve(&[7; 32], b"a frame", std::iter::empty()).unwrap();

    go(&mine, "add_cone", []);
    mine.run("save", []);
    until(&mine, |_| mine.conflict().is_some());
    assert_eq!(mine.conflict().unwrap().bytes, their_file.len() as u64);
    assert!(mine.now().changed());
    assert_eq!(fs::read(&path).unwrap(), their_file);
    mine.run("save", [("replace", true.into())]);
    until(&mine, |s| !s.changed());
    assert!(mine.conflict().is_none());
    let kept = home.path().join("shot (theirs).orrastra");
    assert_eq!(fs::read(&kept).unwrap(), their_file);
    orrastra_scene::data::clean_up(&path, false).unwrap();
    assert_eq!(in_file(&kept), text(theirs.now().scene.clone()));
    let frames = frames("shot (theirs).orrastra.data");
    frames.look().unwrap();
    assert_eq!(frames.record(&[7; 32]).as_deref(), Some(&b"a frame"[..]));
    assert_eq!(in_file(&path), text(mine.now().scene.clone()));

    // another date alone is no change
    let file = fs::File::options().append(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(9)).unwrap();
    drop(file);
    go(&mine, "add_cube", []);
    mine.run("save", []);
    until(&mine, |s| !s.changed());

    // a script's save is held to the same, and is known to be ours
    let script = |code: &str| {
        mine.run("run_script", [("code", code.into())]);
        until(&mine, |_| mine.python().running().is_none());
    };
    go(&mine, "add_cube", []);
    fs::write(&path, &their_file).unwrap();
    script("app.save()");
    assert_eq!(fs::read(&path).unwrap(), their_file);
    assert!(mine.now().changed());
    mine.run("save", [("replace", true.into())]);
    until(&mine, |s| !s.changed());
    script("app.add_cube()\napp.save()");
    until(&mine, |s| !s.changed());
    assert_eq!(in_file(&path), text(mine.now().scene.clone()));
    go(&mine, "add_cube", []);
    mine.run("save", []);
    until(&mine, |s| !s.changed());

    // after a crash too: what is brought back knows that the file is no longer the one it was made from
    go(&mine, "add_cube", []);
    mine.break_off().unwrap();
    fs::write(&path, &their_file).unwrap();
    let (mine, _) = recover(home.path());
    assert_eq!(mine.now().file.as_ref(), Some(&path));
    mine.run("save", []);
    until(&mine, |_| mine.conflict().is_some());
    mine.close();
    theirs.close();
}

/// A scene with so many objects.
fn many(path: &Path, objects: i64) {
    let one = |i: i64| {
        let at = [i as f64 * 1.37, (i % 211) as f64 / 7.0, 0.1].into();
        let all = [("label", format!("Thing {i}").as_str().into()), ("location", at)];
        let id = orrastra_scene::new_id(i as u128 * 0x1_0000_0001_0000_0001_0000_0001);
        (id, Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect()))
    };
    let map = |name: &str, what: Value| Value::Map([(name.into(), what)].into_iter().collect());
    let all = Value::Map((1..=objects).map(one).collect());
    fs::write(path, map("graph", map("objects", all)).write_short()).unwrap();
}

/// What a drag of many objects writes each time is large, so it is written less often. A crash in the middle costs no more even so.
#[test]
fn a_crash_in_a_large_drag_costs_no_more() {
    let [home, crashed] = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let path = home.path().join("many.orrastra");
    many(&path, 8_000);
    let desk = open(home.path());
    desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
    until(&desk, |s| s.scene.objects().len() == 8_000);
    go(&desk, "select_all", []);
    assert!(desk.flush(LONG));
    let place = |state: &State| {
        let first = state.scene.objects().iter().next().unwrap().1;
        first.setting("location").and_then(|v| v.list()?[2].number()).unwrap()
    };
    let (began, mut was) = (Instant::now(), vec![]);
    while began.elapsed() < Duration::from_secs(8) {
        let by = [0.0, 0.0, 1.0 + was.len() as f64].into();
        desk.ask(Ask {
            id: "move".into(),
            args: [("by".into(), by)].into_iter().collect(),
            drag: Some(1),
        });
        was.push((began.elapsed(), place(&until(&desk, |_| true))));
        std::thread::sleep(Duration::from_millis(10));
    }
    // what a crash would leave now
    let sessions = crashed.path().join("local/sessions/one");
    fs::create_dir_all(&sessions).unwrap();
    for file in fs::read_dir(desk.session().unwrap()).unwrap().flatten() {
        if file.file_name() != "lock" && file.path().is_file() {
            // one that is being written can go meanwhile
            let _ = fs::copy(file.path(), sessions.join(file.file_name()));
        }
    }
    let over = began.elapsed();
    // before the session is opened: Windows lets nobody read what is locked then
    let entries = fs::read_dir(&sessions)
        .unwrap()
        .flatten()
        .map(|f| fs::read(f.path()).unwrap());
    let most = entries
        .flat_map(|text| text.split(|b| *b == b'\n').map(<[u8]>::len).max())
        .max();
    assert!(most > Some(1 << 20), "{most:?} bytes are no large drag");
    let (back, now) = recover(crashed.path());
    let kept = was.iter().rposition(|w| w.1 == place(&now)).expect("a place it had");
    let lost = over - was.get(kept + 1).map_or(over, |w| w.0);
    let steps = was.windows(2).map(|w| w[1].0 - w[0].0);
    let slow = steps.clone().filter(|s| s.as_millis() > 300).count();
    println!(
        "{} places, the longest wait {:?}; {lost:?} are lost; {slow} took so long that the hand rested: then it is written at once",
        was.len(),
        steps.max()
    );
    assert!(lost < Duration::from_secs(5), "{lost:?} are lost");
    back.close();
    desk.close();
}

/// A big change is written beside the scene's thread, and small.
#[test]
fn moving_50_000_objects_writes_little_and_holds_nobody_up() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("many.orrastra");
    many(&path, 50_000);
    let time = |desk: Desk| {
        desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
        until(&desk, |s| s.scene.objects().len() == 50_000);
        go(&desk, "select_all", []);
        assert!(desk.flush(LONG));
        let began = Instant::now();
        go(&desk, "move", [("by", [0.1, 0.2, 0.3].into())]);
        (began.elapsed(), desk)
    };
    let (without, desk) = time(Desk::open(|| {}));
    desk.close();
    let (with, desk) = time(open(home.path()));
    let began = Instant::now();
    assert!(desk.flush(LONG));
    let wrote = began.elapsed();
    let folder = desk.session().unwrap();
    let journals = fs::read_dir(folder)
        .unwrap()
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with("journal-"));
    let step = |f: fs::DirEntry| {
        let text = fs::read_to_string(f.path()).unwrap();
        text.lines().filter(|l| l.contains("\"step\"")).map(str::len).max()
    };
    let bytes = journals.filter_map(step).max().unwrap();
    println!(
        "the scene's thread: {without:?} without, {with:?} with a journal; written after {wrote:?}: {bytes} bytes"
    );
    assert!(bytes < 10_000_000, "{bytes} bytes");
    if !cfg!(debug_assertions) {
        assert!(wrote < Duration::from_millis(200), "{wrote:?}");
    }
    let sum = sums(&desk);
    desk.break_off().unwrap();
    let (desk, _) = recover(home.path());
    assert_eq!(sums(&desk), sum);
    desk.close();
}

#[test]
fn a_disk_that_refuses_is_said_and_tried_again() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("local"), "in the way").unwrap();
    let desk = open(home.path());
    go(&desk, "add_cube", []);
    until(&desk, |_| desk.trouble().is_some());
    go(&desk, "add_sphere", []);
    fs::remove_file(home.path().join("local")).unwrap();
    until(&desk, |_| desk.trouble().is_none());
    let sum = sums(&desk);
    desk.break_off().unwrap();
    let (desk, now) = recover(home.path());
    assert_eq!(now.scene.objects().len(), 2);
    assert_eq!(sums(&desk)[0], sum[0]);
    desk.close();
}

/// Not a test of its own: works on a disk that gets full, until it is told so.
#[test]
fn filler() {
    let Some(home) = std::env::var_os("ORRASTRA_FULL").map(PathBuf::from) else {
        return;
    };
    let desk = open(&home);
    let mut all = String::new();
    while desk.trouble().is_none() {
        go(&desk, "add_cube", []);
        assert!(desk.now().scene.objects().len() < 1000, "the disk never got full");
        all += &format!("{}\n", sums(&desk)[1]);
        desk.flush(LONG);
    }
    // the work goes on
    let before = desk.now().scene.objects().len();
    assert_eq!(go(&desk, "add_cube", []).scene.objects().len(), before + 1);
    fs::write(home.join("log"), all).unwrap();
    std::process::exit(7); // as it would be after a crash
}

#[cfg(unix)]
#[test]
fn a_full_disk_costs_only_what_it_did_not_take() {
    let home = tempfile::tempdir().unwrap();
    let me = std::env::current_exe().unwrap();
    // no file may get longer than some kilobytes; it hears of that as of a full disk
    let ended = Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 40; exec \"$0\" filler --exact"])
        .arg(me)
        .env("ORRASTRA_FULL", home.path())
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(ended.code(), Some(7));
    let log = fs::read_to_string(home.path().join("log")).unwrap();
    let log: Vec<&str> = log.lines().collect();
    let (desk, now) = recover(home.path());
    assert!(!desk.notice().unwrap().bad);
    assert_eq!(
        now.scene.objects().len(),
        log.len() - 1,
        "all but the one that found no room"
    );
    assert_eq!(sums(&desk)[1], log[log.len() - 2]);
    desk.close();
}

/// Two sessions can be on their way to the disk at once. The answer for one took the place of the other's now and then, and
/// closing waited for it for ever.
#[test]
fn scenes_that_follow_each_other_quickly_all_reach_the_disk() {
    let home = tempfile::tempdir().unwrap();
    let desk = open(home.path());
    for i in 0..400 {
        let old = go(&desk, "new_scene", []).version;
        until(&desk, |s| i == 0 || s.version > old || s.scene.objects().is_empty());
        go(&desk, "add_cube", []);
        // half of them while the one before is still at it
        assert!(i % 2 == 0 || desk.flush(LONG), "scene {i} never got there");
    }
    desk.close();
}
