// SPDX-License-Identifier: GPL-3.0-or-later
//! The real program is killed while its speed trial drags and types numbers, and what it did is there again.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use orrastra_core::{Desk, Folders, Start};

/// The journals of the newest session. The trial goes on meanwhile, so one may be gone again.
fn journals(home: &Path) -> String {
    let folder = fs::read_dir(home.join("local/sessions"))
        .into_iter()
        .flatten()
        .flatten();
    let folder = folder.map(|f| f.path()).max();
    let all = folder.and_then(|f| fs::read_dir(f).ok()).into_iter().flatten();
    let all = all.flatten().map(|f| f.path());
    let mut journals: Vec<_> = all
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("journal-"))
        .collect();
    journals.sort_by_key(|p| p.to_string_lossy().rsplit_once('-').unwrap().1.parse::<u64>().ok());
    journals.iter().filter_map(|p| fs::read_to_string(p).ok()).collect()
}

/// What they say the scene was at last.
fn last_version(home: &Path) -> u64 {
    // `at` is a name in what the window keeps too; that of the scene has `tip` after it
    let number = |line: &str| {
        let step = line.split_once("\"step\": ").and_then(|l| l.1.split_once(','));
        let at = || line.split("\"at\": ").find_map(|l| l.split_once(", \"tip\": "));
        step.or_else(at)?.0.parse().ok()
    };
    journals(home).lines().filter_map(number).next_back().unwrap()
}

fn kill_once(wait: Duration) {
    let home = tempfile::tempdir().unwrap();
    let shot = home.path().join("shot.orrastra");
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.run("add_cone", []);
    desk.run("save_scene", [("path", shot.to_str().unwrap().into())]);
    desk.close();

    let log = home.path().join("log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_orrastra"))
        .arg("--trial")
        .arg(&shot)
        .env("ORRASTRA_HOME", home.path())
        .env("ORRASTRA_TELL_VERSIONS", "1")
        .stdout(Stdio::from(fs::File::create(&log).unwrap()))
        .spawn()
        .unwrap();
    let said = || -> Vec<[u64; 2]> {
        let text = fs::read_to_string(&log).unwrap();
        let whole = text.rsplit_once('\n').map_or("", |t| t.0);
        let line = |l: &str| {
            let mut words = l.strip_prefix("at ")?.split(" version ").map(|n| n.trim().parse().ok());
            Some([words.next()??, words.next()??])
        };
        whole.lines().filter_map(line).collect()
    };
    // a slow machine can get no picture of the drag, so ask for what it did, not for how far the trial is
    let drags = || !said().is_empty() && journals(home.path()).contains("\"step\": ");
    // GitHub's slow machines once took over a minute to get there, three programs side by side
    for _ in 0..4800 {
        if drags() {
            break;
        }
        let ended = child.try_wait().unwrap().is_some();
        assert!(
            !ended,
            "it ended by itself; it said {:?}, its journals: {}",
            said().last(),
            journals(home.path())
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(drags(), "it never dragged");
    std::thread::sleep(wait);
    assert!(child.try_wait().unwrap().is_none(), "it ended by itself");
    child.kill().unwrap();
    let killed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
    child.wait().unwrap();

    let kept = last_version(home.path());
    // from when it was last seen: a drag that is taken back goes back to an older version
    let said = said();
    let missed = match said.iter().rposition(|[_, version]| *version == kept) {
        Some(last) => said.get(last + 1),
        None => said.iter().find(|[_, version]| *version > kept),
    };
    let lost = missed.map_or(0, |[when, _]| killed.saturating_sub(*when));
    println!("killed after {wait:?} of dragging: version {kept} was kept, {lost} ms are lost");
    assert!(lost <= 5000, "{lost} ms are lost");

    // and it opens. That makes a session of its own, so the program's is read first
    let whole = journals(home.path());
    let folders = Folders {
        person: home.path().join("person"),
        local: home.path().join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    let (to, all) = channel();
    desk.sessions(move |all| to.send(all).unwrap());
    let all = all.recv_timeout(Duration::from_secs(30)).unwrap();
    // when the trial was already past the drag, it had opened the scene anew: then the dragged one is there as a closed one
    let one = all.iter().find(|s| s.crashed);
    let one = one.or_else(|| all.iter().find(|s| s.folder.join("closed").exists()));
    let Some(one) = one else {
        // the drag swings: killed just when it was back at its start, the scene is the same as its file and there is nothing to offer
        if whole.contains(&format!("\"saved\": {kept},")) {
            desk.open_now(&shot).unwrap();
            assert_eq!(desk.now().scene.objects().len(), 2);
            desk.close();
            return;
        }
        panic!("it is not there, see {:?}: {all:?}", home.keep());
    };
    desk.recover(&one.folder, desk.now().version);
    for _ in 0..3000 {
        if desk.now().scene.objects().len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let now = desk.now();
    assert_eq!(now.scene.objects().len(), 2, "{:?}", desk.notice());
    assert!(now.changed() && now.undo.is_some());
    desk.close();
}

#[test]
fn the_program_is_killed_and_its_work_is_there() {
    if cfg!(target_os = "linux")
        && ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .all(|d| std::env::var_os(d).is_none())
    {
        println!("there is no screen here to open a window on");
        return;
    }
    // the trial drags for up to 5 seconds, then opens the scene anew
    let many: u64 = std::env::var("ORRASTRA_KILLS").map_or(3, |n| n.parse().unwrap());
    let waits: Vec<_> = (0..many)
        .map(|i| Duration::from_millis(100 + (i * 1_741 + 900) % 2_900))
        .collect();
    for some in waits.chunks(3) {
        std::thread::scope(|scope| some.iter().for_each(|wait| drop(scope.spawn(|| kill_once(*wait)))));
    }
}
