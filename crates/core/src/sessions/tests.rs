// SPDX-License-Identifier: GPL-3.0-or-later
//! What is left of a session when Orrastra ends in the middle of writing it, made by hand from the files of a whole one.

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
    let folders = Folders {
        person: home.join("person"),
        local: home.join("local"),
    };
    Desk::open_in(Some(folders), Start::default(), || {})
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
    let gone = end.0.lines().zip(scene.lines()).filter(|(a, b)| a != b).count();
    assert!(
        gone > 0 && end.0.lines().count().abs_diff(scene.lines().count()) < 8,
        "only one move is missing"
    );
    desk.close();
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
    let mut longest = Duration::ZERO;
    while after < 300 {
        go(&desk, "move", [("by", [0.1, 0.2, 0.3].into())]);
        let step = format!("\"step\": {},", desk.now().version);
        let began = Instant::now();
        let written = || {
            let mut all = numbered(&folder, "journal-").into_iter().filter(|n| *n >= last);
            all.any(|n| fs::read_to_string(folder.join(format!("journal-{n}"))).is_ok_and(|text| text.contains(&step)))
        };
        while !written() {
            assert!(began.elapsed() < LONGEST, "it never came");
            std::thread::sleep(Duration::from_millis(1));
        }
        longest = longest.max(began.elapsed());
        after += usize::from(desk.trouble().is_some());
    }
    assert!(longest < Duration::from_millis(1000), "a step came after {longest:?}");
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
