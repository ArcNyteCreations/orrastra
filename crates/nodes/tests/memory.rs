// SPDX-License-Identifier: GPL-3.0-or-later
//! Many times more results than memory, read back in any order. A program of its own, because it looks at all memory it takes.

mod works;

use std::time::{Duration, Instant};

use orrastra_jobs::Urgency;
use orrastra_scene::Scene;

use works::{Works, geometry, node, want, wire};

const MB: u64 = 1 << 20;

/// With ORRASTRA_LONG_TESTS as the plan has it: 2 GB in 256 MB.
#[test]
fn more_results_than_memory() {
    let (budget, all) = match std::env::var_os("ORRASTRA_LONG_TESTS") {
        Some(_) => (256 * MB, 2048 * MB),
        None => (48 * MB, 480 * MB),
    };
    const SIDE: u64 = 1000;
    let many = all / (SIDE * SIDE * 12);
    let mut scene = Scene::new();
    let size = [("rows", SIDE as i64), ("columns", SIDE as i64)].map(|(n, v)| (n, v.into()));
    node(&mut scene, "grid", "grid", size);
    let names: Vec<String> = (0..many).map(|i| format!("moved {i}")).collect();
    for (i, name) in names.iter().enumerate() {
        let offset = [("offset", [i as f64, 0.0, 0.5].into())];
        node(&mut scene, name, "value_position_set", offset);
        wire(&mut scene, "grid.geometry", &format!("{name}.geometry"));
    }

    let works = Works::new(4, budget, &[]);
    works.want(&scene, vec![want("grid")], Urgency::View);
    let start = geometry(&works.wait(), "grid").points.get("P").unwrap().clone();
    works.want(&scene, names.iter().map(|n| want(n)).collect(), Urgency::View);
    let began = Instant::now();
    let results = loop {
        let results = works.engine.results("test");
        if results.done && results.all.len() == names.len() {
            break results;
        }
        assert!(began.elapsed() < Duration::from_secs(300), "it never ends");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);

    let mut blocks = vec![];
    for (i, name) in names.iter().enumerate() {
        let column = geometry(&results, name).points.get("P").unwrap().clone();
        blocks.extend((0..column.blocks().len()).map(|at| (i, at, column.clone())));
    }
    let bytes: usize = blocks.iter().map(|(_, at, column)| column.blocks()[*at].len()).sum();
    assert!(bytes as u64 > all * 9 / 10);
    // any order will do, as long as it is the same each time
    blocks.sort_by_key(|(i, at, _)| (i * 131 + at * 7919) * 2_654_435_761 % 1_000_003);
    std::thread::scope(|all| {
        for part in blocks.chunks(blocks.len().div_ceil(4)) {
            let start = &start;
            all.spawn(move || {
                for (i, at, column) in part {
                    let before: Vec<f32> = start.block(*at, <[_]>::to_vec).unwrap();
                    let offset = [*i as f32, 0.0, 0.5];
                    let is_right = |now: &[f32]| {
                        let mut all = now.iter().zip(&before).zip(offset.iter().cycle());
                        now.len() == before.len() && all.all(|((now, before), offset)| *now == before + offset)
                    };
                    assert!(column.block(*at, is_right).unwrap(), "result {i}, block {at}");
                }
            });
        }
    });
    if let Some(peak) = peak() {
        println!(
            "{} MB at most for {} MB of results in {} MB",
            peak / MB,
            bytes as u64 / MB,
            budget / MB
        );
        assert!(peak < budget + 300 * MB, "{} MB", peak / MB);
    }
}

/// The most memory this process ever had. Only Linux says it without more ado.
fn peak() -> Option<u64> {
    let says = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = says.lines().find_map(|line| line.strip_prefix("VmHWM:"))?;
    Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
}
