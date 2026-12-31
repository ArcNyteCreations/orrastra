// SPDX-License-Identifier: GPL-3.0-or-later
//! What of a scene is drawn for one camera: of everything in the picture as much detail as its pixels can show. A page whose mesh
//! is nearer to the real surface than a pixel is drawn as it is; else the pages it stands for are, once the card has them.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_levels::{Group, Levels, MeshKind, Page, Spot};
use orrastra_scene::{Matrix, V3};
use orrastra_store::Sum;

use crate::body::Body;
use crate::meet::copy_place;
use crate::parts::{Look, MM};
use crate::pool::{AsItIs, Pool, Wanted, bytes_of};
use crate::viewer::{Eye, Field, Shown};

/// A mesh may be this many pixels away from the real surface.
const FINE: f64 = 0.5;
/// No more steps of [`Cut::STEP`] than this.
pub(crate) const COARSEST: u32 = 48;
/// More corners and draws than this take a fast card too long.
const CORNERS: u64 = 150_000_000;
const DRAWS: usize = 1 << 16;

/// How a view looks at things, in meters from the eye.
pub(crate) struct Sight {
    at: V3,
    right: V3,
    up: V3,
    back: V3,
    flat: bool,
    before: f64,
    /// Half the picture, at distance 1 with perspective.
    half: [f64; 2],
    /// So many pixels is a meter, at distance 1 with perspective.
    pixels: f64,
}

/// Where something round is in the picture, in meters.
#[derive(Clone, Copy)]
pub(crate) struct Seen {
    pub ahead: f64,
    pub up: f64,
    pub reach: f64,
    pub far: f64,
}

impl Sight {
    pub fn new(eye: &Eye, size: [u32; 2]) -> Sight {
        let [right, up, back] = eye.axes;
        let [w, h] = size.map(|s| f64::from(s.max(1)));
        Sight {
            at: eye.at,
            right,
            up,
            back,
            flat: eye.flat,
            before: eye.before,
            half: [eye.half * w / h, eye.half],
            pixels: h / (2.0 * eye.half),
        }
    }

    pub fn from_eye(&self, p: V3) -> V3 {
        std::array::from_fn(|k| p[k] - self.at[k])
    }

    /// Something that reaches so far around a place. None when none of it is in the picture.
    pub fn sees(&self, at: V3, reach: f64) -> Option<Seen> {
        let dot = |a: V3| (0..3).map(|k| a[k] * at[k]).sum::<f64>();
        let ahead = -dot(self.back);
        // without perspective, what is behind the eye is seen as well
        let begins = if self.flat { -self.before } else { 0.0 };
        if ahead < begins - reach {
            return None;
        }
        let up = dot(self.up);
        let out = |off: f64, half: f64| match self.flat {
            true => off.abs() > half + reach,
            false => off.abs() > ahead.max(0.0) * half + reach * (1.0 + half),
        };
        if out(dot(self.right), self.half[0]) || out(up, self.half[1]) {
            return None;
        }
        let far = dot(at).sqrt();
        Some(Seen { ahead, up, reach, far })
    }

    /// So many pixels a meter is at least at this distance, or anywhere nearer.
    fn pixels(&self, far: f64) -> f64 {
        if self.flat {
            self.pixels
        } else if far > 0.0 {
            self.pixels / far
        } else {
            f64::INFINITY
        }
    }
}

/// Something to draw.
pub(crate) struct Drawn {
    /// Which of [`Shown::parts`] it belongs to.
    pub part: u32,
    pub what: Drawing,
    /// Which of [`Cut::places`] it stands at, and how far from the eye, in millimeters.
    pub place: u32,
    pub at: [f32; 3],
    pub seen: Seen,
}

pub(crate) enum Drawing {
    Recipe(Arc<Body>, Field),
    Mesh(MeshDrawn),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct MeshDrawn {
    pub kind: MeshKind,
    /// Where its points and its corners are.
    pub points: u64,
    pub corners: u64,
    /// So many corners the card draws: a line and a dot are two triangles each.
    pub many: u32,
    /// Where its points stand before a copy is turned and moved, in millimeters.
    pub off: [f32; 3],
    /// Where the places of its copies are, and how many.
    pub spots: Option<(u64, u32)>,
}

/// Where the space of a thing is: from there to the world, and how much longer a length can get on the way.
struct Place {
    own: Matrix,
    much: f64,
    /// Which of [`Cut::places`].
    number: u32,
}

/// How much longer a length can get at most.
pub(crate) fn stretch(turn: &[V3; 3]) -> f64 {
    let dot = |i: usize, j: usize| turn.iter().map(|row| row[i] * row[j]).sum::<f64>().abs();
    let all = (0..3).map(|i| (0..3).map(|j| dot(i, j)).sum::<f64>());
    all.fold(0.0, f64::max).sqrt()
}

/// The middle of a box around a page, from the page's middle, and how far it reaches from there.
fn ball(page: &Page) -> (V3, f64) {
    let ends = |f: fn(f64, f64) -> f64| -> V3 {
        std::array::from_fn(|k| f(f64::from(page.low[k]), f64::from(page.high[k])) / 2.0)
    };
    let half = ends(|low, high| high - low);
    (ends(|low, high| low + high), half.iter().map(|x| x * x).sum::<f64>().sqrt())
}

pub(crate) struct Cut<'a> {
    pool: &'a mut Pool,
    sight: &'a Sight,
    /// A mesh may be so many pixels off.
    off: f64,
    /// Not more bytes than this.
    room: Option<u64>,
    bytes: u64,
    corners: u64,
    /// It is too much. What was gathered means nothing then.
    pub over: bool,
    pub draws: Vec<Drawn>,
    pub places: Vec<[V3; 3]>,
    wanted: HashMap<Sum, Wanted, std::hash::BuildHasherDefault<AsItIs>>,
    recipes: HashMap<Arc<Body>, f32>,
    part: u32,
    /// Without what hides the gaps between pages, for whoever sees through things.
    pub thin: bool,
}

impl<'a> Cut<'a> {
    /// When not all fits, meshes may be so many times farther from the real surface than they should, step by step.
    pub const STEP: f64 = 1.25;

    /// `coarse` is how many steps of [`Cut::STEP`]. Without `room` there is no limit.
    pub fn new(pool: &'a mut Pool, sight: &'a Sight, coarse: u32, room: Option<u64>) -> Cut<'a> {
        pool.cut += 1;
        Cut {
            pool,
            sight,
            off: FINE * Self::STEP.powi(coarse as i32),
            room,
            bytes: 0,
            corners: 0,
            over: false,
            draws: vec![],
            places: vec![],
            wanted: HashMap::default(),
            recipes: HashMap::new(),
            part: 0,
            thin: false,
        }
    }

    /// What it needs that the card doesn't have.
    pub fn wants(self) -> (Vec<Drawn>, Vec<[V3; 3]>, Vec<Wanted>) {
        let recipes = self.recipes.into_iter();
        let recipes = recipes.map(|(body, first)| Wanted::Recipe { body, first });
        (self.draws, self.places, self.wanted.into_values().chain(recipes).collect())
    }

    /// All of what is shown, or only the parts that `counts` says.
    pub fn all(&mut self, shown: &Shown, counts: impl Fn(&crate::Part) -> bool) {
        for (i, part) in shown.parts.all.iter().enumerate() {
            if shown.hidden.contains(&part.object) || !counts(part) {
                continue;
            }
            self.part = i as u32;
            for placed in &part.shape.bodies {
                if self.over {
                    return;
                }
                match &placed.look {
                    Look::Recipe(body, at) => self.recipe(body, &part.place, *at),
                    Look::Levels(levels, inner) => {
                        let own = inner.as_ref().map_or(part.place, |inner| part.place.of(inner));
                        self.levels(levels, own);
                    }
                }
            }
        }
    }

    fn recipe(&mut self, body: &Arc<Body>, place: &Matrix, at: V3) {
        let unit = f64::from(body.unit) / MM;
        let long = (0..3).map(|k| f64::from(body.low[k].abs().max(body.high[k].abs())).powi(2));
        let reach = long.sum::<f64>().sqrt() * unit * stretch(&place.turn);
        let at = self.sight.from_eye(place.point(at));
        let Some(seen) = self.sight.sees(at, reach) else { return };
        let Some(field) = self.pool.recipe(body, &mut self.bytes) else {
            let first = (reach / (seen.far - reach).max(1e-3)) as f32 * 1000.0;
            let known = self.recipes.entry(body.clone()).or_insert_with(|| {
                self.bytes += Wanted::Recipe {
                    body: body.clone(),
                    first,
                }
                .bytes();
                first
            });
            *known = known.max(first);
            self.check();
            return;
        };
        self.places.push(place.turn);
        self.push(Drawing::Recipe(body.clone(), field), self.places.len() as u32 - 1, at, seen);
        self.check();
    }

    fn levels(&mut self, levels: &Levels, own: Matrix) {
        if levels.pages.is_empty() {
            return;
        }
        let much = stretch(&own.turn);
        self.places.push(own.turn);
        let number = self.places.len() as u32 - 1;
        self.page(levels, 0, &Place { own, much, number }, true);
    }

    fn push(&mut self, what: Drawing, place: u32, at: V3, seen: Seen) {
        self.draws.push(Drawn {
            part: self.part,
            what,
            place,
            at: at.map(|x| (x * MM) as f32),
            seen,
        });
    }

    fn check(&mut self) {
        let over = |room| self.bytes > room || self.corners > CORNERS || self.draws.len() > DRAWS;
        self.over |= self.room.is_some_and(over);
    }

    /// Where a page lies on the card. When it isn't there it will be. `first` says how much that matters.
    fn there(&mut self, levels: &Levels, i: usize, first: f64) -> Option<u64> {
        let block = levels.block(i);
        let sum = block.sum();
        if let Some(at) = self.pool.page(&sum, &mut self.bytes) {
            return Some(at);
        }
        self.want(levels, i, first, false);
        None
    }

    fn want(&mut self, levels: &Levels, i: usize, first: f64, spots: bool) {
        let block = levels.block(i);
        let sum = block.sum();
        if self.pool.is_lost(&sum) {
            return;
        }
        let bytes = &mut self.bytes;
        let known = self.wanted.entry(sum).or_insert_with(|| {
            *bytes += if spots { 0 } else { bytes_of(levels, i) };
            Wanted::Page {
                block: block.clone(),
                page: levels.pages[i],
                first: 0.0,
                spots: false,
            }
        });
        if let Wanted::Page { first: f, spots: s, .. } = known {
            (*f, *s) = (f.max(first as f32), *s || spots);
        }
    }

    fn seen(&self, page: &Page, place: &Place) -> Option<(Seen, V3)> {
        let (middle, reach) = ball(page);
        let at = self.sight.from_eye(place.own.point(page.middle));
        let to = place.own.way(middle);
        let seen = self.sight.sees(std::array::from_fn(|k| at[k] + to[k]), reach * place.much)?;
        Some((seen, at))
    }

    /// A page and all it stands for. Without `draw` something coarser is drawn for it, and it only says what it needs.
    fn page(&mut self, levels: &Levels, i: usize, place: &Place, draw: bool) {
        if self.over {
            return;
        }
        let page = &levels.pages[i];
        let Some((seen, at)) = self.seen(page, place) else { return };
        let pixels = place.much * self.sight.pixels(seen.far - seen.reach);
        // so many pixels its mesh is off
        let off = f64::from(page.error) * pixels;
        let first = seen.reach / (seen.far - seen.reach).max(1e-3) * 1000.0;
        let Some(there) = self.there(levels, i, first) else {
            self.check();
            if page.error > 0.0 && off > self.off {
                for finer in page.finer() {
                    self.page(levels, finer, place, false);
                }
            }
            return;
        };
        self.check();
        if page.error == 0.0 || off <= self.off {
            if draw {
                self.draw(page, there, None, [0.0; 3], place.number, at, seen);
            }
            return;
        }
        if page.copies > 0 {
            self.copies(levels, i, there, place, (seen, at), draw);
            return;
        }
        let mut all = true;
        for finer in page.finer() {
            if let Some((seen, _)) = self.seen(&levels.pages[finer], place) {
                let first = seen.reach / (seen.far - seen.reach).max(1e-3) * 1000.0;
                all &= self.there(levels, finer, first).is_some();
            }
        }
        if draw && !all {
            self.draw(page, there, None, [0.0; 3], place.number, at, seen);
        }
        for finer in page.finer() {
            self.page(levels, finer, place, draw && all);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, page: &Page, there: u64, spots: Option<(u64, u32)>, off: V3, place: u32, at: V3, seen: Seen) {
        for mesh in page.meshes() {
            let many = match mesh.kind {
                MeshKind::Triangles if self.thin => mesh.many_corners - page.hem,
                MeshKind::Triangles => mesh.many_corners,
                kind => mesh.many_corners / kind as u32 * 6,
            };
            self.corners += u64::from(many) * spots.map_or(1, |(_, many)| u64::from(many));
            let what = Drawing::Mesh(MeshDrawn {
                kind: mesh.kind,
                points: there + mesh.points,
                corners: there + mesh.corners,
                many,
                off: off.map(|x| (x * MM) as f32),
                spots,
            });
            self.push(what, place, at, seen);
        }
    }

    /// The copies that a page lists.
    fn copies(&mut self, levels: &Levels, i: usize, there: u64, place: &Place, (seen, at): (Seen, V3), draw: bool) {
        let page = &levels.pages[i];
        let groups = self.pool.groups(&levels.block(i).sum());
        let mut all = true;
        let first = seen.reach / (seen.far - seen.reach).max(1e-3) * 1000.0;
        for group in &groups {
            let thing = &levels.things[group.thing as usize];
            all &= thing.pages.is_empty() || self.there(thing, 0, first).is_some();
        }
        if draw && !all {
            self.draw(page, there, None, [0.0; 3], place.number, at, seen);
        }
        let draw = draw && all;
        for group in &groups {
            if self.over {
                return;
            }
            let thing = &*levels.things[group.thing as usize];
            if thing.pages.is_empty() {
                continue;
            }
            let near = seen.far - seen.reach;
            let much = place.much * f64::from(group.stretch);
            let pixels = much * self.sight.pixels(near);
            let is_fine = f64::from(thing.pages[0].error) * pixels <= self.off;
            // all of them are about as far away, so one choice fits all
            let alike = self.sight.flat || seen.far + seen.reach <= 2.0 * near;
            if is_fine || alike && self.is_plain(thing, 0, pixels) {
                let spots = there + page.spots() + u64::from(group.first) * size_of::<Spot>() as u64;
                let spots = (spots, group.many);
                self.alike(thing, 0, pixels, spots, place.number, (seen, at), draw);
            } else {
                self.each(levels, i, there, group, place, (seen, at), draw);
            }
        }
    }

    /// Whether a thing can be drawn as finely as needed without looking at the copies in it.
    fn is_plain(&self, thing: &Levels, i: usize, pixels: f64) -> bool {
        let page = &thing.pages[i];
        f64::from(page.error) * pixels <= self.off
            || page.copies == 0 && page.finer().all(|finer| self.is_plain(thing, finer, pixels))
    }

    /// The same pages of a thing for many copies at once.
    #[allow(clippy::too_many_arguments)]
    fn alike(
        &mut self,
        thing: &Levels,
        i: usize,
        pixels: f64,
        spots: (u64, u32),
        place: u32,
        (seen, at): (Seen, V3),
        draw: bool,
    ) {
        let page = &thing.pages[i];
        let off = f64::from(page.error) * pixels;
        let there = self.there(thing, i, seen.reach / (seen.far - seen.reach).max(1e-3) * 1000.0);
        self.check();
        if self.over {
            return;
        }
        let is_fine = off <= self.off;
        let mut all = true;
        if !is_fine {
            for finer in page.finer() {
                all &= self.there(thing, finer, off).is_some();
            }
        }
        if draw && (is_fine || !all)
            && let Some(there) = there
        {
            let root = &thing.pages[0].middle;
            let from_root = std::array::from_fn(|k| page.middle[k] - root[k]);
            self.draw(page, there, Some(spots), from_root, place, at, seen);
        }
        if !is_fine {
            for finer in page.finer() {
                self.alike(thing, finer, pixels, spots, place, (seen, at), draw && all);
            }
        }
    }

    /// Copies one by one: those that need no more than the first page of their thing are drawn together, the others get their own.
    #[allow(clippy::too_many_arguments)]
    fn each(
        &mut self,
        levels: &Levels,
        i: usize,
        there: u64,
        group: &Group,
        place: &Place,
        (seen, at): (Seen, V3),
        draw: bool,
    ) {
        let page = &levels.pages[i];
        let thing = &*levels.things[group.thing as usize];
        let root = &thing.pages[0];
        let address = |first: u32| there + page.spots() + u64::from(first) * size_of::<Spot>() as u64;
        let Some(root_there) = self.there(thing, 0, 1.0) else { return };
        let Some(spots) = self.pool.spots(&levels.block(i).sum()) else {
            self.want(levels, i, 1e6, true);
            if draw {
                let all = Some((address(group.first), group.many));
                self.draw(root, root_there, all, [0.0; 3], place.number, at, seen);
            }
            return;
        };
        let much = place.much * f64::from(group.stretch);
        let (middle, reach) = ball(root);
        let mut begins = None; // from where on copies are drawn together, and whether one of them is seen
        for j in group.first..group.first + group.many {
            let spot = spots[j as usize].map(|row| row.map(f64::from));
            let own: V3 = std::array::from_fn(|r| {
                (0..3).map(|k| spot[r][k] * middle[k]).sum::<f64>() + spot[r][3] / MM
            });
            let to = place.own.way(own);
            let sees = self.sight.sees(std::array::from_fn(|k| at[k] + to[k]), reach * much);
            let is_fine = |seen: &Seen| {
                f64::from(root.error) * much * self.sight.pixels(seen.far - seen.reach) <= self.off
            };
            if sees.as_ref().is_none_or(is_fine) {
                let (_, any) = begins.get_or_insert((j, false));
                *any |= sees.is_some();
                continue;
            }
            if let Some((first, true)) = begins.take()
                && draw
            {
                let some = Some((address(first), j - first));
                self.draw(root, root_there, some, [0.0; 3], place.number, at, seen);
            }
            let inner = copy_place(page, &spots[j as usize], thing);
            let own = place.own.of(&inner);
            self.places.push(own.turn);
            let number = self.places.len() as u32 - 1;
            let much = stretch(&own.turn);
            self.page(thing, 0, &Place { own, much, number }, draw);
            if self.over {
                return;
            }
        }
        if let Some((first, true)) = begins
            && draw
        {
            let some = Some((address(first), group.first + group.many - first));
            self.draw(root, root_there, some, [0.0; 3], place.number, at, seen);
        }
    }
}
