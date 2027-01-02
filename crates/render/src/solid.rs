// SPDX-License-Identifier: GPL-3.0-or-later
//! Plain views: what each pixel sees first, and how that looks by the light of a studio. No material is asked and no light followed, so all
//! pixels of a 4K picture are there in time for a hand that moves something.

use std::cell::Cell;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, Image, Memory, Turns, Work};

use crate::camera::{Iris, Projection, View};
use crate::changed::OldPixels;
use crate::masked::{Masked, MaskedOnCard, MaskedThere};
use crate::matcap::{self, MatCap};
use crate::paths::{ShapesOnCard, SubjectOnCard, ViewOnCard};
use crate::placed::SubjectThere;
use crate::plain::Wires;
use crate::programs::{Each, Has, side_by_side};
use crate::subject::{Rows, Subject};
use crate::tracer::{Load, begun_beside, took};

/// Pixels of a block each way: `SIDE` in shaders/solid.slang.
const SIDE: u32 = 16;
/// Rays there is a place for in a list of those that go on, and what each takes: `LEFTS_MOST` and `Left`.
const LEFTS: u64 = 1 << 18;
const LEFT: u64 = 32;
/// What stands before them: how many groups, and how many rays.
const HEAD: u64 = 16;
/// Rays go on so many times in one work, before anyone looks whether there are some left, and each time may cost so much (`spent` in
/// shaders/cost.slang). Little at first: 64 of them wait for the slowest one.
const ROUNDS: [u32; 3] = [512, 4096, 16384];
/// Rows of the first work of a new pane.
const ROWS: u32 = 128;
/// In place of an image, where there is none.
const NONE_MADE: u32 = u32::MAX;

/// What a pixel sees.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Seen {
    /// Meters along its ray.
    pub far: f32,
    pub facing: u32,
    /// The [`crate::Thing::id`]. `u32::MAX`: nothing is there.
    pub id: u32,
    /// Of a recipe: which of its steps made this surface.
    pub step: u32,
}

/// Edges that stand out are lighter and corners darker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cavity {
    /// How strong: 1 is usual.
    pub ridge: f32,
    pub valley: f32,
    /// By how the surface turns within a few pixels.
    pub fine: bool,
    /// By what lies higher and lower so many meters around.
    pub reach: Option<f32>,
}

/// What a plain view is lit by.
#[derive(Clone, Copy, Debug)]
pub enum Shine {
    /// Three soft lights. They go with the eye, or stay where they are in the world, and are turned by so much around what is up there.
    Studio { turned: f32, stays: bool },
    /// Every side is as bright as the others.
    Flat,
    /// Each side as the ball shows it, or the ball in a mirror.
    Ball { of: &'static MatCap, flipped: bool },
}

impl Default for Shine {
    fn default() -> Shine {
        Shine::Studio {
            turned: 0.0,
            stays: false,
        }
    }
}

impl PartialEq for Shine {
    fn eq(&self, other: &Shine) -> bool {
        match (*self, *other) {
            (Shine::Studio { turned, stays }, Shine::Studio { turned: t, stays: s }) => (turned, stays) == (t, s),
            (Shine::Flat, Shine::Flat) => true,
            (Shine::Ball { of, flipped }, Shine::Ball { of: o, flipped: f }) => std::ptr::eq(of, o) && flipped == f,
            _ => false,
        }
    }
}

/// How a plain view looks, and the lines around things in any view.
#[derive(Clone, Default)]
pub struct Looks {
    /// By [`crate::Thing::id`]: see [`Looks::tint`]. And after them, so many by [`crate::Thing::material`], which show in their place.
    pub tints: Arc<[u32]>,
    pub tones: usize,
    /// Things that get a line around them also where something else is in front: what is picked, and what a click would pick.
    pub marked: Option<Arc<Subject>>,
    /// The id of the one that a click would pick.
    pub hover: Option<u32>,
    /// Everything lets through so much of what is behind it, from 0 to 1.
    pub clear: Option<f32>,
    pub grid: bool,
    /// The lines of X and Y, on the grid.
    pub axes: bool,
    /// Lines over the surfaces that show where one has a kink, and the fronts and backs of faces in two colors.
    pub stripes: bool,
    pub sides: bool,
    /// Marks what this lens shows sharp, through which the view looks.
    pub peaking: Option<Iris>,
    pub cavity: Option<Cavity>,
    pub shine: Shine,
    /// Dark lines along edges and around the faces of meshes, which cover so much of what is under them, from 0 to 1.
    pub wires: Option<f32>,
    /// The grid stands behind everything instead of lying on the ground.
    pub side: bool,
    /// From one strong line of the grid to the next, in meters.
    pub major: f32,
    /// Of the thing with this id, which stands there.
    pub masked: Option<(Masked, u32, Rows)>,
}

impl Looks {
    /// A thing in this color, and whether it is picked and is the active one.
    pub fn tint(color: [f32; 3], picked: bool, active: bool) -> u32 {
        let [r, g, b] = color.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u32);
        r | g << 8 | b << 16 | u32::from(picked) << 24 | u32::from(active) << 25
    }

    /// Whether a picture of this is a picture of the other too, but for the line around what a click would pick.
    pub fn same_but_hover(&self, o: &Looks) -> bool {
        Arc::ptr_eq(&self.tints, &o.tints)
            && (self.clear, self.grid, self.axes, self.side, self.major) == (o.clear, o.grid, o.axes, o.side, o.major)
            && (self.stripes, self.sides, self.tones, self.cavity) == (o.stripes, o.sides, o.tones, o.cavity)
            && (self.shine, self.wires, self.peaking) == (o.shine, o.wires, o.peaking)
            && self.masked == o.masked
    }
}

/// `Told` in shaders/solid.slang.
#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Told {
    subject: u64,
    view: u64,
    seen: u64,
    begins: u64,
    from: u64,
    to: u64,
    size: [u32; 2],
    shift: [f32; 2],
    rows: u32,
    again: u32,
    look: u64,
    faces: u64,
    low: [u32; 2],
    high: [u32; 2],
    most: u32,
    _rest: u32,
}

/// `Look` in shaders/studio.slang.
#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct LookOnCard {
    right: [f32; 3],
    aspect: f32,
    up: [f32; 3],
    spread: f32,
    back: [f32; 3],
    flat: u32,
    size: [f32; 2],
    before: f32,
    grid: u32,
    ground: [f32; 3],
    major: f32,
    shift: [f32; 2],
    share: f32,
    hover_share: f32,
    seen: u64,
    behind: u64,
    tints: u64,
    tints_many: u32,
    hover: u32,
    clear: f32,
    color: u32,
    mean: u32,
    into: u32,
    light: u32,
    light_size: [u32; 2],
    tones_many: u32,
    cavity: u32,
    ridge: f32,
    valley: f32,
    reach: f32,
    lamps_right: [f32; 3],
    shine: u32,
    lamps_up: [f32; 3],
    flip: f32,
    lamps_back: [f32; 3],
    ball_side: u32,
    ball: u64,
    shapes: u64,
    faces: u64,
    wires: f32,
    wires_wide: u32,
    deep: u64,
    focus: f32,
    blurs: f32,
    lean: [f32; 2],
    masked: MaskedOnCard,
}

/// A subject where a pane can see it.
pub(crate) struct Placed {
    pub of: Arc<Subject>,
    pub there: SubjectThere,
}

/// What a pane's pixels are of.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Saw {
    pub view: View,
    /// As [`Aim::shift`].
    pub shift: [f32; 2],
}

/// What is held for one view, from one picture of a [`crate::Tracer`] to its next.
pub struct Pane {
    card: Arc<Card>,
    size: [u32; 2],
    seen: Buffer,
    /// What of the things in [`Looks::marked`] each pixel would see.
    behind: Option<Buffer>,
    pub(crate) there: Option<Arc<Placed>>,
    /// See [`Looks::marked`].
    pub(crate) marked: Option<Placed>,
    /// All there is is marked, so what one sees of that is what one sees.
    pub(crate) all_marked: bool,
    /// See [`Looks::tints`].
    tints: Option<(Arc<[u32]>, Buffer)>,
    ball: Option<(&'static MatCap, Buffer)>,
    masked: MaskedThere,
    /// For [`Looks::wires`], which triangle each pixel sees.
    faces: Option<Buffer>,
    /// For [`Cavity::reach`], how much lies higher and lower around each pixel.
    deep: Option<Buffer>,
    begins: Buffer,
    color: Image,
    /// The light of all pictures of a view at rest together, each taken a part of a pixel beside the others.
    mean: Option<Image>,
    /// Rows that fit the time of one work, as the last pictures had it.
    rows: Cell<u32>,
    /// What every pixel sees, and what of the marked things: how many of them the last work had that asked for it, 0 when nothing was asked.
    last: [Cell<u32>; 2],
    /// Of both. None: some pixels are of something else than the others.
    saw: [Cell<Option<Saw>>; 2],
    /// A picture had rays left that took longer than what goes to the card at once: see [`Aim::hopes`].
    long: Cell<bool>,
    /// How many pictures that are, 0 for one that stands for itself, and how many of them have the line around what a click would pick now.
    many: u32,
    hovered: u32,
}

impl Pane {
    pub fn new(card: &Arc<Card>, size: [u32; 2]) -> Result<Pane> {
        let [w, h] = size;
        ensure!(
            size.iter().all(|s| (1..=1 << 16).contains(s)),
            "a picture of {w} x {h} can't be made"
        );
        let many = |w: u32, h: u32, each: u64| u64::from(w) * u64::from(h) * each;
        Ok(Pane {
            card: card.clone(),
            size,
            seen: Buffer::new(card, many(w, h, size_of::<Seen>() as u64), Memory::Card)?,
            behind: None,
            there: None,
            marked: None,
            all_marked: false,
            tints: None,
            ball: None,
            masked: MaskedThere::default(),
            faces: None,
            deep: None,
            begins: Buffer::new(card, many(w.div_ceil(SIDE), h.div_ceil(SIDE), 4), Memory::Card)?,
            color: Image::new(card, size, Format::Color)?,
            mean: None,
            rows: Cell::new(ROWS),
            last: [Cell::new(0), Cell::new(0)],
            saw: [Cell::new(None), Cell::new(None)],
            long: Cell::new(false),
            many: 0,
            hovered: 0,
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Fits the rows of a work to what the part of this name took, times `more`.
    fn learns(&self, times: &[(&'static str, f32)], name: &str, more: f32, aim: &Aim) {
        if let Some(took) = took(times, name) {
            self.learns_from(took * more, aim);
        }
    }

    fn learns_from(&self, took: f32, aim: &Aim) {
        let rows = self.rows.get();
        let fits = match took {
            t if t < aim.work / 3.0 => rows * 2,
            t if t > aim.work => rows / 2,
            _ => rows,
        };
        let most = self.size[1].max(ROWS);
        self.rows.set(fits.clamp(SIDE, most).next_multiple_of(SIDE));
    }

    /// Whether all rays of a picture are likely to come to their end in what goes to the card at once.
    pub(crate) fn is_quick(&self) -> bool {
        !self.long.get()
    }

    /// Nothing is asked yet for its next picture.
    pub(crate) fn begins(&self) {
        self.last.iter().for_each(|last| last.set(0));
    }

    /// From here on it is found out anew.
    pub(crate) fn asks_again(&self) {
        self.long.set(false);
    }

    /// What all its pixels are of, and those of the marked things.
    pub(crate) fn saw(&self) -> [Option<Saw>; 2] {
        self.saw.each_ref().map(Cell::get)
    }

    /// How many pictures it is the mean of.
    pub fn many(&self) -> u32 {
        self.many
    }

    pub fn bytes(&self) -> u64 {
        let behind = self.behind.as_ref().map_or(0, Buffer::bytes);
        let mean = self.mean.as_ref().map_or(0, Image::bytes);
        let tints = self.tints.as_ref().map_or(0, |t| t.1.bytes());
        let ball = self.ball.as_ref().map_or(0, |b| b.1.bytes());
        let ball = ball
            + [&self.faces, &self.deep]
                .into_iter()
                .flatten()
                .map(Buffer::bytes)
                .sum::<u64>();
        self.masked.bytes()
            + self.seen.bytes()
            + behind
            + self.begins.bytes()
            + self.color.bytes()
            + mean
            + tints
            + ball
    }

    /// Before it sees: whether its picture will have [`Looks::wires`].
    pub(crate) fn has_wires(&mut self, on: bool) -> Result<()> {
        if on && self.faces.is_none() {
            let [w, h] = self.size.map(u64::from);
            self.faces = Some(Buffer::new(&self.card, w * h * 8, Memory::Card)?);
        }
        if !on {
            self.faces = None;
        }
        Ok(())
    }

    /// What it saw last, row by row. Waits for the card.
    pub(crate) fn read(&self, card: &Arc<Card>, turns: &mut Turns, load: &mut Load) -> Result<Vec<Seen>> {
        let to = Buffer::new(card, self.seen.bytes(), Memory::Read)?;
        let mut work = begun_beside(turns, load)?;
        work.copy(&self.seen, 0, &to, 0, self.seen.bytes());
        work.send()?;
        turns.finish()?;
        Ok(to.read())
    }
}

/// How far beside the first one a picture is taken, in pixels: spread evenly over a pixel, however many there are.
pub(crate) fn shift(picture: u32) -> [f32; 2] {
    [0.754_877_7, 0.569_840_3].map(|step| (0.5 + picture as f32 * step).fract() - 0.5)
}

/// Where a picture is taken from, and how.
#[derive(Clone, Copy)]
pub(crate) struct Aim<'a> {
    pub view: &'a View,
    /// In pixels beside the middle of each.
    pub shift: [f32; 2],
    pub wires: Wires,
    /// See [`crate::Limits`].
    pub work: f32,
    /// Nobody waits for the card to hear whether rays are left that have to go on: [`Solid::came`] says so when all is done. Waiting costs
    /// a card that saves power more than the rays do.
    pub hopes: bool,
    /// Only these pixels, and the others keep what they saw.
    pub only: Option<OldPixels>,
}

/// What a pane gets of a view.
enum Way<'a> {
    /// What every pixel sees.
    Seen,
    /// The same of what is marked.
    Behind,
    /// The colors of all that one looks through.
    Through(&'a LookOnCard),
}

/// What the card's times for the first two are kept under.
const SEES: [&str; 2] = ["see", "see marked"];

impl Way<'_> {
    fn number(&self) -> usize {
        usize::from(matches!(self, Way::Behind))
    }
}

/// The program in there, made when it is wanted for the first time.
fn one_of<'a>(there: &'a OnceLock<Compute>, card: &Arc<Card>, code: Code, name: &'static str) -> Result<&'a Compute> {
    if let Some(made) = there.get() {
        return Ok(made);
    }
    let made = Compute::new(card, code, name)?;
    Ok(there.get_or_init(|| made))
}

fn on_card(turns: &mut Turns, load: &mut Load, all: &[u32]) -> Result<Buffer> {
    let mut work = begun_beside(turns, load)?;
    let fresh = Buffer::of(work.card(), all)?;
    let kept = Buffer::new(work.card(), fresh.bytes(), Memory::Card)?;
    work.copy(&fresh, 0, &kept, 0, fresh.bytes());
    work.keep()?;
    Ok(kept)
}

/// As shaders/strands.slang has it.
const NEVER_THIN: u32 = 4;

fn code(has: Has) -> Code {
    match (has.turned, has.hair, has.pieces) {
        (true, true, _) => orrastra_gpu::code!("solid_hair_pieces_turned"),
        (true, _, true) => orrastra_gpu::code!("solid_pieces_turned"),
        (true, _, _) => orrastra_gpu::code!("solid_turned"),
        (_, true, _) => orrastra_gpu::code!("solid_hair_pieces"),
        _ if has.bevels => orrastra_gpu::code!("solid_bevels"),
        (_, _, true) => orrastra_gpu::code!("solid_pieces"),
        _ => orrastra_gpu::code!("solid"),
    }
}

fn rays(own_walk: bool, has: Has) -> [(Code, &'static str); 3] {
    let code = code(has);
    let see = if own_walk { "see_own" } else { "see" };
    [(code, "blocks_begin"), (code, see), (code, "go_on")]
}

/// What a tool or a look will want that no picture wanted yet, the likeliest first.
pub(crate) fn later(own_walk: bool) -> Vec<(Code, &'static str)> {
    let pieces = Has {
        pieces: true,
        ..Has::default()
    };
    let bevels = Has { bevels: true, ..pieces };
    let mut all = vec![(code(Has::default()), "through")];
    all.extend(crate::recipes::programs(true));
    all.extend(rays(own_walk, bevels));
    all.extend(rays(own_walk, pieces)); // the first stroke of sculpting
    all.push((code(pieces), "through"));
    all.push((orrastra_gpu::code!("look"), "deepen"));
    all.push((orrastra_gpu::code!("look"), "cavity"));
    all.push((orrastra_gpu::code!("wires_turned"), "wires"));
    all
}

pub(crate) struct Solid {
    own_walk: bool,
    /// What begins with blocks, what asks for all pixels, and what goes on with the slow ones.
    follow: Each<[Compute; 3]>,
    /// Made when one looks through something for the first time.
    through: Each<Compute>,
    paint: Compute,
    /// Made when someone wants it for the first time.
    deepen: OnceLock<Compute>,
    cavity: OnceLock<Compute>,
    wires: OnceLock<Compute>,
    finish: Compute,
    /// Rays that go on, from one to the other and back.
    left: [Buffer; 2],
    empty: Buffer,
    counts: Buffer,
}

impl Solid {
    /// `own_walk`: see [`crate::Limits`].
    pub fn new(card: &Arc<Card>, own_walk: bool) -> Result<Solid> {
        let look = orrastra_gpu::code!("look");
        let [begin, see, go_on] = rays(own_walk, Has::default());
        let all = [begin, see, go_on, (look, "paint"), (look, "finish")];
        let [begin, see, go_on, paint, finish] = side_by_side(card, all)?;
        let list = || Buffer::new(card, HEAD + LEFTS * LEFT, Memory::Card);
        Ok(Solid {
            own_walk,
            follow: Each::new([begin, see, go_on]),
            through: Each::default(),
            paint,
            deepen: OnceLock::new(),
            cavity: OnceLock::new(),
            wires: OnceLock::new(),
            finish,
            left: [list()?, list()?],
            empty: Buffer::of(card, &[0u32, 1, 1, 0])?,
            counts: Buffer::new(card, 4 * HEAD, Memory::Read)?,
        })
    }

    pub fn bytes(&self) -> u64 {
        self.left.iter().map(Buffer::bytes).sum::<u64>()
    }

    /// Works out what every pixel sees, and waits for the card.
    pub fn see(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        subject: &SubjectThere,
        aim: &Aim,
        pane: &Pane,
    ) -> Result<()> {
        self.follow(turns, load, subject, aim, pane, Way::Seen)
    }

    /// Waits for what was asked for with [`Aim::hopes`]. Gives whether every pixel has come to its end: else it is to be asked once more,
    /// without.
    pub fn came(&self, turns: &mut Turns, aim: &Aim, pane: &Pane) -> Result<bool> {
        turns.finish()?;
        let counts = self.counts.read::<u32>();
        let asked = |way: &usize| pane.last[*way].get() > 0;
        if !(0..2).any(|way| asked(&way)) {
            return Ok(true);
        }
        let is_over = |way: usize| counts[8 * way + 3] == 0 && u64::from(counts[8 * way + 7]) <= LEFTS;
        let over = (0..2).filter(asked).all(is_over);
        pane.long.set(!over);
        if over && aim.only.is_none() {
            // the longer of both says how many rows fit
            let times = turns.times()?;
            let took =
                |way: usize| Some(took(&times, SEES[way])? * pane.rows.get() as f32 / pane.last[way].get() as f32);
            if let Some(took) = (0..2).filter(asked).filter_map(took).reduce(f32::max) {
                pane.learns_from(took, aim);
            }
        }
        Ok(over)
    }

    /// The same as [`Solid::see`] with what is marked alone.
    pub fn see_behind(&self, turns: &mut Turns, load: &mut Load, aim: &Aim, pane: &mut Pane) -> Result<()> {
        let Some(marked) = &pane.marked else { return Ok(()) };
        if pane.behind.is_none() {
            pane.behind = Some(Buffer::new(&pane.card, pane.seen.bytes(), Memory::Card)?);
        }
        self.follow(turns, load, &marked.there, aim, pane, Way::Behind)
    }

    fn follow(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        subject: &SubjectThere,
        aim: &Aim,
        pane: &Pane,
        way: Way,
    ) -> Result<()> {
        let [low, high] = aim.only.unwrap_or([[0; 2], pane.size]);
        if !matches!(way, Way::Through(_)) {
            pane.last[way.number()].set(0);
            pane.saw[way.number()].set(None);
        }
        let view = aim.view.on_card(subject.middle, pane.size);
        let shapes = ShapesOnCard {
            eye: view.at,
            wire_wide: aim.wires.wide,
            wire_grows: aim.wires.grows,
            // one ray a pixel would only meet a thin one here and there, so each is as thick as a line
            strands: subject.told.shapes.strands | NEVER_THIN,
            ..subject.told.shapes
        };
        let on_card = SubjectOnCard { shapes, ..subject.told };
        let seen = match way {
            Way::Behind => pane.behind.as_ref().expect("made before"),
            _ => &pane.seen,
        };
        let told = Told {
            seen: seen.address(),
            begins: pane.begins.address(),
            size: pane.size,
            shift: aim.shift,
            faces: match way {
                Way::Seen => pane.faces.as_ref().map_or(0, Buffer::address),
                _ => 0,
            },
            low,
            high,
            ..Told::default()
        };
        // only what `code` goes by: with glass or what moves named too, one program stood for shapes that it doesn't know
        let Has {
            pieces, hair, turned, ..
        } = subject.has;
        let has = Has {
            pieces,
            bevels: subject.only_bevels && !turned && !hair,
            hair,
            turned,
            ..Has::default()
        };
        let programs = self
            .follow
            .get(has, || side_by_side(&pane.card, rays(self.own_walk, has)))?;
        let (name, program) = match way {
            Way::Through(_) => {
                let make = || Compute::new(&pane.card, code(has), "through");
                ("through", self.through.get(has, make)?)
            }
            _ => (SEES[way.number()], &programs[1]),
        };
        let mut again = false;
        let any = low[0] < high[0] && low[1] < high[1];
        while any
            && self.round(
                turns,
                load,
                (on_card, view),
                aim,
                pane,
                &way,
                (name, program),
                programs,
                told,
                again,
            )?
        {
            again = true;
        }
        if !matches!(way, Way::Through(_)) {
            let saw = Saw {
                view: *aim.view,
                shift: aim.shift,
            };
            pane.saw[way.number()].set(Some(saw));
        }
        Ok(())
    }

    /// Asks for all pixels, or `again` for those that the list of rays that go on had no room for. Gives whether there still are some.
    #[allow(clippy::too_many_arguments)]
    fn round(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        (on_card, view): (SubjectOnCard, ViewOnCard),
        aim: &Aim,
        pane: &Pane,
        way: &Way,
        (name, program): (&'static str, &Compute),
        [begin, _, go_on]: &[Compute; 3],
        told: Told,
        again: bool,
    ) -> Result<bool> {
        let ([_, top], [_, h]) = (told.low, told.high);
        let w = told.high[0] - told.low[0];
        // in strips, as nobody knows how long this takes: it is another shape or view than the last time
        let (mut strips, mut from, mut last) = (0, top, 0);
        while from < h {
            let mut work = begun_beside(turns, load)?;
            // before that the times are of something else
            if strips >= 2 && aim.only.is_none() {
                pane.learns(work.times(), name, 1.0, aim);
            }
            let rows = pane.rows.get();
            let told = Told {
                subject: work.put(&[on_card])?,
                view: work.put(&[view])?,
                to: self.left[0].address(),
                rows: from,
                again: again.into(),
                look: match way {
                    Way::Through(look) => work.put(&[**look])?,
                    _ => 0,
                },
                ..told
            };
            work.part(name);
            if from == top && !matches!(way, Way::Through(_)) {
                work.copy(&self.empty, 0, &self.left[0], 0, HEAD);
            }
            if from == top && !again && !matches!(way, Way::Through(_)) {
                let blocks = [0, 1].map(|k| (told.high[k].div_ceil(SIDE) - told.low[k] / SIDE).div_ceil(8));
                work.compute(begin, &told, [blocks[0], blocks[1], 1]);
            }
            last = rows.min(h - from);
            work.compute(program, &told, [w.div_ceil(8), last.div_ceil(8), 1]);
            (strips, from) = (strips + 1, from + rows);
            if from < h || matches!(way, Way::Through(_)) {
                work.send()?;
            } else {
                work.keep()?; // the rays that go on go with it
            }
        }
        if matches!(way, Way::Through(_)) {
            return Ok(false);
        }
        let counts = 2 * HEAD * way.number() as u64;
        pane.last[way.number()].set(last);
        let (mut now, mut first) = (0, true);
        loop {
            let mut work = begun_beside(turns, load)?;
            let told = Told {
                subject: work.put(&[on_card])?,
                view: work.put(&[view])?,
                ..told
            };
            work.part("go on");
            if first {
                work.copy(&self.left[0], 0, &self.counts, counts + HEAD, HEAD); // also those there was no room for
            }
            first = false;
            for most in ROUNDS {
                let [from, to] = [&self.left[now], &self.left[1 - now]];
                work.copy(&self.empty, 0, to, 0, HEAD);
                let told = Told {
                    from: from.address(),
                    to: to.address(),
                    most,
                    ..told
                };
                work.compute_by(go_on, &told, from, 0);
                now = 1 - now;
            }
            work.copy(&self.left[now], 0, &self.counts, counts, HEAD);
            if aim.hopes {
                work.keep()?;
                return Ok(false);
            }
            work.send()?;
            turns.finish()?;
            if last > 0 && aim.only.is_none() {
                pane.learns(&turns.times()?, name, pane.rows.get() as f32 / last as f32, aim);
                last = 0;
            }
            let counts = &self.counts.read::<u32>()[counts as usize / 4..];
            if counts[3] == 0 {
                let no_room = u64::from(counts[7]) > LEFTS;
                pane.long.set(pane.long.get() || no_room);
                return Ok(no_room);
            }
            pane.long.set(true);
        }
    }

    /// Makes the picture of a plain view from what its pixels see: one that stands for itself, or the one with this number, from 0 on, of
    /// those whose mean is shown. What one looks through is asked once more.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        aim: &Aim,
        looks: &Looks,
        pane: &mut Pane,
        number: Option<u32>,
        into: &Image,
    ) -> Result<()> {
        pane.many = number.map_or(0, |n| n + 1);
        pane.hovered = if pane.many > 1 { pane.hovered + 1 } else { 1 };
        if pane.many > 0 && pane.mean.is_none() {
            pane.mean = Some(Image::new(&pane.card, pane.size, Format::Light)?);
        }
        let cavity = looks.cavity.filter(|_| looks.clear.is_none());
        let wide = cavity.filter(|c| c.reach.is_some());
        if wide.is_some() != pane.deep.is_some() {
            let many = pane.size.map(u64::from).iter().product::<u64>();
            let deep = wide.map(|_| Buffer::new(&pane.card, many * 8, Memory::Card));
            pane.deep = deep.transpose()?;
        }
        let deepen = wide.map(|_| one_of(&self.deepen, &pane.card, orrastra_gpu::code!("look"), "deepen"));
        let deepen = deepen.transpose()?;
        let masked = looks.masked.as_ref().map(|(masked, ..)| masked);
        if masked.is_some() || pane.masked.bytes() > 0 {
            let mut work = begun_beside(turns, load)?;
            pane.masked.ready(&mut work, masked)?;
            work.keep()?;
        }
        let mut look = self.look(turns, load, aim, looks, pane)?;
        if let Some((masked, id, place)) = &looks.masked {
            look.masked = pane.masked.told(Some(masked), *id, place, aim.view.at);
        }
        let cavity = cavity.map(|_| one_of(&self.cavity, &pane.card, orrastra_gpu::code!("look"), "cavity"));
        let wires = looks.wires.filter(|_| pane.faces.is_some());
        let wires = wires.map(|_| one_of(&self.wires, &pane.card, orrastra_gpu::code!("wires_turned"), "wires"));
        let (cavity, wires) = (cavity.transpose()?, wires.transpose()?);
        if looks.clear.is_some() {
            let there = pane.there.as_ref().context("nothing was seen yet")?;
            self.follow(turns, load, &there.there, aim, pane, Way::Through(&look))?;
        }
        let mut work = begun_beside(turns, load)?;
        if let Some(there) = pane.there.as_ref().filter(|_| wires.is_some()) {
            look.shapes = work.put(&[there.there.told.shapes])?;
        }
        let told = work.put(&[look])?;
        let [w, h] = pane.size.map(|s| s.div_ceil(8));
        work.part("look");
        if looks.clear.is_none() {
            work.compute(&self.paint, &[told], [w, h, 1]);
        }
        if let Some(deepen) = deepen {
            work.compute(deepen, &[told], [w, h, 1]);
        }
        if let Some(cavity) = cavity {
            work.compute(cavity, &[told], [w, h, 1]);
        }
        if let Some(wires) = wires {
            work.compute(wires, &[told], [w, h, 1]);
        }
        self.end(&mut work, look, pane, into)?;
        work.send()
    }

    /// Only the line around what a click would pick is another one than in the last picture.
    pub fn hover(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        aim: &Aim,
        looks: &Looks,
        pane: &mut Pane,
        into: &Image,
    ) -> Result<()> {
        pane.hovered = 1;
        let mut look = self.look(turns, load, aim, looks, pane)?;
        if pane.many > 0 {
            (look.share, look.hover_share) = (0.0, 1.0);
        }
        let mut work = begun_beside(turns, load)?;
        self.end(&mut work, look, pane, into)?;
        work.send()
    }

    /// Puts this picture where something is seen, with the lines around things.
    #[allow(clippy::too_many_arguments)]
    pub fn lit(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        aim: &Aim,
        looks: &Looks,
        pane: &mut Pane,
        light: &Image,
        into: &Image,
    ) -> Result<()> {
        (pane.many, pane.hovered) = (0, 0);
        let look = LookOnCard {
            light: light.number(),
            light_size: light.size(),
            ..self.look(turns, load, aim, looks, pane)?
        };
        let mut work = begun_beside(turns, load)?;
        let told = work.put(&[look])?;
        let [w, h] = pane.size.map(|s| s.div_ceil(8));
        work.part("look");
        work.compute(&self.paint, &[told], [w, h, 1]); // `finish` tells by its alpha what is picked
        self.end(&mut work, look, pane, into)?;
        work.send()
    }

    fn end(&self, work: &mut Work, look: LookOnCard, pane: &Pane, into: &Image) -> Result<()> {
        ensure!(into.size() == pane.size, "the image has another size than the view");
        let told = work.put(&[LookOnCard {
            into: into.number(),
            ..look
        }])?;
        let [w, h] = pane.size.map(|s| s.div_ceil(8));
        work.compute(&self.finish, &[told], [w, h, 1]);
        Ok(())
    }

    fn look(
        &self,
        turns: &mut Turns,
        load: &mut Load,
        aim: &Aim,
        looks: &Looks,
        pane: &mut Pane,
    ) -> Result<LookOnCard> {
        if pane.tints.as_ref().is_none_or(|(of, _)| !Arc::ptr_eq(of, &looks.tints)) {
            let all: &[u32] = if looks.tints.is_empty() { &[0] } else { &looks.tints };
            pane.tints = Some((looks.tints.clone(), on_card(turns, load, all)?));
        }
        if let Shine::Ball { of, .. } = looks.shine
            && pane.ball.as_ref().is_none_or(|(was, _)| !std::ptr::eq(*was, of))
        {
            pane.ball = Some((of, on_card(turns, load, &of.picture())?));
        }
        let view = aim.view;
        let [right, up, back] = view.axes.map(|a| a.map(|x| x as f32));
        let (flat, half, before) = match view.kind {
            Projection::Flat { half, before } => (true, half, before),
            Projection::Eye { half } => (false, half, 0.0),
            _ => (false, 1.0, 0.0),
        };
        let size = pane.size.map(|s| s as f32);
        let lamps = |turned: f32, stays: bool| {
            let axes = if stays {
                [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]]
            } else {
                [right, up, back]
            };
            let (sin, cos) = turned.sin_cos();
            let mixed = |a: f32, b: f32| std::array::from_fn(|k| axes[0][k] * a + axes[2][k] * b);
            [mixed(cos, -sin), axes[1], mixed(sin, cos)]
        };
        let (shine, [lamps_right, lamps_up, lamps_back], flip) = match looks.shine {
            Shine::Studio { turned, stays } => (0, lamps(turned, stays), 1.0),
            Shine::Flat => (1, lamps(0.0, false), 1.0),
            Shine::Ball { flipped, .. } => (2, lamps(0.0, false), if flipped { -1.0 } else { 1.0 }),
        };
        let mean = pane.mean.as_ref().filter(|_| pane.many > 0);
        Ok(LookOnCard {
            right,
            aspect: size[0] / size[1],
            up,
            spread: half as f32,
            back,
            flat: flat.into(),
            size,
            before: before as f32,
            grid: u32::from(looks.grid)
                | u32::from(looks.axes) << 1
                | u32::from(flat && looks.side) << 2
                | u32::from(looks.stripes) << 3
                | u32::from(looks.sides) << 4
                | u32::from(looks.tones > 0) << 5,
            ground: view.at.map(|x| -x as f32),
            major: looks.major,
            shift: aim.shift,
            share: 1.0 / pane.many.max(1) as f32,
            hover_share: 1.0 / pane.hovered.max(1) as f32,
            seen: pane.seen.address(),
            behind: match &pane.behind {
                _ if pane.all_marked => pane.seen.address(),
                Some(behind) if pane.marked.is_some() => behind.address(),
                _ => 0,
            },
            tints: pane.tints.as_ref().map_or(0, |t| t.1.address()),
            tints_many: looks.tints.len().saturating_sub(looks.tones) as u32,
            hover: looks.hover.unwrap_or(u32::MAX),
            clear: looks.clear.unwrap_or(0.0),
            color: pane.color.number(),
            mean: mean.map_or(NONE_MADE, Image::number),
            into: NONE_MADE,
            light: NONE_MADE,
            light_size: [0; 2],
            tones_many: looks.tones as u32,
            cavity: u32::from(looks.cavity.is_some_and(|c| c.fine))
                | u32::from(looks.cavity.is_some_and(|c| c.reach.is_some())) << 1,
            ridge: looks.cavity.map_or(0.0, |c| c.ridge),
            valley: looks.cavity.map_or(0.0, |c| c.valley),
            reach: looks.cavity.and_then(|c| c.reach).unwrap_or(0.0),
            lamps_right,
            shine,
            lamps_up,
            flip,
            lamps_back,
            ball_side: matcap::SIDE as u32,
            ball: pane.ball.as_ref().map_or(0, |b| b.1.address()),
            shapes: 0,
            faces: pane.faces.as_ref().map_or(0, Buffer::address),
            wires: looks.wires.unwrap_or(0.0),
            wires_wide: if pane.size[1] > 1500 { 2 } else { 1 },
            deep: pane.deep.as_ref().map_or(0, Buffer::address),
            focus: looks.peaking.map_or(0.0, |iris| iris.focus as f32),
            blurs: looks
                .peaking
                .map_or(0.0, |iris| (iris.radius / half) as f32 * size[1] / 2.0),
            lean: looks.peaking.map_or([0.0; 2], |iris| iris.lean.map(|x| x as f32)),
            masked: MaskedOnCard::default(),
        })
    }
}
