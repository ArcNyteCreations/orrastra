// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{HashMap, HashSet};
use std::mem::replace;
use std::ops::Range;
use std::sync::Arc;
use std::thread::ScopedJoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, How, Image, Memory, Paint, Painting, Work};
use orrastra_jobs::{Jobs, Urgency};
use orrastra_levels::{MeshKind, Spot};
use orrastra_render::{Cavity, Iris, Masked, MaskedOnCard, MaskedThere, Rows, Shine};
use orrastra_scene::Name;
use orrastra_scene::{Turn, back};
use orrastra_store::CardShare;

use crate::choose::{COARSEST, Chooser, Chosen, Drawing, Drawn, MeshDrawn, Sight, Spots};
use crate::engine::Rendering;
use crate::parts::{Part, Parts};
use crate::pool::{AT_ONCE, Pool, Wanted};

const CODE: Code = orrastra_gpu::code!("view");

/// Where the picture is taken from, in meters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub at: [f64; 3],
    /// To the right, up and back toward the person, each of length 1.
    pub axes: [[f64; 3]; 3],
    /// Half the picture's height: at distance 1, or everywhere without perspective.
    pub half: f64,
    pub flat: bool,
    /// Without perspective: how far behind the eye what is seen begins.
    pub before: f64,
    /// It looks straight from a side, so the grid stands behind everything instead of lying on the ground.
    pub side: bool,
}

impl Eye {
    /// From one line of the grid to the next, in meters: whatever leaves a few in the picture.
    pub fn grid(&self) -> f64 {
        let tall = if self.flat {
            self.half
        } else {
            self.at[2].abs().max(0.05) * self.half
        };
        10f64.powf((tall * 2.0).log10().ceil().clamp(-5.0, 6.0) - 1.0)
    }
}

/// What a picture shows.
#[derive(Clone)]
pub struct Shown {
    pub parts: Parts,
    /// The objects with a line around them.
    pub picked: Arc<[Name]>,
    pub active: Option<Name>,
    /// What a click would pick.
    pub hover: Option<Name>,
    pub eye: Eye,
    /// Each object in its own color.
    pub colors: bool,
    /// In place of that, the one color of what it is made of; edges lighter and corners darker; another light; and
    /// dark lines along edges, which cover so much. Only the picture engine shows these four.
    pub by_material: bool,
    pub cavity: Option<Cavity>,
    pub shine: Shine,
    pub wires: Option<f32>,
    pub grid: bool,
    /// The lines of X and Y, on the grid.
    pub axes: bool,
    /// Lines over the shapes that show where a surface has a kink, and the fronts and backs of faces in two colors.
    pub stripes: bool,
    pub sides: bool,
    /// The lens of the camera the view looks through: the picture engine blurs as it does.
    pub lens: Option<Iris>,
    /// A lens of which is marked what it shows sharp.
    pub peaking: Option<Iris>,
    /// Everything lets through so much of what is behind it, from 0 to 1.
    pub xray: Option<f32>,
    /// What of this object brushes may not touch.
    pub masked: Option<(Name, Masked)>,
    /// Objects this view leaves out.
    pub hidden: Arc<HashSet<Name>>,
    /// The view shows what the picture engine makes of it. Until that has something, and for the lines around things, it is drawn as
    /// always.
    pub rendering: Option<Rendering>,
}

impl Shown {
    /// Whether a picture of this is a picture of the other, too.
    pub fn same(&self, o: &Shown) -> bool {
        self.hover == o.hover && self.same_but_hover(o)
    }

    /// The same without [`Shown::hover`], which costs next to nothing to draw anew.
    pub fn same_but_hover(&self, o: &Shown) -> bool {
        Arc::ptr_eq(&self.parts.all, &o.parts.all)
            && Arc::ptr_eq(&self.picked, &o.picked)
            && self.active == o.active
            && Arc::ptr_eq(&self.hidden, &o.hidden)
            && (self.eye, self.colors, self.grid) == (o.eye, o.colors, o.grid)
            && (self.axes, self.xray) == (o.axes, o.xray)
            && (self.by_material, self.cavity, self.shine, self.wires) == (o.by_material, o.cavity, o.shine, o.wires)
            && (self.stripes, self.sides) == (o.stripes, o.sides)
            && (self.lens, self.peaking) == (o.lens, o.peaking)
            && self.masked == o.masked
            && self.rendering.is_some() == o.rendering.is_some()
    }
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Field {
    pub steps: u64,
    pub cells: u64,
    pub low: [f32; 3],
    pub size: f32,
    pub count: [u32; 3],
    pub many: u32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Thing {
    field: Field,
    at: [f32; 3],
    color: u32,
    low: [f32; 3],
    flags: u32,
    high: [f32; 3],
    unit: f32,
    /// From the shape's space to the world, by rows: how its axes are turned and sized. The fourth of the first row: the
    /// smallest part of a length that is left on the way back.
    turn: [[f32; 4]; 3],
    /// The way back.
    back: [[f32; 4]; 3],
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct View {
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
    from: u32,
    to: u32,
    most: u32,
    rough: u32,
    clock: u64,
    clear: f32,
    marks: u32,
    shift: [f32; 2],
    share: f32,
    hover_share: f32,
    mean: u32,
    spare: u32,
    masked: MaskedOnCard,
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Told {
    view: u64,
    things: u64,
    field: Field,
}

impl Told {
    pub fn of(field: Field) -> Told {
        Told {
            field,
            ..Told::default()
        }
    }
}

/// Draws the 3D view into a picture of its own. Lives on the thread that draws.
pub struct Viewer {
    card: Arc<Card>,
    /// For recipes without a bevel, and with one.
    sort: [Compute; 2],
    finish: Compute,
    solid: Look,
    /// What only gets a line around it.
    marks: Paints,
    /// For shapes one looks through, made when someone does: they would keep the first picture waiting.
    thin: Option<Look>,
    masked: MaskedThere,
    pool: Pool,
    /// By view.
    settles: Vec<Settles>,
    /// Was to be shown before, and may still be in a picture. The last one to have a large shape needs a while to be rid of it, and
    /// that mustn't be who draws.
    past: Vec<Parts>,
    /// By view, of its last two sizes, the newest last: a view that is slow goes back and forth between them.
    images: Vec<Vec<Held>>,
    /// The same of its rough pictures, color and depth.
    rough: Vec<Vec<[Image; 2]>>,
    /// How long the rough picture of each view took.
    clocks: Buffer,
}

/// How coarse a view has to be to fit on the card.
struct Settles {
    /// For this camera.
    eye: Eye,
    size: [u32; 2],
    parts: Parts,
    /// What is drawn: a shape that changed stays as it was until the new one is all there, or whoever drags a number would see it
    /// fall apart and come together again.
    drawn: Parts,
    /// What comes next, and since when. The newest waits its turn, or with a quick hand none would ever be shown.
    next: Option<(Parts, Instant)>,
    /// See [`Chooser::new`].
    coarse: u32,
    /// Anything finer doesn't fit.
    least: u32,
    /// Into the card's memory, that is. Else it would take too long to draw.
    is_full: bool,
    /// How much plainer the shapes are while they change. See [`SOON`].
    plainer: u32,
    /// All of what is drawn is there.
    whole: bool,
    /// Something is missing in the last picture, or it could be finer.
    waits: bool,
    /// So many recipes and patches find no room at all.
    left_out: usize,
}

impl Settles {
    /// The next is drawn from now on, and `newest` comes after it.
    fn go_on(&mut self, newest: &Parts) {
        if let Some((next, _)) = self.next.take() {
            self.drawn = next;
        }
        self.wait_for(newest);
    }

    fn wait_for(&mut self, newest: &Parts) {
        if self.next.is_none() && !Arc::ptr_eq(&self.drawn.all, &newest.all) {
            self.next = Some((newest.clone(), Instant::now()));
        }
    }

    /// Whether this has another shape in the next than in what is drawn.
    fn changes(&self, part: &Part) -> bool {
        let old = self.drawn.places.get(&part.object);
        let old = old.map(|i| &self.drawn.all[*i as usize].shape);
        old.is_some_and(|old| !Arc::ptr_eq(old, &part.shape) && !old.bodies.is_empty())
    }
}

/// How a picture is painted.
struct Look {
    /// What stands behind everything.
    behind: Paint,
    shapes: Paints,
}

/// Ways to paint each of [`What`].
struct Paints {
    /// Recipes without a bevel, and with one.
    outside: [Paint; 2],
    inside: [Paint; 2],
    triangles: Paint,
    lines: Paint,
    dots: Paint,
}

impl Look {
    fn new(card: &Arc<Card>, thin: bool) -> Result<Look> {
        let how = How {
            into: Format::Color,
            over: thin,
            sorts: !thin,
        };
        let colors = match thin {
            false => [
                ["color", "color_bevel"],
                ["color_inside", "color_inside_bevel"],
                ["mesh_color", "wire_color"],
            ],
            true => [
                ["color_thin", "color_thin_bevel"],
                ["color_thin", "color_thin_bevel"],
                ["mesh_thin", "wire_thin"],
            ],
        };
        std::thread::scope(|s| {
            let behind = s.spawn(|| Paint::new(card, CODE, "whole", "behind", how));
            let shapes = Paints::new(card, colors, how);
            Ok(Look {
                behind: joined(behind)?,
                shapes: shapes?,
            })
        })
    }
}

impl Paints {
    fn marks(card: &Arc<Card>) -> Result<Paints> {
        let how = How {
            into: Format::Color,
            over: false,
            sorts: false,
        };
        Paints::new(
            card,
            [
                ["color_mark", "color_mark_bevel"],
                ["color_mark", "color_mark_bevel"],
                ["mesh_mark", "wire_mark"],
            ],
            how,
        )
    }

    /// With the colors for recipes (without a bevel, and with one) from outside and from inside, for triangles, and for lines and dots.
    fn new(card: &Arc<Card>, [outside, inside, [mesh, wire]]: [[&'static str; 2]; 3], how: How) -> Result<Paints> {
        let all = [
            ("corner", outside[0]),
            ("corner", outside[1]),
            ("corner_inside", inside[0]),
            ("corner_inside", inside[1]),
            ("mesh_corner", mesh),
            ("line_corner", wire),
            ("dot_corner", wire),
        ];
        let all = side_by_side(all, |(corner, color)| Paint::new(card, CODE, corner, color, how))?;
        let [outside, outside_bevel, inside, inside_bevel, triangles, lines, dots] = all;
        Ok(Paints {
            outside: [outside, outside_bevel],
            inside: [inside, inside_bevel],
            triangles,
            lines,
            dots,
        })
    }
}

struct Held {
    color: Image,
    depth: Image,
    done: Image,
    /// What a click would pick, and where something picked is behind something else. Made when it is needed first.
    marks: Option<Image>,
    /// There is something in them.
    marked: bool,
    /// Whether `color` is what was drawn, or a rough picture, is known on the card only: this is how it finds out.
    gate: Option<View>,
    /// The light of all pictures of a view at rest together, each taken a part of a pixel beside the others. Made at the first rest.
    mean: Option<Image>,
    /// How many pictures `mean` has. The newest is in `color`, or the next one in part.
    many: u32,
    /// How many of them have the line around what a click would pick now.
    hovered: u32,
    /// What `done` shows, if it is all there.
    shows: Option<Shown>,
    /// Else what was drawn of it, by [`Pool::news`]. The same again would show the same.
    partly: Option<(Shown, u64)>,
    /// What is in the picture, if all of that is there, though something newer may be on its way.
    has: Option<Shown>,
    /// See [`Chooser::new`].
    coarse: u32,
    /// See [`Chosen::plain`].
    plain: bool,
}

/// How far beside the first one a picture is taken, in pixels: spread evenly over a pixel, however many there are.
fn shift(picture: u32) -> [f32; 2] {
    [0.754_877_7, 0.569_840_3].map(|step| (0.5 + picture as f32 * step).fract() - 0.5)
}

/// In place of an image, where there is none: every smaller number can be one, 0 as well.
const ALONE: u32 = u32::MAX;

/// Shapes in a picture that moves are so many steps of [`Chooser::STEP`] plainer: at most a pixel off instead of half of one.
const MOVING: u32 = 3;
/// And in the rough picture before it, whose pixels are [`Viewer::ROUGH`] times as large, so many more.
const PLAINER: u32 = 5;

/// A shape that changes under the hand, and of which more is missing than this, comes in plainer: by so many steps of
/// [`Chooser::STEP`] more at most, which is three pixels off. That is at once and all over the view, and it stays so until the hand
/// rests.
const SOON: u64 = 48 << 20;
const PLAINEST: u32 = 5;

/// What was before is shown for so long at most.
const LONGEST: Duration = Duration::from_secs(3);

/// So many views can go by how long they take.
const CLOCKS: usize = 16;

/// What of a scene is in a picture, for the card, in the order it is drawn.
struct Listed {
    things: u64,
    /// Those of [`Chosen::spots`].
    spots: u64,
    runs: Vec<Run>,
}

impl Listed {
    /// Draws all.
    fn draw(&self, p: &mut Painting, told: &Told, paints: &Paints) {
        for run in &self.runs {
            let things = self.things + run.start as u64 * size_of::<Thing>() as u64;
            let (paint, corners, spots) = match run.what {
                What::Outside { bevel } => (&paints.outside[usize::from(bevel)], 36, None),
                What::Inside { bevel } => (&paints.inside[usize::from(bevel)], 36, None),
                What::Mesh(MeshDrawn { kind, many, spots, .. }) => {
                    let paint = match kind {
                        MeshKind::Triangles => &paints.triangles,
                        MeshKind::Lines => &paints.lines,
                        MeshKind::Dots => &paints.dots,
                    };
                    (paint, many, spots)
                }
            };
            let (steps, times) = match spots {
                Some((Spots::There(at), many)) => (at, many),
                Some((Spots::New(first), many)) => (self.spots + u64::from(first) * size_of::<Spot>() as u64, many),
                None => (0, run.many),
            };
            let field = Field { steps, ..told.field };
            p.draw(paint, &Told { things, field, ..*told }, corners, times);
        }
    }
}

/// Things drawn at once: so many from `start` on.
struct Run {
    what: What,
    start: usize,
    many: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    /// Recipes, the eye outside their box.
    Outside { bevel: bool },
    /// Recipes, the eye in their box.
    Inside { bevel: bool },
    /// One mesh, in all of its places.
    Mesh(MeshDrawn),
}

/// The rows of a part of a picture.
fn rows(size: [u32; 2], part: u32, parts: u32) -> Range<u32> {
    let row = |part| (u64::from(size[1]) * u64::from(part) / u64::from(parts)) as u32;
    row(part)..row(part + 1)
}

/// Makes programs, each on a thread of its own: a driver takes up to 0.4 s for one, and does several as fast.
fn side_by_side<N: Copy + Send, T: Send, const MANY: usize>(
    names: [N; MANY],
    make: impl Fn(N) -> Result<T> + Sync,
) -> Result<[T; MANY]> {
    let made: Result<Vec<T>> = std::thread::scope(|s| {
        let make = &make;
        let threads = names.map(|name| s.spawn(move || make(name)));
        threads.into_iter().map(joined).collect()
    });
    Ok(made?.try_into().ok().expect("one for each name"))
}

fn joined<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    thread.join().unwrap_or_else(|broke| std::panic::resume_unwind(broke))
}

impl Viewer {
    /// The rough picture has so many fewer pixels each way.
    pub const ROUGH: u32 = 3;

    /// Whatever has to come from the disk is loaded by these jobs. Shapes get this share of the card's memory.
    pub fn new(card: &Arc<Card>, jobs: &Jobs, share: CardShare) -> Result<Viewer> {
        let (computes, solid, marks) = std::thread::scope(|s| {
            let computes =
                s.spawn(|| side_by_side(["sort", "sort_bevel", "finish"], |name| Compute::new(card, CODE, name)));
            let marks = s.spawn(|| Paints::marks(card));
            let solid = Look::new(card, false);
            (joined(computes), solid, joined(marks))
        });
        let ([sort, sort_bevel, finish], solid, marks) = (computes?, solid?, marks?);
        card.save_programs();
        Ok(Viewer {
            card: card.clone(),
            sort: [sort, sort_bevel],
            finish,
            solid,
            marks,
            thin: None,
            masked: MaskedThere::default(),
            pool: Pool::new(card, jobs, share),
            settles: vec![],
            past: vec![],
            images: vec![],
            rough: vec![],
            clocks: Buffer::new(card, 16 * CLOCKS as u64, Memory::Card)?,
        })
    }

    /// Whether something is missing in the last pictures, or not as fine as it will be. Drawing again adds more.
    pub fn waits(&self) -> bool {
        self.settles.iter().any(|s| s.waits)
    }

    /// Forgets the pictures of all but the first so many views.
    pub fn keep_views(&mut self, many: usize) {
        self.images.truncate(many);
        self.rough.truncate(many);
        self.settles.truncate(many);
    }

    /// Gives back all it has on the card but its programs: others draw every view.
    pub fn rest(&mut self) {
        if !self.images.is_empty() {
            self.keep_views(0);
            self.pool.empty();
        }
    }

    /// The view's pictures are not what they should be: the next one is drawn anew.
    pub fn forget(&mut self, view: usize) {
        self.images
            .get_mut(view)
            .into_iter()
            .flatten()
            .for_each(|h| (h.shows, h.partly, h.has) = (None, None, None));
    }

    /// The last picture of a view.
    pub fn picture(&self, view: usize) -> Option<&Image> {
        self.images.get(view)?.last().map(|h| &h.done)
    }

    /// Draws a view, for [`Viewer::picture`]. It costs nothing while the picture would be the same as the last one of this size,
    /// and then there is no time under `name` either: it would look as if the view were quick to draw.
    pub fn draw(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        name: &'static str,
    ) -> Result<()> {
        self.draw_part(work, view, shown, size, [0, 1], name)
    }

    /// The same for a view that moves, with fewer pixels than it has: its shapes are as fine as those can show, and while they
    /// change they come as in [`Viewer::draw_quickly`].
    pub fn draw_small(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        name: &'static str,
    ) -> Result<()> {
        self.draw_rows(work, view, shown, size, [0, 1], name, Some(0))
    }

    /// Draws part `part` of `parts`, rows from the top down. The picture is whole after the last one, if all showed the same.
    pub fn draw_part(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        part: [u32; 2],
        name: &'static str,
    ) -> Result<()> {
        self.draw_rows(work, view, shown, size, part, name, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rows(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        [part, parts]: [u32; 2],
        name: &'static str,
        moves: Option<u32>,
    ) -> Result<()> {
        self.held(work, view, shown, size, |me, work, held| {
            let before = (held.coarse, held.plain);
            let (list, shown) = me.list(work, view, shown, held, size, moves, rows(size, part, parts))?;
            if parts > 1 {
                held.has = None;
            } else if me.stays(view, held, &shown, before) {
                return Ok(true);
            }
            held.gate = None;
            work.part(name);
            me.paint(work, &shown, held, &list, part, parts)?;
            Ok(part + 1 == parts)
        })
    }

    /// Draws a view roughly first, and all of it only when that says it will take the card at most so many milliseconds. Else
    /// the picture is the rough one, larger. Both have plainer shapes than [`Viewer::draw`] gives. Nobody here knows which it was: the times of the two parts, named so, tell later.
    pub fn draw_quickly(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        [rough, whole]: [&'static str; 2],
        most: f32,
    ) -> Result<()> {
        self.held(work, view, shown, size, |me, work, held| {
            let all = 0..size[1].max(1);
            let before = (held.coarse, held.plain);
            let (list, shown) = &me.list(work, view, shown, held, size, Some(MOVING), all.clone())?;
            if me.stays(view, held, shown, before) {
                return Ok(true);
            }
            // as much plainer as its pixels are larger: the same shapes twice would cost a large scene twice as much
            let sight = Sight::new(&shown.eye, size);
            let coarse = held.coarse + PLAINER - me.settles[view].plainer; // which are plainer for that already
            let mut choice = Chooser::new(&mut me.pool, &sight, coarse, None);
            choice.thin = shown.xray.is_some();
            choice.all(shown, |_| true);
            let plain = Self::listed(work, shown, size, false, all, choice.done().0)?;
            let small = size.map(|s| s.max(1).div_ceil(Self::ROUGH));
            if me.rough.len() <= view {
                me.rough.resize_with(view + 1, Vec::new);
            }
            let known = me.rough[view].iter().position(|i| i[0].size() == small);
            let image = |format| Image::new(&me.card, small, format);
            let [color, depth] = match known {
                Some(known) => me.rough[view].remove(known),
                None => [image(Format::Color)?, image(Format::Depth)?],
            };
            work.part(rough);
            me.pass(work, shown, [&color, &depth], &plain, 0, 1, View::default())?;
            work.part(whole);
            let clock = (view < CLOCKS)
                .then(|| work.clock(&me.clocks, 16 * view as u64))
                .flatten();
            // the others of this view went by the same clock
            me.forget(view);
            held.gate = clock.map(|tick| View {
                most: (most / (Self::ROUGH * Self::ROUGH) as f32 * 1e6 / tick) as u32,
                rough: color.number(),
                clock: me.clocks.address() + 16 * view as u64,
                ..View::default()
            });
            me.paint(work, shown, held, list, 0, 1)?;
            let old = &mut me.rough[view];
            old.drain(..old.len().saturating_sub(1));
            old.push([color, depth]);
            Ok(true)
        })
    }

    /// Whether the last picture of a view shows all that it should.
    pub fn is_whole(&self, view: usize) -> bool {
        let last = self.images.get(view).and_then(|i| i.last());
        last.is_some_and(|h| h.shows.is_some())
    }

    /// Whether the last picture of a view has plainer shapes than one can see, as [`Viewer::draw_quickly`] gives.
    pub fn is_plain(&self, view: usize) -> bool {
        let last = self.images.get(view).and_then(|i| i.last());
        last.is_some_and(|h| h.plain)
    }

    /// Whether the last picture of a view still has steps along its edges, which [`Viewer::soften_part`] takes away: it is the
    /// mean of fewer than so many.
    pub fn has_steps(&self, view: usize, many: u32) -> bool {
        let last = self.images.get(view).and_then(|i| i.last());
        last.is_some_and(|h| h.shows.is_some() && h.many < many)
    }

    /// Makes the edges of a view's last picture smoother, when it is all there: takes one more, a part of a
    /// pixel beside, and shows the mean of all. In parts as in [`Viewer::draw_part`]. That picture must not be a
    /// rough one. Gives whether this part is drawn: if not, it has to begin with the first part again.
    pub fn soften_part(&mut self, work: &mut Work, view: usize, part: u32, parts: u32) -> Result<bool> {
        let last = self.images.get(view).and_then(|i| i.last());
        let Some((many, Some(shown))) = last.map(|h| (h.many, h.shows.clone())) else {
            return Ok(false);
        };
        if many == 0 && part > 0 {
            return Ok(false); // the first parts were of a picture that is gone
        }
        let mut held = self.images[view].pop().expect("it is there");
        let (size, coarse) = (held.color.size(), held.coarse);
        let (list, _) = self.list(work, view, &shown, &mut held, size, None, rows(size, part, parts))?;
        if self.settles[view].waits || held.coarse != coarse {
            if held.coarse != coarse {
                held.shows = None; // the pictures of a mean have to show the same shapes
            }
            self.images[view].push(held);
            return Ok(false);
        }
        if held.many == 0 {
            if held.mean.is_none() {
                held.mean = Some(Image::new(&self.card, size, Format::Light)?);
            }
            (held.many, held.hovered) = (1, 1);
            self.finish(work, &shown, &mut held, 1.0)?;
            held.gate = None; // the next ones are drawn whatever the clock says
        }
        let beside = View {
            shift: shift(held.many),
            ..View::default()
        };
        self.pass(work, &shown, [&held.color, &held.depth], &list, part, parts, beside)?;
        if part + 1 == parts {
            held.many += 1;
            held.hovered += 1;
            let share = 1.0 / held.many as f32;
            self.finish(work, &shown, &mut held, share)?;
        }
        self.images[view].push(held);
        Ok(true)
    }

    /// Has the picture of this size drawn, unless it shows this already.
    fn held(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        draw: impl FnOnce(&mut Viewer, &mut Work, &mut Held) -> Result<bool>,
    ) -> Result<()> {
        let size = size.map(|s| s.max(1));
        self.pool.collect();
        let gone = |parts: &mut Parts| Arc::strong_count(&parts.all) == 1;
        let gone: Vec<_> = self.past.extract_if(.., gone).collect();
        if !gone.is_empty() {
            let work = move |_: &_| {
                drop(gone);
                Ok(())
            };
            self.pool
                .jobs
                .start("", "Freeing old shapes", Urgency::View, work, |_| {});
        }
        if self.images.len() <= view {
            self.images.resize_with(view + 1, Vec::new);
        }
        let images = &mut self.images[view];
        let known = images.iter().position(|i| i.color.size() == size);
        let mut held = if let Some(known) = known {
            images.remove(known)
        } else {
            let image = |format| Image::new(&self.card, size, format);
            Held {
                color: image(Format::Color)?,
                depth: image(Format::Depth)?,
                done: image(Format::Color)?,
                marks: None,
                marked: false,
                gate: None,
                mean: None,
                many: 0,
                hovered: 0,
                shows: None,
                partly: None,
                has: None,
                coarse: 0,
                plain: false,
            }
        };
        images.drain(..images.len().saturating_sub(1));
        let shows = held.shows.as_ref();
        if shows.is_some_and(|s| s.same_but_hover(shown)) {
            if !shows.is_some_and(|s| s.same(shown)) {
                held.hovered = 1;
                self.finish(work, shown, &mut held, 0.0)?;
                held.shows = Some(shown.clone());
            }
        } else if let Some((partly, news)) = &held.partly
            && partly.same(shown)
            && *news == self.pool.news
        {
            // it still waits for more of it
        } else {
            if shown.xray.is_some() && self.thin.is_none() {
                self.thin = Some(Look::new(&self.card, true)?);
                self.card.save_programs();
            }
            held.many = 0;
            self.masked
                .ready(work, shown.masked.as_ref().map(|(_, masked)| masked))?;
            let whole = draw(self, work, &mut held)?;
            let waits = self.settles.get(view).is_some_and(|s| s.waits);
            held.shows = (whole && !waits).then(|| shown.clone());
            let loads = whole && waits && self.pool.loads();
            held.partly = loads.then(|| (shown.clone(), self.pool.news));
        }
        self.images[view].push(held);
        let coarsest = self.settles.iter().map(|s| s.coarse).max().unwrap_or(0);
        let left_out = self.settles.iter().map(|s| s.left_out).sum();
        let is_full = self
            .settles
            .iter()
            .any(|s| s.is_full && (s.coarse > 0 || s.left_out > 0));
        self.pool.say(Chooser::STEP.powi(coarsest as i32), is_full, left_out);
        Ok(())
    }

    fn masked(&self, shown: &Shown) -> MaskedOnCard {
        let of = shown.masked.as_ref().and_then(|(object, masked)| {
            let place = shown.parts.placed(object)?;
            Some((masked, place))
        });
        let told = |(masked, (id, place)): (_, (_, Rows))| self.masked.told(Some(masked), id, &place, shown.eye.at);
        of.map(told).unwrap_or_default()
    }

    /// The view as the card knows it.
    fn view(shown: &Shown, size: [u32; 2]) -> View {
        let eye = &shown.eye;
        let [right, up, back] = eye.axes.map(|a| a.map(|x| x as f32));
        View {
            right,
            aspect: size[0] as f32 / size[1] as f32,
            up,
            spread: (eye.half * if eye.flat { 1000.0 } else { 1.0 }) as f32,
            back,
            flat: eye.flat.into(),
            size: size.map(|s| s as f32),
            before: (eye.before * 1000.0) as f32,
            grid: u32::from(shown.grid)
                | u32::from(shown.axes) << 1
                | u32::from(eye.flat && eye.side) << 2
                | u32::from(shown.stripes) << 4
                | u32::from(shown.sides) << 5,
            ground: eye.at.map(|x| (-x * 1000.0) as f32),
            major: (eye.grid() * 10.0 * 1000.0) as f32,
            clear: shown.xray.unwrap_or(0.0),
            ..View::default()
        }
    }

    /// What to draw for a camera, after the card got of it what was at hand. While it `moves`, so many steps plainer than it could
    /// be.
    fn choose(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        moves: Option<u32>,
    ) -> Result<Chosen> {
        const ROUNDS: usize = 3;
        let sight = Sight::new(&shown.eye, size);
        let room = self.pool.room() / self.images.len().max(1) as u64;
        if self.settles.len() <= view {
            let new = || Settles {
                eye: shown.eye,
                size: [0; 2],
                parts: Parts::default(),
                drawn: Parts::default(),
                next: None,
                coarse: 0,
                least: 0,
                is_full: false,
                plainer: 0,
                whole: false,
                waits: false,
                left_out: 0,
            };
            self.settles.resize_with(view + 1, new);
        }
        let settles = &mut self.settles[view];
        let rests =
            (settles.eye, settles.size) == (shown.eye, size) && Arc::ptr_eq(&settles.parts.all, &shown.parts.all);
        if !rests {
            if !Arc::ptr_eq(&settles.parts.all, &shown.parts.all) {
                self.past.push(replace(&mut settles.parts, shown.parts.clone()));
            }
            (settles.eye, settles.size) = (shown.eye, size);
            settles.least = 0;
        }
        settles.wait_for(&shown.parts);
        if moves.is_none() {
            settles.plainer = 0;
        }
        let (mut round, mut filled, mut gathered) = (0, false, 0);
        self.pool.brought = 0;
        self.pool.arrive(work);
        loop {
            let is_last = settles.coarse >= COARSEST;
            let coarse = settles.coarse + settles.plainer + moves.unwrap_or(0);
            let room = (!is_last).then_some(room);
            let now = self.pool.choice + 1;
            let (mut lacks, mut over, mut is_full, mut softer) = (vec![], false, false, false);
            while let Some((next, since)) = &settles.next {
                let next = Shown {
                    parts: next.clone(),
                    ..shown.clone()
                };
                let mut choice = Chooser::new(&mut self.pool, &sight, coarse, room);
                choice.all(&next, |part| settles.changes(part));
                // then it needs coarser shapes than the old one, and those have to be there too
                (over, is_full) = (choice.over, choice.is_full);
                (_, lacks) = choice.done();
                let lack: u64 = lacks.iter().map(Wanted::bytes).sum();
                if !over && lack > SOON && moves.is_some() && settles.plainer < PLAINEST {
                    // as many bytes as pixels, and there are fewer by the square
                    let steps = (lack as f64 / SOON as f64).log(Chooser::STEP * Chooser::STEP).ceil();
                    settles.plainer = (settles.plainer + steps as u32).min(PLAINEST);
                    softer = true;
                    break;
                }
                if over || !lacks.is_empty() && since.elapsed() < LONGEST {
                    break;
                }
                lacks.clear();
                settles.go_on(&shown.parts);
            }
            if softer {
                continue;
            }
            // nobody turns the view of a picture at rest: it gets more at once
            let most = if moves.is_some() { AT_ONCE } else { 4 * AT_ONCE };
            let drawn = &Shown {
                parts: settles.drawn.clone(),
                ..shown.clone()
            };
            let mut choice = Chooser::new(&mut self.pool, &sight, coarse, room);
            choice.thin = shown.xray.is_some();
            choice.all(drawn, |_| true);
            if over || choice.over {
                settles.is_full = is_full || choice.is_full;
                settles.coarse += 1;
                settles.least = settles.coarse;
                continue;
            }
            let (chosen, mut wanted) = choice.done();
            settles.whole = wanted.is_empty();
            wanted.extend(lacks);
            // once it stands still, something finer may fit
            if rests && settles.coarse > settles.least {
                let mut finer = Chooser::new(&mut self.pool, &sight, coarse - 1, room);
                finer.all(drawn, |_| true);
                if finer.over {
                    settles.is_full = finer.is_full;
                    settles.least = settles.coarse;
                } else {
                    settles.coarse -= 1;
                }
                continue;
            }
            settles.waits = settles.coarse > settles.least || settles.next.is_some() || filled && !wanted.is_empty();
            settles.left_out = 0;
            if wanted.is_empty() || round == ROUNDS {
                return Ok(chosen);
            }
            let many = wanted.len();
            let (came, fits) = self.pool.fill(work, wanted, now, most, &self.sort)?;
            if !fits && gathered < ROUNDS && self.pool.gather(work)? {
                gathered += 1;
                continue;
            }
            if !fits && (!is_last || settles.next.is_some()) {
                // the old and the new one both, or this one alone, find no room as they are
                if is_last {
                    settles.go_on(&shown.parts);
                } else {
                    settles.is_full = true;
                    settles.coarse += 1;
                    settles.least = settles.coarse;
                }
                continue;
            }
            settles.left_out = if fits { 0 } else { many };
            settles.is_full |= !fits;
            settles.waits |= fits;
            if !came {
                return Ok(chosen);
            }
            (round, filled) = (round + 1, true);
        }
    }

    /// What of a view is drawn in some rows, and what that shows: the shapes may still be those from before.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        held: &mut Held,
        size: [u32; 2],
        moves: Option<u32>,
        rows_now: Range<u32>,
    ) -> Result<(Listed, Shown)> {
        let chosen = self.choose(work, view, shown, size, moves)?;
        let shown = Shown {
            parts: self.settles[view].drawn.clone(),
            ..shown.clone()
        };
        (held.coarse, held.plain) = (chosen.coarse, chosen.plain);
        Ok((Self::listed(work, &shown, size, false, rows_now, chosen)?, shown))
    }

    /// Whether the picture has all of this already, as fine as it is `before`: something newer is on its way, but not there yet.
    fn stays(&self, view: usize, held: &mut Held, shown: &Shown, before: (u32, bool)) -> bool {
        let whole = self.settles[view].whole;
        let had = held.has.take().is_some_and(|has| has.same(shown));
        held.has = whole.then(|| shown.clone());
        had && whole && before == (held.coarse, held.plain)
    }

    /// What gets a line around it.
    fn list_marks(&mut self, work: &mut Work, shown: &Shown, held: &Held) -> Result<Listed> {
        let size = held.color.size();
        let picked: HashSet<&Name> = shown.picked.iter().collect();
        let sight = Sight::new(&shown.eye, size);
        let mut choice = Chooser::new(&mut self.pool, &sight, held.coarse, None);
        let marks =
            |p: &Part| shown.hover.as_ref() == Some(&p.object) || shown.xray.is_none() && picked.contains(&p.object);
        choice.all(shown, marks);
        let (chosen, _) = choice.done();
        Self::listed(work, shown, size, true, 0..size[1], chosen)
    }

    fn listed(
        work: &mut Work,
        shown: &Shown,
        size: [u32; 2],
        marks: bool,
        rows_now: Range<u32>,
        Chosen {
            draws, places, spots, ..
        }: Chosen,
    ) -> Result<Listed> {
        let eye = &shown.eye;
        let new = if spots.is_empty() { 0 } else { work.put(&spots)? };
        let picked: HashSet<&Name> = shown.picked.iter().collect();
        let (mut things, mut around) = (vec![], vec![]); // seen from outside, and with the eye in their box
        // in the order they come, or two in the same plane would flicker
        let (mut meshes, mut known) = (Vec::<(What, Vec<Thing>)>::new(), HashMap::new());
        for Drawn {
            part,
            what,
            place,
            at,
            seen,
        } in draws
        {
            let part = &shown.parts.all[part as usize];
            let own = &places[place as usize];
            let rows = |m: &Turn| m.map(|r| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0]);
            let Some(there) = back(own).map(|turn| rows(&turn)) else {
                continue;
            };
            let mut turn = rows(own);
            let long: [f32; 3] = std::array::from_fn(|i| turn.iter().map(|r| r[i] * r[i]).sum::<f32>().sqrt());
            turn[0][3] = 1.0 / long.iter().fold(0f32, |a, b| a.max(*b));
            let rgb = if shown.colors { part.color } else { [0.62, 0.62, 0.63] }.map(|x| (x * 255.0) as u32);
            let is_hover = marks && shown.hover.as_ref() == Some(&part.object);
            let mut thing = Thing {
                field: Field::default(),
                at,
                color: rgb[0] | rgb[1] << 8 | rgb[2] << 16,
                low: [0.0; 3],
                flags: u32::from(picked.contains(&part.object))
                    | u32::from(shown.active.as_ref() == Some(&part.object)) << 2
                    | u32::from(is_hover) << 3
                    | u32::from(shown.masked.as_ref().is_some_and(|(of, _)| *of == part.object)) << 4,
                high: [0.0; 3],
                unit: 1000.0,
                turn,
                back: there,
            };
            let nearest = (seen.ahead - seen.reach) as f32;
            let (body, field) = match what {
                Drawing::Recipe(body, field) => (body, field),
                Drawing::Mesh(drawn) => {
                    // a mesh with many corners isn't gone through for a strip that it doesn't reach
                    let deep = if eye.flat {
                        [1.0; 2]
                    } else {
                        [seen.ahead - seen.reach, seen.ahead + seen.reach]
                    };
                    let ends = [seen.up - seen.reach, seen.up + seen.reach]
                        .map(|high| deep.map(|d| (1.0 - high / (d * eye.half)) * 0.5 * f64::from(size[1])));
                    let ends = ends.as_flattened();
                    let end = |f: fn(f64, f64) -> f64| ends.iter().copied().reduce(f).expect("there are four");
                    let close = !eye.flat && seen.ahead <= seen.reach;
                    let is_in = close
                        || end(f64::min) < f64::from(rows_now.end) + 1.0
                            && end(f64::max) > f64::from(rows_now.start) - 1.0;
                    if !is_in {
                        continue;
                    }
                    (thing.field.steps, thing.field.cells) = (drawn.points, drawn.corners);
                    thing.low = drawn.off;
                    if shown.xray.is_some() {
                        things.push((nearest, What::Mesh(drawn), thing));
                        continue;
                    }
                    let mut new = || {
                        meshes.push((What::Mesh(drawn), vec![]));
                        meshes.len() - 1
                    };
                    // many copies are told by their number, so only one object at a time has them
                    let i = match drawn.spots {
                        Some(_) => new(),
                        None => *known.entry((drawn.points, drawn.corners)).or_insert_with(new),
                    };
                    meshes[i].1.push(thing);
                    continue;
                }
            };
            thing.field = field;
            thing.unit = body.unit;
            thing.flags |= u32::from(body.is_round()) << 1;
            let [low, high] = [body.low, body.high].map(|end| end.map(|x| x * body.unit));
            (thing.low, thing.high) = (low, high);
            // the eye in its own space, with 2 mm to spare
            let own: [f32; 3] = std::array::from_fn(|r| 0.0 - (0..3).map(|i| there[r][i] * at[i]).sum::<f32>());
            let inside = |i: usize| low[i] - 2.0 / long[i] < own[i] && own[i] < high[i] + 2.0 / long[i];
            let inside = !eye.flat && (0..3).all(inside);
            let bevel = body.bevel;
            if inside {
                around.push((What::Inside { bevel }, thing));
            } else {
                things.push((nearest, What::Outside { bevel }, thing));
            }
        }
        // the nearest first, so the card can skip most of what is hidden
        things.sort_by(|a, b| a.0.total_cmp(&b.0));
        if shown.xray.is_some() {
            things.reverse(); // what is in front goes over the rest
        }
        let meshes = meshes
            .into_iter()
            .flat_map(|(what, places)| places.into_iter().map(move |t| (what, t)));
        let things = things.into_iter().map(|(_, what, t)| (what, t));
        let (mut list, mut runs) = (vec![], Vec::<Run>::new());
        for (what, thing) in meshes.chain(things).chain(around) {
            let alone = matches!(what, What::Mesh(drawn) if drawn.spots.is_some());
            match runs.last_mut() {
                Some(run) if run.what == what && !alone => run.many += 1,
                _ => runs.push(Run {
                    what,
                    start: list.len(),
                    many: 1,
                }),
            }
            list.push(thing);
        }
        Ok(Listed {
            things: work.put(&list)?,
            spots: new,
            runs,
        })
    }

    /// Draws part `part` of `parts` of a picture, and after the last one puts the lines around what is picked.
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        work: &mut Work,
        shown: &Shown,
        held: &mut Held,
        list: &Listed,
        part: u32,
        parts: u32,
    ) -> Result<()> {
        let gate = held.gate.unwrap_or_default();
        self.pass(work, shown, [&held.color, &held.depth], list, part, parts, gate)?;
        if part + 1 == parts {
            self.finish(work, shown, held, 0.0)?;
        }
        Ok(())
    }

    /// Puts the lines around things, and softens edges. The picture becomes such a `share` of the mean, if there is one.
    fn finish(&mut self, work: &mut Work, shown: &Shown, held: &mut Held, share: f32) -> Result<()> {
        let size = held.color.size();
        let list = self.list_marks(work, shown, held)?;
        let some = !list.runs.is_empty();
        if some && held.marks.is_none() {
            held.marks = Some(Image::new(&self.card, size, Format::Color)?);
        }
        held.marked = some;
        let view = View {
            shift: shift(held.many.saturating_sub(1)),
            share,
            hover_share: 1.0 / held.hovered.max(1) as f32,
            mean: held
                .mean
                .as_ref()
                .filter(|_| held.many > 0)
                .map_or(ALONE, Image::number),
            ..Self::finished(shown, held)
        };
        let told = Told {
            view: work.put(&[view])?,
            things: list.things,
            field: Field::default(),
        };
        if let Some(marks) = held.marks.as_ref().filter(|_| some) {
            work.paint(marks, None, Some([0.0; 4]), |p| list.draw(p, &told, &self.marks));
        }
        work.compute(&self.finish, &told, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
        Ok(())
    }

    /// What `finish` needs of a picture and its marks, both drawn.
    fn finished(shown: &Shown, held: &Held) -> View {
        let View { most, rough, clock, .. } = held.gate.unwrap_or_default();
        let marks = held.marks.as_ref().filter(|_| held.marked);
        let view = Self::view(shown, held.color.size());
        View {
            from: held.color.number(),
            to: held.done.number(),
            grid: view.grid | u32::from(held.marked) << 3,
            marks: marks.map_or(0, Image::number),
            mean: ALONE,
            most,
            rough,
            clock,
            ..view
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        &self,
        work: &mut Work,
        shown: &Shown,
        [color, depth]: [&Image; 2],
        list: &Listed,
        part: u32,
        parts: u32,
        View {
            most,
            rough,
            clock,
            shift,
            ..
        }: View,
    ) -> Result<()> {
        let size = color.size();
        let view = View {
            most,
            rough,
            clock,
            shift,
            masked: self.masked(shown),
            ..Self::view(shown, size)
        };
        let told = Told {
            view: work.put(&[view])?,
            things: list.things,
            field: Field::default(),
        };
        let clear = (part == 0).then_some([0.0; 4]);
        let look = match &self.thin {
            Some(thin) if shown.xray.is_some() => thin,
            _ => &self.solid,
        };
        work.paint(color, shown.xray.is_none().then_some(depth), clear, |p| {
            p.only(rows(size, part, parts));
            p.draw(&look.behind, &told, 3, 1);
            list.draw(p, &told, &look.shapes);
        });
        Ok(())
    }
}
