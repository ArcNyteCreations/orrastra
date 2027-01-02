// SPDX-License-Identifier: GPL-3.0-or-later
//! A hole, or a screw or rivet with its hole, as one step: who changes the size changes both. It goes along with its face.

use std::cell::OnceCell;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{
    Bend, Change, Contour, Ends, Gauge, Operation, Pulled, Seam, Shape, ShapeKind, Spot, Stand, Thread, dot, long,
    scale, sub,
};
use orrastra_scene::{Value, hardware_reads};

use super::cut::{OFF, OVER, air_at, face, place};
use super::sizes::{Size, size_of};
use super::{Footprint, P3, plates, shape, straight};
use crate::{Call, Data};

/// Heights are counted from the face, out of it.
pub(super) struct Made {
    /// What is taken out of the part, and what is put there.
    pub hole: Vec<Arc<Shape>>,
    pub stands: Vec<Arc<Shape>>,
}

/// What is known about the part at one place.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Here {
    /// How far above the face the hole begins.
    pub over: f64,
    /// Where its floor is, without the tip of the drill.
    pub floor: f64,
    pub comes_out: bool,
    /// How far below the face a round wall lies at the edge of what stands on it.
    pub sinks: f64,
    /// How much air is past the floor of the hole and over where it begins, as in [`Ends::Open`].
    pub air: [f64; 2],
}

pub(super) fn hardware(call: &Call) -> Result<Vec<Data>> {
    // what isn't shown for this kind may still be set from before, and mustn't count
    let all = call.kind.settings.iter().zip(call.settings);
    let counts = |id: &str| hardware_reads(id, |of| Some(call.setting(of).clone()));
    let all = all.map(|(setting, now)| if counts(&setting.id) { now } else { &setting.default });
    let settings: Vec<Value> = all.cloned().collect();
    let call = &Call {
        settings: &settings,
        upstream: None,
        ..*call
    };
    let of = call.shape("field")?;
    let Stood {
        size,
        on,
        there,
        plate,
        wide,
    } = stood(call, &of)?;
    let times = there.size;
    let is_flat = on.as_ref().is_some_and(|now| now.flat);
    let sinks = match on.as_ref().and_then(|now| now.radius) {
        Some(r) => r.abs() / times - ((r / times).powi(2) - wide * wide).max(0.0).sqrt(),
        None => 0.0,
    };
    let [low, high] = of.hold();
    let made = OnceCell::new();
    let gauge = made.get_or_init(|| Gauge::new(&of));
    let outline: Vec<[f64; 2]> = match plate {
        true => {
            let [x, y] = call.numbers::<2>("span").map(|x| 0.5 * x);
            vec![[-x, -y], [x, -y], [x, y], [-x, y]]
        }
        false => (0..8)
            .map(|i| libm::sincos(std::f64::consts::FRAC_PI_4 * f64::from(i)))
            .map(|(sin, cos)| [wide * cos, wide * sin])
            .collect(),
    };
    let places = places(call.word("places"))?;
    // one of thousands is not asked about as often
    let apart = if places.len() > 64 { 8 } else { 48 };
    let air = |spot: Spot, at: f64, way: f64| {
        let over = |p| super::cut::over(spot, p, at);
        air_at(apart, &of, &made, &over, &outline, way) / times
    };
    // those that are as deep as another are the same solid in one more place
    let mut all: Vec<(Here, Vec<(i64, Spot)>)> = vec![];
    for (i, [x, y]) in places.into_iter().enumerate() {
        let turned = match call.on("by_chance") {
            true => 360.0 * chance(i as u64),
            false => 0.0,
        };
        let spot = there.then(&Spot::new([x, y, 0.0], [0.0, 0.0, call.number("turn") + turned], 1.0));
        let corners = (0..8).map(|i| {
            let p: P3 = std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] });
            dot(sub(p, spot.at), spot.axes[2]) / times
        });
        let [below, above] = corners.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)]);
        let over = match is_flat || above <= OVER * wide {
            true => OVER * wide,
            // the outline of a hole in a round wall lies deeper at its sides, and never higher than that
            false => (0.5 * wide).min(above + OVER * wide),
        };
        let all_through = below - OVER * wide;
        let here = match call.word("until") {
            "through" => (all_through, true),
            "wall" => {
                let far = long(sub(high, low)) / times + 2.0 * over;
                (first_wall(gauge, spot, wide, far).unwrap_or(all_through), true)
            }
            _ => (-call.number("depth"), false),
        };
        let here = Here {
            over,
            floor: here.0,
            comes_out: here.1,
            sinks,
            air: [0.0; 2],
        };
        let back = here.comes_out && ["screw", "rivet"].contains(&call.word("what"));
        // a nut or the other head of a rivet lies where the part ends
        let here = match back {
            true => Here {
                over,
                floor: last_wall(gauge, spot, all_through).unwrap_or(here.floor),
                ..here
            },
            false => here,
        };
        let bottom = match plate {
            true => here.floor,
            false => here.floor - OVER * 0.5 * hole(call, &size),
        };
        let here = Here {
            air: [
                if here.comes_out { air(spot, bottom, -1.0) } else { 0.0 },
                air(spot, here.over, 1.0),
            ],
            ..here
        };
        match all.iter_mut().find(|(h, _)| *h == here) {
            Some((_, spots)) => spots.push((i as i64, spot)),
            None => all.push((here, vec![(i as i64, spot)])),
        }
    }
    let (mut holes, mut stands) = (vec![], vec![]);
    for (here, spots) in all {
        let Made { hole, stands: put } = match plate {
            true => plates::plate(call, &size, here)?,
            false => self::made(call, &size, here)?,
        };
        let copies = |of: Arc<Shape>| {
            let change = Change::Copies(spots.clone());
            shape(call, ShapeKind::Changed { of, change })
        };
        holes.extend(hole.into_iter().map(copies));
        stands.extend(put.into_iter().map(copies));
    }
    let mut all = of;
    for (b, how) in [(holes, Operation::Subtract), (stands, Operation::Union)] {
        if !b.is_empty() {
            let (a, seam) = (all, Seam::SHARP);
            all = shape(call, ShapeKind::Joined { a, b, how, seam });
        }
    }
    Ok(vec![Data::Field(all)])
}

/// How large one is, and where the places are counted from.
struct Stood {
    size: Size,
    on: Option<Stand>,
    there: Spot,
    /// It is as wide and high as its span.
    plate: bool,
    /// From its middle to the farthest of it.
    wide: f64,
}

fn stood(call: &Call, of: &Arc<Shape>) -> Result<Stood> {
    let mut size = size_of(call.word("size"), call.number("diameter")).context("The diameter has to be above 0")?;
    if call.number("pitch") > 0.0 {
        size.pitch = call.number("pitch");
        ensure!(
            size.pitch < 0.5 * size.d,
            "The pitch has to be less than half of the diameter"
        );
    }
    let on = match call.on("stays") {
        true => None,
        false => face(call, of, "on")?,
    };
    let times = call.number("scale");
    ensure!(times > 0.0, "The scale has to be above 0");
    let there = Spot {
        size: times,
        ..place(call, on.as_ref().map(|(anchor, now)| (anchor, now)))
    };
    let plate = ["vent", "panel", "handle"].contains(&call.word("what"));
    let wide = match plate {
        true => {
            let [x, y] = call.numbers("span");
            0.5 * libm::hypot(x, y)
        }
        false => widest(call, &size),
    };
    Ok(Stood {
        size,
        on: on.map(|(_, now)| now),
        there,
        plate,
        wide,
    })
}

/// See [`Footprint`].
pub(super) fn footprint(call: &Call) -> Option<Footprint> {
    let of = call.shape("field").ok()?;
    let Stood { on, there, wide, .. } = stood(call, &of).ok()?;
    let wide = 1.05 * wide;
    let places = places(call.word("places")).ok()?.into_iter();
    Some(Footprint {
        face: on,
        there,
        within: places.map(|p| [p.map(|x| x - wide), p.map(|x| x + wide)]).collect(),
    })
}

/// Where on the face: one in the middle when none are given.
fn places(text: &str) -> Result<Vec<[f64; 2]>> {
    if text.trim().is_empty() {
        return Ok(vec![[0.0; 2]]);
    }
    let all = Value::read(text)?;
    let all = all.list().unwrap_or_default().iter().map(Value::numbers::<2>);
    let all: Option<Vec<_>> = all.collect();
    all.filter(|all| all.iter().flatten().all(|x| x.is_finite()))
        .context("Places are a list of points: [[x, y], ...]")
}

/// Between 0 and 1, the same each time.
fn chance(i: u64) -> f64 {
    let x = (i + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ x >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (x >> 40) as f64 / (1u64 << 24) as f64
}

/// Half of the widest thing at the face.
fn widest(call: &Call, size: &Size) -> f64 {
    let hole = 0.5 * hole(call, size);
    match mouth(call, size) {
        Mouth::Plain => hole,
        Mouth::Bore(r, _) | Mouth::Sink(r) => r.max(hole),
    }
}

/// A hole, a screw or a rivet: what holds a panel is one of them too.
fn kind<'c>(call: &'c Call) -> &'c str {
    match (call.word("what"), call.word("held")) {
        ("panel", "screws") => "screw",
        ("panel", _) => "hole",
        (what, _) => what,
    }
}

fn hole(call: &Call, size: &Size) -> f64 {
    let [close, normal, loose, tap] = size.holes;
    match call.word("fit") {
        // a rivet fills it
        _ if kind(call) == "rivet" => size.d,
        "close" => close,
        "loose" => loose,
        "tapped" => tap,
        _ => normal,
    }
}

/// How the hole begins: its half width there and how deep that is.
enum Mouth {
    Plain,
    Bore(f64, f64),
    Sink(f64),
}

/// Half of the sunk place for a hex head: the wall of a socket wrench is about as thick as a fifth of what it turns.
fn wrench_room(across: f64) -> f64 {
    0.6 * across / libm::cos(std::f64::consts::FRAC_PI_6)
}

fn mouth(call: &Call, size: &Size) -> Mouth {
    let room = 0.1 * size.d;
    match (kind(call), call.word("head"), call.word("mouth")) {
        ("hole", _, "counterbore") => Mouth::Bore(0.5 * size.bore, size.socket[1] + room),
        ("hole", _, "countersink") | ("screw" | "rivet", "countersunk", _) => Mouth::Sink(0.5 * size.sunk[0]),
        ("screw", head, _) if call.on("sunk") => match head {
            "hex" => Mouth::Bore(wrench_room(size.hex[0]), size.hex[1] + room),
            "round" => Mouth::Bore(0.5 * size.round[0] + room, size.round[1] + room),
            _ => Mouth::Bore(0.5 * size.bore, size.socket[1] + room),
        },
        _ => Mouth::Plain,
    }
}

pub(super) fn made(call: &Call, size: &Size, here: Here) -> Result<Made> {
    let (r, what) = (0.5 * hole(call, size), kind(call));
    let mouth = mouth(call, size);
    let cone = libm::tan(0.5 * size.cone.to_radians());
    let Here {
        over,
        floor,
        comes_out,
        air,
        ..
    } = here;
    let least = match mouth {
        Mouth::Plain => 0.0,
        Mouth::Bore(_, deep) => deep,
        Mouth::Sink(wide) => (wide - r) / cone,
    };
    // a hole that is not as deep as its mouth ends there
    let bottom = match comes_out {
        true => floor - OVER * r,
        false => floor.min(-least),
    };
    ensure!(bottom < 0.0, "Give the hole a depth");
    let tip = match call.number("tip") {
        tip if comes_out || tip <= 0.0 || tip >= 180.0 || what == "rivet" => 0.0,
        tip => r / libm::tan(0.5 * tip.to_radians()),
    };
    let mut line = vec![[0.0, bottom - tip], [r, bottom]];
    match mouth {
        Mouth::Plain => line.push([r, over]),
        Mouth::Bore(wide, deep) => line.extend([[r, -deep], [wide, -deep], [wide, over]]),
        Mouth::Sink(wide) => line.extend([[r, -least], [wide + over * cone, over]]),
    }
    line.push([0.0, over]);
    if tip == 0.0 {
        line[0][1] = bottom;
    }
    line.dedup();
    let mut hole = vec![cutting(call, &line, air)];
    if what != "rivet" && call.word("fit") == "tapped" && call.word("thread") == "real" {
        let (top, over) = match least > 0.0 {
            true => (-least, air[1] + over + least),
            false => (over, air[1]),
        };
        hole.push(thread(call, size, size.d, [bottom, top], [air[0], over]));
    }
    let stands = match what {
        "screw" => screw(call, size, mouth, bottom, here),
        "rivet" => rivet(call, size, mouth, here),
        _ => vec![],
    };
    Ok(Made { hole, stands })
}

/// A line from the axis below to the axis above, turned around it. It goes on beyond the axis, or that would count as a wall too.
fn turned(call: &Call, line: &[[f64; 2]]) -> Arc<Shape> {
    cutting(call, line, [0.0; 2])
}

/// The same, of what is cut out, with so much air past its two ends.
fn cutting(call: &Call, line: &[[f64; 2]], air: [f64; 2]) -> Arc<Shape> {
    let mirrored = |p: [f64; 2]| [-p[0], p[1]];
    let (inner, last) = (&line[1..line.len() - 1], line.len() - 1);
    let mut all = inner.to_vec();
    if line[last][1] != line[last - 1][1] {
        all.push(line[last]);
    }
    all.extend([mirrored(inner[inner.len() - 1]), mirrored(inner[0])]);
    if line[0][1] != line[1][1] {
        all.push(line[0]);
    }
    shape(call, ShapeKind::Revolved(all, air))
}

/// A rod with the thread of this size. All of them go round one axis as one thread does, so a screw fits its nut wherever that is.
fn thread(call: &Call, size: &Size, across: f64, [low, high]: [f64; 2], air: [f64; 2]) -> Arc<Shape> {
    let pitch = if call.on("left") { -size.pitch } else { size.pitch };
    let middle = 0.5 * (low + high);
    let of = Thread {
        radius: 0.5 * across,
        pitch,
        tall: 0.5 * (high - low),
        air,
    };
    let spot = Spot::new([0.0, 0.0, middle], [0.0, 0.0, 360.0 * (middle / pitch).fract()], 1.0);
    shape(call, ShapeKind::Placed(spot, shape(call, ShapeKind::Thread(of))))
}

/// A prism of six sides, this far across them, standing on `low`.
fn six(call: &Call, across: f64, [low, high]: [f64; 2], ends: Ends) -> Arc<Shape> {
    let corner = 0.5 * across / libm::cos(std::f64::consts::FRAC_PI_6);
    let solid = Pulled {
        at: [0.0, 0.0, 0.5 * (low + high)],
        ends,
        ..straight(Contour::Sides(6), [corner; 2], 0.5 * (high - low), Bend::default())
    };
    shape(call, ShapeKind::Pulled(solid))
}

pub(super) fn joined(call: &Call, a: Arc<Shape>, b: Arc<Shape>, how: Operation) -> Arc<Shape> {
    let (b, seam) = (vec![b], Seam::SHARP);
    shape(call, ShapeKind::Joined { a, b, how, seam })
}

/// Six sides whose corners are turned off at the top, as on hex heads and nuts. `both`: and below.
fn hex(call: &Call, across: f64, [low, high]: [f64; 2], both: bool) -> Arc<Shape> {
    let corner = 0.5 * across / libm::cos(std::f64::consts::FRAC_PI_6);
    // 30 degrees, from just inside the flats
    let (wide, flat) = (1.01 * corner, 0.475 * across);
    let down = (wide - flat) * libm::tan(std::f64::consts::FRAC_PI_6);
    let mut line = match both {
        true => vec![[0.0, low], [flat, low], [wide, low + down]],
        // it stands on that end, with its corners
        false => vec![[0.0, low - down], [wide, low - down]],
    };
    line.extend([[wide, high - down], [flat, high], [0.0, high]]);
    let round = turned(call, &line);
    joined(
        call,
        six(call, across, [low, high], Ends::Edged),
        round,
        Operation::Intersect,
    )
}

/// The top of a ball that is this wide where it stands on `low`.
fn dome(call: &Call, wide: f64, [low, high]: [f64; 2], up: bool) -> Arc<Shape> {
    let tall = high - low;
    let radius = (wide * wide + tall * tall) / (2.0 * tall);
    let middle = if up { high - radius } else { low + radius };
    let ball = Pulled {
        at: [0.0, 0.0, middle],
        ..straight(
            Contour::Circle,
            [radius; 2],
            radius,
            Bend {
                size: radius,
                flat: false,
            },
        )
    };
    let slab = vec![[0.0, low], [wide, low], [wide, high], [0.0, high]];
    let slab = turned(call, &slab);
    joined(call, slab, shape(call, ShapeKind::Pulled(ball)), Operation::Intersect)
}

/// The head, the shank, and the nut behind.
fn screw(call: &Call, size: &Size, mouth: Mouth, bottom: f64, here: Here) -> Vec<Arc<Shape>> {
    let r = 0.5 * size.d;
    let holds = OFF * size.d; // it holds on to what it stands on
    let seat = match mouth {
        Mouth::Bore(_, deep) => -deep,
        _ => 0.0,
    };
    let nut = call.on("nut") && here.comes_out;
    let given = call.number("length");
    let end = match () {
        () if given > 0.0 => seat - given,
        () if nut => here.floor - size.nut - 2.0 * size.pitch,
        () if here.comes_out => here.floor - 2.0 * size.pitch,
        () => bottom + size.pitch.min(0.2 * -bottom),
    };
    let end = end.min(seat - size.pitch);
    let tip = (0.7 * size.pitch).min(0.5 * r);
    let real = call.word("thread") == "real";
    // a thread stands around a core, which is all there is below the head then
    let whole = r;
    let r = match real {
        true => 0.5 * size.d - 0.7 * size.pitch,
        false => r,
    };
    let mut line = match real {
        true => vec![[0.0, end], [r, end]],
        false => vec![[0.0, end], [r - tip, end], [r, end + tip]],
    };
    let mut drive = None;
    let mut all = vec![];
    match call.word("head") {
        "hex" => {
            let [across, high] = size.hex;
            line.extend([[r, seat], [0.0, seat]]);
            all.push(hex(call, across, [seat - holds, seat + high], false));
        }
        "countersunk" => {
            let [wide, socket] = size.sunk;
            // as made, its edge is blunt and lies a little below the face
            let (sharp, blunt) = (0.5 * wide + holds, 0.465 * wide);
            let cone = libm::tan(0.5 * size.cone.to_radians());
            let top = -0.01 * wide;
            let edge = (blunt - sharp) / cone;
            line.extend([
                [r, (r - sharp) / cone],
                [blunt, edge.min(top)],
                [blunt, top],
                [0.0, top],
            ]);
            drive = Some((socket, top, 0.35 * size.d));
        }
        "round" => {
            let [wide, high, socket] = size.round;
            line.extend([[r, seat], [0.0, seat]]);
            all.push(dome(call, 0.5 * wide, [seat - holds, seat + high], true));
            drive = Some((socket, seat + high, 0.6 * high));
        }
        _ => {
            let [wide, high, socket] = size.socket;
            let (wide, top, edge) = (0.5 * wide, seat + high, 0.1 * high);
            line.extend([
                [r, seat - holds],
                [wide, seat - holds],
                [wide, top - edge],
                [wide - edge, top],
                [0.0, top],
            ]);
            drive = Some((socket, top, 0.5 * high));
        }
    }
    let mut body = turned(call, &line);
    if let Some(head) = all.pop() {
        body = joined(call, body, head, Operation::Union);
    }
    if real {
        let top = seat
            - if call.word("head") == "countersunk" {
                0.1 * size.d
            } else {
                0.0
            };
        let rod = turned(
            call,
            &[
                [0.0, end],
                [whole - tip, end],
                [whole, end + tip],
                [whole, top],
                [0.0, top],
            ],
        );
        let ridges = thread(
            call,
            size,
            size.d - size.slack,
            [end - size.pitch, top + size.pitch],
            [0.0; 2],
        );
        let rod = joined(call, rod, ridges, Operation::Intersect);
        body = joined(call, body, rod, Operation::Union);
    }
    if let Some((across, top, deep)) = drive {
        let socket = six(
            call,
            across,
            [top - deep, top + OVER * across],
            Ends::Open([0.0, f64::INFINITY]),
        );
        body = joined(call, body, socket, Operation::Subtract);
    }
    if nut {
        let low = here.floor - size.nut;
        let mut nut = hex(call, size.hex[0], [low, here.floor + holds], true);
        if real {
            let inside = thread(
                call,
                size,
                size.d,
                [low - size.pitch, here.floor + size.pitch],
                [0.0; 2],
            );
            nut = joined(call, nut, inside, Operation::Subtract);
        }
        body = joined(call, body, nut, Operation::Union);
    }
    vec![body]
}

/// A solid rivet: a round head in front, or a countersunk one, and the other behind where it comes out.
fn rivet(call: &Call, size: &Size, mouth: Mouth, here: Here) -> Vec<Arc<Shape>> {
    let (r, holds) = (0.5 * size.d, OFF * size.d);
    let (wide, high) = (0.875 * size.d, 0.6 * size.d);
    let end = if here.comes_out { here.floor - holds } else { here.floor };
    let mut line = vec![[0.0, end], [r + 0.5 * holds, end]];
    let head = match mouth {
        Mouth::Sink(sharp) => {
            let cone = libm::tan(0.5 * size.cone.to_radians());
            let wide = sharp + holds;
            line.extend([[r + 0.5 * holds, (r - wide) / cone], [wide, 0.0], [0.0, 0.0]]);
            None
        }
        _ => {
            line.extend([[r + 0.5 * holds, 0.0], [0.0, 0.0]]);
            Some(dome(call, wide, [-holds, high], true))
        }
    };
    let mut body = turned(call, &line);
    let back = here
        .comes_out
        .then(|| dome(call, wide, [here.floor - high, here.floor + holds], false));
    for head in head.into_iter().chain(back) {
        body = joined(call, body, head, Operation::Union);
    }
    vec![body]
}

/// Where the first wall is behind everywhere in the hole, and a little farther. None where nothing is.
fn first_wall(gauge: &Gauge, spot: Spot, wide: f64, far: f64) -> Option<f64> {
    let (mut behind, mut next) = (0f64, f64::INFINITY);
    for i in 0..9 {
        let (sin, cos) = libm::sincos(std::f64::consts::FRAC_PI_4 * f64::from(i));
        let r = if i == 8 { 0.0 } else { 0.98 * wide };
        let met = crossings(gauge, spot, [r * cos, r * sin, 0.5 * wide], far);
        behind = behind.max(met.get(1).copied().unwrap_or(0.0));
        next = next.min(met.get(2).copied().unwrap_or(f64::INFINITY));
    }
    let room = (next - behind).max(0.0);
    (behind > 0.0).then(|| 0.5 * wide - behind - (OFF * wide).min(0.5 * room))
}

/// Where the part ends behind the middle of the hole: the first wall, or the last when it goes through all.
fn last_wall(gauge: &Gauge, spot: Spot, through: f64) -> Option<f64> {
    let start = 1e-3 * -through;
    let met = crossings(gauge, spot, [0.0, 0.0, start], 2.0 * -through);
    met.get(1).map(|ends| start - ends)
}

fn crossings(gauge: &Gauge, spot: Spot, from: P3, far: f64) -> Vec<f64> {
    let out = spot.axes[2];
    let size = spot.size;
    let start = spot.outside(from);
    let met = gauge
        .probe()
        .crossings(start, scale(out, -1.0), far * size, 1e-6 * far * size);
    met.into_iter().map(|x| x / size).collect()
}
