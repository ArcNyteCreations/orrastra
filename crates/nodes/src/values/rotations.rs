// SPDX-License-Identifier: GPL-3.0-or-later
//! Rotations and matrices, and what they do to vectors.

use anyhow::{Result, ensure};
use orrastra_geometry::{Compare, Formula, Math, MathTwo, RowMath, Stretch, ValueKind, from_angles, rows_of};

use super::{quick, values};
use crate::{Call, Data, Matrix, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("value_mapping", |call| {
        let (v, by) = (call.place("vector"), call.turn("turn"));
        let (away, size) = (call.vector("move"), call.vector("scale"));
        values([match call.word("kind") {
            "point" => turned(&by, &(v * size)) + away,
            "texture" => turned(&back(&by), &(v - away)) / size,
            "vector" => turned(&by, &(v * size)),
            _ => turned(&by, &(v / size)).unit(),
        }])
    }),
    quick("value_matrix", |call| {
        let cell = |r, c| call.value(&format!("c{c}r{r}"));
        matrices(std::array::from_fn(|r| std::array::from_fn(|c| cell(r, c))), [])
    }),
    quick("value_matrix_apply", |call| {
        let (p, m) = (call.place("vector"), given(call, "matrix")?);
        let one = Formula::number(1.0);
        values([match call.word("as") {
            "direction" => through(&m, &p, &0.0.into()),
            "point" => through(&m, &p, &one),
            // seen in perspective; as in Blender without a sign
            _ => through(&m, &p, &one) / row(&m[3], &p, &one).abs(),
        }])
    }),
    quick("value_matrix_cells", |call| {
        let m = given(call, "matrix")?;
        values::<16>(std::array::from_fn(|i| m[i % 4][i / 4].clone()))
    }),
    quick("value_matrix_math", |call| {
        let (a, b) = (given(call, "a")?, given(call, "b")?);
        let (made, possible) = match call.word("operation") {
            "invert" => inverse(&a),
            "transpose" => (
                std::array::from_fn(|r| std::array::from_fn(|c| a[c][r].clone())),
                1.0.into(),
            ),
            _ => {
                let cell = |r: usize, c: usize| {
                    let all = (0..4).map(|k| &a[r][k] * &b[k][c]);
                    all.reduce(|x, y| x + y).expect("four")
                };
                (std::array::from_fn(|r| std::array::from_fn(|c| cell(r, c))), 1.0.into())
            }
        };
        matrices(made, [possible])
    }),
    quick("value_matrix_parts", |call| {
        let m = given(call, "matrix")?;
        let rows = [0, 1, 2].map(|r| Formula::join([0, 1, 2].map(|c| m[r][c].clone())));
        let part = |part| Formula::rows(RowMath::Stretch(part), &rows.each_ref(), ValueKind::Vector);
        let turn = |of: fn(usize) -> Stretch| {
            let rows = [0, 1, 2].map(|r| part(of(r)).picks::<3>());
            Data::Matrix(Box::new(with_place(rows, [0.0; 3].map(Formula::number))))
        };
        let [place, by, size] = taken_apart(&m);
        let determinant = determinant(&minors(&m));
        let mut all = values([place, by, size, determinant])?;
        all.push(turn(Stretch::Before));
        all.extend(values([part(Stretch::Sizes)])?);
        all.push(turn(Stretch::After));
        Ok(all)
    }),
    quick("value_rotate_rotation", |call| {
        let (a, by) = (call.turn("rotation"), call.turn("by"));
        values([match call.word("space") {
            "invert" => back(&a),
            "global" => after(&by, &a),
            _ => after(&a, &by),
        }])
    }),
    quick("value_rotate_vector", |call| {
        let by = call.wired("rotation", ValueKind::Rotation);
        let by = by.unwrap_or_else(|| about(&call.vector("axis"), &call.angle("angle")));
        let by = if call.on("back") { back(&by) } else { by };
        let middle = call.vector("centre");
        values([turned(&by, &(call.place("vector") - &middle)) + middle])
    }),
    quick("value_rotation", rotation),
    quick("value_rotation_parts", |call| {
        let q = call.turn("rotation");
        let [w, x, y, z] = q.picks();
        let axis = Formula::join([x, y, z]);
        let long = axis.length();
        let small = long.is(Compare::Less, 1e-7);
        let angle = 2.0 * long.with(MathTwo::Arctangent, &w);
        values([
            q.to(ValueKind::Vector),
            small.choose(&Formula::vector([0.0, 1.0, 0.0]), &axis.unit()),
            small.choose(&0.0.into(), &angle),
            w,
            axis,
        ])
    }),
    quick("value_transform", |call| {
        let rows = rows_of(&call.turn("turn"));
        let size: [Formula; 3] = call.vector("scale").picks();
        let rows = rows.map(|row| std::array::from_fn(|c| &row[c] * &size[c]));
        matrices(with_place(rows, call.vector("move").picks()), [])
    }),
];

fn matrices<const N: usize>(matrix: Matrix, more: [Formula; N]) -> Result<Vec<Data>> {
    matrix.iter().flatten().try_for_each(Formula::check)?;
    let mut all = vec![Data::Matrix(Box::new(matrix))];
    all.extend(values(more)?);
    Ok(all)
}

/// The matrix that is wired in, else the one that changes nothing.
fn given(call: &Call, input: &str) -> Result<Matrix> {
    Ok(call.matrix(input)?.cloned().unwrap_or_else(identity))
}

pub(super) fn identity() -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| Formula::number(if r == c { 1.0 } else { 0.0 })))
}

fn with_place(rows: [[Formula; 3]; 3], place: [Formula; 3]) -> Matrix {
    let mut all = identity();
    for (r, (row, at)) in rows.into_iter().zip(place).enumerate() {
        let [x, y, z] = row;
        all[r] = [x, y, z, at];
    }
    all
}

fn row(row: &[Formula; 4], p: &Formula, w: &Formula) -> Formula {
    let [x, y, z] = p.picks();
    x * &row[0] + y * &row[1] + z * &row[2] + w * &row[3]
}

/// A vector through a matrix. `w` is 1 for a place and 0 for a direction.
pub(super) fn through(m: &Matrix, p: &Formula, w: &Formula) -> Formula {
    Formula::join([0, 1, 2].map(|r| row(&m[r], p, w)))
}

/// Of the upper two rows and the lower two, for each two columns.
fn minors(m: &Matrix) -> [[Formula; 6]; 2] {
    const TWO: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];
    [0, 2].map(|r| TWO.map(|[a, b]| &m[r][a] * &m[r + 1][b] - &m[r + 1][a] * &m[r][b]))
}

fn determinant([s, c]: &[[Formula; 6]; 2]) -> Formula {
    &s[0] * &c[5] - &s[1] * &c[4] + &s[2] * &c[3] + &s[3] * &c[2] - &s[4] * &c[1] + &s[5] * &c[0]
}

/// What undoes a matrix, and whether anything can. If not it is all 0.
fn inverse(m: &Matrix) -> (Matrix, Formula) {
    let parts = minors(m);
    let det = determinant(&parts);
    let possible = det.is(Compare::NotEqual, 0.0);
    let much = possible.choose(&(1.0 / &det), &0.0.into());
    let [s, c] = &parts;
    // for each column of the answer: the row of m, and the minors that go with it
    let of = [(1, c), (0, c), (3, s), (2, s)];
    let cell = |r: usize, at: usize| {
        let (row, k) = of[at];
        let m = |i: usize| &m[row][i];
        let sum = match r {
            0 => m(1) * &k[5] - m(2) * &k[4] + m(3) * &k[3],
            1 => -(m(0) * &k[5] - m(2) * &k[2] + m(3) * &k[1]),
            2 => m(0) * &k[4] - m(1) * &k[2] + m(3) * &k[0],
            _ => -(m(0) * &k[3] - m(1) * &k[1] + m(2) * &k[0]),
        };
        (if at % 2 == 0 { sum } else { -sum }) * &much
    };
    let made = std::array::from_fn(|r| std::array::from_fn(|at| cell(r, at)));
    (made, possible)
}

/// Where a matrix moves things, how it turns them and how it scales them. A mirrored one has all three scales below 0.
pub(crate) fn taken_apart(m: &Matrix) -> [Formula; 3] {
    let columns = [0, 1, 2].map(|c| Formula::join([0, 1, 2].map(|r| m[r][c].clone())));
    let mirrored = columns[0].cross(&columns[1]).dot(&columns[2]).is(Compare::Less, 0.0);
    let size = Formula::join(columns.each_ref().map(Formula::length));
    let straight = columns.map(|c| {
        let c = c.unit();
        mirrored.choose(&-&c, &c)
    });
    let place = Formula::join([0, 1, 2].map(|r| m[r][3].clone()));
    [place, from_columns(&straight), mirrored.choose(&-&size, &size)]
}

/// The rotation that has these as its x, y and z.
fn from_columns(columns: &[Formula; 3]) -> Formula {
    let m: [[Formula; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| columns[c].pick(r)));
    let [a, b, c] = &m;
    let sum = &a[0] + &b[1] + &c[2];
    let (x, y, z) = (&c[1] - &b[2], &a[2] - &c[0], &b[0] - &a[1]);
    let (xy, xz, yz) = (&b[0] + &a[1], &a[2] + &c[0], &c[1] + &b[2]);
    let four = |w: &Formula, x: &Formula, y: &Formula, z: &Formula| {
        Formula::together(&[w.clone(), x.clone(), y.clone(), z.clone()])
    };
    // the biggest of the four is found first, so that nothing is divided by almost 0
    let most_w = four(&(1.0 + &sum), &x, &y, &z);
    let most_x = four(&x, &(1.0 + &a[0] - &b[1] - &c[2]), &xy, &xz);
    let most_y = four(&y, &xy, &(1.0 - &a[0] + &b[1] - &c[2]), &yz);
    let most_z = four(&z, &xz, &yz, &(1.0 - &a[0] - &b[1] + &c[2]));
    let is_x = a[0]
        .is(Compare::GreaterEqual, &b[1])
        .is(Compare::And, a[0].is(Compare::GreaterEqual, &c[2]));
    let rest = b[1].is(Compare::GreaterEqual, &c[2]).choose(&most_y, &most_z);
    let q = sum.is(Compare::Greater, 0.0);
    let q = q.choose(&most_w, &is_x.choose(&most_x, &rest)).unit();
    let q = q.pick(0).is(Compare::Less, 0.0).choose(&-&q, &q);
    q.named(ValueKind::Rotation)
}

pub(super) fn no_turn() -> Formula {
    Formula::fixed(&[1.0], ValueKind::Rotation)
}

fn turn_of(all: [Formula; 4]) -> Formula {
    Formula::together(&all).named(ValueKind::Rotation)
}

/// `b` first, then `a`.
fn after(a: &Formula, b: &Formula) -> Formula {
    let ([w, x, y, z], [p, q, r, s]): ([Formula; 4], [Formula; 4]) = (a.picks(), b.picks());
    turn_of([
        &w * &p - &x * &q - &y * &r - &z * &s,
        &w * &q + &x * &p + &y * &s - &z * &r,
        &w * &r - &x * &s + &y * &p + &z * &q,
        &w * &s + &x * &r - &y * &q + &z * &p,
    ])
}

fn back(q: &Formula) -> Formula {
    let [w, x, y, z] = q.picks();
    turn_of([w, -x, -y, -z])
}

pub(super) fn turned(q: &Formula, v: &Formula) -> Formula {
    let [w, x, y, z] = q.picks();
    let axis = Formula::join([x, y, z]);
    let t = axis.cross(v) * 2.0;
    v + &t * w + axis.cross(&t)
}

/// About an axis, by an angle in radians. An axis of length 0 turns nothing.
fn about(axis: &Formula, angle: &Formula) -> Formula {
    let half = angle * 0.5;
    let by = axis.unit() * half.math(Math::Sine);
    let q = Formula::together(&[half.math(Math::Cosine), by]);
    let real = axis.length().is(Compare::NotEqual, 0.0);
    real.choose(&q, &no_turn()).named(ValueKind::Rotation)
}

/// From one rotation to another the short way.
pub(super) fn between(a: &Formula, b: &Formula, t: &Formula) -> Formula {
    let d = a.dot(b);
    let b = d.is(Compare::Less, 0.0).choose(&-b, b);
    let d = d.abs();
    let angle = d.math(Math::Arccosine);
    let near = d.is(Compare::Greater, 0.9999);
    let much = |t: &Formula| near.choose(t, &((t * &angle).math(Math::Sine) / angle.math(Math::Sine)));
    let made = a * much(&(1.0 - t)) + b * much(t);
    made.unit().named(ValueKind::Rotation)
}

fn is_nothing(v: &Formula) -> Formula {
    v.dot(v).is(Compare::Less, 1e-12)
}

fn rotation(call: &Call) -> Result<Vec<Data>> {
    let (axis, points, pivot) = (call.vector("axis"), call.word("points"), call.word("about"));
    values([match call.word("from") {
        "euler" => match call.wired("euler", ValueKind::Vector) {
            Some(wired) => from_angles(&wired),
            None => from_angles(&Formula::vector(call.numbers::<3>("euler").map(f64::to_radians))),
        },
        "axis_angle" => about(&axis, &call.angle("angle")),
        "quaternion" => {
            let q = Formula::together(&[call.value("w"), axis]);
            let long = q.length();
            let real = long.is(Compare::Greater, 1e-12);
            real.choose(&(&q / &long), &no_turn()).named(ValueKind::Rotation)
        }
        "align" => {
            let from = call.wired("start", ValueKind::Rotation).unwrap_or_else(no_turn);
            aligned(&from, &axis, &call.value("factor"), points, pivot)
        }
        _ => {
            let second = match (pivot, points) {
                ("auto", "x") => "y",
                ("auto", _) => "x",
                _ => pivot,
            };
            two_axes(&axis, &call.vector("second"), points, second)?
        }
    }])
}

fn axis_of(name: &str) -> usize {
    "xyz".find(name).unwrap_or(2)
}

fn straight(name: &str) -> Formula {
    let mut v = [0.0; 3];
    v[axis_of(name)] = 1.0;
    Formula::vector(v)
}

/// `q`, turned so that one of its axes points along `v`: the short way, or about another of its axes.
fn aligned(q: &Formula, v: &Formula, much: &Formula, points: &str, pivot: &str) -> Formula {
    if points == pivot {
        return q.clone();
    }
    let old = turned(q, &straight(points));
    let at = |a: Formula, b: Formula| a.with(MathTwo::Arctangent, b);
    let (axis, angle) = if pivot == "auto" {
        let new = v.unit();
        let (up, side) = (old.cross(&new), old.cross(&straight("x")));
        let side = is_nothing(&side).choose(&old.cross(&straight("y")), &side);
        let angle = at(up.length(), old.dot(&new));
        (is_nothing(&up).choose(&side, &up), angle)
    } else {
        let axis = turned(q, &straight(pivot));
        let flat = v - &axis * v.dot(&axis);
        let angle = at(old.cross(&flat).dot(&axis), flat.dot(&old));
        (axis, angle)
    };
    let new = after(&about(&axis, &(angle * much)), q);
    is_nothing(v).choose(q, &new).named(ValueKind::Rotation)
}

/// Has its axis `a` along `first` and its axis `b` as near to `second` as it can.
fn two_axes(first: &Formula, second: &Formula, a: &str, b: &str) -> Result<Formula> {
    ensure!(a != b, "choose two different axes");
    let (p, i, j) = (first.unit(), axis_of(a), axis_of(b));
    let side = p.cross(&second.unit());
    let [x, y, z] = p.picks();
    let zero = Formula::number(0.0);
    let not_0 = |v: Formula| v.abs().is(Compare::Greater, 1e-6);
    // what stands across it, where the two are parallel
    let other = Formula::join([zero.clone(), -&z, y.clone()]);
    let other = not_0(&x + &z).choose(&Formula::join([-&z, zero.clone(), x.clone()]), &other);
    let other = not_0(&x + &y).choose(&Formula::join([-&y, x, zero]), &other);
    let side = is_nothing(&side).choose(&other, &side).unit();
    let up = side.cross(&p);
    let side = if (j + 3 - i) % 3 == 1 { side } else { -side };
    let columns = std::array::from_fn(|k| match k {
        _ if k == i => p.clone(),
        _ if k == j => up.clone(),
        _ => side.clone(),
    });
    let made = is_nothing(&p).choose(&no_turn(), &from_columns(&columns));
    Ok(made.named(ValueKind::Rotation))
}
