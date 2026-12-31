// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::thread::ScopedJoinHandle;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_field::Cells;
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, How, Image, Memory, Paint, Painting, Work};
use orrastra_scene::{Matrix, Name};

use crate::body::Body;
use crate::crowd::Crowd;
use crate::mesh::MeshKind;
use crate::parts::{Parts, Placed};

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
    pub grid: bool,
    /// The lines of X and Y, on the grid.
    pub axes: bool,
    /// Everything lets through so much of what is behind it, from 0 to 1.
    pub xray: Option<f32>,
    /// Objects this view leaves out.
    pub hidden: Arc<HashSet<Name>>,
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
    }
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Field {
    steps: u64,
    cells: u64,
    low: [f32; 3],
    size: f32,
    count: [u32; 3],
    many: u32,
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
    no_use: u32,
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Told {
    view: u64,
    things: u64,
    field: Field,
}

/// Draws the 3D view into a picture of its own. Lives on the thread that draws.
pub struct Viewer {
    card: Arc<Card>,
    sort: Compute,
    finish: Compute,
    solid: Look,
    /// What only gets a line around it.
    marks: Paints,
    /// For shapes one looks through, made when someone does: they would keep the first picture waiting.
    thin: Option<Look>,
    store: Buffer,
    used: u64,
    /// What is in the store.
    bodies: HashMap<Arc<Body>, Field>,
    /// By where each lies in memory; it is kept, so nothing else gets its place.
    crowds: HashMap<*const Crowd, (Arc<Crowd>, u64)>,
    /// By view, of its last two sizes, the newest last: a view that is slow goes back and forth between them.
    images: Vec<Vec<Held>>,
    /// The same of its rough pictures, color and depth.
    rough: Vec<Vec<[Image; 2]>>,
    /// How long the rough picture of each view took.
    clocks: Buffer,
    /// Some bodies are not in the store yet.
    waits: bool,
}

/// How a picture is painted.
struct Look {
    /// What stands behind everything.
    behind: Paint,
    shapes: Paints,
}

/// Ways to paint each of [`What`].
struct Paints {
    outside: Paint,
    inside: Paint,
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
            false => ["color", "color_inside", "mesh_color", "wire_color"],
            true => ["color_thin", "color_thin", "mesh_thin", "wire_thin"],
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
        Paints::new(card, ["color_mark", "color_mark", "mesh_mark", "wire_mark"], how)
    }

    /// With the colors for recipes from outside and from inside, for triangles, and for lines and dots.
    fn new(card: &Arc<Card>, [outside, inside, mesh, wire]: [&'static str; 4], how: How) -> Result<Paints> {
        let all = [
            ("corner", outside),
            ("corner_inside", inside),
            ("mesh_corner", mesh),
            ("line_corner", wire),
            ("dot_corner", wire),
        ];
        let all = side_by_side(all, |(corner, color)| Paint::new(card, CODE, corner, color, how))?;
        let [outside, inside, triangles, lines, dots] = all;
        Ok(Paints {
            outside,
            inside,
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
}

/// So many looks at a step the sorting of new bodies may take for one picture: about 10 ms on a fast card. The other bodies
/// come with the next pictures, so a big scene that opens doesn't hold the window up.
const SORTS: u64 = 2_000_000;

/// How far beside the first one a picture is taken, in pixels: spread evenly over a pixel, however many there are.
fn shift(picture: u32) -> [f32; 2] {
    [0.754_877_7, 0.569_840_3].map(|step| (0.5 + picture as f32 * step).fract() - 0.5)
}

/// In place of an image, where there is none: every smaller number can be one, 0 as well.
const ALONE: u32 = u32::MAX;

/// So many views can go by how long they take.
const CLOCKS: usize = 16;

/// What of a scene is in a picture, for the card, in the order it is drawn.
struct Listed {
    things: u64,
    runs: Vec<Run>,
}

impl Listed {
    /// Draws all.
    fn draw(&self, p: &mut Painting, told: &Told, paints: &Paints) {
        for run in &self.runs {
            let things = self.things + run.start as u64 * size_of::<Thing>() as u64;
            let (paint, corners, spots) = match run.what {
                What::Outside => (&paints.outside, 36, None),
                What::Inside => (&paints.inside, 36, None),
                What::Mesh(Drawn { kind, corners, spots }) => {
                    let paint = match kind {
                        MeshKind::Triangles => &paints.triangles,
                        MeshKind::Lines => &paints.lines,
                        MeshKind::Dots => &paints.dots,
                    };
                    (paint, corners, spots)
                }
            };
            let (steps, times) = spots.unwrap_or((0, run.many));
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
    Outside,
    /// Recipes, the eye in their box.
    Inside,
    /// One mesh, in all of its places.
    Mesh(Drawn),
}

#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    kind: MeshKind,
    corners: u32,
    /// Where the places of its crowd are, and how many.
    spots: Option<(u64, u32)>,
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

    pub fn new(card: &Arc<Card>) -> Result<Viewer> {
        let (computes, solid, marks) = std::thread::scope(|s| {
            let computes = s.spawn(|| side_by_side(["sort", "finish"], |name| Compute::new(card, CODE, name)));
            let marks = s.spawn(|| Paints::marks(card));
            let solid = Look::new(card, false);
            (joined(computes), solid, joined(marks))
        });
        let ([sort, finish], solid, marks) = (computes?, solid?, marks?);
        card.save_programs();
        Ok(Viewer {
            card: card.clone(),
            sort,
            finish,
            solid,
            marks,
            thin: None,
            store: Buffer::new(card, 16 << 20, Memory::Card)?,
            used: 0,
            bodies: HashMap::new(),
            crowds: HashMap::new(),
            images: vec![],
            rough: vec![],
            clocks: Buffer::new(card, 16 * CLOCKS as u64, Memory::Card)?,
            waits: false,
        })
    }

    /// Whether objects are missing in the last picture, because the card is not done with them. Drawing again adds more.
    pub fn waits(&self) -> bool {
        self.waits
    }

    /// Forgets the pictures of all but the first so many views.
    pub fn keep_views(&mut self, many: usize) {
        self.images.truncate(many);
        self.rough.truncate(many);
    }

    /// The view's pictures are not what they should be: the next one is drawn anew.
    pub fn forget(&mut self, view: usize) {
        self.images
            .get_mut(view)
            .into_iter()
            .flatten()
            .for_each(|h| h.shows = None);
    }

    /// The last picture of a view.
    pub fn picture(&self, view: usize) -> Option<&Image> {
        self.images.get(view)?.last().map(|h| &h.done)
    }

    /// Draws a view, for [`Viewer::picture`]. It costs nothing while the picture would be the same as the last one of this size.
    pub fn draw(&mut self, work: &mut Work, view: usize, shown: &Shown, size: [u32; 2]) -> Result<()> {
        self.draw_part(work, view, shown, size, 0, 1)
    }

    /// Draws part `part` of `parts`, rows from the top down. The picture is whole after the last one, if all showed the same.
    pub fn draw_part(
        &mut self,
        work: &mut Work,
        view: usize,
        shown: &Shown,
        size: [u32; 2],
        part: u32,
        parts: u32,
    ) -> Result<()> {
        self.held(work, view, shown, size, |me, work, held| {
            let list = me.list(work, shown, size, false, rows(size, part, parts))?;
            held.gate = None;
            me.paint(work, shown, held, &list, part, parts)?;
            Ok(part + 1 == parts)
        })
    }

    /// Draws a view roughly first, and all of it only when that says it will take the card at most so many milliseconds. Else
    /// the picture is the rough one, larger. Nobody here knows which it was: the times of the two parts, named so, tell later.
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
            let list = me.list(work, shown, size, false, 0..size[1].max(1))?;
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
            me.pass(work, shown, [&color, &depth], &list, 0, 1, View::default())?;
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
            me.paint(work, shown, held, &list, 0, 1)?;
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
        self.keep(work, &shown.parts)?;
        if self.waits {
            return Ok(false);
        }
        let mut held = self.images[view].pop().expect("it is there");
        let size = held.color.size();
        if held.many == 0 {
            if held.mean.is_none() {
                held.mean = Some(Image::new(&self.card, size, Format::Light)?);
            }
            (held.many, held.hovered) = (1, 1);
            self.finish(work, &shown, &mut held, 1.0)?;
            held.gate = None; // the next ones are drawn whatever the clock says
        }
        let list = self.list(work, &shown, size, false, rows(size, part, parts))?;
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
                gate: None,
                mean: None,
                many: 0,
                hovered: 0,
                shows: None,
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
        } else {
            self.keep(work, &shown.parts)?;
            if shown.xray.is_some() && self.thin.is_none() {
                self.thin = Some(Look::new(&self.card, true)?);
                self.card.save_programs();
            }
            held.many = 0;
            let whole = draw(self, work, &mut held)?;
            held.shows = (whole && !self.waits).then(|| shown.clone());
        }
        self.images[view].push(held);
        Ok(())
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
            grid: u32::from(shown.grid) | u32::from(shown.axes) << 1 | u32::from(eye.flat && eye.side) << 2,
            ground: eye.at.map(|x| (-x * 1000.0) as f32),
            major: (eye.grid() * 10.0 * 1000.0) as f32,
            clear: shown.xray.unwrap_or(0.0),
            ..View::default()
        }
    }

    /// The bodies to draw in some rows. With `marks` only those that get a line around them.
    fn list(
        &self,
        work: &mut Work,
        shown: &Shown,
        size: [u32; 2],
        marks: bool,
        rows_now: Range<u32>,
    ) -> Result<Listed> {
        let eye = &shown.eye;
        let from_eye = |p: [f64; 3]| -> [f32; 3] { std::array::from_fn(|i| ((p[i] - eye.at[i]) * 1000.0) as f32) };
        let view = Self::view(shown, size.map(|s| s.max(1)));
        let View { right, up, back, .. } = view;
        let picked: HashSet<&Name> = shown.picked.iter().collect();
        let is_hover = |object: &Name| marks && shown.hover.as_ref() == Some(object);
        let (mut things, mut around) = (vec![], vec![]); // seen from outside, and with the eye in their box
        // in the order they come, or two in the same plane would flicker
        let (mut meshes, mut known) = (Vec::<(What, Vec<Thing>)>::new(), HashMap::new());
        for (object, placed) in shown
            .parts
            .all
            .iter()
            .filter(|p| !shown.hidden.contains(&p.object))
            .filter(|p| !marks || is_hover(&p.object) || shown.xray.is_none() && picked.contains(&p.object))
            .flat_map(|p| p.shape.bodies.iter().map(move |b| (p, b)))
        {
            let Placed { at, body, crowd, .. } = placed;
            let Some(field) = self.bodies.get(body) else { continue }; // it comes later
            let spots = match crowd {
                None => None,
                Some(crowd) => match self.crowds.get(&Arc::as_ptr(crowd)) {
                    Some((_, at)) => Some((*at, crowd.spots.len() as u32)),
                    None => continue,
                },
            };
            let at = from_eye(object.place.point(*at));
            let rows = |m: &Matrix| m.turn.map(|r| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0]);
            let (mut turn, there) = (rows(&object.place), rows(&object.back));
            let long: [f32; 3] = std::array::from_fn(|i| turn.iter().map(|r| r[i] * r[i]).sum::<f32>().sqrt());
            turn[0][3] = 1.0 / long.iter().fold(0f32, |a, b| a.max(*b));
            let unit = body.unit;
            let [low, high] = placed.bounds();
            let reach = (0..3)
                .map(|r| {
                    let side = |i: usize| turn[r][i].abs() * low[i].abs().max(high[i].abs());
                    (side(0) + side(1) + side(2)).powi(2)
                })
                .sum::<f32>()
                .sqrt();
            let dot = |a: [f32; 3]| (0..3).map(|i| a[i] * at[i]).sum::<f32>();
            let ahead = -dot(back);
            // out of the picture
            let half = |wide: f32| {
                if eye.flat {
                    view.spread * wide
                } else {
                    ahead.max(0.0) * view.spread * wide
                }
            };
            let slack = reach
                * (1.0
                    + if eye.flat {
                        0.0
                    } else {
                        view.spread * view.aspect.max(1.0)
                    });
            // without perspective, what is behind the eye is seen as well
            let begins = if eye.flat { -view.before } else { 0.0 };
            if ahead < begins - reach
                || dot(right).abs() > half(view.aspect) + slack
                || dot(up).abs() > half(1.0) + slack
            {
                continue;
            }
            let rgb = if shown.colors { object.color } else { [0.62, 0.62, 0.63] }.map(|x| (x * 255.0) as u32);
            let thing = Thing {
                field: *field,
                at,
                color: rgb[0] | rgb[1] << 8 | rgb[2] << 16,
                low,
                flags: u32::from(picked.contains(&object.object))
                    | u32::from(body.is_round()) << 1
                    | u32::from(shown.active.as_ref() == Some(&object.object)) << 2
                    | u32::from(is_hover(&object.object)) << 3,
                high,
                unit,
                turn,
                back: there,
            };
            if let Some(kind) = body.mesh_kind() {
                // a mesh with many corners isn't gone through for a strip that it doesn't reach
                let ends = [dot(up) - reach, dot(up) + reach].map(|high| {
                    let deep = if eye.flat {
                        [1.0; 2]
                    } else {
                        [ahead - reach, ahead + reach]
                    };
                    deep.map(|d| (1.0 - high / (d * view.spread)) * 0.5 * view.size[1])
                });
                let ends = ends.as_flattened();
                let end = |f: fn(f32, f32) -> f32| ends.iter().copied().reduce(f).expect("there are four");
                let close = !eye.flat && ahead <= reach;
                if close || end(f32::min) < rows_now.end as f32 + 1.0 && end(f32::max) > rows_now.start as f32 - 1.0 {
                    let drawn = What::Mesh(Drawn {
                        kind,
                        corners: body.many,
                        spots,
                    });
                    if shown.xray.is_some() {
                        things.push((ahead - reach, drawn, thing));
                        continue;
                    }
                    let mut new = || {
                        meshes.push((drawn, vec![]));
                        meshes.len() - 1
                    };
                    // many copies are told by their number, so only one object at a time has them
                    let i = if spots.is_some() {
                        new()
                    } else {
                        *known.entry(body).or_insert_with(new)
                    };
                    meshes[i].1.push(thing);
                }
                continue;
            }
            // the eye in its own space, with 2 mm to spare
            let own: [f32; 3] = std::array::from_fn(|r| 0.0 - (0..3).map(|i| there[r][i] * at[i]).sum::<f32>());
            let inside = |i: usize| low[i] - 2.0 / long[i] < own[i] && own[i] < high[i] + 2.0 / long[i];
            let inside = !eye.flat && (0..3).all(inside);
            if inside {
                around.push(thing);
            } else {
                things.push((ahead - reach, What::Outside, thing));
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
        let around = around.into_iter().map(|t| (What::Inside, t));
        let (mut list, mut runs) = (vec![], Vec::<Run>::new());
        for (what, thing) in meshes.chain(things).chain(around) {
            let same = |last: &Thing| match what {
                What::Mesh(drawn) => drawn.spots.is_none() && last.field.steps == thing.field.steps,
                _ => true,
            };
            match runs.last_mut() {
                Some(run) if run.what == what && list.last().is_some_and(same) => run.many += 1,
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
            runs,
        })
    }

    /// Draws part `part` of `parts` of a picture, and after the last one puts the lines around what is picked.
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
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
    fn finish(&self, work: &mut Work, shown: &Shown, held: &mut Held, share: f32) -> Result<()> {
        let size = held.color.size();
        let list = self.list(work, shown, size, true, 0..size[1])?;
        let some = !list.runs.is_empty();
        if some && held.marks.is_none() {
            held.marks = Some(Image::new(&self.card, size, Format::Color)?);
        }
        let marks = held.marks.as_ref().filter(|_| some);
        let View { most, rough, clock, .. } = held.gate.unwrap_or_default();
        let view = Self::view(shown, size);
        let view = View {
            from: held.color.number(),
            to: held.done.number(),
            grid: view.grid | u32::from(some) << 3,
            marks: marks.map_or(0, Image::number),
            shift: shift(held.many.saturating_sub(1)),
            share,
            hover_share: 1.0 / held.hovered.max(1) as f32,
            mean: held
                .mean
                .as_ref()
                .filter(|_| held.many > 0)
                .map_or(ALONE, Image::number),
            most,
            rough,
            clock,
            ..view
        };
        let told = Told {
            view: work.put(&[view])?,
            things: list.things,
            field: Field::default(),
        };
        if let Some(marks) = marks {
            work.paint(marks, None, Some([0.0; 4]), |p| list.draw(p, &told, &self.marks));
        }
        work.compute(&self.finish, &told, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
        Ok(())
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

    /// Sees to it that the card has every body.
    fn keep(&mut self, work: &mut Work, parts: &Parts) -> Result<()> {
        let bytes = |b: &Body| {
            let [steps, corners] = b.data().map(|d| d.len() as u64);
            let rest = if b.mesh_kind().is_some() {
                corners
            } else {
                b.cells.many() * Cells::BYTES
            };
            (steps, rest.next_multiple_of(16))
        };
        let spots = |c: &Crowd| (c.spots.len() * size_of_val(&c.spots[0])) as u64;
        // what the card doesn't have yet, and its bytes
        let new = |viewer: &Viewer| -> (Vec<Arc<Body>>, Vec<Arc<Crowd>>, u64) {
            let all = || parts.all.iter().flat_map(|p| &p.shape.bodies);
            let mut seen = HashSet::new();
            let bodies = all().map(|b| &b.body);
            let bodies: Vec<_> = bodies
                .filter(|b| !viewer.bodies.contains_key(*b) && seen.insert(*b))
                .cloned()
                .collect();
            let mut seen = HashSet::new();
            let crowds = all().filter_map(|b| b.crowd.as_ref());
            let crowds: Vec<_> = crowds
                .filter(|c| !viewer.crowds.contains_key(&Arc::as_ptr(c)) && seen.insert(Arc::as_ptr(c)))
                .cloned()
                .collect();
            let size = bodies.iter().map(|b| bytes(b).0 + bytes(b).1).sum::<u64>();
            let size = size + crowds.iter().map(|c| spots(c)).sum::<u64>();
            (bodies, crowds, size)
        };
        let (mut add, mut crowds, mut size) = new(self);
        self.waits = false;
        if add.is_empty() && crowds.is_empty() {
            return Ok(());
        }
        let mut seen = HashMap::new(); // before, so they must not go missing now
        if self.used + size > self.store.bytes() {
            // Full, mostly of what is long gone: start anew, with room for as much again.
            seen = std::mem::take(&mut self.bodies);
            self.crowds.clear();
            self.used = 0;
            (add, crowds, size) = new(self);
            if size * 2 > self.store.bytes() {
                self.store = Buffer::new(&self.card, size * 3, Memory::Card)?;
            }
        }
        let mut looks = 0;
        add.retain(|b| {
            let many = b.cells.many() * u64::from(b.many);
            let now = !b.sorts() || seen.contains_key(b) || looks < SORTS;
            looks += if now && b.sorts() { many } else { 0 };
            self.waits |= !now;
            now
        });
        size = add.iter().map(|b| bytes(b).0 + bytes(b).1).sum::<u64>() + crowds.iter().map(|c| spots(c)).sum::<u64>();
        let (start, base) = (self.used, self.store.address());
        let mut data = vec![0u8; size as usize];
        let mut sorts = vec![];
        for crowd in crowds {
            let rows: &[u8] = bytemuck::cast_slice(&crowd.spots);
            data[(self.used - start) as usize..][..rows.len()].copy_from_slice(rows);
            let known = (crowd.clone(), base + self.used);
            self.crowds.insert(Arc::as_ptr(&crowd), known);
            self.used += rows.len() as u64;
        }
        for body in add {
            let (steps, cells) = bytes(&body);
            let at = (self.used - start) as usize;
            let [first, second] = body.data();
            data[at..at + steps as usize].copy_from_slice(first);
            data[at + steps as usize..][..second.len()].copy_from_slice(second);
            let field = Field {
                steps: base + self.used,
                cells: base + self.used + steps,
                low: body.cells.low,
                size: body.cells.size,
                count: body.cells.count,
                many: body.many,
            };
            if body.sorts() {
                sorts.push(field);
            } else if body.mesh_kind().is_none() {
                // every step matters everywhere, after "nothing here yet"; without seams the value grows as the distance
                let cell = [(1u32 << body.many) - 1, 0, 0, 0, 1.0e6f32.to_bits(), 1.0f32.to_bits()];
                let all = &mut data[at + steps as usize..][..(body.cells.many() * Cells::BYTES) as usize];
                all.copy_from_slice(&bytemuck::cast_slice(&cell).repeat(body.cells.many() as usize));
            }
            self.used += steps + cells;
            self.bodies.insert(body, field);
        }
        let from = Buffer::of(&self.card, &data)?;
        work.copy(&from, 0, &self.store, start, size);
        for field in sorts {
            let told = Told {
                field,
                ..Told::default()
            };
            work.compute(&self.sort, &told, field.count.map(|c| c.div_ceil(4)));
        }
        Ok(())
    }
}
