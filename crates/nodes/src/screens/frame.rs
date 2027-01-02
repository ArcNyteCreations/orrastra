// SPDX-License-Identifier: GPL-3.0-or-later
//! The window itself: its panel, its border and its title, with its parts laid out in it from top to bottom.

use anyhow::{Result, ensure};

use super::opening::Opening;
use super::parts::{Item, part, put, rule, spread};
use super::sheets::{Layer, Lit, Sheets, diamond, ink, outline, rect, ring, smaller};
use super::writing::{Ask, Put, Style, Words, capitals};
use crate::shapes::text::area::Area;

/// The settings of a window. Lengths are in meters.
pub(super) struct Frame<'a> {
    pub width: f64,
    pub least: f64,
    pub padding: f64,
    pub gap: f64,
    pub corner: &'a str,
    pub corner_size: f64,
    pub border: &'a str,
    pub line: f64,
    pub heading: &'a str,
    pub title: &'a str,
    pub title_size: f64,
    /// How bright the scan lines are, and how far they moved.
    pub scan_lines: f64,
    pub scanned: f64,
    pub depth: f64,
    pub glow: f64,
    pub together: bool,
    pub opening: &'a str,
    pub seed: u64,
}

/// How far one layer stands in front of the other.
pub(super) fn apart(depth: f64) -> f64 {
    depth.max(0.0) / 3.0 + 4e-4
}

/// Each layer a little in front of the one before: `depth` from the panel to the text.
pub(super) fn settle(sheets: &mut Sheets, depth: f64) {
    let d = apart(depth);
    for (sheet, (at, own)) in sheets
        .of
        .iter_mut()
        .zip([(0.0, 0.0), (0.5, 0.4), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)])
    {
        sheet.points.iter_mut().for_each(|p| p.at[2] = d * (at + own * p.at[2]));
    }
}

/// A window with 0 in its middle, and how high it is. `written` and `open` go from 0 to 1.
pub(super) fn built(style: &Style, frame: &Frame, items: &[Item], written: f64, open: f64) -> Result<(Sheets, f64)> {
    let (look, size) = (&style.look, style.size);
    let inner = frame.width - 2.0 * frame.padding;
    ensure!(
        inner >= 0.1 * frame.width,
        "The padding leaves no room in the window. Make it wider, or the padding smaller"
    );
    let (mut title, mut head) = (None, 0.0);
    if !frame.title.is_empty() {
        let mut text = if look.capitals {
            capitals(frame.title)
        } else {
            frame.title.into()
        };
        if frame.heading == "brackets" {
            text = format!("[ {text} ]");
        }
        let room = inner
            * if matches!(frame.heading, "line under" | "bar") {
                0.94
            } else {
                0.86
            };
        let ask = Ask {
            size: frame.title_size,
            font: &look.title_font,
            spacing: 1.0 + 0.5 * (look.wide - 1.0),
            ..Ask::default()
        };
        let words = style.fitted(&text, ask, room)?;
        head = words.high + size * if frame.heading == "brackets" { 0.15 } else { 0.35 };
        title = Some(words);
    }
    let parts: Vec<_> = items
        .iter()
        .map(|item| part(style, item, inner))
        .collect::<Result<_>>()?;
    let stripe = if frame.border == "stripes" { 0.55 * size } else { 0.0 };
    let body = parts.iter().map(|part| part.high()).sum::<f64>() + frame.gap * (parts.len().max(1) - 1) as f64;
    let between = if title.is_some() && !parts.is_empty() {
        frame.gap
    } else {
        0.0
    };
    let high = (2.0 * (frame.padding + stripe) + head + between + body)
        .max(frame.least)
        .max(0.02 * frame.width);
    let mut out = Sheets::default();
    if open <= 0.0 {
        return Ok((out, high));
    }
    let half = [0.5 * frame.width, 0.5 * high];
    let shape = outline(frame.width, high, frame.corner, frame.corner_size);
    panel(&mut out, style, frame, &shape, half);
    border(&mut out, style, frame, &shape, half, stripe);
    let mut y = half[1] - frame.padding - stripe;
    let weights = title.iter().map(|title| title.many().max(4) as f64);
    let weights: Vec<f64> = weights.chain(parts.iter().map(|part| part.weight())).collect();
    let mut shares = spread(&weights, written, frame.together).into_iter();
    if let Some(words) = &title {
        heading(
            &mut out,
            style,
            frame.heading,
            words,
            y,
            inner,
            shares.next().unwrap_or(1.0),
        )?;
        y -= head + frame.gap;
    }
    for (part, share) in parts.iter().zip(shares) {
        if share > 0.0 {
            part.draw(&mut out, style, [-0.5 * inner, y], share)?;
        }
        y -= part.high() + frame.gap;
    }
    settle(&mut out, frame.depth);
    if open < 1.0 {
        let how = Opening {
            style,
            frame,
            half,
            open,
            how: frame.opening,
            seed: frame.seed,
        };
        how.apply(&mut out);
        out.shapes.iter_mut().for_each(|shape| shape.size *= open);
    }
    Ok((out, high))
}

fn panel(out: &mut Sheets, style: &Style, frame: &Frame, shape: &Area, [a, b]: [f64; 2]) {
    let look = &style.look;
    let flat = shape.filled();
    let points = flat.place.iter().map(|[x, y]| {
        let up = (0.5 + 0.5 * y / b.max(1e-9)).clamp(0.0, 1.0);
        Lit {
            at: [*x, *y, 0.0],
            color: std::array::from_fn(|k| look.panel[0][k] * (1.0 - up) + look.panel[1][k] * up),
            level: 1.0,
        }
    });
    out.on(Layer::Panel).add(points, flat.triangles, "panel");
    if frame.scan_lines > 0.0 {
        let step = (0.16 * style.size).max(2.0 * b / 400.0);
        let first = -b - step + (0.02 * frame.scanned).rem_euclid(step);
        let rows = (0..(2.0 * b / step) as usize + 2).filter_map(|i| {
            let y = first + step * i as f64;
            let (low, top) = (y.max(-b), (y + 0.4 * step).min(b));
            (top > low).then(|| vec![[-a, low], [a, low], [a, top], [-a, top]])
        });
        let rows = Area::new(&rows.collect::<Vec<_>>()).within(shape);
        let ink = ink(look.main, 0.09 * frame.scan_lines, [0.0; 2], "scan lines");
        out.area(Layer::Bars, &rows, ink);
    }
    if frame.glow > 0.0 {
        let ink = |level: f64| ink(look.main, level, [0.0; 2], "glow");
        out.glow(shape, 0.9 * frame.glow, true, true, ink(0.35));
        out.glow(shape, frame.glow, false, true, ink(0.6));
    }
}

fn border(out: &mut Sheets, style: &Style, frame: &Frame, shape: &Area, [a, b]: [f64; 2], stripe: f64) {
    let (look, t, size) = (&style.look, frame.line, style.size);
    if frame.border == "none" || t <= 0.0 {
        return;
    }
    let main = |level: f64, part: &'static str| ink(look.main, level, [0.0; 2], part);
    match frame.border {
        "double" => {
            out.area(Layer::Frame, &ring(shape, t), main(1.0, "border"));
            let inner = smaller(shape, 3.0 * t);
            out.area(Layer::Frame, &ring(&inner, 0.45 * t), main(0.6, "border"));
            let s = (0.44 * a.min(b)).min(3.0 * size);
            let ends = rect(-a, b - 2.4 * t, -a + s, b).and(&rect(a - s, -b, a, -b + 2.4 * t));
            let ink = ink(look.text, 0.9, [0.0; 2], "border");
            out.area(Layer::Bars, &ends.within(shape), ink);
        }
        "corners" => {
            out.area(Layer::Frame, &ring(shape, 0.4 * t), main(0.4, "border"));
            let s = (0.6 * a.min(b)).min(2.2 * size);
            let corners = rect(-a, -b, a, b)
                .without(&rect(-a + s, -b - s, a - s, b + s))
                .without(&rect(-a - s, -b + s, a + s, b - s));
            out.area(Layer::Bars, &ring(shape, 1.8 * t).within(&corners), main(1.0, "border"));
            // small ticks along the foot
            for k in 0..9 {
                let x = (f64::from(k) - 4.0) * 0.35 * size;
                let high = if k % 4 == 0 { 6.0 } else { 4.0 };
                let tick = rect(x - 0.5 * t, -b + 2.2 * t, x + 0.5 * t, -b + high * t);
                out.area(Layer::Frame, &tick, main(0.6, "ticks"));
            }
        }
        "ornate" => {
            out.area(Layer::Frame, &ring(shape, t), main(1.0, "border"));
            let inner = smaller(shape, 3.2 * t);
            out.area(Layer::Frame, &ring(&inner, 0.4 * t), main(0.7, "border"));
            let c = if matches!(frame.corner, "scooped" | "cut") {
                frame.corner_size
            } else {
                0.0
            };
            let r = 0.2 * size;
            let (around, jewel) = (diamond(r).without(&diamond(0.55 * r)), diamond(0.32 * r));
            for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                let at = [sx * (a - 0.3 * c), sy * (b - 0.3 * c)];
                let ink = |color| ink(color, 1.0, at, "ornament");
                out.area(Layer::Bars, &around, ink(look.main));
                out.area(Layer::Bars, &jewel, ink(look.text));
            }
            // a jewel with two leaves in the middle of the top and the foot
            let leaf = Area::new(&[vec![[1.7, 0.0], [2.6, -0.55], [5.2, 0.0], [2.6, 0.55]]]);
            for sy in [-1.0, 1.0] {
                let at = [0.0, sy * (b - 0.5 * t)];
                let ink = |level| ink(look.main, level, at, "ornament");
                out.area(Layer::Bars, &diamond(1.3 * r), ink(1.0));
                for sx in [-1.0, 1.0] {
                    let leaf = leaf.put(|[x, y]| [sx * x * r, y * r]);
                    out.area(Layer::Bars, &leaf, ink(0.85));
                }
            }
        }
        kind => {
            out.area(Layer::Frame, &ring(shape, t), main(1.0, "border"));
            if kind == "stripes" {
                // a band of hazard stripes inside the top and the foot
                let edges = rect(-a, b - 0.8 * stripe, a, b).and(&rect(-a, -b, a, -b + 0.8 * stripe));
                let band = smaller(shape, 2.2 * t).within(&edges);
                let many = ((2.0 * (a + b) / stripe.max(1e-9)) as usize + 4).min(4000);
                let leans = (0..many).map(|i| {
                    let x = -a - 2.0 * b + stripe * (i as f64 - 1.0);
                    let (far, top) = (x + 0.5 * stripe, x + 2.0 * b);
                    vec![[x, -b], [far, -b], [far + 2.0 * b, b], [top, b]]
                });
                let leans = Area::new(&leans.collect::<Vec<_>>());
                out.area(Layer::Bars, &band.within(&leans), main(0.75, "stripes"));
            }
        }
    }
}

fn heading(out: &mut Sheets, style: &Style, kind: &str, words: &Words, y: f64, inner: f64, share: f64) -> Result<()> {
    if share <= 0.0 {
        return Ok(());
    }
    let (look, size) = (&style.look, style.size);
    let wide = (2.0 * share).min(1.0);
    if kind == "bar" {
        let (high, more) = (0.98 * words.high, 0.35 * size);
        let (left, most) = (-0.5 * inner - more, 0.5 * inner + more);
        let end = left + words.wide + 2.0 * more;
        let top = (end + 0.5 * high).min(most);
        let bar = Area::new(&[vec![[left, y - high], [end.min(most), y - high], [top, y], [left, y]]]);
        let ink = ink(look.main, 0.95 * (3.0 * share).min(1.0), [0.0; 2], "title");
        out.area(Layer::Bars, &bar, ink);
        let at = [-0.5 * inner, y - 0.5 * high + 0.5 * words.high];
        let put = put(at, ("own", Some(look.panel[0])), share, "title");
        words.write(out, style, Put { plain: true, ..put })?;
        let foot = [0.0, y - high - 0.012 * size];
        rule(
            out,
            style,
            (inner + 2.0 * more) * wide,
            "plain",
            (look.main, 0.8),
            foot,
            "title",
        );
        return Ok(());
    }
    let middle = matches!(kind, "middle" | "brackets");
    let x = -0.5 * if middle { words.wide } else { inner };
    words.write(out, style, put([x, y], ("title", None), share, "title"))?;
    let foot = [0.0, y - words.high - 0.12 * size];
    match kind {
        "line under" => rule(out, style, inner * wide, "plain", (look.main, 0.8), foot, "title"),
        "middle" => rule(
            out,
            style,
            0.8 * inner * wide,
            "diamond",
            (look.main, 0.9),
            foot,
            "title",
        ),
        _ => {}
    }
    Ok(())
}
