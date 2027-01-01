// SPDX-License-Identifier: GPL-3.0-or-later
//! A hand finds the points and edges that are there, and no others, and their names hold while the shape is worked on.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use std::time::Instant;

use orrastra_field::outline::{self, straight_line};
use orrastra_field::{
    Bend, Cage, Change, Contour, Deform, Ends, Eye, Face, Gauge, Gone, HandleKind, Kinds, Lean, Net, NetMaker,
    Operation, Pulled, Reached, Seam, SeamKind, Shape, ShapeKind, Spot, Standing, Twin, Which, add, cross, dot, long,
    scale, stand, sub, unit,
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

    fn of(&mut self, many: usize) -> usize {
        self.roll(0.0, many as f64) as usize
    }
}

// ---- what is really there, worked out from planes and round walls alone ----

#[derive(Clone, Copy)]
enum Wall {
    Flat(P3, f64),
    /// Round an axis along Z.
    Round([f64; 2], f64),
}

impl Wall {
    fn value(&self, p: P3) -> f64 {
        match self {
            Wall::Flat(n, d) => dot(*n, p) - d,
            Wall::Round([x, y], r) => (p[0] - x).hypot(p[1] - y) - r,
        }
    }

    fn out(&self, p: P3) -> P3 {
        match self {
            Wall::Flat(n, _) => *n,
            Wall::Round([x, y], _) => unit([p[0] - x, p[1] - y, 0.0]),
        }
    }

    fn mirrored(&self) -> Wall {
        match *self {
            Wall::Flat(n, d) => Wall::Flat([-n[0], n[1], n[2]], d),
            Wall::Round([x, y], r) => Wall::Round([-x, y], r),
        }
    }
}

#[derive(Clone)]
struct Solid {
    cuts: bool,
    walls: Vec<Wall>,
}

/// Solids joined and cut one after the other. `half`: which side of X counts, for one half of a mirror.
struct Truth {
    solids: Vec<Solid>,
    half: Option<f64>,
}

impl Truth {
    fn value(&self, p: P3) -> f64 {
        self.solids.iter().fold(f64::MAX, |all, s| {
            let own = s.walls.iter().fold(f64::MIN, |v, w| v.max(w.value(p)));
            if s.cuts { all.max(-own) } else { all.min(own) }
        })
    }

    /// Which way each wall faces that has surface right beside a place on it. Walls in one plane count once.
    fn around(&self, p: P3, ways: u32) -> Vec<P3> {
        let mut all: Vec<P3> = vec![];
        for w in self.solids.iter().flat_map(|s| &s.walls) {
            if w.value(p).abs() > 1e-8 {
                continue;
            }
            let n = w.out(p);
            let a = unit(cross(
                n,
                if n[0].abs() < 0.8 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                },
            ));
            let b = cross(n, a);
            let shows = (0..ways).any(|i| {
                let turn = (f64::from(i) + 0.1) * TAU / f64::from(ways);
                let q = add(p, scale(add(scale(a, turn.cos()), scale(b, turn.sin())), 2e-5));
                let q = sub(q, scale(w.out(q), w.value(q)));
                let [out, inside] = [1e-7, -1e-7].map(|by| self.value(add(q, scale(w.out(q), by))));
                self.value(q).abs() < 1e-12 && (out > 0.0) != (inside > 0.0)
            });
            if shows && !all.iter().any(|m| dot(*m, n).abs() > 1.0 - 1e-9) {
                all.push(n);
            }
        }
        all
    }

    fn is_real(&self, p: P3, many: usize) -> bool {
        if self.half.is_some_and(|half| p[0] * half < -1e-7) {
            return false;
        }
        // the plane of the mirror is where the other half begins
        let more = usize::from(self.half.is_some() && p[0].abs() < 1e-7);
        // an edge may be said to end a fiftieth of a pixel too late
        self.value(p).abs() < 5e-6 && self.around(p, 240).len() + more >= many
    }

    /// Every place where three walls meet and show.
    fn corners(&self) -> Vec<P3> {
        let walls: Vec<Wall> = self.solids.iter().flat_map(|s| s.walls.clone()).collect();
        let mut all: Vec<P3> = vec![];
        for (i, a) in walls.iter().enumerate() {
            for (k, b) in walls.iter().enumerate().skip(i + 1) {
                for c in &walls[k + 1..] {
                    for p in met([a, b, c]) {
                        if self.value(p).abs() < 1e-9
                            && !all.iter().any(|q| long(sub(*q, p)) < 1e-7)
                            && self.half.is_none_or(|half| p[0] * half > 1e-6)
                            && self.around(p, 40).len() > 2
                        {
                            all.push(p);
                        }
                    }
                }
            }
        }
        all
    }
}

/// Where three walls meet: only the ways of a part that is cut from above, two upright walls and a level one.
fn met(three: [&Wall; 3]) -> Vec<P3> {
    let level: Vec<f64> = three
        .iter()
        .filter_map(|w| match w {
            Wall::Flat([_, _, z], d) if z.abs() > 0.5 => Some(z * d),
            _ => None,
        })
        .collect();
    let up: Vec<&Wall> = three
        .into_iter()
        .filter(|w| !matches!(w, Wall::Flat([_, _, z], _) if z.abs() > 0.5))
        .collect();
    let (&[z], &[a, b]) = (&level[..], &up[..]) else {
        return vec![];
    };
    let flat = match (a, b) {
        (Wall::Flat(n, d), Wall::Flat(m, e)) => {
            let all = n[0] * m[1] - n[1] * m[0];
            if all.abs() < 1e-3 {
                return vec![];
            }
            vec![[(d * m[1] - e * n[1]) / all, (e * n[0] - d * m[0]) / all]]
        }
        (Wall::Flat(n, d), Wall::Round(c, r)) | (Wall::Round(c, r), Wall::Flat(n, d)) => {
            let far = d - n[0] * c[0] - n[1] * c[1];
            let half = (r * r - far * far).max(0.0).sqrt();
            [half, -half]
                .map(|h| [c[0] + n[0] * far - n[1] * h, c[1] + n[1] * far + n[0] * h])
                .into()
        }
        (Wall::Round(c, r), Wall::Round(e, s)) => {
            let to = [e[0] - c[0], e[1] - c[1]];
            let wide = to[0].hypot(to[1]);
            let far = (wide * wide + r * r - s * s) / (2.0 * wide);
            let half = (r * r - far * far).max(0.0).sqrt();
            let to = to.map(|x| x / wide);
            [half, -half]
                .map(|h| [c[0] + to[0] * far - to[1] * h, c[1] + to[1] * far + to[0] * h])
                .into()
        }
    };
    flat.into_iter().map(|[x, y]| [x, y, z]).collect()
}

// ---- made-up parts ----

fn shape(kind: ShapeKind, by: &str) -> Arc<Shape> {
    Shape::new(kind, &by.into())
}

fn pulled(outline: Contour, at: P3, degrees: f64, half: [f64; 2], tall: f64) -> Pulled {
    let none = Bend::default();
    Pulled {
        at,
        degrees: [0.0, 0.0, degrees],
        off: [0.0; 3],
        outline,
        half,
        tall,
        corner: none,
        low: none,
        high: none,
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }
}

fn block(by: &str, at: P3, half: P3) -> Arc<Shape> {
    shape(
        ShapeKind::Pulled(pulled(Contour::Box, at, 0.0, [half[0], half[1]], half[2])),
        by,
    )
}

fn join(a: &Arc<Shape>, b: Arc<Shape>, how: Operation, seam: Seam, by: &str) -> Arc<Shape> {
    let (a, b) = (a.clone(), vec![b]);
    shape(ShapeKind::Joined { a, b, how, seam }, by)
}

fn cut(a: &Arc<Shape>, b: Arc<Shape>, by: &str) -> Arc<Shape> {
    join(a, b, Operation::Subtract, Seam::SHARP, by)
}

fn changed(of: &Arc<Shape>, change: Change, by: &str) -> Arc<Shape> {
    let of = of.clone();
    shape(ShapeKind::Changed { of, change }, by)
}

fn walls(what: usize, [x, y, z]: P3, degrees: f64, half: [f64; 2], tall: f64) -> Vec<Wall> {
    let mut all = vec![
        Wall::Flat([0.0, 0.0, 1.0], z + tall),
        Wall::Flat([0.0, 0.0, -1.0], tall - z),
    ];
    let (sides, far): (usize, _) = match what {
        0 => (4, half),
        1 => {
            all.push(Wall::Round([x, y], half[0]));
            return all;
        }
        _ => (6, [half[0] * (PI / 6.0).cos(); 2]),
    };
    all.extend((0..sides).map(|i| {
        let turn = degrees.to_radians() + i as f64 * TAU / sides as f64;
        let n = [turn.cos(), turn.sin(), 0.0];
        Wall::Flat(n, n[0] * x + n[1] * y + far[i % 2])
    }));
    all
}

/// A plate that many boxes, cylinders and six-sided bars are cut out of or put on, `size` the bevels.
fn part(seed: u64, many: usize, size: f64, low: f64) -> (Arc<Shape>, Vec<Solid>) {
    let mut dice = Dice(seed);
    let half = [0.2, 0.13, 0.04];
    let mut all = block("plate", [0.0; 3], half);
    let mut solids = vec![Solid {
        cuts: false,
        walls: walls(0, [0.0; 3], 0.0, [half[0], half[1]], half[2]),
    }];
    for i in 0..many {
        let what = dice.of(3);
        let at = [dice.roll(low, 0.18), dice.roll(-0.11, 0.11), half[2]];
        let (degrees, tall) = (dice.roll(0.0, 170.0), dice.roll(0.006, 0.03));
        let wide = [dice.roll(0.006, 0.022), dice.roll(0.006, 0.02)];
        let outline = [Contour::Box, Contour::Circle, Contour::Sides(6)][what].clone();
        let mut solid = pulled(outline, at, degrees, wide, tall);
        solid.low.size = 0.2 * size;
        let how = [Operation::Subtract, Operation::Union][usize::from(dice.of(6) == 0)];
        let kind = [SeamKind::Round, SeamKind::Chamfer][dice.of(2)];
        let seam = Seam {
            kind: if size == 0.0 { SeamKind::Sharp } else { kind },
            size: size * dice.roll(0.5, 1.5),
            steps: 0,
        };
        let solid = shape(ShapeKind::Pulled(solid), &format!("solid{i}"));
        all = join(&all, solid, how, seam, &format!("join{i}"));
        solids.push(Solid {
            cuts: how == Operation::Subtract,
            walls: walls(what, at, degrees, wide, tall),
        });
    }
    (all, solids)
}

/// Looks at a place from another, on a 4K screen.
fn eye(from: P3, at: P3) -> Eye {
    let ahead = unit(sub(at, from));
    let right = unit(cross(ahead, [0.01, 0.0, 1.0]));
    let up = cross(right, ahead);
    let zoom = 2160.0 / 0.6;
    Eye {
        from,
        right: scale(right, zoom),
        up: scale(up, zoom),
        ahead,
        flat: false,
    }
}

fn from_above() -> Eye {
    eye([0.42, -0.52, 0.5], [0.0, 0.0, 0.02])
}

const RADIUS: f64 = 0.5;

/// Bent up round Y, as [`Deform::Bend`] does it.
fn bent([x, y, z]: P3) -> P3 {
    let (far, turn) = (RADIUS - z, x / RADIUS);
    [far * turn.sin(), y, RADIUS - far * turn.cos()]
}

fn straight([x, y, z]: P3) -> P3 {
    let far = x.hypot(RADIUS - z);
    [x.atan2(RADIUS - z) * RADIUS, y, RADIUS - far]
}

#[test]
fn a_hand_finds_the_points_and_edges_that_are_there_and_no_others() {
    let mut said = String::new();
    let (mut missed, mut tried) = (0, 0);
    for (name, seed) in [("sharp", 1), ("beveled", 2), ("mirrored", 3), ("bent", 4)] {
        let is_bent = seed == 4;
        let (many, low) = if seed > 2 { (9, 0.01) } else { (18, -0.18) };
        let (mut all, solids) = part(seed, many, if seed == 1 { 0.0 } else { 0.002 }, low);
        let mut truth = vec![Truth { solids, half: None }];
        if seed > 2 {
            all = changed(&all, Change::Mirror(0), "mirror");
            let mut solids = truth[0].solids.clone();
            for w in solids.iter_mut().flat_map(|s| &mut s.walls) {
                *w = w.mirrored();
            }
            truth[0].half = Some(1.0);
            let half = Some(-1.0);
            truth.push(Truth { solids, half });
        }
        if is_bent {
            let bend = Deform::Bend {
                axis: 0,
                toward: 2,
                radius: RADIUS,
            };
            all = changed(&all, Change::Deform(bend), "bend");
        }
        let twin = Twin::new(&all);
        let forth = |p: P3| if is_bent { bent(p) } else { p };
        let is_real = |p: P3, many| {
            truth
                .iter()
                .any(|t| t.is_real(if is_bent { straight(p) } else { p }, many))
        };

        // points, and places on the straight edges beside them
        let mut wanted: Vec<(HandleKind, P3)> = vec![];
        for (t, p) in truth.iter().flat_map(|t| t.corners().into_iter().map(move |p| (t, p))) {
            wanted.push((HandleKind::Point, forth(p)));
            let out = t.around(p, 40);
            for (i, a) in out.iter().enumerate() {
                for b in &out[i + 1..] {
                    let along = unit(cross(*a, *b));
                    let beside = [0.003, -0.003].map(|by| add(p, scale(along, by)));
                    let beside = beside.into_iter().filter(|p| t.is_real(*p, 2));
                    wanted.extend(beside.map(|p| (HandleKind::Edge, forth(p))));
                }
            }
        }
        let mut dice = Dice(99);
        let (mut times, mut found_all) = (vec![], 0);
        for from in [[0.42, -0.52, 0.5], [-0.46, 0.44, 0.42]] {
            let eye = eye(from, [0.0, 0.0, 0.02]);
            let mut probe = twin.gauge().probe();
            for _ in 0..200 {
                let (kind, want) = wanted[dice.of(wanted.len())];
                let to = sub(want, from);
                if probe.hit(from, unit(to), 10.0).is_some_and(|h| h.far < long(to) - 1e-6) {
                    continue; // something is in front of it
                }
                let on = eye.sees(want);
                let (far, turn) = (dice.roll(0.0, 9.0), dice.roll(0.0, TAU));
                let at = [on[0] + far * turn.cos(), on[1] + far * turn.sin()];
                let begun = Instant::now();
                let found = twin.under(&eye, at, 12.0, Kinds::ALL);
                times.push(begun.elapsed().as_secs_f64() * 1e3);
                for r in &found {
                    let many = match r.handle.kind {
                        HandleKind::Point => 3,
                        HandleKind::Edge => 2,
                        HandleKind::Face => continue,
                    };
                    found_all += 1;
                    assert!(
                        is_real(r.at, many),
                        "{name}: no such thing: {:?} at {:?}",
                        r.handle,
                        r.at
                    );
                }
                // of an edge any place near the pointer will do
                let near = if kind == HandleKind::Point {
                    1e-6
                } else {
                    20.0 * long(to) / long(eye.right)
                };
                let there = found
                    .iter()
                    .any(|r| r.handle.kind == kind && long(sub(r.at, want)) < near);
                (missed, tried) = (missed + usize::from(!there), tried + 1);
                if !there {
                    said += &format!("{name}: missed {kind:?} at {want:?}\n");
                }
            }
        }
        times.sort_by(f64::total_cmp);
        let [middle, most] = [2, 100].map(|part| times[times.len() - 1 - times.len() / part]);
        assert!(
            middle < 20.0,
            "{name}: {middle:.1} ms for one look, so the light lags behind the hand"
        );
        said += &format!("{name}: {found_all} found, {middle:.2} ms in the middle, {most:.2} in 99 of 100\n");
    }
    println!("{said}");
    assert!(missed * 100 < tried, "{missed} of {tried} missed\n{said}");
}

#[test]
fn a_wall_inside_the_material_makes_no_edge() {
    // the bar's side goes on inside the plate, and meets the cut there at 5 degrees
    let plate = block("plate", [0.0; 3], [0.2, 0.13, 0.04]);
    let bar = block("bar", [-0.05, 0.0, 0.04], [0.05, 0.05, 0.01]);
    let slot = pulled(Contour::Box, [0.02, 0.0, 0.04], 5.0, [0.02, 0.05], 0.03);
    let all = cut(
        &join(&plate, bar, Operation::Union, Seam::SHARP, "put"),
        shape(ShapeKind::Pulled(slot), "slot"),
        "cut",
    );
    let twin = Twin::new(&all);
    let eye = eye([0.3, 0.1, 0.4], [0.0, 0.0, 0.02]);
    let away = 0.02 * (1.0 - 5f64.to_radians().cos()) / 5f64.to_radians().sin();
    let buried = [0.0, -away, 0.03];
    let found = twin.under(&eye, eye.sees(buried), 12.0, Kinds::ALL);
    assert_eq!(
        found.iter().map(|r| r.handle.kind).collect::<Vec<_>>(),
        [HandleKind::Face],
        "{found:?}"
    );
}

/// What is under a place, as it is seen from above.
fn grab(twin: &Twin, kind: HandleKind, p: P3) -> Reached {
    let eye = from_above();
    let mut found = twin.under(&eye, eye.sees(p), 12.0, Kinds::ALL).into_iter();
    found
        .find(|r| r.handle.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} at {p:?}"))
}

fn stands(all: &Arc<Shape>, r: &Reached) -> Standing {
    Twin::new(all).stands(&r.handle, r.on, r.rest)
}

#[track_caller]
fn is_at(all: &Arc<Shape>, r: &Reached, p: P3) {
    match stands(all, r) {
        Standing::Here(now) => assert!(long(sub(now.at, p)) < 1e-6, "at {:?}, not {p:?}", now.at),
        other => panic!("{:?} should be at {p:?}, but {other:?}", r.handle),
    }
}

const ROUND: Seam = Seam {
    kind: SeamKind::Round,
    size: 0.004,
    steps: 0,
};

#[test]
fn a_name_holds_while_the_shape_is_worked_on() {
    let plate = block("plate", [0.0; 3], [0.2, 0.13, 0.04]);
    let slot = |x: f64| block("slot", [x, 0.0, 0.04], [0.02, 0.05, 0.01]);
    let with = |plate, x| join(plate, slot(x), Operation::Subtract, ROUND, "cut");
    let all = with(&plate, 0.0);
    let twin = Twin::new(&all);
    let corner = grab(&twin, HandleKind::Point, [0.02, -0.05, 0.04]);
    let edge = grab(&twin, HandleKind::Edge, [0.02, 0.01, 0.04]);
    let face = grab(&twin, HandleKind::Face, [0.1, 0.1, 0.04]);
    let sides = |r: &Reached| {
        r.handle
            .of
            .iter()
            .map(|f| format!("{} {}", f.by, f.side))
            .collect::<Vec<_>>()
    };
    assert_eq!(sides(&corner), ["plate +z", "slot +x", "slot -y"]);
    assert_eq!(sides(&edge), ["plate +z", "slot +x"]);
    assert_eq!(sides(&face), ["plate +z"]);

    // the edge goes along with the slot, what lies on the plate doesn't
    let moved = with(&plate, 0.03);
    is_at(&moved, &corner, [0.05, -0.05, 0.04]);
    is_at(&moved, &edge, [0.05, 0.01, 0.04]);
    is_at(&moved, &face, [0.1, 0.1, 0.04]);

    // steps before and after it, and one through its corner
    let early = cut(&plate, block("early", [0.1, 0.0, 0.04], [0.01; 3]), "first");
    is_at(&with(&early, 0.0), &corner, corner.at);
    let through = cut(&all, block("a", [0.04, -0.07, 0.04], [0.02; 3]), "later");
    is_at(&through, &corner, corner.at);

    // in a row it is the first one that was meant, and a grabbed copy says which it is
    let row = |count| {
        let step = [0.09, 0.0, 0.0];
        changed(&slot(-0.1), Change::Array { count, step }, "row")
    };
    let cuts = |count| join(&plate, row(count), Operation::Subtract, ROUND, "cut");
    is_at(&cuts(3), &corner, [-0.08, -0.05, 0.04]);
    let third = grab(&Twin::new(&cuts(3)), HandleKind::Point, [0.1, -0.05, 0.04]);
    let step: Arc<str> = "row".into();
    assert_eq!(third.handle.of[1].copies, [(step.clone(), Which::Copy(2))]);
    assert!(matches!(stands(&cuts(2), &third), Standing::Gone(Gone::Copy(by, Which::Copy(2))) if by == step));

    // copies on points go by the ids of these
    let on = |ids: &[i64]| {
        let spot = |id: &i64| {
            let at = [0.05 * *id as f64, 0.0, 0.0];
            (*id, Spot { at, ..Spot::HERE })
        };
        cut(
            &plate,
            changed(&slot(-0.1), Change::Copies(ids.iter().map(spot).collect()), "on"),
            "cut",
        )
    };
    let second = grab(&Twin::new(&on(&[1, 3, 4])), HandleKind::Point, [0.07, -0.05, 0.04]);
    is_at(&on(&[3, 1]), &second, [0.07, -0.05, 0.04]);

    // cut away, and what is not there any more
    let away = cut(&all, block("away", [0.02, -0.05, 0.04], [0.015; 3]), "later");
    assert!(matches!(stands(&away, &corner), Standing::Covered(p) if long(sub(p, corner.at)) < 1e-6));
    assert!(matches!(stands(&plate, &corner), Standing::Gone(Gone::Solid(by)) if *by == *"slot"));
    assert!(matches!(stands(&with(&plate, 0.5), &face), Standing::Here(_)));
    let mut other = pulled(Contour::Circle, [0.0, 0.0, 0.04], 0.0, [0.02; 2], 0.01);
    other.low.size = 0.002;
    let hole = cut(&plate, shape(ShapeKind::Pulled(other), "slot"), "cut");
    assert!(matches!(stands(&hole, &corner), Standing::Gone(Gone::Side(face)) if face.side == "+x"));

    // one solid in two places: nothing says which
    let above = Spot::new([0.0, 0.3, 0.0], [0.0; 3], 1.0);
    let twice = join(
        &all,
        shape(ShapeKind::Placed(above, all.clone()), "move"),
        Operation::Union,
        Seam::SHARP,
        "both",
    );
    assert!(matches!(stands(&twice, &corner), Standing::Several(all) if all.len() == 2));
}

/// The pointer right on a corner finds its edges there too, and what is picked so is still there when it is asked by its name.
#[test]
fn an_edge_picked_at_its_very_end_is_found_again() {
    let cube = block("cube", [0.0; 3], [0.5; 3]);
    let twin = Twin::new(&cube);
    let eye = eye([3.0, -4.0, 2.5], [0.0; 3]);
    let found = twin.under(&eye, eye.sees([0.5, -0.5, 0.5]), 8.0, Kinds::ALL);
    let edges = found.iter().filter(|r| r.handle.kind == HandleKind::Edge);
    let all: Vec<_> = edges.map(|r| stands(&cube, r)).collect();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|s| matches!(s, Standing::Here(_))), "{all:?}");
}

#[test]
fn an_edge_of_a_drawn_outline_is_its_point() {
    let drawn = |points: &[(&str, [f64; 2])]| {
        let outline = Contour::Drawn(straight_line(points.iter().map(|(_, p)| *p)));
        let ids: Vec<Arc<str>> = points.iter().map(|(id, _)| (*id).into()).collect();
        let mut solid = pulled(outline, [0.0; 3], 0.0, [0.0; 2], 0.04);
        (solid.names, solid.points) = (ids.clone(), ids);
        shape(ShapeKind::Pulled(solid), "drawn")
    };
    let (a, b, c) = (("a", [0.1, -0.1]), ("b", [0.1, 0.1]), ("c", [-0.1, 0.0]));
    let twin = Twin::new(&drawn(&[a, b, c]));
    let corner = grab(&twin, HandleKind::Point, [0.1, -0.1, 0.04]);
    let names = |of: &[Face]| of.iter().map(|f| f.side.clone()).collect::<Vec<_>>();
    assert_eq!(names(&corner.handle.of), ["+z", "pa"]);
    let edge = grab(&twin, HandleKind::Edge, [0.1, -0.1, 0.0]);
    assert_eq!(names(&edge.handle.of), ["pa"]);
    // one more point beside it is another side there, and the same edge
    let more = drawn(&[a, ("d", [0.12, 0.0]), b, c]);
    is_at(&more, &corner, [0.1, -0.1, 0.04]);
    is_at(&more, &edge, edge.at);
}

#[test]
fn an_edge_is_drawn_from_end_to_end() {
    let long_of = |line: &[P3]| line.windows(2).map(|w| long(sub(w[1], w[0]))).sum::<f64>();
    let plate = block("plate", [0.0; 3], [0.2, 0.13, 0.04]);
    let slot = block("slot", [0.0, -0.13, 0.04], [0.05, 0.02, 0.01]);
    let hole = pulled(Contour::Circle, [0.0, 0.05, 0.04], 0.0, [0.03; 2], 0.02);
    let all = cut(&plate, slot, "cut");
    let all = join(
        &all,
        shape(ShapeKind::Pulled(hole), "hole"),
        Operation::Subtract,
        ROUND,
        "other",
    );
    let twin = Twin::new(&all);
    let front = twin.line(&grab(&twin, HandleKind::Edge, [0.1, -0.13, 0.04]), 1e-5);
    assert!((long_of(&front) - 0.15).abs() < 1e-6, "{}", long_of(&front));
    let rim = grab(&twin, HandleKind::Edge, [0.03, 0.05, 0.04]);
    assert!((rim.radius.unwrap() - 0.03).abs() < 1e-12);
    let line = twin.line(&rim, 1e-5);
    assert_eq!(line.first(), line.last());
    assert!((long_of(&line) - TAU * 0.03).abs() < 1e-4, "{}", long_of(&line));
}

/// An offset rounds the outside edges, and a round is no side: edges end where it begins, and a face goes on over it.
#[test]
fn the_middles_and_centers_of_edges_and_faces_are_exact() {
    let hole = pulled(Contour::Circle, [0.05, 0.02, 0.04], 0.0, [0.03, 0.03], 0.02);
    let part = cut(
        &shape(
            ShapeKind::Pulled(pulled(Contour::Box, [0.0; 3], 30.0, [0.2, 0.13], 0.04)),
            "plate",
        ),
        shape(ShapeKind::Pulled(hole), "hole"),
        "cut",
    );
    let near = |a: P3, b: P3| long(sub(a, b)) < 1e-9;
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let at = |x: f64, y: f64, z: f64| [x * cos - y * sin, x * sin + y * cos, z];
    let twin = Twin::new(&part);
    let course = twin.course(&grab(&twin, HandleKind::Edge, at(0.12, 0.13, 0.04)));
    assert!(
        course.is_straight() && near(course.middle.unwrap(), at(0.0, 0.13, 0.04)),
        "{course:?}"
    );
    for end in [at(0.2, 0.13, 0.04), at(-0.2, 0.13, 0.04)] {
        assert!(course.ends.unwrap().iter().any(|p| near(*p, end)), "{course:?}");
    }
    for (rim, middle) in [
        ([0.08, 0.02, 0.04], [0.05, 0.02, 0.04]),
        ([0.05, 0.05, 0.02], [0.05, 0.02, 0.02]),
    ] {
        let course = twin.course(&grab(&twin, HandleKind::Edge, rim));
        assert!(
            course.ends.is_none() && near(course.center.unwrap(), middle),
            "{:?}",
            course.center
        );
    }
    // a hole in the face doesn't move its middle
    let top = twin.middle(&grab(&twin, HandleKind::Face, at(-0.1, 0.0, 0.04)));
    assert!(near(top.unwrap(), [0.0, 0.0, 0.04]), "{top:?}");
    let on = at(0.1, 0.13, 0.01);
    let beside = eye(at(0.1, 0.8, 0.1), on);
    let side = twin.under(&beside, beside.sees(on), 1.0, Kinds::ALL).pop().unwrap();
    let side = twin.middle(&side);
    assert!(near(side.unwrap(), at(0.0, 0.13, 0.0)), "{side:?}");
}

/// Where an edge goes through a plane is known to the last digit: a round one through any plane, and a straight one through the mirror
/// that it ends at.
#[test]
fn an_edge_crosses_a_plane_exactly() {
    let near = |a: P3, b: P3| long(sub(a, b)) < 1e-12;
    let hole = pulled(Contour::Circle, [0.15, 0.02, 0.04], 0.0, [0.03, 0.03], 0.02);
    let half = cut(
        &block("plate", [0.05, 0.0, 0.0], [0.2, 0.13, 0.04]),
        shape(ShapeKind::Pulled(hole), "hole"),
        "cut",
    );
    let spot = Spot::new([0.3, -0.1, 0.02], [0.0, 0.0, 25.0], 2.0);
    let whole = changed(&half, Change::Mirror(0), "mirror");
    let whole = shape(ShapeKind::Placed(spot, whole), "put");
    let twin = Twin::new(&whole);
    let [[at, out]] = whole.mirrors()[..] else {
        panic!("one mirror")
    };
    assert!(near(at, spot.at) && dot(out, spot.axes[0]).abs() > 1.0 - 1e-15);
    let meets = |on: P3, plane: [P3; 2]| {
        let edge = grab(&twin, HandleKind::Edge, spot.outside(on));
        let mut all = twin.crossings(&edge, &twin.course(&edge), plane);
        all.sort_by(|a, b| spot.inside(*a)[1].total_cmp(&spot.inside(*b)[1]));
        all
    };
    let front = meets([0.03, 0.13, 0.04], [at, out]);
    assert!(
        front.len() == 1 && near(front[0], spot.outside([0.0, 0.13, 0.04])),
        "{front:?}"
    );
    let through = [spot.outside([0.16, 0.0, 0.0]), out];
    let rim = meets([0.18, 0.02, 0.04], through);
    let high = (0.03f64.powi(2) - 0.01f64.powi(2)).sqrt();
    let both = [0.02 - high, 0.02 + high].map(|y| spot.outside([0.16, y, 0.04]));
    assert!(
        rim.len() == 2 && near(rim[0], both[0]) && near(rim[1], both[1]),
        "{rim:?}"
    );
}

#[test]
fn a_part_made_thicker_keeps_its_edges_and_faces() {
    let half = [0.1, 0.1, 0.04];
    let thick = changed(&block("plate", [0.0; 3], half), Change::Offset(0.003), "thick");
    let all = cut(&thick, block("slot", [0.05, 0.1, 0.04], [0.02, 0.05, 0.01]), "cut");
    let twin = Twin::new(&all);
    let edge = grab(&twin, HandleKind::Edge, [0.03, 0.08, 0.043]);
    let line = twin.line(&edge, 1e-5);
    let far = line.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
    assert!((far - 0.1).abs() < 2e-5, "it ends at {far}");

    let [y, z] = [0.8, 0.6].map(|part| 0.003 * part);
    let on_round = [-0.05, -0.1 - y, 0.04 + z];
    let face = grab(&twin, HandleKind::Face, on_round);
    assert!(face.out[0][1] < -0.5 && face.out[0][2] > 0.5, "on the round");
    is_at(&all, &face, face.at);
    // thicker still, it is on the round as before
    let more = changed(&block("plate", [0.0; 3], half), Change::Offset(0.004), "thick");
    let [x, y, z] = face.at;
    is_at(&more, &face, [x, -0.1 + (y + 0.1) / 0.75, 0.04 + (z - 0.04) / 0.75]);

    // the sides of what was cut out move the other way
    let plate = block("plate", [0.0; 3], half);
    let slot = block("slot", [0.05, 0.0, 0.04], [0.04, 0.05, 0.01]);
    let all = changed(&cut(&plate, slot, "cut"), Change::Offset(0.003), "thick");
    let corner = [0.013, 0.0, 0.033];
    is_at(&all, &grab(&Twin::new(&all), HandleKind::Edge, corner), corner);
}

/// Every three sides near the pointer were tried with each other: 64 bars through one middle took seconds.
#[test]
fn a_wheel_of_many_bars_takes_no_longer() {
    let bar = block("bar", [0.0; 3], [0.15, 0.004, 0.01]);
    let wheel = changed(&bar, Change::Radial { count: 64, axis: 2 }, "wheel");
    let (twin, eye) = (Twin::new(&wheel), from_above());
    let began = Instant::now();
    for x in [0.0, 0.02] {
        let found = twin.under(&eye, eye.sees([x, 0.0, 0.01]), 12.0, Kinds::ALL);
        assert_eq!(found.last().unwrap().handle.of[0].side, "+z");
    }
    let took = began.elapsed();
    assert!(took.as_millis() < 500, "{took:?}");
    let end = grab(&twin, HandleKind::Edge, [0.15, 0.0, 0.01]);
    assert_eq!(end.handle.of.len(), 2);
}

/// What hangs on a face goes along with it, wherever in the shape it is and whether it shows or not.
#[test]
fn a_face_is_found_without_looking_at_the_rest_of_the_shape() {
    let plate = |tall| block("plate", [0.0; 3], [0.2, 0.13, tall]);
    let slot = |x: f64, deep: f64| block("slot", [x, 0.0, 0.04], [0.02, 0.05, deep]);
    let mirrored = |tall, x, deep| changed(&cut(&plate(tall), slot(x, deep), "cut"), Change::Mirror(0), "mirror");
    let all = mirrored(0.04, 0.1, 0.01);
    let twin = Twin::new(&all);
    let find = |shape: &Arc<Shape>, r: &Reached| stand(shape, &r.handle.of[0], r.rest, r.at).unwrap();
    let is = |shape: &Arc<Shape>, r: &Reached, at: P3, out: P3| {
        let now = find(shape, r);
        assert!(
            long(sub(now.at, at)) < 1e-6 && long(sub(now.out, out)) < 1e-6,
            "{now:?}, not {at:?}"
        );
        now
    };
    // the floor of the slot, on the side of the mirror where it is not itself
    let floor = grab(&twin, HandleKind::Face, [-0.1, 0.01, 0.03]);
    assert_eq!(floor.handle.of[0].by, "slot".into());
    is(&all, &floor, floor.at, floor.out[0]);
    let [x, y, _] = floor.at;
    let now = is(
        &mirrored(0.04, 0.12, 0.02),
        &floor,
        [x - 0.02, y, 0.02],
        [0.0, 0.0, 1.0],
    );
    assert!(now.flat && long(sub(now.axes[0], floor.axes[0])) < 1e-6);
    // the top of the plate, once it is thicker
    let top = grab(&twin, HandleKind::Face, [0.05, 0.1, 0.04]);
    let [x, y, _] = top.at;
    is(&mirrored(0.06, 0.1, 0.01), &top, [x, y, 0.06], [0.0, 0.0, 1.0]);
    let gone = stand(&plate(0.04), &floor.handle.of[0], floor.rest, floor.at);
    assert!(matches!(gone, Err(Gone::Solid(by)) if *by == *"slot"));

    // each of 500 cuts asks for its face again in every picture of a drag
    let mut many = plate(0.04);
    let mut before = vec![];
    for i in 0..500 {
        let at = [
            -0.19 + 0.38 * f64::from(i % 25) / 24.0,
            -0.12 + 0.24 * f64::from(i / 25) / 19.0,
            0.04,
        ];
        before.push(many.clone());
        many = cut(&many, block(&format!("cut {i}"), at, [0.003; 3]), &format!("cut {i}"));
    }
    let began = Instant::now();
    for shape in &before {
        find(shape, &top);
    }
    let took = began.elapsed();
    println!("500 cuts found their face in {took:?}");
    assert!(took.as_millis() < 100, "{took:?}");
}

fn net(shape: &Arc<Shape>) -> Net {
    let make = NetMaker::new(&Arc::new(Twin::new(shape)));
    let all = (0..make.many()).map(|i| make.piece(i)).collect();
    make.join(all)
}

/// A box whose sides lean in, with a floor that slopes, has the edges and faces of what is left of a pyramid. A round one is a cone.
#[test]
fn what_leans_has_its_faces_and_edges() {
    let lean = Lean {
        rate: -0.5,
        level: -0.2,
        ends: [[0.0; 2], [0.25, 0.0]],
    };
    let leaning = |outline| Pulled {
        lean,
        ..pulled(outline, [0.0; 3], 0.0, [0.4, 0.3], 0.2)
    };
    let all = shape(ShapeKind::Pulled(leaning(Contour::Box)), "box");
    let of = net(&all);
    assert_eq!((of.points.len(), of.edges.len(), of.faces.len()), (8, 12, 6));
    assert!(of.faces.iter().all(|f| f.flat));
    // at the top x = 0.4 - 0.5 (z + 0.2) and z = 0.2 + 0.25 x
    let x = (0.4 - 0.5 * 0.4) / (1.0 + 0.5 * 0.25);
    let corner = [x, 0.3 - 0.5 * (0.4 + 0.25 * x), 0.2 + 0.25 * x];
    assert!(
        of.points.iter().any(|p| long(sub(p.is.at, corner)) < 1e-9),
        "{corner:?}"
    );
    let base = of.faces.iter().find(|f| f.is.out[0][2] < -0.99).unwrap();
    assert!((base.area.unwrap() - 0.48).abs() < 1e-9);

    let round = net(&shape(ShapeKind::Pulled(leaning(Contour::Circle)), "round"));
    assert_eq!((round.edges.len(), round.faces.len()), (2, 3));
    let wall = round.faces.iter().find(|f| !f.flat).unwrap();
    assert!(
        wall.is.radius.is_none() && (wall.is.out[0][2] - 0.2f64.sqrt()).abs() < 1e-6,
        "{:?}",
        wall.is
    );

    // round sides that go on smoothly in straight ones do so at every height
    let quarter = (PI / 8.0).tan();
    let line = vec![
        [-0.4, -0.3, 0.0],
        [0.4, -0.3, 0.0],
        [0.4, 0.1, quarter],
        [0.2, 0.3, 0.0],
        [-0.4, 0.3, 0.0],
    ];
    let of = net(&shape(ShapeKind::Pulled(leaning(Contour::Drawn(line))), "drawn"));
    assert_eq!(of.faces.len(), 7);
    let low = of
        .edges
        .iter()
        .filter(|e| e.line.iter().all(|p| (p[2] + 0.2).abs() < 1e-9));
    let around: f64 = low.flat_map(|e| e.line.windows(2)).map(|w| long(sub(w[1], w[0]))).sum();
    assert!((around - (2.8 - 0.4 + 0.1 * PI)).abs() < 1e-3, "{around}");
}

/// The line around the top of a plate with a round hole, a slot and two round corners, one of them cut, seen moved and twice as large.
#[test]
fn a_face_has_an_outline() {
    let quarter = (PI / 8.0).tan();
    let line = vec![
        [-0.4, -0.3, 0.0],
        [0.4, -0.3, 0.0],
        [0.4, 0.2, quarter],
        [0.3, 0.3, 0.0],
        [-0.4, 0.3, 0.0],
    ];
    let plate = shape(
        ShapeKind::Pulled(pulled(Contour::Drawn(line), [0.0; 3], 0.0, [0.0; 2], 0.1)),
        "plate",
    );
    let round = |x: f64, r: f64| {
        shape(
            ShapeKind::Pulled(pulled(Contour::Circle, [x, 0.0, 0.0], 0.0, [r, r], 0.5)),
            "round",
        )
    };
    let all = cut(&cut(&plate, round(0.1, 0.08), "hole"), round(-0.4, 0.1), "bite");
    let net = net(&all);
    let top = net.faces.iter().position(|f| f.flat && f.is.out[0][2] > 0.9).unwrap();
    for mirrored in [1.0, -1.0] {
        let found = net
            .outline(top as u32, 1e-7, |[x, y, z]| {
                [2.0 * mirrored * x + 1.0, 2.0 * y, 2.0 * z]
            })
            .unwrap();
        let [_, right, up, out] = found.plane;
        assert!(long(sub(cross(right, up), out)) < 1e-9 && out[2] > 0.999, "{out:?}");
        let corner = (1.0 - PI / 4.0) * 0.1 * 0.1;
        let covers = 4.0 * (0.8 * 0.6 - corner - PI * 0.08 * 0.08 - 0.5 * PI * 0.1 * 0.1);
        let areas = found.lines.iter().map(|line| 0.5 * outline::area(line).abs());
        let (most, sum) = areas.fold((0.0, 0.0), |(most, sum): (f64, f64), a| (most.max(a), sum + a));
        assert!((2.0 * most - sum - covers).abs() < 1e-6, "{most} {sum} {covers}");
        // four straight sides and the piece beside the bite, a corner, the bite and the hole
        let many: usize = found.lines.iter().map(Vec::len).sum();
        assert!(found.lines.len() == 2 && many <= 10, "{:?}", found.lines);
    }
    let wall = net.faces.iter().position(|f| !f.flat).unwrap();
    assert!(net.outline(wall as u32, 1e-7, |p| p).is_none());
}

fn far_from(p: P3, line: &[P3]) -> f64 {
    let ways = line.windows(2).map(|w| {
        let to = sub(w[1], w[0]);
        let on = (dot(sub(p, w[0]), to) / dot(to, to)).clamp(0.0, 1.0);
        long(sub(p, add(w[0], scale(to, on))))
    });
    ways.fold(f64::MAX, f64::min)
}

/// Every point is there with the edges that leave it, every rim, and nothing that isn't there.
fn look_through(seed: u64) {
    let kind = seed % 4;
    let (many, low) = if kind > 1 { (9, 0.01) } else { (18, -0.18) };
    let (mut all, solids) = part(seed, many, if kind == 0 { 0.0 } else { 0.002 }, low);
    let mut truth = vec![Truth { solids, half: None }];
    if kind > 1 {
        all = changed(&all, Change::Mirror(0), "mirror");
        let mut solids = truth[0].solids.clone();
        for w in solids.iter_mut().flat_map(|s| &mut s.walls) {
            *w = w.mirrored();
        }
        truth[0].half = Some(1.0);
        let half = Some(-1.0);
        truth.push(Truth { solids, half });
    }
    type Way = fn(P3) -> P3;
    let (mut forth, mut back): (Way, Way) = (|p| p, |p| p);
    if kind == 3 {
        let bend = Deform::Bend {
            axis: 0,
            toward: 2,
            radius: RADIUS,
        };
        all = changed(&all, Change::Deform(bend), "bend");
        (forth, back) = (bent, straight);
    }
    let net = net(&all);
    let is_real = |p: P3, many| truth.iter().any(|t| t.is_real(back(p), many));
    for p in &net.points {
        assert!(is_real(p.is.at, 3), "part {seed}: no such point {:?}", p.is);
    }
    for e in &net.edges {
        assert!(is_real(e.is.at, 2), "part {seed}: no such edge {:?}", e.is);
        assert!(
            e.line.iter().all(|p| is_real(*p, 2)),
            "part {seed}: {:?} goes too far",
            e.is
        );
    }
    for t in &truth {
        let corners = t.corners();
        for p in corners.iter().copied() {
            // steps of a few thousandths of a millimeter are too fine for it
            if corners.iter().any(|q| *q != p && long(sub(*q, p)) < 1e-4) {
                continue;
            }
            let there = net.points.iter().find(|q| long(sub(q.is.at, forth(p))) < 1e-6);
            let there = there.unwrap_or_else(|| panic!("part {seed}: no point at {p:?}"));
            // the edges that leave it
            let out = t.around(p, 40);
            let mut leave = 0;
            for (i, a) in out.iter().enumerate() {
                for b in &out[i + 1..] {
                    let along = unit(cross(*a, *b));
                    // a round wall leaves the straight way at once
                    let beside = |by: f64| {
                        let mut q = add(p, scale(along, by));
                        let near = t.solids.iter().flat_map(|s| &s.walls);
                        let near = near.filter(|w| w.value(p).abs() < 1e-9);
                        for w in
                            near.filter(|w| dot(w.out(p), *a).abs() > 0.999_999 || dot(w.out(p), *b).abs() > 0.999_999)
                        {
                            q = sub(q, scale(w.out(q), w.value(q)));
                        }
                        q
                    };
                    leave += [1e-4, -1e-4].iter().filter(|by| t.is_real(beside(**by), 2)).count();
                }
            }
            // beside a wedge as thin as a blade the way to the count is wider than the wedge
            let blade = out
                .iter()
                .enumerate()
                .any(|(i, a)| out[..i].iter().any(|b| dot(*a, *b).abs() > 0.9));
            assert!(
                blade || there.edges.len() == leave,
                "part {seed} at {p:?}: {:?}, not {leave}",
                there.edges
            );
        }
        // rims without any point
        let round = t.solids.iter().flat_map(|s| &s.walls);
        for w in round {
            let Wall::Round([x, y], r) = *w else { continue };
            for z in t.solids.iter().flat_map(|s| &s.walls) {
                let Wall::Flat([0.0, 0.0, up], d) = *z else { continue };
                for i in 0..40 {
                    let turn = (f64::from(i) + 0.3) * TAU / 40.0;
                    let p = [x + r * turn.cos(), y + r * turn.sin(), up * d];
                    if t.is_real(p, 2) && t.half.is_none_or(|h| p[0] * h > 1e-6) {
                        let p = forth(p);
                        let off = net.edges.iter().map(|e| far_from(p, &e.line)).fold(f64::MAX, f64::min);
                        assert!(off < 0.02 * r, "part {seed}: no edge at {p:?}, {off} away");
                    }
                }
            }
        }
    }
}

/// A box with one corner pulled, which folds its top.
fn pulled_corner(to: P3) -> Arc<Shape> {
    let (mut points, mut faces) = Cage::block([0.1; 3], [0.0; 3]);
    points[7].at = to;
    faces.iter_mut().for_each(|face| face.fold(&points, true));
    shape(ShapeKind::Cage(Arc::new(Cage::new(points, faces))), "box")
}

/// A box becomes a cage when one corner is pulled: what was called by its sides is still called so, and goes along.
#[test]
fn names_stay_when_a_corner_is_pulled() {
    let cube = block("box", [0.0; 3], [0.1; 3]);
    let twin = Twin::new(&cube);
    let to = [0.12, 0.13, 0.15];
    let free = pulled_corner(to);
    let corner = grab(&twin, HandleKind::Point, [0.1, -0.1, 0.1]);
    is_at(&free, &corner, [0.1, -0.1, 0.1]);
    for (kind, at) in [
        (HandleKind::Edge, [0.0, -0.1, 0.1]),
        (HandleKind::Face, [0.05, -0.1, 0.05]),
    ] {
        is_at(&free, &grab(&twin, kind, at), at);
    }
    // the corner itself is where it was pulled to, and has the same name from there
    let far = [0.0999, 0.0999, 0.1];
    let pulled = twin.under(&eye([0.5, 0.45, 0.6], far), [0.0; 2], 12.0, Kinds::ALL);
    let pulled = pulled
        .iter()
        .find(|r| r.handle.kind == HandleKind::Point)
        .expect("it is seen");
    is_at(&free, pulled, to);

    let net = net(&free);
    assert_eq!((net.points.len(), net.edges.len()), (8, 12), "a fold is no edge");
    for e in &net.edges {
        let names: Vec<_> = e.is.handle.of.iter().map(|f| &f.side).collect();
        assert!(names[0] != names[1] && e.ends.iter().all(Option::is_some), "{names:?}");
    }
    // three faces are folded, each into two that go on in each other
    assert_eq!(net.faces.len(), 9);
    assert_eq!(net.faces.iter().filter(|f| f.flush.len() == 1).count(), 6);

    // a cut on the top lies on that half of it where it was made
    let face = pulled
        .handle
        .of
        .iter()
        .find(|f| f.side == "+z")
        .expect("it has a top")
        .clone();
    for on in [[0.05, -0.05, 0.1], [-0.05, 0.05, 0.1]] {
        let stand = stand(&free, &face, on, on).expect("it is there");
        assert!(
            stand.flat && (stand.at[0] > stand.at[1]) == (on[0] > on[1]),
            "{stand:?}"
        );
        assert!(Gauge::new(&free).probe().value(stand.at).abs() < 1e-9, "{stand:?}");
    }
}

/// What rules pick by.
#[test]
fn a_net_has_all_points_and_edges_of_a_part() {
    let first: u64 = std::env::var("ORRASTRA_SEED").map_or(1, |s| s.parse().unwrap());
    std::thread::scope(|s| {
        for lane in 0..4 {
            s.spawn(move || (first..first + 16).skip(lane).step_by(4).for_each(look_through));
        }
    });
}

/// What a box takes that doesn't see through: a place counts as hidden when a ray to it goes through material, step by step.
#[test]
fn what_is_hidden_is_not_seen() {
    let eye = from_above();
    let mut told = [0, 0];
    for seed in 1..9 {
        let (all, solids) = part(seed, 18, 0.0, -0.18);
        let truth = Truth { solids, half: None };
        let net = net(&all);
        let twin = Twin::new(&all);
        let mut sight = twin.sight();
        let points = net.points.iter().map(|p| p.is.at);
        for p in points.chain(net.edges.iter().map(|e| e.is.at)) {
            let to = sub(p, eye.from);
            let (far, px) = (dot(to, to).sqrt(), eye.pixel(p));
            // from three pixels before the place on
            let depth = (0..3000).map(|i| truth.value(add(eye.from, scale(to, 1.0 - (3.0 + f64::from(i)) * px / far))));
            let deepest = depth.fold(f64::MAX, f64::min) / px;
            let sees = sight.sees(&eye, p);
            // a ray that only touches something may go either way
            assert!(
                if sees { deepest > -0.5 } else { deepest < 0.5 },
                "part {seed}: {p:?}, sees: {sees}, {deepest} pixels deep"
            );
            told[usize::from(sees)] += 1;
        }
    }
    assert!(told[0] > 300 && told[1] > 300, "{told:?}");
}

/// A round leaves of a box what is flat, however small. Of a ball, which is a round cylinder, nothing is left.
#[test]
fn a_round_covers_a_face_only_when_nothing_is_left() {
    let left = |outline: Contour, size: f64| {
        let round = Bend { size, flat: false };
        let is_box = matches!(outline, Contour::Box);
        let solid = Pulled {
            along: 2,
            at: [0.0; 3],
            off: [0.0; 3],
            degrees: [0.0; 3],
            outline,
            half: [0.5; 2],
            tall: 0.5,
            corner: if is_box { round } else { Bend::default() },
            low: round,
            high: round,
            turn: 0.0,
            lean: Lean::default(),
            ends: Ends::Edged,
            wall: 0.0,
            names: vec![],
            points: vec![],
        };
        let net = net(&Shape::new(ShapeKind::Pulled(solid), &"one".into()));
        net.faces.iter().filter(|f| !f.covered).count()
    };
    for size in [0.1, 0.45, 0.48, 0.495] {
        assert_eq!(left(Contour::Box, size), 6, "rounded by {size}");
    }
    assert_eq!(left(Contour::Circle, 0.5), 0);
}

/// Following only the rays that meet the plane of a face shows the same of it as following all, whatever stands before it.
#[test]
fn a_face_looks_the_same_when_its_plane_is_known() {
    let mut known = 0;
    for seed in 0..40 {
        let mut dice = Dice(seed);
        let shape = part(seed, 5, 0.0, 0.0).0;
        let twin = Twin::new(&shape);
        let around = |dice: &mut Dice| std::array::from_fn(|_| dice.roll(-0.05, 0.05));
        let mut eye = eye([0.42 * dice.roll(-1.0, 1.0), -0.52, 0.5], [0.0; 3]);
        eye.flat = seed % 4 == 0;
        if eye.flat {
            (eye.right, eye.up) = (scale(eye.right, 1.4), scale(eye.up, 1.4));
        }
        for _ in 0..6 {
            let way = unit(sub(around(&mut dice), eye.from));
            let Some(hit) = twin.gauge().probe().hit(eye.from, way, 2.0) else {
                continue;
            };
            let Some(face) = twin.face_at(hit.at, 1e-6) else {
                continue;
            };
            let plane = twin.plane(&face);
            known += usize::from(plane.is_some());
            let name = &face.handle.of[0];
            for i in -4..4 {
                let line = [
                    [-700.0, 150.0 * f64::from(i) - 500.0],
                    [700.0, 150.0 * f64::from(i) + 500.0],
                ];
                let [all, quick] = [None, plane].map(|plane| twin.stripe(&eye, line, 9.0, name, plane));
                assert_eq!(all.len(), quick.len(), "{seed} {name:?}: {all:?} {quick:?}");
                for (a, b) in all.iter().zip(&quick) {
                    let off = |i: usize, k: usize| long(sub(a[i], b[k])) / eye.pixel(a[i]);
                    let ends = off(0, 0).max(off(a.len() - 1, b.len() - 1));
                    assert!(ends < 3.0, "{seed} {name:?}: {ends} pixels, {a:?} {b:?}");
                }
            }
        }
    }
    assert!(known > 50, "{known}");
}
