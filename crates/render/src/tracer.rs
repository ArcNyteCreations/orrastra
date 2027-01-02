// SPDX-License-Identifier: GPL-3.0-or-later
//! One picture in the making, work by work. It has no thread and never waits by itself: see [`crate::Renderer`] for one that does all of
//! it on its own.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_color::Colors;
use orrastra_gpu::{Buffer, Card, Compute, Format, Image, Memory, Turns, Work};

use crate::calm::{self, Calm, Grainy};
use crate::camera::{Projection, View};
use crate::finish::{Finish, FinishThere, Judge, Rounds};
use crate::kinds::{KINDS, Kinds};
use crate::pace::Pace;
use crate::pages::Crowds;
use crate::paths::{
    Counts, Engine, GIVEN, PATH, Pixels, SHADOW_RAY, SUM, SUMS, ShapesOnCard, ShutterOnCard, SubjectOnCard, Told, USED,
    ViewOnCard,
};
use crate::placed::{Pictures, SubjectThere, sent};
use crate::plain::{Plains, Wires};
use crate::programs::{Asks, First, Has, QUEUES, Rest};
use crate::recipes::Recipes;
use crate::screen::ToScreen;
use crate::shutter::Exposure;
use crate::solid::{Aim, Looks, Pane, Placed, Seen, Solid, shift};
use crate::subject::Subject;

/// Where the groups of each step lie in [`Counts`], for the card to read.
const GROUPS: u64 = std::mem::offset_of!(Counts, groups) as u64;
const COUNTS: u64 = size_of::<Counts>() as u64;
/// Bytes of a pixel in shaders/grainy.slang.
const GRAINY: u64 = 28;
/// So many samples say at most which way the surfaces in a pixel face and how much light they give back, and what they say takes so many
/// bytes a pixel meanwhile.
const LOOKS: u32 = 16;
const LEARNED: u64 = 24;

/// What 1 of light is in a sum: `ONE` in shaders/engine.slang.
const ONE: f64 = 1_048_576.0;

/// Bytes that go between the card and main memory in one work.
const STRIP: usize = 16 << 20;

/// What a work may cost for each millisecond it is to take, however quick the card seemed, and what the first one may cost.
const SPENT_MOST: f32 = (1 << 25) as f32;
const SPENT_FIRST: f32 = (1 << 22) as f32;

/// What bounces and slow rays get of a work's time when there is enough of both.
const SHARES: [f32; 2] = [0.7, 0.3];

/// What a path of each may cost in one work, about: `bounce.slang` and `slow.slang` say when it has to wait.
const ONE_GO: [f32; 2] = [1024.0, 256.0];
/// A work gets at least this part of what the card was seen to get through in the same time. How many it does in a millisecond says little when
/// it waited for one long ray: then it was nearly idle. And a card that slept is that much slower.
const SURELY: f32 = 1.0 / 16.0;
/// A work that took so many times as long as it should: the best that was seen no longer holds.
const TOO_LONG: f32 = 2.5;

/// Pixels in one work of the first look. It can't stop on its way, so all of them together may cost the most a ray can.
const GLANCES: u32 = 1 << 18;

/// What differs between a quick look and a final. Everything else is one and the same for both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// Of each pixel.
    pub samples: u32,
    /// Surfaces a path comes to at most.
    pub bounces: u32,
    /// Light that one path finds by chance at once after its first surface, at most: Blender's Clamp Indirect. 0: as much as there is. A lamp
    /// that it asks may bring more, the more samples there are.
    pub clamp_indirect: f32,
    /// How much mirrors and glass are blurred for light on its way from something dull, so that lamps are found in them: Blender's Filter
    /// Glossy. 0: not at all.
    pub filter_glossy: f32,
    /// Another number gives other grain; the same one the same picture, bit for bit, on the same card and driver.
    pub seed: u32,
    /// It stops then with what it has.
    pub time: Option<Duration>,
}

impl Default for Quality {
    fn default() -> Quality {
        Quality {
            samples: 256,
            bounces: 12,
            clamp_indirect: 0.0,
            filter_glossy: 0.0,
            seed: 0,
            time: None,
        }
    }
}

/// How rough a mirror is for light from something dull. Blender goes by how likely the path's way was. Here it is the same for all that is
/// dull, so a surface has one look, and a path needs no more room. At 1 the light under a ball of glass keeps most of its strength; the
/// more, the calmer and the dimmer it gets.
fn least_alpha(filter: f32) -> f32 {
    (0.1 * filter).clamp(0.0, 0.5)
}

/// A plain view.
#[derive(Clone)]
pub struct Plainly {
    /// The same one as before means that nothing in it changed.
    pub subject: Arc<Subject>,
    pub view: View,
    pub looks: Looks,
}

impl Plainly {
    /// Whether a picture of this is one of the other too, but for the line around what a click would pick.
    pub fn same_but_hover(&self, o: &Plainly) -> bool {
        Arc::ptr_eq(&self.subject, &o.subject) && self.view == o.view && self.looks.same_but_hover(&o.looks)
    }
}

/// How the work is cut up. None of it changes a bit of the picture; the tests see to that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Paths under way at once: a power of two.
    pub paths: u32,
    /// Works that wait for the card or run there.
    pub in_line: usize,
    /// How long one may take, in milliseconds.
    pub work: f32,
    /// So many paths and slow rays in every work, instead of what fits its time.
    pub fixed: Option<[u32; 2]>,
    /// Things on one page of the ray hardware.
    pub page: usize,
    /// All rays take our own walk, as on a card without ray hardware.
    pub own_walk: bool,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            paths: 1 << 20,
            in_line: 3,
            work: 4.0,
            fixed: None,
            page: 1 << 20,
            own_walk: false,
        }
    }
}

/// What was done, all since the render began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// Samples of pixels that are finished.
    pub samples: u64,
    pub bounces: u64,
    pub shadows: u64,
    /// Rays, and shadow rays, that one go was not enough for, and how many goes those took.
    pub slowed: [u64; 2],
    pub goes: u64,
    /// Light that was no number, and light too strong for a sum.
    pub bad: u64,
    pub capped: u64,
    /// Paths that came to their last surface inside of glass or water, which is then darker than it should be.
    pub cut: u64,
    /// Times that a path was inside of more clear things than it can keep.
    pub crowded: u64,
}

/// The place for paths under way. Kept from one picture to the next.
struct Pool {
    most: u32,
    paths: Buffer,
    shadows: Buffer,
    /// The queues `ready`, `slow` and `free`, one after the other.
    rings: Buffer,
    /// Every path once: what `free` holds at first.
    all: Buffer,
    counts: Buffer,
}

impl Pool {
    fn new(card: &Arc<Card>, turns: &mut Turns, most: u32) -> Result<Pool> {
        ensure!(most.is_power_of_two() && most >= 64, "paths under way: a power of two");
        let many = u64::from(most);
        let all: Vec<u32> = (0..most).collect();
        Ok(Pool {
            most,
            paths: Buffer::new(card, many * PATH, Memory::Card)?,
            shadows: Buffer::new(card, many * SHADOW_RAY, Memory::Card)?,
            rings: Buffer::new(card, 3 * 2 * many * 4, Memory::Card)?,
            all: sent(card, turns, bytemuck::cast_slice(&all))?,
            counts: Buffer::new(card, COUNTS, Memory::Card)?,
        })
    }

    fn ring(&self, i: u64) -> u64 {
        i * 2 * u64::from(self.most) * 4
    }

    fn bytes(&self) -> u64 {
        [&self.paths, &self.shadows, &self.rings, &self.all, &self.counts]
            .map(Buffer::bytes)
            .iter()
            .sum()
    }
}

/// What is held for each pixel.
struct PixelsThere {
    size: [u32; 2],
    /// There is room for so many.
    room: u64,
    sums: [Option<Buffer>; SUMS],
    samples: Buffer,
    given: Buffer,
    /// Its light in [`Kinds`], in whole numbers as the sums are, when that was asked for.
    kinds: Option<Buffer>,
    /// Light, as far as it is known.
    picture: Image,
    /// The same of another size: a view that moves goes back and forth between two.
    other: Option<Image>,
}

impl PixelsThere {
    /// Pictures down to this part of its size share the room of a larger one.
    const LEAST: u64 = 100;

    fn new(card: &Arc<Card>, size: [u32; 2]) -> Result<PixelsThere> {
        let many = u64::from(size[0]) * u64::from(size[1]);
        let mut sums = [const { None }; SUMS];
        for i in USED {
            sums[i] = Some(Buffer::new(card, many * SUM, Memory::Card)?);
        }
        Ok(PixelsThere {
            size,
            room: many,
            sums,
            samples: Buffer::new(card, many * 4, Memory::Card)?,
            given: Buffer::new(card, many * GIVEN, Memory::Card)?,
            kinds: None,
            picture: Image::new(card, size, Format::Light)?,
            other: None,
        })
    }

    /// The room for a picture of this size, out of `old` if that fits.
    fn of(old: Option<PixelsThere>, card: &Arc<Card>, size: [u32; 2], kinds: bool) -> Result<PixelsThere> {
        let mut there = PixelsThere::but_kinds(old, card, size)?;
        there.kinds = match there.kinds {
            Some(there) if kinds => Some(there),
            None if kinds => Some(Buffer::new(card, there.room * KINDS, Memory::Card)?),
            _ => None,
        };
        Ok(there)
    }

    fn but_kinds(old: Option<PixelsThere>, card: &Arc<Card>, size: [u32; 2]) -> Result<PixelsThere> {
        let many = u64::from(size[0]) * u64::from(size[1]);
        let fits = |p: &PixelsThere| (many..=many.saturating_mul(Self::LEAST)).contains(&p.room);
        // what doesn't fit goes first, or the card has to hold both
        let Some(mut there) = old.filter(fits) else {
            return PixelsThere::new(card, size);
        };
        if there.size != size {
            let known = there.other.take().filter(|i| i.size() == size);
            let picture = known.map_or_else(|| Image::new(card, size, Format::Light), Ok)?;
            there.other = Some(std::mem::replace(&mut there.picture, picture));
            there.size = size;
        }
        Ok(there)
    }

    fn bytes(&self) -> u64 {
        let buffers: u64 = self.all().map(|(b, _)| b.bytes()).sum();
        buffers + self.picture.bytes() + self.other.as_ref().map_or(0, Image::bytes)
    }

    /// Everything of the pixels that has to outlive the card, and how many bytes of it each has.
    fn all(&self) -> impl Iterator<Item = (&Buffer, u64)> {
        let sums = self.sums.iter().flatten().map(|b| (b, SUM));
        let kinds = self.kinds.iter().map(|b| (b, KINDS));
        sums.chain([(&self.samples, 4), (&self.given, GIVEN)]).chain(kinds)
    }

    fn many(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1])
    }
}

/// What a pixel gives out beside its light, from the first thing its first sample met.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Given {
    /// Meters along the way the camera looks. 0: nothing is there.
    pub depth: f32,
    pub facing: u32,
    pub color: u32,
    pub shine: u32,
    pub rough_shift: u32,
    pub moved: u32,
    /// The [`crate::Thing::id`], and which material. `u32::MAX`: nothing is there.
    pub thing: u32,
    pub material: u32,
}

/// One pixel, as [`Tracer::read`] gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixel {
    /// Before exposure and all that follows. `orrastra_color::Colors` says what it looks like.
    pub light: [f32; 3],
    pub given: Given,
}

/// A number of 16 bits with a point.
fn from_half(bits: u16) -> f32 {
    let (e, m) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023) / 1024.0);
    let x = if e == 0 {
        m * 2f32.powi(-14)
    } else {
        (1.0 + m) * 2f32.powi(e - 15)
    };
    if bits >> 15 == 0 { x } else { -x }
}

/// The sums of a picture in main memory, to go on from on another card.
#[derive(Clone, PartialEq)]
pub struct Saved {
    size: [u32; 2],
    begun: u64,
    holds: Holds,
    all: Vec<Vec<u8>>,
}

/// What [`Saved`] has beside the light of the pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    /// Of a picture that was made with [`Tracer::kinds`].
    pub kinds: bool,
    /// With [`Tracer::finishes`]: how far each tile is.
    pub rounds: bool,
}

impl Saved {
    /// Samples in it, of all pixels together.
    pub fn samples(&self) -> u64 {
        self.begun
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn holds(&self) -> Holds {
        self.holds
    }

    /// All there is of it, to write down.
    pub fn parts(&self) -> &[Vec<u8>] {
        &self.all
    }

    /// The same read back. None when the parts are not as long as they have to be for a picture of this size.
    pub fn of(size: [u32; 2], samples: u64, holds: Holds, parts: Vec<Vec<u8>>) -> Option<Saved> {
        let long = Saved::lengths(size, holds);
        let fits = parts.len() == long.len() && parts.iter().zip(long).all(|(p, l)| p.len() as u64 == l);
        fits.then_some(Saved {
            size,
            begun: samples,
            holds,
            all: parts,
        })
    }

    /// Bytes of each part, for a picture of this size: as `PixelsThere::all` has them, and then what [`Rounds`] know.
    pub fn lengths(size: [u32; 2], holds: Holds) -> Vec<u64> {
        let pixels = size.iter().map(|s| u64::from(*s)).product::<u64>();
        let each = USED.map(|_| SUM).into_iter().chain([4, GIVEN]);
        let all = each.chain(holds.kinds.then_some(KINDS)).map(|b| pixels * b);
        let rounds = holds.rounds.then(|| Rounds::lengths(size));
        all.chain(rounds.into_iter().flatten()).collect()
    }

    /// The light of these pixels, row by row: the mean of all samples, as exact as 32 bits are. Black where there is none yet.
    pub fn light(&self, pixels: Range<usize>) -> Vec<[f32; 3]> {
        let sums = &self.all[..USED.len()];
        let one = |i: usize| {
            let all = |k: usize| sums.iter().map(|s| number(s, i * SUM as usize + 8 * k)).sum::<f64>();
            [0, 1, 2].map(|k| (all(k) / self.many(i)) as f32)
        };
        pixels.map(one).collect()
    }

    /// The same light in its kinds. None when the picture was made without.
    pub fn kinds(&self, pixels: Range<usize>) -> Option<Vec<Kinds>> {
        let all = self.holds.kinds.then(|| &self.all[USED.len() + 2])?;
        let one = |i: usize| {
            let at = |k: usize| (number(all, i * KINDS as usize + 8 * k) / self.many(i)) as f32;
            bytemuck::cast::<[f32; 30], Kinds>(std::array::from_fn(at))
        };
        Some(pixels.map(one).collect())
    }

    /// Samples of this pixel, but never 0, times 1 of light.
    fn many(&self, pixel: usize) -> f64 {
        let many = self.all[USED.len()][4 * pixel..][..4].try_into().expect("4 bytes");
        ONE * f64::from(u32::from_le_bytes(many).max(1))
    }

    /// What the pixels give out beside their light, row by row.
    pub fn given(&self) -> Vec<Given> {
        bytemuck::pod_collect_to_vec(&self.all[USED.len() + 1])
    }
}

fn number(all: &[u8], at: usize) -> f64 {
    u64::from_le_bytes(all[at..][..8].try_into().expect("8 bytes")) as f64
}

/// Something on the card that has to outlive it.
struct Held<'a> {
    buffer: &'a Buffer,
    /// Bytes of a row, or of eight rows where it is the tiles that have some.
    row: u64,
    by_tiles: bool,
}

impl<'a> Held<'a> {
    /// In the order of [`Saved::lengths`].
    fn all(pixels: &'a PixelsThere, finish: &'a Option<FinishThere>) -> Vec<Held<'a>> {
        let wide = u64::from(pixels.size[0]);
        let all = pixels.all().map(|(buffer, each)| Held {
            buffer,
            row: wide * each,
            by_tiles: false,
        });
        let missed = finish.iter().map(|f| Held {
            buffer: &f.missed,
            row: f.missed.bytes() / u64::from(pixels.size[1].div_ceil(8)),
            by_tiles: true,
        });
        all.chain(missed).collect()
    }

    /// The bytes of these rows. The first begins eight of them.
    fn rows(&self, from: u32, many: u32) -> Range<u64> {
        let [from, end] = [from, from + many].map(|r| u64::from(if self.by_tiles { r.div_ceil(8) } else { r }));
        from * self.row..end * self.row
    }
}

/// Bringing the sums down, strip by strip, while paths go on. First every path comes to its end, so that nothing is half there. Then new
/// ones begin only in rows that were copied already: the copy runs ahead of them, as it is much quicker.
struct Saving {
    into: Saved,
    /// Since when no path is under way: how many samples the works were told to come to, and rows that were copied, from the row of eight
    /// on where the next path begins.
    copied: Option<u32>,
    /// Rows that have arrived.
    arrived: u32,
}

/// What one work was told and carries, until the card is done with it.
struct Sent {
    /// Of this picture: what an older one's work counted means nothing any more.
    picture: u64,
    most: [u32; 2],
    /// No path could begin in it.
    ends: bool,
    /// Rows of the picture it brings down.
    rows: Option<(u32, u32, Buffer)>,
}

/// One for each work in line, in the order they come round.
struct Slot {
    counts: Buffer,
    sent: Option<Sent>,
}

/// How busy the card was with the paths.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub works: u32,
    /// Milliseconds on the card, and the longest of one work.
    pub busy: f32,
    pub longest: f32,
    /// The longest work that was not for the paths: a first look, bringing a picture to the screen.
    pub longest_other: f32,
    /// Milliseconds on the card for all of those.
    pub others: f32,
    /// How long it waited for room in the line, in milliseconds: the longer, the less it holds the card up.
    pub waited: f32,
    /// Paths and slow rays that were in line for the next work, when last seen.
    pub ready: u32,
    pub slow: u32,
}

pub struct Tracer {
    pub(crate) card: Arc<Card>,
    pub(crate) limits: Limits,
    /// For what goes to the card and back.
    pub(crate) turns: Turns,
    /// For the works that follow paths.
    line: Turns,
    slots: VecDeque<Slot>,
    to_screen: ToScreen,
    pub(crate) first: Arc<First>,
    rest: Option<Arc<Rest>>,
    /// Made with the first picture that follows light: plain views do without.
    pool: Option<Pool>,
    recipes: Recipes,
    plain: Plains,
    pictures: Pictures,
    crowds: Crowds,
    subject: Option<SubjectThere>,
    /// For plain views, made when one is asked for first.
    solid: Option<Solid>,
    /// What the panes of plain views see. Those of the same subject share it.
    plainly: Vec<Weak<Placed>>,
    pixels: Option<PixelsThere>,
    pub(crate) engine: Option<Buffer>,
    /// What it reads of the exposure.
    exposed: Vec<Buffer>,
    /// How many pictures were begun here.
    picture: u64,
    /// In which order its samples come, and how many.
    pub(crate) rounds: Option<Rounds>,
    /// The same for the card, when parts are finished one by one.
    pub(crate) finish_there: Option<FinishThere>,
    /// For the pictures that begin from now on.
    pub(crate) finish: Option<Finish>,
    pub(crate) judge: Option<Judge>,
    counted: Counts,
    done: Done,
    pace: [Pace; 2],
    /// What the card gets through in a millisecond, as far as is known: `spent` in shaders/forms.slang.
    speed: Option<f32>,
    /// The most of that in this subject.
    best: f32,
    pub(crate) load: Load,
    saving: Option<Saving>,
    saved: Option<Saved>,
    /// The picture on its way to main memory, and with which work.
    peeked: Option<(Buffer, u64)>,
    /// No path begins any more, and none is under way, as far as the newest counts go.
    stopped: bool,
    still: bool,
    moves: bool,
    kinds: bool,
    /// Chosen lamps send light out in this picture.
    throws: bool,
    /// Only the first sample of each pixel, until this is off.
    once: bool,
    /// Of the pictures that begin from now on.
    exposure: Exposure,
    /// What the last picture that was shown took on the card, in milliseconds.
    show_took: f32,
    /// For [`Tracer::grainy`], once somebody asked.
    see: Option<Compute>,
}

impl Tracer {
    /// Makes only the programs that get shapes ready. Each of the others comes when it is needed, and the large ones that follow paths with
    /// [`Tracer::ready`].
    pub fn new(card: &Arc<Card>, limits: Limits) -> Result<Tracer> {
        Tracer::with(card, limits, Arc::new(First::new(card)?), None)
    }

    /// Another one with the same programs, for a picture beside this one's. Which walk it takes comes with the programs.
    pub fn beside(&self, limits: Limits) -> Result<Tracer> {
        let own_walk = self.limits.own_walk;
        let limits = Limits { own_walk, ..limits };
        Tracer::with(&self.card, limits, self.first.clone(), self.rest.clone())
    }

    fn with(card: &Arc<Card>, limits: Limits, first: Arc<First>, rest: Option<Arc<Rest>>) -> Result<Tracer> {
        let turns = Turns::new(card)?;
        let slot = |_| -> Result<Slot> {
            Ok(Slot {
                counts: Buffer::new(card, COUNTS, Memory::Read)?,
                sent: None,
            })
        };
        let in_line = limits.in_line.max(2);
        let to_screen = ToScreen::of(first.screen.clone());
        Ok(Tracer {
            line: Turns::of(card, in_line)?,
            slots: (0..in_line).map(slot).collect::<Result<_>>()?,
            recipes: Recipes::new(first.sorting.clone()),
            plain: Plains::default(),
            pictures: Pictures::default(),
            crowds: Crowds::default(),
            first,
            to_screen,
            rest,
            pool: None,
            subject: None,
            solid: None,
            plainly: vec![],
            pixels: None,
            engine: None,
            exposed: vec![],
            picture: 0,
            rounds: None,
            finish_there: None,
            finish: None,
            judge: None,
            counted: Counts::zeroed(),
            done: Done::default(),
            pace: [
                Pace::new(limits.work * SHARES[0], 2048, limits.paths),
                Pace::new(limits.work * SHARES[1], 256, limits.paths),
            ],
            speed: None,
            best: 0.0,
            load: Load::default(),
            saving: None,
            saved: None,
            peeked: None,
            stopped: false,
            moves: false,
            kinds: false,
            throws: false,
            once: false,
            still: false,
            exposure: Exposure::default(),
            show_took: 0.0,
            see: None,
            card: card.clone(),
            limits,
            turns,
        })
    }

    /// Makes the programs that follow paths, if they are not there yet.
    pub fn ready(&mut self) -> Result<()> {
        if self.rest.is_none() {
            self.rest = Some(Arc::new(Rest::new(&self.card, self.limits.own_walk)?));
        }
        Ok(())
    }

    /// Whether the pictures that begin from now on are of something that moves. Those may count from where the eye was before, so a few of
    /// their pixels depend on the way it came. All others are the same to the bit however it came.
    pub fn moves(&mut self, moves: bool) {
        self.moves = moves;
    }

    /// Whether the pictures that begin from now on keep their light in [`Kinds`] too. They are the same to the bit, but for what a real card
    /// rounds differently in another program, and take longer and 192 bytes more for each pixel.
    pub fn kinds(&mut self, kinds: bool) {
        self.kinds = kinds;
    }

    /// How the pictures are exposed that begin from now on. Plain views are not.
    pub fn exposes(&mut self, exposure: Exposure) {
        self.exposure = exposure;
    }

    /// Begins a picture: from nothing, or from where `saved` ends, and with a first look at what every pixel sees, without shadows. With
    /// `same` the subject is still the one of the picture before.
    pub fn begin(
        &mut self,
        subject: &Subject,
        same: bool,
        view: &View,
        size: [u32; 2],
        quality: Quality,
        saved: Option<&Saved>,
    ) -> Result<()> {
        let [w, h] = size;
        ensure!(
            size.iter().all(|s| (1..=1 << 16).contains(s)),
            "a picture of {w} x {h} can't be made"
        );
        ensure!((1..1 << 18).contains(&quality.samples), "1 to 262,143 samples a pixel");
        ensure!((1..=63).contains(&quality.bounces), "1 to 63 bounces");
        ensure!(subject.crowds.is_empty(), "crowds are for plain views");
        self.engine = None;
        self.exposed.clear();
        self.saving = None;
        self.saved = None;
        self.peeked = None;
        (self.stopped, self.still, self.once) = (false, false, false);
        self.picture += 1;
        let (known, wires) = self.placed(subject, same, view, size)?;
        self.speed = None;
        for pace in &mut self.pace {
            if known { pace.rested() } else { pace.again() }
        }
        if !known {
            self.best = 0.0;
        }
        self.pixels = Some(PixelsThere::of(self.pixels.take(), &self.card, size, self.kinds)?);
        if self.pool.is_none() {
            self.pool = Some(Pool::new(&self.card, &mut self.turns, self.limits.paths)?);
        }
        let (there, pixels, pool) = (self.subject.as_ref(), self.pixels.as_ref(), self.pool.as_ref());
        let (there, pixels) = (there.expect("just made"), pixels.expect("just made"));
        let pool = pool.expect("just made");
        let holds = Holds {
            kinds: pixels.kinds.is_some(),
            rounds: self.finish.is_some(),
        };
        let saved = saved.filter(|s| s.size == size && s.holds == holds);
        let mut rounds = Rounds::new(self.finish.clone(), size, quality.samples);
        if let Some(last) = saved.and_then(|s| s.all.last()).filter(|_| holds.rounds) {
            rounds.goes_on_from(last);
        }
        self.finish_there = None; // first, or the card has to hold two
        if holds.rounds {
            self.finish_there = Some(FinishThere::new(&self.card, &mut self.turns, &rounds)?);
        }
        self.rounds = Some(rounds);
        let mut told = view.on_card(there.middle, size);
        let views = self.exposure.views.iter().map(|v| v.on_card(there.middle, size));
        let views: Vec<ViewOnCard> = views.collect();
        ensure!(
            views.is_empty() || views.len() > 1 && views.iter().all(|v| v.kind == told.kind),
            "a camera that moves is there at two moments at least, and stays of one kind"
        );
        let opens = self.exposure.opens();
        let mut send = |what: &[u8]| -> Result<u64> {
            let to = sent(&self.card, &mut self.turns, what)?;
            let at = to.address();
            self.exposed.push(to);
            Ok(at)
        };
        if !views.is_empty() {
            (told.moments, told.many) = (send(bytemuck::cast_slice(&views))?, views.len() as u32);
        }
        let apart = there.has.moves || there.has.smoke || !views.is_empty() || view.iris.is_some();
        let shutter = ShutterOnCard {
            opens: if opens.is_empty() {
                0
            } else {
                send(bytemuck::cast_slice(&opens))?
            },
            frame: self.exposure.frame.clamp(0.0, 1.0),
            rolling: self.exposure.rolling.map_or(0, |r| r.from as u32),
            line: self.exposure.rolling.map_or(1.0, |r| r.line.clamp(0.0, 1.0)),
            apart: apart.into(),
        };
        // Light that lamps send out looks for its pixel: that is not worked out where each line of the picture has its own time, nor for a
        // lens that blurs in a camera of another kind.
        let throws = there.aims.1 > 0
            && self.exposure.rolling.is_none()
            && (view.iris.is_none() || matches!(view.kind, Projection::Eye { .. }));
        self.throws = throws;
        let engine = Engine {
            subject: SubjectOnCard {
                shapes: ShapesOnCard {
                    eye: told.at,
                    wire_wide: wires.wide,
                    wire_grows: wires.grows,
                    ..there.told.shapes
                },
                ..there.told
            },
            view: told,
            pixels: Pixels {
                size,
                sums: std::array::from_fn(|i| pixels.sums[i].as_ref().map_or(0, Buffer::address)),
                samples: pixels.samples.address(),
                given: pixels.given.address(),
                kinds: pixels.kinds.as_ref().map_or(0, Buffer::address),
                ..Default::default()
            },
            paths: pool.paths.address(),
            shadows: pool.shadows.address(),
            ready: pool.rings.address() + pool.ring(0),
            slow: pool.rings.address() + pool.ring(1),
            free: pool.rings.address() + pool.ring(2),
            counts: pool.counts.address(),
            paths_most: pool.most,
            bounces_most: quality.bounces,
            seed: quality.seed,
            picture: pixels.picture.number(),
            inside: there.around(view.at),
            most_bounced: quality.clamp_indirect.max(0.0),
            least_alpha: least_alpha(quality.filter_glossy),
            shutter,
            aims: there.aims.0,
            aims_many: if throws { there.aims.1 } else { 0 },
            spare: 0,
            finish: self.finish_there.as_ref().map_or(0, FinishThere::address),
        };
        self.counted = Counts {
            free: [0, pool.most],
            begun: saved.map_or(0, |s| s.begun),
            ..Default::default()
        };
        self.done = Done {
            samples: self.counted.begun,
            ..Default::default()
        };
        self.engine = Some(sent(&self.card, &mut self.turns, bytemuck::bytes_of(&engine))?);
        let counts = Buffer::of(&self.card, &[self.counted])?;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.copy(&counts, 0, &pool.counts, 0, COUNTS);
        work.copy(&pool.all, 0, &pool.rings, pool.ring(2), pool.all.bytes());
        work.send()?;
        // without `saved` what is there from the last picture stays: `make` empties a pixel when its first path begins
        let missed = self.finish_there.iter().map(|f| &f.missed);
        for (i, to) in pixels.all().map(|(to, _)| to).chain(missed).enumerate() {
            let Some(saved) = saved else { break };
            for (k, piece) in saved.all[i].chunks(STRIP).enumerate() {
                let from = Buffer::of(&self.card, piece)?;
                let mut work = begun_beside(&mut self.turns, &mut self.load)?;
                work.copy(&from, 0, to, (k * STRIP) as u64, piece.len() as u64);
                work.send()?;
            }
        }
        if throws && saved.is_none() {
            // what came over other surfaces, and the kinds
            let nothing = Buffer::of(&self.card, &vec![0u8; STRIP])?;
            for (to, bytes) in pixels
                .all()
                .skip(1)
                .take(1)
                .chain(pixels.kinds.iter().map(|b| (b, KINDS)))
            {
                let all = pixels.many() * bytes;
                for from in (0..all).step_by(STRIP) {
                    let mut work = begun_beside(&mut self.turns, &mut self.load)?;
                    work.copy(&nothing, 0, to, from, (all - from).min(STRIP as u64));
                    work.send()?;
                }
            }
        }
        self.glance()?;
        if apart { self.gives() } else { Ok(()) }
    }

    /// Has every pixel told beside its light what is there at the moment the picture is of, through the middle of the lens, and behind all smoke.
    /// Where nothing moves and all is sharp and clear the paths do that.
    fn gives(&mut self) -> Result<()> {
        let size = self.pixels.as_ref().context("no picture was begun")?.size;
        let has = self.has();
        let learn = self.first.learn(&self.card, self.limits.own_walk, has)?;
        let engine = self.engine.as_ref().context("no picture was begun")?.address();
        let mut strips = Strips::new(size, self.limits.work);
        while strips.from < size[1] {
            let mut work = begun_beside(&mut self.turns, &mut self.load)?;
            let (rows, groups) = strips.next(took(work.times(), "gives"));
            work.part("gives");
            let learns = Learns {
                engine,
                learned: 0,
                rows,
                sample: 0,
                gives: 1,
            };
            work.compute(learn, &learns, groups);
            work.send()?;
        }
        Ok(())
    }

    /// What the programs for this picture have to know of.
    fn has(&self) -> Has {
        let mut has = self.subject.as_ref().map(|s| s.has).unwrap_or_default();
        // formulas may ask where the camera is
        has.kinds = self.pixels.as_ref().is_some_and(|p| p.kinds.is_some());
        has.moves |= !self.exposure.views.is_empty() && has.asks != Asks::Numbers;
        has
    }

    /// Has the subject on the card, counted from a point that is good for this eye. Gives whether it was there, and how thick lines are.
    fn placed(&mut self, subject: &Subject, same: bool, view: &View, size: [u32; 2]) -> Result<(bool, Wires)> {
        let (mut known, wires) = (same, Wires::of(view, size));
        let counts = |middle| {
            if self.moves {
                view.counts_from(middle)
            } else {
                middle == view.middle()
            }
        };
        let fits = |s: &SubjectThere| counts(s.middle) && s.holds(&wires);
        if !same || !self.subject.as_ref().is_some_and(fits) {
            known = false;
            self.subject = None; // first, or the card has to hold two
            let there = self.put(subject, view, size)?;
            self.subject = Some(there);
        }
        Ok((known, wires))
    }

    /// Draws a plain view into an image: by what each pixel sees first and the light of a studio. `number`: the picture stands for itself, or is
    /// the one with this number, from 0 on, of those whose mean is shown.
    pub fn plain(&mut self, pane: &mut Pane, plainly: &Plainly, number: Option<u32>, into: &Image) -> Result<()> {
        // one that goes into a mean can't be made twice, and comes at rest
        let hopes = number.unwrap_or(0) == 0 && plainly.looks.clear.is_none() && pane.is_quick();
        if hopes {
            self.plain_at_once(pane, plainly, number, true, into)?;
            let aim = self.aim(&plainly.view, pane.size(), number);
            let solid = self.solid.as_ref().expect("made before");
            if solid.came(&mut self.turns, &aim, pane)? {
                return Ok(());
            }
        }
        pane.asks_again();
        self.plain_at_once(pane, plainly, number, false, into)
    }

    /// `hopes`: see [`Aim::hopes`].
    fn plain_at_once(
        &mut self,
        pane: &mut Pane,
        plainly: &Plainly,
        number: Option<u32>,
        hopes: bool,
        into: &Image,
    ) -> Result<()> {
        let Plainly { subject, view, looks } = plainly;
        pane.has_wires(looks.wires.is_some())?;
        self.sees(pane, subject, view, number, hopes)?;
        self.see_marked(pane, view, looks, number, hopes)?;
        let aim = self.aim(view, pane.size(), number);
        let solid = self.solid.as_ref().expect("made before");
        solid.paint(&mut self.turns, &mut self.load, &aim, looks, pane, number, into)
    }

    /// Hands over what was begun when something went wrong in the middle of it, so that it holds nothing back while nobody wants more.
    pub fn breaks_off(&mut self) -> Result<()> {
        self.turns.send_kept()
    }

    /// The last picture of [`Tracer::plain`] once more, where only what a click would pick is another thing.
    pub fn hover(&mut self, pane: &mut Pane, view: &View, looks: &Looks, into: &Image) -> Result<()> {
        let number = pane.many().checked_sub(1);
        self.see_marked(pane, view, looks, number, false)?;
        let aim = self.aim(view, pane.size(), number);
        let solid = self.solid.as_ref().context("nothing was seen yet")?;
        solid.hover(&mut self.turns, &mut self.load, &aim, looks, pane, into)
    }

    /// Puts a picture that followed light, of whatever size, where the pane's view shows something, and around it the lines of a plain view.
    /// `fresh`: what the pane holds is not yet of this view and of what that picture shows.
    pub fn lit(
        &mut self,
        pane: &mut Pane,
        view: &View,
        looks: &Looks,
        light: &Image,
        fresh: bool,
        into: &Image,
    ) -> Result<()> {
        let aim = self.aim(view, pane.size(), None);
        if fresh {
            self.solid()?;
            let there = self.subject.as_ref().context("no picture was begun")?;
            let solid = self.solid.as_ref().expect("just made");
            solid.see(&mut self.turns, &mut self.load, there, &aim, pane)?;
            pane.there = None; // it sees another one now
        }
        self.see_marked(pane, view, looks, None, false)?;
        let solid = self.solid.as_ref().context("nothing was seen yet")?;
        solid.lit(&mut self.turns, &mut self.load, &aim, looks, pane, light, into)
    }

    /// Works out what every pixel sees first, and waits for the card.
    pub fn see(&mut self, pane: &mut Pane, subject: &Arc<Subject>, view: &View, number: Option<u32>) -> Result<()> {
        self.sees(pane, subject, view, number, false)
    }

    fn sees(
        &mut self,
        pane: &mut Pane,
        subject: &Arc<Subject>,
        view: &View,
        number: Option<u32>,
        hopes: bool,
    ) -> Result<()> {
        self.solid()?;
        let (size, wires) = (pane.size(), Wires::of(view, pane.size()));
        let fits =
            |p: &Arc<Placed>| Arc::ptr_eq(&p.of, subject) && view.counts_from(p.there.middle) && p.there.holds(&wires);
        let had = pane.there.take(); // gone before the next one comes, or the card has to hold two
        self.plainly.retain(|p| p.strong_count() > 0);
        let known = had
            .filter(fits)
            .or_else(|| self.plainly.iter().filter_map(Weak::upgrade).find(fits));
        let there = match known {
            Some(there) => there,
            None => {
                let there = self.put(subject, view, size)?;
                let new = Arc::new(Placed {
                    of: subject.clone(),
                    there,
                });
                self.plainly.push(Arc::downgrade(&new));
                new
            }
        };
        let aim = Aim {
            hopes,
            ..self.aim(view, size, number)
        };
        let solid = self.solid.as_ref().expect("just made");
        solid.see(&mut self.turns, &mut self.load, &there.there, &aim, pane)?;
        pane.there = Some(there);
        Ok(())
    }

    fn solid(&mut self) -> Result<()> {
        if self.solid.is_none() {
            self.solid = Some(Solid::new(&self.card, self.limits.own_walk || !self.card.asks_rays())?);
        }
        Ok(())
    }

    fn put(&mut self, subject: &Subject, view: &View, size: [u32; 2]) -> Result<SubjectThere> {
        SubjectThere::new(
            &self.card,
            &mut self.turns,
            &mut self.recipes,
            &mut self.plain,
            &mut self.pictures,
            &mut self.crowds,
            subject,
            view.middle(),
            self.limits.page,
            Wires::roomy(view, size),
        )
    }

    fn see_marked(
        &mut self,
        pane: &mut Pane,
        view: &View,
        looks: &Looks,
        number: Option<u32>,
        hopes: bool,
    ) -> Result<()> {
        let aim = Aim {
            hopes,
            ..self.aim(view, pane.size(), number)
        };
        let fits = |p: &Placed| {
            let same = looks.marked.as_ref().is_some_and(|m| Arc::ptr_eq(&p.of, m));
            same && view.counts_from(p.there.middle) && p.there.holds(&aim.wires)
        };
        pane.marked.take_if(|p| !fits(p));
        let all = pane.there.as_ref().map(|p| (&p.of.things, &p.of.crowds, &p.of.moves));
        pane.all_marked = looks
            .marked
            .as_ref()
            .is_some_and(|m| all == Some((&m.things, &m.crowds, &m.moves)));
        if pane.all_marked {
            pane.marked = None;
            return Ok(());
        }
        if let (None, Some(marked)) = (&pane.marked, &looks.marked) {
            let there = self.put(marked, view, pane.size())?;
            pane.marked = Some(Placed {
                of: marked.clone(),
                there,
            });
        }
        let solid = self.solid.as_ref().context("nothing was seen yet")?;
        solid.see_behind(&mut self.turns, &mut self.load, &aim, pane)
    }

    /// Lets go of all that only pictures need that follow light, but not of its programs.
    pub fn rest(&mut self) {
        (self.engine, self.pixels, self.pool, self.subject) = (None, None, None, None);
        (self.saving, self.saved) = (None, None);
    }

    fn aim<'a>(&self, view: &'a View, size: [u32; 2], number: Option<u32>) -> Aim<'a> {
        Aim {
            view,
            shift: shift(number.unwrap_or(0)),
            wires: Wires::of(view, size),
            work: self.limits.work,
            hopes: false,
        }
    }

    /// What the pixels of a pane see, row by row. Waits for the card.
    pub fn seen(&mut self, pane: &Pane) -> Result<Vec<Seen>> {
        pane.read(&self.card, &mut self.turns, &mut self.load)
    }

    /// In strips, as nobody knows yet how long this takes.
    fn glance(&mut self) -> Result<()> {
        let size = self.pixels.as_ref().context("no picture was begun")?.size;
        let has = self.has();
        let glance = self.first.glance(&self.card, self.limits.own_walk, has)?;
        let mut strips = Strips::new(size, self.limits.work);
        while strips.from < size[1] {
            let mut work = begun_beside(&mut self.turns, &mut self.load)?;
            let (rows, groups) = strips.next(took(work.times(), "glance"));
            work.part("glance");
            let mut told = told(&self.engine)?;
            told.rows = rows;
            work.compute(glance, &told, groups);
            work.send()?;
        }
        Ok(())
    }

    /// The programs that [`Tracer::work`] has to make first, if any. A driver can take long for them, so a thread that has more to do lets
    /// another one make them.
    pub(crate) fn missing(&self) -> Option<impl FnOnce() -> Result<()> + Send + 'static> {
        let rest = self.rest.as_ref()?;
        let (has, lamps, throws) = (self.has(), self.subject.as_ref().is_some_and(|s| s.lamps), self.throws);
        if rest.are_there(has, lamps, throws) {
            return None;
        }
        let (rest, card, own) = (rest.clone(), self.card.clone(), self.limits.own_walk);
        Some(move || rest.makes(&card, own, has, lamps, throws))
    }

    /// Hands the card one work for the paths: as much as fits its time. Waits only while all works in line are still out.
    pub fn work(&mut self) -> Result<()> {
        let over = |r: &Rounds| !r.is_last() && self.done.samples == r.end();
        if self.rounds.as_ref().is_some_and(over) && self.saving.is_none() && !self.stopped {
            self.next_round()?;
        }
        let rest = self.rest.as_ref().context("the programs are not there yet")?;
        let (has, lamps) = (self.has(), self.subject.as_ref().is_some_and(|s| s.lamps));
        let [bounce, shadows, slow] = rest.follow(&self.card, self.limits.own_walk, has, lamps)?;
        let throws = match self.throws {
            true => Some(rest.throws(&self.card, self.limits.own_walk, has)?),
            false => None,
        };
        let mut told = told(&self.engine)?;
        let pixels = self.pixels.as_ref().context("no picture was begun")?;
        // after a rest the card is slow at first, and a work as large as the last one would hold it for long
        let mine = |s: &Sent| s.picture == self.picture;
        if self.slots.iter().any(|s| s.sent.as_ref().is_some_and(mine)) && self.line.free(true, Duration::ZERO)? {
            self.pace.iter_mut().for_each(Pace::rested);
            self.speed = self.speed.map(|s| s / 16.0);
        }
        let began = Instant::now();
        let mut work = begun(&mut self.line)?;
        self.load.waited += began.elapsed().as_secs_f32() * 1e3;
        let mut slot = self.slots.pop_front().expect("as many as there are turns");
        if let Some(sent) = slot.sent.take() {
            // the card is done with that one
            let counts = slot.counts.read::<Counts>()[0];
            // Bounces, with their shadow rays, and slow rays run side by side, so nobody knows how long each took alone. When there were
            // more slow rays than the work took, each has the part of the time that it cost, and so they keep to their shares. Else the work
            // may take all of its time: a few slow rays cost little, but a single one can take long.
            let time = took(work.times(), "bounces")
                .zip(took(work.times(), "shadows"))
                .map(|(a, b)| a + b);
            let cost = [
                counts.spent as f32 + counts.shadow_spent as f32,
                counts.slow_spent as f32,
            ];
            let every = cost[0] + cost[1];
            let parts = match counts.many[2] < sent.most[1] {
                true => SHARES,
                false => cost.map(|c| c / every.max(1.0)),
            };
            let [bounces, slow] = parts.map(|part| time.map(|t| t * part));
            let all = work.times().iter().map(|t| t.1).sum::<f32>();
            self.load.works += 1;
            self.load.busy += all;
            self.load.longest = self.load.longest.max(all);
            // what an older picture's work took says nothing about this one
            if sent.picture == self.picture {
                self.pace[0].took(sent.most[0], counts.many[1], bounces);
                self.pace[1].took(sent.most[1], counts.many[2], slow);
                if let Some(time) = time.filter(|t| *t > 0.05) {
                    let speed = every / time;
                    self.speed = Some(speed);
                    self.best = if time > TOO_LONG * self.limits.work {
                        0.5 * self.best
                    } else {
                        self.best.max(speed)
                    };
                    for (pace, one) in self.pace.iter_mut().zip(ONE_GO) {
                        pace.surely(SURELY * self.best / one);
                    }
                }
                self.done.add(&self.counted, &counts);
                let c = &counts;
                // only when neither this work nor one that is still in line may have begun some
                let ends = sent.ends && self.slots.iter().flat_map(|s| &s.sent).all(|s| s.ends);
                self.still = ends && c.ready[0] == c.ready[1] && c.slow[0] == c.slow[1] && self.done.samples == c.begun;
                self.load.ready = c.ready[1].wrapping_sub(c.ready[0]);
                self.load.slow = c.slow[1].wrapping_sub(c.slow[0]);
                self.counted = counts;
                if let (Some((from, many, strip)), Some(saving)) = (sent.rows, &mut self.saving) {
                    saving.arrives(&Held::all(pixels, &self.finish_there), from, many, &strip.read());
                }
            }
        }
        let rounds = self.rounds.as_ref().context("no picture was begun")?;
        told.until = match (self.stopped, self.once) {
            (true, _) => 0,
            (_, true) => pixels.many().min(rounds.end()),
            _ => rounds.end(),
        };
        let mut rows = None;
        if let Some(saving) = &mut self.saving {
            let state = (self.counted.begun, self.still, told.until);
            // light that lamps send out falls anywhere, on rows that wait to be copied as well
            let all = Held::all(pixels, &self.finish_there);
            (told.until, rows) = saving.next(&self.card, pixels.size, &all, rounds, state, self.throws)?;
            if saving.arrived == pixels.size[1] {
                self.saved = self.saving.take().map(|s| s.into);
            }
        }
        let most = self.limits.fixed.unwrap_or([self.pace[0].many(), self.pace[1].many()]);
        [told.most, told.most_slow] = most;
        // much more than was expected: a part of the picture that costs far more than the last. The rest of it waits.
        // Never more than a fast card gets through in time, whatever was measured, and little as long as nothing was.
        let much = |speed: f32| {
            (speed.max(SURELY * self.best) * self.limits.work * 1.25).clamp(1e5, SPENT_MOST * self.limits.work)
        };
        told.spent_most = match self.limits.fixed {
            Some(_) => u32::MAX,
            None => self.speed.map_or(SPENT_FIRST, much) as u32,
        };
        let counts = &self.pool.as_ref().context("no picture was begun")?.counts;
        work.part("plan");
        work.compute(&rest.plan, &told, [1; 3]);
        work.compute_by(&rest.make, &told, counts, GROUPS);
        work.part("bounces");
        // The slow rays beside the bounces: a single one of them can take as long as thousands of quick ones, and nothing should wait for it.
        // The two have no path in common, and what both write is only ever added to.
        work.compute_beside(&[(bounce, GROUPS + 12), (slow, GROUPS + 24)], &told, counts);
        if let Some(throws) = throws {
            work.compute_by(throws, &told, counts, GROUPS + 36);
        }
        work.part("shadows");
        work.compute_by(shadows, &told, counts, GROUPS + 12);
        work.part("counts");
        work.copy(counts, 0, &slot.counts, 0, COUNTS);
        if let Some((from, many, strip)) = &rows {
            let mut at = 0;
            for held in Held::all(pixels, &self.finish_there) {
                let there = held.rows(*from, *many);
                work.copy(held.buffer, there.start, strip, at, there.end - there.start);
                at += there.end - there.start;
            }
        }
        work.send()?;
        let ends = told.until == 0;
        self.still &= ends;
        slot.sent = Some(Sent {
            picture: self.picture,
            most,
            ends,
            rows,
        });
        self.slots.push_back(slot);
        Ok(())
    }

    pub fn card(&self) -> &Arc<Card> {
        &self.card
    }

    pub(crate) fn take(&mut self, rest: Rest) {
        self.rest = Some(Arc::new(rest));
    }

    /// What [`Tracer::show`] took on the card lately, in milliseconds.
    pub(crate) fn show_took(&self) -> f32 {
        self.show_took
    }

    /// What is known to be done. The works in line are not in it yet.
    pub fn done(&self) -> Done {
        self.done
    }

    /// Every sample asked for is in.
    pub fn is_finished(&self) -> bool {
        let all = |r: &Rounds| r.is_last() && self.done.samples == r.end();
        self.engine.is_some() && (self.rounds.as_ref().is_some_and(all) || self.stopped && self.still)
    }

    /// Whether every pixel gets its first sample before any gets another. Else a small picture has hundreds in its sky before the first path
    /// between things has ended, and those pixels still show what was there before.
    pub(crate) fn once(&mut self, once: bool) {
        self.once = once;
    }

    /// Of the picture that was begun last.
    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        self.pixels.as_ref().map(|p| p.size)
    }

    /// Begins no more samples: the picture is finished once those under way are.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// What the works did to the card since this was last asked.
    pub fn load(&mut self) -> Load {
        std::mem::take(&mut self.load)
    }

    /// Bytes of its memory that the paths, the pixels and the subject take.
    pub fn memory(&self) -> [u64; 3] {
        [
            self.pool.as_ref().map_or(0, Pool::bytes) + self.solid.as_ref().map_or(0, Solid::bytes),
            self.pixels.as_ref().map_or(0, PixelsThere::bytes)
                + self.finish_there.as_ref().map_or(0, FinishThere::bytes),
            self.recipes.bytes()
                + self.plain.bytes()
                + self.pictures.bytes()
                + self.crowds.bytes()
                + self.subject.as_ref().map_or(0, |s| s.bytes),
        ]
    }

    /// Has the next works bring the sums down to main memory. [`Tracer::saved`] has them once they are all there.
    pub fn save(&mut self) {
        if let (None, Some(pixels)) = (&self.saving, &self.pixels) {
            self.saving = Some(Saving {
                into: Saved {
                    size: pixels.size,
                    begun: 0,
                    holds: Holds {
                        kinds: pixels.kinds.is_some(),
                        rounds: self.finish_there.is_some(),
                    },
                    all: Held::all(pixels, &self.finish_there)
                        .iter()
                        .map(|held| vec![0; held.rows(0, pixels.size[1]).end as usize])
                        .collect(),
                },
                copied: None,
                arrived: 0,
            });
        }
    }

    pub fn saved(&mut self) -> Option<Saved> {
        self.saved.take()
    }

    /// Works out the picture from the sums: [`Tracer::picture`]. Any work begun after this one finds it there.
    pub fn show(&mut self) -> Result<()> {
        let rest = self.rest.as_ref().context("the programs are not there yet")?;
        let size = self.pixels.as_ref().context("no picture was begun")?.size;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        if let Some(took) = took(work.times(), "show") {
            self.show_took = took;
        }
        work.part("show");
        work.compute(
            &rest.show,
            &told(&self.engine)?,
            [size[0].div_ceil(8), size[1].div_ceil(8), 1],
        );
        work.send()
    }

    /// The light of the picture, as it was last shown: [`Format::Light`].
    pub fn picture(&self) -> Option<&Image> {
        Some(&self.pixels.as_ref()?.picture)
    }

    /// Has the picture come to main memory as far as it is, while paths go on. [`Tracer::peeked`] has it once it is there.
    pub fn peek(&mut self) -> Result<()> {
        if self.peeked.is_some() {
            return Ok(());
        }
        self.show()?;
        let pixels = self.pixels.as_ref().context("no picture was begun")?;
        let to = Buffer::new(&self.card, pixels.picture.bytes(), Memory::Read)?;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.take(&pixels.picture, [0, 0], pixels.size, &to);
        let number = work.number();
        work.send()?;
        self.peeked = Some((to, number));
        Ok(())
    }

    /// The light of each pixel in 16 bits a number, row by row, from the last [`Tracer::peek`]. Waits for nothing.
    pub fn peeked(&mut self) -> Result<Option<Vec<[u16; 4]>>> {
        match &self.peeked {
            Some((_, number)) if self.card.wait(*number, Duration::ZERO)? => {}
            _ => return Ok(None),
        }
        Ok(self.peeked.take().map(|(there, _)| there.read()))
    }

    /// The same as it looks on a screen, into an image of the same size and of the format [`ToScreen::format`] says.
    pub fn to_screen(&mut self, into: &Image, colors: &Colors) -> Result<()> {
        let picture = &self.pixels.as_ref().context("no picture was begun")?.picture;
        ensure!(
            into.size() == picture.size(),
            "the image has another size than the picture"
        );
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.part("screen");
        self.to_screen.draw(&mut work, colors, picture, into)?;
        work.send()
    }

    /// Takes the grain out of a picture with so many samples of each pixel, as it was last shown. `subject` and `view` are those it was begun
    /// with. `again`: the last one that `calm` had is this one, when it had fewer.
    pub fn calm(
        &mut self,
        calm: &mut Calm,
        (subject, view): (&Arc<Subject>, &View),
        samples: f32,
        again: bool,
    ) -> Result<()> {
        let (programs, grainy) = grainy(&self.rest, &self.pixels, &self.subject)?;
        calm.clean(
            programs,
            &mut self.turns,
            &mut self.load,
            &grainy,
            (subject, view),
            (samples, again),
        )
    }

    /// The cleaned picture as it looks on a screen, as [`Tracer::to_screen`]. At rest the plain mean of more and more samples takes its
    /// place: `samples` are those of each pixel that it was last shown with.
    pub fn calm_to_screen(&mut self, calm: &mut Calm, samples: f32, into: &Image, colors: &Colors) -> Result<()> {
        if Calm::is_plain(samples) {
            return self.to_screen(into, colors);
        }
        let (programs, grainy) = grainy(&self.rest, &self.pixels, &self.subject)?;
        calm.mix(programs, &mut self.turns, &mut self.load, &grainy, samples)?;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.part("screen");
        self.to_screen.draw(&mut work, colors, calm.picture(), into)?;
        work.send()
    }

    /// The pixels of the picture as it was last shown, from this one on, so many, row by row. Waits for the card.
    pub fn read(&mut self, at: [u32; 2], size: [u32; 2]) -> Result<Vec<Pixel>> {
        let pixels = self.pixels.as_ref().context("no picture was begun")?;
        let whole = pixels.size;
        let inside = (0..2).all(|k| size[k] > 0 && at[k] < whole[k] && size[k] <= whole[k] - at[k]);
        ensure!(inside, "the picture has no pixels there");
        let many = u64::from(size[0]) * u64::from(size[1]);
        let light = Buffer::new(&self.card, many * 8, Memory::Read)?;
        let given = Buffer::new(&self.card, many * GIVEN, Memory::Read)?;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.take(&pixels.picture, at, size, &light);
        for row in 0..size[1] {
            let from = u64::from(at[1] + row) * u64::from(whole[0]) + u64::from(at[0]);
            let bytes = u64::from(size[0]) * GIVEN;
            work.copy(&pixels.given, from * GIVEN, &given, u64::from(row) * bytes, bytes);
        }
        work.send()?;
        self.turns.finish()?;
        let light = light.read::<[u16; 4]>();
        let light = light.iter().map(|[r, g, b, _]| [*r, *g, *b].map(from_half));
        let all = light.zip(given.read::<Given>());
        Ok(all.map(|(light, given)| Pixel { light, given }).collect())
    }

    /// What has to be known of each pixel to take the grain out of a picture that is finished: as shaders/grainy.slang says, row by row. Any
    /// work begun after this one finds it there. `goes` is asked before each work and may end it: then there is none.
    pub fn grainy(&mut self, mut goes: impl FnMut() -> Result<bool>) -> Result<Option<Buffer>> {
        ensure!(self.is_finished(), "the picture is not finished");
        let size = self.pixels.as_ref().context("no picture was begun")?.size;
        let many = self.pixels.as_ref().context("no picture was begun")?.many();
        let engine = self.engine.as_ref().context("no picture was begun")?.address();
        let has = self.has();
        let learn = self.first.learn(&self.card, self.limits.own_walk, has)?;
        let learned = Buffer::new(&self.card, many * LEARNED, Memory::Card)?;
        let deepest = self.rounds.as_ref().map_or(1, Rounds::deepest);
        let looks = deepest.clamp(1, LOOKS);
        let mut strips = Strips::new(size, self.limits.work);
        for sample in 0..looks {
            strips.from = 0;
            while strips.from < size[1] {
                if !goes()? {
                    return Ok(None);
                }
                let mut work = begun_beside(&mut self.turns, &mut self.load)?;
                let (rows, groups) = strips.next(took(work.times(), "learn"));
                work.part("learn");
                work.compute(
                    learn,
                    &Learns {
                        engine,
                        learned: learned.address(),
                        rows,
                        sample,
                        gives: 0,
                    },
                    groups,
                );
                work.send()?;
            }
        }
        let into = Buffer::new(&self.card, many * GRAINY, Memory::Card)?;
        if self.see.is_none() {
            self.see = Some(Compute::new(&self.card, QUEUES, "see")?);
        }
        let groups = u32::try_from(many.div_ceil(64))?;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.part("see");
        work.compute(
            self.see.as_ref().expect("just made"),
            &Sees {
                engine,
                learned: learned.address(),
                into: into.address(),
                looks,
                spare: 0,
            },
            [groups.min(1024), groups.div_ceil(1024), 1],
        );
        work.send()?;
        Ok(Some(into))
    }

    /// What the pixels give out beside their light, row by row. Waits for the card.
    pub fn given(&mut self) -> Result<Vec<Given>> {
        let pixels = self.pixels.as_ref().context("no picture was begun")?;
        let bytes = pixels.many() * GIVEN;
        let to = Buffer::new(&self.card, bytes, Memory::Read)?;
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.copy(&pixels.given, 0, &to, 0, bytes);
        work.send()?;
        self.turns.finish()?;
        Ok(to.read())
    }
}

impl Given {
    /// How much of white light its surface gives back, in whatever way.
    pub fn gives_back(&self) -> [f32; 3] {
        let of = |bits: u32, k: usize| (bits >> (8 * k) & 255) as f32 / 255.0;
        [0, 1, 2].map(|k| (of(self.color, k) + of(self.shine, k)).min(1.0))
    }

    /// Which way the surface faces, in the world. Length 1; all 0 where nothing is.
    pub fn normal(&self) -> [f32; 3] {
        if self.thing == u32::MAX {
            return [0.0; 3];
        }
        let half = |bits: u32| (f32::from(bits as u16 as i16) / 32767.0).max(-1.0);
        let p = [half(self.facing), half(self.facing >> 16)];
        let z = 1.0 - p[0].abs() - p[1].abs();
        let side = |x: f32| if x >= 0.0 { 1.0 } else { -1.0 };
        let [x, y] = if z < 0.0 {
            [(1.0 - p[1].abs()) * side(p[0]), (1.0 - p[0].abs()) * side(p[1])]
        } else {
            p
        };
        let long = (x * x + y * y + z * z).sqrt();
        [x, y, z].map(|v| v / long)
    }
}

impl Saving {
    /// Up to which sample paths may begin in the next work, and which rows it brings down.
    #[allow(clippy::type_complexity)]
    fn next(
        &mut self,
        card: &Arc<Card>,
        size: [u32; 2],
        held: &[Held],
        rounds: &Rounds,
        (begun, still, all): (u64, bool, u64),
        waits: bool,
    ) -> Result<(u64, Option<(u32, u32, Buffer)>)> {
        let high = size[1];
        if self.copied.is_none() {
            if !still {
                return Ok((0, None));
            }
            self.into.begun = begun;
            // no round begins while this is under way
            self.into.all.extend(rounds.bytes());
        }
        let copied = self.copied.unwrap_or(0);
        // Rows of eight are what paths begin in, one after the other: `pixel_at` in shaders/engine.slang.
        let first = 8 * rounds.band(self.into.begun);
        let until = match copied {
            0 => 0,
            c if c == high => all,
            _ if waits => 0,
            c => rounds.until(self.into.begun, c).min(all),
        };
        if copied == high {
            return Ok((until, None));
        }
        let from = if first + copied < high {
            first + copied
        } else {
            first + copied - high
        };
        let bytes = |rows: u32| held.iter().map(|h| h.rows(0, rows).end).sum::<u64>();
        let fit = (STRIP as u64 / bytes(8) * 8).max(8) as u32;
        let end = if from < first { first } else { high };
        let many = fit.min(end - from);
        self.copied = Some(copied + many);
        let strip = Buffer::new(card, bytes(many), Memory::Read)?;
        Ok((until, Some((from, many, strip))))
    }

    fn arrives(&mut self, held: &[Held], from: u32, many: u32, strip: &[u8]) {
        let mut at = 0;
        for (into, held) in self.into.all.iter_mut().zip(held) {
            let there = held.rows(from, many);
            let into = &mut into[there.start as usize..there.end as usize];
            into.copy_from_slice(&strip[at..][..into.len()]);
            at += into.len();
        }
        self.arrived += many;
    }
}

impl Done {
    /// What was done since `before`.
    pub fn since(&self, before: &Done) -> Done {
        Done {
            samples: self.samples - before.samples,
            bounces: self.bounces - before.bounces,
            shadows: self.shadows - before.shadows,
            slowed: std::array::from_fn(|i| self.slowed[i] - before.slowed[i]),
            goes: self.goes - before.goes,
            bad: self.bad - before.bad,
            capped: self.capped - before.capped,
            cut: self.cut - before.cut,
            crowded: self.crowded - before.crowded,
        }
    }

    pub fn plus(&self, more: &Done) -> Done {
        Done {
            samples: self.samples + more.samples,
            bounces: self.bounces + more.bounces,
            shadows: self.shadows + more.shadows,
            slowed: std::array::from_fn(|i| self.slowed[i] + more.slowed[i]),
            goes: self.goes + more.goes,
            bad: self.bad + more.bad,
            capped: self.capped + more.capped,
            cut: self.cut + more.cut,
            crowded: self.crowded + more.crowded,
        }
    }

    fn add(&mut self, old: &Counts, new: &Counts) {
        let more = |a: u32, b: u32| u64::from(b.wrapping_sub(a)); // they start again at 0 after 4 billion
        self.samples += more(old.ended, new.ended);
        self.bounces += more(old.bounces, new.bounces);
        self.shadows += more(old.shadows, new.shadows);
        self.slowed[0] += more(old.slowed, new.slowed);
        self.slowed[1] += more(old.slowed_shadows, new.slowed_shadows);
        self.goes += more(old.goes, new.goes);
        self.bad += more(old.bad, new.bad);
        self.capped += more(old.capped, new.capped);
        self.cut += more(old.cut, new.cut);
        self.crowded += more(old.crowded, new.crowded);
    }
}

fn grainy<'a>(
    rest: &'a Option<Arc<Rest>>,
    pixels: &'a Option<PixelsThere>,
    subject: &Option<SubjectThere>,
) -> Result<(&'a calm::Programs, Grainy<'a>)> {
    let rest = rest.as_ref().context("the programs are not there yet")?;
    let pixels = pixels.as_ref().context("no picture was begun")?;
    let grainy = Grainy {
        size: pixels.size,
        middle: subject.as_ref().context("no picture was begun")?.middle,
        given: &pixels.given,
        picture: &pixels.picture,
    };
    Ok((&rest.calm, grainy))
}

fn told(engine: &Option<Buffer>) -> Result<Told> {
    Ok(Told {
        engine: engine.as_ref().context("no picture was begun")?.address(),
        ..Default::default()
    })
}

/// What one program does for every pixel in strips, when nobody knows yet how long it takes.
pub(crate) struct Strips {
    size: [u32; 2],
    /// In milliseconds.
    work: f32,
    pub from: u32,
    rows: u32,
}

impl Strips {
    pub fn new(size: [u32; 2], work: f32) -> Strips {
        Strips {
            size,
            work,
            from: 0,
            rows: 32,
        }
    }

    /// From which row on, and how many, in this work; and the groups of 8 by 8 pixels for that. No row is in two works. `took` is the time of
    /// an earlier one.
    pub fn next(&mut self, took: Option<f32>) -> ([u32; 2], [u32; 3]) {
        let [width, high] = self.size;
        if let Some(took) = took {
            let rows = self.rows;
            self.rows = if took < self.work / 3.0 { rows * 2 } else { rows };
            self.rows = if took > self.work { rows / 2 } else { self.rows };
            self.rows = (self.rows / 8 * 8).clamp(8, (GLANCES / width / 8 * 8).max(8));
        }
        let rows = [self.from, self.rows];
        let groups = [width.div_ceil(8), self.rows.min(high - self.from).div_ceil(8), 1];
        self.from += self.rows;
        (rows, groups)
    }
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Learns {
    engine: u64,
    learned: u64,
    rows: [u32; 2],
    sample: u32,
    gives: u32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Sees {
    engine: u64,
    learned: u64,
    into: u64,
    looks: u32,
    spare: u32,
}

/// The same for what does not follow paths.
pub(crate) fn begun_beside<'a>(turns: &'a mut Turns, load: &mut Load) -> Result<Work<'a>> {
    let work = begun(turns)?;
    let took: f32 = work.times().iter().map(|t| t.1).sum();
    load.others += took;
    load.longest_other = load.longest_other.max(took);
    Ok(work)
}

pub(crate) fn begun(turns: &mut Turns) -> Result<Work<'_>> {
    turns.begin(Duration::MAX)?.context("the graphics card did not finish")
}

/// How long the part of this name took, of these.
pub(crate) fn took(times: &[(&'static str, f32)], name: &str) -> Option<f32> {
    let mut all = times.iter().filter(|t| t.0 == name).map(|t| t.1).peekable();
    all.peek()?;
    Some(all.sum())
}

#[cfg(test)]
mod tests {
    use super::Strips;

    /// What `learn` adds up would count twice in a row that two works have.
    #[test]
    fn strips_have_every_row_once() {
        for size in [[1280, 720], [1920, 1080], [3840, 2160]] {
            let (mut strips, mut from) = (Strips::new(size, 10.0), 0);
            // quick until the strips are as large as they get, then too slow
            while from < size[1] {
                let took = if from < 400 { 1.0 } else { 20.0 };
                let (rows, groups) = strips.next(Some(took));
                assert_eq!(rows[0], from);
                from += groups[1] * 8;
            }
        }
    }
}
