// SPDX-License-Identifier: GPL-3.0-or-later
//! What the node editor draws, made ready by a job: boxes and wires as corners for the card, and the words that go on them.
//! It comes in pieces, and a change makes only the pieces new that it touches.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_core::{CARD_WIDTH, Card, Job, LINE, Reading};
use orrastra_scene::{Name, Scene, kind};

const CARDS: usize = 128; // in one piece
const WIRES: usize = 512;
const BENDS: usize = 16; // straight parts in one wire
const PAD: f32 = 10.0;
/// The first line of a card, with its color.
const HEAD: f32 = LINE + 4.0;

const BODY: u32 = 0xff373737;
const RIM: u32 = 0xff1a1a1a;
const FIELD: u32 = 0xff212121;
const WIRE: u32 = 0xff9a9a9a;
const PICKED: u32 = 0xffffffff;
const TEXT: u32 = 0xffe4e4e4;
const DIM: u32 = 0xffcbcbcb;

/// One corner, as `shaders/card.vert` takes it.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    at: [f32; 2],
    local: [f32; 2],
    side: [f32; 2],
    shape: [f32; 2],
    color: [u8; 4],
    edge: [u8; 4],
}

/// Shapes that stay together on the card.
pub struct Piece {
    pub id: u64,
    pub far: bool,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    from: From,
}

/// What a piece was made of, to see whether it is still the same.
#[derive(PartialEq)]
enum From {
    Cards(Vec<*const Card>),
    Wires(Vec<[f32; 4]>),
    Picked(Vec<[f32; 4]>),
}

// SAFETY: the pointers are only compared. The cards they point to are kept by `Drawing::reading`.
unsafe impl Send for From {}
// SAFETY: as above.
unsafe impl Sync for From {}

pub struct Line {
    pub text: String,
    pub at: [f32; 2],
    pub width: f32,
    pub right: bool,
    pub title: bool,
    pub color: u32,
}

/// The words of one card.
pub struct Words {
    pub id: u64,
    pub place: [f32; 4],
    pub lines: Vec<Line>,
    over: Vec<[f32; 4]>,
}

#[derive(Default)]
pub struct Drawing {
    pub version: u64,
    pub pieces: Vec<Arc<Piece>>,
    pub cards: Vec<Arc<Words>>,
    reading: Arc<Reading>,
}

static NEWEST: Mutex<Option<Arc<Drawing>>> = Mutex::new(None);

pub fn newest() -> Arc<Drawing> {
    let mut newest = NEWEST.lock().unwrap_or_else(PoisonError::into_inner);
    newest.get_or_insert_default().clone()
}

/// Gives back the one before, to be dropped where nobody waits.
pub fn put(drawing: Drawing) -> Option<Arc<Drawing>> {
    let mut newest = NEWEST.lock().unwrap_or_else(PoisonError::into_inner);
    newest.replace(Arc::new(drawing))
}

fn number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn place(card: &Card) -> [f32; 4] {
    [card.at[0], card.at[1], CARD_WIDTH, card.height()]
}

/// The color of a card's head tells what kind of work it does.
fn head(group: &str) -> u32 {
    match group {
        "field" => 0xff3f5468,
        "geometry" | "modify" | "source" | "scatter" | "text" => 0xff1d725e,
        "attribute" | "value" => 0xff34406e,
        "solver" | "simulation" | "gas" | "particles" | "effects" => 0xff5b3c72,
        "hair" | "skin" => 0xff6b4a1f,
        "camera" | "output" => 0xff6b3440,
        "paint" | "material" => 0xff7a3f4e,
        "terrain" | "plants" | "village" | "windows" => 0xff4b6130,
        _ => 0xff4a4f58,
    }
}

/// The color of a plug tells what runs through it.
fn plug(carries: &str) -> u32 {
    match carries {
        "field" => 0xffe8913a,
        "geometry" => 0xff4cb8ff,
        "objects" => 0xff00d6a3,
        "solver" => 0xff6363c7,
        "coupling" => 0xffc7a363,
        _ => 0xffa1a1a1,
    }
}

pub fn make(scene: &Scene, reading: &Arc<Reading>, picked: &[Name], old: &Drawing, job: &Job) -> Result<Drawing> {
    let kept = |from: From, make: &mut dyn FnMut(&mut Shapes, &From)| {
        let mut same = old.pieces.iter().filter(|p| p.from == from);
        // cards make two pieces
        if let Some(first) = same.next() {
            return std::iter::once(first).chain(same).cloned().collect::<Vec<_>>();
        }
        let mut shapes = Shapes::default();
        make(&mut shapes, &from);
        shapes.pieces(from)
    };
    let mut pieces = vec![];
    let cards = &reading.cards;
    for wires in reading.wires.chunks(WIRES) {
        job.check()?;
        let ends = wires.iter().map(|&[a, out, b, into]| {
            let (from, to) = (&cards[a as usize], &cards[b as usize]);
            let (p, q) = (from.plug(true, out), to.plug(false, into));
            [from.at[0] + p[0], from.at[1] + p[1], to.at[0] + q[0], to.at[1] + q[1]]
        });
        pieces.extend(kept(From::Wires(ends.collect()), &mut |shapes, from| {
            let From::Wires(ends) = from else { return };
            ends.iter().for_each(|e| shapes.wire(*e));
        }));
    }
    for cards in cards.chunks(CARDS) {
        job.check()?;
        let from = From::Cards(cards.iter().map(Arc::as_ptr).collect());
        pieces.extend(kept(from, &mut |shapes, _| {
            cards.iter().for_each(|c| shapes.card(c, scene))
        }));
    }
    let picked: Vec<_> = picked
        .iter()
        .filter_map(|n| Some(place(&cards[*reading.places.get(n)? as usize])))
        .collect();
    if !picked.is_empty() {
        pieces.extend(kept(From::Picked(picked), &mut |shapes, from| {
            let From::Picked(all) = from else { return };
            for [x, y, w, h] in all {
                let rim = Look {
                    round: 7.0,
                    border: 2.0,
                    edge: PICKED,
                };
                shapes.near.box_([x - 2.0, y - 2.0, w + 4.0, h + 4.0], 0x00ffffff, rim);
            }
        }));
    }
    let over = covers(cards);
    let mut words = Vec::with_capacity(cards.len());
    for (i, card) in cards.iter().enumerate() {
        if i % 1024 == 0 {
            job.check()?;
        }
        let same = |c: &&Arc<Card>| Arc::ptr_eq(c, card);
        words.push(match old.reading.cards.get(i).filter(same) {
            Some(_) if old.cards[i].over == over[i] => old.cards[i].clone(),
            _ => Arc::new(Words::of(card, &over[i])),
        });
    }
    Ok(Drawing {
        version: number(),
        pieces,
        cards: words,
        reading: reading.clone(),
    })
}

/// For each card, what lies on top of it: words are drawn over all cards, so those that would be hidden are left out.
fn covers(cards: &[Arc<Card>]) -> Vec<Vec<[f32; 4]>> {
    const SIDE: f32 = 400.0; // no card is larger
    let cell = |x: f32| (x / SIDE).floor() as i32;
    let mut seen: HashMap<[i32; 2], Vec<usize>> = HashMap::new();
    let mut all = vec![vec![]; cards.len()];
    for (i, card) in cards.iter().enumerate() {
        let [x, y, w, h] = place(card);
        let [cx, cy] = [cell(x), cell(y)];
        for near in (-1..=1).flat_map(|a| (-1..=1).map(move |b| [cx + a, cy + b])) {
            for &below in seen.get(&near).into_iter().flatten() {
                let [bx, by, bw, bh] = place(&cards[below]);
                if x < bx + bw && bx < x + w && y < by + bh && by < y + h {
                    all[below].push([x, y, w, h]);
                }
            }
        }
        seen.entry([cx, cy]).or_default().push(i);
    }
    all
}

impl Words {
    fn of(card: &Card, over: &[[f32; 4]]) -> Words {
        let mut lines = vec![Line {
            text: card.title.to_string(),
            at: [PAD, HEAD / 2.0],
            width: CARD_WIDTH - 2.0 * PAD,
            right: false,
            title: true,
            color: 0xffffffff,
        }];
        let both = !card.inputs.is_empty() && !card.outputs.is_empty();
        for (names, right) in [(&card.inputs, false), (&card.outputs, true)] {
            for (i, name) in names.iter().enumerate() {
                let [x, y] = card.plug(right, i as u32);
                lines.push(Line {
                    text: in_words(name),
                    at: [if right { x - PAD } else { x + PAD }, y],
                    width: CARD_WIDTH / if both { 2.0 } else { 1.0 } - PAD * 1.5,
                    right,
                    title: false,
                    color: DIM,
                });
            }
        }
        for (i, (name, value)) in card.settings.iter().enumerate() {
            let [x, y, w, h] = field(card, i);
            for (text, at, width, right, color) in [
                (name.to_string(), PAD, x - PAD * 1.5, false, DIM),
                (value.clone(), x + w - 6.0, w - 10.0, true, TEXT),
            ] {
                lines.push(Line {
                    text,
                    at: [at, y + h / 2.0],
                    width,
                    right,
                    title: false,
                    color,
                });
            }
        }
        let hidden = |l: &Line| {
            let long = (l.text.chars().count() as f32 * 7.0).min(l.width);
            let left = card.at[0] + if l.right { l.at[0] - long } else { l.at[0] };
            let y = card.at[1] + l.at[1];
            let on = |&[x, top, w, h]: &[f32; 4]| left < x + w && left + long > x && y > top - 4.0 && y < top + h + 4.0;
            over.iter().any(on)
        };
        lines.retain(|l| !l.text.is_empty() && !hidden(l));
        let mut hash = DefaultHasher::new();
        for l in &lines {
            (&l.text, l.at.map(f32::to_bits), l.color).hash(&mut hash);
        }
        Words {
            id: hash.finish(),
            place: place(card),
            lines,
            over: over.to_vec(),
        }
    }
}

/// "corner_radius" is "Corner Radius" on screen.
pub fn in_words(id: &str) -> String {
    let words = id.split('_').filter(|w| !w.is_empty()).map(|w| {
        let mut letters = w.chars();
        let first = letters.next().map(|c| c.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The dark box behind a setting's value.
fn field(card: &Card, place: usize) -> [f32; 4] {
    let row = card.inputs.len().max(card.outputs.len()) + place;
    [
        86.0,
        HEAD + LINE * row as f32 + 3.0,
        CARD_WIDTH - 86.0 - 8.0,
        LINE - 2.0,
    ]
}

#[derive(Default)]
struct Shapes {
    near: Shape,
    far: Shape,
}

#[derive(Default)]
struct Shape {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Look {
    round: f32,
    /// How wide the rim is; below 0 it is a shadow this soft.
    border: f32,
    edge: u32,
}

impl Shapes {
    fn pieces(self, from: From) -> Vec<Arc<Piece>> {
        // the same `from` for both: the second is only found beside the first
        let again = match &from {
            From::Cards(c) => From::Cards(c.clone()),
            From::Wires(w) => From::Wires(w.clone()),
            From::Picked(p) => From::Picked(p.clone()),
        };
        let one = |shape: Shape, far, from| {
            Arc::new(Piece {
                id: number(),
                far,
                vertices: shape.vertices,
                indices: shape.indices,
                from,
            })
        };
        let mut all = vec![one(self.near, false, from)];
        if !self.far.indices.is_empty() {
            all.push(one(self.far, true, again));
        }
        all
    }

    fn card(&mut self, card: &Card, scene: &Scene) {
        let [x, y, w, h] = place(card);
        let plain = |round| Look {
            round,
            border: 0.0,
            edge: 0,
        };
        let near = &mut self.near;
        let shadow = Look {
            round: 14.0,
            border: -16.0,
            edge: 0,
        };
        near.box_([x - 8.0, y - 4.0, w + 16.0, h + 18.0], 0x70000000, shadow);
        let body = Look {
            round: 6.0,
            border: 1.0,
            edge: RIM,
        };
        near.box_([x, y, w, h], BODY, body);
        let top = head(&card.group);
        near.box_([x + 1.0, y + 1.0, w - 2.0, HEAD - 2.0], top, plain(5.0));
        near.box_([x + 1.0, y + HEAD / 2.0, w - 2.0, HEAD / 2.0 - 1.0], top, plain(0.0));
        for i in 0..card.settings.len() {
            let [fx, fy, fw, fh] = field(card, i);
            near.box_([x + fx, y + fy, fw, fh], FIELD, plain(3.0));
        }
        let dot = Look {
            round: 5.0,
            border: 1.0,
            edge: RIM,
        };
        let kind = scene.nodes().get(&card.name).and_then(|n| kind(&n.kind));
        for (names, output) in [(&card.inputs, false), (&card.outputs, true)] {
            let all = kind.map_or(&[][..], |k| if output { &k.outputs } else { &k.inputs });
            for i in 0..names.len() {
                let [px, py] = card.plug(output, i as u32);
                let color = plug(all.get(i).map_or("", |s| &s.carries));
                near.box_([x + px - 5.0, y + py - 5.0, 10.0, 10.0], color, dot);
            }
        }
        // a line stands for words that are too small to read
        for line in Words::of(card, &[]).lines {
            let long = (line.text.chars().count() as f32 * 6.2).min(line.width);
            let left = if line.right { line.at[0] - long } else { line.at[0] };
            let color = line.color & 0x00ff_ffff | 0x8000_0000;
            let at = [x + left, y + line.at[1] - 3.0, long, 6.0];
            self.far.box_(at, color, plain(0.0));
        }
    }

    fn wire(&mut self, [x0, y0, x1, y1]: [f32; 4]) {
        let shape = &mut self.near;
        let bend = ((x1 - x0).abs() * 0.5).max(30.0);
        let (p, q) = ([x0 + bend, y0], [x1 - bend, y1]);
        let start = shape.vertices.len() as u32;
        for i in 0..=BENDS {
            let t = i as f32 / BENDS as f32;
            let s = 1.0 - t;
            let on = |a: f32, b: f32, c: f32, d: f32| {
                s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
            };
            let way = |a: f32, b: f32, c: f32, d: f32| s * s * (b - a) + 2.0 * s * t * (c - b) + t * t * (d - c);
            let at = [on(x0, p[0], q[0], x1), on(y0, p[1], q[1], y1)];
            let along = [way(x0, p[0], q[0], x1), way(y0, p[1], q[1], y1)];
            let long = along[0].hypot(along[1]).max(1e-6);
            for side in [-1.0, 1.0] {
                shape.vertices.push(Vertex {
                    at,
                    local: [side, 0.0],
                    side: [-along[1] / long, along[0] / long],
                    shape: [-1.0, 1.6],
                    color: bytes(WIRE),
                    edge: [0; 4],
                });
            }
            if i > 0 {
                let a = start + 2 * i as u32 - 2;
                shape.indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
            }
        }
    }
}

impl Shape {
    fn box_(&mut self, [x, y, w, h]: [f32; 4], color: u32, look: Look) {
        let side = [w / 2.0, h / 2.0];
        let start = self.vertices.len() as u32;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let local = [sx * side[0], sy * side[1]];
            self.vertices.push(Vertex {
                at: [x + side[0] + local[0], y + side[1] + local[1]],
                local,
                side,
                shape: [look.round.min(side[0]).min(side[1]), look.border],
                color: bytes(color),
                edge: bytes(look.edge),
            });
        }
        self.indices.extend([0, 1, 2, 2, 1, 3].map(|i| start + i));
    }
}

/// 0xAARRGGBB as red, green, blue, alpha.
fn bytes(color: u32) -> [u8; 4] {
    let [b, g, r, a] = color.to_le_bytes();
    [r, g, b, a]
}
