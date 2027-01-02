// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of a window that show something going on: graphs that run, a log that fills, drawings with things that flow in them, maps of
//! lamps, and groups to put them in. What moves goes by numbers in a part's settings, so a frame always looks the same.

use std::f64::consts::{PI, TAU};

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Map, Value};

use super::held;
use super::looks::{NAMES, Rgb};
use super::parts::{Of, Part, part as any, put, spread};
use super::sheets::{Layer, Lit, P2, Sheets, disc, ink, lit, outline, plus, rect, ring};
use super::writing::{Ask, LINE, Put, Style, Words, chance, said};
use crate::shapes::text::area::Area;

/// Lines of a drawing, and rows of a map or a log, at the most.
const MOST: usize = 400;
/// Points of a graph: the least and the most.
const POINTS: [f64; 2] = [160.0, 1400.0];
/// A heartbeat: when, how long and how high each of its waves is.
const BEAT: [[f64; 3]; 5] = [
    [0.16, 0.025, 0.12],
    [0.255, 0.009, -0.14],
    [0.28, 0.010, 1.0],
    [0.31, 0.011, -0.24],
    [0.52, 0.045, 0.27],
];
/// Seconds of one at the most: a slow heart rests longer, its beat isn't slower.
const BEAT_TAKES: f64 = 0.8;

pub(super) fn part(style: &Style, kind: &str, map: &Map, wide: f64) -> Result<Box<dyn Part>> {
    Ok(match kind {
        "window_graph" => Box::new(Graph::new(style, map, wide)),
        "window_log" => Box::new(Log::new(style, map, wide)?),
        "window_drawing" => Box::new(Drawing::new(map, wide)?),
        "window_lamps" => Box::new(Lamps::new(map, wide)?),
        "window_group" => Box::new(Group::new(style, map, wide)?),
        _ => bail!("A window has no {kind}"),
    })
}

/// What a line that goes through all of these places is at `x`. Outside them it goes on level.
fn between(x: f64, at: &[f64], of: &[f64]) -> f64 {
    let i = at.partition_point(|a| *a <= x);
    if i == 0 || i == at.len() {
        return of[i.max(1) - 1];
    }
    let (a, b) = (at[i - 1], at[i]);
    of[i - 1] + (of[i] - of[i - 1]) * (x - a) / (b - a)
}

/// The signal of a graph.
struct Signal<'a> {
    of: Of<'a>,
    numbers: Vec<f64>,
    past: Option<Past>,
}

/// What its settings were in the part of the past that it shows, at these moments of its own time.
struct Past {
    at: Vec<f64>,
    /// How many times the signal had come round.
    turns: Vec<f64>,
    value: Vec<f64>,
    amount: Vec<f64>,
    rate: Vec<f64>,
}

impl Past {
    fn read(map: &Map) -> Option<Past> {
        let map = map.map("past")?;
        let list = |id: &str| -> Option<Vec<f64>> { map.get(id)?.list()?.iter().map(Value::number).collect() };
        let past = Past {
            at: list("at")?,
            turns: list("turns")?,
            value: list("value")?,
            amount: list("amount")?,
            rate: list("rate")?,
        };
        let many = [&past.turns, &past.value, &past.amount, &past.rate].map(Vec::len);
        (!past.at.is_empty() && many == [past.at.len(); 4]).then_some(past)
    }
}

impl<'a> Signal<'a> {
    fn new(map: &'a Map) -> Signal<'a> {
        let of = Of(map);
        let words = of
            .text("numbers")
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';');
        Signal {
            of,
            numbers: words.filter_map(|word| word.parse().ok()).collect(),
            past: Past::read(map),
        }
    }

    fn kind(&self) -> &'a str {
        self.of.text("signal")
    }

    /// How many times a second it comes round.
    fn pace(&self) -> f64 {
        self.of.number("rate").max(0.0) / 60.0
    }

    /// How many times it has come round. With a rate that was keyed, what that adds up to.
    fn turns(&self, t: f64) -> f64 {
        match &self.past {
            Some(past) => between(t, &past.at, &past.turns) + (t - past.at[0]).min(0.0) * past.rate[0] / 60.0,
            None => t * self.pace(),
        }
    }

    /// When it has come round so many times.
    fn when(&self, turns: f64) -> f64 {
        match &self.past {
            Some(past) => {
                let first = past.rate[0].max(1e-9) / 60.0;
                between(turns, &past.turns, &past.at) + (turns - past.turns[0]).min(0.0) / first
            }
            None if self.pace() > 0.0 => turns / self.pace(),
            None => f64::INFINITY,
        }
    }

    fn was(&self, id: &str, t: f64) -> f64 {
        match &self.past {
            Some(past) => between(
                t,
                &past.at,
                match id {
                    "value" => &past.value,
                    "amount" => &past.amount,
                    _ => &past.rate,
                },
            ),
            None => self.of.number(id),
        }
    }

    /// The value it moves about.
    fn middle(&self, t: f64) -> f64 {
        self.was("value", t) + self.of.number("drift") * t / 60.0
    }

    fn at(&self, t: f64, rough: bool) -> f64 {
        let seed = self.of.number("seed") as u64;
        let (turns, amount) = (self.turns(t), self.was("amount", t));
        let through = turns - turns.floor();
        let swing = match self.kind() {
            "wave" => libm::sin(TAU * turns),
            "noise" => wander(turns, seed),
            "breath" if through < 0.4 => 0.5 - 0.5 * libm::cos(PI * through / 0.4),
            "breath" => 0.5 + 0.5 * libm::cos(PI * ((through - 0.4) / 0.45).min(1.0)),
            "heartbeat" => {
                let beat = turns.floor();
                let at = (through - self.late(beat)) / self.share(beat);
                BEAT.iter()
                    .map(|[m, w, h]| h * libm::exp(-0.5 * ((at - m) / w).powi(2)))
                    .sum()
            }
            "typed" if !self.numbers.is_empty() => {
                let n = self.numbers.len();
                let k = (turns * n as f64).rem_euclid(n as f64);
                let (i, part) = (k as usize % n, k - k.floor());
                self.numbers[i] * (1.0 - part) + self.numbers[(i + 1) % n] * part
            }
            _ => 0.0,
        };
        let much = self.of.number("rough");
        let shakes = if rough && much != 0.0 {
            let pace = if self.past.is_some() {
                6.0
            } else {
                (self.of.number("rate") / 10.0).max(6.0)
            };
            0.12 * much * if amount == 0.0 { 1.0 } else { amount.abs() } * wander(t * pace, seed + 1)
        } else {
            0.0
        };
        self.middle(t) + amount * swing + shakes
    }

    /// How much of the time from one heartbeat to the next one takes.
    fn share(&self, beat: f64) -> f64 {
        let pace = self.was("rate", if self.past.is_some() { self.when(beat) } else { 0.0 }) / 60.0;
        (BEAT_TAKES * pace).clamp(1e-6, 1.0)
    }

    /// How much later a heartbeat comes, as a share of the same. The whole beat still fits.
    fn late(&self, beat: f64) -> f64 {
        let room = (0.35 * self.of.number("rough")).min(1.0 - 0.7 * self.share(beat));
        room * chance(&[1, self.of.number("seed") as u64, beat as i64 as u64])
    }

    /// The moments in between that no step may pass over: the tips of a heartbeat, which are far shorter than a beat, and typed numbers.
    fn corners(&self, from: f64, to: f64) -> Vec<f64> {
        let [first, last] = [from, to].map(|t| self.turns(t));
        let n = self.numbers.len() as f64;
        let all: Vec<f64> = match self.kind() {
            "heartbeat" if last > first && last - first <= MOST as f64 => {
                let beats = (first.floor() as i64 - 1)..=(last.floor() as i64);
                let tips = beats.flat_map(|beat| {
                    let beat = beat as f64;
                    let (late, share) = (self.late(beat), self.share(beat));
                    BEAT.iter().flat_map(move |[m, w, _]| {
                        (-6..=6).map(move |k| beat + late + (m + 0.5 * w * f64::from(k)) * share)
                    })
                });
                tips.map(|turns| self.when(turns)).collect()
            }
            "typed" if n > 0.0 && last > first && (last - first) * n <= 4.0 * POINTS[1] => {
                let (first, last) = ((first * n).ceil() as i64, (last * n).floor() as i64);
                (first..=last).map(|k| self.when(k as f64 / n)).collect()
            }
            _ => vec![],
        };
        all.into_iter().filter(|t| *t > from && *t < to).collect()
    }
}

/// Smooth random values from -1 to 1, another one at every whole number.
fn wander(x: f64, seed: u64) -> f64 {
    let value = |i: f64| 2.0 * chance(&[2, seed, i as i64 as u64]) - 1.0;
    let (i, f) = (x.floor(), x - x.floor());
    let f = f * f * (3.0 - 2.0 * f);
    value(i) * (1.0 - f) + value(i + 1.0) * f
}

/// The pieces of a line that are drawn when it is dashed, moved along it by `shift`.
fn dashes(line: &[P2], on: f64, off: f64, shift: f64) -> Vec<Vec<P2>> {
    let mut far = vec![0.0];
    for two in line.windows(2) {
        far.push(far[far.len() - 1] + libm::hypot(two[1][0] - two[0][0], two[1][1] - two[0][1]));
    }
    let (all, mut on, mut period) = (far[far.len() - 1], on, on + off);
    if all <= 0.0 || period <= 0.0 {
        return vec![];
    }
    if all / period > MOST as f64 {
        (on, period) = (on / period * all / MOST as f64, all / MOST as f64);
    }
    let axis = |k: usize| line.iter().map(|p| p[k]).collect::<Vec<f64>>();
    let axes = [axis(0), axis(1)];
    let at = |d: f64| [0, 1].map(|k| between(d, &far, &axes[k]));
    let shift = shift.rem_euclid(period);
    let many = (all / period).ceil() as i64 + 1;
    let piece = |k: i64| {
        let from = k as f64 * period + shift;
        let (a, b) = (from.max(0.0), (from + on).min(all));
        (b - a > 1e-3 * period).then(|| {
            let corners = far.iter().zip(line).filter(|(d, _)| **d > a && **d < b);
            [at(a)]
                .into_iter()
                .chain(corners.map(|(_, p)| *p))
                .chain([at(b)])
                .collect()
        })
    };
    (-1..many).filter_map(piece).collect()
}

/// A value over the last seconds, now at the right. Outside its limits it is in the bad color.
struct Graph {
    map: Map,
    wide: f64,
    row: f64,
    plot: f64,
    high: f64,
}

impl Graph {
    fn new(style: &Style, map: &Map, wide: f64) -> Graph {
        let of = Of(map);
        let texts = of.on("show") || !of.text("label").is_empty();
        let row = if texts {
            LINE * style.size * of.number("size")
        } else {
            0.0
        };
        let plot = of.number("high") * style.size;
        Graph {
            map: map.clone(),
            high: row + plot + 0.1 * style.size,
            wide,
            row,
            plot,
        }
    }
}

impl Part for Graph {
    fn high(&self) -> f64 {
        self.high
    }

    fn weight(&self) -> f64 {
        12.0
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let shown = of.shown(share);
        let (least, most) = (of.number("least"), of.number("most"));
        ensure!(most > least, "The Axis Max of a graph has to be above its Axis Min");
        if shown <= 0.0 {
            return Ok(());
        }
        let (wide, plot, signal) = (self.wide, self.plot, Signal::new(&self.map));
        let (come, line) = ((4.0 * shown).min(1.0), of.number("thick") * 0.05 * style.size);
        let (color, bad, dim) = (of.color(style), style.look.bad, style.look.dim);
        let to = of.number("time");
        let span = of.number("span").max(1e-3);
        let from = to - span;
        let per_turn = if signal.kind() == "heartbeat" { 8.0 } else { 90.0 };
        let many = (span * signal.pace() * per_turn).clamp(POINTS[0], POINTS[1]).floor();
        let step = span / many;
        // the same moments from frame to frame, so that it slides and doesn't shimmer
        let first = (from / step + 1e-6).ceil() as i64;
        let last = (to / step - 1e-6).floor() as i64;
        let mut times: Vec<f64> = (first..=last).map(|i| i as f64 * step).chain([from, to]).collect();
        times.extend(signal.corners(from, to));
        times.sort_by(f64::total_cmp);
        times.dedup();
        let at = [x, y - self.row];
        let along = |t: f64| wide * (t - from) / span;
        let up = |v: f64| -plot * (1.0 - ((v - least) / (most - least)).clamp(0.0, 1.0));
        let limits = of.on("marks");
        let (low, top) = (of.number("low"), of.number("top"));
        let wrong = |v: f64| limits && (v < low || v > top);
        if self.row > 0.0 {
            let size = of.number("size");
            let mut room = wide;
            if of.on("show") {
                let now = if signal.kind() == "typed" {
                    signal.at(to, false)
                } else {
                    signal.middle(to)
                };
                let unit = of.text("unit");
                let text = said(now, of.many("decimals", 6), true) + if unit.is_empty() { "" } else { " " } + unit;
                let words = style.fitted(
                    &text,
                    Ask {
                        size,
                        bold: true,
                        ..Ask::default()
                    },
                    wide,
                )?;
                room = (wide - words.wide - 0.4 * style.size).max(0.05 * wide);
                let role = if wrong(now) { ("bad", None) } else { of.role() };
                let put = put([x + wide - words.wide, y], role, come, "graph");
                words.write(out, style, Put { how: "fade", ..put })?;
            }
            if !of.text("label").is_empty() {
                let words = style.fitted(of.text("label"), Ask { size, ..Ask::default() }, room)?;
                let at = [x, y - 0.5 * (self.row - words.high)];
                words.write(out, style, put(at, ("text", None), come, "graph"))?;
            }
        }
        let thin = 0.018 * style.size;
        let rows = of.many("grid", 40);
        if rows > 0 {
            let ink = ink(dim, 0.35 * come, at, "grid");
            for i in 0..=rows {
                let h = -plot * i as f64 / rows as f64;
                out.line(Layer::Frame, &[[0.0, h], [wide, h]], thin, false, ink);
            }
            let columns = (wide / plot.max(1e-9) * rows as f64).round().clamp(1.0, 1000.0);
            let every = span / columns;
            for k in ((from / every).ceil() as i64)..=((to / every).floor() as i64) {
                let h = along(k as f64 * every);
                out.line(Layer::Frame, &[[h, -plot], [h, 0.0]], thin, false, ink);
            }
        }
        if limits {
            let (a, b) = (up(low), up(top));
            if b > a {
                out.area(Layer::Bars, &rect(0.0, a, wide, b), ink(color, 0.06 * come, at, "mark"));
            }
            for h in [a, b] {
                for dash in dashes(&[[0.0, h], [wide, h]], 0.22 * style.size, 0.16 * style.size, 0.0) {
                    out.line(Layer::Frame, &dash, thin, false, ink(color, 0.5 * come, at, "mark"));
                }
            }
        }
        times.retain(|t| along(*t) <= wide * shown + 1e-12);
        if times.len() < 2 {
            return Ok(());
        }
        let end = along(times[times.len() - 1]).max(1e-9);
        let fades = of.on("fade");
        let points: Vec<Lit> = (times.iter())
            .map(|t| {
                let value = signal.at(*t, true);
                let level = if fades {
                    0.35 + 0.65 * (along(*t) / end).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                lit([along(*t), up(value)], if wrong(value) { bad } else { color }, level)
            })
            .collect();
        let n = points.len();
        if of.on("fill") {
            let side = |foot: bool| {
                points.iter().map(move |p| Lit {
                    at: [p.at[0] + at[0], if foot { -plot } else { p.at[1] } + at[1], 0.0],
                    level: p.level * come * if foot { 0.02 } else { 0.28 },
                    ..*p
                })
            };
            let faces = (0..n - 1).flat_map(|i| [[i + n, i + n + 1, i + 1], [i + n, i + 1, i]]);
            out.on(Layer::Bars).add(side(false).chain(side(true)), faces, "graph");
        }
        out.stroke(Layer::Text, &points, line, false, at, "graph");
        if style.halo > 0.0 {
            let soft = |p: &Lit| Lit {
                level: 0.22 * p.level,
                ..*p
            };
            let halo: Vec<Lit> = points.iter().map(soft).collect();
            out.stroke(
                Layer::Halo,
                &halo,
                line + 0.5 * style.halo * style.size,
                false,
                at,
                "graph",
            );
        }
        let (r, tip) = (1.6 * line, points[n - 1]);
        let tip_at = [
            tip.at[0].clamp(r.min(0.5 * wide), (wide - r).max(0.5 * wide)),
            tip.at[1].clamp((r - plot).min(-0.5 * plot), (-r).max(-0.5 * plot)),
        ];
        out.area(Layer::Text, &disc(r), ink(tip.color, 1.0, plus(at, tip_at), "graph"));
        Ok(())
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.floor() as i64;
    let [hours, minutes] = [s.div_euclid(3600).rem_euclid(24), s.div_euclid(60).rem_euclid(60)];
    format!("{hours:02}:{minutes:02}:{:02}", s.rem_euclid(60))
}

/// Lines that come one after another, the newest at the foot, the oldest leaving at the top.
struct Log {
    map: Map,
    wide: f64,
    /// Each with the color of the sign in front of it.
    rows: Vec<(Option<&'static str>, Vec<String>)>,
    step: f64,
    gap: f64,
    /// The room for the time.
    clock: f64,
    fit: f64,
}

impl Log {
    fn new(style: &Style, map: &Map, wide: f64) -> Result<Log> {
        let of = Of(map);
        let rows = of.text("rows").split('\n').map(str::trim).filter(|row| !row.is_empty());
        let rows = rows.take(MOST).map(|row| {
            let role = match row.as_bytes()[0] {
                b'!' => Some("bad"),
                b'+' => Some("good"),
                b'*' => Some("gold"),
                b'~' => Some("dim"),
                _ => None,
            };
            let row = if role.is_some() { &row[1..] } else { row };
            (role, row.split('|').map(|cell| cell.trim().into()).collect())
        });
        let size = of.number("size");
        let ask = || Ask { size, ..Ask::default() };
        let gap = 0.6 * style.size * size;
        let mut log = Log {
            map: map.clone(),
            wide,
            rows: rows.collect(),
            step: LINE * of.number("lines") * size * style.size,
            gap,
            clock: match of.on("clock") {
                true => style.words("00:00:00", ask())?.wide + gap,
                false => 0.0,
            },
            fit: 1.0,
        };
        let mut far: f64 = 0.0;
        for (_, cells) in &log.rows {
            let mut long = log.clock;
            for cell in cells {
                long += style.words(cell, ask())?.wide + gap;
            }
            far = far.max(long);
        }
        log.fit = if far > wide { wide / far } else { 1.0 };
        Ok(log)
    }
}

impl Part for Log {
    fn high(&self) -> f64 {
        self.step * Of(&self.map).many("seen", 200) as f64
    }

    fn weight(&self) -> f64 {
        12.0
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let shown = of.shown(share);
        if shown <= 0.0 || self.rows.is_empty() {
            return Ok(());
        }
        let (every, seen, many) = (
            of.number("every").max(1e-3),
            of.many("seen", 200) as f64,
            self.rows.len(),
        );
        let (before, again) = (of.number("before").max(0.0), of.on("again"));
        let mut come = of.number("time").max(0.0) / every + before;
        if !again {
            come = come.min(many as f64 + 1.0 - 1e-6); // the last one stays
        }
        let last = (come + 1e-9).floor();
        let last = if again { last } else { last.min(many as f64) };
        let since = (come - last) * every;
        // what is there at the start has come long ago
        let there = last <= before;
        let slides = match there {
            true => 1.0,
            false => 1.0 - (1.0 - (since / (0.5 * every).min(0.2)).min(1.0)).powi(3),
        };
        let size = of.number("size") * self.fit;
        let ask = || Ask { size, ..Ask::default() };
        for i in ((last - seen - 1.0).max(0.0) as usize)..(last as usize) {
            let place = last - i as f64; // 1 is the newest
            let newest = place == 1.0;
            // lines above the foot, while it moves up. None leaves the room of the log
            let up = (place - 1.0 + slides).max(1.0).min(seen);
            let (role, cells) = &self.rows[i % many];
            let edge = if place > seen {
                (1.0 - 2.0 * slides).max(0.0)
            } else {
                1.0
            };
            let old = match newest {
                true => (2.0 * slides - 1.0).max(0.0),
                false => (1.0 - 0.6 * (place - 1.0) / (seen - 1.0).max(1.0)).max(0.4),
            };
            let level = shown * edge * old;
            if level <= 0.0 {
                continue;
            }
            let top = y - self.high() + up * self.step;
            let line = |words: &Words| top - 0.5 * (self.step - words.high);
            if of.on("clock") {
                let time = of.number("start") + (i as f64 + 1.0 - before) * every;
                let words = style.words(&clock(time), ask())?;
                let put = put([x, line(&words)], ("dim", None), 1.0, "log");
                let put = Put {
                    how: "fade",
                    level,
                    plain: true,
                    ..put
                };
                words.write(out, style, put)?;
            }
            let types = newest && of.on("types") && !there;
            let share = if types {
                (since / (0.8 * every).clamp(1e-6, 0.6)).min(1.0)
            } else {
                1.0
            };
            let cells: Vec<Words> = cells
                .iter()
                .map(|cell| style.words(cell, ask()))
                .collect::<Result<_>>()?;
            let gap = self.gap * self.fit;
            for (j, words) in cells.iter().enumerate() {
                let behind = cells[j..].iter().map(|words| words.wide + gap).sum::<f64>() - gap;
                let left = if j == 0 {
                    self.clock * self.fit
                } else {
                    self.wide - behind
                };
                let role = role.map_or_else(|| of.role(), |role| (role, None));
                let put = put([x + left, line(words)], role, share, "log");
                let put = Put {
                    how: "letters",
                    level,
                    plain: !newest,
                    ..put
                };
                words.write(out, style, put)?;
            }
        }
        Ok(())
    }
}

/// A piece of a line that lies in a box: how far along it begins, and whether it still closes.
struct Piece {
    from: f64,
    line: Vec<P2>,
    closed: bool,
}

/// The pieces of a line that lie in the box from 0 to `room`.
fn inside(line: &[P2], room: P2, closed: bool) -> Vec<Piece> {
    let is_in = |p: &P2| (0..2).all(|k| (0.0..=room[k]).contains(&p[k]));
    if line.iter().all(is_in) {
        return vec![Piece {
            from: 0.0,
            line: line.to_vec(),
            closed,
        }];
    }
    let mut line = line.to_vec();
    if closed {
        line.push(line[0]);
    }
    let mut pieces: Vec<Piece> = vec![];
    let (mut far, mut goes_on) = (0.0, false);
    for two in line.windows(2) {
        let (a, way) = (two[0], [two[1][0] - two[0][0], two[1][1] - two[0][1]]);
        let (mut low, mut high) = (0.0, 1.0);
        for k in 0..2 {
            if way[k] == 0.0 {
                high = if (0.0..=room[k]).contains(&a[k]) { high } else { -1.0 };
            } else {
                let ends = [-a[k] / way[k], (room[k] - a[k]) / way[k]];
                low = f64::max(low, ends[0].min(ends[1]));
                high = f64::min(high, ends[0].max(ends[1]));
            }
        }
        let long = libm::hypot(way[0], way[1]);
        let at = |t: f64| [0, 1].map(|k| (a[k] + way[k] * t).clamp(0.0, room[k]));
        let any = high > low;
        if any {
            match pieces.last_mut().filter(|_| goes_on && low == 0.0) {
                Some(last) => last.line.push(at(high)),
                None => pieces.push(Piece {
                    from: far + low * long,
                    line: vec![at(low), at(high)],
                    closed: false,
                }),
            }
        }
        goes_on = any && high == 1.0;
        far += long;
    }
    pieces
}

/// One line of a drawing as it is typed.
struct Does {
    what: What,
    role: &'static str,
    bright: f64,
    blinks: bool,
    numbers: Vec<f64>,
    words: String,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Size,
    Line,
    Loop,
    Area,
    Flow,
    Circle,
    Dot,
    Text,
    Thick,
    At,
}

/// By name, and how many numbers each needs at least.
const DOES: [(&str, What, usize); 10] = [
    ("size", What::Size, 2),
    ("line", What::Line, 4),
    ("loop", What::Loop, 6),
    ("area", What::Area, 6),
    ("flow", What::Flow, 4),
    ("circle", What::Circle, 3),
    ("dot", What::Dot, 3),
    ("text", What::Text, 3),
    ("thick", What::Thick, 1),
    ("at", What::At, 0),
];

/// What a drawing says, line by line, and its size.
fn read_drawing(text: &str) -> Result<(Vec<Does>, P2)> {
    let (mut all, mut size) = (vec![], [100.0, 60.0]);
    ensure!(
        text.split('\n').count() <= MOST,
        "A drawing has {MOST} lines at the most"
    );
    for (i, row) in text.split('\n').enumerate() {
        let mut bits: Vec<&str> = row.split_whitespace().collect();
        if bits.is_empty() || bits[0].starts_with('#') {
            continue;
        }
        let here = format!("Line {} of the drawing", i + 1);
        let word = bits.remove(0).to_lowercase();
        let found = DOES.iter().find(|(name, ..)| *name == word);
        let (name, what, needs) = *found.with_context(|| {
            format!("{here} starts with \"{word}\". Write size, line, loop, area, flow, circle, dot, text, thick or at")
        })?;
        let lines = matches!(what, What::Line | What::Loop | What::Area | What::Flow);
        let mut does = Does {
            what,
            role: "main",
            bright: 1.0,
            blinks: false,
            numbers: vec![],
            words: String::new(),
        };
        let number = |word: &str| {
            let number = word.parse::<f64>().ok().filter(|x| x.abs() <= 1e6);
            number.with_context(|| format!("{here}: \"{word}\" is no number"))
        };
        if lines || matches!(what, What::Circle | What::Dot | What::Text) {
            ensure!(!bits.is_empty(), "{here} needs a color: {}", NAMES.join(", "));
            let word = bits.remove(0);
            does.blinks = word.ends_with('!');
            let word = word.trim_end_matches('!');
            let (role, share) = word.split_once('@').unwrap_or((word, ""));
            does.role = *(NAMES.iter().find(|name| **name == role)).with_context(|| {
                format!(
                    "{here}: \"{role}\" is no color of a look. They are {}",
                    NAMES.join(", ")
                )
            })?;
            does.bright = if share.is_empty() { 1.0 } else { number(share)? };
        }
        if what == What::Text && bits.len() > 3 {
            does.words = bits.split_off(3).join(" ");
        }
        does.numbers = bits.into_iter().map(number).collect::<Result<_>>()?;
        let many = does.numbers.len();
        ensure!(
            !lines || many.is_multiple_of(2),
            "{here}: {name} needs x and y for each point"
        );
        ensure!(many >= needs, "{here}: {name} needs {needs} numbers");
        if what == What::Size {
            size = [does.numbers[0], does.numbers[1]];
            ensure!(size.iter().all(|x| *x > 0.0), "{here}: a size is above 0");
        } else {
            all.push(does);
        }
    }
    Ok((all, size))
}

/// A plan of lines, areas and texts at typed places.
struct Drawing {
    map: Map,
    does: Vec<Does>,
    /// Its own numbers in meters.
    unit: f64,
    room: P2,
    left: f64,
}

impl Drawing {
    fn new(map: &Map, wide: f64) -> Result<Drawing> {
        let of = Of(map);
        let (does, size) = read_drawing(of.text("drawing"))?;
        let unit = wide * of.number("size") / size[0];
        let free = match of.text("across") {
            "left" => 0.0,
            "right" => 1.0,
            _ => 0.5,
        };
        let room = size.map(|x| x * unit);
        Ok(Drawing {
            map: map.clone(),
            does,
            unit,
            room,
            left: free * (wide - room[0]),
        })
    }
}

impl Part for Drawing {
    fn high(&self) -> f64 {
        self.room[1]
    }

    fn weight(&self) -> f64 {
        12.0
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let shown = of.shown(share);
        let (room, unit, n) = (self.room, self.unit, self.does.len() as f64);
        let at = [x + self.left, y - room[1]];
        let whole = rect(0.0, 0.0, room[0], room[1]);
        let (mut thick, mut turn, mut shift) = (1.0, (0.0, 1.0), [0.0; 2]);
        let on = of.number("blink").rem_euclid(1.0) < 0.6;
        for (i, does) in self.does.iter().enumerate().filter(|_| shown > 0.0) {
            let numbers = &does.numbers;
            match does.what {
                What::Thick => thick = numbers[0].max(0.0),
                What::At => {
                    turn = libm::sincos(numbers.get(2).copied().unwrap_or(0.0).to_radians());
                    shift = if let [x, y, ..] = numbers[..] { [x, y] } else { [0.0; 2] };
                }
                _ => {}
            }
            let come = (shown * (n + 4.0) - i as f64).clamp(0.0, 4.0) / 4.0;
            let level = does.bright * come * if on || !does.blinks { 1.0 } else { 0.12 };
            if level <= 0.0 {
                continue;
            }
            let color = style.look.color(does.role);
            let ink = |level: f64| ink(color, level, at, "drawing");
            let (sin, cos) = turn;
            let points = numbers.as_chunks::<2>().0.iter().map(|[x, y]| {
                [
                    (x * cos - y * sin + shift[0]) * unit,
                    (x * sin + y * cos + shift[1]) * unit,
                ]
            });
            let points: Vec<P2> = points.collect();
            let wide = thick * of.number("thick") * 0.045 * style.size;
            let radius = || numbers[2].max(0.0) * unit;
            match does.what {
                What::Line | What::Loop => {
                    for Piece { line, closed, .. } in inside(&points, room, does.what == What::Loop) {
                        out.line(Layer::Text, &line, wide, closed, ink(level));
                        if style.halo > 0.0 {
                            let wide = wide + 0.4 * style.halo * style.size;
                            out.line(Layer::Halo, &line, wide, closed, ink(0.18 * level));
                        }
                    }
                }
                What::Area => {
                    let area = Area::new(&[points]).within(&whole);
                    out.area(Layer::Bars, &area, ink(0.35 * level));
                }
                What::Flow => {
                    for Piece { from, line, .. } in inside(&points, room, false) {
                        out.line(Layer::Bars, &line, 0.5 * wide, false, ink(0.25 * level));
                        let size = style.size;
                        for dash in dashes(&line, 0.28 * size, 0.3 * size, of.number("flow") * size - from) {
                            out.line(Layer::Text, &dash, 1.3 * wide, false, ink(level));
                        }
                    }
                }
                What::Circle if radius() > 0.0 => {
                    let round = (0..64).map(|i| {
                        let (sin, cos) = libm::sincos(TAU * f64::from(i) / 64.0);
                        plus(points[0], [radius() * cos, radius() * sin])
                    });
                    for Piece { line, closed, .. } in inside(&round.collect::<Vec<_>>(), room, true) {
                        out.line(Layer::Text, &line, wide, closed, ink(level));
                    }
                }
                What::Dot if radius() > 0.0 => {
                    let dot = disc(radius()).put(|p| plus(p, points[0]));
                    out.area(Layer::Bars, &dot.within(&whole), ink(level));
                }
                What::Text if !does.words.is_empty() => {
                    let [px, py] = [0, 1].map(|k| points[0][k].clamp(0.0, room[k]));
                    let free = room[0] - px;
                    if free < 0.02 * style.size {
                        continue; // it lies past the edge
                    }
                    let size = numbers[2].max(1e-3) * of.number("letters");
                    let words = style.fitted(&does.words, Ask { size, ..Ask::default() }, free)?;
                    let top = (py + 0.5 * words.high).clamp(words.high.min(room[1]), room[1]);
                    let put = put([at[0] + px, at[1] + top], (does.role, None), 1.0, "drawing");
                    words.write(
                        out,
                        style,
                        Put {
                            how: "fade",
                            level,
                            ..put
                        },
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// A map of lamps, one for each letter that is typed.
struct Lamps {
    map: Map,
    rows: Vec<Vec<char>>,
    columns: usize,
    step: f64,
    tall: f64,
}

impl Lamps {
    fn new(map: &Map, wide: f64) -> Result<Lamps> {
        let of = Of(map);
        let rows = of.text("rows").split('\n').take(MOST).map(|row| row.chars().collect());
        let rows: Vec<Vec<char>> = rows.collect();
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        ensure!(columns <= MOST, "A row has {MOST} lamps at the most");
        let step = wide / columns as f64;
        Ok(Lamps {
            map: map.clone(),
            rows,
            columns,
            step,
            tall: step * of.number("shape"),
        })
    }
}

impl Part for Lamps {
    fn high(&self) -> f64 {
        self.tall * self.rows.len() as f64
    }

    fn weight(&self) -> f64 {
        10.0
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let shown = of.shown(share);
        let gap = of.number("gap").clamp(0.0, 0.9);
        let wide = self.step * (1.0 - gap);
        let high = Some(self.tall - self.step * gap).filter(|high| *high > 0.0);
        let high = high.unwrap_or(self.tall * (1.0 - gap));
        let small = wide.min(high);
        let corner = match style.look.corner {
            "cut" | "two cut" => "cut",
            "round" | "scooped" => "round",
            _ => "square",
        };
        let line = (0.1 * small).min(0.03 * style.size);
        let (a, b) = (0.5 * wide, 0.5 * high);
        let full = outline(wide, high, corner, 0.22 * small);
        let frame = ring(&full, line).filled();
        let dot = outline(0.3 * small, 0.3 * small, "square", 0.0).filled();
        let cross = [
            [-a, line - b],
            [-a, -b],
            [line - a, -b],
            [a, b - line],
            [a, b],
            [a - line, b],
        ];
        let (full, cross) = (full.filled(), Area::new(&[cross.to_vec()]).filled());
        let on = of.number("blink").rem_euclid(1.0) < 0.6;
        let all = (self.rows.len() * self.columns) as f64;
        for (r, row) in self.rows.iter().enumerate() {
            for (c, sign) in row.iter().enumerate() {
                if sign.is_whitespace() || (r * self.columns + c) as f64 / all > shown {
                    continue;
                }
                let goes_out = || chance(&[3, of.number("seed") as u64, r as u64, c as u64]) < of.number("out");
                let out_now = matches!(sign, '#' | '+' | '*') && of.number("out") > 0.0 && goes_out();
                let sign = if out_now { 'o' } else { *sign };
                let role = match sign {
                    '!' => ("bad", None),
                    '+' => ("good", None),
                    '*' => ("gold", None),
                    _ => of.role(),
                };
                let (own, dim): (Rgb, _) = (style.color(role.0, role.1), style.look.dim);
                let at = [x + (c as f64 + 0.5) * self.step, y - (r as f64 + 0.5) * self.tall];
                let mut lamp = |layer, shape: &crate::shapes::text::area::Filled, color, level| {
                    let points = shape.place.iter().map(|p| lit(plus(*p, at), color, level));
                    out.on(layer).add(points, shape.triangles.iter().copied(), "lamp");
                };
                match sign {
                    '.' => lamp(Layer::Frame, &dot, dim, 0.8),
                    'o' | 'x' => {
                        lamp(Layer::Frame, &frame, dim, 0.6);
                        if sign == 'x' {
                            lamp(Layer::Frame, &cross, dim, 0.8);
                        }
                    }
                    '!' if !on => lamp(Layer::Frame, &frame, own, 0.6),
                    _ => lamp(Layer::Bars, &full, own, 1.0),
                }
            }
        }
        Ok(())
    }
}

/// Parts under one another, with a title and a frame of their own.
struct Group {
    map: Map,
    wide: f64,
    high: f64,
    left: f64,
    edge: f64,
    gap: f64,
    title: Option<Words>,
    parts: Vec<Box<dyn Part>>,
}

impl Group {
    fn new(style: &Style, map: &Map, wide: f64) -> Result<Group> {
        let of = Of(map);
        let padding = (of.number("padding") * style.size).min(0.45 * wide);
        let (left, edge) = match of.text("frame") {
            "none" => (0.0, 0.0),
            "side" => (padding, 0.0),
            _ => (padding, padding),
        };
        let inner = (wide - left - edge).max(0.1 * wide);
        let ask = Ask {
            size: of.number("size"),
            font: &style.look.title_font,
            ..Ask::default()
        };
        let title = Some(of.text("title").trim()).filter(|title| !title.is_empty());
        let title = title.map(|title| style.fitted(title, ask, inner)).transpose()?;
        let parts: Vec<_> = held(map)
            .iter()
            .map(|item| any(style, item, inner))
            .collect::<Result<_>>()?;
        let gap = of.number("gap") * style.size;
        let head = title.as_ref().map_or(0.0, |title| title.high);
        let rows = parts.len() + usize::from(title.is_some());
        let high = head + parts.iter().map(|part| part.high()).sum::<f64>() + gap * (rows.max(1) - 1) as f64;
        Ok(Group {
            high: (2.0 * edge + high).max(of.number("least") * style.size),
            map: map.clone(),
            wide,
            left,
            edge,
            gap,
            title,
            parts,
        })
    }

    /// How long the title takes, if there is one, and then each part.
    fn weights(&self) -> Vec<f64> {
        let title = self.title.iter().map(|title| title.many().max(4) as f64);
        title.chain(self.parts.iter().map(|part| part.weight())).collect()
    }
}

impl Part for Group {
    fn high(&self) -> f64 {
        self.high
    }

    fn weight(&self) -> f64 {
        self.weights().iter().sum::<f64>().max(1.0)
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let (wide, high, line) = (self.wide, self.high, 0.03 * style.size);
        let (color, come) = (of.color(style), (4.0 * share).min(1.0));
        match of.text("frame") {
            "none" => {}
            "side" => {
                let ink = ink(color, 0.7, [x + line, y], "group");
                out.line(Layer::Frame, &[[0.0, 0.0], [0.0, -high * come]], 2.0 * line, false, ink);
            }
            frame => {
                let corner = if style.look.corner == "scooped" {
                    "round"
                } else {
                    style.look.corner
                };
                let shape = outline(wide, high, corner, (0.4 * style.size).min(0.2 * high));
                let mut edge = ring(&shape, line);
                if frame == "corners" {
                    let a = (1.2 * style.size).min(0.3 * wide).min(0.3 * high);
                    let (b, c) = (0.5 * wide - a, 0.5 * high - a);
                    edge = edge
                        .without(&rect(-b, -high, b, high))
                        .without(&rect(-wide, -c, wide, c));
                }
                let at = [x + 0.5 * wide, y - 0.5 * high];
                out.area(Layer::Frame, &edge, ink(color, 0.55 * come, at, "group"));
            }
        }
        let mut shares = spread(&self.weights(), share, false).into_iter();
        let mut y = y - self.edge;
        if let Some(title) = &self.title {
            let role = if of.text("colour") == "dim" {
                ("main", None)
            } else {
                of.role()
            };
            let share = shares.next().unwrap_or(1.0);
            title.write(out, style, put([x + self.left, y], role, share, "group"))?;
            y -= title.high + self.gap;
        }
        for (part, share) in self.parts.iter().zip(shares) {
            if share > 0.0 {
                part.draw(out, style, [x + self.left, y], share)?;
            }
            y -= part.high() + self.gap;
        }
        Ok(())
    }
}
