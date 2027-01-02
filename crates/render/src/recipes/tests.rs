// SPDX-License-Identifier: GPL-3.0-or-later
//! The card meets a shape where src/gauge.rs of the field crate does, which works everything out in full.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use orrastra_field::outline::LIFTED;
use orrastra_field::{
    Bend, Change, Deform, Gauge, Operation, Pattern, Profile, Pulled, Seam, SeamKind, Shape, ShapeKind, Spot, Stop,
    Sweep, Thread, add, scale, sub, unit,
};

use super::*;
use crate::programs::side_by_side;
use crate::trials;

#[path = "../../../field/tests/dice/mod.rs"]
pub(crate) mod dice;
use dice::{Dice, shape};

type P3 = [f64; 3];

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Ray {
    recipe: u64,
    from: V3,
    most: f32,
    way: V3,
    wide: f32,
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Hit {
    far: f32,
    up: V3,
    step: u32,
    looks: u32,
    solids: u32,
    goes: u32,
    value: f32,
    clear: f32,
    /// Where it comes out again. Below 0: it only grazed the shape (-1), there is no way out (-2), or it never came to an end (-3).
    out: f32,
}

/// A card with the programs these tests run, one for all of them: a software driver makes them anew for each card, 25 seconds of work.
struct Made {
    card: Arc<Card>,
    sorting: Arc<Sorting>,
    meet: Compute,
}

static MADE: LazyLock<Made> = LazyLock::new(|| {
    let card = Arc::new(Card::open(None).unwrap());
    let [meet] = side_by_side(&card, [(orrastra_gpu::code!("meet_pieces"), "meet")]).unwrap();
    let sorting = Arc::new(Sorting::new(side_by_side(&card, programs(false)).unwrap()));
    Made { card, sorting, meet }
});

struct Bench {
    card: Arc<Card>,
    turns: Turns,
    recipes: Recipes,
}

impl Bench {
    fn new() -> Bench {
        Bench {
            card: MADE.card.clone(),
            turns: Turns::new(&MADE.card).unwrap(),
            recipes: Recipes::new(MADE.sorting.clone()),
        }
    }

    fn meet(&mut self, rays: &[Ray]) -> Vec<Hit> {
        let (card, turns) = (&self.card, &mut self.turns);
        let from = Buffer::of(card, rays).unwrap();
        let hits = Buffer::new(card, (rays.len() * size_of::<Hit>()) as u64, Memory::Card).unwrap();
        let back = Buffer::new(card, hits.bytes(), Memory::Read).unwrap();
        let mut work = begun(turns).unwrap();
        let told = [from.address(), hits.address(), rays.len() as u64];
        work.compute(&MADE.meet, &told, [rays.len().div_ceil(64) as u32, 1, 1]);
        work.copy(&hits, 0, &back, 0, back.bytes());
        work.send().unwrap();
        turns.finish().unwrap();
        back.read()
    }
}

/// One thing of a shape: where it lies, and the way there.
struct Part {
    there: RecipeThere,
    written: Arc<Written>,
    rows: [[f64; 4]; 3],
}

impl Part {
    fn inside(&self, p: P3, is_place: bool) -> P3 {
        let by = (0..3).map(|r| self.rows[r][0].powi(2)).sum::<f64>();
        let d: P3 = std::array::from_fn(|r| p[r] - if is_place { self.rows[r][3] } else { 0.0 });
        std::array::from_fn(|c| (0..3).map(|r| self.rows[r][c] * d[r]).sum::<f64>() / by)
    }

    /// Whether a place is in its box.
    fn holds(&self, p: P3) -> bool {
        let p = self.inside(p, true);
        (0..3).all(|k| p[k] > f64::from(self.written.low[k]) && p[k] < f64::from(self.written.high[k]))
    }

    /// Meters of one of its units.
    fn unit(&self) -> f64 {
        (0..3).map(|r| self.rows[r][0].powi(2)).sum::<f64>().sqrt()
    }

    /// From where it comes near the part.
    fn ray(&self, from: P3, way: P3) -> (Ray, f64) {
        let (p, w) = (self.inside(from, true), unit(self.inside(way, false)));
        let (mut enter, mut leave) = (0f64, 1e9f64);
        for k in 0..3 {
            let [a, b] = [self.written.low[k], self.written.high[k]].map(|x| (f64::from(x) - p[k]) / (w[k] + 1e-12));
            (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
        }
        let ray = Ray {
            recipe: self.there.address,
            from: add(p, scale(w, enter)).map(|x| x as f32),
            most: (leave - enter).max(0.0) as f32,
            way: w.map(|x| x as f32),
            wide: 0.0,
        };
        (ray, enter)
    }
}

impl Bench {
    fn parts(&mut self, gauges: &[Gauge]) -> Vec<Option<Vec<Part>>> {
        let all: Vec<_> = gauges
            .iter()
            .map(|g| {
                let (made, left_out) = Written::all(g);
                left_out.is_empty().then_some(made)
            })
            .collect();
        let all: Vec<Option<Vec<_>>> = all
            .into_iter()
            .map(|parts| Some(parts?.into_iter().map(|(w, spots)| (Arc::new(w), spots)).collect()))
            .collect();
        let every: Vec<_> = all.iter().flatten().flatten().map(|(w, _)| w.clone()).collect();
        let there = self.recipes.ready(&self.card, &mut self.turns, &every).unwrap();
        let mut there = there.into_iter();
        let mut placed = |(written, spots): (Arc<Written>, Vec<Spot>)| -> Vec<Part> {
            let there = there.next().unwrap();
            let part = |spot| Part {
                there: there.clone(),
                written: written.clone(),
                rows: written.place(spot),
            };
            spots.iter().map(part).collect()
        };
        all.into_iter()
            .map(|parts| Some(parts?.into_iter().flat_map(&mut placed).collect()))
            .collect()
    }
}

/// What is wrong with what the card says a ray meets. Beside an edge both may be right, so it is the surface that is asked.
/// Where the shape bends so much that nobody knows how far it reaches, what lies outside of its box, before `enter`, is left out.
fn wrong(
    gauge: &Gauge,
    parts: &[Part],
    (from, way): (P3, P3),
    enter: f64,
    hit: Option<f64>,
    close: f64,
) -> Option<String> {
    let mut probe = gauge.probe();
    let begins = add(from, scale(way, enter));
    // A few shapes are bent so much that the value is as good as 0 before the surface, and this goes on there in tiny steps. With 20,000 of
    // them 39 rays of 22,000 took nine tenths of the time. All others were there after 5,000.
    let there = probe.hit_in(5_100, begins, way, 1e3).map(|found| found.far + enter);
    probe.check().ok()?;
    let at = |far: f64| add(from, scale(way, far));
    if let Some(far) = hit
        && there.is_none_or(|there| far < there - close)
    {
        let v = probe.distance(at(far));
        // where something bent is stretched, the card's value is less than the distance
        return (v > 4.0 * close).then(|| format!("{far} is {v} off the surface, which is at {there:?}"));
    }
    let there = there?;
    // where the value jumps, a wall may be seen that much too late
    let mut jumps = |k: i32| {
        let off = f64::from(k) * close;
        probe.distance(at(there - off)).abs() > 1.5 * off.abs() + 1e-6
    };
    if hit.is_some_and(|far| far < there + 20.0 * close) && (-20..=20).any(&mut jumps) {
        return None;
    }
    if there < enter + 1e-9 || there > 40.0 {
        return None; // it begins inside, or beyond what is shown of a shape without an end
    }
    // Of what is bent, or goes on without an end, no more is shown than half its size around the box it says it has. Where it can't say
    // one, the card has to be right only in the box it was given.
    let [low, high] = gauge.whole();
    let size = (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    let by = if size < 1e6 { 0.5 * size } else { -size };
    let is_shown =
        |p: P3| (0..3).all(|k| p[k] > low[k] - by && p[k] < high[k] + by) || parts.iter().any(|part| part.holds(p));
    let end = hit.unwrap_or(there + 20.0).min(there + 20.0);
    let (mut far, mut step) = (there, 0.3 * close);
    while far < end {
        let v = probe.distance(at(far));
        // less than that a ray may miss where it only grazes a shape
        if v < -10.0 * close && is_shown(at(far)) {
            return Some(format!(
                "{hit:?} is behind the surface at {there}: it is {v} deep at {far}"
            ));
        }
        far += (0.5 * v.abs()).max(step);
        step *= 1.03; // in some hundred steps to the end
    }
    None
}

/// What is wrong with where a ray comes out that went in: it is still inside there, or was outside before.
fn wrong_way_out(gauge: &Gauge, (from, way): (P3, P3), hit: f64, out: f64, close: f64) -> Option<String> {
    let mut probe = gauge.probe();
    let mut value = |far: f64| probe.distance(add(from, scale(way, far)));
    let (mut far, v) = (hit + 5.0 * close, value(out));
    if v.abs() > 4.0 * close {
        return Some(format!(
            "went in at {hit} and is {v} off the surface at {out}, where it comes out"
        ));
    }
    while far < out {
        let v = value(far);
        if v > 4.0 * close {
            return Some(format!(
                "went in at {hit}, was {v} outside at {far} and comes out only at {out}"
            ));
        }
        far += (0.5 * v.abs()).max(close);
    }
    None
}

fn compare(bench: &mut Bench, recipes: &[Arc<Shape>], rays: usize, dice: &mut Dice) -> (usize, Vec<String>) {
    let gauges: Vec<_> = recipes.iter().map(Gauge::new).collect();
    let parts = bench.parts(&gauges);
    let (mut asked, mut all) = (vec![], vec![]);
    for (i, parts) in parts.iter().enumerate() {
        let Some(parts) = parts else { continue };
        for _ in 0..rays {
            let from = scale(unit(dice.place(1.0)), 9.0);
            let way = unit(sub(dice.place(1.2), from));
            asked.push((i, from, way, all.len()));
            all.extend(parts.iter().map(|part| part.ray(from, way)));
        }
    }
    let hits = bench.meet(&all.iter().map(|r| r.0).collect::<Vec<_>>());
    let check = |(i, from, way, first): &(usize, P3, P3, usize)| {
        let mut bad = vec![];
        let parts = parts[*i].as_ref().unwrap();
        let mut near = None::<(f64, Hit)>;
        let (mut close, mut enter) = (0f64, 1e9f64);
        for (k, part) in parts.iter().enumerate() {
            let hit = hits[first + k];
            close = close.max(5e-3 * part.unit());
            enter = enter.min(all[first + k].1 * part.unit());
            if hit.far <= -2.0 {
                bad.push(format!(
                    "{i} no end after {} looks: {hit:?} from {from:?} to {way:?} in {:?}",
                    hit.looks, recipes[*i]
                ));
            }
            let far = (all[first + k].1 + f64::from(hit.far)) * part.unit();
            // what has no end is cut off by its box, and there is no way out of that, however long a ray looks for it
            let ends = || {
                let whole = gauges[*i].whole();
                let leaves = (all[first + k].1 + f64::from(all[first + k].0.most)) * part.unit();
                part.written.high[0] - part.written.low[0] < 1e3
                    && ((0..3).all(|k| whole[1][k] - whole[0][k] < 1e6)
                        || gauges[*i].probe().value(add(*from, scale(*way, leaves))) > 0.0)
            };
            if (hit.out == -3.0 || hit.out == -2.0) && ends() {
                bad.push(format!(
                    "{i} no way out: {hit:?} from {from:?} to {way:?} in {:?}",
                    recipes[*i]
                ));
            }
            // Where two parts lie in each other, the way out of one is not the way out of the shape. And what has no end ends with its box.
            if hit.out > 0.0 && hit.out < all[first + k].0.most - 0.01 && parts.len() == 1 {
                let out = (all[first + k].1 + f64::from(hit.out)) * part.unit();
                if let Some(what) = wrong_way_out(&gauges[*i], (*from, *way), far, out, close) {
                    bad.push(format!(
                        "{i} {what} ({hit:?}) from {from:?} to {way:?} in {:?}",
                        recipes[*i]
                    ));
                }
            }
            if hit.far >= 0.0 && near.is_none_or(|n| far < n.0) {
                near = Some((far, hit));
            }
        }
        if let Some(what) = wrong(&gauges[*i], parts, (*from, *way), enter, near.map(|n| n.0), close) {
            bad.push(format!(
                "{i} {what} (close: {close}, {near:?}) from {from:?} to {way:?} in {:?}",
                recipes[*i]
            ));
        }
        bad
    };
    // the gauge takes far longer than the card
    let next = AtomicUsize::new(0);
    let some = || {
        let all = std::iter::from_fn(|| asked.get(next.fetch_add(1, Ordering::Relaxed)));
        all.flat_map(check).collect::<Vec<_>>()
    };
    let bad = std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| s.spawn(some)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    (asked.len(), bad)
}

fn chance_shape(number: u64) -> Arc<Shape> {
    let all = (1..).map(|k| {
        let mut dice = Dice(1_000_000 * k + number);
        let deep = dice.of(4);
        dice.recipe(deep)
    });
    // some need too much room
    all.into_iter()
        .find(|recipe| Written::all(&Gauge::new(recipe)).1.is_empty())
        .unwrap()
}

/// The names in recipe.slang that begin with this one, and their numbers.
fn numbered(from: &str) -> Vec<(&'static str, u32)> {
    let text = include_str!("../../../field/shaders/recipe.slang");
    let list = &text[text.find(&format!("uint {from} = ")).unwrap() + 5..];
    let one = |one: &'static str| {
        let (name, number) = one.split_once('=').unwrap();
        (name.trim(), number.trim().parse().unwrap())
    };
    list.split_once(';').unwrap().0.split(',').map(one).collect()
}

/// Sides and ends that lean, alone and as what a cut takes away.
fn leaning_shapes() -> Vec<Arc<Shape>> {
    let mut dice = Dice(33);
    let mut leans = || {
        let bend = Bend {
            size: 0.05,
            flat: dice.of(2) == 0,
        };
        shape(ShapeKind::Pulled(Pulled {
            low: bend,
            high: bend,
            ..dice.leaning()
        }))
    };
    let one = |i| match i % 2 {
        0 => leans(),
        _ => trials::cut(trials::block([1.0, 0.9, 0.5]), vec![leans()]),
    };
    (0..40).map(one).collect()
}

/// Threads of both hands, alone and cut into a block.
fn threaded_shapes() -> Vec<Arc<Shape>> {
    let mut dice = Dice(77);
    let one = |i: usize| {
        let pitch = dice.roll(0.06, 0.2) * if i.is_multiple_of(3) { -1.0 } else { 1.0 };
        let (radius, tall) = (dice.roll(0.3, 0.5), dice.roll(0.3, 0.8));
        let rod = shape(ShapeKind::Thread(Thread {
            radius,
            pitch,
            tall,
            air: [0.0; 2],
        }));
        let rod = rod.placed(dice.place(0.2), dice.place(90.0), 1.0);
        let (a, b, seam) = (trials::block([0.8, 0.7, 0.4]), vec![rod.clone()], Seam::SHARP);
        match i % 2 {
            0 => rod,
            _ => shape(ShapeKind::Joined {
                a,
                b,
                how: Operation::Subtract,
                seam,
            }),
        }
    };
    (0..16).map(one).collect()
}

/// Lofts of any form, alone, in a block and bent, and some with a round seam.
fn lofted_shapes() -> Vec<Arc<Shape>> {
    let mut dice = Dice(91);
    let one = |i: usize| {
        let of = shape(ShapeKind::Loft(dice.loft())).placed(dice.place(0.2), dice.place(90.0), 1.0);
        let (kind, steps) = ([SeamKind::Sharp, SeamKind::Round][i % 2], 0);
        let (a, b, seam) = (
            trials::block([0.8, 0.7, 0.4]),
            vec![of.clone()],
            Seam {
                kind,
                size: 0.05,
                steps,
            },
        );
        let change = Change::Deform(Deform::Bend {
            axis: 2,
            toward: 0,
            radius: 3.0,
        });
        match i % 4 {
            0 | 1 => of,
            2 => shape(ShapeKind::Changed { of, change }),
            _ => shape(ShapeKind::Joined {
                a,
                b,
                how: Operation::Subtract,
                seam,
            }),
        }
    };
    (0..60).map(one).collect()
}

/// Blocks with a round hole, lofts and chance shapes that end somewhere, flowing through sections, and some of them made thicker.
fn flowing_shapes() -> Vec<Arc<Shape>> {
    let mut dice = Dice(92);
    let ends = |of: &Arc<Shape>| Gauge::new(of).whole().iter().flatten().all(|x| x.abs() < 1e3);
    let mut chance = (91_000..).map(chance_shape).filter(ends);
    let one = |i: usize| {
        let loft = shape(ShapeKind::Loft(dice.loft()));
        let of = match i % 3 {
            0 => shape(ShapeKind::Joined {
                a: trials::block([0.7, 0.6, 0.8]),
                b: vec![loft.placed([0.0; 3], dice.place(90.0), 0.6)],
                how: Operation::Subtract,
                seam: Seam::SHARP,
            }),
            1 => loft,
            _ => chance.next().expect("there is always one more"),
        };
        let change = Change::Deform(dice.flow());
        let flows = shape(ShapeKind::Changed { of, change });
        match i % 5 {
            0 => shape(ShapeKind::Changed {
                of: flows,
                change: Change::Offset(0.05),
            }),
            _ => flows,
        }
    };
    (0..60).map(one).collect()
}

/// Lines sunk into chance shapes, which follow every bend and edge of them, and a second one across the first.
fn sunk_shapes() -> Vec<Arc<Shape>> {
    let mut dice = Dice(34);
    let kinds = [SeamKind::Sunk, SeamKind::SunkV, SeamKind::SunkRound];
    let one = |i: usize| {
        let sink = |a, dice: &mut Dice| {
            let size = dice.roll(0.02, 0.1);
            let mut line = dice::block([size, 9.0, 9.0]);
            line.at[0] = dice.roll(-0.3, 0.3);
            let (kind, steps) = (kinds[i % 3], 0);
            let line = shape(ShapeKind::Pulled(line)).placed([0.0; 3], dice.place(90.0), 1.0);
            let (b, how) = (vec![line], Operation::Subtract);
            shape(ShapeKind::Joined {
                a,
                b,
                how,
                seam: Seam { kind, size, steps },
            })
        };
        let of = match i % 2 {
            0 => trials::block([1.0, 0.9, 0.5]),
            _ => chance_shape(5000 + i as u64),
        };
        let once = sink(of, &mut dice);
        sink(once, &mut dice)
    };
    (0..60).map(one).collect()
}

/// Wires of parts of circles, later with other outlines than a round one, from nearly straight to half a one, alone and in a seam with a block.
fn bent_shapes() -> Vec<Arc<Shape>> {
    let mut dice = Dice(61);
    let one = |i: usize| {
        let r = dice.roll(0.03, 0.15);
        let ends = [0, 1, 2].map(|_| dice.place(0.9));
        let middles = ends.windows(2).map(|two| {
            let (half, chord) = (scale(add(two[0], two[1]), 0.5), scale(sub(two[1], two[0]), 0.5));
            let way = dice.place(1.0);
            let on = |a: P3, b: P3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let out = unit(sub(way, scale(chord, on(way, chord) / on(chord, chord))));
            let high = if i.is_multiple_of(3) { 1.0 } else { dice.roll(1e-5, 1.0) };
            add(half, scale(out, high * on(chord, chord).sqrt()))
        });
        let middles = middles.collect();
        let wire = shape(ShapeKind::Sweep(Sweep {
            stops: ends
                .map(|at| Stop {
                    at,
                    size: if i.is_multiple_of(4) { dice.roll(0.5, 1.5) } else { 1.0 },
                    tilt: 0.0,
                })
                .to_vec(),
            middles,
            profile: match i {
                0..40 => Profile::Round(r),
                _ if i.is_multiple_of(2) => Profile::Box([r, 0.5 * r], 0.1 * r),
                // half round, with a round hole
                _ => Profile::Drawn(vec![
                    [-r, 0.0, 0.0],
                    [r, 0.0, 1.0],
                    [-r, 0.0, LIFTED],
                    [-0.3 * r, 0.4 * r, 1.0],
                    [0.3 * r, 0.4 * r, 1.0],
                    [-0.3 * r, 0.4 * r, LIFTED],
                ]),
            },
            flat: i >= 40 || i.is_multiple_of(2),
            closed: false,
        }));
        match i % 5 {
            0 => shape(ShapeKind::Joined {
                a: trials::block([0.8, 0.7, 0.4]),
                b: vec![wire],
                how: Operation::Subtract,
                seam: Seam::SHARP,
            }),
            _ => wire,
        }
    };
    (0..60).map(one).collect()
}

/// However a shape is put together, the card meets the surface where the gauge does.
#[test]
fn chance_shapes_are_met_where_they_are() {
    let mut bench = Bench::new();
    let (mut bad, mut seen) = (vec![], HashSet::new());
    for seed in 0..9 {
        let (recipes, rays) = match seed {
            8 => (flowing_shapes(), 200),
            7 => (lofted_shapes(), 300),
            6 => (bent_shapes(), 200),
            5 => (threaded_shapes(), 300),
            4 => (sunk_shapes(), 200),
            3 => (leaning_shapes(), 300),
            _ => ((0..100).map(|i| chance_shape(1000 * seed + i)).collect(), 40),
        };
        for step in recipes
            .iter()
            .flat_map(|r| Written::all(&Gauge::new(r)).0)
            .flat_map(|w| w.0.steps)
        {
            let bits = step[0][3].to_bits();
            seen.insert(("kind", bits & 255));
            seen.insert(("joint", bits >> 8 & 7));
            seen.insert(("seam", bits >> 11 & 15));
        }
        let wrong = compare(&mut bench, &recipes, rays, &mut Dice(seed)).1;
        bad.extend(wrong.into_iter().map(|one| format!("{seed}/{one}")));
    }
    // Found among thousands: bent and then made thicker. Cells near the middle of the bend had forgotten a part, for few rays to see
    let found = compare(&mut bench, &[chance_shape(71_001)], 10_000, &mut Dice(3)).1;
    bad.extend(found.into_iter().map(|one| format!("71/{one}")));
    // A groove along a lattice leaves the whole of the lattice, so this has no end, though its steps say a box of 4 m
    let lattice = |cell| {
        let (pattern, thickness) = (Pattern::Gyroid, 0.1);
        shape(ShapeKind::Lattice {
            pattern,
            cell,
            thickness,
        })
    };
    let around = shape(ShapeKind::Revolved(
        vec![[0.41, -0.39], [1.5, 0.1], [0.4, 0.2], [0.3, 0.56]],
        [0.0; 2],
    ));
    let seam = Seam {
        kind: SeamKind::Groove,
        size: 0.14,
        steps: 3,
    };
    let (a, b, how) = (lattice(1.36), vec![around, lattice(1.83)], Operation::Intersect);
    let of = shape(ShapeKind::Joined { a, b, how, seam });
    let change = Change::Offset(0.35);
    let endless = shape(ShapeKind::Changed { of, change });
    let found = compare(&mut bench, &[endless], 100, &mut Dice(3)).1;
    bad.extend(found.into_iter().map(|one| format!("endless/{one}")));
    // of each shape one, and the shortest first
    bad.sort();
    bad.dedup_by_key(|one| one.split(' ').next().map(str::to_owned));
    bad.sort_by_key(String::len);
    for one in bad.iter().take(6) {
        println!("{one}\n");
    }
    assert!(bad.is_empty(), "{} wrong", bad.len());
    let names = [
        ("kind", "BOX"),
        ("kind", "JOIN"),
        ("kind", "MIRROR"),
        ("joint", "BEGINS"),
        ("seam", "SHARP"),
    ];
    let names = names
        .into_iter()
        .flat_map(|(what, from)| numbered(from).into_iter().map(move |(name, n)| (name, (what, n))));
    let without: Vec<_> = names
        .filter(|(_, step)| !seen.contains(step))
        .map(|(name, _)| name)
        .collect();
    assert!(
        without.is_empty(),
        "no shape had these, they belong into the dice: {without:?}"
    );
    assert_eq!(bench.card.mistakes(), 0);
}

/// A lattice goes on without an end. What is cut out of it does not, whatever is done to it then, and it is seen.
#[test]
fn a_shelled_piece_of_a_lattice_is_met() {
    let lattice = dice::shape(ShapeKind::Lattice {
        pattern: Pattern::Gyroid,
        cell: 0.4,
        thickness: 0.06,
    });
    let piece = dice::shape(ShapeKind::Joined {
        a: dice::shape(ShapeKind::Pulled(dice::block([1.0, 0.8, 0.6]))),
        b: vec![lattice],
        how: Operation::Intersect,
        seam: Seam::SHARP,
    });
    let changed = [Change::Shell(0.02), Change::Offset(0.005)].map(|change| {
        dice::shape(ShapeKind::Changed {
            of: piece.clone(),
            change,
        })
    });
    let mut bench = Bench::new();
    for shape in &changed {
        let gauge = Gauge::new(shape);
        let parts = bench.parts(std::slice::from_ref(&gauge)).remove(0).unwrap();
        let part = &parts[0];
        let long = f64::from(part.written.high[0] - part.written.low[0]) * part.unit();
        assert!(long < 2.2, "a piece 2 m long is in a box of {long} m");
    }
    let (asked, bad) = compare(&mut bench, &changed, 200, &mut Dice(5));
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    assert_eq!(bench.card.mistakes(), 0);
}

/// A slot of 5 mm through a block of 60 m: a ray inside comes out there, not at the far side.
#[test]
fn a_ray_inside_comes_out_at_a_thin_slot() {
    let slot = trials::block([0.0025, 60.0, 120.0]);
    let cut = trials::cut(trials::block([30.0, 24.0, 36.0]), vec![slot]);
    // the same surface a little further out, where a value is never quite what it was
    let thicker = dice::shape(ShapeKind::Changed {
        of: cut.clone(),
        change: Change::Offset(0.0006),
    });
    let mut bench = Bench::new();
    let gauges = [Gauge::new(&cut), Gauge::new(&thicker)];
    let parts = bench.parts(&gauges);
    let mut dice = Dice(9);
    for part in parts.iter().map(|p| &p.as_ref().unwrap()[0]) {
        let rays: Vec<_> = (0..400)
            .map(|_| {
                let to = [0.0, dice.roll(-18.0, 18.0), dice.roll(-15.0, 15.0)];
                let from = [-540.0, dice.roll(-18.0, 18.0), dice.roll(-15.0, 15.0)];
                (part.ray(from, unit(sub(to, from))), from, unit(sub(to, from)))
            })
            .collect();
        let hits = bench.meet(&rays.iter().map(|r| r.0.0).collect::<Vec<_>>());
        let late = (hits.iter().zip(&rays))
            .filter(|(hit, ((_, enter), from, way))| {
                (from[0] + way[0] * (enter + f64::from(hit.out)) * part.unit()).abs() > 0.05
            })
            .count();
        assert_eq!(late, 0, "of 400 rays leap over the slot");
    }
    assert_eq!(bench.card.mistakes(), 0);
}

/// Parts of several materials stay parts of their own when their group is moved, bent, cut or stands beside something else, and all of
/// them together are the shape.
#[test]
fn parts_keep_their_materials() {
    let at = |x: f64, half: f64| {
        dice::shape(ShapeKind::Placed(
            Spot::new([x, 0.0, 0.0], [0.0; 3], 1.0),
            trials::block([half; 3]),
        ))
    };
    let changed = |of: &Arc<Shape>, change| dice::shape(ShapeKind::Changed { of: of.clone(), change });
    let made_of = |name: &str, of: &Arc<Shape>| {
        let material = orrastra_field::Material {
            by: name.into(),
            name: name.into(),
            thickness: None,
            grain: [0.0; 3],
            bar: None,
        };
        changed(of, Change::Material(Arc::new(material)))
    };
    let joined = |a: &Arc<Shape>, b: Arc<Shape>, how, kind| {
        let seam = Seam {
            kind,
            size: 0.1,
            steps: 0,
        };
        dice::shape(ShapeKind::Joined {
            a: a.clone(),
            b: vec![b],
            how,
            seam,
        })
    };
    let beside = |a: &Arc<Shape>, b| joined(a, b, Operation::Union, SeamKind::Sharp);
    let moved = |of: &Arc<Shape>| {
        dice::shape(ShapeKind::Placed(
            Spot::new([0.0, 1.5, 0.0], [20.0; 3], 1.0),
            of.clone(),
        ))
    };
    let two = beside(&made_of("red", &at(-0.5, 0.4)), made_of("blue", &at(0.5, 0.45)));
    let hole = || at(0.0, 0.3);
    let holed = joined(&two, hole(), Operation::Subtract, SeamKind::Sharp);
    let bent = Change::Deform(Deform::Bend {
        axis: 0,
        toward: 1,
        radius: 3.0,
    });
    let cases = [
        (beside(&moved(&two), at(0.0, 0.6)), vec!["", "blue", "red"]),
        (beside(&two, moved(&two)), vec!["blue", "blue", "red", "red"]),
        (
            made_of("green", &beside(&moved(&two), at(0.0, 0.6))),
            vec!["blue", "green", "red"],
        ),
        (holed.clone(), vec!["blue", "red"]),
        (
            beside(&moved(&holed), made_of("red", &hole())),
            vec!["blue", "red", "red"],
        ),
        (
            joined(&two, made_of("green", &hole()), Operation::Subtract, SeamKind::Round),
            vec!["blue", "red"],
        ),
        (
            joined(&two, hole(), Operation::Intersect, SeamKind::Sharp),
            vec!["blue", "red"],
        ),
        (joined(&two, hole(), Operation::Union, SeamKind::Round), vec!["red"]),
        (changed(&changed(&two, Change::Offset(0.05)), bent), vec!["blue", "red"]),
    ];
    for (i, (shape, wants)) in cases.iter().enumerate() {
        let (all, left_out) = Written::all(&Gauge::new(shape));
        let mut found: Vec<_> = all
            .iter()
            .flat_map(|(one, spots)| vec![one.made_of.as_deref().unwrap_or(""); spots.len()])
            .collect();
        found.sort_unstable();
        assert_eq!(found, *wants, "case {i}");
        assert!(left_out.is_empty());
    }
    let mut bench = Bench::new();
    let (asked, bad) = compare(&mut bench, &cases.map(|c| c.0), 300, &mut Dice(11));
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    assert_eq!(bench.card.mistakes(), 0);
}

/// No number of steps is too many, and one that is moved is met where it is now.
#[test]
fn ten_thousand_steps_are_met() {
    let mut bench = Bench::new();
    let parts = [
        trials::part(10_000, 0.0),
        trials::part(500, 0.0),
        trials::part(500, 0.01),
    ];
    let (asked, bad) = compare(&mut bench, &parts, 300, &mut Dice(7));
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    assert_eq!(bench.card.mistakes(), 0);
}

/// Smooth surfaces are met where they are, from points of any degree and weight, also where they have an edge.
#[test]
fn smooth_surfaces_are_met() {
    use orrastra_field::nurbs::{Surface, end_knots};
    let mut dice = Dice(21);
    let mut all = vec![Surface::sphere(1.0), Surface::torus(0.8, 0.3)];
    // a crumpled one, with corners where many creases meet
    let mut torus = Surface::torus(0.8, 0.35);
    let [rows, columns] = torus.many;
    for p in &mut torus.points {
        let by = dice.place(0.15);
        for k in 0..3 {
            p[k] += by[k];
        }
    }
    for i in 0..rows {
        torus.points[i * columns + columns - 1] = torus.points[i * columns];
    }
    for j in 0..columns {
        torus.points[(rows - 1) * columns + j] = torus.points[j];
    }
    all.push(torus);
    // weights count beside each other only
    for by in [1e-46, 1e40] {
        let mut round = Surface::sphere(1.0);
        for p in &mut round.points {
            p[3] *= by;
        }
        all.push(round);
    }
    for order in [[2, 2], [2, 3], [3, 4], [5, 6]] {
        let mut sheet = Surface::sheet([2.0; 2], [7, 7]);
        for p in &mut sheet.points {
            p[2] = dice.roll(-0.3, 0.3);
            p[3] = dice.roll(0.5, 2.0);
        }
        sheet.order = order;
        sheet.knots = order.map(|order| end_knots(7, order));
        sheet.thickness = 0.02;
        all.push(sheet);
    }
    let mut flat = Surface::sheet([1.5, 2.5], [3, 2]);
    (flat.order, flat.knots) = ([3, 2], [(3, 3), (2, 2)].map(|(many, order)| end_knots(many, order)));
    flat.thickness = 0.3;
    let of = |s| dice::shape(ShapeKind::Surface(s));
    let [thin, flat] = [all[all.len() - 2].clone(), flat].map(of);
    let mut shapes: Vec<_> = all.into_iter().map(of).collect();
    // thin ones joined to others, which were once read as more of the first
    for spot in [Spot::HERE, Spot::new([0.2, 0.0, 0.3], [70.0, 0.0, 20.0], 1.0)] {
        let other = dice::shape(ShapeKind::Placed(spot, flat.clone()));
        let pair = |a: &Arc<Shape>, b: &Arc<Shape>| {
            let (a, b) = (a.clone(), vec![b.clone()]);
            let (how, seam) = (Operation::Union, Seam::SHARP);
            dice::shape(ShapeKind::Joined { a, b, how, seam })
        };
        shapes.extend([pair(&thin, &other), pair(&other, &shapes[0])]);
    }
    let mut bench = Bench::new();
    let (asked, bad) = compare(&mut bench, &shapes, 1000, &mut dice);
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    assert_eq!(bench.card.mistakes(), 0);
}

/// Cages of chance, many of which go through themselves, alone and where they meet others.
#[test]
fn cages_are_met() {
    let mut dice = Dice(31);
    let mut shapes: Vec<Arc<Shape>> = vec![];
    for i in 0..60 {
        let half = [0; 3].map(|_| dice.roll(0.3, 1.0));
        let cage = dice::shape(ShapeKind::Cage(Arc::new(dice.cage(half, [0.0; 3]))));
        let (other, kind) = (dice.place(0.5), [SeamKind::Sharp, SeamKind::Round][i / 2 % 2]);
        let other = dice::shape(ShapeKind::Pulled(Pulled {
            at: other,
            ..dice::block([0.2, 0.3, 1.5])
        }));
        let (a, b, how) = match i % 5 {
            0 => (cage, other, Operation::Subtract),
            1 => (other, cage, Operation::Subtract),
            2 => (cage, other, Operation::Intersect),
            _ => {
                shapes.push(cage);
                continue;
            }
        };
        let (size, steps) = (0.05, 0);
        let seam = Seam { kind, size, steps };
        shapes.push(dice::shape(ShapeKind::Joined {
            a,
            b: vec![b],
            how,
            seam,
        }));
    }
    let mut bench = Bench::new();
    let (asked, bad) = compare(&mut bench, &shapes, 300, &mut dice);
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    assert_eq!(bench.card.mistakes(), 0);
}

/// However often shapes are made ready, and whatever is made ready beside them, each is the same to the last bit. Most of these want more
/// cells than they get: once chance said which did.
#[test]
fn a_shape_is_the_same_each_time() {
    let mut bench = Bench::new();
    let shapes: Vec<_> = (0..60)
        .flat_map(|i| Written::all(&Gauge::new(&chance_shape(i))).0)
        .map(|(written, _)| Arc::new(written))
        .collect();
    let mut dice = Dice(1);
    let rays: Vec<Vec<_>> = shapes
        .iter()
        .map(|shape| {
            let ray = |_| {
                let place = |dice: &mut Dice| {
                    let share = dice.place(0.5);
                    std::array::from_fn(|k| {
                        let [low, high] = [shape.low[k], shape.high[k]].map(f64::from);
                        low + (high - low) * (0.5 + share[k])
                    })
                };
                let (from, to) = (place(&mut dice), place(&mut dice));
                (from, unit(sub(to, from)))
            };
            (0..200).map(ray).collect()
        })
        .collect();
    let hits = |bench: &mut Bench, some: std::ops::Range<usize>| -> Vec<u8> {
        bench.recipes = Recipes::new(bench.recipes.programs.clone());
        let there = bench
            .recipes
            .ready(&bench.card, &mut bench.turns, &shapes[some.clone()])
            .unwrap();
        let asked: Vec<_> = there
            .iter()
            .zip(&rays[some])
            .flat_map(|(there, rays)| {
                rays.iter().map(|(from, way)| Ray {
                    recipe: there.address,
                    from: from.map(|x| x as f32),
                    most: 10.0,
                    way: way.map(|x| x as f32),
                    wide: 0.0,
                })
            })
            .collect();
        bytemuck::cast_slice(&bench.meet(&asked)).to_vec()
    };
    let all = 0..shapes.len();
    let first = hits(&mut bench, all.clone());
    for _ in 0..3 {
        assert!(hits(&mut bench, all.clone()) == first, "another time, another shape");
    }
    let alone: Vec<u8> = all.flat_map(|i| hits(&mut bench, i..i + 1)).collect();
    assert!(alone == first, "a shape is another one with others beside it");
    assert_eq!(bench.card.mistakes(), 0);
}

/// Distances in tiles are met where they are, with so many tiles that the card finds them through several boxes: a ball with waves on it, and
/// one with a crease where the tiles stop on their way.
#[test]
fn tiles_are_met() {
    use orrastra_field::{Change, Tile, Tiles, Within};
    use orrastra_field::{add, cross, long};
    let stretched = |cell: f64, stretch: P3, times: f64, value: &dyn Fn(P3) -> f64| {
        let mut tiles = Tiles::new(cell);
        (tiles.stretch, tiles.times) = (stretch, times);
        let size = cell * Tiles::CELLS as f64;
        let shrunk = |p: P3| -> P3 { std::array::from_fn(|k| p[k] / stretch[k]) };
        for i in 0..64_000 {
            let tile = [i % 40, i / 40 % 40, i / 1600].map(|x| x - 20);
            if (long(shrunk(tile.map(|x| (x as f64 + 0.5) * size))) - 1.0).abs() < 1.2 * size {
                let at = |i| shrunk(Tiles::corner(tile, i).map(|x| x as f64 * cell));
                tiles.set(
                    tile,
                    (0..Tiles::CORNERS).map(|i| (value(at(i)) / times) as f32).collect(),
                );
            }
        }
        tiles
    };
    let filled = |cell, value: &dyn Fn(P3) -> f64| stretched(cell, [1.0; 3], 1.0, value);
    let waves = |p: P3| long(p) - 1.0 + 0.01 * (20.0 * p[0]).sin() * (15.0 * p[1]).sin();
    let mut cut = filled(1.0 / 128.0, &|p| 1.0 - 0.02 - long(p));
    cut.ends = Some(Box::new(filled(1.0 / 128.0, &|p| 0.3 - p[2].abs())));
    let ball = dice::shape(ShapeKind::Surface(orrastra_field::nurbs::Surface::sphere(1.0)));
    let with = |within, tiles| {
        let all = vec![(within, Arc::new(tiles))];
        let [low, high] = Gauge::new(&ball).size();
        let room = [low.map(|x| x - 0.1), high.map(|x| x + 0.1)];
        let change = Change::Tiles { all, room };
        dice::shape(ShapeKind::Changed {
            of: ball.clone(),
            change,
        })
    };
    // all of one strength, as where a second stroke lies well inside of the first
    let mut blended = Tiles::new(1.0 / 32.0);
    for (at, tile) in filled(blended.cell, &|p| long(p) - 1.1).iter() {
        let weights = vec![Tile::ALL; Tiles::CORNERS];
        blended.put(at, Some(Tile::new(tile.corners().into(), Some(weights)).into()));
    }
    // tiles in all the room, fine ones at the surface, and some places where the shape stays itself
    let mut laid = filled(1.0 / 64.0, &waves);
    let tiles: Vec<_> = laid.iter().map(|(at, _)| at).collect();
    for at in tiles.into_iter().filter(|at| at[2] > 4) {
        laid.put(at, Some(Tile::hole().into()));
    }
    let mut large = Tiles::new(laid.cell * Tiles::CELLS as f64);
    for i in 0..216 {
        let tile = [i % 6, i / 6 % 6, i / 36].map(|x| x - 3);
        let at = |i| Tiles::corner(tile, i).map(|x| x as f64 * large.cell);
        let corners = (0..Tiles::CORNERS).map(|i| waves(at(i)) as f32).collect();
        large.set(tile, corners);
    }
    laid.ends = Some(large.into());
    let laid = with(Within::Laid, laid);
    let joined = |a: &Arc<Shape>, b: &Arc<Shape>| {
        let (a, b) = (a.clone(), vec![b.clone()]);
        let (how, seam) = (Operation::Subtract, Seam::SHARP);
        dice::shape(ShapeKind::Joined { a, b, how, seam })
    };
    let aside = dice::shape(ShapeKind::Placed(
        Spot::new([0.9, 0.2, 0.0], [0.0; 3], 1.0),
        ball.clone(),
    ));
    let shapes = [
        joined(&laid, &aside),
        joined(&aside, &laid),
        laid,
        with(Within::Blend, blended),
        with(Within::Instead, filled(1.0 / 128.0, &waves)),
        with(Within::Cut, cut),
        // as of a thing that was scaled unevenly
        with(Within::Instead, stretched(1.0 / 64.0, [1.0, 1.0, 2.0], 0.3, &waves)),
    ];
    let mut bench = Bench::new();
    let (asked, bad) = compare(&mut bench, &shapes, 1000, &mut Dice(5));
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);

    // where there are tiles the steps they stand for cost nothing: once all of them were still asked
    let parts = bench.parts(&[&ball, &shapes[2]].map(Gauge::new));
    let costs = parts.iter().map(|parts| {
        let of = |i| {
            parts.as_ref().unwrap()[0]
                .ray([9.0, 0.001 * f64::from(i), -0.5], [-1.0, 0.0, 0.0])
                .0
        };
        let hits = bench.meet(&(0..500).map(of).collect::<Vec<_>>());
        hits.iter().map(|hit| hit.solids).sum::<u32>()
    });
    let costs: Vec<_> = costs.collect();
    assert!(4 * costs[1] < costs[0], "{costs:?}");

    // of large cells too the light shows none: each place of a ball faces away from its middle
    let round = with(Within::Instead, filled(1.0 / 16.0, &|p| long(p) - 1.0));
    let parts = bench.parts(&[Gauge::new(&round)]);
    let mut dice = Dice(6);
    let rays: Vec<_> = (0..1000)
        .map(|_| {
            let from = scale(unit(dice.place(1.0)), 9.0);
            let way = unit(sub(dice.place(0.5), from));
            (from, way, parts[0].as_ref().unwrap()[0].ray(from, way))
        })
        .collect();
    let part = &parts[0].as_ref().unwrap()[0];
    let hits = bench.meet(&rays.iter().map(|r| r.2.0).collect::<Vec<_>>());
    for ((from, way, (_, begins)), hit) in rays.iter().zip(hits) {
        let at = add(*from, scale(*way, (begins + f64::from(hit.far)) * part.unit()));
        let off = long(cross(unit(at), hit.up.map(f64::from))).asin().to_degrees();
        assert!(hit.far > 0.0 && off < 0.5, "{off} degrees at {at:?}");
    }
    assert_eq!(bench.card.mistakes(), 0);
}

/// Where a sculpt ends over a bevel or a cut its weight goes from all to nothing within a cell, a long way from 0. Every ray through any of the
/// sculpt then crept, and a render of such a part came to nothing.
#[test]
fn a_weight_that_ends_at_once_makes_no_ray_creep() {
    use orrastra_field::{Change, Tile, Tiles, Within, long};
    let ball = dice::shape(ShapeKind::Surface(orrastra_field::nurbs::Surface::sphere(1.0)));
    let sculpted = |ends_at_once: bool| {
        let mut tiles = Tiles::new(1.0 / 32.0);
        let size = tiles.cell * Tiles::CELLS as f64;
        for i in 0..4096 {
            let tile = [i % 16, i / 16 % 16, i / 256].map(|x| x - 8);
            let middle = tile.map(|x| (x as f64 + 0.5) * size);
            if (long(middle) - 1.0).abs() > 1.5 * size {
                continue;
            }
            let at = |i| Tiles::corner(tile, i).map(|x| x as f64 * tiles.cell);
            let weight = |p: P3| match ends_at_once && long(p) < 0.9 && p[2] > 0.0 {
                true => 0.0,
                false => 1.0,
            };
            let values = (0..Tiles::CORNERS).map(|i| (weight(at(i)) * (long(at(i)) - 1.01)) as f32);
            let weights = (0..Tiles::CORNERS).map(|i| (weight(at(i)) * f64::from(Tile::ALL)) as u16);
            tiles.put(tile, Some(Tile::new(values.collect(), Some(weights.collect())).into()));
        }
        let change = Change::Tiles {
            all: vec![(Within::Blend, Arc::new(tiles))],
            room: [[-1.1; 3], [1.1; 3]],
        };
        let of = ball.clone();
        dice::shape(ShapeKind::Changed { of, change })
    };
    let shapes = [sculpted(false), sculpted(true)];
    let mut bench = Bench::new();
    let (asked, bad) = compare(&mut bench, &shapes, 1000, &mut Dice(7));
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    let work = shapes.map(|shape| {
        let parts = bench.parts(&[Gauge::new(&shape)]);
        let mut dice = Dice(8);
        let mut ray = || {
            let from = scale(unit(dice.place(1.0)), 9.0);
            let way = unit(sub(dice.place(1.0), from));
            parts[0].as_ref().unwrap()[0].ray(from, way).0
        };
        let rays: Vec<_> = (0..1000).map(|_| ray()).collect();
        let mut all: Vec<u32> = bench.meet(&rays).iter().map(|hit| hit.looks).collect();
        all.sort();
        [all[500], all[990]]
    });
    println!("looks of half the rays and of the worst: {work:?}");
    assert!(work[1][0] < 2 * work[0][0] && work[1][1] < 2 * work[0][1], "{work:?}");
    assert_eq!(bench.card.mistakes(), 0);
}

/// A person pushes two rings close together. That is steep there, and only there: it may cost nothing beside it. Each ray once took a hundred
/// times as long.
#[test]
fn rays_are_as_quick_past_sections_close_together() {
    use orrastra_field::{FlowSection, Loft, Section, SectionForm};
    let heights = |gap: f64| [-1.0, -0.5 * gap, 0.5 * gap, 1.0];
    let loft = |gap: f64| {
        let form = [
            SectionForm::Circle,
            SectionForm::Circle,
            SectionForm::Box,
            SectionForm::Box,
        ];
        let sections = heights(gap).into_iter().zip(form).enumerate();
        dice::shape(ShapeKind::Loft(Loft {
            sections: sections
                .map(|(i, (z, form))| Section {
                    form,
                    at: [0.0, 0.0, z],
                    half: [if i < 2 { 0.25 } else { 0.5 }; 2],
                    turn: 0.0,
                })
                .collect(),
            square: [false; 2],
        }))
    };
    let flow = |gap: f64| {
        let sections = heights(gap).into_iter().enumerate().map(|(i, at)| FlowSection {
            at,
            moved: [0.0; 2],
            size: [if i < 2 { 1.0 } else { 2.0 }; 2],
            turn: 0.0,
        });
        dice::shape(ShapeKind::Changed {
            of: trials::block([0.25, 0.25, 1.0]),
            change: Change::Deform(Deform::Flow {
                axis: 2,
                middle: [0.0; 2],
                sections: sections.collect(),
                square: [false; 2],
            }),
        })
    };
    let mut bench = Bench::new();
    for (name, shapes) in [
        ("loft", [0.3, 0.03, 0.003].map(loft)),
        ("flow", [0.3, 0.03, 0.003].map(flow)),
    ] {
        let bad = compare(&mut bench, &shapes, 300, &mut Dice(7)).1;
        assert!(bad.is_empty(), "{name}: {} wrong: {}", bad.len(), bad[0]);
        let work = shapes.map(|shape| {
            let parts = bench.parts(&[Gauge::new(&shape)]);
            let mut dice = Dice(8);
            let mut ray = || {
                let from = scale(unit(dice.place(1.0)), 9.0);
                let way = unit(sub(dice.place(1.0), from));
                parts[0].as_ref().unwrap()[0].ray(from, way).0
            };
            let rays: Vec<_> = (0..2000).map(|_| ray()).collect();
            let looks = bench.meet(&rays).iter().map(|hit| f64::from(hit.looks)).sum::<f64>();
            looks / rays.len() as f64
        });
        println!("{name}: {work:.1?} looks for each ray, 30 cm, 3 cm and 3 mm apart");
        assert!(work[1].max(work[2]) < 3.0 * work[0], "{name}: {work:?}");
    }
    assert_eq!(bench.card.mistakes(), 0);
}

/// A bar along a curve of a thousand parts, as a rope that was wound up.
#[test]
fn a_long_curve_is_met() {
    use orrastra_field::{Change, Deform};
    let turn = |i: u32| {
        let t = f64::from(i) * 0.06;
        [0.5 * t.cos(), 0.5 * t.sin(), 0.02 * t - 0.6]
    };
    let points: Vec<P3> = (0..1000).map(turn).collect();
    let long: f64 = points
        .windows(2)
        .map(|two| orrastra_field::long(sub(two[1], two[0])))
        .sum();
    let bar = dice::shape(ShapeKind::Pulled(dice::block([0.05, 0.03, long])));
    let change = Change::Deform(Deform::Curve { axis: 2, points });
    let shapes = [dice::shape(ShapeKind::Changed { of: bar, change })];
    let mut bench = Bench::new();
    let (asked, bad) = compare(&mut bench, &shapes, 1000, &mut Dice(8));
    assert!(asked >= 1000, "only {asked} rays: it was left out");
    assert!(bad.is_empty(), "{} of {asked} wrong: {}", bad.len(), &bad[0][..300]);
    assert_eq!(bench.card.mistakes(), 0);
}

/// Away from its faces, as with an offset, a free shape is round along its edges and corners, and faces that way. Beside a place where the
/// way out jumps nothing is asked.
#[test]
fn round_edges_of_cages_face_the_right_way() {
    let mut dice = Dice(77);
    let mut shapes = vec![];
    for i in 0..40 {
        let mut cage = |half, at| shape(ShapeKind::Cage(Arc::new(dice.cage(half, at))));
        let (of, other) = (cage([0.7, 0.5, 0.4], [0.0; 3]), cage([0.4, 0.5, 0.6], [0.3, 0.2, 0.1]));
        let size = [0.1, 0.01][i / 5 % 2];
        let (kind, steps) = (SeamKind::Round, 0);
        shapes.push(shape(match i % 5 {
            0 => ShapeKind::Changed {
                of,
                change: Change::Offset(size),
            },
            1 => ShapeKind::Changed {
                of,
                change: Change::Shell(size),
            },
            2 => ShapeKind::Between {
                a: of,
                b: other,
                amount: 0.5,
                grown: 0.0,
            },
            3 => ShapeKind::Joined {
                a: of,
                b: vec![other],
                how: Operation::Union,
                seam: Seam { kind, size, steps },
            },
            _ => ShapeKind::Placed(Spot::HERE, of),
        }));
    }
    let mut bench = Bench::new();
    let gauges: Vec<_> = shapes.iter().map(Gauge::new).collect();
    let parts = bench.parts(&gauges);
    let mut rays = vec![];
    for (i, parts) in parts.iter().enumerate() {
        for _ in 0..200 {
            let from = scale(unit(dice.place(1.0)), 9.0);
            let way = unit(sub(dice.place(0.9), from));
            rays.push((i, from, way, parts.as_ref().unwrap()[0].ray(from, way)));
        }
    }
    let hits = bench.meet(&rays.iter().map(|r| r.3.0).collect::<Vec<_>>());
    let (mut asked, mut wrong) = ([0; 10], [0; 10]);
    for ((i, from, way, (_, begins)), hit) in rays.iter().zip(hits) {
        if hit.far < 0.0 {
            continue;
        }
        let part = &parts[*i].as_ref().unwrap()[0];
        let at = add(*from, scale(*way, (begins + f64::from(hit.far)) * part.unit()));
        let mut probe = gauges[*i].probe();
        let out = unit(probe.normal(at, 1e-5));
        let up: P3 = std::array::from_fn(|r| (0..3).map(|c| part.rows[r][c] * f64::from(hit.up[c])).sum());
        let mut same = |p| orrastra_field::dot(unit(probe.normal(p, 1e-5)), out) > 0.98;
        if (0..12).all(|_| same(add(at, dice.place([0.01, 0.002][*i / 5 % 2])))) {
            asked[i % 10] += 1;
            wrong[i % 10] += usize::from(orrastra_field::dot(unit(up), out) < 0.98);
        }
    }
    assert!(asked.iter().all(|n| *n > 100), "{asked:?}");
    assert!(wrong.iter().sum::<usize>() == 0, "{wrong:?} of {asked:?}");
    assert_eq!(bench.card.mistakes(), 0);
}

#[allow(dead_code)]
#[path = "../../../field/tests/edges/mod.rs"]
mod edges;

/// Where a round begins it lies next to nothing below its wall, and a ray stops a little before both. Dark dots stood along there.
#[test]
fn bevels_face_the_right_way_where_they_begin() {
    let mut bench = Bench::new();
    let normal = [0.2588, 0.0, 0.9659];
    let top = edges::named(ShapeKind::HalfSpace { normal, offset: 0.25 }, "top");
    let block = edges::cube([0.0; 3], [0.7, 0.5, 0.4], "block");
    let pocket = edges::cube([0.0, 0.0, 0.5], [0.2, 0.2, 0.35], "pocket");
    let sharp = edges::joined(&block, vec![top], Operation::Intersect, "tilt");
    let sharp = edges::joined(&sharp, vec![pocket], Operation::Subtract, "in");
    let on_top = |x: f64, y: f64| [x, y, (0.25 - normal[0] * x) / normal[2]];
    let rim = [[0.2, 0.05], [-0.2, 0.05], [0.05, 0.2], [0.05, -0.2]];
    let rim = rim.map(|[x, y]| (on_top(x, y), add(on_top(0.5 * x, 0.5 * y), [0.0, 0.0, 0.5])));
    let (shape, _) = edges::beveled(&sharp, &rim, edges::round(0.015), "bevel");
    let gauge = Gauge::new(&shape);
    let parts = bench.parts(std::slice::from_ref(&gauge)).remove(0).unwrap();
    let (mut probe, mut dice) = (gauge.probe(), Dice(3));
    let (mut rays, mut all) = (vec![], vec![]);
    for _ in 0..20_000 {
        let side = [1.0, -1.0][dice.of(2) as usize];
        let (x, y) = (side * (0.2 + dice.roll(0.017, 0.021)), dice.roll(-0.15, 0.15));
        let at = on_top(x, y);
        let way = unit([dice.roll(-0.8, 0.8), dice.roll(-0.8, 0.8), -1.0]);
        let from = sub(at, scale(way, 0.4));
        let (mut ray, enter) = parts[0].ray(from, way);
        ray.wide = (dice.roll(0.0, 0.001) / parts[0].unit()) as f32;
        rays.push(ray);
        all.push((from, way, enter));
    }
    let mut off = vec![];
    for ((from, way, enter), (ray, hit)) in all.into_iter().zip(rays.iter().zip(bench.meet(&rays))) {
        let there = probe.hit_in(5_100, from, way, 1e3).unwrap();
        let p = add(from, scale(way, there.far));
        let n = normal; // within 8 degrees
        let far = (f64::from(hit.far) + enter) * parts[0].unit();
        let lean = (0..3).map(|k| n[k] * f64::from(hit.up[k])).sum::<f64>();
        if lean < 0.985 || (far - there.far).abs() > 1e-3 {
            let t = (0..3).map(|k| normal[k] * p[k]).sum::<f64>() - 0.25;
            off.push(format!(
                "x {:.6} top {t:.7} wide {} lean {lean:.3} far {:.6} up {:?} {hit:?}",
                p[0],
                ray.wide,
                far - there.far,
                hit.up
            ));
        }
    }
    off.iter().take(25).for_each(|o| println!("OFF {o}"));
    assert!(off.is_empty(), "{} of {}", off.len(), rays.len());
}
