// SPDX-License-Identifier: GPL-3.0-or-later
//! Colors and lines of the node editor, and the sheets for a canvas that is seen from far away: a job makes them once for each
//! version, and moving over them costs nothing, however many cards there are.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_core::{Canvas, CardKind, CardWire, Job, NodeCard, TITLE};
use orrastra_ui::{Color, Quad, Rect, Sheet, rect, theme as t};

/// What a canvas looks like from far away, twice: as it is, and with wires that are one where they lie on each other.
pub struct Drawn {
    pub far: Arc<Sheet>,
    pub farthest: Arc<Sheet>,
    /// What everything takes up.
    pub whole: Rect,
}

impl Default for Drawn {
    fn default() -> Drawn {
        let none = Arc::new(Sheet { quads: vec![] });
        Drawn {
            far: none.clone(),
            farthest: none,
            whole: Rect::default(),
        }
    }
}

/// The families of nodes, each with its color, as in the old app.
fn family(group: &str) -> Color {
    Color::hex(match group {
        "geometry" | "terrain" | "windows" | "plants" | "village" | "scatter" => 0x3fd494,
        "material" | "field" | "paint" | "skin" => 0xc48cff,
        "source" | "particles" | "effects" => 0xff6bb0,
        "gas" | "zone" | "simulation" | "solver" => 0x5c7cff,
        "hair" => 0xbca275,
        "output" => 0xeef2f7,
        _ => 0x9eb5d0,
    })
}

/// The colors a person can give to a card or a frame.
pub fn named(color: &str) -> Option<Color> {
    Some(match color {
        "geometry" => Color::hex(0x3fd494),
        "objects" => Color::hex(0xf2a254),
        "solver" => Color::hex(0x5c7cff),
        "field" => Color::hex(0xc48cff),
        "coupling" => Color::hex(0x38b6c4),
        "amber" => t::AMBER,
        "red" => Color::hex(0xf0746e),
        "cyan" => t::CYAN,
        "paper" => Color::hex(0xe8dfc4),
        "grey" => Color::hex(0x9a9a9a),
        _ => return None,
    })
}

pub fn color(card: &NodeCard) -> Color {
    let own = card.color.as_deref().and_then(named);
    own.unwrap_or_else(|| match card.kind {
        CardKind::Node => family(&card.family),
        CardKind::Frame => named("geometry").unwrap_or(t::TEXT_FAINT),
        _ => t::TEXT_FAINT,
    })
}

/// What runs through a wire, by color.
pub fn carries(what: &str) -> Color {
    Color::hex(match what {
        "geometry" => 0x00d6a3,
        "field" => 0xc48cff,
        "value" => 0xb4b4b4,
        "text" => 0x70b2ff,
        "objects" => 0xf2a254,
        "bundle" | "coupling" => 0x38b6c4,
        "zone" => 0x5c7cff,
        "light" => 0xffd75e,
        "shader" | "texture" | "layers" | "skin" => 0xeb7582,
        "solver" => 0x7f95ff,
        _ => 0xd8c46a,
    })
}

pub fn place(card: &NodeCard) -> Rect {
    rect(card.at[0], card.at[1], card.width, card.height)
}

/// The points of a wire over the places it goes through, `fine` to each part.
pub fn curve(way: &[[f32; 2]], fine: usize) -> Vec<[f32; 2]> {
    let mut all = Vec::with_capacity(way.len() * fine);
    all.extend(way.first());
    for two in way.windows(2) {
        let [a, b] = [two[0], two[1]];
        let pull = ((b[0] - a[0]).abs() * 0.5).clamp(20.0, 120.0);
        let (x1, x2) = (a[0] + pull, b[0] - pull);
        all.extend((1..=fine).map(|i| {
            let s = i as f32 / fine as f32;
            let r = 1.0 - s;
            let x = r * r * r * a[0] + 3.0 * r * r * s * x1 + 3.0 * r * s * s * x2 + s * s * s * b[0];
            let y = (r * r * r + 3.0 * r * r * s) * a[1] + (3.0 * r * s * s + s * s * s) * b[1];
            [x, y]
        }));
    }
    all
}

pub fn color_of(canvas: &Canvas, wire: &CardWire) -> Color {
    let card = &canvas.cards[wire.from[0] as usize];
    let plug = card.outputs.get(wire.from[1] as usize);
    plug.map_or(t::TEXT_FAINT, |p| carries(&p.carries))
}

/// Wires so far away that what lies within `CLOSE` of each other looks like one. In a sheet that is all one long column each spot
/// had a thousand wires on it, and a good card needed 20 ms for them.
fn merged(wires: impl Iterator<Item = [[f32; 2]; 2]>) -> Vec<Quad> {
    const CLOSE: f32 = 32.0; // a pixel at `FARTHEST`
    const MOST: i64 = 1000; // tracks for one wire; a card can lie anywhere
    let line = |a, b| Quad::line(a, b, 1.5, t::TEXT_FAINT.thin(0.8));
    let mut quads = vec![];
    // The steep ones by column, the others by row: from where to where each is covered.
    let mut tracks: HashMap<(usize, i32), Vec<[f32; 2]>> = HashMap::new();
    for [a, b] in wires {
        let across = usize::from((b[0] - a[0]).abs() > (b[1] - a[1]).abs());
        let along = 1 - across;
        let (a, b) = if a[across] <= b[across] { (a, b) } else { (b, a) };
        let [first, last] = [a, b].map(|p| (p[across] / CLOSE).floor() as i32);
        if i64::from(last) - i64::from(first) > MOST {
            quads.push(line(a, b));
            continue;
        }
        let slope = (b[along] - a[along]) / (b[across] - a[across]).max(1e-3);
        for track in first..=last {
            let end = |x: f32| a[along] + (x.clamp(a[across], b[across]) - a[across]) * slope;
            let (from, to) = (end(track as f32 * CLOSE), end((track + 1) as f32 * CLOSE));
            let (from, to) = if first == last {
                (a[along], b[along])
            } else {
                (from, to)
            };
            tracks
                .entry((across, track))
                .or_default()
                .push([from.min(to), from.max(to)]);
        }
    }
    for ((across, track), mut spans) in tracks {
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let middle = (track as f32 + 0.5) * CLOSE;
        let mut whole: Vec<[f32; 2]> = vec![];
        for span in spans {
            match whole.last_mut() {
                Some(last) if span[0] <= last[1] + CLOSE => last[1] = last[1].max(span[1]),
                _ => whole.push(span),
            }
        }
        quads.extend(whole.into_iter().map(|span| {
            let [a, b] = span.map(|x| if across == 0 { [middle, x] } else { [x, middle] });
            line(a, b)
        }));
    }
    quads
}

/// The two things that make a card a card from any distance: its body, and its head in its color.
pub fn body(card: &NodeCard) -> [(Rect, Color); 2] {
    let (r, color) = (place(card), color(card));
    let (ground, strong) = if card.muted { (t::PANEL, 0.22) } else { (t::CARD, 0.6) };
    let head = rect(r.x + 1.0, r.y + 1.0, r.w - 2.0, TITLE - 1.0);
    [(r, ground), (head, color.thin(strong))]
}

pub fn draw(canvas: &Canvas, job: &Job) -> Result<Drawn> {
    let mut far = Vec::with_capacity(canvas.wires.len() * 6 + canvas.cards.len() * 2);
    let mut around: Option<[f32; 4]> = None;
    let areas = canvas.frames.iter().map(|f| (f.area, &f.color));
    let areas = areas.chain(canvas.notes.iter().map(|n| (n.area, &n.color)));
    for ([x, y, w, h], color) in areas {
        let color = named(color).unwrap_or(t::TEXT_FAINT);
        far.push(Quad::plain(rect(x, y, w, h), color.thin(0.12)).round(t::PANEL_RADIUS));
    }
    let mut few = far.clone();
    for (i, wire) in canvas.wires.iter().enumerate() {
        if i % 1024 == 0 {
            job.check()?;
        }
        let points = curve(&canvas.way(wire), 6);
        let color = color_of(canvas, wire).thin(0.7);
        far.extend(points.windows(2).map(|two| Quad::line(two[0], two[1], 2.0, color)));
    }
    few.extend(merged(canvas.wires.iter().flat_map(|w| {
        let way = canvas.way(w);
        (1..way.len()).map(move |i| [way[i - 1], way[i]])
    })));
    for (i, card) in canvas.cards.iter().enumerate() {
        if i % 1024 == 0 {
            job.check()?;
        }
        let quads = body(card).map(|(r, color)| Quad::plain(r, color).round(t::PANEL_RADIUS));
        far.extend(quads);
        few.extend(quads);
        let r = place(card);
        let [a, b, c, d] = around.unwrap_or([r.x, r.y, r.right(), r.bottom()]);
        around = Some([a.min(r.x), b.min(r.y), c.max(r.right()), d.max(r.bottom())]);
    }
    Ok(Drawn {
        far: Arc::new(Sheet { quads: far }),
        farthest: Arc::new(Sheet { quads: few }),
        whole: around.map_or(Rect::default(), |[a, b, c, d]| rect(a, b, c - a, d - b)),
    })
}

#[cfg(test)]
mod tests {
    /// This once took all the memory.
    #[test]
    fn a_card_can_lie_very_far_away() {
        let wires = [
            [[0.0, 0.0], [3e9, 4e9]],
            [[0.0, 0.0], [10.0, 90.0]],
            [[0.0, 0.0], [10.0, 90.0]],
        ];
        assert_eq!(super::merged(wires.into_iter()).len(), 2);
    }
}
