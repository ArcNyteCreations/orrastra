// SPDX-License-Identifier: GPL-3.0-or-later
//! Interior Room: a furnished room behind a flat window, for the houses that nobody goes into. The ray that meets the pane goes on into a
//! box and finds walls, a sofa, a table, a cupboard and a lamp by plain arithmetic, so the room shifts behind the frame as a real one does.

use std::f64::consts::PI;

use anyhow::Result;
use orrastra_geometry::{Compare, Formula, Math, MathTwo, RowMath, ValueKind};

use super::{normal, number, vector, view};
use crate::values::{clamped, color, mixed, quick, values};
use crate::{Call, Data, NodeCode};

pub(crate) const CODES: &[NodeCode] = &[quick("look_room", room)];

type Place = [Formula; 3];

struct Block {
    low: Place,
    high: Place,
    color: Formula,
    glows: bool,
    /// Has a soft shadow on the floor.
    stands: bool,
}

fn both(a: &Formula, b: &Formula) -> Formula {
    a.is(Compare::And, b.clone())
}

fn less(a: &Formula, b: impl Into<Formula>) -> Formula {
    a.is(Compare::Less, b)
}

fn more(a: &Formula, b: impl Into<Formula>) -> Formula {
    a.is(Compare::Greater, b)
}

fn plain(r: f64, g: f64, b: f64) -> Formula {
    Formula::fixed(&[r, g, b], ValueKind::Color)
}

fn exp(f: Formula) -> Formula {
    f.math(Math::Exponent)
}

/// Where a ray goes into a box, whether it does, and how light the side is that it meets: its top most, its ends least.
fn meets(from: &Place, way: &Place, block: &Block) -> [Formula; 3] {
    let at = |to: &Place, k: usize| (&to[k] - &from[k]) / &way[k];
    let pairs: Place = std::array::from_fn(|k| at(&block.low, k));
    let other: Place = std::array::from_fn(|k| at(&block.high, k));
    let near: Place = std::array::from_fn(|k| pairs[k].min(&other[k]));
    let far: Place = std::array::from_fn(|k| pairs[k].max(&other[k]));
    let first = near[0].max(near[1].max(&near[2]));
    let last = far[0].min(far[1].min(&far[2]));
    let ends = near[1]
        .is(Compare::GreaterEqual, &first)
        .choose(&0.8.into(), &0.62.into());
    let side = near[2].is(Compare::GreaterEqual, &first).choose(&1.0.into(), &ends);
    [first.clone(), both(&less(&first, last), &more(&first, 0.0)), side]
}

/// Darker toward a corner so many meters away.
fn corner(far: &Formula, reach: f64, dark: f64) -> Formula {
    1.0 - dark * exp(-(far.max(0.0) / reach))
}

fn room(call: &Call) -> Result<Vec<Data>> {
    let zero = || Formula::number(0.0);
    let one = || Formula::number(1.0);
    let n = Formula::attribute_or("sh_ng", &normal());
    let [nx, ny, nz] = n.picks();
    let flat = more(&nz.abs(), 0.999);
    let across = flat
        .choose(
            &Formula::vector([1.0, 0.0, 0.0]),
            &Formula::vector([0.0, 0.0, 1.0]).cross(&n),
        )
        .unit();
    let up = n.cross(&across);
    let way = -view();
    let small = |x: Formula| less(&x.abs(), 1e-5).choose(&1e-5.into(), &x);
    let [dx, dy, dz] = [small(way.dot(&across)), (-way.dot(&n)).max(1e-4), small(way.dot(&up))];
    let [wide, high, deep] = ["width", "height", "depth"].map(|id| call.value(id).max(0.01));
    let own = || vector([Formula::place().dot(&across), Formula::place().dot(&up), zero()]);
    let at = call.wired("at", ValueKind::Vector).unwrap_or_else(own);
    let moved = call.vector("move");
    let a = (at.pick(0) - moved.pick(0)) / &wide;
    let b = (at.pick(1) - moved.pick(2)) / &high;
    let (which_a, which_b) = (a.floor(), b.floor());
    // numbers of its own for each room: by its place on the wall, the way the wall looks, and the object
    let facing = (ny.with(MathTwo::Arctangent, nx) * (4.0 / PI) + 0.31).floor();
    let seed = call.value("seed") + number("obj_random", 0.5) * 61.0;
    let chance = [0.0, 100.0, 200.0, 300.0].map(|k| {
        let from = vector([which_a.clone(), which_b.clone(), &facing * 7.0 + k]);
        Formula::rows(
            RowMath::WhiteColor,
            &[&Formula::together(&[from, seed.clone()])],
            ValueKind::Color,
        )
    });
    let r: [Place; 4] = chance.each_ref().map(|c| c.picks());
    let lit = less(&r[0][0], call.value("lit")).choose(&one(), &zero());
    let turned = less(&r[0][1], 0.5); // half of them the other way round
    let x = (&a - &which_a) * &wide;
    let from = [turned.choose(&(&wide - &x), &x), zero(), (&b - &which_b) * &high];
    let way = [turned.choose(&-&dx, &dx), dy, dz];
    // the empty room: the first wall on the ray's way
    let to: Place = std::array::from_fn(|k| {
        let end = [&wide, &deep, &high][k];
        more(&way[k], 0.0).choose(&(end - &from[k]), &-&from[k]) / &way[k]
    });
    let mut far = to[0].min(to[1].min(&to[2]));
    let [on_side, on_back] = [0, 1].map(|k: usize| to[k].is(Compare::LessEqual, &far));
    let mut q: Place = std::array::from_fn(|k| &from[k] + &way[k] * &far);
    let variety = call.value("variety");
    let tint = |c: Formula, by: &Formula, much: f64| {
        let by = (0.35 + by * 1.1).sized(3);
        color(c * mixed(&plain(1.0, 1.0, 1.0), &by, &(&variety * much)))
    };
    let walls = tint(call.color("walls"), &chance[1], 0.8);
    let floor = tint(call.color("floor"), &r[2][0], 0.7);
    let gap = more(&((&q[0] / 0.14).math(Math::Fraction) - 0.5).abs(), 0.47);
    let boards = 0.88 + 0.12 * gap.choose(&zero(), &one());
    let ground = less(&way[2], 0.0);
    let level = ground.choose(&(floor * boards), &plain(0.8, 0.8, 0.78));
    let mut paint = color(on_side.choose(&(&walls * 0.85), &on_back.choose(&walls, &level)));
    let low_high = corner(&q[2], 0.2, 0.4) * corner(&(&high - &q[2]), 0.3, 0.3);
    let left_right = corner(&q[0], 0.3, 0.4) * corner(&(&wide - &q[0]), 0.3, 0.4);
    let end = corner(&(&deep - &q[1]), 0.3, 0.4);
    let level = &left_right * &end;
    let mut shade = on_side.choose(&(end * &low_high), &on_back.choose(&(left_right * low_high), &level));
    let on_wall = on_side.is(Compare::Or, &on_back);
    paint = both(&on_wall, &less(&q[2], 0.1)).choose(&plain(0.75, 0.73, 0.7), &paint);
    let mut glow = zero();
    let lamp = [
        &wide - (&wide * 0.12).min(0.45),
        &deep - (&deep * 0.12).min(0.5),
        &high * 0.55,
    ];
    if call.on("furniture") {
        let k = &high / 2.8;
        let sofa_wide = (1.5 + 0.8 * &r[1][0]).min(&wide * 0.6);
        let sofa = 0.08 * &wide + &r[1][1] * (0.72 * &wide - &sofa_wide);
        let cloth = tint(plain(0.35, 0.33, 0.32), &chance[2], 1.0);
        let wood = tint(plain(0.3, 0.17, 0.09), &r[2][2], 0.6);
        // a door in the side wall, and a picture over the sofa
        let there = both(&less(&(&q[1] - 0.3 * &deep).abs(), 0.45), &less(&q[2], 2.05 * &k));
        let door = both(&both(&on_side, &more(&way[0], 0.0)), &there);
        paint = door.choose(&(&wood * 1.6), &paint);
        let aside = (&q[0] - (&sofa + 0.5 * &sofa_wide)).abs();
        let above = (&q[2] - 1.55 * &k).abs();
        let half = 0.3 + 0.25 * &r[3][0];
        let inside = |less_by: f64| both(&less(&aside, &half - less_by), &less(&above, 0.3 * &k - less_by));
        let painted = mixed(&chance[3], &plain(0.8, 0.78, 0.7), &0.4.into());
        let framed = inside(0.04).choose(&painted, &plain(0.04, 0.03, 0.03));
        paint = both(&on_back, &inside(0.0)).choose(&framed, &paint);
        let (cup_high, cup_at) = ((0.8 + 1.2 * &r[1][2]) * &k, 0.3 * &deep);
        let cup = less(&r[3][1], 0.7).choose(&0.42.into(), &(-1.0).into()); // not every room has one
        let table = [
            (0.38 + 0.24 * &r[2][1]) * &wide,
            0.45 * &deep,
            (0.42 + 0.32 * &r[3][2]) * &k,
        ];
        let half = less(&r[2][0], 0.8).choose(&one(), &(-1.0).into()) * (&wide * 0.18).min(0.65);
        let (front, back, right) = (&deep - 0.95, &deep - 0.05, &sofa + &sofa_wide);
        let block = |low: Place, high: Place, color: Formula, glows: bool, stands: bool| Block {
            low,
            high,
            color,
            glows,
            stands,
        };
        let around = |[x, y, z]: &Place, [a, b, c]: [Formula; 3]| {
            let c = [z - &c, z + c];
            let [low, high] = c;
            ([x - &a, y - &b, low], [x + a, y + b, high])
        };
        let s = |k: f64| Formula::number(k);
        let on_floor = |(low, high): (Place, Place)| ([low[0].clone(), low[1].clone(), zero()], high);
        let top = around(&table, [half.clone(), s(0.4), s(0.05)]);
        let top = (top.0, [top.1[0].clone(), top.1[1].clone(), table[2].clone()]);
        let foot = [table[0].clone(), table[1].clone(), &table[2] - 0.05];
        let foot = on_floor(around(&foot, [0.1 * &half, s(0.06), zero()]));
        let pole = [lamp[0].clone(), lamp[1].clone(), &lamp[2] - 0.1];
        let pole = on_floor(around(&pole, [s(0.015), s(0.015), zero()]));
        let bulb = around(&lamp, [s(0.17), s(0.17), s(0.15)]);
        let from_left = [sofa.clone(), front.clone(), zero()];
        let blocks = [
            block(
                from_left.clone(),
                [right.clone(), back.clone(), 0.43 * &k],
                cloth.clone(),
                false,
                true,
            ),
            block(
                [sofa.clone(), &deep - 0.3, zero()],
                [right.clone(), back.clone(), 0.85 * &k],
                &cloth * 0.9,
                false,
                false,
            ),
            block(
                from_left,
                [&sofa + 0.16, back.clone(), 0.62 * &k],
                &cloth * 0.95,
                false,
                false,
            ),
            block(
                [&right - 0.16, front, zero()],
                [right, back, 0.62 * &k],
                cloth * 0.95,
                false,
                false,
            ),
            block(
                [zero(), cup_at.clone(), zero()],
                [cup, cup_at + 0.3 * &deep, cup_high],
                wood.clone(),
                false,
                true,
            ),
            block(top.0, top.1, &wood * 1.3, false, false),
            block(foot.0, foot.1, wood, false, true),
            block(pole.0, pole.1, plain(0.05, 0.05, 0.05), false, true),
            block(bulb.0, bulb.1, plain(0.8, 0.74, 0.62), true, false),
        ];
        let mut stood = one();
        for b in blocks.iter().filter(|b| b.stands) {
            let [x, y] = [0, 1].map(|i: usize| (&b.low[i] - &q[i]).max(&q[i] - &b.high[i]).max(0.0));
            let there = more(&b.high[0], &b.low[0]).choose(&one(), &zero());
            stood = stood * (1.0 - 0.5 * there * exp(-((&x * &x + &y * &y).math(Math::Root) / 0.12)));
        }
        shade = both(&ground, &on_wall.is(Compare::Equal, 0.0)).choose(&(&shade * stood), &shade);
        for b in &blocks {
            let [near, hit, side] = meets(&from, &way, b);
            let hit = both(&hit, &less(&near, &far));
            far = hit.choose(&near, &far);
            paint = hit.choose(&b.color, &paint);
            shade = hit.choose(&side, &shade);
            glow = hit.choose(&if b.glows { one() } else { zero() }, &glow);
        }
        q = std::array::from_fn(|k| &from[k] + &way[k] * &far);
        let t = clamped(&(&q[2] / 0.5));
        let low = 0.75 + 0.25 * (&t * &t * (3.0 - 2.0 * &t));
        shade = shade * less(&q[2], 0.6).choose(&low, &one());
    }
    // daylight falls off into the room, the lamp's around it
    let daylight = call.value("daylight");
    let day = &daylight * (0.12 + 0.88 * exp(-0.9 * &q[1] / &high));
    let away = (0..3).map(|k| (&q[k] - &lamp[k]) * (&q[k] - &lamp[k]));
    let away = away.reduce(|a, b| a + b).unwrap_or_else(zero);
    let warm = crate::values::colors::glowing(&call.value("warmth"));
    let [red, green, blue] = warm.picks();
    let warm = &warm / (0.2126 * red + 0.7152 * green + 0.0722 * blue).max(1e-6);
    let bulb = call.value("lamps") * &lit;
    let around = &shade * &bulb * (0.22 + 1.1 / (1.0 + away)) * (1.0 - &glow);
    let mut light = &paint * (shade * day) + &paint * &warm * around + &warm * (&bulb * glow * 4.0);
    let curtains = call.value("curtains");
    if curtains.everywhere().is_none_or(|c| c[0] != 0.0) {
        let near = 0.06 / &way[1];
        let (x, z) = (&from[0] + &way[0] * &near, &from[2] + &way[2] * &near);
        let not_shut = less(&curtains, 0.999).choose(&one(), &zero());
        let some = more(&curtains, 0.0).choose(&0.5.into(), &zero());
        let drawn = clamped(&(&curtains + (&r[3][2] - 0.5) * 0.9 * not_shut)) * some * &wide;
        let side = less(&x, &drawn).is(Compare::Or, more(&x, &wide - &drawn));
        let there = both(
            &both(&more(&z, 0.0), &less(&z, &high)),
            &both(&more(&x, 0.0), &less(&x, &wide)),
        );
        let hung = both(&less(&near, &far), &both(&side, &there));
        let waves = &x * (2.0 * PI / 0.13) + 1.5 * (&x * 9.0).math(Math::Sine);
        let folds = 0.8 + 0.2 * waves.math(Math::Sine);
        let cloth = tint(plain(0.62, 0.58, 0.52), &chance[3], 1.0);
        let shown = &cloth * (&folds * daylight) + cloth * warm * (folds * bulb * 0.3);
        light = hung.choose(&shown, &light);
        far = hung.choose(&near, &far);
    }
    values([color(light), far, lit, r[0][2].clone()])
}
