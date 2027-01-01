// SPDX-License-Identifier: GPL-3.0-or-later
//! The card finds the same surface through its cells as working out every step does. This is what keeps a cut from
//! vanishing, or an edge from getting soft, when only a few steps are looked at.

#[allow(dead_code)]
mod dice;
#[allow(dead_code)]
mod edges;

use std::sync::Arc;
use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use orrastra_field::outline;
use orrastra_field::{Cells, Edge, Join, Outline, Place, Point, Recipe, Solid, Step, V3, add, dot, scale, sub, unit};
use orrastra_gpu::{Buffer, Card, Code, Compute, Memory, Turns};

const CODE: Code = orrastra_gpu::code!("card_pieces");
const RAYS: usize = 4000;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Told {
    steps: u64,
    cells: u64,
    low: V3,
    size: f32,
    count: [u32; 3],
    many: u32,
    rays: u64,
    met: u64,
    all: u32,
    /// How much wider a ray gets with each millimeter, as a pixel does.
    cone: f32,
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Met {
    far: f32,
    normal: V3,
    step: u32,
}

/// Numbers that are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, least: f32, most: f32) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        least + (most - least) * ((self.0 >> 40) as f32 / (1u64 << 24) as f32)
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.roll(0.0, n as f32) < 1.0
    }

    fn way(&mut self) -> V3 {
        unit([self.roll(-1.0, 1.0), self.roll(-1.0, 1.0), self.roll(-1.0, 1.0) + 0.001])
    }

    fn edge(&mut self, most: f32) -> Edge {
        Edge {
            size: if self.one_in(2) { self.roll(0.0, most) } else { 0.0 },
            flat: self.one_in(2),
        }
    }

    /// A block with up to 50 cuts, grooves and raised pieces of every shape, all over it.
    fn recipe(&mut self) -> Recipe {
        let mut recipe = Recipe::default();
        let many = self.roll(1.0, 50.0) as usize;
        for i in 0..=many {
            let first = i == 0;
            let out = if first { [0.0, 0.0, 1.0] } else { self.way() };
            let half = if first {
                [100.0, 70.0]
            } else {
                [self.roll(1.0, 25.0), self.roll(1.0, 25.0)]
            };
            let deep = if first { 40.0 } else { self.roll(0.5, 40.0) };
            let at = if first {
                [0.0; 3]
            } else {
                [self.roll(-100.0, 100.0), self.roll(-70.0, 70.0), self.roll(-40.0, 40.0)]
            };
            let outline = match self.roll(0.0, 5.0) as u32 {
                1 if !first => Outline::Circle,
                2 if !first => Outline::Sides(self.roll(3.0, 9.0) as u32),
                3 if !first => self.drawn(half, &mut recipe.points),
                4 if !first => self.tube(half[0], &mut recipe.points),
                _ => Outline::Box,
            };
            let short = 0.45 * half[0].min(half[1]).min(deep);
            let wall = if !first && self.one_in(4) {
                self.roll(0.3, 3.0)
            } else {
                0.0
            };
            let edge = if wall > 0.0 { 0.45 * wall } else { short };
            let mut corner = self.edge(short);
            if matches!(outline, Outline::Drawn { .. }) && self.one_in(2) {
                corner.size *= -0.5; // its sides lie inside of the line
            }
            let copies = if !first && self.one_in(5) {
                self.roll(2.0, 6.0) as u32
            } else {
                1
            };
            recipe.steps.push(Step {
                solid: Solid {
                    place: Place::on(at, out, [1.0, 0.0, 0.0]),
                    outline,
                    half,
                    corner,
                    low: -deep,
                    high: if first { 40.0 } else { 4.0 },
                    low_edge: self.edge(edge),
                    high_edge: self.edge(edge.min(2.0)),
                    wall,
                    copies,
                    spacing: 2.3 * half[0],
                    block: self.one_in(3),
                },
                join: if first || self.one_in(4) { Join::Add } else { Join::Cut },
                seam: self.edge(40.0), // as far as the slider goes
            });
        }
        recipe
    }

    /// Round the middle, now near and now far from it.
    fn drawn(&mut self, half: [f32; 2], points: &mut Vec<Point>) -> Outline {
        let (first, many) = (points.len() as u32, self.roll(3.0, 40.0) as u32);
        for i in 0..many {
            let (sin, cos) = (i as f32 / many as f32 * std::f32::consts::TAU).sin_cos();
            let far = self.roll(0.4, 1.0);
            points.push([cos * far * half[0], sin * far * half[1], 0.0, 0.0]);
        }
        let mut own = Dice(self.0 ^ 77); // so the rest stays the shape it was
        if own.one_in(2) {
            for point in &mut points[first as usize..] {
                point[3] = if own.one_in(2) { own.roll(-0.5, 1.0) } else { 0.0 };
            }
        }
        if own.one_in(3) {
            // and a round hole in the middle
            let start = points[first as usize];
            points.push([start[0], start[1], 0.0, outline::LIFTED as f32]);
            let r = 0.2 * half[0].min(half[1]);
            points.extend([
                [r, 0.0, 0.0, -1.0],
                [-r, 0.0, 0.0, -1.0],
                [r, 0.0, 0.0, outline::LIFTED as f32],
            ]);
        }
        let many = points.len() as u32 - first;
        Outline::Drawn { first, many }
    }

    fn tube(&mut self, size: f32, points: &mut Vec<Point>) -> Outline {
        let (first, many) = (points.len() as u32, self.roll(2.0, 10.0) as u32);
        for _ in 0..many {
            let [x, y, z] = [(); 3].map(|()| self.roll(-2.0, 2.0) * size);
            points.push([x, y, z, self.roll(0.1, 0.4) * size]);
        }
        Outline::Tube { first, many }
    }

    /// A block with a row of deep pockets cut again and again, each time nearly the same, so that many seams lie on each
    /// other beside the thin walls between the pockets.
    fn stack(&mut self) -> Recipe {
        let solid = |place, half, low, high, copies, spacing| Solid {
            place,
            outline: Outline::Box,
            half,
            corner: Edge::SHARP,
            low,
            high,
            low_edge: Edge::SHARP,
            high_edge: Edge::SHARP,
            wall: 0.0,
            copies,
            spacing,
            block: false,
        };
        let up = |x, y| Place::on([x, y, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let mut steps = vec![Step {
            solid: solid(up(0.0, 0.0), [100.0, 70.0], -40.0, 40.0, 1, 0.0),
            join: Join::Add,
            seam: Edge::SHARP,
        }];
        let (many, wide, wall) = (
            self.roll(3.0, 14.0) as usize,
            self.roll(4.0, 12.0),
            self.roll(0.5, 14.0),
        );
        let flat = self.one_in(4);
        for _ in 0..many {
            let place = up(self.roll(-61.0, -60.0), self.roll(-0.5, 0.5));
            let half = [wide - self.roll(0.0, 1.0), 40.0 - self.roll(0.0, 1.0)];
            let size = self.roll(1.0, 12.0);
            steps.push(Step {
                solid: solid(place, half, self.roll(-30.0, 0.0), 44.0, 5, 2.0 * wide + wall),
                join: Join::Cut,
                seam: Edge { size, flat },
            });
        }
        Recipe {
            steps,
            ..Recipe::default()
        }
    }
}

/// Made once for each test: making them takes the software driver longer than running them, on some of GitHub's machines by far.
struct Programs {
    card: Arc<Card>,
    sort: Compute,
    meet: Compute,
}

impl Programs {
    fn new() -> Programs {
        Programs::of(["sort", "meet"])
    }

    fn of(names: [&str; 2]) -> Programs {
        let card = Arc::new(Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one"));
        let [sort, meet] = names.map(|name| Compute::new(&card, CODE, name).unwrap());
        Programs { card, sort, meet }
    }
}

/// Works out one answer for each ray, on all cores.
fn each<T: Send>(rays: &[[V3; 2]], answer: impl Fn(&[V3; 2]) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        let parts: Vec<_> = rays
            .chunks(rays.len().div_ceil(cores))
            .map(|part| s.spawn(|| part.iter().map(&answer).collect::<Vec<T>>()))
            .collect();
        parts.into_iter().flat_map(|part| part.join().unwrap()).collect()
    })
}

fn meet(programs: &Programs, recipe: &Recipe, rays: &[[V3; 2]]) -> Vec<Met> {
    meet_wide(programs, recipe, rays, 0.0)
}

/// With rays as wide as a pixel, which gets wider by `cone` per millimeter of way.
fn meet_wide(Programs { card, sort, meet }: &Programs, recipe: &Recipe, rays: &[[V3; 2]], cone: f32) -> Vec<Met> {
    let grid = recipe.cells(48).unwrap();
    let cells = Buffer::new(card, grid.many() * Cells::BYTES, Memory::Card).unwrap();
    let bytes = (rays.len() * size_of::<Met>()) as u64;
    let (met, seen) = (
        Buffer::new(card, bytes, Memory::Card).unwrap(),
        Buffer::new(card, bytes, Memory::Read).unwrap(),
    );
    let mut turns = Turns::new(card).unwrap();
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    let mut packed = recipe.packed().unwrap();
    recipe.speed_up(&mut packed);
    let told = Told {
        steps: work.put(&packed).unwrap(),
        cells: cells.address(),
        low: grid.low,
        size: grid.size,
        count: grid.count,
        many: recipe.steps.len() as u32,
        rays: work.put(rays).unwrap(),
        met: met.address(),
        all: rays.len() as u32,
        cone,
    };
    work.compute(sort, &told, grid.count.map(|c| c.div_ceil(4)));
    work.compute(meet, &told, [told.all.div_ceil(64), 1, 1]);
    work.copy(&met, 0, &seen, 0, bytes);
    work.send().unwrap();
    turns.finish().unwrap();
    seen.read()
}

/// Where a ray first gets into the material, found without the rule the others step by: slowly. None also for a ray that
/// creeps along a wall, less than a fiftieth of a millimeter away: any answer will do there.
fn walk(recipe: &Recipe, from: V3, way: V3) -> Option<f32> {
    let (mut far, mut open) = (250.0, 250.0);
    while far < 560.0 {
        let v = recipe.value(add(from, scale(way, far))).0;
        if v < -0.005 {
            return Some(far);
        }
        if v > 0.02 {
            open = far;
        } else if far - open > 1.0 {
            return None;
        }
        far += (0.1 * v).max(0.02);
    }
    None
}

/// Many seams on each other make the value grow much faster than the distance. Rays once went through thin walls there.
#[test]
fn no_ray_goes_through_a_thin_wall() {
    let programs = Programs::new();
    let mut dice = Dice(1);
    let (mut met_all, mut late) = (0, 0);
    for n in 0..40 {
        let recipe = if n % 4 == 0 { dice.recipe() } else { dice.stack() };
        let rays: Vec<[V3; 2]> = (0..400)
            .map(|_| {
                let to = [dice.roll(-70.0, 70.0), dice.roll(-40.0, 40.0), dice.roll(10.0, 40.0)];
                let from = scale(unit([dice.roll(-1.0, 1.0), dice.roll(-1.0, 1.0), 0.5]), 400.0);
                [from, unit(sub(to, from))]
            })
            .collect();
        let walls = each(&rays, |ray| {
            let first = walk(&recipe, ray[0], ray[1])?;
            Some((first, recipe.hit(ray[0], ray[1]).map_or(f32::MAX, |h| h.far)))
        });
        for (wall, met) in walls.into_iter().zip(meet(&programs, &recipe, &rays)) {
            let Some((first, twin)) = wall else {
                continue;
            };
            met_all += 1;
            let card = if met.far < 0.0 { f32::MAX } else { met.far };
            if card.max(twin) > first + 0.01 {
                late += 1;
                println!("part {n}: the wall is at {first}, the card says {card}, Rust says {twin}");
            }
        }
    }
    println!("{late} of {met_all} went through a wall");
    assert!(
        met_all > 10_000 && late == 0,
        "{late} of {met_all} rays went through a wall"
    );
}

#[test]
fn the_cells_lose_nothing() {
    let programs = Programs::new();
    let mut dice = Dice(1);
    let (mut all, mut near, mut off) = (0, 0, 0);
    for n in 0..36 {
        let mut recipe = dice.recipe();
        if n >= 30 {
            // the pieces of these: only what lies inside another solid
            let mut keep = dice.recipe().steps.swap_remove(0);
            (keep.solid.half, keep.solid.outline) = ([55.0, 45.0], Outline::Box);
            (keep.join, keep.seam) = (Join::Keep, dice.edge(20.0));
            recipe.steps.push(keep);
        }
        let rays: Vec<[V3; 2]> = (0..RAYS)
            .map(|_| {
                let to = [dice.roll(-100.0, 100.0), dice.roll(-70.0, 70.0), dice.roll(-40.0, 40.0)];
                let from = scale(dice.way(), 400.0);
                [from, unit(sub(to, from))]
            })
            .collect();
        // nothing of the part lies outside the cells: a big seam can stand out over a low piece
        let (low, high) = recipe.bounds().unwrap();
        for i in 0..RAYS {
            let mut p: V3 = std::array::from_fn(|a| dice.roll(low[a], high[a]));
            p[i % 3] = if i % 2 == 0 { low[i % 3] } else { high[i % 3] };
            let v = recipe.value(p).0;
            assert!(v > -0.001, "recipe {n}: {p:?} at the border is {v} inside");
        }
        let wanted = each(&rays, |ray| recipe.hit(ray[0], ray[1]));
        for ((ray, want), met) in rays.iter().zip(wanted).zip(meet(&programs, &recipe, &rays)) {
            all += 1;
            match want {
                Some(want) if met.far >= 0.0 && (want.far - met.far).abs() < 0.01 => {
                    near += 1;
                    // which way it faces: only an edge under the ray may differ
                    off += usize::from(dot(want.normal, met.normal) < 0.99);
                }
                None if met.far < 0.0 => near += 1,
                _ => {
                    // the card's answer still has to be a place on the surface, or a ray that only grazes it
                    let at = add(
                        ray[0],
                        scale(ray[1], met.far.max(want.map_or(0.0, |w| w.far.min(met.far)))),
                    );
                    let v = recipe.value(at).0;
                    assert!(
                        met.far < 0.0 || v.abs() < 0.01,
                        "recipe {n}: {met:?}, not {want:?}, value {v}"
                    );
                }
            }
        }
    }
    println!("{near} of {all} the same, {off} facing another way");
    assert!(all - near < all / 1000, "{} of {all} rays differ", all - near);
    assert!(off < all / 200, "{off} of {all} spots face another way");
    assert_eq!(
        programs.card.mistakes(),
        0,
        "Vulkan's checker found mistakes, printed above"
    );
}

/// The grid over an outline knows only a distance far from it. Once that began right beside the outline, and single pixels there
/// were lit as if they faced elsewhere.
#[test]
fn flat_places_beside_a_drawn_outline_stay_flat() {
    let programs = Programs::new();
    let mut dice = Dice(1);
    let (mut flat, mut wrong) = (0, 0);
    for _ in 0..60 {
        let (many, wide) = (dice.roll(20.0, 300.0) as u32, dice.roll(20.0, 45.0));
        let block = |outline, half, high| Step {
            solid: Solid {
                place: Place::on([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                outline,
                half,
                corner: Edge::SHARP,
                low: -20.0,
                high,
                low_edge: Edge::SHARP,
                high_edge: Edge::SHARP,
                wall: 0.0,
                copies: 1,
                spacing: 0.0,
                block: false,
            },
            join: Join::Add,
            seam: Edge::SHARP,
        };
        let around = |i| {
            let (sin, cos) = (i as f32 / many as f32 * std::f32::consts::TAU).sin_cos();
            let far = wide + 10.0 * (sin * 5.0).cos();
            [cos * far, sin * far, 0.0, 0.0]
        };
        let recipe = Recipe {
            steps: vec![
                block(Outline::Box, [100.0, 70.0], 10.0),
                block(Outline::Drawn { first: 0, many }, [0.0; 2], 20.0),
            ],
            points: (0..many).map(around).collect(),
        };
        let rays: Vec<[V3; 2]> = (0..RAYS)
            .map(|_| {
                let to = [dice.roll(-60.0, 60.0), dice.roll(-60.0, 60.0), 10.0];
                let from = scale(unit([dice.roll(-1.0, 1.0), dice.roll(-1.0, 1.0), 1.0]), 400.0);
                [from, unit(sub(to, from))]
            })
            .collect();
        // where the ray meets the top, and not where it grazes the outline
        let tops = each(&rays, |ray| {
            let up = |[x, y]: [f32; 2]| {
                let hit = recipe.hit(add(ray[0], [x, y, 0.0]), ray[1]);
                hit.filter(|h| h.normal[2] > 0.999)
            };
            let around = [[0.1, 0.0], [-0.1, 0.0], [0.0, 0.1], [0.0, -0.1]];
            up([0.0; 2]).filter(|_| around.into_iter().all(|at| up(at).is_some()))
        });
        for (top, met) in tops.into_iter().zip(meet(&programs, &recipe, &rays)) {
            if top.is_some_and(|top| (top.far - met.far).abs() < 0.01) {
                flat += 1;
                wrong += usize::from(met.normal[2] < 0.99);
            }
        }
    }
    assert!(flat > 100_000 && wrong == 0, "{wrong} of {flat} are wrong");
}

/// What the grid knew of a place away from the outline could be next to nothing, and a ray as wide as a pixel took that for the
/// surface: in a cut drawn by hand, teeth and loose bits hung in the air.
#[test]
fn nothing_hangs_in_a_drawn_cut() {
    let programs = Programs::new();
    let mut dice = Dice(1);
    let (mut met_all, mut wrong) = (0, 0);
    for _ in 0..30 {
        let many = dice.roll(9.0, 40.0) as u32;
        let (long, narrow) = (dice.roll(150.0, 400.0), dice.roll(50.0, 150.0));
        let block = |outline, half, low, high| Solid {
            place: Place::on([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            outline,
            half,
            corner: Edge::SHARP,
            low,
            high,
            low_edge: Edge::SHARP,
            high_edge: Edge::SHARP,
            wall: 0.0,
            copies: 1,
            spacing: 0.0,
            block: false,
        };
        let step = |solid, join| Step {
            solid,
            join,
            seam: Edge::SHARP,
        };
        let around = |i| {
            let (sin, cos) = (i as f32 / many as f32 * std::f32::consts::TAU).sin_cos();
            [cos * long, sin * narrow, 0.0, 0.0]
        };
        let cut = block(Outline::Drawn { first: 0, many }, [0.0; 2], 100.0, 515.0);
        let recipe = Recipe {
            steps: vec![
                step(block(Outline::Box, [500.0; 2], -500.0, 500.0), Join::Add),
                step(cut, Join::Cut),
            ],
            points: (0..many).map(around).collect(),
        };
        let rays: Vec<[V3; 2]> = (0..RAYS)
            .map(|_| {
                let to = [dice.roll(-1.0, 1.0) * long, dice.roll(-1.0, 1.0) * narrow, 500.0];
                let way = unit([dice.roll(-1.0, 1.0), dice.roll(-1.0, 1.0), 1.0]);
                [add(to, scale(way, 2500.0)), scale(way, -1.0)]
            })
            .collect();
        // a pixel is 2.5 mm wide there, and half of it is near enough
        for (ray, met) in rays.iter().zip(meet_wide(&programs, &recipe, &rays, 1.0e-3)) {
            if met.far >= 0.0 {
                met_all += 1;
                let at = add(ray[0], scale(ray[1], met.far));
                wrong += usize::from(recipe.value(at).0 > 6.0e-4 * met.far);
            }
        }
    }
    println!("{wrong} of {met_all} hang in the air");
    assert!(met_all > 10_000 && wrong == 0, "{wrong} of {met_all} hang in the air");
}

/// Under a ray that meets a sheet without thickness, all sides look the same. The normal was no number there, and what was lit
/// with it was black.
#[test]
fn a_sheet_without_thickness_faces_the_eye() {
    let programs = Programs::new();
    let solid = |x: f32, high: f32| Solid {
        place: Place::on([x, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        outline: Outline::Box,
        half: [100.0, 70.0],
        corner: Edge::SHARP,
        low: -high,
        high,
        low_edge: Edge::SHARP,
        high_edge: Edge::SHARP,
        wall: 0.0,
        copies: 1,
        spacing: 0.0,
        block: false,
    };
    let step = |x, high| Step {
        solid: solid(x, high),
        join: Join::Add,
        seam: Edge::SHARP,
    };
    // the block beside it makes room for rays to come down to the sheet
    let recipe = Recipe {
        steps: vec![step(0.0, 0.0), step(300.0, 16.0)],
        ..Recipe::default()
    };
    let rays: Vec<[V3; 2]> = (0..64)
        .map(|i| [[i as f32 - 32.0, 0.0, 256.0], [0.0, 0.0, -1.0]])
        .collect();
    for (ray, met) in rays.iter().zip(meet(&programs, &recipe, &rays)) {
        assert!((met.far - 256.0).abs() < 0.01, "{ray:?}: {met:?}");
        assert!(dot(met.normal, ray[1]) < -0.99, "{ray:?}: {met:?}");
        let twin = recipe.hit(ray[0], ray[1]).unwrap();
        assert!(dot(twin.normal, ray[1]) < -0.99, "{ray:?}: {twin:?}");
    }
}

/// Bevels of picked edges, outside and inside ones, round and flat, with every kind of corner on a block with a raised piece and a pocket.
#[test]
fn a_bevel_is_the_same_on_the_card() {
    use edges::{beveled, cube, joined};
    use orrastra_field::{Gauge, Operation};
    let programs = Programs::of(["sort_bevel", "meet_bevel"]);
    let mut dice = Dice(5);
    let block = cube([0.0; 3], [0.1, 0.07, 0.04], "block");
    let raised = cube([-0.04, 0.0, 0.05], [0.03, 0.04, 0.03], "raised");
    let pocket = cube([0.05, 0.0, 0.04], [0.03, 0.04, 0.02], "pocket");
    let sharp = joined(&block, vec![raised], Operation::Union, "raise");
    let sharp = joined(&sharp, vec![pocket], Operation::Subtract, "cut");
    let up = |x: f64, y: f64, z: f64, from: [f64; 3]| ([x, y, z], [x + from[0], y + from[1], z + from[2]]);
    let all = [
        up(0.0, -0.07, 0.04, [0.0, -0.3, 0.4]),
        up(0.1, 0.0, 0.04, [0.3, 0.0, 0.4]),
        up(0.1, 0.07, 0.0, [0.3, 0.4, 0.0]),
        up(-0.04, -0.04, 0.08, [0.0, -0.3, 0.4]),
        up(-0.01, 0.0, 0.08, [0.3, 0.0, 0.4]),
        up(-0.04, -0.04, 0.04, [0.0, -0.3, 0.4]),
        up(-0.07, 0.0, 0.04, [-0.3, 0.0, 0.4]),
        up(0.05, 0.04, 0.02, [0.0, -0.1, 0.4]),
        up(0.05, 0.04, 0.04, [0.0, -0.02, 0.4]),
    ];
    let (mut same, mut off, mut faces, mut away) = (0, 0, 0, 0);
    for n in 0..16 {
        // the last ones with rays as wide as pixels, which stop farther from the surface
        let cone = if n < 12 { 0.0 } else { 0.002 };
        let size = f64::from(dice.roll(0.002, 0.012));
        let want = if n % 2 == 0 {
            edges::round(size)
        } else {
            edges::flat(size)
        };
        let some: Vec<_> = all.into_iter().filter(|_| dice.one_in(2)).collect();
        let (shape, made) = beveled(&sharp, &some, want, "bevel");
        let mut recipe = Recipe::default();
        let solid = |half: [f32; 3], at| Solid {
            place: Place::on(at, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            outline: Outline::Box,
            half: [half[0], half[1]],
            corner: Edge::SHARP,
            low: -half[2],
            high: half[2],
            low_edge: Edge::SHARP,
            high_edge: Edge::SHARP,
            wall: 0.0,
            copies: 1,
            spacing: 0.0,
            block: false,
        };
        let mut put = |solid, join| {
            let seam = Edge::SHARP;
            recipe.steps.push(Step { solid, join, seam });
        };
        put(solid([100.0, 70.0, 40.0], [0.0; 3]), Join::Add);
        put(solid([30.0, 40.0, 30.0], [-40.0, 0.0, 50.0]), Join::Add);
        put(solid([30.0, 40.0, 20.0], [50.0, 0.0, 40.0]), Join::Cut);
        for (outside, join) in [(false, Join::Add), (true, Join::Cut)] {
            for bevel in made.all.iter().filter(|b| b.outside == outside) {
                let (middle, points) = bevel.points(1e3);
                let (first, many) = (recipe.points.len() as u32, points.len() as u32);
                recipe.points.extend(points);
                let solid = Solid {
                    outline: Outline::Bevel { first, many },
                    ..solid([0.0; 3], middle.map(|x| (x * 1e3) as f32))
                };
                let seam = Edge::SHARP;
                recipe.steps.push(Step { solid, join, seam });
            }
        }
        let rays: Vec<[V3; 2]> = (0..RAYS)
            .map(|i| {
                let near = some[i % some.len()].0.map(|x| (x * 1e3) as f32);
                let to = add(near, scale(dice.way(), dice.roll(0.0, 40.0)));
                let from = scale(dice.way(), 400.0);
                [from, unit(sub(to, from))]
            })
            .collect();
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        for (ray, met) in rays.iter().zip(meet_wide(&programs, &recipe, &rays, cone)) {
            let want = recipe.hit(ray[0], ray[1]);
            if met.far < 0.0 || want.is_none_or(|w| (w.far - met.far).abs() > 0.01 + cone * met.far) {
                off += usize::from((met.far < 0.0) != want.is_none());
                continue;
            }
            same += 1;
            // once a skin where the edge had been was taken for the surface, and faced away
            away += usize::from(dot(met.normal, ray[1]) > 0.05);
            let at = add(ray[0], scale(ray[1], met.far)).map(|x| f64::from(x) * 1e-3);
            let v = probe.value(at);
            assert!(
                v.abs() < 4e-6 + 0.5e-3 * f64::from(cone * met.far),
                "{n}: {met:?} is {v} off the shape"
            );
            faces += usize::from(matches!(
                recipe.steps[met.step as usize].solid.outline,
                Outline::Bevel { .. }
            ));
        }
    }
    println!("{same} the same, {off} not, {faces} on bevels, {away} face away");
    assert!(away < 8, "{away} of {same} face away from the ray");
    assert!(
        off * 1000 < same && faces > 2000,
        "{off} of {same} differ, {faces} on bevels"
    );
}
