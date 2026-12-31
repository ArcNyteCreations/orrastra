// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the color nodes of Cycles (kernel/svm/color_util.h, util/color.h; tables of kernel/tables.h),
// SPDX-FileCopyrightText: 2011-2026 Blender Foundation, Apache-2.0.
//! Colors, and curves and ramps that a person draws.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::{Compare, Formula, Math, MathTwo, RowMath, ValueKind};

use super::maths::{broken, smooth, some_value};
use super::{clamped, color, each, mixed, quick, values};
use crate::{Call, Data, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("value_blackbody", |call| values([glowing(&call.value("kelvin"))])),
    quick("value_colour_adjust", adjust),
    quick("value_combine", |call| {
        let v = Formula::join(["x", "y", "z"].map(|id| call.value(id)));
        values([match call.word("as") {
            "vector" => v,
            "hsv" => from_hsv(&v),
            "hsl" => from_hsl(&v),
            _ => color(v),
        }])
    }),
    quick("value_curve", curve),
    quick("value_ramp", |call| {
        let made = color(ramp(
            &stops(call.word("ramp"))?,
            &call.value("factor"),
            call.word("how"),
        ));
        values([made.clone(), made.sized(1)])
    }),
    quick("value_separate", |call| {
        let v = call.any("value").unwrap_or_else(|| 0.0.into()).sized(3);
        let parts = match call.word("as") {
            "hsv" => to_hsv(&v),
            "hsl" => to_hsl(&v),
            _ => v.clone(),
        };
        values([parts.pick(0), parts.pick(1), parts.pick(2), color(v).sized(1)])
    }),
    quick("value_wavelength", |call| {
        let t = (call.value("nm") - 380.0) / 400.0;
        let parts = [0, 1, 2].map(|k| {
            let light = SEEN.map(|xyz| {
                let sum: f64 = (0..3).map(|i| f64::from(xyz[i]) * 1e-4 * FROM_XYZ[k][i]).sum();
                (sum / 2.52) as f32
            });
            table(light.into(), &t)
        });
        let inside = t
            .is(Compare::GreaterEqual, 0.0)
            .is(Compare::And, t.is(Compare::Less, 1.0));
        let made = Formula::join(parts).max(0.0);
        values([color(inside.choose(&made, &Formula::vector([0.0; 3])))])
    }),
];

const FROM_XYZ: [[f64; 3]; 3] = [
    [3.2404542, -1.5371385, -0.4985314],
    [-0.9692660, 1.8760108, 0.0415560],
    [0.0556434, -0.2040259, 1.0572252],
];

/// What the eye sees of light of 380 to 780 nm (CIE 1931), in 10,000ths.
#[rustfmt::skip]
const SEEN: [[u16; 3]; 81] = [
    [14, 0, 65], [22, 1, 105], [42, 1, 201], [76, 2, 362], [143, 4, 679], [232, 6, 1102], [435, 12, 2074],
    [776, 22, 3713], [1344, 40, 6456], [2148, 73, 10391], [2839, 116, 13856], [3285, 168, 16230], [3483, 230, 17471],
    [3481, 298, 17826], [3362, 380, 17721], [3187, 480, 17441], [2908, 600, 16692], [2511, 739, 15281],
    [1954, 910, 12876], [1421, 1126, 10419], [956, 1390, 8130], [580, 1693, 6162], [320, 2080, 4652],
    [147, 2586, 3533], [49, 3230, 2720], [24, 4073, 2123], [93, 5030, 1582], [291, 6082, 1117], [633, 7100, 782],
    [1096, 7932, 573], [1655, 8620, 422], [2257, 9149, 298], [2904, 9540, 203], [3597, 9803, 134], [4334, 9950, 87],
    [5121, 10000, 57], [5945, 9950, 39], [6784, 9786, 27], [7621, 9520, 21], [8425, 9154, 18], [9163, 8700, 17],
    [9786, 8163, 14], [10263, 7570, 11], [10567, 6949, 10], [10622, 6310, 8], [10456, 5668, 6], [10026, 5030, 3],
    [9384, 4412, 2], [8544, 3810, 2], [7514, 3210, 1], [6424, 2650, 0], [5419, 2170, 0], [4479, 1750, 0],
    [3608, 1382, 0], [2835, 1070, 0], [2187, 816, 0], [1649, 610, 0], [1212, 446, 0], [874, 320, 0], [636, 232, 0],
    [468, 170, 0], [329, 119, 0], [227, 82, 0], [158, 57, 0], [114, 41, 0], [81, 29, 0], [58, 21, 0], [41, 15, 0],
    [29, 10, 0], [20, 7, 0], [14, 5, 0], [10, 4, 0], [7, 2, 0], [5, 2, 0], [3, 1, 0], [2, 1, 0], [2, 1, 0], [1, 0, 0],
    [1, 0, 0], [1, 0, 0], [0, 0, 0],
];

/// Straight lines between numbers at even steps from 0 to 1.
fn table(numbers: Vec<f32>, t: &Formula) -> Formula {
    Formula::rows(RowMath::table(numbers), &[t], ValueKind::Number)
}

fn equal(a: &Formula, b: impl Into<Formula>) -> Formula {
    a.is(Compare::Equal, b)
}

fn differ(a: &Formula, b: impl Into<Formula>) -> Formula {
    a.is(Compare::NotEqual, b)
}

fn ends(v: &Formula) -> [Formula; 2] {
    let [r, g, b] = v.picks();
    [r.max(g.max(&b)), r.min(g.min(&b))]
}

fn to_hsv(v: &Formula) -> Formula {
    let ([r, g, b], [high, low]) = (v.picks(), ends(v));
    let wide = &high - &low;
    let zero = Formula::number(0.0);
    let s = differ(&high, 0.0).choose(&(&wide / &high), &zero);
    let [x, y, z] = [&r, &g, &b].map(|c| (&high - c) / &wide);
    let h = equal(&g, &high).choose(&(2.0 + &x - &z), &(4.0 + &y - &x));
    let h = equal(&r, &high).choose(&(&z - &y), &h) / 6.0;
    let h = h.is(Compare::Less, 0.0).choose(&(&h + 1.0), &h);
    Formula::join([differ(&s, 0.0).choose(&h, &zero), s, high])
}

fn from_hsv(hsv: &Formula) -> Formula {
    let [h, s, v] = hsv.picks();
    let h = equal(&h, 1.0).choose(&0.0.into(), &h) * 6.0;
    let side = h.floor();
    let q = h - &side;
    let p = &v * (1.0 - &s);
    let (q, t) = (&v * (1.0 - &s * &q), &v * (1.0 - &s * (1.0 - &q)));
    let sides = [[&t, &p, &v], [&p, &q, &v], [&p, &v, &t], [&q, &v, &p], [&v, &t, &p]];
    let of = |all: [&Formula; 3]| Formula::join(all.map(Formula::clone));
    let mut made = of([&v, &p, &q]);
    for (k, all) in sides.into_iter().enumerate() {
        made = equal(&side, 4.0 - k as f64).choose(&of(all), &made);
    }
    color(differ(&s, 0.0).choose(&made, &of([&v, &v, &v])))
}

fn to_hsl(v: &Formula) -> Formula {
    let ([r, g, b], [high, low]) = (v.picks(), ends(v));
    let (wide, sum) = (&high - &low, &high + &low);
    let (zero, light) = (Formula::number(0.0), (&sum / 2.0).min(1.0));
    let bright = &wide / (2.0 - &high - &low);
    let s = light.is(Compare::Greater, 0.5).choose(&bright, &(&wide / &sum));
    let red = (&g - &b) / &wide + g.is(Compare::Less, &b).choose(&6.0.into(), &zero);
    let h = equal(&high, &g).choose(&((&b - &r) / &wide + 2.0), &((&r - &g) / &wide + 4.0));
    let h = equal(&high, &r).choose(&red, &h) / 6.0;
    let gray = Formula::join([zero.clone(), zero, light.clone()]);
    equal(&wide, 0.0).choose(&gray, &Formula::join([h, s, light]))
}

fn from_hsl(hsl: &Formula) -> Formula {
    let [h, s, light] = hsl.picks();
    let h = h * 6.0;
    let pure = Formula::join([
        clamped(&((&h - 3.0).abs() - 1.0)),
        clamped(&(2.0 - (&h - 2.0).abs())),
        clamped(&(2.0 - (&h - 4.0).abs())),
    ]);
    color((pure - 0.5) * ((1.0 - (&light * 2.0 - 1.0).abs()) * s) + light)
}

/// Two colors put together as Blender's Mix does it.
pub(super) fn blend(mode: &str, a: &Formula, b: &Formula, t: &Formula) -> Result<Formula> {
    let left = 1.0 - t;
    let (zero, one) = (Formula::number(0.0), Formula::number(1.0));
    // with the hue, saturation or value of b
    let hsv = || (to_hsv(a).picks::<3>(), to_hsv(b).picks::<3>());
    Ok(color(match mode {
        "mix" => mixed(a, b, t),
        "darken" => mixed(a, &a.min(b), t),
        "multiply" => a * (&left + b * t),
        "burn" => each([a, b], |[x, y]| {
            let d = &left + t * &y;
            let burnt = clamped(&(1.0 - (1.0 - x) / &d));
            d.is(Compare::LessEqual, 0.0).choose(&zero, &burnt)
        }),
        "lighten" => mixed(a, &a.max(b), t),
        "screen" => 1.0 - (&left + (1.0 - b) * t) * (1.0 - a),
        "dodge" => each([a, b], |[x, y]| {
            let d = 1.0 - t * &y;
            let light = d.is(Compare::LessEqual, 0.0).choose(&one, &(&x / &d).min(1.0));
            equal(&x, 0.0).choose(&x, &light)
        }),
        "add" => a + b * t,
        "overlay" => each([a, b], |[x, y]| {
            let dark = &x * (&left + t * &y * 2.0);
            let light = 1.0 - (&left + t * (1.0 - &y) * 2.0) * (1.0 - &x);
            x.is(Compare::Less, 0.5).choose(&dark, &light)
        }),
        "soft_light" => {
            let screen = 1.0 - (1.0 - b) * (1.0 - a);
            a * &left + ((1.0 - a) * b * a + a * screen) * t
        }
        "linear_light" => a + (b * 2.0 - 1.0) * t,
        "difference" => mixed(a, &(a - b).abs(), t),
        "exclusion" => mixed(a, &(a + b - a * b * 2.0), t).max(0.0),
        "subtract" => a - b * t,
        "divide" => each([a, b], |[x, y]| differ(&y, 0.0).choose(&(&left * &x + t * &x / &y), &x)),
        "hue" => {
            let ([_, s, v], [h, other, _]) = hsv();
            let turned = from_hsv(&Formula::join([h, s, v]));
            differ(&other, 0.0).choose(&mixed(a, &turned, t), a)
        }
        "saturation" => {
            let ([h, s, v], [_, other, _]) = hsv();
            let new = from_hsv(&Formula::join([h, mixed(&s, &other, t), v]));
            differ(&s, 0.0).choose(&new, a)
        }
        "colour" => {
            let ([.., v], [h, s, _]) = hsv();
            let new = from_hsv(&Formula::join([h, s.clone(), v]));
            differ(&s, 0.0).choose(&mixed(a, &new, t), a)
        }
        "value" => {
            let ([h, s, v], [.., other]) = hsv();
            from_hsv(&Formula::join([h, s, mixed(&v, &other, t)]))
        }
        other => bail!("there is no way to mix called {other}"),
    }))
}

fn adjust(call: &Call) -> Result<Vec<Data>> {
    let mut c = call.color("colour");
    // what would change nothing is left out, so it can't cost digits either
    let changes = |id: &str, neutral: f64| {
        call.wired(id, ValueKind::Number).is_some() || call.number(id) as f32 != neutral as f32
    };
    if changes("hue", 0.5) || changes("saturation", 1.0) || changes("value", 1.0) {
        let [h, s, v] = to_hsv(&c).picks();
        let new = from_hsv(&Formula::join([
            (h + call.value("hue") + 0.5).math(Math::Fraction),
            clamped(&(s * call.value("saturation"))),
            v * call.value("value"),
        ]));
        c = mixed(&c, &new, &call.value("factor")).max(0.0);
    }
    if changes("brightness", 0.0) || changes("contrast", 0.0) {
        let contrast = call.value("contrast");
        c = (&c * (1.0 + &contrast) + (call.value("brightness") - &contrast * 0.5)).max(0.0);
    }
    if changes("gamma", 1.0) {
        let gamma = call.value("gamma");
        let new = each([&c], |[x]| {
            x.is(Compare::Greater, 0.0).choose(&x.with(MathTwo::Power, &gamma), &x)
        });
        c = equal(&gamma, 0.0).choose(&Formula::vector([1.0; 3]), &new);
    }
    if changes("invert", 0.0) {
        let t = call.value("invert");
        c = (1.0 - &c) * &t + &c * (1.0 - &t);
    }
    values([color(c)])
}

/// From this many kelvin on: red as a/t + b*t + c, green the same, and blue as a cubic.
type Glow = (f64, [f64; 3], [f64; 3], [f64; 4]);
const GLOWING: [Glow; 7] = [
    (
        800.0,
        [1.61919106e3, -2.05010916e-3, 5.02995757],
        [-4.88999748e2, 6.04330754e-4, -7.55807526e-2],
        [5.96945309e-11, -4.85742887e-8, -9.70622247e-5, -4.07936148e-3],
    ),
    (
        965.0,
        [2.48845471e3, -1.11330907e-3, 3.22621544],
        [-7.55994277e2, 3.16730098e-4, 4.78306139e-1],
        [2.40430366e-11, 5.55021075e-8, -1.98503712e-4, 2.89312858e-2],
    ),
    (
        1167.0,
        [3.34143193e3, -4.86551192e-4, 1.76486769],
        [-1.02363977e3, 1.20223470e-4, 9.36662319e-1],
        [-1.40949732e-11, 1.89878968e-7, -3.56632824e-4, 9.10767778e-2],
    ),
    (
        1449.0,
        [4.09461742e3, -1.27446582e-4, 7.25731635e-1],
        [-1.26571316e3, 4.87340896e-6, 1.27054498],
        [-3.61460868e-11, 2.84822009e-7, -4.93211319e-4, 1.56723440e-1],
    ),
    (
        1902.0,
        [4.67028036e3, 2.91258199e-5, 1.26703442e-1],
        [-1.42529332e3, -4.01150431e-5, 1.43972784],
        [-1.97075738e-11, 1.75359352e-7, -2.50542825e-4, -2.22783266e-2],
    ),
    (
        3315.0,
        [4.59509185e3, 2.87495649e-5, 1.50345020e-1],
        [-1.17554822e3, -2.16378048e-5, 1.30408023],
        [-1.61997957e-13, -1.64216008e-8, 3.86216271e-4, -7.38077418e-1],
    ),
    (
        6365.0,
        [3.78717450e3, 9.35907826e-6, 3.99075871e-1],
        [-5.00799571e2, -4.59832026e-6, 1.09098763],
        [6.72650283e-13, -2.73078809e-8, 4.24098264e-4, -7.52335691e-1],
    ),
];

/// The color of something hot, about as bright at every temperature.
pub(crate) fn glowing(t: &Formula) -> Formula {
    let mut made = Formula::vector([5.413294490189271, -0.20319390035873933, -0.0822535242887164]);
    for (from, r, g, b) in GLOWING {
        let warm = |[a, b, c]: [f64; 3]| a / t + b * t + c;
        let blue = ((b[0] * t + b[1]) * t + b[2]) * t + b[3];
        let here = Formula::join([warm(r), warm(g), blue]);
        made = t.is(Compare::GreaterEqual, from).choose(&here, &made);
    }
    let hottest = Formula::vector([0.8262954810464208, 0.9945080501520986, 1.566307710274283]);
    color(t.is(Compare::GreaterEqual, 12000.0).choose(&hottest, &made).max(0.0))
}

/// `0: 0 0 0, 1: 1 0.5 0` as places with colors, in order.
fn stops(text: &str) -> Result<Vec<(f64, [f64; 3])>> {
    const LIKE: &str = "like 0: 0 0 0, 1: 1 0.5 0";
    let mut all = vec![];
    for part in text.split([',', ';']).filter(|part| !part.trim().is_empty()) {
        let read = || {
            let (at, color) = part.split_once(':').unwrap_or((part, ""));
            let color = color.split_whitespace().map(typed).collect::<Option<Vec<f64>>>()?;
            Some((typed(at)?, color))
        };
        let (at, color) = read().ok_or_else(|| anyhow!("a ramp is stops {LIKE}; can't read {:?}", part.trim()))?;
        let color = match color[..] {
            [one] => [one; 3],
            [r, g, b] => [r, g, b],
            _ => bail!("a stop is a place and a color, {LIKE}"),
        };
        ensure!(
            at.is_finite() && color.iter().all(|x| x.is_finite()),
            "a ramp has a number that is too big"
        );
        all.push((at, color));
    }
    ensure!((1..=32).contains(&all.len()), "a ramp has 1 to 32 stops, {LIKE}");
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(all)
}

/// A number as Python reads it from a text.
pub(super) fn typed(text: &str) -> Option<f64> {
    let text = text.trim();
    let fine = !text.starts_with('_') && !text.ends_with('_') && !text.contains("__");
    text.replace('_', "").parse().ok().filter(|_| fine)
}

fn ramp(stops: &[(f64, [f64; 3])], t: &Formula, how: &str) -> Formula {
    let mut places: Vec<f64> = stops.iter().map(|s| s.0).collect();
    let mut colors: Vec<Formula> = stops.iter().map(|s| Formula::fixed(&s.1, ValueKind::Color)).collect();
    let curved = matches!(how, "spline" | "cardinal") && stops.len() > 1;
    if curved {
        // the curve goes on to both ends
        places.insert(0, places[0].min(0.0));
        places.push(places[places.len() - 1].max(1.0));
        colors.insert(0, colors[0].clone());
        colors.push(colors[colors.len() - 1].clone());
    }
    let last = colors.len() - 1;
    let mut made = colors[0].clone();
    for k in 1..=last {
        if how == "constant" {
            made = t.is(Compare::GreaterEqual, places[k]).choose(&colors[k], &made);
            continue;
        }
        let from = places[k - 1];
        // as numbers of 32 bits, as the places are
        let u = clamped(&((t - from) / (places[k] - from).max(1e-9)));
        let u = if how == "ease" { smooth(&u) } else { u };
        let part = if curved {
            let near = [k.saturating_sub(2), k - 1, k, (k + 1).min(last)];
            let all = weights(&u, how).into_iter().zip(near).map(|(w, i)| &colors[i] * w);
            clamped(&all.reduce(|a, b| a + b).expect("four"))
        } else {
            mixed(&colors[k - 1], &colors[k], &u)
        };
        made = match curved && k == 1 {
            true => part,
            false => t.is(Compare::GreaterEqual, from).choose(&part, &made),
        };
    }
    made
}

/// How much of four stops in a row a place `u` between the middle two takes.
fn weights(u: &Formula, how: &str) -> [Formula; 4] {
    let v = &(1.0 - u);
    if how == "spline" {
        // near the stops, not through them
        let side = |x: &Formula| x * x * x * (1.0 / 6.0);
        let middle = |x: &Formula| x * x * x * 0.5 - x * x + 2.0 / 3.0;
        return [side(v), middle(u), middle(v), side(u)];
    }
    let c = 0.71; // through the stops, as Blender's cardinal
    let side = |x: &Formula| c * x * x * (x - 1.0);
    let middle = |x: &Formula| (2.0 - c) * x * x * x + (c - 3.0) * x * x + 1.0;
    [side(v), middle(u), middle(v), side(u)]
}

fn curve(call: &Call) -> Result<Vec<Data>> {
    let x = some_value(call);
    let main = Curve::read(call.word("curve"))?;
    let bent = if x.size() == 1 {
        main.at(&x)
    } else {
        let mut parts = vec![];
        for (k, id) in ["red", "green", "blue"].into_iter().enumerate().take(x.size()) {
            let c = main.at(&x.pick(k));
            parts.push(match call.word(id).trim() {
                "" => c,
                own => Curve::read(own)?.at(&c),
            });
        }
        Formula::together(&parts).sized(x.size())
    };
    values([mixed(&x, &bent, &call.value("factor")).named(broken(x.kind()))])
}

/// A line that a person drew through points, from left to right.
struct Curve {
    ends: [f64; 2],
    heights: Vec<f32>,
}

impl Curve {
    fn read(text: &str) -> Result<Curve> {
        let mut points = vec![];
        for part in text
            .split(|c: char| c == ';' || c.is_whitespace())
            .filter(|p| !p.is_empty())
        {
            let (x, y) = part.split_once(',').unwrap_or((part, ""));
            let point = typed(x).zip(typed(y));
            let (x, y) = point.ok_or_else(|| anyhow!("a curve is points like 0,0 0.5,0.8 1,1; can't read {part:?}"))?;
            ensure!(x.is_finite() && y.is_finite(), "a curve has a number that is too big");
            points.push([x, y]);
        }
        ensure!(
            (2..=64).contains(&points.len()),
            "a curve has 2 to 64 points, like 0,0 0.5,0.8 1,1"
        );
        points.sort_by(|a, b| a.partial_cmp(b).expect("no odd numbers"));
        let (low, high) = (points[0][0], points[points.len() - 1][0]);
        let ends = [low, if high > low { high } else { low + 1.0 }];
        Ok(Curve {
            heights: heights(&points, ends),
            ends,
        })
    }

    /// Past its ends it stays level.
    fn at(&self, x: &Formula) -> Formula {
        let [low, high] = self.ends;
        let wide = Formula::number(high) - low;
        table(self.heights.clone(), &clamped(&((x - low) / wide)))
    }
}

/// The curve at 257 even places: Bezier pieces with automatic handles.
fn heights(p: &[[f64; 2]], [low, high]: [f64; 2]) -> Vec<f32> {
    type Two = [f64; 2];
    const EVEN: usize = 256;
    let long = |v: Two| libm::hypot(v[0], v[1]);
    let add = |a: Two, b: Two, much: f64| -> Two { [a[0] + b[0] * much, a[1] + b[1] * much] };
    let way = |from: Two, to: Two| add(to, from, -1.0);
    let last = p.len() - 1;
    let (mut before, mut behind) = (p.to_vec(), p.to_vec());
    for k in 0..=last {
        // an end goes on as it came
        let a = if k > 0 { way(p[k - 1], p[k]) } else { way(p[0], p[1]) };
        let b = if k < last {
            way(p[k], p[k + 1])
        } else {
            way(p[last - 1], p[last])
        };
        let size = |v: Two| if long(v) == 0.0 { 1.0 } else { long(v) };
        let (la, lb) = (size(a), size(b));
        let t = add(a.map(|x| x / la), b, 1.0 / lb);
        let all = long(t) * 2.5614;
        if all != 0.0 {
            before[k] = add(p[k], t, -la / all);
            behind[k] = add(p[k], t, lb / all);
        }
    }
    if last > 1 {
        // the ends point at their neighbor's handle
        for (end, near, sign) in [(0, before[1], 1.0), (last, behind[last - 1], -1.0)] {
            let handle = if end == 0 { &mut behind[0] } else { &mut before[last] };
            let mut to = way(p[end], near);
            to[0] = (to[0] * sign).max(0.0) * sign;
            let all = long(to);
            if all > 1e-5 {
                *handle = add(p[end], to, long(way(p[end], *handle)) / all);
            }
        }
    }
    let mut line: Vec<Two> = vec![];
    for k in 0..last {
        let (mut u, mut v) = (way(p[k], behind[k]), way(p[k + 1], before[k + 1]));
        let (room, used) = (p[k + 1][0] - p[k][0], u[0].abs() + v[0].abs());
        if used > room {
            // handles that would make it run backwards
            (u, v) = (u.map(|x| x * room / used), v.map(|x| x * room / used));
        }
        let four = [p[k], add(p[k], u, 1.0), add(p[k + 1], v, 1.0), p[k + 1]];
        for i in 0..32 {
            let s = f64::from(i) / 31.0;
            let r = 1.0 - s;
            let much = [r * r * r, 3.0 * s * r * r, 3.0 * s * s * r, s * s * s];
            line.push([0, 1].map(|k| (0..4).map(|i| four[i][k] * much[i]).sum()));
        }
    }
    let mut most = f64::MIN;
    for point in &mut line {
        most = most.max(point[0]);
        point[0] = most;
    }
    let height = |i: usize| {
        let x = low + (high - low) * i as f64 / EVEN as f64;
        let next = line.partition_point(|point| point[0] <= x);
        let (Some(a), b) = (next.checked_sub(1), line.get(next)) else {
            return line[0][1];
        };
        let a = line[a];
        match b {
            Some(b) => a[1] + (b[1] - a[1]) / (b[0] - a[0]) * (x - a[0]),
            None => a[1],
        }
    };
    (0..=EVEN).map(|i| height(i) as f32).collect()
}
