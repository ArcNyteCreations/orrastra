// SPDX-License-Identifier: GPL-3.0-or-later
//! One job doesn't stand in the way of another.
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use orrastra_jobs::{Jobs, Urgency};

/// The worker that did it would be gone, and closing the app would wait for that job without end.
#[test]
fn a_break_after_the_work_costs_no_worker() {
    let jobs = Jobs::new(2);
    for _ in 0..4 {
        jobs.must("Breaks", |_| Ok(()), |_| panic!("on purpose"));
    }
    let (tell, told) = channel();
    let after = move |_| tell.send(()).unwrap();
    jobs.start("", "Next", Urgency::Ahead, |_| Ok(()), after);
    told.recv_timeout(Duration::from_secs(10)).expect("a worker is left");
    let (tell, told) = channel();
    std::thread::spawn(move || {
        jobs.end();
        tell.send(()).unwrap();
    });
    told.recv_timeout(Duration::from_secs(10)).expect("closing ends");
}

/// A drag over slow nodes takes every worker there is, and the panels still go along.
#[test]
fn the_window_never_waits_for_nodes() {
    let jobs = Jobs::new(2);
    for _ in 0..100 {
        let slow = |_: &_| {
            std::thread::sleep(Duration::from_millis(200));
            Ok(())
        };
        jobs.start("", "Node", Urgency::Hand, slow, |_| {});
    }
    std::thread::sleep(Duration::from_millis(20));
    let (tell, told) = channel();
    let began = Instant::now();
    let work = move |_: &_| Ok(tell.send(began.elapsed())?);
    jobs.start("", "Panel", Urgency::Window, work, |_| {});
    let took = told.recv().unwrap();
    assert!(took < Duration::from_millis(50), "{took:?}");
    jobs.now().iter().for_each(|job| job.stop());
}
