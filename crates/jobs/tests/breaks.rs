// SPDX-License-Identifier: GPL-3.0-or-later
//! What breaks in one job harms no other.
use std::sync::mpsc::channel;
use std::time::Duration;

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
