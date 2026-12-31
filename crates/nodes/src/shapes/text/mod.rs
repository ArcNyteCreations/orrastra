// SPDX-License-Identifier: GPL-3.0-or-later
//! Text as shapes: each letter a copy of its own, so letters can fly in, turn or fall one by one.

mod area;
mod font;
mod marks;
mod page;

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{cross, sub};
use orrastra_geometry::copies::{NO_TURN, Turn, both};
use orrastra_geometry::vector::{dot, long, plus, times, unit};
use orrastra_geometry::{Bench, Column, Cuts, Domain, Formula, Geometry, Here, ValueKind};

use self::area::Area;
use self::font::{Face, is_own};
use self::page::{Drawn, Layout, Writing, laid_out};
use super::P3;
use super::meshes::built;
use crate::{Call, Data};

/// How far an italic leans that is made from a font without one, and how much wider the lines of such a bold are on each side.
const SLOPE: f64 = 0.2;
const FAT: f64 = 0.012;
/// Where the top of an underline lies, in lines.
const UNDER: f64 = -0.05;
/// How far an outline may move, in lines, and how far it may lean for each line up. Areas are worked out in whole numbers, and
/// those end somewhere.
const MOST: f64 = 1000.0;

/// How all letters are made.
struct Cut<'a> {
    make: &'a str,
    steps: usize,
    deep: f64,
    slant: f64,
    thicker: f64,
    edge: f64,
    edge_steps: usize,
}

/// A text someone typed, with `\n` and `\t` as a new line and a tab. The path of a file stays as it is.
fn typed(text: &str) -> String {
    let start = text.trim_start();
    let start = start.strip_prefix('"').unwrap_or(start);
    let mut first = start.chars();
    let disk = first.next().is_some_and(|c| c.is_ascii_alphabetic()) && first.as_str().starts_with(":\\");
    let share = start.strip_prefix("\\\\").and_then(|rest| rest.split_once('\\'));
    let share = share.is_some_and(|(name, _)| name.starts_with(char::is_alphanumeric) && !name.contains('\n'));
    if disk || share {
        return text.into();
    }
    let (mut new, mut letters) = (String::new(), text.chars().peekable());
    while let Some(letter) = letters.next() {
        let next = match (letter, letters.peek()) {
            ('\\', Some('n')) => Some('\n'),
            ('\\', Some('t')) => Some('\t'),
            ('\\', Some('\\')) => Some('\\'),
            _ => None,
        };
        new.push(next.unwrap_or(letter));
        if next.is_some() {
            letters.next();
        }
    }
    new
}

pub(super) fn shape(call: &Call) -> Result<Vec<Data>> {
    let wired = call.texts("text").next();
    let text = wired.map_or_else(|| typed(call.word("text")), |text| text.to_string());
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let main = call.word("font").trim();
    let marked = call.on("marks");
    let (letters, marks) = if marked {
        marks::read(&text)
    } else {
        (text.chars().collect(), vec![])
    };
    let other = |id: &str| Some(call.word(id)).filter(|name| marked && !name.trim().is_empty());
    let bold = format!("{} Bold", if main.is_empty() { "Inter" } else { main });
    let bold = other("bold_font").or(Some(&*bold).filter(|bold| marked && is_own(bold)));
    let new = |name| Face::new(call, name);
    let writing = Writing {
        letters,
        marks,
        faces: [
            Some(Face::new(call, main)?),
            bold.map(new).transpose()?,
            other("italic_font").map(new).transpose()?,
            other("both_font").map(new).transpose()?,
        ],
        small: call.number("small"),
    };
    let size = one(call.value("size"), "The size")?[0];
    ensure!(
        size > 0.0 && size.is_finite(),
        "The size is {size}, and a text needs one above 0"
    );
    let how = Layout {
        size: size.max(1e-6),
        spacing: ["spacing", "words", "lines"].map(|id| call.number(id)),
        across: call.word("across"),
        up: call.word("up"),
        room: ["width", "height"].map(|id| call.number(id)),
        over: call.word("over"),
        kerning: call.on("kerning"),
    };
    let page = laid_out(&writing, &how)?;
    let one = 1.0 / page.size;
    let cut = Cut {
        make: call.word("make"),
        steps: call.number("smooth") as usize,
        deep: call.number("deep") * one,
        slant: call.number("slant"),
        thicker: call.number("thicker") * one,
        edge: call.number("edge") * one,
        edge_steps: call.number("edge_steps") as usize,
    };
    // each kind of letter is made once
    let mut kinds: Vec<(Drawn, Option<usize>)> = vec![];
    let mut things: Vec<Arc<Geometry>> = vec![];
    let mut letters = Letters::default();
    let mut pivots: Vec<P3> = vec![];
    let part = match call.word("pivot") {
        "top left" => [0.0, 1.0],
        "top" => [0.5, 1.0],
        "top right" => [1.0, 1.0],
        "bottom left" => [0.0, 0.0],
        "bottom" => [0.5, 0.0],
        "bottom right" => [1.0, 0.0],
        _ => [0.5, 0.5],
    };
    let mut boxes: Vec<[[f64; 3]; 2]> = vec![];
    let many = page.at.len();
    for i in (0..many).filter(|i| !writing.letters[*i].is_whitespace()) {
        let drawn = writing.drawn(i);
        let known = kinds.iter().find(|(kind, _)| *kind == drawn);
        let thing = match known {
            Some((_, thing)) => *thing,
            None => {
                let made = cut.letter(call.bench, writing.face(drawn.face), drawn)?;
                let thing = made.map(|(made, around)| {
                    things.push(Arc::new(made));
                    boxes.push(around);
                    things.len() - 1
                });
                kinds.push((drawn, thing));
                thing
            }
        };
        let Some(thing) = thing else { continue };
        let by = drawn.size * page.size;
        letters.of.push(i);
        letters.thing.push(thing as i64);
        letters.turn.push(NO_TURN.map(|row| row.map(|x| x * by)));
        let [low, high] = boxes[thing];
        let at = |k: usize| by * (low[k] + part[k] * (high[k] - low[k]));
        pivots.push([at(0), at(1), 0.0]);
    }
    let under: Vec<usize> = (0..many)
        .filter(|i| writing.marks.get(*i).is_some_and(|mark| mark.under))
        .filter(|i| writing.letters[*i] != '\n' && page.wide[*i] > 0.0)
        .collect();
    if !under.is_empty() {
        let (y, thick) = (UNDER + call.number("line_at"), call.number("line_thick"));
        let bar = Area::new(&[vec![[0.0, y - thick], [1.0, y - thick], [1.0, y], [0.0, y]]]);
        let flat = Cut { edge: 0.0, ..cut };
        things.push(Arc::new(flat.area(call.bench, &bar)?));
        for i in under {
            // as far as the next one, where a line was stretched to fit
            let next = i + 1;
            let goes_on = next < many && page.line[next] == page.line[i] && writing.marks[next].under;
            let far = if goes_on {
                page.at[next][0] - page.at[i][0]
            } else {
                page.wide[i]
            };
            letters.of.push(i);
            letters.thing.push(things.len() as i64 - 1);
            letters
                .turn
                .push([[far, 0.0, 0.0], [0.0, page.size, 0.0], [0.0, 0.0, page.size]]);
            pivots.push([0.5 * far, y * page.size, 0.0]);
        }
    }
    let cuts = Cuts::even(letters.of.len() as u64);
    let places = letters.of.iter().flat_map(|i| [page.at[*i][0], page.at[*i][1], 0.0]);
    let place = Column::from_vec(call.bench, &cuts, 3, places.map(|x| x as f32).collect())?;
    let points = Geometry::points(place, cuts.clone());
    let mut made = points.standing_for(call.bench, things, letters.thing, &letters.turn)?;
    let mut put = |name: &str, of: &dyn Fn(usize) -> i64| -> Result<()> {
        let numbers = letters.of.iter().map(|i| of(*i)).collect();
        made.points.set(name, Column::from_vec(call.bench, &cuts, 1, numbers)?);
        Ok(())
    };
    put("letter", &|i| i as i64)?;
    put("line", &|i| page.line[i])?;
    put("word", &|i| page.word[i])?;
    if marked {
        put("style", &|i| writing.marks[i].style)?;
    }
    let pivots = pivots.iter().flatten().map(|x| *x as f32).collect();
    made.points
        .set("pivot", Column::from_vec(call.bench, &cuts, 3, pivots)?);
    let rest = &writing.letters[many..];
    let rest = if marked {
        marks::write(rest, &writing.marks[many..])
    } else {
        rest.iter().collect()
    };
    Ok(vec![made.into(), Data::Text(rest.into())])
}

/// A value that is the same for all of a text.
fn one(value: Formula, what: &str) -> Result<P3> {
    value.check()?;
    let all = value.everywhere().with_context(|| {
        format!(
            "{what} changes from point to point, and a text has one for all of it. Read one point with Sample Index"
        )
    })?;
    Ok(std::array::from_fn(|k| all.get(k).map_or(0.0, |x| f64::from(*x))))
}

/// The copies: which letter of the text each is, and what it looks like.
#[derive(Default)]
struct Letters {
    of: Vec<usize>,
    thing: Vec<i64>,
    turn: Vec<Turn>,
}

impl Cut<'_> {
    /// One letter at size 1, and the box round it. None for one that shows nothing.
    fn letter(&self, bench: &Bench, face: &Face, drawn: Drawn) -> Result<Option<(Geometry, [P3; 2])>> {
        let lines = face.outline(drawn.letter, self.steps)?;
        let slant = self.slant + if drawn.lean { SLOPE } else { 0.0 };
        let thicker = self.thicker / drawn.size + if drawn.fat { FAT } else { 0.0 };
        // too little to see, and too little for areas to be worked out with
        let thicker = if thicker.abs() < 1e-4 { 0.0 } else { thicker };
        let own = Cut {
            deep: self.deep / drawn.size,
            edge: self.edge / drawn.size,
            ..*self
        };
        for (what, much) in [("Offset", thicker), ("Bevel Depth", own.edge), ("Shear", slant)] {
            ensure!(much.abs() <= MOST, "{what} is far too big for letters of this size");
        }
        let made = if self.make == "curves" && thicker == 0.0 {
            // as the font has them
            let lines: Vec<Vec<[f64; 2]>> = lines
                .iter()
                .map(|line| line.iter().map(|[x, y]| [x + slant * y, *y]).collect())
                .collect();
            if lines.is_empty() {
                return Ok(None);
            }
            curves(bench, &lines)?
        } else {
            let mut area = Area::new(&lines);
            if thicker != 0.0 {
                area = area.grown(thicker, (4 * self.steps).max(8));
            }
            if slant != 0.0 {
                area = area.slanted(slant);
            }
            if area.is_empty() {
                return Ok(None);
            }
            own.area(bench, &area)?
        };
        let around = made.bounds(bench)?.unwrap_or_default().map(|p| p.map(f64::from));
        Ok(Some((made, around)))
    }

    /// An area as curves, faces, or something solid.
    fn area(&self, bench: &Bench, area: &Area) -> Result<Geometry> {
        if self.make == "curves" {
            return curves(bench, &area.outlines());
        }
        let flat = area.filled();
        let many = flat.place.len();
        let at = |z: f64| flat.place.iter().map(move |[x, y]| [*x, *y, z]);
        if self.make == "faces" {
            return built(bench, &at(0.0).collect::<Vec<P3>>(), &flat.triangles, true);
        }
        let half = 0.5 * self.deep;
        let top = half + self.edge;
        let mut place: Vec<P3> = at(-top).chain(at(top)).collect();
        let mut faces: Vec<Vec<usize>> = flat.triangles.iter().map(|[a, b, c]| vec![*c, *b, *a]).collect();
        faces.extend(flat.triangles.iter().map(|t| t.map(|p| p + many).to_vec()));
        if self.edge == 0.0 {
            walls(&area.outlines(), 0, &mut faces);
            return built(bench, &place, &faces, true);
        }
        // the sides swell out in a quarter circle; the flat faces keep the letter's own outline, as in Blender
        let steps = self.edge_steps.max(1);
        let row = |i: usize| {
            let (sin, cos) = libm::sincos(i as f64 / steps as f64 * std::f64::consts::FRAC_PI_2);
            let area = if i < steps {
                area.grown(self.edge * cos, 32)
            } else {
                area.clone()
            };
            (area, half + self.edge * sin)
        };
        let mut out = row(0);
        if half > 0.0 {
            let outlines = out.0.outlines();
            let from = place.len();
            for z in [-half, half] {
                place.extend(outlines.iter().flatten().map(|[x, y]| [*x, *y, z]));
            }
            walls(&outlines, from, &mut faces);
        }
        for i in 1..=steps {
            let next = row(i);
            let inner: std::collections::HashSet<[u64; 2]> = next
                .0
                .outlines()
                .iter()
                .flatten()
                .map(|p| p.map(f64::to_bits))
                .collect();
            let band = out.0.without(&next.0).filled();
            for side in [1.0, -1.0] {
                let from = place.len();
                place.extend(band.place.iter().map(|p| {
                    let z = if inner.contains(&p.map(f64::to_bits)) {
                        next.1
                    } else {
                        out.1
                    };
                    [p[0], p[1], side * z]
                }));
                faces.extend(band.triangles.iter().map(|t| {
                    let [a, b, c] = t.map(|p| p + from);
                    if side > 0.0 { vec![a, b, c] } else { vec![c, b, a] }
                }));
            }
            out = next;
        }
        joined(bench, &place, faces)
    }
}

fn curves(bench: &Bench, lines: &[Vec<[f64; 2]>]) -> Result<Geometry> {
    let place: Vec<P3> = lines.iter().flatten().map(|[x, y]| [*x, *y, 0.0]).collect();
    let mut from = 0;
    let each = lines.iter().map(|line| {
        from += line.len();
        (from - line.len()..from).collect()
    });
    built(bench, &place, &each.collect::<Vec<Vec<usize>>>(), true)
}

/// Faces between outlines whose points begin at `from` and the same ones further up, which come behind them.
fn walls(outlines: &[Vec<[f64; 2]>], mut from: usize, faces: &mut Vec<Vec<usize>>) {
    let up: usize = outlines.iter().map(Vec::len).sum();
    for line in outlines {
        for i in 0..line.len() {
            let (a, b) = (from + i, from + (i + 1) % line.len());
            faces.push(vec![a, b, b + up, a + up]);
        }
        from += line.len();
    }
}

/// Points in the same place become one.
fn joined(bench: &Bench, place: &[P3], mut faces: Vec<Vec<usize>>) -> Result<Geometry> {
    let near = |p: &P3| p.map(|x| (x * 1e7).round() as i64);
    let mut order: Vec<usize> = (0..place.len()).collect();
    order.sort_by_key(|i| (near(&place[*i]), *i));
    let (mut left, mut now) = (Vec::<P3>::new(), vec![0; place.len()]);
    for (k, i) in order.iter().enumerate() {
        if k == 0 || near(&place[order[k - 1]]) != near(&place[*i]) {
            left.push(place[*i]);
        }
        now[*i] = left.len() - 1;
    }
    faces.iter_mut().flatten().for_each(|p| *p = now[*p]);
    built(bench, &left, &faces, true)
}

/// Lays the letters of a text, or any copies, along a curve: how far right a letter is becomes how far along it stands, and how
/// high it is stays its height. Past an end they go straight on. Bends where letters stand, not the letters.
pub(super) fn along(call: &Call) -> Result<Vec<Data>> {
    let of = call.with_copies("geometry")?;
    let curve = call.geometry("curve")?;
    ensure!(
        of.copied(call.bench)?.many() > 0,
        "It needs copies. Wire in Text to Shape, or Split to Instances"
    );
    let line = curve.held(call.bench)?;
    ensure!(line.faces() > 0, "There is no curve in what is wired into curve");
    let mut place: Vec<P3> = line.points(0).iter().map(|p| line.place[*p]).collect();
    if line.closed[0] {
        place.push(place[0]);
    }
    place.dedup_by(|b, a| long(sub(*b, *a)) <= 1e-12);
    ensure!(place.len() > 1, "The curve has no length");
    let ways: Vec<P3> = place.windows(2).map(|p| unit(sub(p[1], p[0]), [0.0; 3])).collect();
    let mut far = vec![0.0];
    for p in place.windows(2) {
        far.push(far[far.len() - 1] + long(sub(p[1], p[0])));
    }
    // ways at the points of the curve, so that letters turn smoothly round a bend
    let mut turns = vec![ways[0]];
    turns.extend(ways.windows(2).map(|w| plus(w[0], w[1], 1.0)));
    turns.push(ways[ways.len() - 1]);
    let full = far[far.len() - 1];
    let start = one(call.value("start"), "The start")?[0];
    let start = start
        + full
            * match call.word("across") {
                "middle" => 0.5,
                "end" => 1.0,
                _ => 0.0,
            };
    let up = one(call.vector("up"), "Up")?;
    let mut middles = vec![0.0; of.points.many() as usize];
    if of.points.get("pivot").is_some() {
        let read = Formula::attribute("pivot", ValueKind::Vector, [0.0; 3]);
        let all = Here::new(of, call.bench, Domain::Point).read(&read)?;
        middles = all.iter().step_by(3).map(|x| f64::from(*x)).collect();
    }
    let mut placed = of.copies(call.bench)?;
    for (copy, middle) in placed.iter_mut().zip(middles) {
        let x = copy.place[0] + middle + start;
        let k = far.partition_point(|f| *f <= x).max(1) - 1;
        let k = k.min(ways.len() - 1);
        let on = ((x - far[k]) / (far[k + 1] - far[k])).clamp(0.0, 1.0);
        let way = plus(times(turns[k], 1.0 - on), turns[k + 1], on);
        let way = if long(way) > 1e-9 { unit(way, way) } else { ways[k] };
        let top = plus(up, way, -dot(up, way));
        if copy.thing.is_none() {
            continue;
        }
        ensure!(
            long(top) >= 1e-6,
            "The curve runs along Up somewhere. Choose another direction for Up"
        );
        let top = unit(top, top);
        let out = cross(way, top);
        let at = plus(place[k], ways[k], x - far[k]);
        let turn: Turn = std::array::from_fn(|i| [way[i], top[i], out[i]]);
        copy.turn = both(&turn, &copy.turn);
        copy.place = plus(plus(plus(at, top, copy.place[1]), out, copy.place[2]), way, -middle);
    }
    let mut made = of.clone();
    let place = placed.iter().flat_map(|copy| copy.place.map(|x| x as f32)).collect();
    made.points
        .set("P", Column::from_vec(call.bench, &of.points.cuts, 3, place)?);
    let turns: Vec<Turn> = placed.iter().map(|copy| copy.turn).collect();
    Ok(vec![made.with_turns(call.bench, &turns)?.into()])
}
