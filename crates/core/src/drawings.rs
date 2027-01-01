// SPDX-License-Identifier: GPL-3.0-or-later
//! Outlines out of SVG and DXF files, at their real size. What is round there is round here: circles, arcs and bends stay what they are,
//! and any other curve becomes parts of circles that meet smoothly.

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::outline::{LinePoint, along, area, fitted, long, with_ways};
use usvg::tiny_skia_path::PathSegment;

type P2 = [f64; 2];

/// What a file holds.
#[derive(Debug, Default)]
pub(crate) struct Drawn {
    pub lines: Vec<Vec<LinePoint>>,
    /// So many lines don't come back to where they begin.
    pub open: usize,
}

/// Larger ones are no drawings to cut with.
const MOST_BYTES: u64 = 64 << 20;
const MOST_POINTS: usize = 20_000;
/// A dot of an SVG file, 96 to an inch, in meters.
const DOT: f64 = 0.0254 / 96.0;

pub(crate) fn read(path: &Path) -> Result<Drawn> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let size = std::fs::metadata(path)
        .with_context(|| format!("Can't read {name}"))?
        .len();
    ensure!(size <= MOST_BYTES, "{name} is too large to cut with");
    let data = std::fs::read(path).with_context(|| format!("Can't read {name}"))?;
    let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut drawn = match &*end {
        "svg" | "svgz" => svg(&data)?,
        "dxf" => dxf(&data)?,
        _ => bail!("{name} is no SVG or DXF file"),
    };
    drawn.lines.retain(|line| line.len() > 1 && area(line).abs() > 1e-14);
    let many: usize = drawn.lines.iter().map(Vec::len).sum();
    ensure!(
        many <= MOST_POINTS,
        "{name} has {many} points, and a cut takes up to {MOST_POINTS}"
    );
    match drawn.open {
        _ if many > 0 => Ok(drawn),
        0 => bail!("There is no outline in {name}. Text has to be turned into paths first"),
        open => bail!("None of the {open} lines in {name} is closed, so there is nothing to cut with"),
    }
}

/// A curve by places on it, with the way there. What a circle was turned into by a drawing program is a circle again.
fn curve(places: &[[P2; 2]]) -> Vec<LinePoint> {
    let mut size = 0f64;
    for [p, _] in places {
        size = size.max((p[0] - places[0][0][0]).hypot(p[1] - places[0][0][1]));
    }
    let round = fitted(places, 3e-4 * size);
    if round.len() == 1 {
        return round;
    }
    fitted(places, (1e-5 * size).max(1e-7))
}

fn svg(data: &[u8]) -> Result<Drawn> {
    let mut resolvers = usvg::Resolvers::default();
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None); // no file it names is opened
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers);
    let tree = tree.context("This SVG file can't be read")?;
    let mut all = Drawn::default();
    from_group(tree.root(), &mut all);
    Ok(all)
}

fn from_group(group: &usvg::Group, all: &mut Drawn) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => from_group(group, all),
            usvg::Node::Path(path) if path.is_visible() => {
                let Some(path) = path.data().clone().transform(path.abs_transform()) else {
                    continue;
                };
                from_path(&path, path_is_filled(node), all);
            }
            _ => {}
        }
    }
}

fn path_is_filled(node: &usvg::Node) -> bool {
    matches!(node, usvg::Node::Path(path) if path.fill().is_some())
}

/// `filled`: its lines are closed also where the file doesn't say so.
fn from_path(path: &usvg::tiny_skia_path::Path, filled: bool, all: &mut Drawn) {
    let place = |p: usvg::tiny_skia_path::Point| [f64::from(p.x) * DOT, -f64::from(p.y) * DOT];
    let (mut line, mut at, mut begin): (Vec<LinePoint>, P2, P2) = (vec![], [0.0; 2], [0.0; 2]);
    let mut done = |line: &mut Vec<LinePoint>, at: P2, begin: P2, closed: bool| {
        let line = std::mem::take(line);
        if !line.is_empty() {
            let back = far(at, begin) <= 1e-9;
            match closed || filled || back {
                true => all.lines.push(closes(line, at, begin)),
                false => all.open += 1,
            }
        }
    };
    for part in path.segments() {
        match part {
            PathSegment::MoveTo(p) => {
                done(&mut line, at, begin, false);
                (at, begin) = (place(p), place(p));
            }
            PathSegment::LineTo(p) => {
                line.push([at[0], at[1], 0.0]);
                at = place(p);
            }
            PathSegment::QuadTo(b, c) => {
                let (b, c) = (place(b), place(c));
                let third = |p: P2| [0, 1].map(|k| (p[k] + 2.0 * b[k]) / 3.0);
                line.extend(curve(&bezier([at, third(at), third(c), c])));
                at = c;
            }
            PathSegment::CubicTo(b, c, d) => {
                let d = place(d);
                line.extend(curve(&bezier([at, place(b), place(c), d])));
                at = d;
            }
            PathSegment::Close => {
                done(&mut line, at, begin, true);
                at = begin;
            }
        }
    }
    done(&mut line, at, begin, false);
}

fn far(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// With a straight side back to where it began, if it isn't there.
fn closes(mut line: Vec<LinePoint>, end: P2, begin: P2) -> Vec<LinePoint> {
    if far(end, begin) > 1e-9 {
        line.push([end[0], end[1], 0.0]);
    }
    line
}

fn unit([x, y]: P2) -> P2 {
    let long = x.hypot(y).max(1e-300);
    [x / long, y / long]
}

fn bezier(points: [P2; 4]) -> Vec<[P2; 2]> {
    const MANY: u32 = 64;
    let mix = |a: P2, b: P2, t: f64| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
    let size = points.iter().map(|p| far(*p, points[0])).fold(0.0, f64::max);
    let at = |t: f64| {
        let [a, b, c, d] = points;
        let (ab, bc, cd) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (from, to) = (mix(ab, bc, t), mix(bc, cd, t));
        let mut way = [to[0] - from[0], to[1] - from[1]];
        if way[0].hypot(way[1]) < 1e-9 * size {
            // a handle lies on its point, so the next one says where it goes
            let far_on = if t < 0.5 { [a, c, d] } else { [d, b, a] };
            let to = far_on
                .into_iter()
                .find(|p| far(*p, far_on[0]) > 1e-9 * size)
                .unwrap_or(d);
            let turned = if t < 0.5 { 1.0 } else { -1.0 };
            way = [turned * (to[0] - far_on[0][0]), turned * (to[1] - far_on[0][1])];
        }
        [mix(from, to, t), unit(way)]
    };
    (0..=MANY).map(|i| at(f64::from(i) / f64::from(MANY))).collect()
}

/// A line of a DXF file that may go on in another.
struct Piece {
    line: Vec<LinePoint>,
    end: P2,
    closed: bool,
}

/// One thing in a DXF file: its type, and its codes with what they say, in their order.
struct Entity<'a> {
    kind: &'a str,
    codes: Vec<(i32, &'a str)>,
}

impl Entity<'_> {
    fn all(&self, code: i32) -> impl Iterator<Item = f64> {
        let of = self.codes.iter().filter(move |(c, _)| *c == code);
        of.filter_map(|(_, text)| text.parse::<f64>().ok().filter(|x| x.is_finite()))
    }

    fn number(&self, code: i32, without: f64) -> f64 {
        self.all(code).next().unwrap_or(without)
    }

    fn place(&self, x: i32) -> P2 {
        [self.number(x, 0.0), self.number(x + 10, 0.0)]
    }

    fn text(&self, code: i32) -> &str {
        self.codes.iter().find(|(c, _)| *c == code).map_or("", |(_, text)| text)
    }

    /// The corners of a line written in one piece, with the bend after each.
    fn corners(&self) -> Vec<LinePoint> {
        let mut all: Vec<LinePoint> = vec![];
        for (code, text) in &self.codes {
            let Ok(x) = text.parse::<f64>() else { continue };
            match (code, all.last_mut()) {
                (10, _) => all.push([x, 0.0, 0.0]),
                (20, Some(last)) => last[1] = x,
                (42, Some(last)) => last[2] = x,
                _ => {}
            }
        }
        all
    }
}

fn dxf(data: &[u8]) -> Result<Drawn> {
    ensure!(
        !data.starts_with(b"AutoCAD Binary DXF"),
        "This is a binary DXF file. Save it as an ASCII one"
    );
    let text = String::from_utf8_lossy(data);
    let (mut all, mut lines): (Vec<Entity>, _) = (vec![], text.lines());
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let Ok(code) = code.trim().parse::<i32>() else {
            bail!("This DXF file can't be read: a number is missing in it");
        };
        let value = value.trim();
        match all.last_mut() {
            _ if code == 0 => all.push(Entity {
                kind: value,
                codes: vec![],
            }),
            Some(last) => last.codes.push((code, value)),
            None => {}
        }
    }
    let (mut drawing, mut blocks): (Vec<Entity>, Blocks) = (vec![], HashMap::new());
    let (mut meters, mut is_drawing, mut block) = (1e-3, false, None); // most files that don't say it are in millimeters
    for one in all {
        match one.kind {
            "SECTION" => {
                is_drawing = one.text(2) == "ENTITIES";
                let unit = one.codes.windows(2).find(|two| two[0] == (9, "$INSUNITS"));
                meters = match unit.map(|two| two[1].1) {
                    Some("1") => 0.0254,
                    Some("2") => 0.3048,
                    Some("5") => 1e-2,
                    Some("6") => 1.0,
                    Some("10") => 0.9144,
                    Some("13") => 1e-6,
                    Some("14") => 0.1,
                    _ => meters,
                };
            }
            "BLOCK" => {
                let name = one.text(2).to_owned();
                blocks.insert(name.clone(), (one.place(10), vec![]));
                block = Some(name);
            }
            "ENDBLK" => block = None,
            _ => match &block {
                Some(name) => blocks.get_mut(name).expect("it was just put in").1.push(one),
                // what has 67 is on a sheet, not in the drawing itself
                None if is_drawing && one.number(67, 0.0) == 0.0 => drawing.push(one),
                None => {}
            },
        }
    }
    let mut pieces = vec![];
    let mut puts = 0;
    from_entities(&drawing, &blocks, &Put::default(), 0, &mut puts, &mut pieces)?;
    let mut drawn = joined(pieces);
    for p in drawn.lines.iter_mut().flatten() {
        (p[0], p[1]) = (p[0] * meters, p[1] * meters);
    }
    Ok(drawn)
}

/// The blocks of a DXF file by their names: the place in each that is put where it goes, and what is in it.
type Blocks<'a> = HashMap<String, (P2, Vec<Entity<'a>>)>;

/// Where a block is put: each axis of it, and its zero.
#[derive(Clone, Copy)]
struct Put([P2; 3]);

impl Default for Put {
    fn default() -> Put {
        Put([[1.0, 0.0], [0.0, 1.0], [0.0; 2]])
    }
}

impl Put {
    fn way(&self, [x, y]: P2) -> P2 {
        let [a, b, _] = self.0;
        [x * a[0] + y * b[0], x * a[1] + y * b[1]]
    }

    fn point(&self, p: P2) -> P2 {
        let [x, y] = self.way(p);
        [x + self.0[2][0], y + self.0[2][1]]
    }

    fn of(&self, inner: &Put) -> Put {
        let [a, b, zero] = inner.0;
        Put([self.way(a), self.way(b), self.point(zero)])
    }

    /// Seen from below, as the side a thing lies on says.
    fn mirrored(&self, one: &Entity) -> Put {
        let x = if one.number(230, 1.0) < 0.0 { -1.0 } else { 1.0 };
        self.of(&Put([[x, 0.0], [0.0, 1.0], [0.0; 2]]))
    }

    fn piece(&self, line: Vec<LinePoint>, end: P2, closed: bool) -> Piece {
        let [a, b, _] = self.0;
        let (long, high, lean) = (a[0].hypot(a[1]), b[0].hypot(b[1]), a[0] * b[0] + a[1] * b[1]);
        let turned = (a[0] * b[1] - a[1] * b[0]).signum();
        let stays = (long - high).abs() <= 1e-9 * long && lean.abs() <= 1e-9 * long * high;
        let mut all = vec![];
        for (i, p) in line.iter().enumerate() {
            let to = match line.get(i + 1) {
                Some(next) => [next[0], next[1]],
                None if closed => [line[0][0], line[0][1]],
                None => end,
            };
            if p[2] == 0.0 || stays {
                let [x, y] = self.point([p[0], p[1]]);
                all.push([x, y, p[2] * turned]);
                continue;
            }
            // a circle that is made longer than it is high is one no more
            let places = (0..=64).map(|k| {
                let [at, way] = along([[p[0], p[1]], to], p[2], f64::from(k) / 64.0);
                [self.point(at), unit(self.way(way))]
            });
            all.extend(curve(&places.collect::<Vec<_>>()));
        }
        Piece {
            line: all,
            end: self.point(end),
            closed,
        }
    }
}

/// So deep blocks may lie in blocks.
const DEEP: usize = 16;
/// So many blocks may be put, those in blocks counted each time.
const MOST_PUTS: usize = 200_000;

fn from_entities(
    all: &[Entity],
    blocks: &Blocks,
    put: &Put,
    deep: usize,
    puts: &mut usize,
    pieces: &mut Vec<Piece>,
) -> Result<()> {
    let mut i = 0;
    while let Some(one) = all.get(i) {
        i += 1;
        ensure!(
            pieces.len() <= 50 * MOST_POINTS,
            "This DXF file has too many lines to cut with"
        );
        let side = put.mirrored(one);
        let closed = one.number(70, 0.0) as i64 & 1 != 0;
        match one.kind {
            "LINE" => {
                let [x, y] = one.place(10);
                pieces.push(put.piece(vec![[x, y, 0.0]], one.place(11), false));
            }
            "CIRCLE" | "ARC" => {
                let (middle, r) = (one.place(10), one.number(40, 0.0).abs());
                let is_arc = one.kind == "ARC";
                let from = if is_arc { one.number(50, 0.0).to_radians() } else { 0.0 };
                let turn = match is_arc {
                    true => around(one.number(51, 360.0).to_radians() - from),
                    false => TAU,
                };
                let at = |part: f64| {
                    let (sin, cos) = (from + part * turn).sin_cos();
                    [middle[0] + r * cos, middle[1] + r * sin]
                };
                let bend = (turn / 8.0).tan();
                let line = [0.0, 0.5].map(|part| [at(part)[0], at(part)[1], bend]);
                pieces.push(side.piece(line.into(), at(1.0), !is_arc));
            }
            "LWPOLYLINE" => {
                let corners = one.corners();
                pieces.extend(run(&side, corners, closed));
            }
            "POLYLINE" => {
                let flags = one.number(70, 0.0) as i64;
                let mut corners = vec![];
                while let Some(corner) = all.get(i).filter(|c| c.kind == "VERTEX") {
                    i += 1;
                    // 16 is a handle of a curve that isn't on it
                    if corner.number(70, 0.0) as i64 & 16 == 0 {
                        let [x, y] = corner.place(10);
                        corners.push([x, y, corner.number(42, 0.0)]);
                    }
                }
                if flags & (16 | 64) == 0 {
                    pieces.extend(run(&side, corners, closed)); // those are meshes
                }
            }
            "ELLIPSE" => {
                let (middle, long, ratio) = (one.place(10), one.place(11), one.number(40, 1.0));
                let (from, to) = (one.number(41, 0.0), one.number(42, TAU));
                let turn = around(to - from);
                // its middle and its long axis are told in the drawing itself, also when it is seen from below. Then it goes round
                // the other way
                let ratio = if one.number(230, 1.0) < 0.0 { -ratio } else { ratio };
                let oval = Put([long, [-long[1] * ratio, long[0] * ratio], middle]);
                let places = (0..=256).map(|k| {
                    let (sin, cos) = (from + turn * f64::from(k) / 256.0).sin_cos();
                    [put.point(oval.point([cos, sin])), unit(put.way(oval.way([-sin, cos])))]
                });
                let places: Vec<_> = places.collect();
                let [end, _] = places[256];
                pieces.push(Piece {
                    line: curve(&places),
                    end,
                    closed: turn == TAU,
                });
            }
            "SPLINE" => pieces.extend(spline(one, put, closed)),
            "INSERT" => {
                ensure!(deep < DEEP, "This DXF file has blocks that lie in themselves");
                let Some((base, inner)) = blocks.get(one.text(2)) else {
                    continue;
                };
                let (sin, cos) = one.number(50, 0.0).to_radians().sin_cos();
                let (x, y) = (one.number(41, 1.0), one.number(42, 1.0));
                let (a, b, at) = ([x * cos, x * sin], [-y * sin, y * cos], one.place(10));
                let [columns, rows] = [70, 71].map(|code| one.number(code, 1.0).max(1.0) as usize);
                let apart = [44, 45].map(|code| one.number(code, 0.0));
                for i in 0..columns.saturating_mul(rows) {
                    *puts += 1;
                    ensure!(*puts <= MOST_PUTS, "This DXF file has too many blocks to cut with");
                    let [u, v] = [apart[0] * (i % columns) as f64, apart[1] * (i / columns) as f64];
                    // the steps from one to the next are turned with the block, but not scaled
                    let zero = [
                        at[0] + u * cos - v * sin - base[0] * a[0] - base[1] * b[0],
                        at[1] + u * sin + v * cos - base[0] * a[1] - base[1] * b[1],
                    ];
                    from_entities(inner, blocks, &side.of(&Put([a, b, zero])), deep + 1, puts, pieces)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A line from corner to corner.
fn run(put: &Put, mut corners: Vec<LinePoint>, closed: bool) -> Option<Piece> {
    let last = *corners.last()?;
    if !closed {
        corners.pop();
    }
    (!corners.is_empty()).then(|| put.piece(corners, [last[0], last[1]], closed))
}

/// A curve by its handles, as de Boor works it out, or from point to point where a file has only those.
fn spline(one: &Entity, put: &Put, closed: bool) -> Option<Piece> {
    let degree = one.number(71, 3.0) as usize;
    let (knots, weights): (Vec<f64>, Vec<f64>) = (one.all(40).collect(), one.all(41).collect());
    let handles: Vec<P2> = one.all(10).zip(one.all(20)).map(|(x, y)| [x, y]).collect();
    let n = handles.len();
    if n <= degree || degree == 0 || degree > 10 || knots.len() != n + degree + 1 {
        let mut through: Vec<LinePoint> = one.all(11).zip(one.all(21)).map(|(x, y)| [x, y, 0.0]).collect();
        let last = through.pop()?;
        return (!through.is_empty()).then(|| put.piece(through, [last[0], last[1]], closed));
    }
    let at = |t: f64, span: usize| {
        let mut all: Vec<[f64; 3]> = (0..=degree)
            .map(|j| {
                let k = j + span - degree;
                let w = weights.get(k).copied().unwrap_or(1.0);
                [handles[k][0] * w, handles[k][1] * w, w]
            })
            .collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let (low, high) = (knots[j + span - degree], knots[j + 1 + span - r]);
                let part = if high > low { (t - low) / (high - low) } else { 0.0 };
                all[j] = std::array::from_fn(|c| (1.0 - part) * all[j - 1][c] + part * all[j][c]);
            }
        }
        let [x, y, w] = all[degree];
        put.point([x / w, y / w])
    };
    let mut line = vec![];
    for span in degree..n {
        let (low, high) = (knots[span], knots[span + 1]);
        if high <= low {
            continue;
        }
        // each span is smooth, and may have a corner at its ends
        let places: Vec<P2> = (0..=64)
            .map(|k| at(low + (high - low) * f64::from(k) / 64.0, span))
            .collect();
        line.extend(curve(&with_ways(&places, false)));
    }
    let end = at(knots[n], (degree..n).rev().find(|s| knots[s + 1] > knots[*s])?);
    let back = line.first().is_some_and(|p| far([p[0], p[1]], end) < 1e-9);
    Some(Piece {
        line,
        end,
        closed: back,
    })
}

/// Two ends are one when they are this near, of the length of the line.
const SLIGHT: f64 = 0.01;

/// How far an arc goes round. All the way also when its end is written with so few digits that it misses a whole turn by a hair. One that
/// is very short stays short: in a large plan that is a nearly straight line.
fn around(turn: f64) -> f64 {
    let once = turn.rem_euclid(TAU);
    if (turn - TAU).abs() < 1e-5 || once < 1e-12 {
        TAU
    } else {
        once
    }
}

/// Lines that end where another begins are one. In a drawing they often miss each other by a hair.
fn joined(pieces: Vec<Piece>) -> Drawn {
    let mut drawn = Drawn::default();
    let mut left: Vec<Piece> = vec![];
    for piece in pieces {
        match piece.closed {
            true => drawn.lines.push(piece.line),
            false if !piece.line.is_empty() => left.push(piece),
            false => {}
        }
    }
    let begins = |p: &Piece| [p.line[0][0], p.line[0][1]];
    let all = || left.iter().flat_map(|p| &p.line).map(|p| [p[0], p[1]]);
    let all = || all().chain(left.iter().map(|p| p.end));
    let size = all()
        .next()
        .map_or(0.0, |a| all().map(|b| far(a, b)).fold(0.0, f64::max));
    let hair = 1e-5 * size;
    // and never more than a small part of what would be joined
    let length = |p: &Piece| {
        let to = p.line.iter().skip(1).map(|p| [p[0], p[1]]).chain([p.end]);
        let all = p.line.iter().zip(to);
        all.map(|(a, b)| long([[a[0], a[1]], b], a[2])).sum::<f64>()
    };
    // those that may be near are in the same cell or the next
    let cell = |p: P2| p.map(|x| (x / hair.max(1e-300)).round() as i64);
    let mut near: HashMap<[i64; 2], Vec<usize>> = HashMap::new();
    for (i, piece) in left.iter().enumerate() {
        for p in [begins(piece), piece.end] {
            near.entry(cell(p)).or_default().push(i);
        }
    }
    let mut left: Vec<Option<Piece>> = left.into_iter().map(Some).collect();
    for i in 0..left.len() {
        let Some(piece) = left[i].take() else { continue };
        let mut so_far = length(&piece);
        let Piece { mut line, mut end, .. } = piece;
        let begin = [line[0][0], line[0][1]];
        let closes_here = loop {
            if far(begin, end) <= hair.min(SLIGHT * so_far) {
                break true;
            }
            let [x, y] = cell(end);
            let around = (-1..=1).flat_map(|a| (-1..=1).map(move |b| [x + a, y + b]));
            let next = around.filter_map(|c| near.get(&c)).flatten().copied().find(|k| {
                let other = left[*k].as_ref();
                other.is_some_and(|o| {
                    far(begins(o), end).min(far(o.end, end)) <= hair.min(SLIGHT * length(o).min(so_far))
                })
            });
            let Some(next) = next.and_then(|k| left[k].take()) else {
                break false;
            };
            so_far += length(&next);
            let next = if far(begins(&next), end) <= far(next.end, end) {
                next
            } else {
                turned(next)
            };
            (end, line) = (next.end, [line, next.line].concat());
        };
        match closes_here {
            true => drawn.lines.push(line),
            false => drawn.open += 1,
        }
    }
    drawn
}

/// The same line from its end to its beginning.
fn turned(piece: Piece) -> Piece {
    let Piece { line, end, closed } = piece;
    let begin = [line[0][0], line[0][1]];
    let to = line.iter().skip(1).map(|p| [p[0], p[1]]).chain([end]);
    let mut all: Vec<LinePoint> = line.iter().zip(to).map(|(p, [x, y])| [x, y, -p[2]]).collect();
    all.reverse();
    Piece {
        line: all,
        end: begin,
        closed,
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    fn read_text(name: &str, text: &str) -> Result<Drawn> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, text).unwrap();
        read(&path)
    }

    fn covers(drawn: &Drawn) -> Vec<f64> {
        let mut all: Vec<f64> = drawn.lines.iter().map(|line| 0.5 * area(line).abs()).collect();
        all.sort_by(f64::total_cmp);
        all
    }

    fn near(a: f64, b: f64, part: f64) {
        assert!((a - b).abs() <= part * b, "{a} is not {b}");
    }

    /// Lengths in the file are lengths in the scene, a group moves and sizes what is in it, and a circle has two sides.
    #[test]
    fn an_svg_is_read_at_its_size() {
        let text = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 200 100">
            <g transform="translate(10 10) scale(2)"><circle cx="20" cy="15" r="10"/></g>
            <rect x="100" y="10" width="80" height="60" rx="10" fill="none" stroke="black"/>
            <path d="M0 90 L50 90 L50 100" fill="none" stroke="black"/>
        </svg>"#;
        let drawn = read_text("a.svg", text).unwrap();
        assert_eq!(drawn.open, 1);
        let mut sides: Vec<usize> = drawn.lines.iter().map(Vec::len).collect();
        sides.sort_unstable();
        assert!(sides[0] <= 4 && sides[1] == 8, "{sides:?}");
        let all = covers(&drawn);
        near(all[0], PI * 0.01 * 0.01, 1e-3);
        near(all[1], 0.04 * 0.03 - (4.0 - PI) * 0.005 * 0.005, 1e-3);
        // up in the picture is up
        let round = drawn.lines.iter().find(|line| line.len() <= 4).unwrap();
        near(
            round.iter().map(|p| -p[1]).sum::<f64>() / round.len() as f64,
            0.02,
            1e-3,
        );
    }

    /// A slot out of lines and arcs that are not in order, a closed line with a bend, and a block that is put twice, once mirrored.
    #[test]
    fn a_dxf_is_read_at_its_size() {
        let codes = |all: &[&str]| all.iter().map(|one| one.replace(' ', "\n") + "\n").collect::<String>();
        let text = codes(&[
            "0 SECTION 2 HEADER 9 $INSUNITS 70 5 0 ENDSEC",
            "0 SECTION 2 BLOCKS 0 BLOCK 2 half 0 LWPOLYLINE 70 1 10 0 20 0 42 1 10 2 20 0 0 ENDBLK 0 ENDSEC",
            "0 SECTION 2 ENTITIES",
            "0 LINE 10 0 20 0 11 10 21 0",
            "0 LINE 10 0 20 4 11 10 21 4",
            "0 ARC 10 10 20 2 40 2 50 270 51 90",
            "0 ARC 10 0 20 2 40 2 50 90 51 270",
            "0 INSERT 2 half 10 50 20 0 41 2 42 2 50 30",
            "0 INSERT 2 half 10 80 20 0 41 -1",
            "0 ELLIPSE 10 0 20 50 11 6 21 0 40 0.5 41 0 42 6.283185307179586",
            "0 LINE 10 0 20 100 11 10 21 100",
            "0 TEXT 1 words 0 ENDSEC 0 EOF",
        ]);
        let drawn = read_text("a.dxf", &text).unwrap();
        assert_eq!((drawn.open, drawn.lines.len()), (1, 4));
        let all = covers(&drawn);
        let want = [0.5 * PI, 2.0 * PI, 40.0 + 4.0 * PI, 18.0 * PI];
        for (a, b) in all.iter().zip(want) {
            near(*a, b * 1e-4, 1e-4);
        }
        let slot = drawn
            .lines
            .iter()
            .find(|line| (0.5 * area(line).abs() - (40.0 + 4.0 * PI) * 1e-4).abs() < 1e-9);
        assert!(slot.unwrap().len() == 6, "{slot:?}");
    }

    /// An ellipse that is seen from below, blocks with a place of their own, in a grid, a small ring of two arcs in a large plan, and blocks
    /// in blocks without an end.
    #[test]
    fn what_a_dxf_holds_lies_where_it_should() {
        let blocks = "0 SECTION 2 BLOCKS 0 BLOCK 2 a 10 5 20 5 0 CIRCLE 10 5 20 5 40 2 0 ENDBLK 0 ENDSEC";
        let places = |blocks: &str, all: &str| {
            let text = format!("{blocks} 0 SECTION 2 ENTITIES {all} 0 ENDSEC")
                .trim()
                .replace(' ', "\n");
            let middle = |line: &Vec<LinePoint>| {
                let [low, high] = orrastra_field::outline::bounds(line);
                [0, 1].map(|k| (500.0 * (low[k] + high[k])).round() as i32)
            };
            read_text("a.dxf", &text).map(|drawn| drawn.lines.iter().map(middle).collect::<Vec<_>>())
        };
        let oval = "0 ELLIPSE 10 30 20 20 11 6 21 0 40 0.5 41 0 42 6.283185307179586 230 -1";
        assert_eq!(places("", oval).unwrap(), [[30, 20]]);
        // its end is written with fewer digits in most files
        for end in ["6.283185307", "6.28319"] {
            let oval = format!("0 ELLIPSE 10 30 20 20 11 6 21 0 40 0.5 41 0 42 {end}");
            assert_eq!(places("", &oval).unwrap(), [[30, 20]], "{end}");
        }
        // 5 mm of a circle of 1 km
        let short = "0 ARC 10 0 20 0 40 1000000 50 0 51 0.0000003";
        assert!(places("", short).unwrap_err().to_string().contains("closed"));
        // a line that comes back to a hair beside where it began
        let ring = "0 LWPOLYLINE 90 4 70 0 10 0 20 0 10 20 20 0 10 20 20 40 10 0.00001 20 0.00001";
        assert_eq!(places("", ring).unwrap(), [[10, 20]]);
        assert_eq!(places("", "0 CIRCLE 10 30 20 20 40 5 230 -1").unwrap(), [[-30, 20]]);
        assert_eq!(places(blocks, "0 INSERT 2 a 10 30 20 20 41 2").unwrap(), [[30, 20]]);
        let grid = places(blocks, "0 INSERT 2 a 10 30 20 20 50 90 70 3 71 2 44 10 45 20").unwrap();
        assert_eq!(grid, [[30, 20], [30, 30], [30, 40], [10, 20], [10, 30], [10, 40]]);
        let plan =
            "0 LINE 10 0 20 0 11 60000 21 0 0 ARC 10 9 20 9 40 0.25 50 0 51 180 0 ARC 10 9 20 9 40 0.25 50 180 51 360";
        assert_eq!(places("", plan).unwrap(), [[9, 9]]);
        let mut deep = String::from("0 SECTION 2 BLOCKS");
        for i in 0..15 {
            deep += &format!(
                " 0 BLOCK 2 b{i}{} 0 ENDBLK",
                format!(" 0 INSERT 2 b{}", i + 1).repeat(10)
            );
        }
        let many = places(&(deep + " 0 ENDSEC"), "0 INSERT 2 b0");
        assert!(many.unwrap_err().to_string().contains("too many blocks"));
    }

    /// A curve with knots bends where its handles say, and what can't be read is said.
    #[test]
    fn curves_and_broken_files() {
        // a parabola, closed by a line: two thirds of the box around it
        let text = "0 SECTION 2 ENTITIES 0 SPLINE 71 2 40 0 40 0 40 0 40 1 40 1 40 1 10 0 20 0 10 1 20 2 10 2 20 0 0 LINE 10 2 20 0 11 0 21 0 0 ENDSEC";
        let drawn = read_text("a.dxf", &text.replace(' ', "\n")).unwrap();
        near(covers(&drawn)[0], 1e-6 * 2.0 / 3.0 * 2.0, 1e-4);
        for (name, text) in [
            ("a.svg", "<svg"),
            (
                "a.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#,
            ),
            ("a.dxf", "words and words"),
            ("a.dxf", "0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n0\n11\n5\n0\nENDSEC"),
            (
                "a.dxf",
                "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\na\n0\nINSERT\n2\na\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\na",
            ),
            ("a.txt", ""),
        ] {
            assert!(read_text(name, text).is_err(), "{text}");
        }
    }
}
