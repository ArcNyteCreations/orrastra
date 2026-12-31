// SPDX-License-Identifier: GPL-3.0-or-later
//! What the nodes between a shape and its object do to where the shape is, at a moment; and the curve in a chain of nodes.

use std::borrow::Cow;
use std::f64::consts::TAU;
use std::sync::Arc;

use crate::assets::opened;
use crate::curves::ease;
use crate::matrix::{Matrix, V3, across, after, dot, minus, plus, sized, turned, unit};
use crate::places::Moment;
use crate::recipes::{DEEPEST, HOLDS, MOVES, PLACES, Recipes, put};
use crate::{CurvePath, Frames, Name, Node, Scene, Time, Value, Wire};

/// Turned and sized about a point, then moved.
pub(crate) fn pivoted(pivot: V3, translate: V3, rotate: V3, scale: V3) -> Matrix {
    let there = Matrix {
        turn: after(&turned(rotate), &sized(scale)),
        at: plus(pivot, translate),
    };
    there.of(&Matrix::moved(pivot.map(|x| 0.0 - x)))
}

/// Where the Move nodes have taken something at a moment: `setting` gives their settings as they are then.
///
/// Its own point `pivot` goes from `start` to `end`, bowed by `bend` in the middle, as fast as the easing says.
pub fn motion<'a>(setting: &dyn Fn(&str) -> &'a Value, time: Time) -> Matrix {
    let number = |id: &str| setting(id).number().unwrap_or_default();
    let word = |id: &str| setting(id).text().unwrap_or_default();
    let three = |id: &str| -> V3 { setting(id).numbers().unwrap_or_default() };
    let (start, end, bend) = (three("start"), three("end"), three("bend"));
    let fps = time.fps.max(1e-6);
    let since = time.frame - number("start_frame");

    let mut t = (since / (fps * number("seconds")).max(1e-9)).max(0.0);
    let mut back = false;
    if word("repeat") == "once" {
        t = t.min(1.0);
    } else if t > 0.0 {
        let turn = t.floor();
        t -= turn;
        if word("repeat") == "there and back" && turn % 2.0 == 1.0 {
            (t, back) = (1.0 - t, true);
        }
    }
    let way = match word("ease_at") {
        "both" => "in_out",
        "start" => "in",
        _ => "out",
    };
    // so much of the way is done; easings that swing over go past 1
    let done = match word("ease") {
        "steady" => t,
        _ if t == 0.0 || t == 1.0 => t,
        easing => ease(easing, Some(way), t),
    };
    let curve =
        |s: f64| -> V3 { std::array::from_fn(|i| start[i] + s * (end[i] - start[i]) + 4.0 * s * (1.0 - s) * bend[i]) };
    // evenly along the bow, not evenly in the numbers that draw it
    let s = match done > 0.0 && done < 1.0 && bend != [0.0; 3] {
        true => along_bow(&curve, done),
        false => done,
    };
    let mut at = curve(s);
    if number("bob") > 0.0 {
        at[2] += number("bob") * (TAU * (since / fps) / number("bob_seconds").max(1e-6)).sin();
    }
    let mut turn = turned(three("turn").map(|d| d * done));
    if word("face") != "no" {
        let bowed = 4.0 * (1.0 - 2.0 * s.clamp(0.0, 1.0));
        let mut ahead: V3 = std::array::from_fn(|i| end[i] - start[i] + bowed * bend[i]);
        if back {
            ahead = ahead.map(|x| -x);
        }
        let flat = ahead[0].hypot(ahead[1]);
        // -Y turned by this points along the way
        let round = if flat > 1e-9 {
            ahead[0].atan2(-ahead[1]).to_degrees()
        } else {
            0.0
        };
        let steep = word("face") == "turn and tilt" && (flat > 1e-9 || ahead[2].abs() > 1e-9);
        let tilt = if steep { ahead[2].atan2(flat).to_degrees() } else { 0.0 };
        let front = match word("front") {
            "+X" => 90.0,
            "+Y" => 180.0,
            "-X" => -90.0,
            _ => 0.0,
        };
        let faced = after(&turned([0.0, 0.0, round]), &turned([-tilt, 0.0, 0.0]));
        turn = after(&after(&faced, &turned([0.0, 0.0, -front])), &turn);
    }
    let there = Matrix { turn, at };
    there.of(&Matrix::moved(three("pivot").map(|x| 0.0 - x)))
}

/// The frames around this one at which [`motion`] gives the same: before it begins, and after it is over. A frame less on
/// either side, for those who ask how fast it goes. For objects, [`Scene::movers`](crate::Scene::movers) says which move at all.
pub fn still_frames<'a>(setting: &dyn Fn(&str) -> &'a Value, time: Time) -> Frames {
    let number = |id: &str| setting(id).number().unwrap_or_default();
    let start = number("start_frame");
    let before = Frames {
        to: start - 1.0,
        ..Frames::ALL
    };
    let over = Frames {
        from: start + time.fps.max(1e-6) * number("seconds").max(0.0) + 1.0,
        ..Frames::ALL
    };
    match time.frame {
        _ if number("bob") > 0.0 => Frames::NONE,
        now if before.has(now) => before,
        now if over.has(now) && setting("repeat").text().is_some_and(|r| r == "once") => over,
        _ => Frames::NONE,
    }
}

fn along_bow(curve: &dyn Fn(f64) -> V3, done: f64) -> f64 {
    const STEPS: usize = 256;
    let mut gone = [0.0; STEPS + 1];
    let mut before = curve(0.0);
    for i in 1..=STEPS {
        let now = curve(i as f64 / STEPS as f64);
        let step = minus(now, before);
        gone[i] = gone[i - 1] + dot(step, step).sqrt();
        before = now;
    }
    let to = done * gone[STEPS];
    let i = gone.partition_point(|g| *g <= to).clamp(1, STEPS);
    let part = (to - gone[i - 1]) / (gone[i] - gone[i - 1]).max(1e-300);
    (i as f64 - 1.0 + part) / STEPS as f64
}

/// The frame that is shown when something only moves every so many frames, as drawn film does on twos.
pub fn held_frame(frame: f64, step: f64, start: f64) -> f64 {
    if step <= 0.0 {
        return frame;
    }
    start + ((frame - start) / step + 1e-9).floor() * step
}

/// The points of a Curve Shape: a circle, a spiral, a coil or a star.
pub fn curve_shape<'a>(setting: &dyn Fn(&str) -> &'a Value) -> Option<Vec<V3>> {
    let number = |id: &str| setting(id).number().unwrap_or_default();
    let shape = setting("shape").text()?;
    let axis = unit(setting("axis").numbers()?)?;
    let x = unit(across(
        if axis[2].abs() < 0.999 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        },
        axis,
    ))?;
    let y = across(axis, x);
    let (outer, inner, middle) = (number("radius"), number("inner"), setting("position").numbers::<3>()?);
    let turns = if matches!(shape, "circle" | "star") {
        1.0
    } else {
        number("turns")
    };
    let many = number("points").clamp(3.0, 1e6) as usize;
    let one = |i: usize| -> V3 {
        let s = i as f64 / (many - 1) as f64;
        let (sin, cos) = (TAU * turns * s + number("start").to_radians()).sin_cos();
        let radius = match shape {
            "spiral" | "helix" => outer + (inner - outer) * s,
            "star" => {
                let tips = number("turns").round_ties_even().max(2.0);
                inner + (outer - inner) * (1.0 - 2.0 * (s * tips).rem_euclid(1.0)).abs()
            }
            _ => outer,
        };
        let up = if shape == "helix" { number("height") * s } else { 0.0 };
        std::array::from_fn(|k| middle[k] + radius * cos * x[k] + radius * sin * y[k] + up * axis[k])
    };
    Some((0..many).map(one).collect())
}

/// The curve a node makes from its settings alone.
fn curve_of(node: &Node) -> Option<CurvePath> {
    let kind = crate::kind(&node.kind)?;
    let get = |id: &str| -> &Value {
        let known = kind.setting(id).map_or(&Value::Null, |s| &s.default);
        node.setting(id).unwrap_or(known)
    };
    let plain = |points: Vec<V3>, closed| CurvePath::new(points.into_iter().map(|p| (p, 0.0, 1.0)), closed);
    match &*node.kind {
        "curve_shape" => plain(curve_shape(&get)?, false),
        "line" => {
            let (from, way): (V3, V3) = (get("origin").numbers()?, get("direction").numbers()?);
            let (way, long) = (unit(way)?, get("length").number()?);
            plain(vec![from, plus(from, way.map(|x| x * long))], false)
        }
        "field_spline" => {
            let points = Value::read(get("points").text()?).ok()?;
            let points = points.list()?.iter().filter_map(|p| match p {
                Value::Map(p) => {
                    let number = |id, usual| p.get(id).and_then(Value::number).unwrap_or(usual);
                    Some((p.get("co")?.numbers()?, number("tilt", 0.0), number("radius", 1.0)))
                }
                p => Some((p.numbers()?, 0.0, 1.0)),
            });
            CurvePath::new(points, get("cyclic") == &Value::Bool(true))
        }
        _ => None,
    }
}

fn placed(node: &Node, time: Time) -> Option<Matrix> {
    if node.muted() {
        return None;
    }
    let kind = crate::kind(&node.kind)?;
    let get = |id: &str| -> &Value {
        let known = kind.setting(id).map_or(&Value::Null, |s| &s.default);
        node.setting(id).unwrap_or(known)
    };
    if MOVES.contains(&&*node.kind) {
        return Some(motion(&get, time));
    }
    let three = |id: &str| {
        let value = get(id);
        value.numbers().or(value.number().map(|x| [x; 3])).unwrap_or_default()
    };
    PLACES.contains(&&*node.kind).then(|| put(&node.kind, three))
}

/// The nodes that a shape comes from, the last one first, each by what the one after it is made from first. Those inside an
/// asset are only in a scene that has it opened up, so that scene comes with them when it takes another one.
fn chain<'a>(scene: &'a Scene, node: &Name) -> (Cow<'a, Scene>, Vec<Name>) {
    match chain_in(scene, node, false) {
        Some(chain) => (Cow::Borrowed(scene), chain),
        None => {
            let scene = opened(scene);
            let chain = chain_in(&scene, node, true).unwrap_or_default();
            (Cow::Owned(scene), chain)
        }
    }
}

/// None when an asset is on the way and the scene doesn't have it `opened` up. The asset's own node is left out: a shape can come
/// through it twice, by two of its outputs.
fn chain_in(scene: &Scene, node: &Name, opened: bool) -> Option<Vec<Name>> {
    let mut chain: Vec<Name> = vec![];
    let mut next = Some((node.clone(), None::<Name>));
    // a file can hold a circle
    for _ in 0..DEEPEST {
        let Some((id, out)) = next.take().filter(|(id, _)| !chain.contains(id)) else {
            break;
        };
        let node = scene.nodes().get(&id);
        let Some((node, kind)) = node.and_then(|n| Some((n, scene.kind(n)?))) else {
            break;
        };
        if let Some(asset) = scene.asset(node).filter(|_| !node.muted()) {
            if !opened {
                return None;
            }
            // an object shows the first
            let at = kind
                .outputs
                .iter()
                .position(|o| Some(&o.id) == out.as_ref())
                .unwrap_or(0);
            let from = asset.outputs.get(at);
            next = from.map(|(inner, out)| (format!("{id}/{inner}").into(), Some(out.clone())));
            continue;
        }
        chain.push(id.clone());
        if *node.kind == *"hang_along" {
            break;
        }
        let place = |w: &&Arc<Wire>| kind.inputs.iter().position(|i| i.id == w.into).unwrap_or(99);
        let first = scene.wires_in(&id).filter(|w| !w.muted()).min_by_key(place);
        next = first.map(|w| (w.from.clone(), Some(w.out.clone())));
    }
    Some(chain)
}

/// Whether the nodes of a shape can take it elsewhere in the course of time.
pub(crate) fn moves(scene: &Scene, node: &Name) -> bool {
    let (scene, chain) = chain(scene, node);
    is_timed(&scene, &chain)
}

fn is_timed(scene: &Scene, chain: &[Name]) -> bool {
    chain.iter().filter_map(|id| scene.nodes().get(id)).any(|node| {
        let moves = MOVES.contains(&&*node.kind);
        !node.muted() && (moves || PLACES.contains(&&*node.kind) && !scene.driven(node.all()).is_empty())
    })
}

/// The nodes of a chain, the last one first, as each is at the time that counts for it: what stands before a Hold Frames is held.
fn at_time<'a>(
    scene: &'a Scene,
    chain: &'a [Name],
    moment: &'a Moment,
    mut time: Time,
) -> impl Iterator<Item = (Cow<'a, Node>, Time)> {
    chain
        .iter()
        .map_while(|id| scene.nodes().full(id))
        .map(move |(id, node)| {
            let now = (moment.node)(scene, id, node, time);
            let at = time;
            if *node.kind == *HOLDS && !node.muted() {
                let kind = crate::kind(HOLDS).expect("one of ours");
                let number = |id: &str| {
                    let value = now.setting(id).or_else(|| Some(&kind.setting(id)?.default));
                    value.and_then(Value::number).unwrap_or_default()
                };
                time = time.at(held_frame(time.frame, number("step"), number("start")));
            }
            (now, at)
        })
}

/// How far the nodes of a chain that change with time have taken their shape from where it is at rest, in the shape's space. What
/// hangs on the object goes along. None when there are no such nodes.
pub(crate) fn carried_off(scene: &Scene, node: &Name, moment: &Moment, time: Time) -> Option<Matrix> {
    let (scene, chain) = chain(scene, node);
    if !is_timed(&scene, &chain) {
        return None;
    }
    let (mut now, mut rest) = (Matrix::NONE, Matrix::NONE);
    for (id, (node, time)) in chain.iter().zip(at_time(&scene, &chain, moment, time)) {
        if let Some(place) = placed(&node, time) {
            now = now.of(&place);
            rest = rest.of(&Recipes::moved(&*scene, id));
        }
    }
    Some(now.of(&rest.back()?))
}

/// The curve that a chain of nodes ends in, moved as the nodes after it move it.
pub(crate) fn curve_in(scene: &Scene, node: &Name, moment: &Moment, time: Time) -> Option<CurvePath> {
    let (scene, chain) = chain(scene, node);
    let mut after = Matrix::NONE;
    for (node, time) in at_time(&scene, &chain, moment, time) {
        if let Some(curve) = curve_of(&node) {
            return curve.placed(&after);
        }
        if let Some(place) = placed(&node, time) {
            after = after.of(&place);
        }
    }
    None
}
