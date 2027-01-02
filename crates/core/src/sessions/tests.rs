// SPDX-License-Identifier: GPL-3.0-or-later
//! What is left of a session when Orrastra ends in the middle of writing it, made by hand from the files of a whole one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use orrastra_field::{Shape, ShapeKind};
use orrastra_scene::Node;
use orrastra_sculpt::Strokes;
use orrastra_strokes::{Brush, Point, Stroke};

use super::*;
use crate::{Desk, Folders, Start};

const LONGEST: Duration = Duration::from_secs(30);

fn copy(from: &Path, to: &Path) {
    try_copy(from, to).unwrap();
}

/// Fails when a file goes meanwhile.
fn try_copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let there = to.join(entry.file_name());
        match entry.file_type()?.is_dir() {
            true => try_copy(&entry.path(), &there)?,
            false => drop(fs::copy(entry.path(), there)?),
        }
    }
    Ok(())
}

fn go<const N: usize>(desk: &Desk, id: &str, args: [(&str, Value); N]) {
    desk.run(id, args);
    while desk.behind() {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn open(home: &Path) -> Desk {
    open_with(home, || {})
}

fn open_with(home: &Path, wake: impl Fn() + Send + Sync + 'static) -> Desk {
    let folders = Folders {
        person: home.join("person"),
        local: home.join("local"),
    };
    Desk::open_in(Some(folders), Start::default(), wake)
}

/// The scene, and the names of the steps to undo and to redo.
type Said = (String, Vec<Name>, Vec<Name>, Option<String>);

fn said(folder: &Path) -> Result<Said> {
    let back = bring_back(folder, [1000, 1 << 30])?;
    let names = |all: Vec<Undoable>| all.into_iter().map(|s| s.name).collect();
    Ok((back.now.scene.write(), names(back.undo), names(back.redo), back.short))
}

/// Waits until a whole copy is done, with a new journal after it.
fn copied(desk: &Desk) -> PathBuf {
    assert!(desk.flush(LONGEST)); // the journal's thread makes the folder
    let folder = desk.session().expect("it has begun");
    loop {
        assert!(desk.flush(LONGEST));
        let (copies, journals) = (numbered(&folder, "copy-"), numbered(&folder, "journal-"));
        if copies.last().is_some_and(|c| journals.last() > Some(c)) {
            return folder;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn begun(home: &Path) -> (Desk, PathBuf) {
    let desk = open(home);
    go(&desk, "add_cube", []);
    let folder = copied(&desk);
    (desk, folder)
}

#[test]
fn a_journal_cut_off_anywhere_keeps_what_came_before() {
    let home = tempfile::tempdir().unwrap();
    let (desk, folder) = begun(home.path());
    go(&desk, "move", [("by", [1.0, 2.0, 3.0].into())]);
    go(&desk, "undo", []);
    go(&desk, "add_sphere", []);
    go(&desk, "add_node", [("type", "attribute_create".into())]);
    let node = desk.now().nodes[0].clone();
    let text = "x".repeat(LONG + 1);
    let args = [
        ("node", (*node).into()),
        ("param", "text".into()),
        ("value", text.as_str().into()),
    ];
    go(&desk, "set_node_param", args);
    go(&desk, "undo", []);
    assert!(desk.flush(LONGEST));
    assert!(fs::read_dir(folder.join("big")).unwrap().count() > 0);
    let last = *numbered(&folder, "journal-").last().unwrap();
    let there = home.path().join("cut");
    copy(&folder, &there);
    let journal = fs::read(folder.join(format!("journal-{last}"))).unwrap();
    let cut = |bytes: usize| {
        fs::write(there.join(format!("journal-{last}")), &journal[..bytes]).unwrap();
        said(&there).unwrap()
    };
    let ends: Vec<usize> = (1..=journal.len()).filter(|i| journal[i - 1] == b'\n').collect();
    let whole: Vec<_> = ends.iter().map(|end| cut(*end)).collect();
    assert_eq!(whole.last().unwrap().0, desk.now().scene.write());
    assert!(whole.windows(2).filter(|w| w[0] != w[1]).count() >= 6);
    for bytes in 0..journal.len() {
        match ends.iter().rposition(|end| *end <= bytes) {
            Some(line) => assert_eq!(cut(bytes), whole[line], "cut at {bytes}"),
            // A journal gets its name when its first line is on the disk. Should that fail, the copy beside it is there.
            None => assert_eq!(cut(bytes).0, whole[0].0, "cut at {bytes}"),
        }
    }
    desk.close();
}

#[test]
fn a_stop_while_a_whole_copy_is_made_loses_nothing() {
    let home = tempfile::tempdir().unwrap();
    let (desk, folder) = begun(home.path());
    let [before, after, there] = ["before", "after", "there"].map(|n| home.path().join(n));
    // until the journal is longer than the scene
    let first = numbered(&folder, "copy-").len();
    while numbered(&folder, "copy-").len() == first {
        let _ = fs::remove_dir_all(&before);
        assert!(desk.flush(LONGEST));
        // the first whole copies are still being made, so a file can go meanwhile
        let begins = Instant::now();
        while let Err(e) = try_copy(&folder, &before) {
            assert!(begins.elapsed() < LONGEST, "{e}");
            let _ = fs::remove_dir_all(&before);
        }
        (0..20).for_each(|i| go(&desk, "move", [("by", [f64::from(i), 0.1, 0.0].into())]));
        assert!(desk.flush(LONGEST));
    }
    copied(&desk);
    copy(&folder, &after);
    let end = said(&after).unwrap();
    assert_eq!(end.0, desk.now().scene.write());
    assert_eq!(end.1.len(), desk.history().done.len());

    // the journal it began with has gone on until the copy was whole
    let (copy_, journal) = (
        *numbered(&after, "copy-").last().unwrap(),
        *numbered(&after, "journal-").last().unwrap(),
    );
    let old = *numbered(&before, "journal-").last().unwrap();
    let start = || {
        let _ = fs::remove_dir_all(&there);
        copy(&before, &there);
        fs::copy(
            after.join(format!("journal-{old}")),
            there.join(format!("journal-{old}")),
        )
        .unwrap();
    };
    let half = |name: &str| {
        let text = fs::read(after.join(name)).unwrap();
        fs::write(there.join(name).with_extension("part"), &text[..text.len() / 2]).unwrap();
    };
    start();
    let at_copy = said(&there).unwrap();
    half(&format!("copy-{copy_}"));
    assert_eq!(said(&there).unwrap(), at_copy);
    fs::copy(after.join(format!("copy-{copy_}")), there.join(format!("copy-{copy_}"))).unwrap();
    assert_eq!(said(&there).unwrap(), at_copy);
    half(&format!("journal-{journal}"));
    assert_eq!(said(&there).unwrap(), at_copy);
    fs::copy(
        after.join(format!("journal-{journal}")),
        there.join(format!("journal-{journal}")),
    )
    .unwrap();
    assert_eq!(said(&there).unwrap(), end);

    // a copy that is damaged costs nothing
    for name in [
        format!("copy-{copy_}"),
        format!("copy-{}", numbered(&after, "copy-")[0]),
    ] {
        start();
        copy(&after, &there);
        let mut text = fs::read(there.join(&name)).unwrap();
        let middle = text.len() / 2;
        text[middle] ^= 1;
        fs::write(there.join(&name), text).unwrap();
        assert_eq!(said(&there).unwrap(), end, "{name}");
    }
    desk.close();
}

#[test]
fn a_damaged_entry_is_left_out_with_a_word() {
    let home = tempfile::tempdir().unwrap();
    let (desk, folder) = begun(home.path());
    for x in [1.0, 2.0, 4.0] {
        go(&desk, "add_sphere", []);
        go(&desk, "move", [("by", [x, 0.0, 0.0].into())]);
    }
    assert!(desk.flush(LONGEST));
    let end = said(&{
        copy(&folder, &home.path().join("whole"));
        home.path().join("whole")
    })
    .unwrap();
    let last = format!("journal-{}", numbered(&folder, "journal-").last().unwrap());
    let there = home.path().join("damaged");
    copy(&folder, &there);
    let text = fs::read_to_string(folder.join(&last)).unwrap();
    let moved = text.match_indices("\"Move").nth(1).unwrap().0;
    let mut text = text.into_bytes();
    text[moved + 1] = b'Z';
    fs::write(there.join(&last), text).unwrap();
    let (scene, undo, _, short) = said(&there).unwrap();
    assert!(short.unwrap().starts_with("One step could not be read"));
    assert_eq!(undo.len(), end.1.len());
    assert_eq!(scene.matches("Sphere").count(), end.0.matches("Sphere").count());
    let mut text = fs::read(folder.join(&last)).unwrap();
    let near = text.len() - 5;
    text[near] ^= 1;
    fs::write(there.join(&last), text).unwrap();
    assert!(
        said(&there).unwrap().3.is_some(),
        "the last line is damaged, not cut off"
    );
    let gone = end.0.lines().zip(scene.lines()).filter(|(a, b)| a != b).count();
    assert!(
        gone > 0 && end.0.lines().count().abs_diff(scene.lines().count()) < 8,
        "only one move is missing"
    );
    desk.close();
}

/// While a journal is forced to the disk, a new one is begun. When the power goes then, the new one can be there and the end of the one
/// before it not. That costs this end, not all since the last whole copy.
#[test]
fn the_end_of_a_journal_that_never_came_costs_only_itself() {
    let home = tempfile::tempdir().unwrap();
    let desk = open(home.path());
    let mut scenes = vec![];
    let mut add = || {
        go(&desk, "add_cube", []);
        scenes.push(desk.now().scene.clone());
    };
    (0..300).for_each(|_| add());
    let session = copied(&desk);
    // Looked at in a folder that stands still: a whole copy that comes meanwhile would bring everything back.
    let folder = home.path().join("still");
    let first = loop {
        // the next whole copy comes when as much again was written
        let mut copies = vec![];
        while copies != numbered(&session, "copy-") {
            copies = numbered(&session, "copy-");
            std::thread::sleep(Duration::from_millis(300));
        }
        let first = *numbered(&session, "journal-").last().unwrap();
        while *numbered(&session, "journal-").last().unwrap() < first + 2 {
            add();
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(desk.flush(LONGEST));
        let _ = fs::remove_dir_all(&folder);
        // on a slow machine one can come even so: then once more
        let both = |all: &[u64]| all.contains(&first) && all.contains(&(first + 1));
        if try_copy(&session, &folder).is_ok()
            && copies == numbered(&folder, "copy-")
            && both(&numbered(&folder, "journal-"))
        {
            break first;
        }
    };
    let there = home.path().join("lost");
    for journal in [first, first + 1] {
        let text = fs::read_to_string(folder.join(format!("journal-{journal}"))).unwrap();
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let step = |line: &&str| line.split_once("\"step\": ")?.1.split_once(',')?.0.parse::<u64>().ok();
        let steps: Vec<u64> = lines.iter().filter_map(step).collect();
        for left in [1, 2, lines.len() / 2, lines.len() - 2, lines.len() - 1, lines.len()] {
            let gone = steps.len() - lines[..left].iter().filter_map(step).count();
            let come_back = |torn: &str, copy_of: Option<usize>| {
                let _ = fs::remove_dir_all(&there);
                copy(&folder, &there);
                fs::write(there.join(format!("journal-{journal}")), lines[..left].concat() + torn).unwrap();
                if let Some(i) = copy_of {
                    let text = copy_text(&scenes[steps[i] as usize - 2], steps[i], &WholePick::default());
                    fs::write(there.join(format!("copy-{journal}")), text).unwrap();
                }
                let (scene, _, _, short) = said(&there).unwrap();
                let cubes = scene.lines().filter(|l| l.contains("field_box")).count();
                (scenes.len() - cubes, short)
            };
            for torn in ["", "half of a li"] {
                let (missing, short) = come_back(torn, None);
                assert_eq!(missing, gone, "journal {journal}, {left} lines left");
                match gone {
                    0 => assert_eq!(short, None),
                    1 => assert!(short.unwrap().starts_with("One step ")),
                    _ => assert!(short.unwrap().starts_with(&format!("{gone} steps "))),
                }
            }
            if gone > 1 {
                assert_eq!(
                    come_back("", Some(steps.len() - 2)).0,
                    1,
                    "a whole copy was made within what is gone"
                );
            }
        }
    }
    desk.close();
}

/// What comes after the journal that was forced to the disk last can be missing after a power cut. So whenever old journals were
/// deleted, the rest must do without it.
pub(crate) fn without_what_came_after(folder: &Path, forced: u64, version: u64) {
    if std::env::var_os("ORRASTRA_SLOW_DISK").is_some() {
        return; // that test measures time, and reading a large journal here takes half a second
    }
    let mut journals = numbered(folder, "journal-");
    journals.retain(|n| *n <= forced);
    let found = Found::read(folder, &journals);
    assert_eq!(journals.last(), Some(&forced), "it was deleted");
    assert_eq!(found.at, version);
    let start = begin(folder, &found, &mut vec![]).unwrap();
    assert!(start.is_some(), "the way there was deleted");
}

#[test]
fn what_the_disk_has_is_enough() {
    let home = tempfile::tempdir().unwrap();
    let (desk, _) = begun(home.path());
    let over = AtomicBool::new(false);
    std::thread::scope(|all| {
        // has it forced to the disk all the time
        all.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                desk.flush(Duration::from_secs(5));
            }
        });
        for round in 0..150 {
            (0..10 + round % 23).for_each(|_| go(&desk, "add_cube", []));
            (0..round % 31).for_each(|_| go(&desk, "undo", []));
        }
        over.store(true, Ordering::Relaxed);
    });
    assert!(desk.flush(Duration::from_secs(5)), "the journal ended, see above");
    desk.close();
}

/// With every journal gone or unreadable, the whole copy is still the scene of a few minutes ago.
#[test]
fn a_whole_copy_alone_is_offered_and_never_cleaned_away() {
    let home = tempfile::tempdir().unwrap();
    let (desk, folder) = begun(home.path());
    desk.break_off().unwrap();
    // it can be from before the cube
    let last = numbered(&folder, "copy-").pop().unwrap();
    let scene = read_copy(&folder.join(format!("copy-{last}"))).unwrap().0;
    let (objects, scene) = (scene.objects().len(), scene.write());
    let root = folder.parent().unwrap();
    for gone in [false, true] {
        for n in numbered(&folder, "journal-") {
            let journal = folder.join(format!("journal-{n}"));
            match gone {
                true => fs::remove_file(journal).unwrap(),
                false => fs::write(journal, "noth").unwrap(),
            }
        }
        clean_older(root, Duration::ZERO);
        let all = list(root);
        assert_eq!((all.len(), all[0].crashed, all[0].objects), (1, true, objects));
        let (back, _, _, short) = said(&folder).unwrap();
        assert_eq!(back, scene);
        assert!(short.unwrap().starts_with("Only a whole copy"));
    }
    // and when that can't be read either, there is nothing to keep
    for n in numbered(&folder, "copy-") {
        fs::write(folder.join(format!("copy-{n}")), "noth").unwrap();
    }
    assert!(list(root).is_empty());
    clean_older(root, Duration::ZERO);
    assert!(!folder.exists());
}

/// Every look at the sessions happens while others look, or while a program that was just started still has a copy of the lock.
#[test]
fn a_session_that_is_only_looked_at_is_offered() {
    let home = tempfile::tempdir().unwrap();
    let (desk, folder) = begun(home.path());
    let root = folder.parent().unwrap();
    assert!(list(root).is_empty(), "someone has it open");
    desk.break_off().unwrap();
    let looks = hold(&folder).unwrap();
    assert_eq!(list(root).len(), 1, "while another looks");
    drop(looks);
    let copy = lock(&folder).unwrap();
    let gone = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(copy);
    });
    assert_eq!(list(root).len(), 1, "while the lock is on its way out");
    gone.join().unwrap();
}

/// Before the first whole copy is on the disk the journal starts from the scene as it began, or from the person's file. A new
/// scene had neither, and saving took the file away.
#[test]
fn a_session_can_be_read_from_its_first_moment() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("shot.orrastra");
    let desk = open(home.path());
    for round in 0..5 {
        let now = |what: &str, objects: usize| {
            let began = Instant::now();
            let there = home.path().join(format!("{what}-{round}"));
            // the journal is a moment behind
            loop {
                let _ = fs::remove_dir_all(&there);
                if desk.session().is_some_and(|folder| try_copy(&folder, &there).is_ok()) {
                    let found = Found::read(&there, &numbered(&there, "journal-"));
                    if found.objects == objects && found.changed {
                        return said(&there).unwrap_or_else(|e| panic!("{what}, round {round}: {e:#}"));
                    }
                }
                assert!(began.elapsed() < LONGEST);
            }
        };
        let old = desk.now().version;
        go(&desk, "new_scene", []);
        while desk.behind() || desk.now().version == old {
            std::thread::sleep(Duration::from_micros(100));
        }
        go(&desk, "add_cube", []);
        assert_eq!(now("new", 1).0, desk.now().scene.write());

        desk.run("save_scene", [("path", path.to_str().unwrap().into())]);
        while desk.behind() || desk.now().changed() {
            std::thread::sleep(Duration::from_micros(100));
        }
        let old = desk.now().version;
        desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
        while desk.behind() || desk.now().version == old {
            std::thread::sleep(Duration::from_micros(100));
        }
        if round > 1 {
            // a save waits although nothing is changed yet: it can be meanwhile
            desk.journal().unwrap().whole();
            assert!(!numbered(&desk.session().unwrap(), "copy-").is_empty());
        }
        go(&desk, "add_cube", []);
        match round % 2 {
            0 => desk.run("save", []),
            _ => {
                let other = home.path().join(format!("other-{round}.orrastra"));
                desk.run("save_scene", [("path", other.to_str().unwrap().into())]);
            }
        }
        while desk.behind() || desk.now().changed() {
            std::thread::sleep(Duration::from_micros(100));
        }
        assert_eq!(now("saved", 2).0, desk.now().scene.write());
    }
    desk.close();
}

/// A scene was seen before the journal had heard of it. A script that saved it in that moment was told of the session before, and
/// took the file away that the new one was about to begin from.
#[test]
fn a_scene_can_be_saved_as_soon_as_it_is_seen() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("shot.orrastra");
    fs::write(&path, Scene::default().write()).unwrap();
    let seen = Arc::new(OnceLock::<Desk>::new());
    let (tell, told) = std::sync::mpsc::channel();
    let wake = {
        let seen = seen.clone();
        move || {
            // the scene's thread wakes the window as soon as there is something new to see
            let Some(desk) = seen.get().filter(|_| std::thread::current().name() == Some("scene")) else {
                return;
            };
            let now = desk.now();
            if now.file.is_some() {
                let journal = desk.journal().unwrap();
                journal.whole();
                let session = journal.folder_of(now.opened);
                let _ = tell.send(session.is_some_and(|folder| !numbered(&folder, "copy-").is_empty()));
            }
        }
    };
    let desk = open_with(home.path(), wake);
    assert!(seen.set(desk.clone()).is_ok());
    desk.open_now(&path).unwrap();
    assert!(
        told.recv_timeout(LONGEST).unwrap(),
        "a save was let through with no whole copy there"
    );
    desk.close();
}

/// A whole copy that the disk did not take held up everything for two seconds. Windows does that now and then for a moment, while a
/// virus scanner looks at a file.
#[test]
fn a_copy_that_is_refused_holds_up_no_step() {
    let home = tempfile::tempdir().unwrap();
    let (desk, folder) = begun(home.path());
    // folders in the place of the files it would write
    let there = |n: u64| folder.join(format!("copy-{n}.part"));
    let last = *numbered(&folder, "journal-").last().unwrap();
    (last..last + 1000).for_each(|n| fs::create_dir(there(n)).unwrap());
    let mut after = 0;
    while after < 300 {
        go(&desk, "move", [("by", [0.1, 0.2, 0.3].into())]);
        let step = format!("\"step\": {},", desk.now().version);
        let began = Instant::now();
        let written = || {
            let mut all = numbered(&folder, "journal-").into_iter().filter(|n| *n >= last);
            all.any(|n| fs::read_to_string(folder.join(format!("journal-{n}"))).is_ok_and(|text| text.contains(&step)))
        };
        while !written() {
            assert!(began.elapsed() < Duration::from_millis(1000), "a step is held up");
            std::thread::sleep(Duration::from_millis(1));
        }
        after += usize::from(desk.trouble().is_some());
    }
    (last..last + 1000).for_each(|n| fs::remove_dir(there(n)).unwrap());
    while desk.trouble().is_some() {
        std::thread::sleep(Duration::from_millis(1));
    }
    copied(&desk);
    let there = home.path().join("there");
    copy(&folder, &there);
    assert_eq!(said(&there).unwrap().0, desk.now().scene.write());
    desk.close();
}

/// Each time the disk had something for sure, and up to which version.
pub(crate) static FORCED: Mutex<Vec<(Instant, u64)>> = Mutex::new(vec![]);

/// When the power goes, only what was forced to the disk is left. In a process of its own, with a disk as slow as the slowest seen.
#[test]
fn a_power_cut_in_a_large_drag_costs_less_than_five_seconds() {
    const ME: &str = "sessions::tests::a_power_cut_in_a_large_drag_costs_less_than_five_seconds";
    if std::env::var_os("ORRASTRA_SLOW_DISK").is_none() {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        let did = again
            .args([ME, "--exact", "--nocapture"])
            .env("ORRASTRA_SLOW_DISK", "2200");
        assert!(did.status().unwrap().success());
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let desk = open(home.path());
    go(&desk, "add_cube", []);
    while desk.now().scene.objects().len() < 16384 {
        go(&desk, "select_all", []);
        go(&desk, "duplicate", []);
        go(&desk, "select_all", []);
    }
    assert!(desk.flush(LONGEST));
    crate::lock(&FORCED).clear();
    let (began, mut done) = (Instant::now(), vec![]);
    while began.elapsed() < Duration::from_secs(14) {
        desk.ask(crate::Ask {
            id: "move".into(),
            args: [("by".into(), [0.0, 0.0, done.len() as f64].into())]
                .into_iter()
                .collect(),
            drag: Some(1),
        });
        while desk.behind() {
            std::thread::sleep(Duration::from_millis(1));
        }
        done.push((Instant::now(), desk.now().version));
        // a hand that rests is written down at once, here while the first forcing goes on: from then on the two are out of step
        if done.len() == 3 {
            std::thread::sleep(Duration::from_millis(450));
        }
    }
    let forced = crate::lock(&FORCED).clone();
    assert!(forced.len() > 3, "{forced:?}");
    // the worst moment is right before the disk has the next one
    let missing = forced.windows(2).filter_map(|two| {
        let first = done.iter().find(|d| d.1 > two[0].1)?;
        Some(two[1].0.saturating_duration_since(first.0))
    });
    let missing: Vec<_> = missing.collect();
    println!("{} places, at worst {missing:?} are missing", done.len());
    assert!(missing.iter().max().unwrap() < &Duration::from_secs(5), "{missing:?}");
    desk.close();
}

/// Sculpting for an hour would else be played again after a crash.
#[test]
fn a_whole_copy_has_what_strokes_left() {
    let home = tempfile::tempdir().unwrap();
    let desk = open(home.path());
    go(&desk, "add_cube", []);
    let mut stroke = Stroke::new(Brush::default());
    stroke.points = [-0.1, 0.0, 0.1]
        .map(|x| Point {
            at: [x, 0.0, 0.5],
            out: [0.0, 0.0, 1.0],
            radius: 0.1,
            apart: 0.02,
            pressure: 1.0,
            tilt: [0.0; 2],
            turn: 0.0,
            time: 0.0,
        })
        .into();
    let text = Value::Map(stroke.write()).write_short();
    go(&desk, "sculpt_stroke", [("stroke", text.as_str().into())]);
    let scene = desk.now().scene.clone();
    let is_sculpt = |(_, node): &(&Name, &Arc<Node>)| *node.kind == *"sculpt_layer";
    let id = scene.nodes().iter().find(is_sculpt).unwrap().0.clone();
    // as the view has it worked out, before anything is copied
    let strokes = Strokes::read(scene.nodes().get(&id).unwrap().setting("strokes").unwrap()).unwrap();
    let floor = ShapeKind::HalfSpace {
        normal: [0.0, 0.0, 1.0],
        offset: 0.5,
    };
    let (floor, node) = (Shape::new(floor, &"".into()), id.clone());
    let (done, made) = std::sync::mpsc::channel();
    desk.jobs().must(
        "Sculpting",
        move |job| orrastra_sculpt::clay(job, &node, &floor, &Default::default(), &strokes, &Value::Null).map(drop),
        move |is| done.send(is).unwrap(),
    );
    made.recv().unwrap().unwrap();
    let file = home.path().join("sculpt.orrastra");
    fs::write(&file, desk.now().scene.write()).unwrap();
    desk.close();

    let desk = open(home.path());
    go(&desk, "load_scene", [("path", file.to_str().unwrap().into())]);
    while desk.now().scene.nodes().is_empty() {
        std::thread::sleep(Duration::from_millis(1));
    }
    go(&desk, "add_cube", []);
    let folder = copied(&desk);
    desk.break_off().unwrap();
    let last = numbered(&folder, "copy-").pop().unwrap();
    let copy = read_copy(&folder.join(format!("copy-{last}"))).unwrap().0;
    let tiles = copy.nodes().get(&id).unwrap().setting("tiles").and_then(Value::map);
    assert!(
        tiles.is_some_and(|all| all.get("strokes") == Some(&Value::Int(1))),
        "{tiles:?}"
    );
}
