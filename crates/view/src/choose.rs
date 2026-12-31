// SPDX-License-Identifier: GPL-3.0-or-later
//! What of a scene is drawn for one camera: of everything in the picture as much detail as its pixels can show. A patch whose mesh
//! is nearer to the real surface than a pixel is drawn as it is; else the patches it stands for are, once the card has them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use orrastra_levels::{Group, Levels, MeshKind, Patch, Spot};
use orrastra_scene::{Matrix, Turn, V3};
use orrastra_store::Sum;

use crate::body::Body;
use crate::meet::copy_place;
use crate::parts::{Look, MM};
use crate::pool::{AsItIs, Pool, Wanted, bytes_of};
use crate::viewer::{Eye, Field, Shown};

/// A mesh may be this many pixels away from the real surface.
const FINE: f64 = 0.5;
/// No more steps of [`Chooser::STEP`] than this.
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
    /// Nothing of it is nearer to the eye than this.
    pub near: f64,
}

impl Seen {
    /// How much it counts that it is there: how large it is in the picture.
    fn first(&self) -> f64 {
        self.reach / self.near.max(1e-3)
    }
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

    /// From the eye to a place.
    pub fn way_to(&self, p: V3) -> V3 {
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
        let near = (dot(at).sqrt() - reach).max(0.0);
        Some(Seen { ahead, up, reach, near })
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
    /// Which of [`Chosen::places`] it stands at, and how far from the eye, in millimeters.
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
    pub spots: Option<(Spots, u32)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Spots {
    /// On the card, in the patch that lists them.
    There(u64),
    /// From here on in [`Chosen::spots`].
    New(u32),
}

/// What is to be drawn.
pub(crate) struct Chosen {
    pub draws: Vec<Drawn>,
    pub places: Vec<Turn>,
    /// Places of copies that are drawn differently than others beside them.
    pub spots: Vec<Spot>,
    /// Some shapes are plainer than one can see.
    pub plain: bool,
    /// See [`Chooser::new`].
    pub coarse: u32,
}

/// Where the space of a thing is: from there to the world, and how much longer a length can get on the way.
struct Place {
    own: Matrix,
    much: f64,
    /// Where the eye is there, and how much shorter a length can get at most on the way.
    eye: V3,
    least: f64,
    /// Which of [`Chosen::places`].
    number: u32,
}

/// How much longer a length can get at most.
pub(crate) fn stretch(turn: &[V3; 3]) -> f64 {
    let dot = |i: usize, j: usize| turn.iter().map(|row| row[i] * row[j]).sum::<f64>().abs();
    let all = (0..3).map(|i| (0..3).map(|j| dot(i, j)).sum::<f64>());
    all.fold(0.0, f64::max).sqrt()
}

/// The middle of a box around a patch, from the patch's middle, and how far it reaches from there.
fn ball(patch: &Patch) -> (V3, f64) {
    let ends = |f: fn(f64, f64) -> f64| -> V3 {
        std::array::from_fn(|k| f(f64::from(patch.low[k]), f64::from(patch.high[k])) / 2.0)
    };
    let half = ends(|low, high| high - low);
    (
        ends(|low, high| low + high),
        half.iter().map(|x| x * x).sum::<f64>().sqrt(),
    )
}

pub(crate) struct Chooser<'a> {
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
    /// And that is for want of the card's memory, not because it would take too long to draw.
    pub is_full: bool,
    chosen: Chosen,
    wanted: HashMap<Sum, Wanted, std::hash::BuildHasherDefault<AsItIs>>,
    recipes: HashMap<Arc<Body>, f32>,
    part: u32,
    /// Without what hides the gaps between patches, for whoever sees through things.
    pub thin: bool,
}

impl<'a> Chooser<'a> {
    /// When not all fits, meshes may be so many times farther from the real surface than they should, step by step.
    pub const STEP: f64 = 1.25;

    /// `coarse` is how many steps of [`Chooser::STEP`]. Without `room` there is no limit.
    pub fn new(pool: &'a mut Pool, sight: &'a Sight, coarse: u32, room: Option<u64>) -> Chooser<'a> {
        pool.choice += 1;
        Chooser {
            pool,
            sight,
            off: if coarse < COARSEST {
                FINE * Self::STEP.powi(coarse as i32)
            } else {
                f64::INFINITY
            },
            room,
            bytes: 0,
            corners: 0,
            over: false,
            is_full: false,
            chosen: Chosen {
                draws: vec![],
                places: vec![],
                spots: vec![],
                plain: false,
                coarse,
            },
            wanted: HashMap::default(),
            recipes: HashMap::new(),
            part: 0,
            thin: false,
        }
    }

    /// What to draw, and what it needs that the card doesn't have.
    pub fn done(self) -> (Chosen, Vec<Wanted>) {
        let recipes = self.recipes.into_iter();
        let recipes = recipes.map(|(body, first)| Wanted::Recipe { body, first });
        (self.chosen, self.wanted.into_values().chain(recipes).collect())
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
        let at = self.sight.way_to(place.point(at));
        let Some(seen) = self.sight.sees(at, reach) else { return };
        let Some(field) = self.pool.recipe(body, &mut self.bytes) else {
            let first = seen.first() as f32;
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
        self.chosen.places.push(place.turn);
        self.push(
            Drawing::Recipe(body.clone(), field),
            self.chosen.places.len() as u32 - 1,
            at,
            seen,
        );
        self.check();
    }

    fn levels(&mut self, levels: &Levels, own: Matrix) {
        if levels.patches.is_empty() {
            return;
        }
        if let Some(place) = self.place(own) {
            self.patch(levels, 0, &place, true);
        }
    }

    /// None for one that is flat: there is nothing to see.
    fn place(&mut self, own: Matrix) -> Option<Place> {
        let back = own.back()?;
        self.chosen.places.push(own.turn);
        Some(Place {
            much: stretch(&own.turn),
            eye: back.point(self.sight.at),
            least: 1.0 / stretch(&back.turn),
            number: self.chosen.places.len() as u32 - 1,
            own,
        })
    }

    fn push(&mut self, what: Drawing, place: u32, at: V3, seen: Seen) {
        self.chosen.draws.push(Drawn {
            part: self.part,
            what,
            place,
            at: at.map(|x| (x * MM) as f32),
            seen,
        });
    }

    fn check(&mut self) {
        let Some(room) = self.room else { return };
        self.is_full |= self.bytes > room;
        self.over |= self.is_full || self.corners > CORNERS || self.chosen.draws.len() > DRAWS;
    }

    /// Whether nobody sees that the mesh of a patch is not the real surface, where a meter is so many pixels.
    fn is_fine(&mut self, patch: &Patch, pixels: f64) -> bool {
        let off = f64::from(patch.error) * pixels;
        let is_fine = patch.is_all() || off <= self.off;
        self.chosen.plain |= is_fine && !patch.is_all() && off > FINE;
        is_fine
    }

    /// Where a patch lies on the card. When it isn't there it will be. `first` says how much that matters.
    fn there(&mut self, levels: &Levels, i: usize, first: f64) -> Option<u64> {
        let block = levels.block(i);
        if let Some(at) = self.pool.patch(block, &mut self.bytes) {
            return Some(at);
        }
        self.want(levels, i, first, false);
        None
    }

    fn want(&mut self, levels: &Levels, i: usize, first: f64, spots: bool) {
        let block = levels.block(i);
        let sum = block.sum();
        if block.is_lost() {
            return;
        }
        let bytes = &mut self.bytes;
        let known = self.wanted.entry(sum).or_insert_with(|| {
            *bytes += if spots { 0 } else { bytes_of(levels, i) };
            Wanted::Patch {
                block: block.clone(),
                patch: levels.patches[i],
                first: 0.0,
                spots: false,
            }
        });
        if let Wanted::Patch { first: f, spots: s, .. } = known {
            (*f, *s) = (f.max(first as f32), *s || spots);
        }
    }

    fn seen(&self, patch: &Patch, place: &Place) -> Option<(Seen, V3)> {
        let (middle, reach) = ball(patch);
        let at = self.sight.way_to(place.own.point(patch.middle));
        let to = place.own.way(middle);
        let mut seen = self
            .sight
            .sees(std::array::from_fn(|k| at[k] + to[k]), reach * place.much)?;
        // the eye may well be in the ball around a wide ground, and still far from the ground
        let beside = (0..3).map(|k| {
            let eye = place.eye[k] - patch.middle[k];
            (eye - f64::from(patch.high[k]))
                .max(f64::from(patch.low[k]) - eye)
                .max(0.0)
        });
        seen.near = seen.near.max(beside.map(|x| x * x).sum::<f64>().sqrt() * place.least);
        Some((seen, at))
    }

    /// A patch and all it stands for. Without `draw` something coarser is drawn for it, and it only says what it needs.
    fn patch(&mut self, levels: &Levels, i: usize, place: &Place, draw: bool) {
        if self.over {
            return;
        }
        let patch = &levels.patches[i];
        let Some((seen, at)) = self.seen(patch, place) else {
            return;
        };
        let pixels = place.much * self.sight.pixels(seen.near);
        let is_fine = self.is_fine(patch, pixels);
        let first = seen.first();
        let Some(there) = self.there(levels, i, first) else {
            self.check();
            if !is_fine {
                for finer in patch.finer() {
                    self.patch(levels, finer, place, false);
                }
            }
            return;
        };
        self.check();
        if is_fine {
            if draw {
                self.draw(patch, there, None, [0.0; 3], place.number, at, seen);
            }
            return;
        }
        if patch.copies > 0 {
            self.copies(levels, i, there, place, (seen, at), draw);
            return;
        }
        let mut all = true;
        for finer in patch.finer() {
            if let Some((seen, _)) = self.seen(&levels.patches[finer], place) {
                let first = seen.first();
                all &= self.there(levels, finer, first).is_some();
            }
        }
        if draw && !all {
            self.draw(patch, there, None, [0.0; 3], place.number, at, seen);
        }
        for finer in patch.finer() {
            self.patch(levels, finer, place, draw && all);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        patch: &Patch,
        there: u64,
        spots: Option<(Spots, u32)>,
        off: V3,
        place: u32,
        at: V3,
        seen: Seen,
    ) {
        for mesh in patch.meshes() {
            let many = match mesh.kind {
                MeshKind::Triangles if self.thin => mesh.many_corners - patch.hem,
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

    /// The copies that a patch lists.
    fn copies(&mut self, levels: &Levels, i: usize, there: u64, place: &Place, (seen, at): (Seen, V3), draw: bool) {
        let patch = &levels.patches[i];
        let groups = self.pool.groups(&levels.block(i).sum());
        let mut all = true;
        let first = seen.first();
        for group in &groups {
            let thing = &levels.things[group.thing as usize];
            all &= thing.patches.is_empty() || self.there(thing, 0, first).is_some();
        }
        if draw && !all {
            self.draw(patch, there, None, [0.0; 3], place.number, at, seen);
        }
        let draw = draw && all;
        for group in &groups {
            if self.over {
                return;
            }
            let thing = &*levels.things[group.thing as usize];
            if thing.patches.is_empty() {
                continue;
            }
            let much = place.much * f64::from(group.stretch);
            let pixels = much * self.sight.pixels(seen.near);
            let is_fine = self.is_fine(&thing.patches[0], pixels);
            // all of them are about as far away, so one choice fits all
            let alike = self.sight.flat || 2.0 * seen.reach <= seen.near;
            if is_fine || alike && self.is_plain(thing, 0, pixels) {
                let spots = there + patch.spots() + u64::from(group.first) * size_of::<Spot>() as u64;
                let spots = (Spots::There(spots), group.many);
                self.alike(thing, 0, pixels, spots, place.number, (seen, at), draw);
            } else {
                self.each(levels, i, there, group, place, (seen, at), draw);
            }
        }
    }

    /// Whether a thing can be drawn as finely as needed without looking at the copies in it.
    fn is_plain(&mut self, thing: &Levels, i: usize, pixels: f64) -> bool {
        let patch = &thing.patches[i];
        self.is_fine(patch, pixels)
            || patch.copies == 0 && patch.finer().all(|finer| self.is_plain(thing, finer, pixels))
    }

    /// The same patches of a thing for many copies at once.
    #[allow(clippy::too_many_arguments)]
    fn alike(
        &mut self,
        thing: &Levels,
        i: usize,
        pixels: f64,
        spots: (Spots, u32),
        place: u32,
        (seen, at): (Seen, V3),
        draw: bool,
    ) {
        let patch = &thing.patches[i];
        let is_fine = self.is_fine(patch, pixels);
        let there = self.there(thing, i, seen.first());
        self.check();
        if self.over {
            return;
        }
        let mut all = true;
        if !is_fine {
            for finer in patch.finer() {
                all &= self.there(thing, finer, seen.first()).is_some();
            }
        }
        if draw
            && (is_fine || !all)
            && let Some(there) = there
        {
            let root = &thing.patches[0].middle;
            let from_root = std::array::from_fn(|k| patch.middle[k] - root[k]);
            self.draw(patch, there, Some(spots), from_root, place, at, seen);
        }
        if !is_fine {
            for finer in patch.finer() {
                self.alike(thing, finer, pixels, spots, place, (seen, at), draw && all);
            }
        }
    }

    /// Copies one by one, as each is another way off. Those that need the same patch of their thing are drawn together.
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
        let patch = &levels.patches[i];
        let thing = &*levels.things[group.thing as usize];
        let root = &thing.patches[0];
        let Some(root_there) = self.there(thing, 0, 1.0) else {
            return;
        };
        let Some(spots) = self.pool.spots(&levels.block(i).sum()) else {
            self.want(levels, i, 1e6, true);
            if draw {
                let first = there + patch.spots() + u64::from(group.first) * size_of::<Spot>() as u64;
                let all = Some((Spots::There(first), group.many));
                self.draw(root, root_there, all, [0.0; 3], place.number, at, seen);
            }
            return;
        };
        let much = place.much * f64::from(group.stretch);
        let (middle, reach) = ball(root);
        // by patch of the thing
        let mut together: BTreeMap<usize, Vec<Spot>> = BTreeMap::new();
        for spot in &spots[group.first as usize..][..group.many as usize] {
            let row = |r: usize| (0..3).map(|k| f64::from(spot[r][k]) * middle[k]).sum::<f64>();
            let to = place
                .own
                .way(std::array::from_fn(|r| row(r) + f64::from(spot[r][3]) / MM));
            let Some(seen) = self.sight.sees(std::array::from_fn(|k| at[k] + to[k]), reach * much) else {
                continue;
            };
            let pixels = much * self.sight.pixels(seen.near);
            // with the eye close by, the box of one says more than the ball around it
            if seen.near > 0.0 && self.is_plain(thing, 0, pixels) {
                self.gather(thing, 0, pixels, seen, draw.then_some(spot), &mut together);
            } else {
                let own = place.own.of(&copy_place(patch, spot, thing));
                if let Some(place) = self.place(own) {
                    self.patch(thing, 0, &place, draw);
                }
            }
            if self.over {
                return;
            }
        }
        for (i, spots) in together {
            let there = self.there(thing, i, 1.0).expect("it was just there");
            let some = (Spots::New(self.chosen.spots.len() as u32), spots.len() as u32);
            self.chosen.spots.extend(spots);
            let from_root = std::array::from_fn(|k| thing.patches[i].middle[k] - root.middle[k]);
            self.draw(&thing.patches[i], there, Some(some), from_root, place.number, at, seen);
        }
        self.check();
    }

    /// Adds a copy to the patches of its thing that it is drawn with.
    fn gather(
        &mut self,
        thing: &Levels,
        i: usize,
        pixels: f64,
        seen: Seen,
        spot: Option<&Spot>,
        together: &mut BTreeMap<usize, Vec<Spot>>,
    ) {
        let patch = &thing.patches[i];
        let is_fine = self.is_fine(patch, pixels);
        let first = seen.first();
        let is_there = self.there(thing, i, first).is_some();
        let mut all = true;
        if !is_fine {
            for finer in patch.finer() {
                all &= self.there(thing, finer, first).is_some();
            }
        }
        self.check();
        if is_there
            && (is_fine || !all)
            && let Some(spot) = spot
        {
            together.entry(i).or_default().push(*spot);
        }
        if !is_fine {
            for finer in patch.finer() {
                self.gather(thing, finer, pixels, seen, spot.filter(|_| all), together);
            }
        }
    }
}
