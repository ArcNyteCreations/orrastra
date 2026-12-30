// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_field::Cells;
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, How, Image, Memory, Paint, Work};
use orrastra_scene::{Matrix, Name};

use crate::body::Body;
use crate::crowd::Crowd;
use crate::mesh::MeshKind;
use crate::parts::{Parts, Placed};

const CODE: Code = orrastra_gpu::code!("view");
const BEFORE: f32 = 1.0e5; // without perspective: how far before the eye a ray starts, in millimeters, as `Camera::ray`

/// Where the picture is taken from, in meters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub at: [f64; 3],
    /// To the right, up and back toward the person, each of length 1.
    pub axes: [[f64; 3]; 3],
    /// Half the picture's height: at distance 1, or everywhere without perspective.
    pub half: f64,
    pub flat: bool,
}

/// What a picture shows.
#[derive(Clone)]
pub struct Shown {
    pub parts: Parts,
    /// The objects with a line around them.
    pub picked: Arc<[Name]>,
    pub active: Option<Name>,
    pub eye: Eye,
    /// Each object in its own color.
    pub colors: bool,
    pub grid: bool,
}

impl Shown {
    pub fn same(&self, o: &Shown) -> bool {
        Arc::ptr_eq(&self.parts.all, &o.parts.all)
            && Arc::ptr_eq(&self.picked, &o.picked)
            && self.active == o.active
            && (self.eye, self.colors, self.grid) == (o.eye, o.colors, o.grid)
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
    _gap: [u32; 2],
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
    outside: Paint,
    inside: Paint,
    behind: Paint,
    triangles: Paint,
    lines: Paint,
    dots: Paint,
    store: Buffer,
    used: u64,
    /// What is in the store.
    bodies: HashMap<Arc<Body>, Field>,
    /// By where each lies in memory; it is kept, so nothing else gets its place.
    crowds: HashMap<*const Crowd, (Arc<Crowd>, u64)>,
    /// Of the last two sizes, the newest last: a window that is slow goes back and forth between them.
    images: Vec<Held>,
    /// Some bodies are not in the store yet.
    waits: bool,
}

/// A mesh in all of its places.
struct Drawn {
    kind: MeshKind,
    corners: u32,
    /// Where the card has the places of the copies, and how many.
    spots: Option<(u64, usize)>,
    things: Vec<Thing>,
}

struct Held {
    color: Image,
    depth: Image,
    done: Image,
    /// What `done` shows, if it is all there.
    shows: Option<Shown>,
}

/// So many looks at a step the sorting of new bodies may take for one picture: about 10 ms on a fast card. The other bodies
/// come with the next pictures, so a big scene that opens doesn't hold the window up.
const SORTS: u64 = 2_000_000;

impl Viewer {
    pub fn new(card: &Arc<Card>) -> Result<Viewer> {
        let how = How {
            into: Format::Color,
            over: false,
            sorts: true,
        };
        let paint = |corner, color| Paint::new(card, CODE, corner, color, how);
        Ok(Viewer {
            card: card.clone(),
            sort: Compute::new(card, CODE, "sort")?,
            finish: Compute::new(card, CODE, "finish")?,
            outside: paint("corner", "color")?,
            inside: paint("corner_inside", "color_inside")?,
            behind: paint("whole", "behind")?,
            triangles: paint("mesh_corner", "mesh_color")?,
            lines: paint("line_corner", "thin_color")?,
            dots: paint("dot_corner", "thin_color")?,
            store: Buffer::new(card, 16 << 20, Memory::Card)?,
            used: 0,
            bodies: HashMap::new(),
            crowds: HashMap::new(),
            images: vec![],
            waits: false,
        })
    }

    /// Whether objects are missing in the last picture, because the card is not done with them. Drawing again adds more.
    pub fn waits(&self) -> bool {
        self.waits
    }

    /// Draws, and gives the picture. It costs nothing while the picture would be the same as the last one of this size.
    pub fn draw(&mut self, work: &mut Work, shown: &Shown, size: [u32; 2]) -> Result<&Image> {
        self.draw_part(work, shown, size, 0, 1)
    }

    /// Draws part `part` of `parts`, rows from the top down. The picture is whole after the last one, if all showed the same.
    pub fn draw_part(
        &mut self,
        work: &mut Work,
        shown: &Shown,
        size: [u32; 2],
        part: u32,
        parts: u32,
    ) -> Result<&Image> {
        let size = size.map(|s| s.max(1));
        let known = self.images.iter().position(|i| i.color.size() == size);
        let mut held = if let Some(known) = known {
            self.images.remove(known)
        } else {
            let image = |format| Image::new(&self.card, size, format);
            Held {
                color: image(Format::Color)?,
                depth: image(Format::Depth)?,
                done: image(Format::Color)?,
                shows: None,
            }
        };
        self.images.drain(..self.images.len().saturating_sub(1));
        let there = held.shows.as_ref().is_some_and(|s| s.same(shown));
        if !there {
            self.keep(work, &shown.parts)?;
            self.paint(work, shown, &held, part, parts)?;
            held.shows = (part + 1 == parts && !self.waits).then(|| shown.clone());
        }
        self.images.push(held);
        Ok(&self.images.last().expect("just put there").done)
    }

    fn paint(&self, work: &mut Work, shown: &Shown, held: &Held, part: u32, parts: u32) -> Result<()> {
        let Held { color, depth, done, .. } = held;
        let size = color.size();
        let eye = &shown.eye;
        let from_eye = |p: [f64; 3]| -> [f32; 3] { std::array::from_fn(|i| ((p[i] - eye.at[i]) * 1000.0) as f32) };
        let [right, up, back] = eye.axes.map(|a| a.map(|x| x as f32));
        // The ground's lines are a meter, ten or a hundred apart, whatever leaves a few in the picture.
        let tall = if eye.flat {
            eye.half
        } else {
            eye.at[2].abs().max(0.05) * eye.half
        };
        let major = 1000.0 * 10f64.powf((tall * 2.0).log10().ceil().clamp(-3.0, 5.0));
        let view = View {
            right,
            aspect: size[0] as f32 / size[1] as f32,
            up,
            spread: (eye.half * if eye.flat { 1000.0 } else { 1.0 }) as f32,
            back,
            flat: eye.flat.into(),
            size: size.map(|s| s as f32),
            before: BEFORE,
            grid: shown.grid.into(),
            ground: from_eye([0.0; 3]),
            major: major as f32,
            from: color.number(),
            to: done.number(),
            ..View::default()
        };
        let picked: std::collections::HashSet<&Name> = shown.picked.iter().collect();
        let (mut things, mut around) = (vec![], vec![]); // seen from outside, and with the eye in their box
        let row = |part| (u64::from(size[1]) * u64::from(part) / u64::from(parts)) as u32;
        let rows_now = row(part)..row(part + 1);
        // in the order they come, or two in the same plane would flicker
        let (mut meshes, mut known) = (Vec::<Drawn>::new(), HashMap::new());
        for (object, placed) in shown
            .parts
            .all
            .iter()
            .flat_map(|p| p.shape.bodies.iter().map(move |b| (p, b)))
        {
            let Placed { at, body, crowd } = placed;
            let Some(field) = self.bodies.get(body) else { continue }; // it comes later
            let spots = crowd
                .as_ref()
                .map(|crowd| (self.crowds[&Arc::as_ptr(crowd)].1, crowd.spots.len()));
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
            if ahead < -reach || dot(right).abs() > half(view.aspect) + slack || dot(up).abs() > half(1.0) + slack {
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
                    | u32::from(shown.active.as_ref() == Some(&object.object)) << 2,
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
                    let mut new = || {
                        meshes.push(Drawn {
                            kind,
                            corners: body.many,
                            spots,
                            things: vec![],
                        });
                        meshes.len() - 1
                    };
                    // many copies are told by their number, so only one object at a time has them
                    let i = if spots.is_some() {
                        new()
                    } else {
                        *known.entry(body).or_insert_with(new)
                    };
                    meshes[i].things.push(thing);
                }
                continue;
            }
            // the eye in its own space, with 2 mm to spare
            let own: [f32; 3] = std::array::from_fn(|r| 0.0 - (0..3).map(|i| there[r][i] * at[i]).sum::<f32>());
            let inside = |i: usize| low[i] - 2.0 / long[i] < own[i] && own[i] < high[i] + 2.0 / long[i];
            let inside = !eye.flat && (0..3).all(inside);
            if inside { &mut around } else { &mut things }.push((ahead - reach, thing));
        }
        // the nearest first, so the card can skip most of what is hidden
        things.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (many, all) = (things.len() as u32, things.len() + around.len());
        let list: Vec<Thing> = things.into_iter().chain(around).map(|t| t.1).collect();
        let told = Told {
            view: work.put(&[view])?,
            things: work.put(&list)?,
            field: Field::default(),
        };
        // each once, in all of its places
        let meshes = meshes.into_iter().map(|drawn| {
            let (steps, times) = drawn.spots.unwrap_or((0, drawn.things.len()));
            let field = Field {
                steps,
                ..Field::default()
            };
            let things = work.put(&drawn.things)?;
            Ok((drawn, Told { things, field, ..told }, times as u32))
        });
        let meshes: Vec<_> = meshes.collect::<Result<_>>()?;
        let clear = (part == 0).then_some([0.0; 4]);
        work.paint(color, Some(depth), clear, |p| {
            p.only(rows_now);
            p.draw(&self.behind, &told, 3, 1);
            for (drawn, told, times) in &meshes {
                let program = match drawn.kind {
                    MeshKind::Triangles => &self.triangles,
                    MeshKind::Lines => &self.lines,
                    MeshKind::Dots => &self.dots,
                };
                p.draw(program, told, drawn.corners, *times);
            }
            if many > 0 {
                p.draw(&self.outside, &told, 36, many);
            }
            if all as u32 > many {
                let rest = Told {
                    things: told.things + u64::from(many) * size_of::<Thing>() as u64,
                    ..told
                };
                p.draw(&self.inside, &rest, 36, all as u32 - many);
            }
        });
        if part + 1 == parts {
            work.compute(&self.finish, &told, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
        }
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
            let mut seen = std::collections::HashSet::new();
            let bodies = all().map(|b| &b.body);
            let bodies: Vec<_> = bodies
                .filter(|b| !viewer.bodies.contains_key(*b) && seen.insert(*b))
                .cloned()
                .collect();
            let mut seen = std::collections::HashSet::new();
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
