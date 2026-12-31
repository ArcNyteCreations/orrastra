// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use orrastra_geometry::{Bench, Column, Cuts, Domain, Formula, Geometry, ValueKind};
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_store::{Budget, Store};

use super::{Expression, Given, PointCode};
use crate::Time;

/// A debug build is about ten times slower.
/// The most letters of code; an expression has a tenth.
const LETTERS: usize = 20_000;
const WORK: u32 = 1_350;

/// Words that both languages know, and some that none does.
const WORDS: &[&str] = &[
    "F",
    "T",
    "value",
    "pi",
    "e",
    "1",
    "2.5",
    "0",
    "1e300",
    "7_000",
    "0x1F",
    "3e-9",
    "99999999999999999999999",
    "+",
    "-",
    "*",
    "/",
    "//",
    "%",
    "**",
    "(",
    ")",
    "(",
    ")",
    ",",
    "<",
    "<=",
    "==",
    "!=",
    "and",
    "or",
    "not ",
    " if ",
    " else ",
    "sin(",
    "max(",
    "round(",
    "noise(",
    "rand(",
    "ch(\"a.b\")",
    "clamp(",
    "\"",
    "'x'",
    "@P",
    "@P.x",
    "@na",
    "@new",
    ".y",
    "$a",
    "a",
    "x",
    "x",
    "y",
    "=",
    "+=",
    "**=",
    "\n",
    "\n",
    "\n    ",
    ":\n    ",
    "x = ",
    "x = x * ",
    "x = noise(x) + ",
    "@P = ",
    "@out = ",
    "if x > 1:\n    ",
    "#",
    "é",
    "🦊",
    "\t",
    "\\",
    ";",
    "vec(",
    "where(",
    "is",
    "None",
    "lambda",
    "[",
    "]",
    "{",
    "**-",
    "~",
    "0b",
    "1.",
    "\u{0}",
];

/// Starts, middles and ends that can stand in each other as often as one likes.
const AROUND: &[[&str; 3]] = &[
    ["(", "1", ")"],
    ["sin(", "2", ")"],
    ["max(1, ", "2", ")"],
    ["-", "1", ""],
    ["not ", "1", ""],
    ["1 + ", "1", ""],
    ["1 ** ", "1", ""],
    ["1 < ", "2", ""],
    ["1 and ", "2", ""],
    ["1 if 0 else ", "2", ""],
    ["9", "9", ""],
];
/// Lines that build on the line before.
const LINES: &[&str] = &[
    "x = x + x",
    "x = noise(x) + x",
    "x = vec(x.z, x.x * x.y, x.x)",
    "x.y = x.x - x.z",
    "x **= 1.01",
    "if x.x > 0.5:\n    x = x * 0.7\nelse:\n    x += @P",
    "@P = @P + x",
    "@out = rotate(@P, x, 10)",
    "@new = fbm(@P * x)",
];

/// The same numbers at every run.
struct Chance(u64);

impl Chance {
    fn below(&mut self, many: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        ((self.0 >> 33) as usize) % many
    }

    /// Letters thrown together, a real one with something changed, or a few words again and again up to `most` letters.
    fn text(&mut self, real: &[String], most: usize) -> String {
        let long = if self.below(20) == 0 { most } else { 100 };
        match self.below(20) {
            0 => {
                let [start, middle, end] = AROUND[self.below(AROUND.len())];
                let many = self.below((long - middle.len()) / (start.len() + end.len()) + 1);
                return format!("{}{middle}{}", start.repeat(many), end.repeat(many));
            }
            1 => {
                let mut all = "x = @P".to_string();
                let same = self.below(LINES.len());
                let is_same = self.below(2) == 0;
                loop {
                    let line = LINES[if is_same { same } else { self.below(LINES.len()) }];
                    if all.len() + line.len() >= long {
                        return all;
                    }
                    all = all + "\n" + line;
                }
            }
            _ => {}
        }
        let words = |chance: &mut Chance, many| (0..many).map(|_| WORDS[chance.below(WORDS.len())]).collect::<String>();
        let many = 1 + self.below(12);
        match self.below(10) {
            0..5 => words(self, many),
            5..9 => {
                let mut all: Vec<char> = real[self.below(real.len())].chars().collect();
                for _ in 0..1 + self.below(3) {
                    let at = self.below(all.len() + 1);
                    let to = (at + self.below(6)).min(all.len());
                    let new = if self.below(2) == 0 {
                        String::new()
                    } else {
                        words(self, 1)
                    };
                    all.splice(at..to, new.chars());
                }
                all.into_iter().collect()
            }
            // seldom, for these take the longest
            _ => {
                let (start, again, end) = (words(self, 2), words(self, many % 4 + 1), words(self, 1));
                let room = most - start.chars().count() - end.chars().count();
                let long = if self.below(20) == 0 { room } else { self.below(300) };
                format!("{start}{}{end}", again.repeat(long / again.chars().count()))
            }
        }
    }
}

/// `ORRASTRA_TEXTS` says how many, a million once in a while; with `--release`, and nothing else running, for each has 10 ms then. In
/// the everyday run they have more, because all processors are busy.
#[test]
fn whatever_is_typed_ends_soon_with_an_answer_or_a_reason() {
    let asked = std::env::var("ORRASTRA_TEXTS").ok();
    let longest = Duration::from_millis(if asked.is_some() { 10 } else { 100 });
    let many: u64 = asked.map_or(20_000, |many| many.parse().unwrap());
    let real = |name, id| -> Vec<String> {
        let file = format!(
            "{}/../../tests/old-app/answers/tables/{name}.jsonl",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(file).unwrap();
        let line = |line| match orrastra_scene::Value::read(line).unwrap() {
            orrastra_scene::Value::Map(case) => case.text(id).unwrap().to_string(),
            _ => panic!("no case"),
        };
        text.lines().map(line).collect()
    };
    let (expressions, codes) = (&real("expressions", "text"), &real("point-code", "code"));
    let folder = tempfile::tempdir().unwrap();
    let budget = Budget::new(1 << 28);
    let store = &Store::new(folder.path().into(), false, &budget, 1 << 40, |_| None);
    let jobs = &Jobs::new(1, &budget);
    let answers: Vec<[u64; 4]> = std::thread::scope(|all| {
        let one = |thread: u64| {
            let (to, from) = channel();
            let begin = move |job: &Arc<Job>| Ok(to.send(job.clone())?);
            jobs.start("", "Test", Urgency::Hand, begin, |_| {});
            let bench = Bench {
                job: from.recv().unwrap(),
                store: store.clone(),
            };
            let cuts = Cuts::even(1);
            let place = Column::from_vec(&bench, &cuts, 3, vec![0.3f32, 0.7, -0.2]).unwrap();
            let point = Geometry::points(place, cuts);
            let mut count = [0; 4];
            let mut chance = Chance(thread + 1);
            for _ in 0..many / 4 {
                let text = chance.text(expressions, LETTERS / 10);
                count[usize::from(soon(&text, longest, || expression(&text)))] += 1;
                let text = chance.text(codes, LETTERS);
                count[2 + usize::from(soon(&text, longest, || code(&bench, &point, &text)))] += 1;
            }
            count
        };
        let threads: Vec<_> = (0..4).map(|i| all.spawn(move || one(i))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let count: [u64; 4] = std::array::from_fn(|i| answers.iter().map(|c| c[i]).sum());
    println!("expressions refused and answered, then code: {count:?}");
    assert!(count.iter().all(|c| *c > many / 50), "too one-sided: {count:?}");
}

/// A busy machine can hold up a quick one, so a slow one is tried again, beside work that never changes and shows how slow the machine
/// is at that moment.
fn soon(text: &str, longest: Duration, work: impl Fn() -> bool) -> bool {
    let time = |work: &dyn Fn() -> bool| {
        let start = Instant::now();
        let answer = work();
        (start.elapsed(), answer)
    };
    let (mut took, mut usual) = (Duration::MAX, None);
    for _ in 0..40 {
        let (now, answer) = time(&work);
        took = took.min(now);
        let slower = usual.map_or(1.0, |ms: Duration| ms.as_secs_f64() * 1000.0);
        if took <= longest.mul_f64(slower.max(1.0)) {
            return answer;
        }
        let ms = time(&a_millisecond).0;
        usual = Some(usual.map_or(ms, |usual| usual.min(ms)));
    }
    let start: String = text.chars().take(200).collect();
    let letters = text.chars().count();
    panic!("{took:?} for {letters} letters, when a millisecond of work took {usual:?}: {start}");
}

/// Work that takes about a millisecond on a machine that does nothing else.
fn a_millisecond() -> bool {
    let words = (0..WORK).map(|i: u32| (i.wrapping_mul(2_654_435_761), i.to_string()));
    let words: std::collections::BTreeMap<u32, String> = words.collect();
    std::hint::black_box(words).len() == WORK as usize
}

fn expression(text: &str) -> bool {
    let Ok(read) = Expression::read(text) else { return false };
    let time = Time { frame: 10.5, fps: 24.0 };
    read.at(time, 2.5, 0.0, &mut |_| Ok(1.0)).is_ok()
}

fn code(bench: &Bench, point: &Geometry, text: &str) -> bool {
    let there = |name: &str| (name == "P").then(|| Formula::attribute("P", ValueKind::Vector, [0.0; 3]));
    let made = PointCode::read(text).and_then(|code| {
        code.formulas(&Given {
            there: &there,
            inputs: &[("a", 1.5.into())],
            time: Some([0.4, 10.0, 0.04]),
            only: None,
        })
    });
    let Ok(made) = made else { return false };
    let all: Vec<_> = made
        .attributes
        .iter()
        .map(|(name, formula)| (&**name, formula.clone()))
        .collect();
    point.set(bench, Domain::Point, &all, None).is_ok()
}
