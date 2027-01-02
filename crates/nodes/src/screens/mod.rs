// SPDX-License-Identifier: GPL-3.0-or-later
//! Glowing screens that stand in the scene: Window, and the parts that are laid out in it. Each is worked out as sheets of light, which
//! Energy Surface makes shine.
//!
//! A part shows by itself too, and carries a note of what it is. A window reads the notes and lays the parts out again at its own width.
//! A geometry without one, or one that was changed after its note was written, stands in the window as it is.

mod activity;
mod frame;
mod icons;
mod looks;
mod opening;
mod parts;
mod sheets;
mod writing;

use std::f64::consts::TAU;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_geometry::vector::{cross, long, unit};
use orrastra_geometry::{Column, Cuts, Domain, Formula, Geometry, Math, ValueKind};
use orrastra_scene::{Map, Value};

use self::frame::{Frame, apart, built, settle};
use self::looks::Look;
use self::parts::{Item, Of, part};
use self::sheets::{LAYERS, P3, Sheet, Sheets, Stands};
use self::writing::{Pens, Style, chance};
use crate::values::{filled, typed};
use crate::{Call, Data, NodeCode, Reads, Sort};

/// The attribute with the note: a text for the whole of a geometry.
const NOTE: &str = "window_item";
/// How wide a part is that stands by itself.
const ALONE: f64 = 0.5;

const fn of(of: &'static str, reads: &'static [Reads], work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        of,
        version: 1,
        reads,
        sort: Sort::Rows,
        work,
    }
}

pub(crate) const CODES: &[NodeCode] = &[
    of(
        "window",
        &[
            Reads::File("font"),
            Reads::File("title_font"),
            Reads::TimeUnless0("start"),
            Reads::TimeUnless0("close"),
            Reads::TimeUnless0("flicker"),
            Reads::TimeUnless0("hover"),
            Reads::TimeUnless0("scan_lines"),
        ],
        window,
    ),
    of("window_bar", &[], |call| alone(call, |_| Ok(()))),
    of("window_buttons", &[], |call| alone(call, |_| Ok(()))),
    of("window_columns", &[], |call| alone(call, |map| hold(call, map))),
    of(
        "window_drawing",
        &[Reads::TimeUnless0("speed"), Reads::Past(&["speed", "flow", "blinks"])],
        |call| {
            alone(call, |map| {
                fill(call, map, "drawing")?;
                let [flow, blink] = ran(call, ["flow", "blinks"]);
                map.set("flow", flow.into());
                map.set("blink", blink.into());
                Ok(())
            })
        },
    ),
    of(
        "window_graph",
        &[
            Reads::TimeUnless0("speed"),
            Reads::Past(&["speed", "value", "amount", "rate"]),
        ],
        |call| alone(call, |map| past(call, map)),
    ),
    of("window_group", &[], |call| alone(call, |map| hold(call, map))),
    of("window_icon", &[], |call| alone(call, |_| Ok(()))),
    of(
        "window_lamps",
        &[Reads::TimeUnless0("speed"), Reads::Past(&["speed", "blinks"])],
        |call| {
            alone(call, |map| {
                let blinks = Of(map).text("rows").contains('!');
                let [blink] = ran(call, ["blinks"]);
                map.set("blink", if blinks { blink } else { 0.0 }.into());
                Ok(())
            })
        },
    ),
    of("window_line", &[], |call| alone(call, |_| Ok(()))),
    of("window_list", &[], |call| alone(call, |map| fill(call, map, "rows"))),
    of(
        "window_log",
        &[Reads::TimeUnless0("speed"), Reads::Past(&["speed"])],
        |call| {
            alone(call, |map| {
                fill(call, map, "rows")?;
                map.set("time", added(call).into());
                Ok(())
            })
        },
    ),
    of("window_text", &[Reads::File("font")], |call| {
        alone(call, |map| fill(call, map, "text"))
    }),
];

/// A value that is the same everywhere, as a part has one of it.
fn one<const N: usize>(value: &Formula, what: &str) -> Result<[f64; N]> {
    value.check()?;
    let all = value.everywhere().with_context(|| {
        format!(
            "{what} changes from point to point, and a window stands in one place. Read one point with Sample Index"
        )
    })?;
    let all: [f64; N] = std::array::from_fn(|k| all.get(k).map_or(0.0, |x| f64::from(*x)));
    ensure!(all.iter().all(|x| x.is_finite()), "{what} is no number");
    Ok(all)
}

/// The number that is wired in, or the one that is typed with all of its digits.
fn number(call: &Call, id: &str) -> Result<f64> {
    match is_wired(call, id) {
        true => Ok(one::<1>(&call.value(id), id)?[0]),
        false => Ok(call.number(id)),
    }
}

/// A part by itself, with the note. `change` puts what comes by wires, or hangs on the time, into its settings.
fn alone(call: &Call, change: impl FnOnce(&mut Map) -> Result<()>) -> Result<Vec<Data>> {
    let mut map = Map::default();
    for (setting, value) in call.kind.settings.iter().zip(call.settings) {
        let value = match value {
            value if !is_input(call, &setting.id) => value.clone(),
            // what a person typed in one line
            Value::Text(text) => match call.texts(&setting.id).next() {
                Some(text) => Value::Text((&**text).into()),
                None => Value::Text((&*typed(text)).into()),
            },
            _ => number(call, &setting.id)?.into(),
        };
        map.set(&setting.id, value);
    }
    change(&mut map)?;
    let style = Style {
        look: Look::of("modern"),
        size: 0.045,
        halo: 0.25,
        writing: "letters".into(),
        pens: Rc::new(Pens::new(call)),
    };
    let item = Item::Part(call.kind.id.to_string(), map.clone());
    let made = part(&style, &item, ALONE)?;
    let mut sheets = Sheets::default();
    made.draw(&mut sheets, &style, [-0.5 * ALONE, 0.5 * made.high()], 1.0)?;
    settle(&mut sheets, 0.003);
    let mut all = Sheet::default();
    sheets.of.into_iter().for_each(|sheet| all.join(sheet));
    let mut made = all.geometry(call.bench)?;
    let mut note = Map::default();
    note.set("kind", Value::Text((&*call.kind.id).into()));
    note.set("is", Value::Map(map));
    note.set("of", Value::Text(sum(&made)?.into()));
    let note: Arc<str> = Value::Map(note).write_short().into();
    made.whole.set(
        NOTE,
        Column::texts(call.bench, &Cuts::even(1), move |_| Ok(vec![note.clone()]))?,
    );
    Ok(vec![made.into()])
}

fn is_input(call: &Call, id: &str) -> bool {
    call.kind.inputs.iter().any(|input| *input.id == *id)
}

fn is_wired(call: &Call, id: &str) -> bool {
    is_input(call, id) && call.any(id).is_some()
}

/// Known by where all of its points are.
fn sum(of: &Geometry) -> Result<String> {
    let place = of.points.get("P").map(|place| place.all::<f32>()).transpose()?;
    let sum = blake3::hash(bytemuck::cast_slice(&place.unwrap_or_default()));
    Ok(sum.to_hex()[..16].into())
}

/// What the note of a geometry says it is.
fn noted(of: &Geometry) -> Option<[Value; 2]> {
    let note = of.whole.get(NOTE)?.all_texts().ok()?;
    let Value::Map(note) = Value::read(note.first()?).ok()? else {
        return None;
    };
    let kind = note.get("kind")?;
    let known = kind.text().is_some_and(|kind| CODES.iter().any(|code| code.of == kind));
    let is = note.get("is").filter(|is| is.map().is_some())?;
    let same = note.text("of").map(|sum| sum.to_string()) == sum(of).ok();
    (known && same).then(|| [kind.clone(), is.clone()])
}

/// Puts what is wired into columns or a group into their settings.
fn hold(call: &Call, map: &mut Map) -> Result<()> {
    let mut all = vec![];
    for wired in call.geometries("items") {
        match noted(wired) {
            Some(both) => all.push(Value::List(both.into())),
            None => ensure!(
                wired.points.many() == 0,
                "Groups and columns take the parts of a window, such as Window Text, List, Bar and Graph. Wire other shapes straight into \
                 the window"
            ),
        }
    }
    map.set("items", Value::List(all.into()));
    Ok(())
}

/// What a group or columns hold.
fn held(map: &Map) -> Vec<Item> {
    let all = map.get("items").and_then(Value::list).unwrap_or_default();
    let item = |both: &Value| {
        let [kind, is] = both.list()? else { return None };
        Some(Item::Part(kind.text()?.into(), is.map()?.clone()))
    };
    all.iter().filter_map(item).collect()
}

/// Writes the numbers `a` to `d` into a text, where it has them in braces.
fn fill(call: &Call, map: &mut Map, id: &str) -> Result<()> {
    let text = Of(map).text(id).to_string();
    if !text.contains(['{', '}']) {
        return Ok(());
    }
    let numbers = ["a", "b", "c", "d"].map(|id| Ok((id, number(call, id)?)));
    let numbers: Vec<(&str, f64)> = numbers.into_iter().collect::<Result<_>>()?;
    map.set(id, Value::Text((&*filled(&text, &numbers, &[])?).into()));
    Ok(())
}

/// What a setting was at each of these moments. One that comes by a wire, or has no keys, counts as it is now.
fn was(call: &Call, id: &str, moments: usize) -> Result<Vec<f64>> {
    let known = call.past().of.iter().find(|(own, _)| *own == id);
    match known.filter(|_| !is_wired(call, id)) {
        Some((_, all)) => Ok(all.clone()),
        None => Ok(vec![number(call, id)?; moments]),
    }
}

/// The moments from frame 0 to now.
fn moments(call: &Call) -> Vec<f64> {
    match &call.past().seconds[..] {
        [] => vec![0.0, call.seconds()],
        all => all.to_vec(),
    }
}

/// What a pace has added up to at each moment.
fn sums(moments: &[f64], pace: &[f64]) -> Vec<f64> {
    let mut all = vec![0.0];
    for (two, pace) in moments.windows(2).zip(pace.windows(2)) {
        all.push(all[all.len() - 1] + 0.5 * (pace[0] + pace[1]) * (two[1] - two[0]));
    }
    all
}

/// How far the time of a part has run, in seconds: its speed can be keyed.
fn added(call: &Call) -> f64 {
    let moments = moments(call);
    let speed = was(call, "speed", moments.len()).unwrap_or_default();
    sums(&moments, &speed).last().copied().unwrap_or(0.0)
}

/// How much each of these settings has added up to in the time of a part.
fn ran<const N: usize>(call: &Call, ids: [&str; N]) -> [f64; N] {
    let moments = moments(call);
    let speed = was(call, "speed", moments.len()).unwrap_or_default();
    ids.map(|id| {
        let pace = was(call, id, moments.len()).unwrap_or_default();
        let pace: Vec<f64> = pace.iter().zip(&speed).map(|(a, b)| a * b).collect();
        sums(&moments, &pace).last().copied().unwrap_or(0.0)
    })
}

/// The time of a graph, and what was keyed in the part of the past that it shows.
fn past(call: &Call, map: &mut Map) -> Result<()> {
    const MOST: usize = 800;
    let moments = moments(call);
    let [speed, value, amount, rate] = ["speed", "value", "amount", "rate"].map(|id| was(call, id, moments.len()));
    let (speed, value, amount, rate) = (speed?, value?, amount?, rate?);
    let at = sums(&moments, &speed);
    let now = at[at.len() - 1];
    map.set("time", now.into());
    let same = |all: &[f64]| all.iter().all(|x| *x == all[0]);
    if [&value, &amount, &rate].iter().all(|all| same(all)) || at.windows(2).any(|two| two[1] < two[0]) {
        return Ok(());
    }
    let turns: Vec<f64> = speed.iter().zip(&rate).map(|(a, b)| a * b / 60.0).collect();
    let turns = sums(&moments, &turns);
    let from = now - Of(map).number("span") - 2.0;
    let from = at.partition_point(|at| *at < from).max(1) - 1;
    let many = (at.len() - from).min(MOST);
    let mut pick: Vec<usize> = (0..many)
        .map(|i| from + i * (at.len() - 1 - from) / (many.max(2) - 1))
        .collect();
    pick.dedup();
    let mut past = Map::default();
    let lists = [
        ("at", at),
        ("turns", turns),
        ("value", value),
        ("amount", amount),
        ("rate", rate),
    ];
    for (id, all) in lists {
        past.set(id, Value::List(pick.iter().map(|i| all[*i].into()).collect()));
    }
    map.set("past", Value::Map(past));
    Ok(())
}

/// How far a window is open and written by its own clock.
fn timing(of: Of, frame: f64, fps: f64) -> [f64; 2] {
    let ramp = |t: f64, over: f64| if t >= over { 1.0 } else { (t / over).max(0.0) };
    let (mut open, mut written) = (1.0, 1.0);
    let (start, close, opens) = (of.number("start"), of.number("close"), of.number("opens"));
    if start != 0.0 {
        let t = (frame - start) / fps;
        if t < 0.0 {
            return [0.0; 2];
        }
        open = ramp(t + 0.5 / fps, opens); // its first frame shows the start of it
        written = ramp(t - 0.7 * opens, of.number("writes"));
    }
    if close != 0.0 && frame >= close {
        open *= 1.0 - ramp((frame - close + 1.0) / fps, of.number("closes"));
    }
    [open, written]
}

fn window(call: &Call) -> Result<Vec<Data>> {
    let ids = call.kind.settings.iter().map(|s| s.id.clone());
    let map: Map = ids.zip(call.settings.iter().cloned()).collect();
    let of = Of(&map);
    let mut look = Look::of(of.text("look"));
    if of.on("own_colours") {
        let [main, text, panel] = ["main", "text_colour", "panel_colour"].map(|id| of.rgb(id));
        (look.main, look.text, look.title) = (main, text, of.rgb("title_colour"));
        look.panel = [panel.map(|x| 0.6 * x), panel.map(|x| (1.4 * x).min(1.0))];
        look.dim = std::array::from_fn(|k| 0.35 * text[k] + 0.05 * main[k]);
    }
    let [font, title_font] = ["font", "title_font"].map(|id| of.text(id).trim());
    if let Some(font) = [title_font, font].into_iter().find(|font| !font.is_empty()) {
        look.title_font = font.into();
    }
    if !font.is_empty() {
        look.font = font.into();
    }
    let (frame, fps) = call.time.map_or((0.0, 24.0), |time| (time.frame, time.fps.max(1e-6)));
    let seconds = call.seconds();
    let [open, written] = timing(of, frame, fps);
    let open = open * number(call, "open")?.clamp(0.0, 1.0);
    let written = written * number(call, "written")?.clamp(0.0, 1.0);
    let size = of.number("text_size");
    let pick = |id: &str, own: &'static str| -> String {
        let word = of.text(id);
        if word == "by look" { own } else { word }.into()
    };
    let [corner, border, heading] = [
        pick("corner", look.corner),
        pick("border", look.border),
        pick("heading", look.heading),
    ];
    let title = match call.texts("title").next() {
        Some(text) => text.to_string(),
        None => typed(of.text("title")),
    };
    let frame = Frame {
        width: of.number("width"),
        least: of.number("height"),
        padding: size * of.number("padding"),
        gap: size * of.number("gap"),
        corner: &corner,
        corner_size: size * of.number("corner_size"),
        border: &border,
        line: size * of.number("line"),
        heading: &heading,
        title: title.trim(),
        title_size: of.number("title_size"),
        scan_lines: of.number("scan_lines"),
        scanned: seconds * of.number("scan_speed"),
        depth: size * of.number("depth"),
        glow: size * of.number("glow"),
        together: of.on("together"),
        opening: of.text("opening"),
        seed: of.number("seed") as u64,
    };
    let style = Style {
        look,
        size,
        halo: of.number("text_glow"),
        writing: of.text("writing").into(),
        pens: Rc::new(Pens::new(call)),
    };
    let (mut items, mut shapes) = (vec![], vec![]);
    for wired in call.geometries("items") {
        if let Some([kind, is]) = noted(wired) {
            let (Some(kind), Some(is)) = (kind.text(), is.map()) else {
                continue;
            };
            items.push(Item::Part(kind.into(), is.clone()));
        } else if let Some([low, high]) = wired.bounds(call.bench)? {
            let wide = |k: usize| f64::from(high[k] - low[k]);
            items.push(Item::Shape(shapes.len(), [wide(0), wide(1)]));
            shapes.push((wired, [0, 1, 2].map(|k| 0.5 * f64::from(low[k] + high[k]))));
        }
    }
    let (mut sheets, high) = built(&style, &frame, &items, written, open)?;
    let stand = Stand::new(call, of, high, frame.width, seconds)?;
    let dim = match of.number("flicker") {
        0.0 => 1.0,
        flicker => {
            let (seed, tick) = (frame.seed, (seconds * 24.0).floor() as i64 as u64);
            let drops = chance(&[7, seed, tick]) < 0.06;
            1.0 - flicker * (0.35 * chance(&[6, seed, tick]) + if drops { 0.65 } else { 0.0 })
        }
    };
    // in the order of the outputs
    let mut all = vec![];
    for layer in LAYERS {
        let sheet = sheets.on(layer);
        sheet.points.iter_mut().for_each(|p| p.level *= dim);
        stand.cut(sheet);
        let rest: Vec<f32> = sheet.points.iter().flat_map(|p| p.at).map(|x| x as f32).collect();
        for p in &mut sheet.points {
            p.at = stand.put(p.at);
        }
        let mut made = sheet.geometry(call.bench)?;
        if !sheet.faces.is_empty() {
            let rest = Column::from_vec(call.bench, &made.points.cuts, 3, rest)?;
            made.points.set("rest", rest);
        }
        all.push(made.into());
    }
    let front = 3.0 * apart(frame.depth);
    let others = sheets.shapes.iter().map(|one| {
        let (shape, middle) = &shapes[one.which];
        stand.shape(call, shape, *middle, one, front)
    });
    let others: Vec<Geometry> = others.collect::<Result<_>>()?;
    all.push(if others.is_empty() {
        Geometry::empty().into()
    } else {
        Geometry::joined(call.bench, &others)?.into()
    });
    Ok(all)
}

/// Where a window stands, which way it looks, and how it bends.
struct Stand {
    at: P3,
    /// Where its right, its top and its front point.
    ways: [P3; 3],
    /// How far before it the axis is that it bends round. None for a flat one.
    bend: Option<f64>,
    wide: f64,
    /// Cuts from top to bottom that a bend needs, over its whole width.
    cuts: f64,
}

impl Stand {
    fn new(call: &Call, of: Of, high: f64, wide: f64, seconds: f64) -> Result<Stand> {
        let mut at: P3 = one(&call.vector("position"), "The location")?;
        let typed: P3 = call.numbers("direction");
        let mut way = typed;
        if let Some(to) = call.wired("look_at", ValueKind::Vector) {
            let to: P3 = one(&to, "Look At")?;
            way = std::array::from_fn(|k| to[k] - at[k]);
            if of.on("upright") {
                way[2] = 0.0;
            }
            if long(way) < 1e-9 {
                way = typed; // it stands right there
            }
        }
        ensure!(long(way) > 1e-9, "The direction that a window faces can't be all 0");
        let front = unit(way, way);
        let across = cross([0.0, 0.0, 1.0], front);
        let across = if long(across) < 1e-6 {
            [1.0, 0.0, 0.0]
        } else {
            unit(across, across)
        };
        let top = cross(front, across);
        let (sin, cos) = libm::sincos(of.number("turn").to_radians());
        let right = std::array::from_fn(|k| cos * across[k] + sin * top[k]);
        let top: P3 = std::array::from_fn(|k| cos * top[k] - sin * across[k]);
        let up = match of.text("anchor") {
            "top" => -0.5 * high,
            "bottom" => 0.5 * high,
            _ => 0.0,
        };
        (0..3).for_each(|k| at[k] += up * top[k]);
        if of.number("hover") > 0.0 {
            at[2] += 0.5 * of.number("hover") * libm::sin(TAU * seconds / of.number("hover_time").max(0.01));
        }
        let angle = of.number("curve").to_radians();
        Ok(Stand {
            at,
            ways: [right, top, front],
            bend: (angle.abs() > 1e-6).then(|| wide / angle),
            wide,
            // a degree each
            cuts: of.number("curve").abs().ceil().max(2.0),
        })
    }

    /// Cuts the faces so that they can bend.
    fn cut(&self, sheet: &mut Sheet) {
        if self.bend.is_none() || sheet.points.is_empty() {
            return;
        }
        let ends = sheet
            .points
            .iter()
            .fold([f64::MAX, f64::MIN], |[a, b], p| [a.min(p.at[0]), b.max(p.at[0])]);
        // what reaches far past a narrow window goes round and round, and would be cut without end
        let step = (self.wide / self.cuts).max((ends[1] - ends[0]) / 2000.0);
        let [first, last] = [(ends[0] / step).ceil(), (ends[1] / step).floor()];
        let lines: Vec<f64> = (first as i64..=last as i64).map(|i| i as f64 * step).collect();
        sheet.split(0, &lines);
    }

    /// From the window into the scene.
    fn put(&self, [x, y, z]: P3) -> P3 {
        let [x, y, z] = match self.bend {
            Some(r) => {
                let (sin, cos) = libm::sincos(x / r);
                [(r - z) * sin, y, r - (r - z) * cos]
            }
            None => [x, y, z],
        };
        let [right, top, front] = self.ways;
        std::array::from_fn(|k| self.at[k] + x * right[k] + y * top[k] + z * front[k])
    }

    /// A geometry that stands in the window.
    fn shape(&self, call: &Call, of: &Geometry, middle: P3, stands: &Stands, front: f64) -> Result<Geometry> {
        let made = if of.may_have_copies() {
            of.real(call.bench)?
        } else {
            of.clone()
        };
        let to = [stands.at[0], stands.at[1], front];
        let flat = (Formula::place() - Formula::vector(middle)) * stands.size + Formula::vector(to);
        let [x, y, z] = flat.picks();
        let turn = self.bend.map(|r| {
            let angle = &x / r;
            (r, angle.math(Math::Sine), angle.math(Math::Cosine))
        });
        let world = |of: [Formula; 3]| {
            let each = of.iter().zip(self.ways).map(|(much, way)| much * Formula::vector(way));
            each.reduce(|a, b| a + b).expect("three ways").named(ValueKind::Vector)
        };
        let place = match &turn {
            Some((r, sin, cos)) => [(*r - &z) * sin, y, *r - (*r - &z) * cos],
            None => [x, y, z],
        };
        let place = (world(place) + Formula::vector(self.at)).named(ValueKind::Vector);
        let way = Formula::attribute("N", ValueKind::Vector, [0.0; 3]);
        let [x, y, z] = way.picks();
        let way = world(match &turn {
            Some((_, sin, cos)) => [cos * &x - sin * &z, y, sin * &x + cos * &z],
            None => [x, y, z],
        });
        let mut made = made;
        for domain in [Domain::Corner, Domain::Face] {
            if made.rows(domain).get("N").is_some() {
                made = made.set(call.bench, domain, &[("N", way.clone())], None)?;
            }
        }
        let mut all = vec![("P", place)];
        if made.points.get("N").is_some() {
            all.push(("N", way));
        }
        made.set(call.bench, Domain::Point, &all, None)
    }
}
