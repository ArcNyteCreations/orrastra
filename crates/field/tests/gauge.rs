// SPDX-License-Identifier: GPL-3.0-or-later
//! What a recipe says of places holds for any recipe, however it is put together, how big and how long.

mod dice;

use std::sync::Arc;

use orrastra_field::{
    Bend, Change, Contour, Deform, FlowSection, Gauge, Loft, Operation, Profile, Pulled, Seam, SeamKind, Section,
    SectionForm, Shape, ShapeKind, Spot, Stop, Sweep, Tile, Tiles, Within, add, outline, ring, scale, sub, unit,
};

use dice::{Dice, block, shape};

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
    let square = Profile::Drawn(outline::straight_line([
        [-0.1, -0.1],
        [0.1, -0.1],
        [0.1, 0.1],
        [-0.1, 0.1],
    ]));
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
            middles: vec![],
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
            middles: vec![],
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
        let mut p: [f64; 3] = std::array::from_fn(|k| low[k] + part(k) as f64 / 19.0 * (high[k] - low[k]));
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
            off: [0.0; 3],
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

/// Rays go by how steep a value can be. One that is steeper than its shape says lets them through walls.
#[test]
fn a_bevel_is_as_steep_as_it_says() {
    let mut seen = [0; 2];
    for i in 0..30_000 {
        let mut dice = Dice(5_000_000 + i);
        let shape = dice.recipe(0);
        let ShapeKind::Bevel(bevel) = &shape.kind else { continue };
        seen[usize::from(bevel.ends.is_some_and(|e| e[0].corner != e[1].corner))] += 1;
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        for _ in 0..200 {
            let p = dice.place(1.5);
            let away = [1e-5, 1e-2, 0.3][i as usize % 3];
            let q = add(p, scale(unit(dice.place(1.0)), away));
            let ([least, most], v) = (probe.look(p, away), probe.value(q));
            assert!(
                least <= v + 1e-9 && v <= most + 1e-9,
                "{v} is not in {least} to {most}: {shape:?}"
            );
        }
    }
    assert!(seen.iter().all(|n| *n > 100), "{seen:?}");
}

/// Sides and ends that lean: what is inside follows from the outline at each height, and a distance is never too long.
#[test]
fn what_leans_is_where_it_should_be() {
    for i in 0..600 {
        let mut dice = Dice(7_000_000 + i);
        let sharp = dice.leaning();
        let line = match &sharp.outline {
            Contour::Drawn(line) => line.clone(),
            Contour::Box => {
                let [a, b] = sharp.half;
                outline::straight_line([[-a, -b], [a, -b], [a, b], [-a, b]])
            }
            _ => vec![],
        };
        let there = Spot::new(sharp.at, sharp.degrees, 1.0);
        let gauge = Gauge::new(&shape(ShapeKind::Pulled(sharp.clone())));
        let mut probe = gauge.probe();
        for _ in 0..if line.is_empty() { 0 } else { 200 } {
            let [x, y, z] = dice.place(1.2);
            let grown = sharp.lean.rate * (z - sharp.lean.level);
            let [low, high] = sharp.lean.ends.map(|[u, v]| u * x + v * y);
            // a box keeps its corners where it grows, a drawn one gets round around them
            let beside = match &sharp.outline {
                Contour::Box => (x.abs() - sharp.half[0]).max(y.abs() - sharp.half[1]) - grown,
                _ => {
                    let sides = (0..line.len()).map(|i| outline::from_side([x, y], &line, i)[0]);
                    let far = sides.fold(f64::MAX, f64::min);
                    (if outline::is_inside(&line, [x, y]) { -far } else { far }) - grown
                }
            };
            let past = beside.max(low - sharp.tall - z).max(z - sharp.tall - high);
            if past.abs() > 1e-9 {
                let v = probe.value(there.outside([x, y, z]));
                assert_eq!(v < 0.0, past < 0.0, "{v} at {:?} of {sharp:?}", [x, y, z]);
            }
        }
        let bend = |size, flat| Bend { size, flat };
        let round = Pulled {
            corner: bend(0.03, i % 2 == 0),
            low: bend(0.1, i % 3 == 0),
            high: bend(0.1, i % 5 == 0),
            wall: [0.0, 0.15][i as usize / 4 % 2],
            ..sharp
        };
        let gauge = Gauge::new(&shape(ShapeKind::Pulled(round.clone())));
        let (mut probe, [low, high]) = (gauge.probe(), gauge.whole());
        for _ in 0..200 {
            let p = dice.place(2.0);
            let far = probe.distance(p);
            let q = add(p, scale(unit(dice.place(1.0)), far.abs() * dice.roll(0.5, 0.999)));
            assert!(
                probe.value(q) * far.signum() > -1e-9,
                "{p:?} is {far} away, but not {q:?} from {round:?}"
            );
            let is_in = (0..3).all(|k| low[k] - 1e-9 <= p[k] && p[k] <= high[k] + 1e-9);
            assert!(
                is_in || probe.value(p) > 0.0,
                "{p:?} is not in {low:?} to {high:?} of {round:?}"
            );
        }
    }
}

/// What a brush leaves: differences to the shape, whole distances, and anything between, in cells of unlike sizes. Rays, picks and
/// the net go by what is said of a ball.
#[test]
fn what_a_brush_left_is_never_nearer_than_said() {
    let mut dice = Dice(77);
    let of = shape(ShapeKind::Pulled(block([0.4, 0.3, 0.25])));
    let plain = Gauge::new(&of);
    for case in 0..60 {
        let mut all = vec![];
        for (cell, from) in [(0.0625, -3), (0.03125, 1)] {
            let mut tiles = Tiles::new(cell);
            for _ in 0..=dice.of(40) {
                // the finer ones all lie on one side, so no place has two
                let tile = [0, 1, 2].map(|k| i64::from(dice.of(3)) + if k == 0 { from } else { -1 });
                let mut probe = plain.probe();
                let whole = dice.of(3) as usize;
                let weights: Vec<u16> = (0..Tiles::CORNERS)
                    .map(|_| [0, Tile::ALL, dice.of(65536) as u16][whole])
                    .collect();
                let mut new = |i: usize| {
                    let p = Tiles::corner(tile, i).map(|x| x as f64 * cell);
                    let (v, w) = (probe.value(p), f64::from(weights[i]) / f64::from(Tile::ALL));
                    ((v - 0.05 * p[1]) - (1.0 - w) * v) as f32
                };
                let corners = (0..Tiles::CORNERS).map(&mut new).collect();
                tiles.put(tile, Some(Tile::new(corners, Some(weights.clone())).into()));
            }
            all.push((Within::Blend, Arc::new(tiles)));
        }
        // at a corner of a cell it is what it was made for
        let (tile, _) = all[0].1.iter().next().unwrap();
        let shape = changed(
            of.clone(),
            Change::Tiles {
                all,
                room: [[-1e3; 3], [1e3; 3]],
            },
        );
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        let inner = Tiles::corner(tile, 2 * 64 + 3 * 8 + 4).map(|x| x as f64 * 0.0625);
        let meant = plain.probe().value(inner) - 0.05 * inner[1];
        assert!((probe.value(inner) - meant).abs() < 1e-6, "case {case}");
        for _ in 0..100 {
            let (p, d) = (dice.place(1.5), 10f64.powf(dice.roll(-3.0, 0.5)));
            let [low, high] = probe.look(p, d);
            for _ in 0..30 {
                let q = add(p, scale(unit(dice.place(1.0)), d * dice.roll(0.0, 0.999)));
                let v = probe.value(q);
                let fits = low - 1e-9 <= v && v <= high + 1e-9;
                assert!(
                    fits,
                    "case {case}: {v} at {q:?} is not in {low}..{high}, {d} around {p:?}"
                );
            }
        }
    }
}

fn section(form: SectionForm, at: [f64; 3], half: f64) -> Section {
    Section {
        form,
        at,
        half: [half; 2],
        turn: 0.0,
    }
}

/// What a loft is for: a pipe that gets wider and moves aside has true circles at every height, and none of its sections shows in the sides.
#[test]
fn a_loft_through_circles_is_round_and_smooth() {
    let circle = |x, z, r| section(SectionForm::Circle, [x, 0.0, z], r);
    let sections = vec![
        circle(0.0, 0.0, 0.5),
        circle(0.0, 1.0, 0.5),
        circle(0.4, 2.0, 0.8),
        circle(0.1, 2.7, 0.3),
        circle(0.0, 4.0, 0.3),
    ];
    let square = [true; 2];
    let of = shape(ShapeKind::Loft(Loft { sections, square }));
    let gauge = Gauge::new(&of);
    let mut probe = gauge.probe();
    // where the wall is on one side, by halves
    let mut wall = |z: f64, way: [f64; 2], from: f64| {
        let (mut low, mut high) = (0.0, 2.0);
        for _ in 0..60 {
            let r = 0.5 * (low + high);
            *(if probe.value([from + r * way[0], r * way[1], z]) < 0.0 {
                &mut low
            } else {
                &mut high
            }) = r;
        }
        low
    };
    let mut ring = |z: f64| {
        let [right, left] = [1.0, -1.0].map(|x| x * wall(z, [x, 0.0], 0.2));
        [0.2 + 0.5 * (right + left), 0.5 * (right - left)]
    };
    for i in 0..=40 {
        let z = f64::from(i) / 10.0 * 0.999 + 0.001;
        let [middle, radius] = ring(z);
        // what is the same in two sections stays the same between them
        if z < 1.0 || z > 2.7 && middle < 1e-9 {
            assert!(
                (radius - if z < 1.0 { 0.5 } else { 0.3 }).abs() < 1e-9,
                "{radius} at {z}"
            );
        }
        let gauge = Gauge::new(&of);
        let mut probe = gauge.probe();
        for k in 0..12 {
            let (sin, cos) = (f64::from(k) * std::f64::consts::TAU / 12.0).sin_cos();
            let v = probe.value([middle + radius * cos, radius * sin, z]);
            assert!(v.abs() < 1e-9, "{v} off the circle at {z}");
        }
    }
    // neither a kink nor a sudden change of how it bends, which a reflection would show
    let bend = |ring: &mut dyn FnMut(f64) -> [f64; 2], z: f64| {
        const H: f64 = 1e-3;
        let [a, b, c] = [-H, 0.0, H].map(|h| ring(z + h));
        [0, 1].map(|k| [(c[k] - a[k]) / (2.0 * H), (a[k] + c[k] - 2.0 * b[k]) / (H * H)])
    };
    for z in [1.0, 2.0, 2.7] {
        let [before, after] = [z - 2e-3, z + 2e-3].map(|z| bend(&mut ring, z));
        for k in 0..2 {
            let off = [0, 1].map(|n| (before[k][n] - after[k][n]).abs());
            assert!(off[0] < 0.05 && off[1] < 0.5, "{before:?} and {after:?} at {z}");
        }
    }
}

/// Every section is there as it was drawn, and a distance is never too long, whatever it goes through.
#[test]
fn a_loft_goes_through_its_sections_and_says_no_distance_too_long() {
    for i in 0..1500 {
        let mut dice = Dice(8_000_000 + i);
        let of = dice.loft();
        let gauge = Gauge::new(&shape(ShapeKind::Loft(of.clone())));
        let (mut probe, [low, high]) = (gauge.probe(), gauge.whole());
        for (k, section) in of.sections.iter().enumerate() {
            let line = match &section.form {
                SectionForm::Drawn(line) => line.clone(),
                SectionForm::Box => outline::straight_line([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]),
                SectionForm::Circle => vec![[-1.0, 0.0, 1.0], [1.0, 0.0, 1.0]],
            };
            let ([a, b], (sin, cos)) = (outline::bounds(&line), section.turn.sin_cos());
            let inside = 1e-9 * f64::from(i32::from(k == 0) - i32::from(k + 1 == of.sections.len()));
            for _ in 0..20 {
                let q = [0, 1].map(|_| dice.roll(-1.2, 1.2));
                let own = [0, 1].map(|k| 0.5 * (a[k] + b[k]) + 0.5 * q[k] * (b[k] - a[k]));
                let near = (0..line.len()).map(|i| outline::from_side(own, &line, i)[0]);
                if near.fold(f64::MAX, f64::min) < 1e-6 {
                    continue;
                }
                let [x, y] = [0, 1].map(|k| q[k] * section.half[k]);
                let at = section.at;
                let p = [at[0] + cos * x - sin * y, at[1] + sin * x + cos * y, at[2] + inside];
                let v = probe.value(p);
                assert_eq!(v < 0.0, outline::is_inside(&line, own), "{v} at {p:?} of {of:?}");
            }
        }
        for _ in 0..200 {
            let p = dice.place(1.5);
            let away = [1e-5, 1e-2, 0.3][i as usize % 3];
            let q = add(p, scale(unit(dice.place(1.0)), away));
            let ([least, most], v) = (probe.look(p, away), probe.value(q));
            assert!(
                least <= v + 1e-9 && v <= most + 1e-9,
                "{v} is not in {least} to {most}: {of:?}"
            );
            let out: [f64; 3] = std::array::from_fn(|k| (low[k] - p[k]).max(p[k] - high[k]).max(0.0));
            let far = probe.distance(p);
            assert!(
                out.iter().all(|x| *x < 1e-9) || probe.value(p) > 0.0 && far > 0.0,
                "{p:?} is not in {low:?} to {high:?} of {of:?}"
            );
        }
    }
}

/// How thick a wall gets goes by the distance, so near the surface that has to be right, also where a part is straight beside one that isn't.
#[test]
fn beside_a_loft_a_distance_is_right() {
    let circle = |z, r| section(SectionForm::Circle, [0.0, 0.0, z], r);
    let cone = vec![circle(0.0, 0.5), circle(1.0, 0.2)];
    let bulge = [(0.0, 0.5), (1.0, 0.5), (1.5, 0.8), (2.0, 0.5), (3.0, 0.5)].map(|(z, r)| circle(z, r));
    let value = |sections: Vec<Section>, p: [f64; 3]| {
        let square = [false; 2];
        let gauge = Gauge::new(&shape(ShapeKind::Loft(Loft { sections, square })));
        gauge.probe().value(p)
    };
    let slant = 1.0 / (1.0 + 0.09f64).sqrt();
    assert!((value(cone, [0.45, 0.0, 0.5]) - 0.1 * slant).abs() < 1e-6);
    assert!((value(bulge.into(), [0.0, 0.4, 0.4]) + 0.1).abs() < 1e-6);
}

/// Each leg that bends is the part of a circle through its three places: as far away as the nearest of very many places on that, and a flat end
/// cuts it square.
#[test]
fn a_wire_bends_in_parts_of_circles() {
    for i in 0..400 {
        let mut dice = Dice(9_000_000 + i);
        // from nearly straight to half a circle
        let half = if i % 5 == 0 {
            std::f64::consts::FRAC_PI_2
        } else {
            dice.roll(1e-4, 1.5)
        };
        let (long, r) = (dice.roll(0.3, 2.0), dice.roll(0.02, 0.2));
        let round = long / (2.0 * half);
        let (out, side) = (unit(dice.place(1.0)), unit(dice.place(1.0)));
        let along = unit(sub(
            side,
            scale(out, side[0] * out[0] + side[1] * out[1] + side[2] * out[2]),
        ));
        let off = dice.place(1.0);
        let at = |angle: f64| {
            let (sin, cos) = angle.sin_cos();
            add(off, add(scale(out, round * (cos - 1.0)), scale(along, round * sin)))
        };
        let ends = [at(-half), at(half)];
        let wire = |flat| {
            shape(ShapeKind::Sweep(Sweep {
                stops: ends
                    .map(|at| Stop {
                        at,
                        size: 1.0,
                        tilt: 0.0,
                    })
                    .to_vec(),
                middles: vec![at(0.0)],
                profile: Profile::Round(r),
                flat,
                closed: false,
            }))
        };
        let gauges = [false, true].map(|flat| Gauge::new(&wire(flat)));
        let [mut ball, mut flat] = gauges.each_ref().map(|gauge| gauge.probe());
        let far = |p: [f64; 3], q: [f64; 3]| sub(p, q).iter().map(|x| x * x).sum::<f64>().sqrt();
        for _ in 0..40 {
            let p = add(at(dice.roll(-half, half)), dice.place(0.6));
            let near = (0..=2000).map(|k| far(p, at(half * (f64::from(k) / 1000.0 - 1.0))));
            let near = near.fold(f64::INFINITY, f64::min) - r;
            assert!((ball.value(p) - near).abs() < 1e-4, "{i}: {} and {near}", ball.value(p));
            // a flat end has less than a ball there, and the same beside the wire
            let cut = flat.value(p);
            assert!(cut > near - 1e-4, "{i}: {cut} and {near}");
        }
        let way = unit(sub(at(half), at(half * (1.0 - 1e-6))));
        assert!((flat.value(add(at(half), scale(way, 0.1))) - 0.1).abs() < 1e-4);
        assert!((flat.value(add(at(half), scale(way, -0.3 * r))) + 0.3 * r).abs() < 1e-4);
    }
}

/// A section on a part: there it is as large as it was asked to be, round stays round, its ends stay, and no ray jumps through it.
#[test]
fn what_flows_through_sections_goes_where_they_say() {
    let section = |at, size| FlowSection {
        at,
        moved: [0.5 * (size - 1.0), 0.0],
        size: [size; 2],
        turn: size - 1.0,
    };
    let circle = |z| self::section(SectionForm::Circle, [0.0, 0.0, z], 0.5);
    let cylinder = shape(ShapeKind::Loft(Loft {
        sections: [-1.0, 1.0].map(circle).into(),
        square: [false; 2],
    }));
    let grown = Change::Deform(Deform::Flow {
        axis: 2,
        middle: [0.0; 2],
        sections: vec![section(-1.0, 1.0), section(0.2, 2.0), section(1.0, 1.0)],
        square: [true; 2],
    });
    let gauge = Gauge::new(&changed(cylinder, grown));
    let mut probe = gauge.probe();
    for i in 0..12 {
        let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 12.0).sin_cos();
        for (z, x, r) in [(-1.0 + 1e-9, 0.0, 0.5), (0.2, 0.5, 1.0), (1.0 - 1e-9, 0.0, 0.5)] {
            let v = probe.value([x + r * cos, r * sin, z]);
            assert!(v.abs() < 1e-8, "{v} off the circle at {z}");
        }
    }
    // a collar of 10 cm is in the box, where a grid of samples would miss it
    let collar = |at, size| FlowSection {
        at,
        moved: [0.0; 2],
        size: [size; 2],
        turn: 0.0,
    };
    let collared = Change::Deform(Deform::Flow {
        axis: 2,
        middle: [0.0; 2],
        sections: vec![collar(0.01, 1.0), collar(0.06, 2.0), collar(0.11, 1.0)],
        square: [true; 2],
    });
    let gauge = Gauge::new(&changed(shape(ShapeKind::Pulled(block([0.5, 0.5, 1.0]))), collared));
    let hit = gauge.probe().hit([4.0, 0.0, 0.06], [-1.0, 0.0, 0.0], 9.0).unwrap();
    assert!((hit.at[0] - 1.0).abs() < 1e-4, "the collar ends at {}", hit.at[0]);
    for i in 0..1500 {
        let mut dice = Dice(9_500_000 + i);
        let of = match i % 2 {
            0 => shape(ShapeKind::Pulled(block([0.0; 3].map(|_| dice.roll(0.3, 1.0))))),
            _ => shape(ShapeKind::Loft(dice.loft())),
        };
        let flow = dice.flow();
        let gauge = Gauge::new(&changed(of, Change::Deform(flow.clone())));
        let (mut probe, [low, high]) = (gauge.probe(), gauge.whole());
        for _ in 0..200 {
            let p = dice.place(1.5);
            let away = [1e-5, 1e-2, 0.3][i as usize % 3];
            let q = add(p, scale(unit(dice.place(1.0)), away));
            let ([least, most], v) = (probe.look(p, away), probe.value(q));
            assert!(
                least <= v + 1e-9 && v <= most + 1e-9,
                "{i}: {v} is not in {least} to {most}: {flow:?}"
            );
            // nothing on the other side of the surface is nearer than it says
            let (here, far) = (probe.value(p), 0.9999 * probe.distance(p).abs());
            let there = probe.value(add(p, scale(unit(dice.place(1.0)), far)));
            assert!(here * there >= 0.0, "{i}: {here} and {there} at {p:?} of {flow:?}");
            let out = (0..3).any(|k| p[k] < low[k] - 1e-9 || p[k] > high[k] + 1e-9);
            assert!(
                !out || probe.value(p) > 0.0,
                "{p:?} is not in {low:?} to {high:?} of {flow:?}"
            );
        }
    }
}

/// The line that shows where a section goes runs all the way round: round corners and holes, and through what stands beside it.
#[test]
fn a_ring_goes_all_the_way_round() {
    let boxes = shape(ShapeKind::Pulled(block([0.5, 0.3, 1.0])));
    let loft = |x: f64| {
        let one = |z| self::section(SectionForm::Circle, [x, 0.0, z], 0.3);
        shape(ShapeKind::Loft(Loft {
            sections: vec![one(-1.0), one(1.0)],
            square: [false; 2],
        }))
    };
    let both = shape(ShapeKind::Joined {
        a: loft(0.0),
        b: vec![loft(0.4)],
        how: Operation::Union,
        seam: Seam::SHARP,
    });
    for (of, axis, on, long) in [
        (boxes.clone(), 2, [0.5, 0.1, 0.2], 3.2),
        (boxes, 0, [0.1, 0.3, 0.2], 5.2),
        (
            shape(ShapeKind::Pulled(Pulled {
                outline: Contour::Circle,
                ..block([0.25, 0.25, 0.5])
            })),
            2,
            [0.17677680244440364, -0.17677688293295746, 0.1],
            std::f64::consts::TAU * 0.25,
        ),
        (loft(0.0), 2, [0.0, 0.3, 0.5], std::f64::consts::TAU * 0.3),
        (
            both,
            2,
            [-0.3, 0.0, 0.0],
            0.6 * (std::f64::consts::TAU - 2.0 * (2f64 / 3.0).acos()),
        ),
    ] {
        let line = ring(&Gauge::new(&of), axis, on).unwrap();
        let far = |w: &[[f64; 3]]| sub(w[1], w[0]).iter().map(|x| x * x).sum::<f64>().sqrt();
        let all: f64 = line.windows(2).map(far).sum();
        assert!((all / long - 1.0).abs() < 0.03, "{all}, not {long}");
    }
}

/// Any outline goes round a bend as it is: a place is as far from it as from the nearest of very many on its skin, also where bends run on
/// into each other, into something straight, or end.
#[test]
fn an_outline_bends_in_parts_of_circles() {
    let far = |p: [f64; 3], q: [f64; 3]| sub(p, q).iter().map(|x| x * x).sum::<f64>().sqrt();
    for i in 0..60 {
        let mut dice = Dice(9_100_000 + i);
        let s = dice.roll(0.05, 0.12);
        // a box, a half round with a hole, and one that leans to a side
        let line: Vec<outline::LinePoint> = match i % 3 {
            0 => vec![
                [-s, -0.5 * s, 0.0],
                [s, -0.5 * s, 0.0],
                [s, 0.5 * s, 0.0],
                [-s, 0.5 * s, 0.0],
            ],
            1 => {
                let (h, no) = (0.3 * s, outline::LIFTED);
                let hole = [[-h, 0.3 * s, 1.0], [h, 0.3 * s, 1.0], [-h, 0.3 * s, no]];
                [[-s, 0.0, 0.0], [s, 0.0, 1.0], [-s, 0.0, no]]
                    .into_iter()
                    .chain(hole)
                    .collect()
            }
            _ => vec![[-s, -s, 0.0], [s, -s, 0.3], [0.0, 1.2 * s, 0.0]],
        };
        // all in one plane: straight, a bend, another one to either side
        let angles = [0.0, dice.roll(0.3, 3.1), dice.roll(-2.0, 2.0)];
        let radius = 1.0 / 2.5;
        let (mut at, mut way) = ([0.0, 0.0], 0.0f64);
        let (mut stops, mut middles, mut places) = (vec![[0.0; 3]], vec![], vec![]);
        for (k, angle) in angles.into_iter().enumerate() {
            let go = |t: f64| -> ([f64; 2], f64) {
                if k == 0 {
                    return ([at[0] + 0.3 * t, at[1]], way);
                }
                let (r, to) = (radius * angle.signum(), way + t * angle);
                (
                    [at[0] + r * (to.sin() - way.sin()), at[1] - r * (to.cos() - way.cos())],
                    to,
                )
            };
            places.extend((0..=300).map(|t| go(f64::from(t) / 300.0)));
            let ([x, y], _) = go(0.5);
            middles.push([x, y, 0.0]);
            let ([x, y], to) = go(1.0);
            stops.push([x, y, 0.0]);
            (at, way) = ([x, y], to);
        }
        let first = orrastra_field::first_axis([1.0, 0.0, 0.0]);
        let sweep = Sweep {
            stops: stops
                .iter()
                .map(|at| Stop {
                    at: *at,
                    size: 1.0,
                    tilt: 0.0,
                })
                .collect(),
            middles,
            profile: match i % 3 {
                0 if i % 2 == 0 => Profile::Box([s, 0.5 * s], 0.0),
                _ => Profile::Drawn(line.clone()),
            },
            flat: true,
            closed: false,
        };
        let gauge = Gauge::new(&shape(ShapeKind::Sweep(sweep)));
        let mut probe = gauge.probe();
        // X of the outline lies in the plane, or square to it
        let axes = |way: f64| {
            let (sin, cos) = way.sin_cos();
            let turn = |[x, y, z]: [f64; 3]| [x * cos - y * sin, x * sin + y * cos, z];
            let y = [0.0, -first[2], first[1]];
            [turn(first), turn(y)]
        };
        let on = |([x, y], way): ([f64; 2], f64), [u, v]: [f64; 2]| {
            let [a, b] = axes(way);
            add([x, y, 0.0], add(scale(a, u), scale(b, v)))
        };
        let skin: Vec<[f64; 2]> = outline::sides(&line)
            .flat_map(|k| {
                let (ends, bend) = outline::side(&line, k);
                (0..25).map(move |t| outline::along(ends, bend, f64::from(t) / 25.0)[0])
            })
            .collect();
        let mut all: Vec<[f64; 3]> = places.iter().flat_map(|p| skin.iter().map(|q| on(*p, *q))).collect();
        for end in [places[0], places[places.len() - 1]] {
            let inside = (0..900).map(|_| [dice.roll(-1.3 * s, 1.3 * s), dice.roll(-1.3 * s, 1.3 * s)]);
            all.extend(inside.filter(|q| outline::is_inside(&line, *q)).map(|q| on(end, q)));
        }
        for _ in 0..60 {
            let at = places[dice.of(places.len() as u32) as usize];
            let p = match dice.of(3) {
                0 => on(at, [dice.roll(-s, s), dice.roll(-s, s)]),
                _ => add([at.0[0], at.0[1], 0.0], dice.place(0.3)),
            };
            let near = all.iter().map(|q| far(p, *q)).fold(f64::INFINITY, f64::min);
            let v = probe.value(p);
            assert!(v.abs() < near + 1e-6, "{i}: {v} and {near} at {p:?}");
            let least = if v > 0.0 { near - 0.012 } else { 0.5 * near - 0.012 };
            assert!(v.abs() > least, "{i}: {v} and {near} at {p:?}");
        }
    }
}

/// The size of a part is what a person reads and snaps to: no room around it, also where it bends.
#[test]
fn what_bends_says_how_big_it_is() {
    let s = 0.5f64.sqrt();
    let stop = |at| Stop {
        at,
        size: 1.0,
        tilt: 0.0,
    };
    let turn = shape(ShapeKind::Sweep(Sweep {
        stops: vec![stop([0.0; 3]), stop([1.0, 0.0, 1.0])],
        middles: vec![[1.0 - s, 0.0, s]],
        profile: Profile::Box([0.1, 0.2], 0.0),
        flat: true,
        closed: false,
    }));
    let [low, high] = Gauge::new(&turn).size();
    // the first axis of the outline is square to the way, in the plane it bends in
    let first = orrastra_field::first_axis([0.0, 0.0, 1.0]);
    let [across, over] = if first[1].abs() > 0.5 { [0.2, 0.1] } else { [0.1, 0.2] };
    for (is, right) in low
        .into_iter()
        .chain(high)
        .zip([-across, -over, 0.0, 1.0, over, 1.0 + across])
    {
        assert!((is - right).abs() < 1e-6, "{low:?} to {high:?}");
    }
}
