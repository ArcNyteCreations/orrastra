// SPDX-License-Identifier: GPL-3.0-or-later
//! What Memory and Disk says is what the program holds. A program of its own, because it looks at all memory it takes.
#![cfg(target_os = "linux")] // only there is it told without more ado

use std::time::Duration;

use orrastra_core::{Desk, Preferences, Urgency};

const MB: u64 = 1 << 20;

fn holds(line: &str) -> u64 {
    let says = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = says.lines().find_map(|l| l.strip_prefix(line)).unwrap();
    line.split_whitespace().next().unwrap().parse::<u64>().unwrap() << 10
}

/// Blocks of 100 KB took 128 each, and nobody knew: a town at 32 GB took 42.
#[test]
fn what_is_shown_is_what_the_program_holds() {
    let desk = Desk::open(|| {});
    desk.prefer([Preferences::set("memory_limit", 0.5.into())]);
    while desk.use_now().most_memory > 512 * MB {
        std::thread::sleep(Duration::from_millis(10));
    }
    let before = holds("RssAnon:");
    let (send, made) = std::sync::mpsc::channel();
    let engine = desk.engine().clone();
    // more than there is room for
    let work = move |job: &_| {
        let store = engine.bench(job).store;
        let mut bytes = vec![0; 100_000];
        let mut block = |i: u64| {
            // no two alike, and nothing that packs well
            let noise = (0..12_500u64).map(|k| (i << 32 | k).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            bytes
                .as_chunks_mut::<8>()
                .0
                .iter_mut()
                .zip(noise)
                .for_each(|(b, n)| *b = n.to_le_bytes());
            store.put(&bytes)
        };
        (0..8_000).map(&mut block).collect::<Result<Vec<_>, _>>()
    };
    desk.jobs()
        .start("", "Test", Urgency::View, work, move |all| send.send(all).unwrap());
    let _blocks = made.recv().unwrap().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let (shown, held) = (desk.use_now().memory, holds("RssAnon:"));
    assert!(shown > 400 * MB, "{} MB shown", shown / MB);
    assert!(
        held - before < shown + 40 * MB,
        "{} MB held, {} shown",
        held / MB,
        shown / MB
    );
    let most = holds("VmHWM:");
    assert!(most < (512 + 300) * MB, "{} MB at most", most / MB);
    desk.close();
}
