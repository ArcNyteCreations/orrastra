// SPDX-License-Identifier: GPL-3.0-or-later
//! What strokes left, in tiles that lie along the surface. Each place of the surface has one tile, as fine as the finest stroke there
//! needs, with all strokes in it: so it costs the same to ask whether two lie over each other or two thousand.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, ensure};
use half::f16;
use orrastra_geometry::{Coat, Words};
use orrastra_jobs::Job;
use orrastra_scene::V3;

use crate::laid::{CHANNELS, Laid, Press};

/// The ways a surface can face, as paint tells its sides apart: +X, -X, +Y, -Y, +Z, -Z.
pub const SIDES: usize = 6;

/// The surface that is painted, in its own space.
pub trait Ground: Send + Sync + 'static {
    /// A box around all of it.
    fn bounds(&self) -> [V3; 2];

    /// For one thread to ask.
    fn look(&self) -> Box<dyn Look + '_>;
}

pub trait Look {
    /// Whether the surface comes this near to a place. It may say so where it doesn't, but never the other way.
    fn is_near(&mut self, at: V3, far: f64) -> bool;

    /// Which way the surface nearest to a place faces, one long.
    fn out(&mut self, at: V3) -> V3;
}

/// All that strokes left. A copy costs nothing, and one with more strokes shares what they didn't touch.
#[derive(Clone)]
pub struct Gathered {
    /// It reaches so far from the middle of the surface's own space: a power of two, so that the tiles lie in the same places when that
    /// is made larger.
    half: f64,
    /// As they were given.
    strokes: Arc<[Arc<Laid>]>,
    /// No cell is smaller than this: 0 until there are more tiles than [`MOST`].
    finest: f64,
    /// The strokes with cells of that size.
    laid: Arc<[Arc<Laid>]>,
    root: Option<Arc<Node>>,
    sheet: Arc<Mutex<Sheet>>,
}

/// So many tiles at the most. One takes some 16 KB here and 5 on the card. What needs more gets larger cells, and with them softer rims.
const MOST: usize = 1 << 17;
/// So many where the cells can't be any larger.
const MOST_AT_ALL: usize = 2 * MOST;

type MaybeTile = Option<Arc<Tile>>;

enum Node {
    /// Its eighths, X the fastest.
    Parts(Parts),
    Tiles(Tiles),
}

struct Parts {
    all: [Option<Arc<Node>>; 8],
    /// How many tiles they have.
    many: usize,
    at: Written,
}

impl Node {
    /// How many tiles it has, each counted once.
    fn many(&self) -> usize {
        match self {
            Node::Parts(parts) => parts.many,
            Node::Tiles(tiles) => tiles.many,
        }
    }
}

struct Tiles {
    /// One for each side the surface has here. The same one where nothing tells them apart.
    sides: [Option<Arc<Tile>>; SIDES],
    /// Which corners are near enough to the surface to matter, rising. Tiles have only these.
    near: Arc<[u16]>,
    many: usize,
    at: Written,
}

/// What lies on a small cube of space, at its corners, X the fastest. Between them it goes straight from one to the next.
struct Tile {
    /// Which of [`CHANNELS`] it has, one bit each.
    channels: u16,
    /// For each corner that is there the numbers of each channel, times how much of it lies there, and then how much.
    numbers: Box<[f32]>,
    at: Written,
}

const CORNERS: usize = Coat::CORNERS;

impl Tile {
    /// How many numbers a corner has, with these channels.
    fn wide(channels: u16) -> usize {
        Self::places(channels).map(|(c, _)| CHANNELS[c].1 + 1).sum()
    }

    /// The channels it has, each with where its numbers begin.
    fn places(channels: u16) -> impl Iterator<Item = (usize, usize)> {
        let has = (0..CHANNELS.len()).filter(move |c| channels >> c & 1 == 1);
        has.scan(0, |at, c| {
            let now = *at;
            *at += CHANNELS[c].1 + 1;
            Some((c, now))
        })
    }

    fn copy(&self) -> Tile {
        Tile {
            channels: self.channels,
            numbers: self.numbers.clone(),
            at: Written::default(),
        }
    }

    /// The same with room for these channels too.
    fn with(&self, channels: u16, corners: usize) -> Tile {
        let all = self.channels | channels;
        if all == self.channels {
            return self.copy();
        }
        let (old, new) = (Self::wide(self.channels), Self::wide(all));
        let mut numbers = vec![0.0; new * corners].into_boxed_slice();
        for (c, from) in Self::places(self.channels) {
            let (_, to) = Self::places(all).find(|(k, _)| *k == c).expect("all has it");
            for i in 0..corners {
                let many = CHANNELS[c].1 + 1;
                numbers[i * new + to..][..many].copy_from_slice(&self.numbers[i * old + from..][..many]);
            }
        }
        Tile {
            channels: all,
            numbers,
            at: Written::default(),
        }
    }
}

/// The strokes that come near a cube, the first laid first, each with those of its dabs that do: by their places in the lists.
type Near = Vec<(u32, Vec<u32>)>;

#[derive(Clone, Copy)]
struct Cube {
    low: V3,
    size: f64,
}

impl Cube {
    fn middle(&self) -> V3 {
        self.low.map(|x| x + 0.5 * self.size)
    }

    /// From its middle to its corners.
    fn far(&self) -> f64 {
        0.5 * 3f64.sqrt() * self.size
    }

    fn part(&self, i: usize) -> Cube {
        let size = 0.5 * self.size;
        let low = std::array::from_fn(|k| self.low[k] + if i >> k & 1 == 1 { size } else { 0.0 });
        Cube { low, size }
    }

    fn meets(&self, [low, high]: [V3; 2]) -> bool {
        (0..3).all(|k| self.low[k] <= high[k] && low[k] <= self.low[k] + self.size)
    }

    fn cell(&self) -> f64 {
        self.size / Coat::CELLS as f64
    }

    /// Those of `dabs` of a stroke that come near.
    fn dabs(&self, laid: &Laid, dabs: impl Iterator<Item = u32>) -> Vec<u32> {
        let (middle, far) = (self.middle(), self.far());
        dabs.filter(|i| laid.dabs[*i as usize].dab.reaches_near(middle, far))
            .collect()
    }
}

/// How the work is cut up for the threads.
enum Cut {
    /// One of the pieces.
    Later(usize),
    Parts(Vec<Cut>),
}

/// What lies somewhere in another state, and the dabs there that only one of the two has.
type Last = (Option<Arc<Node>>, [Vec<u32>; 2]);

struct Piece {
    cube: Cube,
    /// Those that are laid: on what there is, or all of them where some of it is gone.
    near: Near,
    /// What comes near of the strokes that are no longer there, or that came in between: by their places in [`Maker::other`].
    other: Near,
    old: Option<Arc<Node>>,
    /// The same strokes, but for the last that was still shorter: what lies here then, and what differs here of that stroke.
    last: Option<Last>,
}

impl Piece {
    /// What lies here already, in the end.
    fn done(&self) -> Option<&Option<Arc<Node>>> {
        let (last, unlike) = self.last.as_ref()?;
        unlike.iter().all(Vec::is_empty).then_some(last)
    }
}

/// So many pieces at least, so that no thread waits long for another.
const PIECES: usize = 256;

struct Maker {
    strokes: Arc<[Arc<Laid>]>,
    /// The first of those that come after all that are in what there is.
    from: usize,
    other: Vec<Arc<Laid>>,
    /// Where the surface is another one than it was.
    moved: Option<[V3; 2]>,
    job: Arc<Job>,
    /// The last stroke, and as it was before it grew.
    grows: Option<[Arc<Laid>; 2]>,
    /// How many tiles it made, and how many there may be.
    made: AtomicUsize,
    most: usize,
}

impl Maker {
    /// Whether what there is can't stay here, whatever lies on top.
    fn anew(&self, piece: &Piece) -> bool {
        !piece.other.is_empty() || self.moved.is_some_and(|moved| piece.cube.meets(moved))
    }

    /// Those of these strokes that come near, with all their dabs that do.
    fn near(cube: Cube, strokes: &[Arc<Laid>], from: usize) -> Near {
        let all = strokes.iter().enumerate().skip(from);
        let all = all.map(|(i, laid)| (i as u32, cube.dabs(laid, 0..laid.dabs.len() as u32)));
        all.filter(|(_, dabs)| !dabs.is_empty()).collect()
    }

    fn nearer(cube: Cube, strokes: &[Arc<Laid>], near: &Near) -> Near {
        let all = near.iter().map(|(i, dabs)| {
            let dabs = cube.dabs(&strokes[*i as usize], dabs.iter().copied());
            (*i, dabs)
        });
        all.filter(|(_, dabs)| !dabs.is_empty()).collect()
    }

    /// Whether a tile here is as fine as the finest of them needs.
    fn fits(&self, cube: Cube, near: &Near) -> bool {
        let finest = near.iter().map(|(i, _)| self.strokes[*i as usize].cell);
        cube.cell() <= finest.fold(f64::INFINITY, f64::min) * (1.0 + 1e-9)
    }

    /// What is to be done so that the strokes lie on what there was: for a cube whose strokes come near and that has no tiles yet or
    /// too coarse ones, its eighths. None: a tile fits here.
    fn parts(&self, piece: &mut Piece) -> Option<Vec<Piece>> {
        const NONE: [Option<Arc<Node>>; 8] = [const { None }; 8];
        let (cube, anew) = (piece.cube, self.anew(piece));
        let fits = self.fits(cube, &piece.near);
        let old = match piece.old.as_deref() {
            // as fine as it would be at once: a fine stroke that is gone leaves no fine tiles
            _ if anew && fits => return None,
            Some(Node::Parts(parts)) => &parts.all,
            _ if fits => return None,
            Some(Node::Tiles(_)) => {
                if !anew {
                    // finer than what is there: all of it again
                    piece.near = Self::near(cube, &self.strokes, 0);
                }
                &NONE
            }
            None => &NONE,
        };
        let part = |i| {
            let cube = cube.part(i);
            let other = Self::nearer(cube, &self.other, &piece.other);
            let mut near = Self::nearer(cube, &self.strokes, &piece.near);
            let mut part = Piece {
                cube,
                near: vec![],
                other,
                old: old[i].clone(),
                last: self.last(piece, cube, i),
            };
            if anew && !self.anew(&part) && matches!(piece.old.as_deref(), Some(Node::Parts(..))) {
                near.retain(|(i, _)| *i as usize >= self.from); // the others are in what there is
            }
            part.near = near;
            part
        };
        Some((0..8).map(part).collect())
    }

    fn last(&self, piece: &Piece, part: Cube, i: usize) -> Option<Last> {
        let ((last, unlike), grows) = (piece.last.as_ref()?, self.grows.as_ref()?);
        let last = match last.as_deref() {
            Some(Node::Parts(parts)) => parts.all[i].clone(),
            _ => return None,
        };
        let unlike = [0, 1].map(|k| part.dabs(&grows[k], unlike[k].iter().copied()));
        Some((last, unlike))
    }

    fn cut(&self, look: &mut dyn Look, first: Piece) -> (Vec<Option<Piece>>, Cut) {
        // the one with the most to do is cut next
        let much = |p: &Piece| p.near.iter().chain(&p.other).map(|(_, dabs)| dabs.len()).sum::<usize>();
        let mut pieces = vec![Some(first)];
        let mut cuts: Vec<Option<[usize; 8]>> = vec![None];
        let mut left = std::collections::BinaryHeap::from([(1, 0)]);
        while left.len() < PIECES
            && let Some((_, i)) = left.pop()
        {
            let piece = pieces[i].as_mut().expect("it is cut once");
            if piece.near.is_empty() || piece.done().is_some() || !look.is_near(piece.cube.middle(), piece.cube.far()) {
                continue;
            }
            let Some(parts) = self.parts(piece) else {
                continue;
            };
            pieces[i] = None;
            cuts[i] = Some(std::array::from_fn(|k| pieces.len() + k));
            for part in parts {
                left.push((much(&part), pieces.len()));
                pieces.push(Some(part));
                cuts.push(None);
            }
        }
        fn tree(cuts: &[Option<[usize; 8]>], i: usize) -> Cut {
            match cuts[i] {
                Some(parts) => Cut::Parts(parts.iter().map(|k| tree(cuts, *k)).collect()),
                None => Cut::Later(i),
            }
        }
        let tree = tree(&cuts, 0);
        (pieces, tree)
    }

    fn made(&self, look: &mut dyn Look, mut piece: Piece) -> Option<Arc<Node>> {
        let (cube, anew) = (piece.cube, self.anew(&piece));
        // then nothing of it is used
        if self.made.load(Ordering::Relaxed) > self.most || self.job.check().is_err() {
            return None;
        }
        if let Some(done) = piece.done() {
            return done.clone();
        }
        if piece.near.is_empty() {
            return piece.old.filter(|_| !anew);
        }
        if !look.is_near(cube.middle(), cube.far()) {
            return None;
        }
        match self.parts(&mut piece) {
            Some(parts) => together(parts.into_iter().map(|part| self.made(look, part))),
            None => {
                let old = match piece.old.as_deref() {
                    Some(Node::Tiles(tiles)) if !anew => Some(tiles),
                    _ => None,
                };
                Some(self.laid(look, cube, &piece.near, old))
            }
        }
    }

    fn laid(&self, look: &mut dyn Look, cube: Cube, near: &Near, old: Option<&Tiles>) -> Arc<Node> {
        let corners = old.map_or_else(|| near_corners(look, cube), |old| old.near.clone());
        let strokes = near.iter().map(|(i, dabs)| (&*self.strokes[*i as usize], dabs));
        let strokes: Vec<(&Laid, Vec<&Press>)> = strokes
            .map(|(laid, dabs)| (laid, dabs.iter().map(|i| &laid.dabs[*i as usize]).collect()))
            .collect();
        let outs = strokes.iter().any(|(laid, _)| laid.asks_out);
        let outs: Option<Vec<V3>> = outs.then(|| corners.iter().map(|i| look.out(corner(cube, *i as usize))).collect());
        let mut made: Vec<(Vec<bool>, [MaybeTile; 2])> = vec![];
        let tiles = std::array::from_fn(|side| {
            let old = old.and_then(|old| old.sides[side].clone());
            // most often the same dabs are on all sides but one, which then share a tile
            let on = |p: &Press| p.sides >> side & 1 == 1;
            let which: Vec<bool> = strokes
                .iter()
                .flat_map(|(_, dabs)| dabs.iter().map(|p| on(p)))
                .collect();
            let same = |a: &MaybeTile| a.as_ref().map(Arc::as_ptr) == old.as_ref().map(Arc::as_ptr);
            if !which.contains(&true) {
                return old;
            }
            if let Some((_, [_, tile])) = made.iter().find(|(w, [from, _])| *w == which && same(from)) {
                return tile.clone();
            }
            let here = strokes
                .iter()
                .map(|(laid, dabs)| (*laid, dabs.iter().copied().filter(|p| on(p)).collect()));
            let tile = lay(cube, here, old.as_deref(), &corners, outs.as_deref());
            let tile = tile.map(Arc::new);
            made.push((which, [old, tile.clone()]));
            tile
        });
        let new = made.iter().filter(|(_, [_, tile])| tile.is_some()).count();
        self.made.fetch_add(new, Ordering::Relaxed);
        // also when nothing lies here: that strokes came so near decides how fine it is, at once or one after the other
        let mut each: Vec<_> = tiles.iter().flatten().map(Arc::as_ptr).collect();
        each.sort();
        each.dedup();
        Arc::new(Node::Tiles(Tiles {
            many: each.len(),
            sides: tiles,
            near: corners,
            at: Written::default(),
        }))
    }
}

/// Also when there is nothing in any of them, for the same reason.
fn together(mut parts: impl Iterator<Item = Option<Arc<Node>>>) -> Option<Arc<Node>> {
    let all: [Option<Arc<Node>>; 8] = std::array::from_fn(|_| parts.next().flatten());
    Some(Arc::new(Node::Parts(Parts {
        many: all.iter().flatten().map(|part| part.many()).sum(),
        all,
        at: Written::default(),
    })))
}

/// The corners of the cells that the surface may go through. Asked by cubes of two cells: that is a few dozen questions.
fn near_corners(look: &mut dyn Look, cube: Cube) -> Arc<[u16]> {
    const S: usize = Coat::SIDE;
    let mut all = vec![false; CORNERS];
    for eighth in (0..8).map(|i| (i, cube.part(i))) {
        if !look.is_near(eighth.1.middle(), eighth.1.far()) {
            continue;
        }
        for (k, two) in (0..8).map(|k| (k, eighth.1.part(k))) {
            if !look.is_near(two.middle(), two.far()) {
                continue;
            }
            let first = [0, 1, 2].map(|a| 4 * (eighth.0 >> a & 1) + 2 * (k >> a & 1));
            for j in 0..27 {
                let [x, y, z] = [first[0] + j % 3, first[1] + j / 3 % 3, first[2] + j / 9];
                all[(z * S + y) * S + x] = true;
            }
        }
    }
    (0..CORNERS).filter(|i| all[*i]).map(|i| i as u16).collect()
}

fn corner(cube: Cube, i: usize) -> V3 {
    const S: usize = Coat::SIDE;
    let at = [i % S, i / S % S, i / (S * S)];
    std::array::from_fn(|k| cube.low[k] + at[k] as f64 * cube.cell())
}

/// These on top of what a tile has. None when there is nothing in the end.
fn lay<'a>(
    cube: Cube,
    near: impl Iterator<Item = (&'a Laid, Vec<&'a Press>)>,
    old: Option<&Tile>,
    corners: &[u16],
    outs: Option<&[V3]>,
) -> Option<Tile> {
    let mut tile = old.map(Tile::copy);
    for (laid, dabs) in near {
        let takes = laid.erases && !laid.paints.is_empty();
        let channels = laid.paints.iter().fold(0, |all, (c, _)| all | 1 << c);
        if dabs.is_empty() || (tile.is_none() && laid.erases) || (!laid.erases && channels == 0) {
            continue;
        }
        let tile = tile.get_or_insert_with(|| Tile {
            channels: 0,
            numbers: Box::default(),
            at: Written::default(),
        });
        if !laid.erases {
            *tile = tile.with(channels, corners.len());
        }
        let wide = Tile::wide(tile.channels);
        let places = Tile::places(tile.channels).filter(|(c, _)| !takes || channels >> c & 1 == 1);
        let what: Vec<(usize, usize, Option<[f32; 3]>)> = places
            .filter_map(|(c, at)| {
                let paint = laid.paints.iter().find(|(p, _)| *p == c).map(|(_, v)| *v);
                (laid.erases || paint.is_some()).then(|| (at, CHANNELS[c].1, paint.filter(|_| !laid.erases)))
            })
            .collect();
        for (i, numbers) in tile.numbers.chunks_exact_mut(wide).enumerate() {
            let at = corner(cube, corners[i].into());
            let covers = laid.covers(dabs.iter().copied(), at, outs.map(|all| all[i]), 0.0) as f32;
            if covers <= 0.0 {
                continue;
            }
            for (at, many, paint) in &what {
                for k in 0..=*many {
                    let new = paint.map_or(0.0, |p| if k == *many { 1.0 } else { p[k] });
                    numbers[at + k] += (new - numbers[at + k]) * covers;
                }
            }
        }
    }
    tile.filter(|t| t.numbers.iter().any(|x| *x != 0.0))
}

/// Where something was written: on which sheet, and its place there. It is only written once on each.
#[derive(Default)]
struct Written(AtomicU64);

impl Written {
    fn on(&self, sheet: &Sheet) -> Option<u32> {
        let at = self.0.load(Ordering::Relaxed);
        (at >> 32 == u64::from(sheet.number)).then_some(at as u32)
    }

    fn set(&self, sheet: &Sheet, at: u32) -> u32 {
        self.0
            .store(u64::from(sheet.number) << 32 | u64::from(at), Ordering::Relaxed);
        at
    }
}

/// The words of all states of a coat, one behind the other. What two states have in common stands there once.
struct Sheet {
    /// Each has another one, from 1.
    number: u32,
    words: Words,
    /// How many words its first state took.
    first: usize,
}

impl Sheet {
    fn new() -> Sheet {
        static LAST: AtomicU32 = AtomicU32::new(0);
        Sheet {
            number: LAST.fetch_add(1, Ordering::Relaxed) + 1,
            words: Words::default(),
            first: 0,
        }
    }

    fn push(&mut self, words: &[u32]) -> u32 {
        (Coat::HEAD + self.words.push(words)) as u32
    }

    /// Writes a node, if it isn't there, and says where it is.
    fn node(&mut self, node: &Node) -> u32 {
        match node {
            Node::Parts(Parts { all: parts, at, .. }) => at.on(self).unwrap_or_else(|| {
                let all = parts
                    .each_ref()
                    .map(|part| part.as_ref().map_or(0, |part| self.node(part)));
                let is = if all == [0; 8] { 0 } else { self.push(&all) };
                at.set(self, is)
            }),
            Node::Tiles(tiles) => tiles.at.on(self).unwrap_or_else(|| {
                if tiles.sides.iter().all(Option::is_none) {
                    return 0;
                }
                let mut words = [0; SIDES + Coat::MASKS];
                for (word, tile) in words.iter_mut().zip(&tiles.sides) {
                    *word = tile.as_ref().map_or(0, |tile| self.tile(tile));
                }
                for i in tiles.near.iter().map(|i| usize::from(*i)) {
                    words[SIDES + i / 16] |= 1 << (i % 16);
                }
                let mut before = 0;
                for mask in &mut words[SIDES..] {
                    let many = mask.count_ones();
                    *mask |= before << 16;
                    before += many;
                }
                let is = self.push(&words) | Coat::TILES;
                tiles.at.set(self, is)
            }),
        }
    }

    fn tile(&mut self, tile: &Tile) -> u32 {
        tile.at.on(self).unwrap_or_else(|| {
            let pairs = tile.numbers.as_chunks::<2>().0.iter();
            let halves = pairs.map(|pair| pair.map(|x| u32::from(f16::from_f32(x).to_bits())));
            let halves = halves.map(|[a, b]| a | b << 16);
            let words: Vec<u32> = std::iter::once(tile.channels.into()).chain(halves).collect();
            let is = self.push(&words);
            tile.at.set(self, is)
        })
    }
}

/// See [`Gathered::half`].
fn half(around: [V3; 2]) -> f64 {
    let far = around.iter().flatten().fold(0.0, |far: f64, x| far.max(x.abs()));
    far.log2().ceil().exp2()
}

impl Gathered {
    /// Those it was made of.
    pub fn strokes(&self) -> &[Arc<Laid>] {
        &self.strokes
    }

    fn cube(&self) -> Cube {
        Cube {
            low: [-self.half; 3],
            size: 2.0 * self.half,
        }
    }

    /// What these strokes leave on a surface, the first laid first.
    pub fn new(job: &Arc<Job>, ground: &Arc<impl Ground>, strokes: &[Arc<Laid>]) -> Result<Gathered> {
        let bare = Gathered {
            half: half(ground.bounds()),
            strokes: Arc::default(),
            finest: 0.0,
            laid: Arc::default(),
            root: None,
            sheet: Arc::new(Mutex::new(Sheet::new())),
        };
        if !(bare.half > 0.0 && bare.half.is_finite()) {
            return Ok(bare);
        }
        bare.with(job, ground, strokes, None)
    }

    /// The same with these strokes in place of its own. Only where the two differ is anything worked out, so it is as quick to take a
    /// stroke away as to lay one on top. `moved` is a box round every place where the surface is another one than before.
    pub fn with(
        &self,
        job: &Arc<Job>,
        ground: &Arc<impl Ground>,
        strokes: &[Arc<Laid>],
        moved: Option<[V3; 2]>,
    ) -> Result<Gathered> {
        self.with_last(job, ground, strokes, moved, None)
    }

    /// These strokes, where `last` has them too, only that the last of them was still shorter: a stroke that is being drawn. Only what it
    /// grew by is laid, on what was there before it.
    pub fn grown(
        &self,
        job: &Arc<Job>,
        ground: &Arc<impl Ground>,
        strokes: &[Arc<Laid>],
        last: &Gathered,
    ) -> Result<Gathered> {
        self.with_last(job, ground, strokes, None, Some(last))
    }

    fn with_last(
        &self,
        job: &Arc<Job>,
        ground: &Arc<impl Ground>,
        strokes: &[Arc<Laid>],
        moved: Option<[V3; 2]>,
        last: Option<&Gathered>,
    ) -> Result<Gathered> {
        if moved.is_some() && half(ground.bounds()) != self.half {
            return Gathered::new(job, ground, strokes);
        }
        let known = self.strokes.iter().map(Arc::as_ptr).zip(self.laid.iter());
        let known: HashMap<*const Laid, &Arc<Laid>> = known.collect();
        let coarser = |finest: f64, known: &HashMap<*const Laid, &Arc<Laid>>| -> Arc<[Arc<Laid>]> {
            let one = |stroke: &Arc<Laid>| match known.get(&Arc::as_ptr(stroke)) {
                Some(laid) => (*laid).clone(),
                None if stroke.cell < finest => Arc::new(stroke.coarser(finest)),
                None => stroke.clone(),
            };
            strokes.iter().map(one).collect()
        };
        let (mut from, mut finest, mut laid) = (self.clone(), self.finest, coarser(self.finest, &known));
        let mut moved = moved.filter(|moved| self.cube().meets(*moved));
        let mut last = last.filter(|last| (last.half, last.finest) == (self.half, self.finest));
        let mut most = if self.tiles() > MOST { MOST_AT_ALL } else { MOST };
        loop {
            if let Some(root) = from.laid_on(job, ground, &laid, moved, last, most)? {
                let made = Gathered {
                    half: self.half,
                    strokes: strokes.into(),
                    finest,
                    laid,
                    root,
                    sheet: self.sheet.clone(),
                };
                // half the size is some four times the tiles: where most are gone, the rest may be as fine as it wants
                let was_coarse = self.finest > 0.0 && made.tiles() < MOST / 8;
                return if was_coarse {
                    Gathered::new(job, ground, strokes)
                } else {
                    Ok(made)
                };
            }
            // too many: all of it again, with larger cells
            if from.root.is_some() && most == MOST_AT_ALL {
                // the cells were as large as they can be, but those of a new stroke may not be
                return Gathered::new(job, ground, strokes);
            }
            ensure!(
                most < MOST_AT_ALL,
                "There are more fine strokes of paint than fit in the memory. Use larger brushes, or divide the object"
            );
            if finest == 0.0 {
                finest = laid.iter().map(|one| one.cell).fold(f64::INFINITY, f64::min);
            }
            // one without dabs has no size
            let largest = laid.iter().map(|one| one.coarsest()).filter(|size| size.is_finite());
            let largest = largest.fold(0.0, f64::max);
            let now = loop {
                // powers of two, so that strokes that come one by one end with the same cells as all at once
                finest = (2.0 * finest).log2().floor().exp2();
                let now = coarser(finest, &HashMap::new());
                if now.iter().zip(laid.iter()).any(|(now, was)| now.cell > was.cell) {
                    break now;
                }
                if finest > largest {
                    most = MOST_AT_ALL;
                    break now;
                }
            };
            (laid, moved, last) = (now, None, None);
            (from.laid, from.root) = (Arc::default(), None);
        }
    }

    /// These strokes in place of its own. None when that takes more than `most` tiles.
    fn laid_on(
        &self,
        job: &Arc<Job>,
        ground: &Arc<impl Ground>,
        strokes: &Arc<[Arc<Laid>]>,
        moved: Option<[V3; 2]>,
        last: Option<&Gathered>,
        most: usize,
    ) -> Result<Option<Option<Arc<Node>>>> {
        // walks along both: what only one of them has is either new on top, or other
        let at: HashMap<*const Laid, usize> = strokes.iter().enumerate().map(|(i, s)| (Arc::as_ptr(s), i)).collect();
        let (mut from, mut other) = (0, vec![]);
        for old in self.laid.iter() {
            match at.get(&Arc::as_ptr(old)) {
                Some(i) if *i >= from => {
                    other.extend_from_slice(&strokes[from..*i]);
                    from = i + 1;
                }
                _ => other.push(old.clone()),
            }
        }
        let grows = last.and_then(|last| {
            let (new, before) = strokes.split_last()?;
            let (old, was) = last.laid.split_last()?;
            let is = |a: &[Arc<Laid>], b: &[Arc<Laid>]| {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
            };
            let is = is(before, was) && is(before, &self.laid);
            // their tiles are equally fine, whatever the size of the brush did since
            let level = |laid: &Laid| (laid.cell * (1.0 + 1e-9) / self.cube().cell()).log2().floor();
            let is = is && level(new) == level(old);
            let unlike = new.unlike(old).filter(|_| is)?;
            Some(([new.clone(), old.clone()], (last.root.clone(), unlike)))
        });
        let (grows, last) = grows.unzip();
        let cube = self.cube();
        let others = Maker::near(cube, &other, 0);
        let first = Piece {
            cube,
            near: Maker::near(
                cube,
                strokes,
                if others.is_empty() && moved.is_none() { from } else { 0 },
            ),
            other: others,
            old: self.root.clone(),
            last,
        };
        let maker = Maker {
            strokes: strokes.clone(),
            from,
            other,
            moved,
            job: job.clone(),
            grows,
            made: AtomicUsize::new(0),
            most,
        };
        let (pieces, cut) = maker.cut(&mut *ground.look(), first);
        let (pieces, ground) = (pieces.into_iter().map(Mutex::new).collect::<Vec<_>>(), ground.clone());
        let many = pieces.len();
        let maker = Arc::new(maker);
        let makes = maker.clone();
        let made = job.share(many, move |i| {
            let piece = pieces[i].lock().expect("nobody fails with it").take();
            Ok(piece.and_then(|piece| makes.made(&mut *ground.look(), piece)))
        })?;
        job.check()?;
        fn whole(cut: Cut, made: &[Option<Arc<Node>>]) -> Option<Arc<Node>> {
            match cut {
                Cut::Later(i) => made[i].clone(),
                Cut::Parts(parts) => together(parts.into_iter().map(|p| whole(p, made))),
            }
        }
        let root = whole(cut, &made);
        let fits = maker.made.load(Ordering::Relaxed) <= most && root.as_ref().is_none_or(|root| root.many() <= most);
        Ok(fits.then_some(root))
    }

    /// The same as formulas read it.
    pub fn coat(&self) -> Coat {
        let wide = (0..CHANNELS.len()).filter(|c| CHANNELS[*c].1 == 3);
        let wide = wide.fold(0, |all, c| all | 1 << c);
        let mut sheet = self.sheet.lock().unwrap_or_else(PoisonError::into_inner);
        // once most of it is of states that are gone, or a lot is
        if sheet.first > 0 && sheet.words.many() > 2 * sheet.first + (1 << 20) {
            *sheet = Sheet::new();
        }
        let root = self.root.as_ref().map_or(0, |root| sheet.node(root));
        if sheet.first == 0 {
            sheet.first = sheet.words.many();
        }
        let Cube { low, size } = self.cube();
        let [x, y, z] = low.map(|x| (x as f32).to_bits());
        Coat::new([x, y, z, (size as f32).to_bits(), wide, root], sheet.words.clone())
    }

    pub fn tiles(&self) -> usize {
        self.root.as_ref().map_or(0, |n| n.many())
    }
}
