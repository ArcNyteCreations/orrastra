// SPDX-License-Identifier: GPL-3.0-or-later
//! From formulas, as nodes make them, to the words that the card reads (shaders/formulas.slang). `geometry::Evaluator` puts the steps in
//! order and says where each number is kept; here they only get another spelling. So the card and a formula worked out on points run
//! the same steps.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use orrastra_geometry::{Coat, Evaluator, Formula, Line, Picture, Rays, RowMath, Source, ValueKind, What};

use super::{LOOK_SLOTS, Packed, Relief, Slot};

/// Numbers in the making at once, with those of the look.
const REGISTERS: usize = 256;
/// Constants that a place can name.
const CONSTANTS_MOST: usize = 0x8000;
pub(crate) const WORDS_MOST: usize = 1 << 15;
/// What one place may cost, in the measure of shaders/cost.slang: a work can't stop inside a material.
pub(crate) const COST_MOST: u64 = 1 << 15;

/// Operations, one entry a line, the same as in shaders/formulas.slang.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Does {
    Set = 0,
    Known = 1,
    Relief = 2,
    One = 3,
    Two = 4,
    Compare = 5,
    Choose = 6,
    Random = 7,
    White = 8,
    Noise = 9,
    Voronoi = 10,
    Gabor = 11,
    Brick = 12,
    Radial = 13,
    Bits = 14,
    Heat = 15,
    Table = 16,
    Picture = 17,
    Tiles = 18,
    Rays = 19,
    Grain = 20,
    Spots = 21,
    Drips = 22,
    Coat = 23,
}

/// What a formula can read where a ray meets a surface: attributes by these names. Which number of `known` in shaders/values.slang each
/// begins at, in fours, and how many it has.
pub const KNOWN: [(&str, u32, ValueKind); 41] = [
    // in the world, in meters
    ("P", 0, ValueKind::Vector),
    // off the surface, on the side of the eye
    ("N", 4, ValueKind::Vector),
    ("sh_ng", 4, ValueKind::Vector),
    // back to where the ray came from
    ("sh_view", 8, ValueKind::Vector),
    // along the axes of the form that is hit, in meters
    ("sh_own", 12, ValueKind::Vector),
    ("sh_dist", 16, ValueKind::Number),
    // how much of the surface the ray sees as one, in meters
    ("sh_step", 17, ValueKind::Number),
    ("sh_back", 18, ValueKind::Yes),
    ("sh_camera", 20, ValueKind::Yes),
    ("sh_shadow", 21, ValueKind::Yes),
    ("sh_diffuse", 22, ValueKind::Yes),
    ("sh_glossy", 24, ValueKind::Yes),
    ("sh_sharp", 25, ValueKind::Yes),
    ("sh_transmission", 26, ValueKind::Yes),
    ("sh_depth", 28, ValueKind::Whole),
    ("sh_passed", 29, ValueKind::Whole),
    ("sh_diffuse_depth", 30, ValueKind::Whole),
    ("sh_glossy_depth", 32, ValueKind::Whole),
    ("sh_transmission_depth", 33, ValueKind::Whole),
    // the place in the object's own space
    ("obj_own", 36, ValueKind::Vector),
    ("obj_place", 40, ValueKind::Vector),
    ("obj_low", 44, ValueKind::Vector),
    ("obj_size", 48, ValueKind::Vector),
    ("obj_color", 52, ValueKind::Color),
    ("obj_alpha", 56, ValueKind::Number),
    ("obj_index", 57, ValueKind::Number),
    ("obj_random", 58, ValueKind::Number),
    // rows from the world to the object's own space, and back
    ("obj_x", 60, ValueKind::Vector),
    ("obj_y", 64, ValueKind::Vector),
    ("obj_z", 68, ValueKind::Vector),
    ("obj_back_x", 72, ValueKind::Vector),
    ("obj_back_y", 76, ValueKind::Vector),
    ("obj_back_z", 80, ValueKind::Vector),
    ("cam_right", 84, ValueKind::Vector),
    ("cam_up", 88, ValueKind::Vector),
    ("cam_forward", 92, ValueKind::Vector),
    // the place as the camera has it, right, up and forward; and on the picture, 0 to 1
    ("cam_own", 96, ValueKind::Vector),
    // the first lamp: the way to it, its light and whether it is a sun
    ("lamp0_place", 104, ValueKind::Vector),
    ("lamp0_colour", 108, ValueKind::Color),
    ("lamp0_sun", 112, ValueKind::Number),
    (UNDER, 116, ValueKind::Number),
];
/// How deep the place lies, in meters, under the surface as it was before anything was cut out of its layers. 0 where nothing was: see
/// [`orrastra_field::Written::uncut`]. Light on its way to a lamp isn't told.
pub const UNDER: &str = "sh_under";
/// What a form says at its corners itself, three numbers each: see [`super::Material::reads_columns`].
const COLUMNS: u32 = 128;
pub(crate) const COLUMNS_MOST: usize = 16;

/// The name that such a one has in formulas.
pub(crate) fn column(i: usize, is_way: bool) -> String {
    let i = if is_way { i + COLUMNS_MOST } else { i };
    format!("{COLUMN}{i}")
}

const COLUMN: &str = "sh_column_";

/// Where the first number lies of what every surface has, or of a column.
fn place_of(name: &str) -> Option<u32> {
    let column = || name.strip_prefix(COLUMN)?.parse::<u32>().ok();
    known(name).map(|k| k.1).or_else(|| Some(COLUMNS + 4 * column()?))
}

/// Two numbers and a 0.
const WINDOW: (&str, u32, ValueKind) = ("cam_window", 100, ValueKind::Vector);

fn known(name: &str) -> Option<&'static (&'static str, u32, ValueKind)> {
    KNOWN.iter().chain([&WINDOW]).find(|k| k.0 == name)
}

/// Numbers of a material that formulas give, ready for the card.
#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    pub words: Vec<u32>,
    /// Which of them say where a table begins, for now counted from the first table.
    pub tables: Vec<usize>,
    pub cost: u64,
    /// Whether any of them sends rays.
    pub sends: bool,
    /// Whether any asks for [`UNDER`].
    pub under: bool,
}

/// What the formulas of one material share.
#[derive(Clone, Default)]
pub(crate) struct Constants {
    /// The look's numbers, then those that formulas name.
    pub values: Vec<f32>,
    known: HashMap<u32, usize>,
    /// Numbers of tables, which lie behind the others.
    pub tables: Vec<f32>,
    /// Where each table lies, by where it is in memory.
    placed: HashMap<usize, u32>,
    pub beside: Vec<Beside>,
}

/// What formulas read that lies on the card beside the material, once for all materials that share it.
#[derive(Clone, Debug)]
pub(crate) enum Beside {
    Picture(Arc<Picture>),
    Coat(Arc<Coat>),
}

impl Beside {
    /// Tells it from the others.
    pub fn key(&self) -> usize {
        match self {
            Beside::Picture(one) => Arc::as_ptr(one) as usize,
            Beside::Coat(one) => Arc::as_ptr(one) as usize,
        }
    }
}

/// The attributes a material's formulas can read, in place of what `formulas` say, whatever size they ask for.
fn given() -> &'static HashMap<Arc<str>, Formula> {
    static GIVEN: LazyLock<HashMap<Arc<str>, Formula>> = LazyLock::new(|| {
        let read = |name: &str, kind| Formula::attribute(name, kind, [0.0; 3]);
        let own = KNOWN.iter().chain([&WINDOW]).map(|k| (k.0.into(), read(k.0, k.2)));
        // what other nodes call them
        let more = [
            ("random", read("obj_random", ValueKind::Number)),
            ("index", read("obj_index", ValueKind::Number)),
        ];
        own.chain(more.map(|(name, f)| (name.into(), f))).collect()
    });
    &GIVEN
}

/// Whether every surface has it, or it says something of its own here that isn't there yet.
pub(crate) fn is_known(name: &str) -> bool {
    given().contains_key(name) || name.starts_with("sh_")
}

/// Of these, with everything that isn't known at a surface as its formula says for that.
pub(crate) fn at_a_surface(all: &[Formula]) -> Evaluator {
    Evaluator::new(&Formula::filled(all, given()), |name| place_of(name).is_some())
}

/// What a step may cost, given the numbers it gets where they are the same everywhere.
/// What looking for a shape's depth costs beside a step of a formula.
const DEPTH_COSTS: u64 = 64;

fn cost(how: &RowMath, from: &[Source]) -> u64 {
    let number = |k: usize, most: f32| match from[k] {
        Source::Number(bits) => f32::from_bits(bits).clamp(0.0, most),
        Source::Made(_) => most,
    };
    let layers = |k: usize| number(k, 15.0).ceil() as u64 + 1;
    let cells = |wide: u64, of: usize| wide.pow(of as u32);
    match how {
        RowMath::Noise(..) => ((layers(0) + 1) << (from.len() - 7)) + 16,
        RowMath::NoiseColor(..) => 3 * ((layers(0) + 1) << (from.len() - 7)) + 48,
        RowMath::Voronoi(feature, ..) => {
            let soft = *feature == orrastra_geometry::Feature::SmoothF1;
            layers(1) * cells(if soft { 5 } else { 3 }, from.len() - 7)
        }
        RowMath::VoronoiEdge(_) => 2 * layers(0) * cells(3, from.len() - 4),
        RowMath::VoronoiRadius => 2 * cells(3, from.len() - 1),
        RowMath::Grain(_) => 8,
        RowMath::Spots(..) | RowMath::Drips(..) => cells(3, 3),
        RowMath::Coat(..) => 8,
        RowMath::Gabor => 8 * cells(3, from.len() - 6),
        RowMath::Tiles(tiles, ..) => 1 + tiles.held().all().len() as u64 / 4,
        // what each looks into, beside the shapes themselves
        RowMath::Rays(Rays::Open { rays, .. }) => 100 * u64::from(*rays),
        RowMath::Rays(Rays::Rounded { rays }) => 200 * u64::from(*rays),
        RowMath::Rays(Rays::Line { .. }) => 1600,
        RowMath::Rays(_) => 100,
        _ => 1,
    }
}

impl Constants {
    pub fn new(look: Vec<f32>) -> Constants {
        debug_assert_eq!(look.len(), LOOK_SLOTS);
        Constants {
            values: look,
            ..Default::default()
        }
    }

    /// Which place this number has.
    fn constant(&mut self, bits: u32) -> Option<u32> {
        let at = *self.known.entry(bits).or_insert_with(|| {
            self.values.push(f32::from_bits(bits));
            self.values.len() - 1
        });
        (at < CONSTANTS_MOST).then_some(at as u32 | 0x8000)
    }

    /// Where a table lies, counted from the first one.
    fn table(&mut self, all: &[f32]) -> u32 {
        *self.placed.entry(all.as_ptr() as usize).or_insert_with(|| {
            self.tables.extend_from_slice(all);
            (self.tables.len() - all.len()) as u32
        })
    }

    fn beside(&mut self, one: Beside) -> u32 {
        let at = self.beside.iter().position(|b| b.key() == one.key());
        at.unwrap_or_else(|| {
            self.beside.push(one);
            self.beside.len() - 1
        }) as u32
    }
}

impl Constants {
    /// Everything of one material, once its formulas are written.
    pub fn packed(mut self, all: Words, open: Words, flags: u32, parts: Vec<Packed>, cost: u64) -> Packed {
        let tables = self.values.len();
        let sends = all.sends || parts.iter().any(|p| p.sends);
        let under = all.under || parts.iter().any(|p| p.under);
        self.values.append(&mut self.tables);
        Packed {
            values: self.values,
            words: all.placed(tables),
            open: open.placed(tables),
            beside: self.beside,
            flags,
            parts,
            cost,
            group: 0,
            sends,
            under,
        }
    }
}

struct Writer<'a> {
    constants: &'a mut Constants,
    made: Words,
}

impl Writer<'_> {
    fn place(&mut self, from: Source) -> Result<u32, String> {
        match from {
            Source::Number(bits) => self.constants.constant(bits).ok_or_else(too_big),
            Source::Made(at) => Ok((LOOK_SLOTS + at) as u32),
        }
    }

    fn step(&mut self, does: Does, kind: u32, to: &[usize], from: &[Source], more: &[u32]) -> Result<(), String> {
        let head = does as u32 | kind << 8 | (to.len() as u32) << 24 | (from.len() as u32) << 27;
        self.made.words.push(head);
        let mut places: Vec<u32> = to.iter().map(|at| (LOOK_SLOTS + at) as u32).collect();
        for from in from {
            places.push(self.place(*from)?);
        }
        let two = |two: &[u32]| two[0] | two.get(1).copied().unwrap_or(0) << 16;
        self.made.words.extend(places.chunks(2).map(two));
        self.made.words.extend_from_slice(more);
        self.made.cost += 1;
        Ok(())
    }

    fn table(&mut self, does: Does, all: &[f32], many: usize, to: &[usize], from: &[Source]) -> Result<(), String> {
        let at = self.constants.table(all);
        self.step(does, 0, to, from, &[at, many as u32])?;
        self.made.tables.push(self.made.words.len() - 2);
        Ok(())
    }

    fn line(&mut self, all: &Evaluator, line: &Line) -> Result<(), String> {
        let (to, from) = (&line.to[..], &line.from[..]);
        let number = |x: f32| [Source::Number(x.to_bits())];
        match &line.what {
            What::Read { which, k, .. } => {
                let name = all.attribute(*which);
                let known = name.and_then(place_of).ok_or_else(whole_shape)?;
                if name == Some(UNDER) {
                    self.made.under = true;
                    self.made.cost += DEPTH_COSTS;
                }
                self.step(Does::Known, known + *k as u32, to, &[], &[])
            }
            // there is only this one place
            What::Place | What::Random => self.step(Does::One, 1, to, &number(0.0), &[]),
            What::Count => self.step(Does::One, 1, to, &number(1.0), &[]),
            What::One(how) => self.step(Does::One, *how as u32, to, from, &[]),
            What::Two(how) => self.step(Does::Two, *how as u32, to, from, &[]),
            What::Compare(how) => self.step(Does::Compare, *how as u32, to, from, &[]),
            What::Choose => self.step(Does::Choose, 0, to, from, &[]),
            What::Row(how) => {
                self.made.cost += cost(how, from);
                self.made.sends |= matches!(how, RowMath::Rays(_));
                self.row(how, to, from)
            }
        }
    }

    fn row(&mut self, how: &RowMath, to: &[usize], from: &[Source]) -> Result<(), String> {
        use orrastra_geometry::VoronoiPart;
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        let mut give = |does, kind| self.step(does, kind, to, from, &[]);
        match how {
            RowMath::Random => give(Does::Random, 0),
            RowMath::White | RowMath::WhiteColor => give(Does::White, 0),
            RowMath::Noise(kind, normalize) | RowMath::NoiseColor(kind, normalize) => {
                give(Does::Noise, *kind as u32 | flag(*normalize, 8))
            }
            RowMath::Voronoi(feature, metric, part, normalize) => {
                let part = match part {
                    VoronoiPart::Distance => 0,
                    VoronoiPart::Color => 1,
                    VoronoiPart::Place => 2,
                };
                let kind = *feature as u32 | (*metric as u32) << 3 | part << 5;
                give(Does::Voronoi, kind | flag(*normalize, 128))
            }
            RowMath::VoronoiEdge(normalize) => give(Does::Voronoi, 3 | flag(*normalize, 128)),
            RowMath::VoronoiRadius => give(Does::Voronoi, 4),
            RowMath::Gabor => give(Does::Gabor, 0),
            RowMath::Brick {
                offset_every,
                squash_every,
            } => self.step(Does::Brick, 0, to, from, &[*offset_every, *squash_every]),
            RowMath::Radial(normalize) => give(Does::Radial, u32::from(*normalize)),
            RowMath::Bits(how) => give(Does::Bits, *how as u32),
            RowMath::Heat => {
                let all = RowMath::heat_steps();
                self.table(Does::Heat, all, all.len() / 3, to, from)
            }
            RowMath::Table(all) => self.table(Does::Table, all.held(), all.held().len(), to, from),
            RowMath::Picture(picture, wrap, smooth) => {
                let which = self.constants.beside(Beside::Picture(picture.held().clone()));
                let kind = *wrap as u32 | flag(*smooth, 4);
                self.step(Does::Picture, kind, to, from, &[which])
            }
            RowMath::Coat(coat, channel) => {
                let which = self.constants.beside(Beside::Coat(coat.held().clone()));
                self.step(Does::Coat, *channel, to, from, &[which])
            }
            RowMath::Tiles(tiles, wrap, smooth) => {
                let all = tiles.held().all();
                let kind = *wrap as u32 | flag(*smooth, 4) | (all.len() as u32) << 3;
                let which = all.iter().map(|(at, p)| at | self.constants.beside(Beside::Picture(p.clone())) << 8);
                let which: Vec<u32> = which.collect();
                self.step(Does::Tiles, kind, to, from, &which)
            }
            RowMath::Rays(rays) => {
                let many = |n: u8| u32::from(n.min(127)) << 3;
                let two = |a: bool, b: bool| flag(a, 1024) | flag(b, 2048);
                give(
                    Does::Rays,
                    match *rays {
                        Rays::Open { rays, inside, own } => many(rays) | two(inside, own),
                        Rays::Rounded { rays } => 1 | many(rays),
                        Rays::Ahead { own, asks_own } => 2 | two(own, asks_own),
                        Rays::Lit { shine } => 3 | two(shine, false),
                        Rays::Line { outline, together } => 4 | many(together) | two(outline, false),
                    },
                )
            }
            RowMath::Stretch(_) | RowMath::PointRandom(_) | RowMath::PointNoise | RowMath::PointCurl => Err(
                "This material uses the noise or the matrices of points, which work on shapes only. Store what they give as an attribute, \
                 or use a Noise Texture"
                    .into(),
            ),
            RowMath::Grain(seed) => self.step(Does::Grain, 0, to, from, &[*seed]),
            RowMath::Spots(gives, seed) => self.step(Does::Spots, *gives as u32, to, from, &[*seed]),
            RowMath::Drips(from_edges, seed) => self.step(Does::Drips, u32::from(*from_edges), to, from, &[*seed]),
        }
    }
}

fn whole_shape() -> String {
    "This material asks for something that needs the whole shape, such as its nearest point. Store that as an attribute first".into()
}

pub(crate) fn too_big() -> String {
    "This material is too big for the picture engine. Take some nodes out".into()
}

impl Words {
    /// Once it is known how many constants there are.
    pub fn placed(mut self, first_table: usize) -> Vec<u32> {
        self.tables.iter().for_each(|at| self.words[*at] += first_table as u32);
        self.words
    }
}

/// These numbers of the look, and these reliefs, as words.
pub(crate) fn words(given: &[(Slot, Formula)], reliefs: &[Relief], constants: &mut Constants) -> Result<Words, String> {
    let mut all: Vec<Formula> = given.iter().map(|(_, f)| f.sized(1)).collect();
    all.extend(reliefs.iter().map(|r| r.place.sized(3)));
    for f in &all {
        f.check().map_err(|why| why.to_string())?;
    }
    let evaluator = at_a_surface(&all);
    if evaluator.wide() > REGISTERS - LOOK_SLOTS {
        return Err(too_big());
    }
    let mut writer = Writer {
        constants,
        made: Words::default(),
    };
    for line in evaluator.lines() {
        writer.line(&evaluator, line)?;
    }
    let (numbers, places) = evaluator.outs().split_at(given.len());
    for ((slot, _), out) in given.iter().zip(numbers) {
        writer.step(Does::Set, u32::from(slot.0), &[], out, &[])?;
    }
    for (relief, place) in reliefs.iter().zip(places) {
        let more = [
            &relief.scale[..],
            &relief.offset,
            &[relief.octaves.min(8) as f32, relief.roughness, relief.high],
        ];
        let more = more.concat().into_iter().map(|x| Source::Number(x.to_bits()));
        let from: Vec<Source> = place.iter().copied().chain(more).collect();
        writer.step(Does::Relief, 0, &[], &from, &[])?;
        writer.made.cost += 4 * u64::from(relief.octaves.min(8));
    }
    match writer.made.words.len() > WORDS_MOST || writer.made.cost > COST_MOST {
        true => Err(too_big()),
        false => Ok(writer.made),
    }
}
