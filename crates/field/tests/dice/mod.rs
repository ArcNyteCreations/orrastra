// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapes that come from chance, and are the same in every run. The picture engine's tests take them too: a new solid or step belongs in
//! here.

use std::sync::Arc;

use orrastra_field::nurbs::Surface;
use orrastra_field::{
    Bend, Bevel, BevelEnd, BevelStop, Cage, Change, Contour, Corner, Deform, Ends, FlowSection, Gauge, Heights, Lean,
    Loft, Operation, Pattern, Profile, Pulled, Relief, Seam, SeamKind, Section, SectionForm, Shape, ShapeKind, Spot,
    Stop, Sweep, Tile, Tiles, Wall, Within, add, cross, dot, scale, sub, unit,
};

type P3 = [f64; 3];

pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + (high - low) * ((self.0 >> 33) as f64 / f64::from(1u32 << 31))
    }

    pub fn of(&mut self, many: u32) -> u32 {
        self.roll(0.0, f64::from(many)) as u32
    }

    pub fn place(&mut self, far: f64) -> P3 {
        [0; 3].map(|_| self.roll(-far, far))
    }

    /// An outline pulled up whose sides and ends lean.
    pub fn leaning(&mut self) -> Pulled {
        let [a, b, tall] = [0; 3].map(|_| self.roll(0.2, 0.8));
        // the last side is round
        let line = vec![
            [a, -b, 0.0],
            [0.9, 0.1, 0.0],
            [0.4, 0.2, 0.0],
            [0.3, b, 0.0],
            [-0.5, 0.3, 0.3],
        ];
        // the card finds the near sides of many by a grid
        let line = match a > 0.5 {
            true => (0..20)
                .map(|i| {
                    let (sin, cos) = (std::f64::consts::TAU * f64::from(i) / 20.0).sin_cos();
                    let far = if i % 2 == 0 { a } else { 0.5 * (a + b) };
                    [far * cos, far * sin, if i % 5 == 0 { 0.2 } else { 0.0 }]
                })
                .collect(),
            false => line,
        };
        let rate = self.roll(-1.0, 1.0);
        let ends = [0; 2].map(|_| match self.of(2) {
            0 => [0.0; 2],
            _ => [self.roll(-0.4, 0.4), self.roll(-0.4, 0.4)],
        });
        Pulled {
            at: self.place(0.3),
            degrees: self.place(180.0),
            outline: match self.of(4) {
                0 => Contour::Box,
                1 => Contour::Circle,
                2 => Contour::Sides(3 + self.of(6)),
                _ => Contour::Drawn(line),
            },
            lean: Lean {
                rate,
                level: self.roll(-tall, tall),
                ends,
            },
            ..block([a, b, tall])
        }
    }

    /// Through two to five outlines of any form.
    /// Something flowing through two to four sections.
    /// From one section to the next. A person also pushes them close together.
    fn gap(&mut self, low: f64, high: f64) -> f64 {
        match self.of(5) {
            0 => self.roll(0.003, 0.03),
            _ => self.roll(low, high),
        }
    }

    pub fn flow(&mut self) -> Deform {
        let many = 2 + self.of(3);
        let even = self.of(2) == 0;
        let mut at = self.roll(-1.0, -0.5);
        let mut one = |_| {
            at += self.gap(0.3, 0.9);
            let size = self.roll(0.5, 1.8);
            FlowSection {
                at,
                moved: [0; 2].map(|_| self.roll(-0.4, 0.4)),
                size: [size, if even { size } else { self.roll(0.5, 1.8) }],
                turn: self.roll(-0.8, 0.8),
            }
        };
        let sections = (0..many).map(&mut one).collect();
        Deform::Flow {
            axis: self.of(3) as usize,
            middle: [0; 2].map(|_| self.roll(-0.3, 0.3)),
            sections,
            square: [0; 2].map(|_| self.of(2) == 0),
        }
    }

    pub fn loft(&mut self) -> Loft {
        let many = 2 + self.of(4);
        let (turns, squeezed) = (self.of(2) == 0, self.of(2) == 0);
        let mut z = self.roll(-1.0, -0.5);
        let sections = (0..many).map(|_| {
            z += self.gap(0.15, 0.7);
            let [x, y, _] = self.place(0.25);
            let (wide, high) = (self.roll(0.1, 0.7), self.roll(0.1, 0.7));
            let line = vec![
                [3.0, 1.0, 0.0],
                [4.0, 1.5, 0.35],
                [3.5, 2.0, 0.0],
                [3.2, 3.0, -0.3],
                [2.5, 2.0, 0.0],
            ];
            let star = (0..12).map(|i| {
                let (sin, cos) = (std::f64::consts::TAU * f64::from(i) / 12.0).sin_cos();
                let far = if i % 2 == 0 { 1.0 } else { 0.5 };
                [far * cos, far * sin, 0.0]
            });
            Section {
                form: match self.of(5) {
                    0 | 1 => SectionForm::Circle,
                    2 => SectionForm::Box,
                    3 => SectionForm::Drawn(line),
                    _ => SectionForm::Drawn(star.collect()),
                },
                at: [x, y, z],
                half: [wide, if squeezed { high } else { wide }],
                turn: if turns { self.roll(-1.5, 1.5) } else { 0.0 },
            }
        });
        Loft {
            sections: sections.collect(),
            square: [self.of(2) == 0, self.of(2) == 0],
        }
    }

    fn bend(&mut self, most: f64) -> Bend {
        Bend {
            size: self.roll(-most, most).max(0.0),
            flat: self.of(2) == 0,
        }
    }

    pub fn solid(&mut self) -> Arc<Shape> {
        let (at, degrees) = (self.place(1.0), self.place(180.0));
        let [a, b, c] = [0; 3].map(|_| self.roll(0.2, 1.0));
        let line = vec![[a, -b], [1.5, 0.1], [0.4, 0.2], [0.3, c]];
        shape(match self.of(13) {
            0 => ShapeKind::Cone {
                at,
                degrees,
                off: [0.0; 3],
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
            3 => ShapeKind::Revolved(line, [0.0; 2]),
            4 => ShapeKind::Lattice {
                pattern: [Pattern::Gyroid, Pattern::SchwarzP, Pattern::Cubic][(1000.0 * b) as usize % 3],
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
            10 => ShapeKind::Bevel(Box::new(self.bevel(at, [a, b, c]))),
            11 => ShapeKind::Cage(Arc::new(self.cage([a, b, c], at))),
            _ => {
                let outline = match self.of(4) {
                    0 => Contour::Circle,
                    1 => Contour::Sides(3 + self.of(5)),
                    2 => {
                        let bends = [0.0, 0.35, 1.2, -0.3];
                        Contour::Drawn(line.iter().zip(bends).map(|([x, y], bend)| [*x, *y, bend]).collect())
                    }
                    _ => Contour::Box,
                };
                let (size, flat) = (self.roll(-0.1, 0.1), self.of(2) == 0);
                // below 0 the sides lie inside of a drawn line
                let inside = matches!(outline, Contour::Drawn(_)) && !flat;
                ShapeKind::Pulled(Pulled {
                    at,
                    degrees,
                    off: [0.0; 3],
                    outline,
                    corner: Bend {
                        size: if inside { size } else { size.max(0.0) },
                        flat,
                    },
                    low: self.bend(0.1),
                    high: self.bend(0.1),
                    wall: self.roll(-0.1, 0.1).max(0.0),
                    ..block([a, b, c])
                })
            }
        })
    }

    /// A box with some corners pulled anywhere, often through its other side.
    pub fn cage(&mut self, half: P3, at: P3) -> Cage {
        let (mut points, mut faces) = Cage::block(half, at);
        // often from one line of a grid to another, so that faces lie in one plane and edges on each other
        let grid = self.of(2) == 0;
        for _ in 0..1 + self.of(4) {
            let i = self.of(8) as usize;
            points[i].at = add(points[i].at, self.place(1.5));
        }
        if grid {
            points
                .iter_mut()
                .for_each(|p| p.at = p.at.map(|x| (2.0 * x).round() / 2.0));
        }
        for face in &mut faces {
            face.fold(&points, self.of(2) == 0);
        }
        Cage::new(points, faces)
    }

    /// Along a straight edge with a corner of any kind at both ends, or once round a pin, a hole or a cone.
    fn bevel(&mut self, at: P3, [a, b, c]: P3) -> Bevel {
        let (one, flat) = (unit(at), self.of(2) == 0);
        let ratio = if flat { 0.5 + c } else { 1.0 };
        let size = 0.3 * b;
        let outside = self.of(2) == 0;
        let over = if outside && self.of(3) == 0 {
            self.roll(0.0, size)
        } else {
            0.0
        };
        if self.of(3) == 0 {
            let side = unit(cross(one, self.place(1.0)));
            let other = cross(one, side);
            let around = |i: u32| {
                let (sin, cos) = (f64::from(i) / 12.0 * std::f64::consts::TAU).sin_cos();
                add(at, scale(add(scale(side, cos), scale(other, sin)), a))
            };
            // a wall that leans is a cone
            let lean = if self.of(2) == 0 { 1.0 } else { self.roll(0.6, 1.0) };
            let round = if self.of(2) == 0 { lean } else { -lean };
            let wall = Wall {
                at,
                way: one,
                radius: a,
                round,
            };
            return Bevel {
                edge: 0,
                asked: 0.0,
                held: true,
                outside,
                walls: [Wall::plane(at, one), wall],
                flat,
                ratio,
                stops: (0..12).map(|i| BevelStop { at: around(i), size }).collect(),
                ends: None,
                over,
            };
        }
        let other = unit(self.place(1.0));
        let along = unit(cross(one, other));
        // as `Twin::bevels` makes them: a round reaches back at most two sizes, and grows only slowly where it reaches far
        let c = dot(one, other);
        let far = ((1.0 - c) / (1.0 + c).max(1e-9)).sqrt();
        let size = if flat { size } else { size.min(2.0 * size / far) };
        let less = (size - 0.8 * a * (0.4 / far.max(1.0)).min(0.25)).max(0.6 * size);
        let mut end = |to: f64| {
            let (all, sign) = (Corner::ALL, if flat { -1.0 } else { 1.0 });
            let mut on = || size * [0.0, sign, sign * 0.5, sign * 0.7][self.of(4) as usize];
            let mut beside = [[on(); 2], [on(); 2]];
            let mut corner = all[self.of(8) as usize];
            let rounds = !flat && beside.iter().all(|b| b[0] > 0.0);
            match corner {
                Corner::Ball if rounds => beside = [[size; 2]; 2],
                Corner::Ball | Corner::OverFirst | Corner::OverSecond => corner = Corner::All,
                Corner::Over if !rounds => corner = Corner::All,
                _ => {}
            }
            let leans = scale(self.place(1.0), 0.3);
            BevelEnd {
                wall: Wall::plane(add(at, scale(along, to)), unit(add(scale(along, to), scale(leans, a)))),
                corner,
                beside,
                triangle: None,
            }
        };
        let ends = [end(-a), end(a)];
        let stops = [(-a, size), (0.2 * a, less), (a, size)].map(|(to, size)| BevelStop {
            at: add(at, scale(along, to)),
            size,
        });
        Bevel {
            edge: 0,
            asked: 0.0,
            held: true,
            outside,
            walls: [Wall::plane(at, one), Wall::plane(at, other)],
            flat,
            ratio,
            stops: stops.into(),
            ends: Some(ends),
            over,
        }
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
            middles: vec![],
            stops,
            profile: match self.of(3) {
                0 => Profile::Round(a),
                1 => Profile::Box([a, b], a.min(b) * c),
                _ => Profile::Drawn(vec![[-a, -b, 0.0], [a, -b, 0.0], [a, b, 0.0], [0.0, 0.0, 0.0]]),
            },
            flat: self.of(2) == 0,
            closed,
        }
    }

    pub fn recipe(&mut self, deep: u32) -> Arc<Shape> {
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
        let change = match self.of(18) {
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
                relief: [Relief::Ripples, Relief::Knurl, Relief::Bumps][self.of(3) as usize],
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
            16 => {
                let [low, high] = Gauge::new(&a).size();
                Change::Tiles {
                    all: vec![self.tiles(&a)],
                    room: [low.map(|x| x - 0.2), high.map(|x| x + 0.2)],
                }
            }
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

    /// Waves on a shape, as distances in tiles where its surface is near.
    fn tiles(&mut self, of: &Arc<Shape>) -> (Within, Arc<Tiles>) {
        let gauge = Gauge::new(of);
        let bounds = gauge.size().map(|p| p.map(|x| x.clamp(-3.0, 3.0)));
        let long = (0..3).map(|k| bounds[1][k] - bounds[0][k]).fold(0.1, f64::max); // there may be nothing of it
        let (cell, waves) = (long / self.roll(14.0, 40.0), self.place(3.0).map(|x| x / long));
        let within = [Within::Add, Within::Cut, Within::Instead, Within::Shift, Within::Blend][self.of(5) as usize];
        let (mut probe, mut tiles) = (gauge.probe(), Tiles::new(cell));
        let size = cell * Tiles::CELLS as f64;
        let [low, high] = [
            bounds[0].map(|x| (x / size).floor() as i64 - 1),
            bounds[1].map(|x| (x / size).floor() as i64 + 1),
        ];
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    // where they stop, the value may jump but not change its sign
                    let [least, most] =
                        probe.look([x, y, z].map(|x| (x as f64 + 0.5) * size), 0.87 * size + 0.6 * cell);
                    if least > 0.0 || most < 0.0 {
                        continue;
                    }
                    let (corners, weights) = (0..Tiles::CORNERS)
                        .map(|i| {
                            let p = Tiles::corner([x, y, z], i).map(|x| x as f64 * cell);
                            let wave = (0..3).map(|k| (20.0 * waves[k] * p[k]).sin()).product::<f64>();
                            // of nothing up to all of the shape below is left
                            let weight = match within {
                                Within::Shift => 0,
                                Within::Blend => (f64::from(Tile::ALL) * (0.5 + wave).clamp(0.0, 1.0)) as u16,
                                _ => Tile::ALL,
                            };
                            let part = f64::from(weight) / f64::from(Tile::ALL);
                            ((part * probe.value(p) + 0.5 * cell * wave) as f32, weight)
                        })
                        .unzip();
                    tiles.put([x, y, z], Some(Arc::new(Tile::new(corners, Some(weights)))));
                }
            }
        }
        (within, Arc::new(tiles))
    }

    pub fn spot(&mut self) -> Spot {
        Spot::new(self.place(2.0), self.place(180.0), self.roll(0.3, 2.0))
    }
}

pub fn shape(kind: ShapeKind) -> Arc<Shape> {
    Shape::new(kind, &"step".into())
}

pub fn block([a, b, tall]: P3) -> Pulled {
    Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline: Contour::Box,
        half: [a, b],
        tall,
        corner: Bend::default(),
        low: Bend::default(),
        high: Bend::default(),
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }
}
