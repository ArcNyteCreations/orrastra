// SPDX-License-Identifier: GPL-3.0-or-later
//! The card meets a shape where src/gauge.rs of the field crate does, which works everything out in full.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use orrastra_field::{Change, Gauge, Operation, Pattern, Seam, Shape, ShapeKind, add, scale, sub, unit};

use super::*;
use crate::programs::side_by_side;
use crate::trials;

#[path = "../../../field/tests/dice/mod.rs"]
mod dice;
use dice::Dice;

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

struct Bench {
    card: Arc<Card>,
    turns: Turns,
    recipes: Recipes,
    meet: Compute,
}

impl Bench {
    fn new() -> Bench {
        let card = Arc::new(Card::open(None).unwrap());
        let code = orrastra_gpu::code!("meet");
        let [take, cut, meet] = side_by_side(&card, [(CODE, "take_blocks"), (CODE, "cut_up"), (code, "meet")]).unwrap();
        Bench {
            turns: Turns::new(&card).unwrap(),
            recipes: Recipes::new(Arc::new([take, cut])),
            meet,
            card,
        }
    }

    fn meet(&mut self, rays: &[Ray]) -> Vec<Hit> {
        let (card, turns) = (&self.card, &mut self.turns);
        let from = Buffer::of(card, rays).unwrap();
        let hits = Buffer::new(card, (rays.len() * size_of::<Hit>()) as u64, Memory::Card).unwrap();
        let back = Buffer::new(card, hits.bytes(), Memory::Read).unwrap();
        let mut work = begun(turns).unwrap();
        let told = [from.address(), hits.address(), rays.len() as u64];
        work.compute(&self.meet, &told, [rays.len().div_ceil(64) as u32, 1, 1]);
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
        let mut placed = |(written, spots): (Arc<Written>, Vec<orrastra_field::Spot>)| -> Vec<Part> {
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
    let there = probe.hit(begins, way, 1e3).map(|found| found.far + enter);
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
            // what has no end is cut off by its box, and there is no way out of that
            let ends = part.written.high[0] - part.written.low[0] < 1e3;
            if hit.out == -3.0 || hit.out == -2.0 && ends {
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
    // some have a smooth surface, which has no steps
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

/// However a shape is put together, the card meets the surface where the gauge does.
#[test]
fn chance_shapes_are_met_where_they_are() {
    let mut bench = Bench::new();
    let (mut bad, mut seen) = (vec![], HashSet::new());
    for seed in 0..3 {
        let recipes: Vec<_> = (0..100).map(|i| chance_shape(1000 * seed + i)).collect();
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
        let wrong = compare(&mut bench, &recipes, 40, &mut Dice(seed)).1;
        bad.extend(wrong.into_iter().map(|one| format!("{seed}/{one}")));
    }
    // Found among thousands: bent and then made thicker. Cells near the middle of the bend had forgotten a part, for few rays to see
    let found = compare(&mut bench, &[chance_shape(71_001)], 10_000, &mut Dice(3)).1;
    bad.extend(found.into_iter().map(|one| format!("71/{one}")));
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
