// SPDX-License-Identifier: GPL-3.0-or-later
//! What a recipe says of places holds for any recipe, however it is put together, how big and how long.

use std::sync::Arc;

use orrastra_field::nurbs::Surface;
use orrastra_field::{
    Bend, Change, Contour, Deform, Ends, Gauge, Heights, Operation, Pattern, Profile, Pulled, Relief, Seam, SeamKind,
    Shape, ShapeKind, Spot, Stop, Sweep, add, cross, scale, sub, unit,
};

type P3 = [f64; 3];

struct Dice(u64);

impl Dice {
    fn roll(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + (high - low) * ((self.0 >> 33) as f64 / f64::from(1u32 << 31))
    }

    fn of(&mut self, many: u32) -> u32 {
        self.roll(0.0, f64::from(many)) as u32
    }

    fn place(&mut self, far: f64) -> P3 {
        [0; 3].map(|_| self.roll(-far, far))
    }

    fn bend(&mut self, most: f64) -> Bend {
        Bend {
            size: self.roll(-most, most).max(0.0),
            flat: self.of(2) == 0,
        }
    }

    fn solid(&mut self) -> Arc<Shape> {
        let (at, degrees) = (self.place(1.0), self.place(180.0));
        let [a, b, c] = [0; 3].map(|_| self.roll(0.2, 1.0));
        let line = vec![[a, -b], [1.5, 0.1], [0.4, 0.2], [0.3, c]];
        shape(match self.of(12) {
            0 => ShapeKind::Cone {
                at,
                degrees,
                size: [a, b, c],
            },
            1 => ShapeKind::Torus {
                at,
                degrees,
                size: [a, 0.4 * b],
            },
            2 => ShapeKind::HalfSpace {
                normal: unit(at),
                offset: a,
            },
            3 => ShapeKind::Revolved(line),
            4 => ShapeKind::Lattice {
                pattern: Pattern::Gyroid,
                cell: 1.0 + a,
                thickness: 0.1,
            },
            5 | 6 => ShapeKind::Sweep(self.sweep([a, b, c])),
            7 => {
                let surface = [
                    Surface::sheet([a, b], [3, 4]),
                    Surface::tube(a, b),
                    Surface::sphere(a),
                    Surface::torus(a, 0.4 * b),
                ];
                let mut surface = surface[self.of(4) as usize].clone();
                if self.of(2) == 0 {
                    for point in &mut surface.points {
                        point[self.of(3) as usize] += self.roll(-0.1, 0.1);
                    }
                }
                surface.solid &= surface.closes();
                surface.thickness = if surface.solid { 0.0 } else { 0.1 * c };
                ShapeKind::Surface(surface)
            }
            8 => {
                let (one, other, way) = (unit(at), unit(self.place(1.0)), self.of(2) == 0);
                let along = scale(unit(cross(one, other)), a);
                ShapeKind::Edge {
                    faces: [[one, at], [other, at]],
                    ends: [sub(at, along), add(at, along)],
                    size: 0.3 * b,
                    flat: self.of(2) == 0,
                    outside: way,
                }
            }
            9 => ShapeKind::Rim {
                face: [unit(at), at],
                middle: add(at, scale(unit(at), c)),
                radius: a,
                hole: self.of(2) == 0,
                size: 0.5 * a * b,
                flat: self.of(2) == 0,
                outside: self.of(2) == 0,
            },
            _ => ShapeKind::Pulled(Pulled {
                at,
                degrees,
                outline: match self.of(4) {
                    0 => Contour::Circle,
                    1 => Contour::Sides(3 + self.of(5)),
                    2 => Contour::Drawn(line),
                    _ => Contour::Box,
                },
                corner: self.bend(0.1),
                low: self.bend(0.1),
                high: self.bend(0.1),
                wall: self.roll(-0.1, 0.1).max(0.0),
                ..block([a, b, c])
            }),
        })
    }

    /// Along a line that can turn any way at each stop.
    fn sweep(&mut self, [a, b, c]: P3) -> Sweep {
        let (wider, tilted) = (self.of(2) == 0, self.of(2) == 0);
        let mut stops: Vec<Stop> = (0..2 + self.of(4))
            .map(|_| Stop {
                // often straight along an axis, or back where it came from
                at: self.place(1.5).map(|x| (x * 4.0).round() / 4.0),
                size: if wider { self.roll(0.4, 2.0) } else { 1.0 },
                tilt: if tilted { self.roll(-2.0, 2.0) } else { 0.0 },
            })
            .collect();
        let closed = stops.len() > 2 && self.of(3) == 0;
        if closed {
            stops.push(stops[0]);
        }
        let (a, b) = (0.3 * a, 0.3 * b);
        Sweep {
            stops,
            profile: match self.of(3) {
                0 => Profile::Round(a),
                1 => Profile::Box([a, b], a.min(b) * c),
                _ => Profile::Drawn(vec![[-a, -b], [a, -b], [a, b], [0.0, 0.0]]),
            },
            flat: self.of(2) == 0,
            closed,
        }
    }

    fn recipe(&mut self, deep: u32) -> Arc<Shape> {
        if deep == 0 {
            return self.solid();
        }
        let a = self.recipe(deep - 1);
        if self.of(2) == 0 {
            let b = (0..1 + self.of(3)).map(|_| self.recipe(deep - 1)).collect();
            let how = [Operation::Union, Operation::Subtract, Operation::Intersect][self.of(3) as usize];
            let kind = [
                SeamKind::Sharp,
                SeamKind::Round,
                SeamKind::Chamfer,
                SeamKind::Smooth,
                SeamKind::Columns,
                SeamKind::Stairs,
                SeamKind::Pipe,
                SeamKind::Engrave,
                SeamKind::Groove,
                SeamKind::Tongue,
            ][self.of(10) as usize];
            let seam = Seam {
                kind,
                size: self.roll(0.02, 0.2),
                steps: 3,
            };
            return shape(ShapeKind::Joined { a, b, how, seam });
        }
        if self.of(12) == 0 {
            let b = self.recipe(deep - 1);
            let (amount, grown) = (self.roll(0.0, 1.0), self.roll(-0.1, 0.1));
            return shape(ShapeKind::Between { a, b, amount, grown });
        }
        let axis = self.of(3) as usize;
        let toward = (axis + 1) % 3;
        let change = match self.of(17) {
            0 => Change::Shell(self.roll(0.02, 0.5)),
            1 => Change::Offset(self.roll(-0.1, 0.5)),
            2 => Change::Mirror(axis),
            3 => Change::Array {
                count: 1 + self.of(5),
                step: self.place(2.0),
            },
            4 => Change::Radial {
                count: 1 + self.of(7),
                axis,
            },
            5 => Change::Copies((0..3).map(|id| (id, self.spot())).collect()),
            6 => Change::Relief {
                relief: Relief::Ripples,
                depth: 0.05,
                scale: self.roll(0.2, 1.0),
            },
            7 => Change::Deform(Deform::Bend {
                axis,
                toward,
                radius: self.roll(2.0, 5.0),
            }),
            8 => Change::Deform(Deform::Twist {
                axis,
                rate: self.roll(-0.5, 0.5),
            }),
            9 => Change::Deform(Deform::Taper {
                axis,
                rate: self.roll(-0.2, 0.2),
            }),
            10 => Change::Deform(Deform::Stretch {
                axis,
                along: self.roll(0.5, 2.0),
                across: self.roll(0.5, 2.0),
            }),
            11 => {
                let (height, length) = (self.roll(0.0, 0.1), self.roll(1.0, 3.0));
                Change::Deform(Deform::Wave {
                    axis,
                    toward,
                    height,
                    length,
                    phase: 0.3,
                })
            }
            12 => Change::Deform(Deform::Noise {
                height: self.roll(0.05, 0.3),
                scale: self.roll(0.2, 1.0),
                octaves: 2,
                seed: 4,
            }),
            13 => Change::Deform(Deform::Curve {
                axis,
                points: (0..2 + self.of(4)).map(|_| self.place(2.0)).collect(),
            }),
            14 => {
                let [low, high] = Gauge::new(&a).bounds();
                let counts = [0; 3].map(|_| 2 + self.of(3) as usize);
                Change::Deform(Deform::Cage {
                    low,
                    high,
                    counts,
                    moved: (0..counts.iter().product()).map(|_| self.place(0.2)).collect(),
                })
            }
            15 => Change::Deform(Deform::Picture {
                height: self.roll(0.0, 0.2),
                picture: Arc::new(Heights {
                    wide: 5,
                    all: (0..20).map(|_| self.roll(0.0, 1.0) as f32).collect(),
                }),
                wide: self.roll(0.5, 3.0),
                axis,
            }),
            _ => Change::Matrix([self.place(1.5), self.place(1.5), self.place(1.5), self.place(1.0)]),
        };
        let made = shape(ShapeKind::Changed { of: a, change });
        // what makes values wrong a little shows most when the surface moves out after it
        match self.of(3) {
            0 => shape(ShapeKind::Changed {
                of: made,
                change: Change::Offset(self.roll(0.1, 0.5)),
            }),
            _ => made,
        }
    }

    fn spot(&mut self) -> Spot {
        Spot::new(self.place(2.0), self.place(180.0), self.roll(0.3, 2.0))
    }
}

fn shape(kind: ShapeKind) -> Arc<Shape> {
    Shape::new(kind, &"step".into())
}

fn block([a, b, tall]: P3) -> Pulled {
    Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        outline: Contour::Box,
        half: [a, b],
        tall,
        corner: Bend::default(),
        low: Bend::default(),
        high: Bend::default(),
        turn: 0.0,
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
    }
}

/// So no ray can jump through a wall. A distance is right when nothing within it lies on the other side of the surface.
#[test]
fn a_distance_is_never_more_than_the_true_one() {
    let wrong = std::thread::scope(|s| {
        let all = [1, 2, 3, 4].map(|seed| {
            s.spawn(move || {
                let mut wrong = vec![];
                for i in 0..1000 {
                    let mut dice = Dice(100_000 * seed + i);
                    let deep = dice.of(4);
                    let recipe = dice.recipe(deep);
                    let gauge = Gauge::new(&recipe);
                    let mut probe = gauge.probe();
                    for _ in 0..60 {
                        let p = dice.place(3.0);
                        let far = probe.distance(p);
                        if !far.is_finite() || far.abs() < 1e-12 {
                            continue; // nothing is there, or right here
                        }
                        for _ in 0..12 {
                            let q = add(p, scale(unit(dice.place(1.0)), far.abs() * dice.roll(0.5, 0.999)));
                            if probe.value(q) * far.signum() < -1e-9 {
                                wrong.push(format!("{p:?} is {far} away, but not {q:?} from {recipe:?}"));
                            }
                        }
                    }
                    if probe.check().is_err() {
                        wrong.push(format!("lost in {recipe:?}"));
                    }
                }
                wrong
            })
        });
        all.map(|one| one.join().unwrap()).concat()
    });
    // the shortest says most
    let short = wrong.iter().min_by_key(|one| one.len());
    assert!(wrong.is_empty(), "{} wrong, like {short:?}", wrong.len());
}

#[test]
fn moving_turning_and_mirroring_change_nothing_else() {
    let mut dice = Dice(5);
    for _ in 0..200 {
        let deep = dice.of(4);
        let recipe = dice.recipe(deep);
        let spot = Spot {
            at: dice.place(3000.0),
            ..dice.spot()
        };
        let [x, y, z] = spot.axes.map(|axis| scale(axis, spot.size));
        let mirrored = shape(ShapeKind::Changed {
            of: recipe.clone(),
            change: Change::Matrix([scale(x, -1.0), y, z, spot.at]),
        });
        let placed = shape(ShapeKind::Placed(spot, recipe.clone()));
        let gauges = [&recipe, &placed, &mirrored].map(Gauge::new);
        let [mut old, mut moved, mut other] = gauges.each_ref().map(Gauge::probe);
        for _ in 0..40 {
            let p = dice.place(2.0);
            let is = old.value(p) * spot.size;
            for (name, now) in [
                ("moved", moved.value(spot.outside(p))),
                ("mirrored", other.value(spot.outside([-p[0], p[1], p[2]]))),
            ] {
                assert!(
                    now == is || (now - is).abs() < 1e-9,
                    "{name}: {now}, not {is}, at {p:?} in {recipe:?}"
                );
            }
        }
    }
}

/// Half of the way after a corner was at 0, neither inside nor outside, and a mesh of it had a hole there.
#[test]
fn a_bar_is_full_on_both_sides_of_a_corner() {
    let square = Profile::Drawn(vec![[-0.1, -0.1], [0.1, -0.1], [0.1, 0.1], [-0.1, 0.1]]);
    let ends = [[1.0, 1.0, 0.0], [1.0, -0.6, 0.8], [0.2, 0.6, 0.0], [1.8, 0.6, 0.0]];
    for (end, profile) in ends
        .iter()
        .flat_map(|e| [(*e, Profile::Box([0.1; 2], 0.02)), (*e, square.clone())])
    {
        let stops = [[0.0; 3], [1.0, 0.0, 0.0], end, add(end, [0.0, 0.3, 1.0])].map(|at| Stop {
            at,
            size: 1.0,
            tilt: 0.0,
        });
        let bar = shape(ShapeKind::Sweep(Sweep {
            stops: stops.to_vec(),
            profile,
            flat: true,
            closed: false,
        }));
        let gauge = Gauge::new(&bar);
        let mut probe = gauge.probe();
        let mut dice = Dice(9);
        for (leg, to) in stops.windows(2).zip([1.0, 1.0, 0.9]) {
            let way = sub(leg[1].at, leg[0].at);
            for _ in 0..2000 {
                // a ball of 9 cm along the middle fits in it everywhere
                let on = add(leg[0].at, scale(way, dice.roll(0.1, to)));
                let off = dice.place(0.08 / 3f64.sqrt());
                let far = off.iter().map(|x| x * x).sum::<f64>().sqrt();
                let v = probe.value(add(on, off));
                assert!(v < -0.4 * (0.1 - far), "{v} at {on:?} and {off:?} in {bar:?}");
            }
        }
    }
}

/// Beside a corner the value jumped, and a bar made thicker had a step in its skin there.
#[test]
fn a_bar_made_thicker_has_no_steps_beside_its_corners() {
    for i in 0..300 {
        let mut dice = Dice(170_000 + i);
        let ends = [
            scale(unit(dice.place(1.0)), 2.0),
            [0.0; 3],
            scale(unit(dice.place(1.0)), 2.0),
        ];
        let half = [dice.roll(0.05, 0.4), dice.roll(0.05, 0.4)];
        let of = shape(ShapeKind::Sweep(Sweep {
            stops: ends
                .map(|at| Stop {
                    at,
                    size: 1.0,
                    tilt: 0.0,
                })
                .to_vec(),
            profile: Profile::Box(half, 0.0),
            flat: true,
            closed: false,
        }));
        let change = Change::Offset(dice.roll(0.1, 0.6));
        let thicker = shape(ShapeKind::Changed { of, change });
        let gauge = Gauge::new(&thicker);
        let mut probe = gauge.probe();
        for _ in 0..500 {
            let p = dice.place(0.8);
            let far = probe.distance(p);
            for _ in 0..12 {
                let q = add(p, scale(unit(dice.place(1.0)), far.abs() * dice.roll(0.5, 0.999)));
                let v = probe.value(q) * far.signum();
                assert!(v > -1e-9, "{p:?} is {far} away, but not {q:?} from {thicker:?}");
            }
        }
    }
}

/// A hull of 200 m with grooves of 2 mm, and a part of 2 mm, seen from near and far.
#[test]
fn very_large_and_very_small_parts_are_as_exact() {
    for size in [1e-3f64, 1.0, 100.0] {
        // grooves as wide and as deep as this, wherever the hull is
        let groove = 2e-3 * size.min(1.0);
        for middle in [[0.0; 3], [5000.0, -3000.0, 20.0]] {
            let hull = shape(ShapeKind::Pulled(Pulled {
                at: middle,
                ..block([size, 0.1 * size, 0.1 * size])
            }));
            let row = [-0.99, -0.5, 0.0, 0.7, 0.99].map(|x| {
                let at = add(middle, [x * size, 0.0, 0.1 * size]);
                shape(ShapeKind::Pulled(Pulled {
                    at,
                    ..block([0.5 * groove, size, groove])
                }))
            });
            let at = row.each_ref().map(|one| match &one.kind {
                ShapeKind::Pulled(pulled) => pulled.at,
                _ => unreachable!(),
            });
            let kind = ShapeKind::Joined {
                a: hull,
                b: row.into(),
                how: Operation::Subtract,
                seam: Seam::SHARP,
            };
            let gauge = Gauge::new(&shape(kind));
            let mut probe = gauge.probe();
            for (high, x) in [1.1, 3.0, 50.0]
                .into_iter()
                .flat_map(|h| [-0.45, 0.0, 0.45, 0.55].map(|x| (h, x)))
            {
                for at in at {
                    let from = add(at, [x * groove, 0.0, high * size]);
                    let found = probe.hit(from, [0.0, 0.0, -1.0], 1e6).expect("it is there");
                    let is = high * size + if x < 0.5 { groove } else { 0.0 };
                    assert!(
                        (found.far - is).abs() < 1e-8,
                        "{size}, {middle:?}, {x}: {} not {is}",
                        found.far
                    );
                }
            }
        }
    }
}

/// No number of steps is too many, in a row or side by side.
#[test]
fn ten_thousand_steps_are_worked_out() {
    let hole = |i: u32| {
        let at = [f64::from(i % 100), f64::from(i / 100), 0.0];
        shape(ShapeKind::Pulled(Pulled {
            at,
            outline: Contour::Circle,
            ..block([0.3, 0.3, 2.0])
        }))
    };
    let mut made = shape(ShapeKind::Pulled(Pulled {
        at: [50.0, 50.0, 0.0],
        ..block([60.0, 60.0, 1.0])
    }));
    for i in 0..10_000 {
        // every other one has a seam, so they can't become one step
        let seam = if i % 2 == 0 {
            Seam::SHARP
        } else {
            Seam {
                kind: SeamKind::Chamfer,
                size: 0.1,
                steps: 0,
            }
        };
        made = shape(ShapeKind::Joined {
            a: made,
            b: vec![hole(i)],
            how: Operation::Subtract,
            seam,
        });
        if i % 100 == 0 {
            made = shape(ShapeKind::Changed {
                of: made,
                change: Change::Offset(0.0),
            });
        }
    }
    let gauge = Gauge::new(&made);
    let mut probe = gauge.probe();
    for i in (0..10_000).step_by(97) {
        let [x, y] = [f64::from(i % 100), f64::from(i / 100)];
        assert!(probe.hit([x, y, 5.0], [0.0, 0.0, -1.0], 100.0).is_none(), "no hole {i}");
        let beside = probe
            .hit([x + 0.5, y + 0.5, 5.0], [0.0, 0.0, -1.0], 100.0)
            .expect("the plate");
        assert!((beside.far - 4.0).abs() < 1e-7, "{i}: {}", beside.far);
        let wall = probe
            .hit([x, y, 0.0], unit(sub([x + 1.0, y + 0.1, 0.0], [x, y, 0.0])), 5.0)
            .expect("its wall");
        assert!((wall.far - 0.3).abs() < 1e-7, "{i}: {}", wall.far);
    }
    probe.check().unwrap();
}

/// The least value just outside of the box in which the view and meshes look for a shape. Under 0 something is cut off.
fn least_outside(shape: &Arc<Shape>) -> f64 {
    let gauge = Gauge::new(shape);
    let ([low, high], mut probe) = (gauge.whole(), gauge.probe());
    let values = (0..6 * 400usize).map(|i| {
        let (side, u, v) = (i / 400, i % 20, i / 20 % 20);
        let part = |k: usize| if k == (side / 2 + 1) % 3 { u } else { v };
        let mut p: P3 = std::array::from_fn(|k| low[k] + part(k) as f64 / 19.0 * (high[k] - low[k]));
        p[side / 2] = [low[side / 2] - 1e-6, high[side / 2] + 1e-6][side % 2];
        probe.value(p)
    });
    values.fold(f64::INFINITY, f64::min)
}

fn changed(of: Arc<Shape>, change: Change) -> Arc<Shape> {
    shape(ShapeKind::Changed { of, change })
}

/// Close corners of a curve stuck out when what lies along it was bent before.
#[test]
fn what_is_bent_and_then_laid_along_a_zigzag_is_not_cut_off() {
    let mut dice = Dice(5);
    for i in 0..40 {
        let half = [dice.roll(0.1, 0.5), dice.roll(0.1, 0.5), dice.roll(0.3, 0.8)];
        let (axis, radius) = (dice.of(3) as usize, dice.roll(0.6, 4.0));
        let toward = (axis + 1) % 3;
        let bend = Deform::Bend { axis, toward, radius };
        let mut at = [0.0; 3];
        let zigzag = (0..3 + dice.of(8)).map(|_| {
            at = add(at, scale(unit(dice.place(1.0)), 0.3));
            at
        });
        let points = zigzag.collect();
        let bent = changed(shape(ShapeKind::Pulled(block(half))), Change::Deform(bend));
        let value = least_outside(&changed(bent, Change::Deform(Deform::Curve { axis, points })));
        assert!(value > -1e-4, "shape {i}: {value}");
    }
}

/// After an uneven scale and a turn nobody knows how far the surface moves in between the axes.
#[test]
fn what_is_scaled_and_turned_again_and_again_and_then_thicker_is_not_cut_off() {
    let mut dice = Dice(5);
    for i in 0..300 {
        let mut made = shape(ShapeKind::Cone {
            at: [0.0; 3],
            degrees: [0.0; 3],
            size: [0.4, 0.2, 0.5],
        });
        for _ in 0..3 {
            let [x, y, z] = Spot::new([0.0; 3], dice.place(180.0), 1.0).axes;
            let [a, b, c] = [0; 3].map(|_| dice.roll(0.15, 2.0));
            let matrix = [scale(x, a), scale(y, b), scale(z, c), [0.0; 3]];
            made = changed(made, Change::Matrix(matrix));
        }
        let value = least_outside(&changed(made, Change::Offset(dice.roll(0.02, 0.2))));
        assert!(value > -1e-4, "shape {i}: {value}");
    }
}
