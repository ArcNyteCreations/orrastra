// SPDX-License-Identifier: GPL-3.0-or-later
//! One job doesn't stand in the way of another.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_store::{Budget, NoRoom};

/// The worker that did it would be gone, and closing the app would wait for that job without end.
#[test]
fn a_break_after_the_work_costs_no_worker() {
    let jobs = Jobs::new(2, &Budget::new(1 << 30));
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
    let jobs = Jobs::new(2, &Budget::new(1 << 30));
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

/// Each holds what it said, some find out late that they need more, and there is room for the biggest alone. None may wait
/// for ever, and together they never hold more than there is.
#[test]
fn all_jobs_find_room_in_a_small_memory() {
    const MOST: u64 = 1000;
    let budget = Budget::new(MOST);
    let jobs = Jobs::new(8, &budget);
    let held = Arc::new(AtomicU64::new(0));
    let (tell, told) = channel();
    fn start(jobs: &Jobs, asks: u64, late: u64, held: Arc<AtomicU64>, tell: Sender<()>) {
        let urgency = Urgency::ALL[(asks + late) as usize % 5];
        let mine = jobs.clone();
        jobs.start_asking(asks, "Holds", urgency, move |job| {
            if let Err(e) = job.needs(late) {
                assert!(e.is::<NoRoom>(), "{e:#}");
                start(&mine, late.max(asks), late, held, tell);
                return Ok(());
            }
            let mine = asks.max(late);
            assert!(held.fetch_add(mine, Ordering::SeqCst) + mine <= MOST);
            let inner = held.clone();
            job.share(4, move |_| {
                assert!(inner.load(Ordering::SeqCst) >= mine);
                std::thread::sleep(Duration::from_micros(50));
                Ok(())
            })?;
            held.fetch_sub(mine, Ordering::SeqCst);
            Ok(tell.send(())?)
        });
    }
    let mut x = 1u64;
    for i in 0..1000 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let size = |bits: u64| match i % 10 {
            0 => MOST,
            _ => bits % MOST + 1,
        };
        let late = if i % 3 == 0 { size(x >> 40) } else { 0 };
        start(
            &jobs,
            size(x >> 20) * u64::from(i % 4 != 0),
            late,
            held.clone(),
            tell.clone(),
        );
    }
    for i in 0..1000 {
        told.recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("only {i} ended"));
    }
    let (tell, told) = channel();
    let work = move |job: &Arc<Job>| Ok(tell.send(job.needs(MOST + 1).unwrap_err().to_string())?);
    jobs.start_asking(MOST + 1, "Too big", Urgency::View, work);
    let said = told.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(said.contains("of memory at once"), "{said}");
}

/// Small jobs that come all the time and find out late that they need memory don't keep a big one waiting for ever.
#[test]
fn a_big_job_gets_its_turn() {
    fn small(jobs: &Jobs, asks: u64) {
        let mine = jobs.clone();
        jobs.start_asking(asks, "Small", Urgency::View, move |job| {
            let asks = match job.needs(100) {
                Ok(()) => 0,
                Err(_) => 100, // it starts anew, as a node does
            };
            std::thread::sleep(Duration::from_millis(2));
            if !job.stopped() {
                small(&mine, asks);
            }
            Ok(())
        });
    }
    let jobs = Jobs::new(4, &Budget::new(1000));
    (0..16).for_each(|_| small(&jobs, 0));
    std::thread::sleep(Duration::from_millis(20));
    let (tell, told) = channel();
    jobs.start_asking(1000, "Big", Urgency::View, move |_| Ok(tell.send(())?));
    let began = told.recv_timeout(Duration::from_secs(10));
    jobs.end();
    began.expect("the big one never began");
}

/// The performance log goes by it, also for work that takes longer than from one look to the next.
#[test]
fn what_the_workers_do_is_counted_while_they_do_it() {
    let jobs = Jobs::new(2, &Budget::new(1000));
    let (go, wait) = channel::<()>();
    let (tell, began) = channel();
    jobs.start_asking(1000, "Big", Urgency::View, move |_| {
        tell.send(())?;
        Ok(wait.recv()?)
    });
    began.recv().unwrap();
    jobs.start_asking(10, ("Small", "secret.orrastra"), Urgency::View, |_| Ok(()));
    jobs.worked();
    std::thread::sleep(Duration::from_millis(60));
    let worked = jobs.worked();
    let [("Big", took)] = worked.kinds[..] else {
        panic!("{worked:?}")
    };
    assert!(
        took >= Duration::from_millis(60) && took < Duration::from_secs(5),
        "{took:?}"
    );
    assert_eq!(worked.no_room, 1);
    go.send(()).unwrap();
}

/// Pieces that hold much are done by fewer threads where there is little room, and are done in any case.
#[test]
fn pieces_that_hold_much_stay_within_the_budget() {
    for (budget, most) in [(8000, 4), (800, 2), (100, 1)] {
        let budget = Budget::new(budget);
        let jobs = Jobs::new(4, &budget);
        let (send, done) = channel();
        let (now, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (n, p) = (now.clone(), peak.clone());
        let work = move |job: &Arc<Job>| {
            job.share_holding(100, 40, move |i| {
                p.fetch_max(n.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(1));
                n.fetch_sub(1, Ordering::SeqCst);
                Ok(i)
            })
        };
        jobs.start("", "Test", Urgency::View, work, move |all| send.send(all).unwrap());
        assert_eq!(done.recv().unwrap().unwrap(), (0..40).collect::<Vec<_>>());
        assert!(peak.load(Ordering::SeqCst) <= most, "{most}");
        assert_eq!(budget.shares(), 0);
    }
}

/// A job that needs all of the budget would wait for as long as others take some for their pieces.
#[test]
fn pieces_take_no_room_that_a_big_job_waits_for() {
    let budget = Budget::new(1000);
    let jobs = Jobs::new(4, &budget);
    let (tell, told) = channel();
    let (go_on, may) = channel();
    let (big, all) = (tell.clone(), budget.clone());
    jobs.start_asking(100, "Pieces", Urgency::View, move |job| {
        for _ in 0..2 {
            may.recv()?;
            let all = all.clone();
            tell.send(job.share_holding(50, 8, move |_| Ok(all.shares()))?)?;
        }
        Ok(())
    });
    go_on.send(()).unwrap();
    assert_eq!(told.recv().unwrap(), [300; 8], "all four threads, 50 for each");
    jobs.start_asking(1000, "Big", Urgency::View, move |_| Ok(big.send(vec![])?));
    go_on.send(()).unwrap();
    assert_eq!(told.recv().unwrap(), [100; 8], "nothing more than before");
    assert!(told.recv_timeout(Duration::from_secs(10)).unwrap().is_empty());
}
