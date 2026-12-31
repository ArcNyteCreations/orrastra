// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws pictures of the scene for AI programs. They have a way to the graphics card of their own, for as long as one takes, so
//! the window draws on meanwhile, and an AI can look from where the person doesn't.

use std::cmp::Ordering::Equal;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use orrastra_core::ai::{Shot, Shown as AiPicture};
use orrastra_core::{CardMemory, Desk, Job, Jobs, Urgency};
use orrastra_geometry::Bench;
use orrastra_gpu::{Card, Turns};
use orrastra_nodes::{Engine, Wrong};
use orrastra_scene::{Map, Name, Value};
use orrastra_view::{Part, Parts, Shown, Surfaces, Viewer};

use crate::view::eye_of;

/// How long shapes may take that are not worked out yet. After that the picture says what is missing.
const PATIENCE: Duration = Duration::from_secs(20);
/// Rows and columns of the rays that tell what is where in the picture, and how many shapes all of them may be tried on.
const RAYS: [usize; 2] = [16, 24];
/// What none of them met gets so many of its own each way, over the place it takes in the picture.
const CLOSER: usize = 5;
const TRIES: usize = 40_000_000;
/// Objects that are named.
const NAMED: usize = 40;
/// The picture comes in so many parts, so the window's own have not long to wait.
const STRIPS: u32 = 8;

/// Gives AI programs eyes. `card` is the name of the one the window draws on.
pub fn open(desk: &Desk, card: &Arc<Mutex<String>>) {
    let (engine, jobs, memory) = (desk.engine().clone(), desk.jobs().clone(), desk.card_memory().clone());
    let (card, one) = (card.clone(), Mutex::new(()));
    desk.ai().eyes(move |shot| {
        let _one = one.lock().unwrap_or_else(PoisonError::into_inner);
        let card = card.lock().unwrap_or_else(PoisonError::into_inner).clone();
        look(&engine, &jobs, (&card, &memory), shot)
    });
}

/// Does something with shapes in a job, and waits for it.
fn worked<T: Send + 'static>(
    engine: &Engine,
    jobs: &Jobs,
    what: impl FnOnce(&Bench) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (send, made) = channel();
    let after = move |made| drop(send.send(made));
    let engine = engine.clone();
    let work = move |job: &Arc<Job>| what(&engine.bench(job));
    jobs.start("AI surfaces", "Drawing for an AI", Urgency::Panel, work, after);
    made.recv()?
}

fn look(engine: &Engine, jobs: &Jobs, (card, memory): (&str, &Arc<CardMemory>), shot: &Shot) -> Result<AiPicture> {
    static VERSION: AtomicU64 = AtomicU64::new(1);
    let (scene, time) = (&shot.state.scene, shot.time);
    let ask = |many: bool| {
        let version = VERSION.fetch_add(1, Ordering::Relaxed);
        let wants = move |scene: &_| if many { Parts::wants(scene, time) } else { vec![] };
        engine.want("AI", version, scene, time, Urgency::Panel, wants);
        version
    };
    let (version, began) = (ask(true), Instant::now());
    let results = loop {
        let results = engine.results("AI");
        if results.version == version && (results.done || began.elapsed() > PATIENCE) {
            break results;
        }
        ensure!(
            began.elapsed() < 2 * PATIENCE,
            "Orrastra has too much to do to draw a picture now"
        );
        std::thread::sleep(Duration::from_millis(2));
    };
    let mut surfaces = Arc::new(Surfaces::default());
    let parts_of = |surfaces: &Arc<Surfaces>| {
        let (scene, results, surfaces) = (scene.clone(), results.clone(), surfaces.clone());
        worked(engine, jobs, move |bench| {
            Parts::of(&scene, version, time, &results, &surfaces, &Parts::default(), bench)
        })
    };
    let mut parts = parts_of(&surfaces);
    ask(false); // nobody needs to hold them any longer
    // some shapes are drawn as a mesh, which gets finer step by step. Out of time, a rough one will do
    while let Ok(rough) = &parts
        && surfaces.lack(rough, true)
        && began.elapsed() < PATIENCE
    {
        let (old, of) = (surfaces.clone(), rough.clone());
        surfaces = Arc::new(worked(engine, jobs, move |bench| old.more(&of, bench))?);
        parts = parts_of(&surfaces);
    }
    let parts = parts?;

    let size = shot.size;
    let wide = f64::from(size[0]) / f64::from(size[1]);
    let mut camera = shot.camera;
    let on = |object: &Name| shot.on.is_empty() || shot.on.contains(object);
    if shot.framed {
        let room = [[0.0; 2], [0.9 * wide, 0.9]];
        if let Some((low, high)) = Parts::bounds(parts.all.iter().filter(|p| on(&p.object))) {
            camera.frame(low, high, room);
        } else if let Some(empty) = parts.empties.iter().find(|e| on(&e.object)) {
            camera.frame(empty.frame.at, empty.frame.at, room);
        }
    }

    let called = |id: &Name| match scene.objects().get(id).and_then(|o| o.label().cloned()) {
        Some(label) if label != *id => format!("{label} ({id})"),
        _ => id.to_string(),
    };
    let mut hits: HashMap<&Name, (usize, [f64; 2])> = HashMap::new();
    let less = ((RAYS[0] * RAYS[1] * parts.all.len()) as f64 / TRIES as f64)
        .sqrt()
        .max(1.0);
    let [rows, columns] = RAYS.map(|n| ((n as f64 / less) as usize).max(3));
    let near = camera.wide(1.0 / rows as f64); // a line or a point is seen from the ray that goes nearest to it
    for (row, column) in (0..rows).flat_map(|r| (0..columns).map(move |c| (r, c))) {
        let [x, y] = [(column, columns), (row, rows)].map(|(i, n)| (i as f64 + 0.5) / n as f64);
        let [from, way] = camera.ray([(x * 2.0 - 1.0) * wide, 1.0 - y * 2.0]);
        if let Some((_, part)) = parts.hit_of(from, way, near, |_| true) {
            let (many, at) = hits.entry(&part.object).or_default();
            *many += 1;
            *at = [at[0] + x, at[1] + y];
        }
    }
    let all = (rows * columns) as f64;
    let mut seen: HashMap<&Name, (f64, [f64; 2])> = hits
        .into_iter()
        .map(|(id, (many, at))| (id, (many as f64 / all, at.map(|x| x / many as f64))))
        .collect();
    // It happened: the legs of a table and a far row of cubes were in the picture, but between the rays
    let eye = eye_of(&camera);
    let edge = [wide, 1.0];
    let missed = parts.all.iter().filter(|part| !seen.contains_key(&part.object));
    let mut missed: Vec<_> = missed
        .filter_map(|part| {
            let [low, high] = eye.bounds(part)?;
            let low: [f64; 2] = std::array::from_fn(|i| low[i].max(-edge[i]));
            let long: [f64; 2] = std::array::from_fn(|i| high[i].min(edge[i]) - low[i]);
            (long[0] >= 0.0 && long[1] >= 0.0).then_some((part, low, long))
        })
        .collect();
    let first =
        |(part, _, long): &(&Arc<Part>, [f64; 2], [f64; 2])| (shot.on.contains(&part.object), long[0] * long[1]);
    missed.sort_by(|a, b| first(b).partial_cmp(&first(a)).unwrap_or(Equal));
    let each = CLOSER * CLOSER;
    let pixel = 1.0 / f64::from(size[1]);
    for (part, low, long) in missed.into_iter().take(TRIES / each / parts.all.len().max(1)) {
        let slack = camera.wide((long[0].max(long[1]) / (2 * CLOSER) as f64).max(pixel));
        let (mut many, mut at) = (0, [0.0; 2]);
        for i in 0..each {
            let step = [i % CLOSER, i / CLOSER].map(|i| (i as f64 + 0.5) / CLOSER as f64);
            let place: [f64; 2] = std::array::from_fn(|k| low[k] + long[k] * step[k]);
            let [from, way] = camera.ray(place);
            if parts
                .hit_of(from, way, slack, |_| true)
                .is_some_and(|(_, hit)| hit.object == part.object)
            {
                many += 1;
                at = [at[0] + (place[0] / wide + 1.0) / 2.0, at[1] + (1.0 - place[1]) / 2.0];
            }
        }
        if many > 0 {
            let share = long[0] * long[1] / (4.0 * wide) * many as f64 / each as f64;
            seen.insert(&part.object, (share, at.map(|x| x / many as f64)));
        }
    }
    let is_seen: HashSet<&Name> = seen.keys().copied().collect();
    let mut seen: Vec<_> = seen.into_iter().collect();
    seen.sort_by(|(a, (more, _)), (b, (less, _))| less.total_cmp(more).then_with(|| a.cmp(b)));
    let many = seen.len();
    let round = |x: f64| (x * 100.0).round() / 100.0;
    let seen = seen.into_iter().take(NAMED).map(|(id, (share, at))| {
        let at = at.map(|x| Value::from(round(x)));
        let part = ("part_of_picture", ((share * 1e4).round() / 1e4).into());
        let one = [
            ("object", called(id).as_str().into()),
            part,
            ("at", Value::List(at.into())),
        ];
        Value::Map(one.into_iter().map(|(n, v)| (n.into(), v)).collect())
    });
    let mut about = Map::default();
    about.set("seen", Value::List(seen.collect()));
    if many > NAMED {
        about.set("more_seen", ((many - NAMED) as f64).into());
    }
    // what was asked for and is not there says why, or an AI believes the picture
    let why = |id: &Name| {
        let Some(part) = parts.places.get(id).map(|i| &parts.all[*i as usize]) else {
            return match parts.empties.iter().any(|e| e.object == *id) {
                true => "has no shape",
                false if scene.objects().get(id).is_some_and(|o| o.node().is_some()) => "hidden, or not worked out",
                false => "hidden",
            };
        };
        let middle = Parts::bounds([part].into_iter());
        let middle = middle.map(|(low, high)| std::array::from_fn(|i| (low[i] + high[i]) / 2.0));
        let [x, y, far] = camera.place(middle.unwrap_or_default());
        match far > 0.0 && x.abs() < wide && y.abs() < 1.0 {
            true => "covered by others, or too small to tell",
            false => "outside the picture",
        }
    };
    let missing: Map = shot
        .on
        .iter()
        .take(NAMED)
        .filter(|id| !is_seen.contains(id))
        .map(|id| (called(id).as_str().into(), why(id).into()))
        .collect();
    if !missing.is_empty() {
        about.set("not_seen", Value::Map(missing));
    }
    if !results.done {
        about.set(
            "unfinished",
            "Some shapes are still worked out and missing here. Look again later".into(),
        );
    }
    let failed = results.wrong.iter().filter_map(|(node, wrong)| match wrong {
        Wrong::Failed(why) | Wrong::NotYet(why) => Some((node.clone(), Value::Text(why.clone()))),
        Wrong::NotMade(_) => Some((node.clone(), Value::Text(wrong.to_string().into()))),
        Wrong::Waits(_) => None,
    });
    let failed: Map = failed.take(NAMED).collect();
    if !failed.is_empty() {
        about.set("nodes_that_fail", Value::Map(failed));
    }

    let shown = Shown {
        parts: parts.clone(),
        picked: [].into(),
        active: None,
        eye: eye_of(&camera),
        colors: shot.colors,
        grid: true,
        axes: true,
        xray: None,
        hidden: Arc::default(),
        hover: None,
        rendering: None,
    };
    let card = Arc::new(Card::open_named(None, card)?);
    let (mut turns, mut viewer) = (Turns::new(&card)?, Viewer::new(&card, jobs, memory.share())?);
    let (began, mut strip) = (Instant::now(), 0);
    while strip < STRIPS {
        let mut work = turns.begin(PATIENCE)?.context("The graphics card is too busy")?;
        viewer.draw_part(&mut work, 0, &shown, size, [strip, STRIPS], "part of the view")?;
        work.send()?;
        // the first one is drawn again until all shapes are on the card
        if strip > 0 || !viewer.waits() || began.elapsed() > PATIENCE {
            strip += 1;
        }
    }
    let pixels = viewer.picture(0).context("Nothing was drawn")?.read(&mut turns)?;
    let pixels: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut png = vec![];
    let mut writer = png::Encoder::new(&mut png, size[0], size[1]);
    writer.set_color(png::ColorType::Rgb);
    writer.set_depth(png::BitDepth::Eight);
    writer.write_header()?.write_image_data(&pixels)?;
    Ok(AiPicture { png, about })
}
