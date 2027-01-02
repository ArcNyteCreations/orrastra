// SPDX-License-Identifier: GPL-3.0-or-later
//! What the cards tell about what they made: how much it is, how big, which data it has, how long it took, and a small picture.
//! All of it comes from jobs.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_core::{CardKind, Job, NodeCard};
use orrastra_geometry::{Bench, CELLS, Domain, First, Formula, Geometry, LightPicture, ValueKind};
use orrastra_nodes::light::front::InFront;
use orrastra_nodes::light::{Light, Shines};
use orrastra_nodes::sky::Sky;
use orrastra_nodes::{Data, Facts, Outcome, Results, Want, Wrong};
use orrastra_scene::{Name, Scene, Units, V3};
use orrastra_ui::{Quad, Sheet, rect};
use orrastra_view::{Small, Surfaces, reach, small};

use crate::side::{grouped, lengths_of, made_of, shown_unit};

/// So many cards are asked about at once.
pub const MOST: usize = 200;
/// How wide a pixel of a small picture is, in points.
pub const PICTURE: f32 = 1.0;

/// What is told about one node.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Info {
    /// For its card, no more than two lines.
    pub lines: Vec<String>,
    /// Everything there is to tell, for who rests the mouse there.
    pub all: String,
    /// What each output gives, in a few words.
    pub outputs: Vec<String>,
    pub took: Option<Duration>,
    /// The scene is further by now.
    pub old: bool,
}

#[derive(Default)]
pub struct Infos {
    pub all: HashMap<Name, Arc<Info>>,
    pub wrong: HashMap<Name, (Wrong, String)>,
    /// A node that took longer than this took much of the time.
    pub slow: Duration,
    /// The boxes around shapes, which take longer to find: of what, and what it was.
    boxes: HashMap<Name, (Data, Option<[V3; 2]>)>,
}

/// The first wire with geometry into a node: whose geometry it changes.
fn before<'a>(scene: &'a Scene, node: &str) -> Option<(&'a Name, usize)> {
    let kind = scene.kind(scene.nodes().get(node)?)?;
    let into = kind.inputs.iter().find(|i| *i.carries == *"geometry")?;
    let wire = scene.wires_in(node).find(|w| w.into == into.id && !w.muted())?;
    let from = scene.kind(scene.nodes().get(&wire.from)?)?;
    let at = from.outputs.iter().position(|o| o.id == wire.out)?;
    Some((&wire.from, at))
}

/// The geometry that a value is worked out on: the first that some node after it puts it on.
fn rows_for<'a>(scene: &'a Scene, node: &'a Name) -> Option<(&'a Name, usize)> {
    let (mut next, mut seen) = (vec![node], HashSet::new());
    while let Some(at) = next.pop() {
        if !seen.insert(at) || seen.len() > 200 {
            continue;
        }
        if at != node
            && let Some(found) = before(scene, at)
        {
            return Some(found);
        }
        next.extend(scene.wires_out(at).map(|w| &w.to));
    }
    None
}

fn gives(scene: &Scene, node: &str, what: &[&str]) -> bool {
    let kind = scene.nodes().get(node).and_then(|n| scene.kind(n));
    kind.is_some_and(|k| k.outputs.iter().any(|o| what.contains(&&*o.carries)))
}

/// What has to be known for these cards.
pub fn wants(scene: &Scene, cards: &[Arc<NodeCard>]) -> Vec<Want> {
    let mut all = HashSet::new();
    let want = |node: &Name, facts| Want {
        node: node.clone(),
        facts,
    };
    for card in cards {
        match card.kind {
            CardKind::Node => {
                all.insert(want(&card.id, true));
                all.extend(before(scene, &card.id).map(|(from, _)| want(from, true)));
                if gives(scene, &card.id, &["value"]) {
                    all.extend(rows_for(scene, &card.id).map(|(from, _)| want(from, false)));
                }
                if card.picture && !card.folded {
                    all.insert(want(&card.id, false));
                }
            }
            CardKind::Group | CardKind::Frame => {
                let inside = scene.nodes_within(&card.id);
                all.extend(inside.iter().take(MOST).map(|node| want(node, true)));
            }
            CardKind::Inputs | CardKind::Outputs => {}
        }
    }
    all.into_iter().collect()
}

impl Infos {
    pub fn of(
        scene: &Scene,
        results: &Results,
        cards: &[Arc<NodeCard>],
        units: &Units,
        old: &Infos,
        job: &Job,
    ) -> Result<Infos> {
        let mut new = Infos::default();
        let outcome = |node: &Name, facts| {
            results.all.get(&Want {
                node: node.clone(),
                facts,
            })
        };
        let all: Vec<Duration> = results.all.values().filter_map(|o| o.took).collect();
        new.slow = Duration::from_millis(30).max(all.iter().sum::<Duration>() / 4);
        for (node, wrong) in results.wrong.iter() {
            new.wrong.insert(node.clone(), (wrong.clone(), in_words(scene, wrong)));
        }
        for card in cards {
            job.check()?;
            if card.kind != CardKind::Node {
                let within = scene.nodes_within(&card.id);
                let took = within.iter().filter_map(|n| outcome(n, true)?.took);
                let took = took.reduce(|a, b| a + b);
                let last = card.outputs.first().and_then(|plug| {
                    let kind = scene.kind(scene.nodes().get(&plug.node)?)?;
                    let at = kind.outputs.iter().position(|o| o.id == plug.socket)?;
                    Some((outcome(&plug.node, true)?, at))
                });
                let mut info = Info::default();
                if let Some((outcome, at)) = last {
                    let data = outcome.data.as_ref().and_then(|d| d.get(at));
                    info = data.map(|d| told(d, None, None, None, units)).unwrap_or_default();
                    info.old = outcome.old;
                }
                info.took = took;
                new.all.insert(card.id.clone(), info.into());
                continue;
            }
            let Some(Outcome {
                data: Some(data),
                old: is_old,
                took,
                ..
            }) = outcome(&card.id, true)
            else {
                continue;
            };
            let had =
                before(scene, &card.id).and_then(|(from, at)| match outcome(from, true)?.data.as_ref()?.get(at)? {
                    Data::Facts(facts) => Some(facts.clone()),
                    _ => None,
                });
            let rows = || {
                let (from, at) = rows_for(scene, &card.id)?;
                match outcome(from, false)?.data.as_ref()?.get(at)? {
                    Data::Geometry(geometry) => Some(geometry.clone()),
                    _ => None,
                }
            };
            let mut info = Info::default();
            for data in data.iter() {
                let mut around = None;
                if let Data::Field(shape) = data {
                    let same = |d: &Data| matches!(d, Data::Field(s) if Arc::ptr_eq(s, shape));
                    around = match old.boxes.get(&card.id).filter(|(d, _)| same(d)) {
                        Some((_, known)) => *known,
                        None => reach(data),
                    };
                    new.boxes.insert(card.id.clone(), (data.clone(), around));
                }
                let rows = if matches!(data, Data::Value(_)) { rows() } else { None };
                let one = told(data, had.as_deref(), rows.as_deref(), around, units);
                if info.lines.is_empty() {
                    (info.lines, info.all) = (one.lines, one.all);
                }
                info.outputs.extend(one.outputs);
            }
            (info.took, info.old) = (*took, *is_old);
            if let Some(took) = took {
                info.all += &format!("\nTook {}", time(*took));
            }
            new.all.insert(card.id.clone(), info.into());
        }
        Ok(new)
    }
}

/// Why there is no result, with the names people see.
pub fn in_words(scene: &Scene, wrong: &Wrong) -> String {
    match wrong {
        Wrong::Waits(id) => format!("Waits for {}", scene.title(id)),
        _ => wrong.to_string(),
    }
}

/// 12 ms, 1.4 s
pub fn time(took: Duration) -> String {
    let ms = took.as_secs_f64() * 1000.0;
    match ms {
        ..0.095 => "under 0.1 ms".into(),
        ..9.95 => format!("{ms:.1} ms"),
        ..999.5 => format!("{ms:.0} ms"),
        ..59_950.0 => format!("{:.1} s", ms / 1000.0),
        _ => format!("{:.1} min", ms / 60_000.0),
    }
}

/// 340 KB, 1.2 GB
fn bytes(many: u64) -> String {
    let mut x = many as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if x < 1000.0 {
            return if unit == "bytes" || x >= 100.0 {
                format!("{x:.0} {unit}")
            } else {
                format!("{x:.1} {unit}")
            };
        }
        x /= 1000.0;
    }
    format!("{x:.1} TB")
}

/// What a sky gives.
fn said_of_sky(sky: &Sky) -> String {
    let size = |picture: &LightPicture| picture.size().map(|n| n.to_string()).join(" x ");
    match (&sky.picture, &sky.sun) {
        (_, Some(sun)) => {
            let high = sun.to[2].clamp(-1.0, 1.0).asin().to_degrees();
            let round = sun.to[0].atan2(sun.to[1]).to_degrees().rem_euclid(360.0);
            format!("A sky with its sun {high:.1}° high, at {round:.1}° on the compass")
        }
        (Some(picture), _) if picture.is_fine() => "A sky without its sun".into(),
        (Some(picture), _) if sky.is_dim => {
            format!(
                "A sky of {}. Its file holds nothing brighter than white paper, so it lights weakly",
                size(picture)
            )
        }
        (Some(picture), _) => format!("A sky of {}", size(picture)),
        (None, _) => "A sky of one color".into(),
    }
}

/// What a light gives.
fn said(light: &Light, in_front: &InFront) -> String {
    let unit = if matches!(light.shape, Shines::Sun { .. }) {
        "W/m²"
    } else {
        "W"
    };
    let round = |x: f64, by: f64| (x * by).round() / by;
    let watts = light.with(in_front.profile.as_ref()).watts();
    let mut said = format!("A light of {} {unit}", round(watts, 1e3));
    if let Some(profile) = &in_front.profile {
        said += &format!(". The lamp of its IES file gives {} lm", profile.lumens.round());
    }
    let stops = light.gel_takes();
    if stops > 0.005 {
        said += &format!(". Its gel takes {} stops", round(stops, 1e2));
    }
    said
}

fn told(data: &Data, had: Option<&Facts>, rows: Option<&Geometry>, around: Option<[V3; 2]>, units: &Units) -> Info {
    let unit = shown_unit(units, "m");
    match data {
        Data::Camera(chain) => brief(match chain.len() {
            1 => "A camera".into(),
            many => format!("A camera of {many} steps"),
        }),
        Data::CameraPath(path) => brief(match path.notes.is_empty() {
            true => "A camera".into(),
            false => path.notes.join("\n"),
        }),
        Data::Light(light) => brief(said(&light.0, &light.1)),
        Data::Sky(sky) => brief(said_of_sky(sky)),
        Data::Smoke(smoke) => brief(format!(
            "Smoke of {} cells, {} in memory",
            smoke.bricks.bricks().map(|n| (n * CELLS).to_string()).join(" x "),
            bytes(smoke.bricks.bytes() as u64)
        )),
        Data::Fog(fog) => brief(match fog.sees() {
            Some(far) => format!("Fog that one sees {} through", crate::overlays::length(far)),
            None => "No fog".into(),
        }),
        Data::Facts(facts) => {
            let much = made_of(facts);
            let size = facts.bounds.map(|b| lengths_of(b.map(|p| p.map(f64::from)), &unit));
            let mut all = vec![much.clone()];
            all.extend(size.clone());
            if facts.corners > 0 {
                all.push(format!("{} corners", grouped(facts.corners)));
            }
            all.push(format!("{} in memory", bytes(facts.bytes)));
            let mut news = vec![];
            for one in &facts.attributes {
                let was = had.and_then(|h| {
                    h.attributes
                        .iter()
                        .find(|a| (&a.name, a.domain, a.group) == (&one.name, one.domain, one.group))
                });
                let sign = match (had, was) {
                    (None, _) => "",
                    (_, None) => "+",
                    (_, Some(was)) if was.sum != one.sum => "~",
                    _ => "",
                };
                let of = match one.domain {
                    Domain::Point => "points",
                    Domain::Corner => "corners",
                    Domain::Face => "faces",
                    Domain::Whole => "all of it",
                };
                let how = match sign {
                    "+" => ", new",
                    "~" => ", changed",
                    _ => "",
                };
                let what = if one.group { "a group of" } else { "on" };
                all.push(format!("{}: {what} {of}{how}", one.name));
                if !sign.is_empty() && !(sign == "~" && *one.name == *"P" && facts.points == 0) {
                    news.push(format!("{sign}{}", one.name));
                }
            }
            let gone = had.iter().flat_map(|h| &h.attributes);
            let gone = gone.filter(|a| {
                !facts
                    .attributes
                    .iter()
                    .any(|b| (&a.name, a.domain, a.group) == (&b.name, b.domain, b.group))
            });
            news.extend(gone.map(|a| format!("-{}", a.name)));
            let mut second: Vec<String> = size.into_iter().collect();
            if !news.is_empty() {
                second.push(news.join(" "));
            }
            Info {
                lines: vec![much.clone(), second.join("   ")],
                all: all.join("\n"),
                outputs: vec![much],
                ..Info::default()
            }
        }
        Data::Field(shape) => {
            let size = around.map(|b| lengths_of(b, &unit));
            let what = match shape.many() {
                0 => "Nothing".to_owned(),
                1 => "1 solid".to_owned(),
                many => format!("{} solids", grouped(many)),
            };
            let all = [Some(format!("{what}, as a shape without points")), size.clone()];
            Info {
                all: all.into_iter().flatten().collect::<Vec<_>>().join("\n"),
                lines: vec![what.clone(), size.unwrap_or_default()],
                outputs: vec![what],
                ..Info::default()
            }
        }
        Data::Value(formula) => {
            let (short, long) = value(formula, rows);
            Info {
                lines: vec![short.clone()],
                all: long,
                outputs: vec![short],
                ..Info::default()
            }
        }
        Data::Matrix(_) => brief("A place, a rotation and a scale".into()),
        Data::Shader(shader) => brief(match shader.parts.len() {
            0 => String::new(),
            1 => "One surface".into(),
            many => format!("{many} surfaces, mixed"),
        }),
        Data::Texture(_) => brief("A texture for paint".into()),
        Data::Layers(layers) => brief(match layers.0.len() {
            1 => "One layer of paint".into(),
            many => format!("{many} layers of paint"),
        }),
        Data::Text(text) => {
            let first = text.lines().next().unwrap_or_default();
            let mut info = brief(format!("\"{first}\""));
            info.all = text.to_string();
            info
        }
        Data::Bundle(all) => {
            let names: Vec<&str> = all.iter().map(|(name, _)| &**name).collect();
            match names.is_empty() {
                true => brief("Nothing in it".into()),
                false => brief(names.join(", ")),
            }
        }
        Data::Lost(what) => brief(format!("{what} is missing")),
        Data::Geometry(_) | Data::Objects(_) | Data::Zone(_) | Data::Nothing => brief(String::new()),
    }
}

/// What needs no more than one line.
fn brief(text: String) -> Info {
    Info {
        lines: if text.is_empty() { vec![] } else { vec![text.clone()] },
        all: text.clone(),
        outputs: vec![text],
        ..Info::default()
    }
}

/// A value in a few words, and in more: the number itself, or what it goes from and to where it is another one for each point.
fn value(formula: &Formula, rows: Option<&Geometry>) -> (String, String) {
    const SOME: usize = 4096;
    let size = formula.size();
    let one = |x: f32| match formula.kind() {
        ValueKind::Yes => if x != 0.0 { "yes" } else { "no" }.to_owned(),
        _ => {
            let text = format!("{x:.4}");
            let text = if text.contains('.') {
                text.trim_end_matches('0').trim_end_matches('.')
            } else {
                &text
            };
            if text == "-0" { "0".into() } else { text.to_owned() }
        }
    };
    let several = |all: &[f32]| all.iter().map(|x| one(*x)).collect::<Vec<_>>().join(", ");
    let (made, reads) = match formula.first(rows, SOME) {
        Ok(First::Same(made)) => {
            let text = several(&made);
            return (text.clone(), format!("{text}\nThe same everywhere"));
        }
        Ok(First::Each(made, reads)) => (made, reads),
        Err(_) => (None, vec![]), // it was thrown away to make room, and comes back
    };
    let from = match reads[..] {
        [] => String::new(),
        _ => format!(", made from {}", reads.join(", ")),
    };
    let Some(made) = made else {
        return ("varies".into(), format!("Another value for each point{from}"));
    };
    let many = made.len() / size.max(1);
    let ends = |pick: fn(f32, f32) -> f32, from: f32| -> Vec<f32> {
        let end = |k: usize| made.iter().skip(k).step_by(size).copied().fold(from, pick);
        (0..size).map(end).collect()
    };
    if many == 0 {
        return ("no points".into(), format!("Another value for each point{from}"));
    }
    let (low, high) = (ends(f32::min, f32::INFINITY), ends(f32::max, f32::NEG_INFINITY));
    let text = if size == 1 {
        format!("{} to {}", one(low[0]), one(high[0]))
    } else {
        format!("({}) to ({})", several(&low), several(&high))
    };
    let long = format!(
        "{text}\nAnother value for each point{from}\nThis is what the first {} have",
        grouped(many as u64)
    );
    (text, long)
}

/// Small pictures of what nodes made.
#[derive(Default)]
pub struct Pictures(HashMap<Name, Taken>);

/// A picture, and what it is of.
#[derive(Clone)]
struct Taken {
    of: Data,
    wide: usize,
    sheet: Option<Arc<Sheet>>,
}

impl Pictures {
    /// None when there is none yet. No sheet in it: it can't be shown so small.
    pub fn get(&self, node: &str) -> Option<Option<&Arc<Sheet>>> {
        self.0.get(node).map(|t| t.sheet.as_ref())
    }

    /// What the view has got ready is in `beside`.
    pub fn of(
        results: &Results,
        cards: &[Arc<NodeCard>],
        beside: &Surfaces,
        old: &Pictures,
        bench: &Bench,
    ) -> Result<Pictures> {
        let mut new = Pictures::default();
        let shown = cards
            .iter()
            .filter(|c| c.picture && !c.folded && c.kind == CardKind::Node);
        for card in shown {
            let want = Want {
                node: card.id.clone(),
                facts: false,
            };
            let data = results.all.get(&want).and_then(|o| o.data.as_ref());
            let shape = |d: &&Data| matches!(d, Data::Field(_) | Data::Geometry(_));
            let before = old.0.get(&card.id);
            let Some(data) = data.and_then(|d| d.iter().find(shape)) else {
                if let Some(before) = before {
                    new.0.insert(card.id.clone(), before.clone());
                }
                continue;
            };
            let same = |a: &Data, b: &Data| match (a, b) {
                (Data::Field(a), Data::Field(b)) => Arc::ptr_eq(a, b),
                (Data::Geometry(a), Data::Geometry(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            let [wide, tall] = [card.width - 16.0, card.picture_height()].map(|x| (x / PICTURE) as usize);
            let taken = match before.filter(|b| b.wide == wide && same(&b.of, data)) {
                Some(before) => before.clone(),
                None => Taken {
                    of: data.clone(),
                    wide,
                    sheet: small(data, [wide, tall], beside, bench)?.map(|s| Arc::new(sheet(&s))),
                },
            };
            new.0.insert(card.id.clone(), taken);
        }
        Ok(new)
    }
}

/// A picture as rows of small blocks, as many pixels in one as have the same color.
fn sheet(small: &Small) -> Sheet {
    let mut quads = vec![];
    for (y, row) in small.pixels.chunks(small.wide).enumerate() {
        let mut x = 0;
        for run in row.chunk_by(|a, b| a == b) {
            if let Some([r, g, b]) = run[0] {
                let color = orrastra_ui::Color::hex(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b));
                let at = [x as f32 * PICTURE, y as f32 * PICTURE];
                quads.push(Quad::plain(
                    rect(at[0], at[1], run.len() as f32 * PICTURE, PICTURE),
                    color,
                ));
            }
            x += run.len();
        }
    }
    Sheet { quads }
}
