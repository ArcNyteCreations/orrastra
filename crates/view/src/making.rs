// SPDX-License-Identifier: GPL-3.0-or-later
//! From a shape to what the card draws of it as it is: solids, joined and cut one after the other.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;

use orrastra_field::{
    Bend, Change, Contour, Edge, Ends, Join, Lean, Operation, Outline, Place, Point, Profile, Pulled, Recipe, Seam,
    SeamKind, Shape, ShapeKind, Solid, Spot, Step, Sweep,
};

use crate::body::{Round, RoundKind};
use crate::parts::MM;

/// Joined and cut one after the other. Nothing in it is ever empty.
pub(crate) type Group = Vec<Piece>;

/// Whether it is only solids beside each other, or into each other without a seam.
pub(crate) fn plain(group: &[Piece]) -> bool {
    group.iter().all(|p| p.join == Join::Add) && group.iter().skip(1).all(|p| p.seam.size == 0.0)
}

/// Makes one of all that are plain and of the same thing, for the card looks up many solids in one recipe quicker than in many.
fn gather(groups: Vec<Group>) -> Vec<Group> {
    let mut all: Vec<Group> = vec![];
    let mut first: HashMap<Option<u32>, usize> = HashMap::new();
    for mut group in groups {
        let solid = group.iter().all(|p| matches!(p.what, What::Solid(_)));
        if !solid || !plain(&group) {
            all.push(group);
            continue;
        }
        match first.entry(group[0].tag) {
            Entry::Occupied(known) => all[*known.get()].append(&mut group),
            Entry::Vacant(new) => {
                new.insert(all.len());
                all.push(group);
            }
        }
    }
    all
}

#[derive(Clone, Copy)]
pub(crate) struct Piece {
    pub what: What,
    pub at: [f64; 3],
    join: Join,
    seam: Edge,
    /// Which of [`Making::tags`] says what it is made of.
    pub tag: Option<u32>,
}

#[derive(Clone, Copy)]
pub(crate) enum What {
    Solid(Solid), // but for where it stands
    Round(Round),
    /// The number of a shape that the card can't draw as it is.
    Surface(usize),
}

impl Piece {
    pub fn step(&self, middle: [f64; 3]) -> Option<Step> {
        let What::Solid(mut solid) = self.what else { return None };
        // Without the last digits, so the same bolt in two places is the same body.
        solid.place.at = std::array::from_fn(|i| (((self.at[i] - middle[i]) * MM * 1e4).round() / 1e4) as f32);
        let (join, seam) = (self.join, self.seam);
        Some(Step { solid, join, seam })
    }
}

/// How many shapes one object is looked through for. A shape can be used twice by a shape that is used twice, and so on: far
/// more of it than [`Recipe::MOST`] would ever be drawn.
const VISITS: usize = 16 * Recipe::MOST;
const DEEPEST: usize = 200;

/// Finds out what the card can draw of a shape as it is, and what needs a mesh of its surface.
pub(crate) struct Making {
    left: usize,
    /// It is too much to look through.
    over: bool,
    /// A step in it is not here yet.
    pub partly: bool,
    points: Vec<Point>,
    /// What needs a mesh, and where that stands.
    pub surfaces: Vec<(Arc<Shape>, Spot)>,
    /// What the shape says its parts are made of.
    pub tags: Vec<Arc<str>>,
}

impl Making {
    /// All of these together are the shape.
    pub fn of(shape: &Arc<Shape>) -> (Making, Vec<Group>) {
        let mut making = Making {
            left: VISITS,
            over: false,
            partly: false,
            points: vec![],
            surfaces: vec![],
            tags: vec![],
        };
        let mut groups = making.groups(shape, &Spot::HERE, 0);
        if making.over {
            making.surfaces.clear();
            groups = making.surface(shape, &Spot::HERE);
        }
        (making, groups)
    }

    fn surface(&mut self, shape: &Arc<Shape>, spot: &Spot) -> Vec<Group> {
        self.surfaces.push((shape.clone(), *spot));
        let mut groups = alone(What::Surface(self.surfaces.len() - 1), spot.at);
        // One mesh is of one thing, that of its first part.
        let mut part = shape;
        let said = loop {
            part = match &part.kind {
                ShapeKind::Changed {
                    change: Change::Material(material),
                    ..
                } => break Some(material.name.as_str()),
                ShapeKind::Changed { of, .. } | ShapeKind::Placed(_, of) => of,
                ShapeKind::Joined { a, .. } => a,
                _ => break None,
            };
        };
        if let Some(said) = said {
            self.tag(&mut groups, said);
        }
        groups
    }

    /// Says what these are made of, where nothing nearer to them has.
    fn tag(&mut self, groups: &mut [Group], said: &str) {
        let known = self.tags.iter().position(|tag| **tag == *said);
        let tag = known.unwrap_or_else(|| {
            self.tags.push(said.into());
            self.tags.len() - 1
        }) as u32;
        let open = groups.iter_mut().flatten().filter(|p| p.tag.is_none());
        open.for_each(|p| p.tag = Some(tag));
    }

    fn groups(&mut self, shape: &Arc<Shape>, spot: &Spot, deep: usize) -> Vec<Group> {
        self.partly |= shape.partly;
        self.over |= self.left == 0 || deep == DEEPEST;
        if self.over {
            return vec![];
        }
        self.left -= 1;
        let (surfaces, points, tags) = (self.surfaces.len(), self.points.len(), self.tags.len());
        self.steps(shape, spot, deep).unwrap_or_else(|| {
            // one mesh of all of it, and none of what it is made of
            self.surfaces.truncate(surfaces);
            self.points.truncate(points);
            self.tags.truncate(tags);
            self.surface(shape, spot)
        })
    }

    /// None when the card has no steps for it.
    fn steps(&mut self, shape: &Shape, spot: &Spot, deep: usize) -> Option<Vec<Group>> {
        let mm = |x: f64| (x * spot.size * MM) as f32;
        let round = |at: [f64; 3], degrees, kind| {
            let there = spot.then(&Spot::new(at, degrees, 1.0));
            let axes = there.axes.map(|a| a.map(|x| x as f32));
            alone(What::Round(Round { axes, kind }), there.at)
        };
        Some(match &shape.kind {
            ShapeKind::Unknown => vec![],
            ShapeKind::Placed(at, _) if at.size <= 0.0 => vec![],
            ShapeKind::Placed(at, of) => self.groups(of, &spot.then(at), deep + 1),
            ShapeKind::Joined { a, b, how, seam } => return self.joined(a, b, *how, *seam, spot, deep),
            ShapeKind::Cone { at, degrees, size, .. } => round(*at, *degrees, RoundKind::Cone(size.map(mm))),
            ShapeKind::Torus { at, degrees, size } => round(*at, *degrees, RoundKind::Torus(size.map(mm))),
            ShapeKind::Pulled(pulled) => {
                let (what, at) = self.pulled(pulled, spot)?;
                alone(what, at)
            }
            ShapeKind::Sweep(sweep) => {
                let (what, at) = self.tube(sweep, spot)?;
                alone(what, at)
            }
            ShapeKind::Bevel(bevel) => {
                let (middle, points) = bevel.points(spot.size * MM);
                let (first, many) = (self.points.len() as u32, points.len() as u32);
                self.points.extend(points);
                let outline = Outline::Bevel { first, many };
                let solid = Solid {
                    outline,
                    ..solid(spot, 0.0)
                };
                alone(What::Solid(solid), spot.outside(middle))
            }
            ShapeKind::Changed { of, change } => match change {
                Change::Material(material) => {
                    let mut all = self.groups(of, spot, deep + 1);
                    self.tag(&mut all, &material.name);
                    all
                }
                Change::Inside(_) | Change::Coat => self.groups(of, spot, deep + 1),
                change => {
                    let spots = change.spots()?;
                    let mut all = vec![];
                    for one in spots.iter().filter(|one| one.size > 0.0) {
                        all.extend(self.groups(of, &spot.then(one), deep + 1));
                    }
                    gather(all)
                }
            },
            _ => return None,
        })
    }

    /// A round tube with a ball at each end.
    fn tube(&mut self, sweep: &Sweep, spot: &Spot) -> Option<(What, [f64; 3])> {
        let Profile::Round(radius) = sweep.profile else {
            return None;
        };
        if sweep.flat || sweep.closed || sweep.stops.len() < 2 || !sweep.middles.is_empty() {
            return None;
        }
        let mm = |x: f64| (x * spot.size * MM) as f32;
        let middle = sweep.stops[0].at;
        let first = self.points.len() as u32;
        self.points.extend(sweep.stops.iter().map(|stop| {
            let [x, y, z] = std::array::from_fn(|k| mm(stop.at[k] - middle[k]));
            [x, y, z, mm(radius * stop.size)]
        }));
        let outline = Outline::Tube {
            first,
            many: sweep.stops.len() as u32,
        };
        let solid = Solid {
            outline,
            ..solid(spot, 0.0)
        };
        Some((What::Solid(solid), spot.outside(middle)))
    }

    fn pulled(&mut self, pulled: &Pulled, spot: &Spot) -> Option<(What, [f64; 3])> {
        if pulled.lean != Lean::default() {
            return None;
        }
        let there = spot.then(&pulled.spot());
        let mm = |x: f64| (x * there.size * MM) as f32;
        let edge = |bend: Bend| Edge {
            size: mm(bend.size),
            flat: bend.flat,
        };
        let outline = match &pulled.outline {
            Contour::Circle => Outline::Circle,
            Contour::Box => Outline::Box,
            Contour::Sides(many) if *many <= 64 => Outline::Sides(*many),
            Contour::Sides(_) => return None,
            Contour::Drawn(points) => {
                let first = self.points.len() as u32;
                self.points
                    .extend(points.iter().map(|[x, y, bend]| [mm(*x), mm(*y), 0.0, *bend as f32]));
                Outline::Drawn {
                    first,
                    many: points.len() as u32,
                }
            }
        };
        let solid = Solid {
            outline,
            half: pulled.half.map(mm),
            corner: edge(pulled.corner),
            low: -mm(pulled.tall),
            high: mm(pulled.tall),
            low_edge: edge(pulled.low),
            high_edge: edge(pulled.high),
            wall: mm(pulled.wall),
            block: pulled.ends == Ends::Block,
            ..solid(&there, pulled.turn)
        };
        Some((What::Solid(solid), there.at))
    }

    fn joined(
        &mut self,
        a: &Arc<Shape>,
        b: &[Arc<Shape>],
        how: Operation,
        seam: Seam,
        spot: &Spot,
        deep: usize,
    ) -> Option<Vec<Group>> {
        if seam.kind == SeamKind::Drawn {
            return Some(self.groups(a, spot, deep + 1)); // the surface is as it was
        }
        let seam = Edge {
            size: (seam.size * spot.size * MM) as f32,
            flat: match seam.kind {
                SeamKind::Sharp | SeamKind::Round => false,
                SeamKind::Chamfer => true,
                _ => return None,
            },
        };
        let solid = |all: &[Group]| all.iter().flatten().all(|p| matches!(p.what, What::Solid(_)));
        let mut made = self.groups(a, spot, deep + 1);
        for b in b {
            let other = self.groups(b, spot, deep + 1);
            if how == Operation::Union && seam.size == 0.0 {
                made.extend(other);
                continue;
            }
            if !solid(&made) || !solid(&other) {
                return None;
            }
            match how {
                Operation::Union => made = seamed(made, other, seam)?,
                Operation::Subtract | Operation::Intersect => {
                    let cuts = other.concat();
                    let keeps = how == Operation::Intersect;
                    let join = if keeps { Join::Keep } else { Join::Cut };
                    // cut with one after the other, but kept only inside of one
                    let one = keeps || seam.size > 0.0;
                    if !other.iter().all(|g| plain(g)) || one && cuts.len() > 1 {
                        return None;
                    }
                    if keeps && cuts.is_empty() {
                        made.clear();
                    }
                    for group in &mut made {
                        group.extend(cuts.iter().map(|p| Piece { join, seam, ..*p }));
                        if group.len() > Recipe::MOST {
                            return None;
                        }
                    }
                }
            }
        }
        Some(gather(made))
    }

    /// These steps with the points they use.
    pub fn recipe(&self, steps: &[Step]) -> Recipe {
        let (mut steps, mut points) = (steps.to_vec(), vec![]);
        for step in &mut steps {
            if let Outline::Drawn { first, many } | Outline::Tube { first, many } | Outline::Bevel { first, many } =
                &mut step.solid.outline
            {
                let own = &self.points[*first as usize..][..*many as usize];
                *first = points.len() as u32;
                points.extend(own);
            }
        }
        Recipe { steps, points }
    }
}

/// Joins all of `a` to all of `b` with a seam. The seam of a few shapes together with another is all of their seams with it
/// together, so each two can be looked at alone.
fn seamed(a: Vec<Group>, b: Vec<Group>, seam: Edge) -> Option<Vec<Group>> {
    const MANY: usize = 64;
    let mut all = vec![];
    for (g, h) in a.iter().flat_map(|g| b.iter().map(move |h| (g, h))) {
        let (to, add) = if plain(h) && (!plain(g) || h.len() <= g.len()) {
            (g, h)
        } else {
            (h, g)
        };
        if !plain(add) || all.len() + add.len() > MANY || to.len() >= Recipe::MOST {
            return None;
        }
        for piece in add {
            let piece = Piece { seam, ..*piece };
            all.push(to.iter().copied().chain([piece]).collect());
        }
    }
    if a.is_empty() || b.is_empty() {
        all = [a, b].concat();
    }
    Some(all)
}

/// One that is joined to nothing.
fn alone(what: What, at: [f64; 3]) -> Vec<Group> {
    vec![vec![Piece {
        what,
        at,
        join: Join::Add,
        seam: Edge::SHARP,
        tag: None,
    }]]
}

/// One without a size, turned as this place is, and its outline by so many radians more.
fn solid(spot: &Spot, turn: f64) -> Solid {
    let [x, y, out] = spot.axes.map(|a| a.map(|x| x as f32));
    let place = Place {
        at: [0.0; 3],
        x,
        y,
        out,
    };
    Solid {
        place: if turn == 0.0 { place } else { place.turned(turn as f32) },
        outline: Outline::Box,
        half: [0.0; 2],
        corner: Edge::SHARP,
        low: 0.0,
        high: 0.0,
        low_edge: Edge::SHARP,
        high_edge: Edge::SHARP,
        wall: 0.0,
        copies: 1,
        spacing: 0.0,
        block: false,
    }
}

/// A long tube as many short ones, so the card can sort them into its cells and look at the near ones only.
pub(crate) fn shorter(step: Step) -> Vec<Step> {
    const LONG: u32 = 9; // points
    match step.solid.outline {
        Outline::Tube { first, many } if many > LONG && step.seam.size == 0.0 && step.join != Join::Keep => (0..many
            - 1)
            .step_by(LONG as usize - 1)
            .map(|i| {
                let (first, many) = (first + i, LONG.min(many - i));
                let outline = Outline::Tube { first, many };
                let solid = Solid { outline, ..step.solid };
                Step { solid, ..step }
            })
            .collect(),
        _ => vec![step],
    }
}

/// A plate with a hundred holes and a bevel showed blocks for seconds: each join too long for the card left a mesh to be made of every
/// shorter one in it, though only the whole is drawn.
#[test]
fn what_is_too_long_for_the_card_needs_one_mesh() {
    let new = |kind| Shape::new(kind, &"a".into());
    let solid = |i: usize| {
        let at = [0.3 * i as f64, 0.0, 0.0];
        new(ShapeKind::Cone {
            at,
            degrees: [0.0; 3],
            size: [0.6, 0.6, 0.5],
            off: [0.0; 3],
        })
    };
    let all = (1..2 * Recipe::MOST).fold(solid(0), |a, i| {
        let (b, how, seam) = (vec![solid(i)], Operation::Subtract, Seam::SHARP);
        new(ShapeKind::Joined { a, b, how, seam })
    });
    let (making, groups) = Making::of(&all);
    assert_eq!((making.surfaces.len(), groups.len()), (1, 1));
    assert!(Arc::ptr_eq(&making.surfaces[0].0, &all));
}
