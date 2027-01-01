// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands in a window from top to bottom: texts, lists, bars, icons, lines, buttons, and these side by side.

use anyhow::Result;
use orrastra_scene::{Map, Value};

use super::icons::{icon, named};
use super::looks::Rgb;
use super::sheets::{Layer, P2, Sheets, Stands, diamond, disc, ink, lit, outline, plus, rect, ring, smaller};
use super::writing::{Ask, LINE, Put, Style, Words, counted, said};
use super::{activity, held};
use crate::shapes::text::area::Area;

/// Rows of a list that are shown, at the most.
const ROWS: usize = 200;

/// Something in a window.
pub(super) trait Part {
    /// The room it takes.
    fn high(&self) -> f64;
    /// How long it takes to write, in letters.
    fn weight(&self) -> f64;
    /// Puts it with its corner at the top left there, this share of it written.
    fn draw(&self, out: &mut Sheets, style: &Style, at: P2, share: f64) -> Result<()>;
}

/// The settings of a part.
#[derive(Clone, Copy)]
pub(super) struct Of<'a>(pub &'a Map);

impl<'a> Of<'a> {
    pub fn number(self, id: &str) -> f64 {
        match self.0.get(id) {
            Some(Value::Bool(yes)) => f64::from(u8::from(*yes)),
            value => value.and_then(Value::number).unwrap_or(0.0),
        }
    }

    /// A count, with no more than this.
    pub fn many(self, id: &str, most: usize) -> usize {
        (self.number(id).max(0.0) as usize).min(most)
    }

    pub fn on(self, id: &str) -> bool {
        self.number(id) != 0.0
    }

    pub fn text(self, id: &str) -> &'a str {
        self.0.get(id).and_then(Value::text).unwrap_or_default()
    }

    pub fn rgb(self, id: &str) -> Rgb {
        self.0.get(id).and_then(Value::numbers).unwrap_or([1.0; 3])
    }

    /// The name of its color, and the color of its own if that is what it has.
    pub fn role(self) -> (&'a str, Option<Rgb>) {
        let role = self.text("colour");
        (role, (role == "own").then(|| self.rgb("own_colour")))
    }

    pub fn color(self, style: &Style) -> Rgb {
        let (role, own) = self.role();
        style.color(role, own)
    }

    /// How much of it is there when this share is written.
    pub fn shown(self, share: f64) -> f64 {
        (share * self.number("shown")).clamp(0.0, 1.0)
    }
}

/// What is wired into a window.
#[derive(Clone)]
pub(super) enum Item {
    /// A part by the type of its node, with its settings.
    Part(String, Map),
    /// Any geometry: which one, and how wide and high it is.
    Shape(usize, P2),
}

pub(super) fn part(style: &Style, item: &Item, wide: f64) -> Result<Box<dyn Part>> {
    let (kind, map) = match item {
        Item::Part(kind, map) => (kind, map),
        Item::Shape(which, size) => return Ok(Box::new(Shape::new(style, *which, *size, wide))),
    };
    let of = Of(map);
    Ok(match &**kind {
        "window_text" => Box::new(Text::new(style, map, wide)?),
        "window_list" => Box::new(List::new(style, map, wide)?),
        "window_bar" => Box::new(Bar::new(style, map, wide)?),
        "window_icon" => Box::new(Icon {
            size: (of.number("size") * style.size).min(wide),
            map: map.clone(),
            wide,
            more: 0.2 * style.size,
        }),
        "window_line" => Box::new(Line {
            high: of.number("room") * style.size,
            map: map.clone(),
            wide,
        }),
        "window_buttons" => Box::new(Buttons::new(style, map, wide)),
        "window_columns" => Box::new(Side::new(style, map, wide)?),
        other => return activity::part(style, other, map, wide),
    })
}

/// How far each of several things is written when this share of them all is.
pub(super) fn spread(weights: &[f64], share: f64, together: bool) -> Vec<f64> {
    if together || share >= 1.0 || share <= 0.0 {
        return vec![share.clamp(0.0, 1.0); weights.len()];
    }
    let now = share * weights.iter().sum::<f64>();
    let mut before = 0.0;
    let each = weights.iter().map(|weight| {
        before += weight;
        ((now - before + weight) / weight.max(1e-9)).clamp(0.0, 1.0)
    });
    each.collect()
}

pub(super) fn put<'a>(at: P2, (role, own): (&'a str, Option<Rgb>), share: f64, part: &'static str) -> Put<'a> {
    Put {
        at,
        role,
        own,
        share,
        how: "",
        level: 1.0,
        part,
        plain: false,
    }
}

struct Text {
    words: Words,
    map: Map,
}

impl Text {
    fn new(style: &Style, map: &Map, wide: f64) -> Result<Text> {
        let of = Of(map);
        let ask = Ask {
            size: of.number("size"),
            wide,
            font: of.text("font"),
            across: of.text("across"),
            spacing: of.number("spacing"),
            lines: of.number("lines"),
            bold: false,
        };
        Ok(Text {
            words: style.words(of.text("text"), ask)?,
            map: map.clone(),
        })
    }
}

impl Part for Text {
    fn high(&self) -> f64 {
        if Of(&self.map).text("text").is_empty() {
            0.0
        } else {
            self.words.high
        }
    }

    fn weight(&self) -> f64 {
        self.words.many().max(1) as f64
    }

    fn draw(&self, out: &mut Sheets, style: &Style, at: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let how = of.text("writing");
        let how = if how == "as window" { "" } else { how };
        let put = put(at, of.role(), of.shown(share), "text");
        self.words.write(out, style, Put { how, ..put })
    }
}

/// Rows of columns. `#` starts a heading, `>` a small line under the row before, and `---` is a line across.
struct List {
    map: Map,
    wide: f64,
    /// Each with how high it is, and how long it takes to write.
    rows: Vec<(Row, f64, f64)>,
    /// How much smaller its texts are than they should be, so that they fit.
    fit: f64,
    /// Where each column ends.
    ends: Vec<f64>,
}

enum Row {
    Line,
    Heading(Words),
    Note(Words),
    Cells(Vec<String>),
}

fn cells(row: &str) -> Vec<String> {
    row.split('|').map(|cell| cell.trim().into()).collect()
}

impl List {
    fn new(style: &Style, map: &Map, wide: f64) -> Result<List> {
        let of = Of(map);
        let size = of.number("size");
        let (one, bold) = (style.size * size, of.on("bold"));
        let rows = of.text("rows").split('\n').map(str::trim);
        let rows: Vec<&str> = rows.filter(|row| !row.is_empty()).take(ROWS).collect();
        let mut far: Vec<f64> = vec![0.0];
        for row in rows.iter().filter(|row| !row.starts_with(['#', '>']) && **row != "---") {
            for (i, cell) in cells(row).iter().enumerate() {
                let bold = bold && i > 0;
                let wide = style
                    .words(
                        cell,
                        Ask {
                            size,
                            bold,
                            ..Ask::default()
                        },
                    )?
                    .wide;
                far.resize(far.len().max(i + 1), 0.0);
                far[i] = far[i].max(wide);
            }
        }
        let gap = 0.7 * one;
        let need = far.iter().sum::<f64>() + gap * (far.len() - 1) as f64;
        let fit = if need > wide { wide / need } else { 1.0 };
        let after = |i: usize| far[i + 1..].iter().map(|wide| (wide + gap) * fit).sum::<f64>();
        let ends = (0..far.len()).map(|i| wide - after(i)).collect();
        let many = |words: &Words| words.many().max(1) as f64;
        let of_row = |row: &&str| -> Result<(Row, f64, f64)> {
            let ask = Ask { wide, ..Ask::default() };
            Ok(if *row == "---" {
                (Row::Line, 0.6 * LINE * one, 1.0)
            } else if let Some(text) = row.strip_prefix('#') {
                let font = &style.look.title_font;
                let words = style.words(text.trim(), Ask { size, font, ..ask })?;
                let (high, many) = (1.1 * words.high, many(&words));
                (Row::Heading(words), high, many)
            } else if let Some(text) = row.strip_prefix('>') {
                let words = style.words(
                    text.trim(),
                    Ask {
                        size: 0.8 * size,
                        ..ask
                    },
                )?;
                let (high, many) = (words.high + 0.15 * one, many(&words));
                (Row::Note(words), high, many)
            } else {
                let all = cells(row);
                let letters = all.iter().map(|cell| cell.chars().count()).sum::<usize>();
                (Row::Cells(all), LINE * of.number("lines") * one, letters.max(1) as f64)
            })
        };
        Ok(List {
            rows: rows.iter().map(of_row).collect::<Result<_>>()?,
            map: map.clone(),
            wide,
            fit,
            ends,
        })
    }
}

impl Part for List {
    fn high(&self) -> f64 {
        self.rows.iter().map(|(_, high, _)| high).sum()
    }

    fn weight(&self) -> f64 {
        self.rows.iter().map(|(.., many)| many).sum::<f64>().max(1.0)
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, mut y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let now = share * of.number("shown") * self.weight();
        let (size, bold, count) = (of.number("size") * self.fit, of.on("bold"), of.on("count"));
        let (main, thick) = (style.look.main, 0.02 * style.size);
        let mut before = 0.0;
        for (i, (row, high, many)) in self.rows.iter().enumerate() {
            let share = ((now - before) / many).clamp(0.0, 1.0);
            before += many;
            if share <= 0.0 {
                break;
            }
            let put = |at: P2, role: &'static str| put(at, (role, None), share, "list");
            match row {
                Row::Line => {
                    let line = rect(0.0, -thick, self.wide * share, thick);
                    out.area(Layer::Frame, &line, ink(main, 0.5, [x, y - 0.5 * high], "list"));
                }
                Row::Heading(words) => words.write(out, style, put([x, y - 0.05 * high], "main"))?,
                Row::Note(words) => words.write(out, style, put([x, y], "dim"))?,
                Row::Cells(cells) => {
                    if of.on("stripes") && i % 2 == 0 {
                        let more = 0.25 * style.size;
                        let stripe = rect(-more, -high, self.wide + more, 0.0);
                        out.area(Layer::Bars, &stripe, ink(main, 0.05 * share, [x, y], "list"));
                    }
                    for (j, cell) in cells.iter().enumerate() {
                        let counts = count && j > 0;
                        let text = if counts { counted(cell, share) } else { cell.clone() };
                        let bold = bold && j > 0;
                        let words = style.words(
                            &text,
                            Ask {
                                size,
                                bold,
                                ..Ask::default()
                            },
                        )?;
                        let left = if j == 0 { x } else { x + self.ends[j] - words.wide };
                        let role = if j == 0 { of.role() } else { (of.text("values"), None) };
                        let at = [left, y - 0.5 * (high - words.high)];
                        let (share, how) = if counts {
                            ((3.0 * share).min(1.0), "fade")
                        } else {
                            (share, "")
                        };
                        let put = self::put(at, role, share, "list");
                        words.write(out, style, Put { how, ..put })?;
                    }
                }
            }
            y -= high;
        }
        Ok(())
    }
}

/// A bar that fills with a value.
struct Bar {
    map: Map,
    /// The window's text size.
    unit: f64,
    wide: f64,
    thick: f64,
    /// The room of the texts above it.
    row: f64,
    gap: f64,
    /// How much smaller its texts are than they should be.
    fit: f64,
    /// The room of its number and of its label, when they stand beside it.
    full: f64,
    label: f64,
}

impl Bar {
    fn new(style: &Style, map: &Map, wide: f64) -> Result<Bar> {
        let of = Of(map);
        let (size, label, place) = (of.number("size"), of.text("label"), of.text("place"));
        let numbers = of.text("show") != "nothing";
        let texts = numbers || !label.is_empty();
        let mut bar = Bar {
            map: map.clone(),
            unit: style.size,
            wide,
            thick: of.number("thick") * style.size,
            row: if texts && place == "above" {
                LINE * style.size * size
            } else {
                0.0
            },
            gap: (0.6 * style.size).min(0.05 * wide),
            fit: 1.0,
            full: 0.0,
            label: 0.0,
        };
        if !label.is_empty() {
            bar.label = style.words(label, Ask { size, ..Ask::default() })?.wide;
        }
        if numbers {
            for id in ["least", "value", "most"] {
                let text = bar.number(of.number(id));
                let ask = Ask {
                    size,
                    bold: true,
                    ..Ask::default()
                };
                bar.full = bar.full.max(style.words(&text, ask)?.wide);
            }
        }
        // both get smaller when they don't fit beside each other
        let room = match place {
            "beside" => 0.75 * wide - 2.0 * bar.gap,
            "inside" => wide - 2.0 * bar.gap - 0.4 * style.size,
            _ => wide - bar.gap,
        };
        bar.fit = (room.max(0.05 * wide) / (bar.label + bar.full).max(1e-9)).min(1.0);
        bar.full *= bar.fit;
        let own = bar.label * bar.fit;
        bar.label = own.max(of.number("label_room") * wide).min((room - bar.full).max(own));
        Ok(bar)
    }

    /// Its number as it is written.
    fn number(&self, x: f64) -> String {
        let of = Of(&self.map);
        let (least, most, decimals) = (of.number("least"), of.number("most"), of.many("decimals", 6));
        match of.text("show") {
            "percent" if most > least => said(100.0 * (x - least) / (most - least), decimals, false) + "%",
            "percent" => "0%".into(),
            "value" => said(x, decimals, true),
            _ => format!("{} / {}", said(x, decimals, true), said(most, decimals, true)),
        }
    }

    /// Its outline, and how far its ends lean.
    fn outline(&self, style: &Style, kind: &str, wide: f64) -> (Area, f64) {
        let high = self.thick;
        if kind == "slanted" {
            let lean = (0.6 * high).min(0.2 * wide);
            let (a, b) = (0.5 * wide, 0.5 * high);
            return (
                Area::new(&[vec![[-a, -b], [a - lean, -b], [a, b], [-a + lean, b]]]),
                lean,
            );
        }
        let (corner, size) = match style.look.corner {
            "round" | "scooped" => ("round", 0.5),
            corner => (corner, 0.35),
        };
        let mut whole = outline(wide, high, corner, size * high);
        if kind == "parts" {
            let many = Of(&self.map).many("parts", 500).max(1);
            let step = wide / many as f64;
            let space = (0.25 * step).min(0.12 * style.size);
            let gaps = (1..many).map(|i| {
                let at = -0.5 * wide + i as f64 * step;
                let (left, right) = (at - 0.5 * space, at + 0.5 * space);
                vec![[left, -high], [right, -high], [right, high], [left, high]]
            });
            whole = whole.without(&Area::new(&gaps.collect::<Vec<_>>()));
        }
        (whole, 0.0)
    }
}

impl Part for Bar {
    fn high(&self) -> f64 {
        let of = Of(&self.map);
        let beside = of.text("place") == "beside" && (of.text("show") != "nothing" || !of.text("label").is_empty());
        let line = if beside { self.line() } else { 0.0 };
        self.row + self.thick.max(line) + 0.25 * self.unit
    }

    fn weight(&self) -> f64 {
        12.0 + Of(&self.map).text("label").chars().count() as f64
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let now = of.shown(share);
        if now <= 0.0 {
            return Ok(());
        }
        let (place, label) = (of.text("place"), of.text("label"));
        let come = (4.0 * now).min(1.0);
        let (least, most) = (of.number("least"), of.number("most"));
        let value = least + (of.number("value") - least) * now;
        let part_of = |v: f64| {
            if most > least {
                ((v - least) / (most - least)).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let (mut left, mut right, top) = (x, x + self.wide, y - self.row);
        if place == "beside" {
            left += if label.is_empty() { 0.0 } else { self.label + self.gap };
            right -= if of.text("show") == "nothing" {
                0.0
            } else {
                self.full + self.gap
            };
        }
        let text_at = match place {
            "above" => y - 0.5 * self.row,
            "beside" => top - 0.5 * self.thick.max(self.line()),
            _ => top - 0.5 * self.thick,
        };
        let at = [
            0.5 * (left + right),
            if place == "beside" {
                text_at
            } else {
                top - 0.5 * self.thick
            },
        ];
        let (wide, high) = ((right - left).max(1e-6), self.thick);
        let kind = match of.text("kind") {
            "by look" => style.look.bar,
            kind => kind,
        };
        let (whole, lean) = self.outline(style, kind, wide);
        let line = (0.05 * style.size).min(0.2 * high);
        let color = of.color(style);
        out.area(Layer::Frame, &ring(&whole, line), ink(color, 0.45 * come, at, "bar"));
        let inside = smaller(&whole, 1.8 * line);
        let inside = if inside.is_empty() { whole } else { inside };
        let outlines = inside.outlines();
        let across = outlines.iter().flatten().map(|p| p[0]);
        let (low, far) = across.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        let between = |a: f64, b: f64| {
            let [from, to] = [a, b].map(|t| low + (far - low) * t);
            // an end that leans leans the same everywhere, and nothing of the two outer ones is left out
            let from = from - if a <= 0.0 { lean } else { 0.0 };
            let to = to + if b >= 1.0 { lean } else { 0.0 };
            let corners = vec![
                [from - lean, -high],
                [to - lean, -high],
                [to + lean, high],
                [from + lean, high],
            ];
            inside.within(&Area::new(&[corners]))
        };
        let filled = part_of(value);
        if filled > 0.0 {
            let piece = between(0.0, filled);
            let flat = piece.filled();
            let bright = |p: &P2| {
                let along = ((p[0] - low) / (far - low).max(1e-9)).clamp(0.0, 1.0);
                lit(plus(*p, at), color.map(|c| c * (0.45 + 0.75 * along)), come)
            };
            out.on(Layer::Bars)
                .add(flat.place.iter().map(bright), flat.triangles, "bar");
            if style.halo > 0.0 {
                let wide = 0.5 * high + 0.1 * style.size;
                out.glow(&piece, wide, false, false, ink(color, 0.5 * come, at, "bar"));
            }
        }
        if of.on("trail") {
            let was = part_of(least + (of.number("before") - least) * now);
            if was > filled {
                let ink = ink(style.look.text, 0.35 * come, at, "trail");
                out.area(Layer::Bars, &between(filled, was), ink);
            }
        }
        let size = of.number("size") * self.fit;
        let more = if place == "inside" { 0.35 * style.size } else { 0.0 };
        let share = (2.0 * now).min(1.0);
        if !label.is_empty() {
            let words = style.words(label, Ask { size, ..Ask::default() })?;
            let at = [x + more, text_at + 0.5 * words.high];
            words.write(out, style, put(at, ("text", None), share, "bar"))?;
        }
        if of.text("show") != "nothing" {
            let bold = Ask {
                size,
                bold: true,
                ..Ask::default()
            };
            let words = style.words(&self.number(value), bold)?;
            let at = [x + self.wide - words.wide - more, text_at + 0.5 * words.high];
            let role = if place == "inside" { ("text", None) } else { of.role() };
            let put = put(at, role, share, "bar");
            words.write(out, style, Put { how: "fade", ..put })?;
        }
        Ok(())
    }
}

impl Bar {
    /// How high a line of its texts is.
    fn line(&self) -> f64 {
        LINE * self.unit * Of(&self.map).number("size")
    }
}

struct Icon {
    map: Map,
    wide: f64,
    size: f64,
    more: f64,
}

impl Part for Icon {
    fn high(&self) -> f64 {
        self.size + self.more
    }

    fn weight(&self) -> f64 {
        4.0
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let (of, s) = (Of(&self.map), self.size);
        let now = of.shown(share);
        let Some(which) = named(of.text("icon")).filter(|_| now > 0.0) else {
            return Ok(());
        };
        let free = match of.text("across") {
            "left" => 0.0,
            "right" => 1.0,
            _ => 0.5,
        };
        let at = [x + free * (self.wide - s) + 0.5 * s, y - 0.5 * self.high()];
        let color = of.color(style);
        let ring = of.on("ring");
        let grown = s * (1.0 - 0.3 * (1.0 - now).powi(3)) * if ring { 0.62 } else { 1.0 };
        let sign = icon(which).put(|[x, y]| [(x - 0.5) * grown, (y - 0.5) * grown]);
        if ring {
            let around = disc(0.5 * s).without(&disc(0.44 * s));
            out.area(Layer::Frame, &around, ink(color, 0.8 * now, at, "icon"));
        }
        out.area(Layer::Text, &sign, ink(color, now, at, "icon"));
        if style.halo > 0.0 {
            let wide = 0.1 * s + 0.1 * style.size;
            out.glow(&sign, wide, false, false, ink(color, 0.6 * now, at, "icon"));
        }
        Ok(())
    }
}

struct Line {
    map: Map,
    wide: f64,
    high: f64,
}

impl Part for Line {
    fn high(&self) -> f64 {
        self.high
    }

    fn weight(&self) -> f64 {
        3.0
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let at = [x + 0.5 * self.wide, y - 0.5 * self.high];
        let wide = self.wide * share.clamp(0.0, 1.0);
        rule(out, style, wide, of.text("kind"), (of.color(style), 0.8), at, "line");
        Ok(())
    }
}

/// A line across, with its middle there.
pub(super) fn rule(
    out: &mut Sheets,
    style: &Style,
    wide: f64,
    kind: &str,
    (color, level): (Rgb, f64),
    at: P2,
    part: &'static str,
) {
    let (t, a) = (0.025 * style.size, 0.5 * wide);
    if kind == "none" || wide <= 0.0 {
        return;
    }
    if kind == "dots" {
        let many = ((wide / (0.35 * style.size)) as usize).clamp(2, 1000);
        let dot = disc(1.5 * t);
        for k in 0..many {
            let along = -a + (k as f64 + 0.5) * wide / many as f64;
            out.area(Layer::Frame, &dot, ink(color, level, plus(at, [along, 0.0]), part));
        }
        return;
    }
    let mut from = 0.0;
    if kind == "diamond" {
        let s = (0.16 * style.size).min(0.25 * wide);
        out.area(Layer::Frame, &diamond(s), ink(color, level, at, part));
        from = 1.8 * s;
    }
    let end = if kind == "plain" { 1.0 } else { 0.0 };
    let ink = ink(color, level, at, part);
    out.four(
        Layer::Frame,
        [[from, -t], [a, -t], [a, t], [from, t]],
        [1.0, end, end, 1.0],
        ink,
    );
    out.four(
        Layer::Frame,
        [[-a, -t], [-from, -t], [-from, t], [-a, t]],
        [end, 1.0, 1.0, end],
        ink,
    );
}

struct Buttons {
    map: Map,
    names: Vec<String>,
    gap: f64,
    each: f64,
    left: f64,
    tall: f64,
    high: f64,
}

impl Buttons {
    fn new(style: &Style, map: &Map, wide: f64) -> Buttons {
        let of = Of(map);
        let mut names = cells(of.text("labels"));
        names.retain(|name| !name.is_empty());
        names.truncate(20);
        let n = names.len().max(1) as f64;
        let gap = (0.6 * style.size).min(0.25 * wide / n);
        let (full, share) = ((wide - gap * (n - 1.0)) / n, of.on("share"));
        let each = if share {
            full
        } else {
            full.min(of.number("wide") * style.size)
        };
        let tall = 1.9 * style.size * of.number("size");
        Buttons {
            left: if share {
                0.0
            } else {
                0.5 * (wide - n * each - (n - 1.0) * gap)
            },
            high: tall + 0.3 * style.size,
            map: map.clone(),
            names,
            gap,
            each,
            tall,
        }
    }
}

impl Part for Buttons {
    fn high(&self) -> f64 {
        self.high
    }

    fn weight(&self) -> f64 {
        4.0 * self.names.len().max(1) as f64
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let of = Of(&self.map);
        let (color, look) = (of.color(style), &style.look);
        let shape = outline(self.each, self.tall, look.corner, 0.28 * self.tall);
        let line = 0.045 * style.size;
        let room = (self.each - 0.8 * style.size).max(0.6 * self.each);
        for (i, name) in self.names.iter().enumerate() {
            let now = (share * self.names.len() as f64 - i as f64).clamp(0.0, 1.0);
            if now <= 0.0 {
                break;
            }
            let along = self.left + i as f64 * (self.each + self.gap) + 0.5 * self.each;
            let at = [x + along, y - 0.5 * self.high];
            let ink = |level: f64| ink(color, level * now, at, "button");
            let picked = i + 1 == of.many("picked", 100);
            if picked {
                out.area(Layer::Bars, &shape, ink(0.9));
                if style.halo > 0.0 {
                    out.glow(&shape, 0.5 * style.size, false, false, ink(0.7));
                }
            } else {
                out.area(Layer::Frame, &ring(&shape, line), ink(0.8));
                out.area(Layer::Bars, &smaller(&shape, line), ink(0.06));
            }
            let ask = Ask {
                size: of.number("size"),
                font: &look.title_font,
                ..Ask::default()
            };
            let words = style.fitted(name, ask, room)?;
            let role = if picked {
                ("own", Some(look.panel[0]))
            } else {
                ("text", None)
            };
            let put = put(
                [at[0] - 0.5 * words.wide, at[1] + 0.5 * words.high],
                role,
                now,
                "button",
            );
            let put = Put {
                how: "fade",
                plain: picked,
                ..put
            };
            words.write(out, style, put)?;
        }
        Ok(())
    }
}

/// Parts beside each other.
struct Side {
    /// Each with how far right it stands.
    parts: Vec<(Box<dyn Part>, f64)>,
    /// How much of the free room is above a part that is less high than the others.
    above: f64,
}

impl Side {
    fn new(style: &Style, map: &Map, wide: f64) -> Result<Side> {
        let (of, items) = (Of(map), held(map));
        let words = of.text("widths").split(|c: char| !c.is_ascii_digit() && c != '.');
        let mut shares: Vec<f64> = words.filter_map(|word| word.parse().ok()).collect();
        shares.resize(items.len(), 1.0);
        let all = Some(shares.iter().sum::<f64>()).filter(|all| *all > 0.0).unwrap_or(1.0);
        let gap = of.number("gap") * style.size;
        let room = (wide - gap * (items.len().max(1) - 1) as f64).max(0.05 * wide);
        let (mut parts, mut at) = (vec![], 0.0);
        for (item, share) in items.iter().zip(shares) {
            let wide = (room * share / all).max(1e-4);
            parts.push((part(style, item, wide)?, at));
            at += wide + gap;
        }
        let above = match of.text("up") {
            "middle" => 0.5,
            "bottom" => 1.0,
            _ => 0.0,
        };
        Ok(Side { parts, above })
    }
}

impl Part for Side {
    fn high(&self) -> f64 {
        self.parts.iter().map(|(part, _)| part.high()).fold(0.0, f64::max)
    }

    fn weight(&self) -> f64 {
        self.parts.iter().map(|(part, _)| part.weight()).sum::<f64>().max(1.0)
    }

    fn draw(&self, out: &mut Sheets, style: &Style, [x, y]: P2, share: f64) -> Result<()> {
        let weights: Vec<f64> = self.parts.iter().map(|(part, _)| part.weight()).collect();
        let high = self.high();
        for ((part, along), share) in self.parts.iter().zip(spread(&weights, share, false)) {
            if share > 0.0 {
                let at = [x + along, y - self.above * (high - part.high())];
                part.draw(out, style, at, share)?;
            }
        }
        Ok(())
    }
}

/// Any geometry, as large as it is unless the window is narrower.
struct Shape {
    which: usize,
    size: f64,
    wide: f64,
    high: f64,
}

impl Shape {
    fn new(style: &Style, which: usize, [across, tall]: P2, wide: f64) -> Shape {
        let size = (wide / across.max(1e-9)).min(1.0);
        Shape {
            which,
            size,
            wide,
            high: tall * size + 0.2 * style.size,
        }
    }
}

impl Part for Shape {
    fn high(&self) -> f64 {
        self.high
    }

    fn weight(&self) -> f64 {
        6.0
    }

    fn draw(&self, out: &mut Sheets, _: &Style, [x, y]: P2, share: f64) -> Result<()> {
        out.shapes.push(Stands {
            which: self.which,
            size: self.size * (1.0 - (1.0 - share.min(1.0)).powi(3)),
            at: [x + 0.5 * self.wide, y - 0.5 * self.high],
        });
        Ok(())
    }
}
