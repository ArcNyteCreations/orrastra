// SPDX-License-Identifier: GPL-3.0-or-later
//! Where something stands, how it is turned, sized and slanted, as one matrix; and rotations in the forms people type.

use crate::Value;

pub type V3 = [f64; 3];
/// By rows.
pub type Turn = [V3; 3];

pub const STILL: Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// From one space into another: 3 x 4 numbers, 64-bit, in meters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    /// By rows: where the axes point, and how long they are.
    pub turn: Turn,
    pub at: V3,
}

pub fn plus(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn minus(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(crate) fn times(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] * b[i])
}

/// `a` after `b`.
pub fn after(a: &Turn, b: &Turn) -> Turn {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|i| a[r][i] * b[i][c]).sum()))
}

pub fn way(a: &Turn, v: V3) -> V3 {
    std::array::from_fn(|r| (0..3).map(|i| a[r][i] * v[i]).sum())
}

/// The way across two others.
pub fn across(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The same way, one long. None when it has none.
pub fn unit(a: V3) -> Option<V3> {
    let long = dot(a, a).sqrt();
    (long > 1e-12).then(|| a.map(|x| x / long))
}

/// Axes by columns that stand on something: Z is `z`, X as near to `x` as it can be, else to an axis of the world.
pub fn standing(z: V3, x: Option<V3>) -> Option<Turn> {
    let z = unit(z)?;
    let flat = |v: V3| {
        let off = dot(v, z);
        unit(std::array::from_fn(|i| v[i] - z[i] * off)).filter(|_| off.abs() < 0.99)
    };
    let mut x = x
        .and_then(unit)
        .and_then(flat)
        .or_else(|| STILL.into_iter().find_map(flat))?;
    // the same way round however an edge was found: to the right rather than to the left
    let most = (0..3).max_by(|a, b| x[*a].abs().total_cmp(&x[*b].abs()))?;
    if x[most] < 0.0 {
        x = x.map(|v| -v);
    }
    Some(flipped(&[x, across(z, x), z]))
}

/// The shortest turn from one way to another, both of length 1.
pub fn onto(from: V3, to: V3) -> Turn {
    let half = unit(plus(from, to)).unwrap_or_else(|| {
        // half a turn, about any way across
        let least = (0..3)
            .min_by(|a, b| from[*a].abs().total_cmp(&from[*b].abs()))
            .unwrap_or(0);
        let one = std::array::from_fn(|i| f64::from(u8::from(i == least)));
        unit(across(from, one)).unwrap_or(from)
    });
    // two mirrors make a turn: across the first way, then across the one halfway
    let mirror = |n: V3| -> Turn {
        std::array::from_fn(|r| std::array::from_fn(|c| f64::from(u8::from(r == c)) - 2.0 * n[r] * n[c]))
    };
    after(&mirror(half), &mirror(from))
}

pub fn flipped(a: &Turn) -> Turn {
    std::array::from_fn(|r| std::array::from_fn(|c| a[c][r]))
}

pub fn sized(s: V3) -> Turn {
    std::array::from_fn(|r| std::array::from_fn(|c| if r == c { s[r] } else { 0.0 }))
}

/// Sheared, then scaled along the axes, then turned. Any matrix is one of these, see [`stretch_of`].
pub fn stretched(degrees: V3, scale: V3, [xy, xz, yz]: V3) -> Turn {
    let shear = [[1.0, xy, xz], [0.0, 1.0, yz], [0.0, 0.0, 1.0]];
    after(&turned(degrees), &after(&sized(scale), &shear))
}

/// The rotation, scale and shear that [`stretched`] makes this of. None when it makes things flat.
pub fn stretch_of(a: &Turn) -> Option<(Turn, V3, V3)> {
    back(a)?;
    let [x, y, _] = flipped(a);
    let unit = |v: V3| v.map(|k| k / v.iter().map(|k| k * k).sum::<f64>().sqrt());
    let x = unit(x);
    let along: f64 = (0..3).map(|i| x[i] * y[i]).sum();
    let y = unit(std::array::from_fn(|i| y[i] - along * x[i]));
    let z = [
        x[1] * y[2] - x[2] * y[1],
        x[2] * y[0] - x[0] * y[2],
        x[0] * y[1] - x[1] * y[0],
    ];
    let left = after(&[x, y, z], a);
    let scale = [left[0][0], left[1][1], left[2][2]];
    let shear = [left[0][1] / scale[0], left[0][2] / scale[0], left[1][2] / scale[1]];
    Some((flipped(&[x, y, z]), scale, shear))
}

pub fn volume(a: &Turn) -> f64 {
    let [x, y, z] = a;
    x[0] * (y[1] * z[2] - y[2] * z[1]) - x[1] * (y[0] * z[2] - y[2] * z[0]) + x[2] * (y[0] * z[1] - y[1] * z[0])
}

/// How long each axis became.
pub fn lengths(a: &Turn) -> V3 {
    std::array::from_fn(|c| (0..3).map(|r| a[r][c] * a[r][c]).sum::<f64>().sqrt())
}

/// None when something was made flat: there is no way back.
pub fn back(a: &Turn) -> Option<Turn> {
    let (whole, [x, y, z]) = (volume(a), lengths(a));
    if whole.is_nan() || whole.abs() <= 1e-12 * x * y * z || whole.abs() < 1e-60 {
        return None;
    }
    let part = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        a[r1][c1] * a[r2][c2] - a[r1][c2] * a[r2][c1]
    };
    Some(std::array::from_fn(|r| std::array::from_fn(|c| part(c, r) / whole)))
}

/// The rotation nearest to `a`, which must not be mirrored or flat.
pub fn nearest(a: &Turn) -> Turn {
    let mut now = *a;
    for _ in 0..60 {
        let Some(other) = back(&now) else { return STILL };
        let next: Turn = std::array::from_fn(|r| std::array::from_fn(|c| (now[r][c] + other[c][r]) / 2.0));
        let still = (0..9).all(|i| (next[i / 3][i % 3] - now[i / 3][i % 3]).abs() < 1e-15);
        now = next;
        if still {
            break;
        }
    }
    now
}

impl Matrix {
    pub const NONE: Matrix = Matrix {
        turn: STILL,
        at: [0.0; 3],
    };

    pub fn moved(at: V3) -> Matrix {
        Matrix { turn: STILL, at }
    }

    pub fn point(&self, p: V3) -> V3 {
        plus(self.way(p), self.at)
    }

    pub fn way(&self, v: V3) -> V3 {
        way(&self.turn, v)
    }

    /// First `inner`, then this.
    pub fn of(&self, inner: &Matrix) -> Matrix {
        Matrix {
            turn: after(&self.turn, &inner.turn),
            at: self.point(inner.at),
        }
    }

    /// None when something was made flat.
    pub fn back(&self) -> Option<Matrix> {
        let turn = back(&self.turn)?;
        let at = way(&turn, self.at).map(|x| 0.0 - x);
        Some(Matrix { turn, at })
    }

    /// Its rotation, its scale, and the slant: what no rotation and scale can hold. None when something was made flat.
    pub fn apart(&self) -> Option<(Turn, V3, Turn)> {
        apart(&self.turn, [1.0; 3])
    }

    pub fn read(value: &Value) -> Option<Matrix> {
        let n: [f64; 12] = value.numbers()?;
        Some(Matrix {
            turn: std::array::from_fn(|r| std::array::from_fn(|c| n[r * 4 + c])),
            at: std::array::from_fn(|r| n[r * 4 + 3]),
        })
    }

    /// Twelve numbers, by rows.
    pub fn value(&self) -> Value {
        let n: [f64; 12] = std::array::from_fn(|i| match i % 4 {
            3 => self.at[i / 4],
            c => self.turn[i / 4][c],
        });
        n.into()
    }

    /// Whether nobody could tell them apart: `far` is how far from the middle one looks, in meters.
    pub fn same(&self, other: &Matrix, far: f64) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0);
        (0..3).all(|r| {
            near(self.at[r], other.at[r])
                && (0..3).all(|c| (self.turn[r][c] - other.turn[r][c]).abs() * far <= 1e-9 * far.max(1.0))
        })
    }
}

/// How a rotation is written, by Blender's names. `XYZ` turns about X first, then Y, then Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rotation {
    /// Degrees, as typed: 720 stays 720.
    Euler(Order, V3),
    /// W, X, Y, Z.
    Quaternion([f64; 4]),
    /// Degrees, then the axis.
    AxisAngle([f64; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order(pub [usize; 3]);

impl Order {
    pub const XYZ: Order = Order([0, 1, 2]);
    pub const ALL: [(&str, Order); 6] = [
        ("XYZ", Order([0, 1, 2])),
        ("XZY", Order([0, 2, 1])),
        ("YXZ", Order([1, 0, 2])),
        ("YZX", Order([1, 2, 0])),
        ("ZXY", Order([2, 0, 1])),
        ("ZYX", Order([2, 1, 0])),
    ];
}

/// Turned about X, Y or Z, exactly so at quarter turns.
fn about(axis: usize, degrees: f64) -> Turn {
    let (sin, cos) = match degrees {
        d if d % 90.0 == 0.0 => {
            [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][((d / 90.0).rem_euclid(4.0) as usize).min(3)]
        }
        d => d.to_radians().sin_cos(),
    };
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut turn = STILL;
    (turn[a][a], turn[a][b], turn[b][a], turn[b][b]) = (cos, 0.0 - sin, sin, cos);
    turn
}

/// The rotation of these degrees about X, then Y, then Z of the world.
pub fn turned(degrees: V3) -> Turn {
    euler(Order::XYZ, degrees)
}

fn euler(Order(order): Order, degrees: V3) -> Turn {
    order
        .iter()
        .fold(STILL, |done, axis| after(&about(*axis, degrees[*axis]), &done))
}

impl Rotation {
    /// The degrees about X, then Y, then Z of the world that make this rotation.
    pub fn of(turn: &Turn) -> V3 {
        Rotation::Euler(Order::XYZ, [0.0; 3]).with(turn).degrees().1
    }

    pub fn turn(&self) -> Turn {
        match *self {
            Rotation::Euler(order, degrees) => euler(order, degrees),
            Rotation::Quaternion(q) => {
                let long = q.iter().map(|x| x * x).sum::<f64>().sqrt();
                if long < 1e-12 {
                    return STILL; // as Blender reads four zeros
                }
                let [w, x, y, z] = q.map(|c| c / long);
                [
                    [
                        1.0 - 2.0 * (y * y + z * z),
                        2.0 * (x * y - w * z),
                        2.0 * (x * z + w * y),
                    ],
                    [
                        2.0 * (x * y + w * z),
                        1.0 - 2.0 * (x * x + z * z),
                        2.0 * (y * z - w * x),
                    ],
                    [
                        2.0 * (x * z - w * y),
                        2.0 * (y * z + w * x),
                        1.0 - 2.0 * (x * x + y * y),
                    ],
                ]
            }
            Rotation::AxisAngle([angle, axis @ ..]) => {
                let (sin, cos) = (angle / 2.0).to_radians().sin_cos();
                let long = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
                if long < 1e-12 {
                    return STILL;
                }
                let [x, y, z] = axis.map(|a| a / long * sin);
                Rotation::Quaternion([cos, x, y, z]).turn()
            }
        }
    }

    /// The same way of writing it, for another rotation. The numbers stay as near to the ones there were as they can, so
    /// 350 degrees and a bit are no jump to -10.
    pub fn with(&self, turn: &Turn) -> Rotation {
        match *self {
            Rotation::Euler(order, near) => Rotation::Euler(order, degrees(turn, order, near)),
            Rotation::Quaternion(near) => {
                let mut q = quaternion(turn);
                if q.iter().zip(near).map(|(a, b)| a * b).sum::<f64>() < 0.0 {
                    q = q.map(|x| 0.0 - x);
                }
                Rotation::Quaternion(q.map(neat_angle))
            }
            Rotation::AxisAngle([was, near @ ..]) => {
                let [w, v @ ..] = quaternion(turn);
                let sin = v.iter().map(|x| x * x).sum::<f64>().sqrt();
                if sin < 1e-9 {
                    return Rotation::AxisAngle([0.0, near[0], near[1], near[2]]);
                }
                let mut angle = 2.0 * sin.atan2(w).to_degrees();
                let mut axis = v.map(|x| x / sin);
                if axis.iter().zip(near).map(|(a, b)| a * b).sum::<f64>() < 0.0 {
                    (angle, axis) = (-angle, axis.map(|x| 0.0 - x));
                }
                let [x, y, z] = axis.map(neat_angle);
                Rotation::AxisAngle([neat_angle(close(angle, was)), x, y, z])
            }
        }
    }

    /// Turned on by these degrees about X, then Y, then Z of the world.
    pub fn on(&self, by: V3) -> Rotation {
        let mut now = *self;
        for (axis, by) in by.into_iter().enumerate().filter(|(_, by)| *by != 0.0) {
            // On about the axis that came last only adds up, and the numbers stay as they were typed.
            if let Rotation::Euler(order, degrees) = &mut now {
                let place = order.0.iter().position(|a| *a == axis).unwrap_or(0);
                if order.0[place + 1..].iter().all(|a| degrees[*a] == 0.0) {
                    degrees[axis] = neat_angle(degrees[axis] + by);
                    continue;
                }
            }
            now = now.with(&after(&about(axis, by), &now.turn()));
        }
        now
    }

    /// As degrees about X, Y and Z: what locks go by.
    pub fn degrees(&self) -> (Order, V3) {
        match *self {
            Rotation::Euler(order, degrees) => (order, degrees),
            _ => (Order::XYZ, degrees(&self.turn(), Order::XYZ, [0.0; 3])),
        }
    }
}

/// 0.1 + 0.2 is 0.3. What is small keeps its digits.
pub fn neat(x: f64) -> f64 {
    rounded(x, 14)
}

/// The same for an angle that came out of a turn, which holds fewer digits of it.
fn neat_angle(x: f64) -> f64 {
    rounded(x, 12)
}

fn rounded(x: f64, digits: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return 0.0;
    }
    let places = (digits - x.abs().log10().ceil() as i32).clamp(0, 22);
    let by = 10f64.powi(places);
    let round = (x * by).round() / by;
    // far below what counts beside meters and degrees
    if round.abs() < 1e-13 { 0.0 } else { round }
}

fn close(degrees: f64, near: f64) -> f64 {
    degrees + 360.0 * ((near - degrees) / 360.0).round()
}

pub(crate) fn degrees(m: &Turn, order: Order, near: V3) -> V3 {
    let Order([i, j, k]) = order;
    let sign = if (i + 1) % 3 == j { 1.0 } else { -1.0 };
    let cy = m[i][i].hypot(m[j][i]);
    let of = |x: f64, y: f64, z: f64| {
        let mut all = [0.0; 3];
        for (axis, r) in [(i, x), (j, y), (k, z)] {
            all[axis] = close(sign * r.to_degrees(), near[axis]);
        }
        all
    };
    let y = |cy: f64| (-m[k][i]).atan2(cy);
    if cy < 1e-9 {
        // The first and the last turn about the same axis here: the last stays as it was.
        let up = if m[k][i] < 0.0 { 1.0 } else { -1.0 };
        let last = near[k].to_radians() * sign;
        let both = (-m[j][k]).atan2(m[j][j]);
        return of(both + up * last, y(0.0), last).map(neat_angle);
    }
    let one = of(m[k][j].atan2(m[k][k]), y(cy), m[j][i].atan2(m[i][i]));
    let other = of((-m[k][j]).atan2(-m[k][k]), y(-cy), (-m[j][i]).atan2(-m[i][i]));
    let far = |a: &V3| (0..3).map(|i| (a[i] - near[i]).abs()).sum::<f64>();
    if far(&other) < far(&one) { other } else { one }.map(neat_angle)
}

/// The axis a turn goes about, as long as it turns by degrees, at most half way round.
pub fn axis_of(turn: &Turn) -> V3 {
    let [w, x, y, z] = quaternion(turn);
    let (long, side) = ([x, y, z].map(|x| x * x).iter().sum::<f64>().sqrt(), w.signum());
    let degrees = 2.0 * long.atan2(w.abs()).to_degrees();
    [x, y, z].map(|x| if long > 0.0 { side * x / long * degrees } else { 0.0 })
}

pub(crate) fn quaternion(m: &Turn) -> [f64; 4] {
    let sum = m[0][0] + m[1][1] + m[2][2];
    let mut q = if sum > 0.0 {
        [1.0 + sum, m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]]
    } else {
        let i = (0..3).max_by(|a, b| m[*a][*a].total_cmp(&m[*b][*b])).unwrap_or(0);
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let mut q = [0.0; 4];
        q[0] = m[k][j] - m[j][k];
        q[1 + i] = 1.0 + m[i][i] - m[j][j] - m[k][k];
        q[1 + j] = m[j][i] + m[i][j];
        q[1 + k] = m[k][i] + m[i][k];
        q
    };
    let long = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.iter_mut().for_each(|x| *x /= long);
    q
}

/// What rotation, what scale, and what no rotation and scale can hold: `slant * rotation * scale` is `a` again. The signs of
/// the scale stay as in `near` where they can. None when something was made flat.
pub(crate) fn apart(a: &Turn, near: V3) -> Option<(Turn, V3, Turn)> {
    back(a)?;
    let mut sign = near.map(|x| if x < 0.0 { -1.0 } else { 1.0 });
    if (volume(a) < 0.0) != (sign[0] * sign[1] * sign[2] < 0.0) {
        sign[0] = -sign[0];
    }
    let scale = times(lengths(a), sign);
    let straight: Turn = std::array::from_fn(|r| std::array::from_fn(|c| a[r][c] / scale[c]));
    let rotation = nearest(&straight);
    let slant = after(&straight, &flipped(&rotation));
    Some((rotation, scale, slant))
}

/// The rotation in a matrix, whatever else is in it.
pub(crate) fn rotation_in(a: &Turn) -> Turn {
    apart(a, [1.0; 3]).map_or(STILL, |(rotation, _, _)| rotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: &Turn, b: &Turn) -> bool {
        (0..9).all(|i| (a[i / 3][i % 3] - b[i / 3][i % 3]).abs() < 1e-9)
    }

    #[test]
    fn a_rotation_is_the_same_however_it_is_written() {
        let some = [0.0, 90.0, -90.0, 35.0, 180.0, 271.5];
        for x in some {
            for y in some {
                for z in some {
                    for (name, order) in Order::ALL {
                        let was = Rotation::Euler(order, [x, y, z]);
                        let turn = was.turn();
                        assert!((volume(&turn) - 1.0).abs() < 1e-12);
                        assert_eq!(was.with(&turn), was, "{name} {x} {y} {z}: typed numbers stay");
                        for other in [
                            Rotation::Euler(order, [0.0; 3]),
                            Rotation::Quaternion([1.0, 0.0, 0.0, 0.0]),
                            Rotation::AxisAngle([0.0, 0.0, 1.0, 0.0]),
                        ] {
                            let other = other.with(&turn);
                            assert!(same(&other.turn(), &turn), "{name} {x} {y} {z}: {other:?}");
                        }
                    }
                }
            }
        }
        // X first, as in Blender: what pointed along Y ends along Z, and stays there when turned about Z.
        let y = way(&turned([90.0, 0.0, 45.0]), [0.0, 1.0, 0.0]);
        assert!(minus(y, [0.0, 0.0, 1.0]).iter().all(|x| x.abs() < 1e-12), "{y:?}");
    }

    #[test]
    fn turning_on_keeps_what_was_typed() {
        let on = |from, by| Rotation::Euler(Order::XYZ, from).on(by);
        assert_eq!(
            on([0.0, 0.0, 700.0], [0.0, 0.0, 20.0]),
            Rotation::Euler(Order::XYZ, [0.0, 0.0, 720.0])
        );
        assert_eq!(
            on([10.0, 0.0, 0.0], [0.1, 0.0, 0.0]).on([0.2, 0.0, 0.0]),
            Rotation::Euler(Order::XYZ, [10.3, 0.0, 0.0])
        );
        let by = on([20.0, 30.0, 40.0], [50.0, 0.0, 0.0]).turn();
        assert!(same(
            &by,
            &after(&turned([50.0, 0.0, 0.0]), &turned([20.0, 30.0, 40.0]))
        ));
    }

    #[test]
    fn any_matrix_is_a_stretch() {
        let leaning = after(&sized([1.0, 2.0, -0.5]), &turned([30.0, 40.0, 50.0]));
        for a in [leaning, STILL, sized([1.0, 1.0, -3.0]), turned([0.0, 90.0, 0.0])] {
            let (turn, scale, shear) = stretch_of(&a).unwrap();
            let degrees = Rotation::Euler(Order::XYZ, [0.0; 3]).with(&turn).degrees().1;
            assert!(same(&stretched(degrees, scale, shear), &a));
        }
        assert!(stretch_of(&sized([1.0, 0.0, 1.0])).is_none());
    }

    #[test]
    fn a_slant_is_what_is_left_over() {
        let slanted = after(&sized([1.0, 2.0, 0.5]), &turned([30.0, 40.0, 50.0]));
        for (a, near, straight) in [
            (slanted, [1.0; 3], false),
            (after(&sized([-1.0, 1.0, 1.0]), &slanted), [1.0, 1.0, -2.0], false),
            (
                after(&turned([10.0, 200.0, 5.0]), &sized([2.0, -3.0, 4.0])),
                [1.0, -1.0, 1.0],
                true,
            ),
        ] {
            let (rotation, scale, slant) = apart(&a, near).unwrap();
            assert!(same(&after(&slant, &after(&rotation, &sized(scale))), &a));
            assert!((volume(&rotation) - 1.0).abs() < 1e-12);
            assert_eq!(same(&slant, &STILL), straight);
            let same_signs = (0..3).all(|i| (scale[i] < 0.0) == (near[i] < 0.0));
            assert!(same_signs, "{scale:?}");
        }
        assert!(apart(&sized([1.0, 0.0, 1.0]), [1.0; 3]).is_none());
    }
}
