// SPDX-License-Identifier: GPL-3.0-or-later
//! What a rule picks on a chance part is what lies there when all its parts are gone through.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_core::{Among, Args, Body, Desk, Item, Known, LineKind, PickParts, Run, command};
use orrastra_field::{
    Bend, Change, Contour, Ends, HandleKind, Lean, NetMaker, Operation, Pulled, Seam, Shape, ShapeKind, Twin,
};
use orrastra_nodes::Anchor;
use orrastra_scene::{Matrix, Value};

/// The top of the plate, and how far its cells lie apart.
const TOP: f64 = 0.1;
const CELL: f64 = 0.1;

struct Dice(u64);

impl Dice {
    fn of(&mut self, many: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % many
    }
}

/// One solid that is cut out of the plate, or put on it, in a cell of its own.
struct Tool {
    middle: [f64; 2],
    cuts: bool,
    /// 4 or 6; 0 is round.
    sides: usize,
    half: [f64; 2],
    tall: f64,
}

impl Tool {
    fn many(&self) -> usize {
        self.sides.max(1)
    }

    /// How high its other end is.
    fn end(&self) -> f64 {
        TOP + if self.cuts { -self.tall } else { self.tall }
    }

    fn holds(&self, p: [f64; 3]) -> bool {
        (0..2).all(|i| (p[i] - self.middle[i]).abs() < 0.5 * CELL)
    }

    fn area(&self) -> f64 {
        let [a, b] = self.half;
        match self.sides {
            0 => std::f64::consts::PI * a * a,
            4 => 4.0 * a * b,
            _ => 1.5 * 3f64.sqrt() * a * a,
        }
    }
}

fn part(seed: u64) -> (Arc<Shape>, Vec<Tool>) {
    let mut dice = Dice(seed);
    let pulled = |outline, at, turn, half, tall| {
        let none = Bend::default();
        ShapeKind::Pulled(Pulled {
            off: [0.0; 3],
            at,
            degrees: [0.0, 0.0, turn],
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
        })
    };
    let plate = pulled(Contour::Box, [0.0; 3], 0.0, [3.0 * CELL, 2.0 * CELL], TOP);
    let mut all = Shape::new(plate, &"plate".into());
    let mut tools = vec![];
    for i in 0..24 {
        let middle = [(f64::from(i % 6) - 2.5) * CELL, (f64::from(i / 6) - 1.5) * CELL];
        let sides = [0, 4, 6][dice.of(3)];
        let half = match sides {
            4 => [[0.02, 0.028], [0.025, 0.025]][dice.of(2)],
            _ => [[0.02; 2], [0.03; 2]][dice.of(2)],
        };
        let tool = Tool {
            middle,
            cuts: dice.of(3) > 0,
            sides,
            half,
            tall: [0.013, 0.037][dice.of(2)],
        };
        let outline = match sides {
            0 => Contour::Circle,
            4 => Contour::Box,
            sides => Contour::Sides(sides as u32),
        };
        let solid = pulled(
            outline,
            [middle[0], middle[1], TOP],
            dice.of(80) as f64,
            half,
            tool.tall,
        );
        let how = if tool.cuts {
            Operation::Subtract
        } else {
            Operation::Union
        };
        let b = vec![Shape::new(solid, &format!("tool{i}").as_str().into())];
        let joined = ShapeKind::Joined {
            a: all,
            b,
            how,
            seam: Seam::SHARP,
        };
        all = Shape::new(joined, &format!("join{i}").as_str().into());
        tools.push(tool);
    }
    (all, tools)
}

fn among(shape: &Arc<Shape>) -> Among {
    let twin = Arc::new(Twin::new(shape));
    let maker = NetMaker::new(&twin);
    let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
    let body = Body {
        object: "Part".into(),
        label: "Part".into(),
        known: Arc::new(Known::new(twin, net)),
        // twice as big in the world, and turned
        place: Matrix {
            turn: [[0.0, -2.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]],
            at: [5.0, 0.0, 0.0],
        },
        sorts: HashMap::new(),
    };
    Among::new(vec![body], &[], &[])
}

/// Picks these, then does a rule. Sorted.
fn rule<const N: usize>(a: &mut Among, picked: &[Item], id: &str, args: [(&str, Value); N]) -> Vec<Item> {
    a.picked = picked.to_vec();
    let command = command(id).unwrap();
    let args: Args = args.into_iter().map(|(n, v)| (n.into(), v)).collect();
    let Run::Picks(rule) = command.run else { panic!("{id}") };
    let made = rule(a, &command.fill(&args).unwrap()).unwrap_or_else(|why| panic!("{id}: {why:#}"));
    sorted(made.parts)
}

fn sorted(mut all: Vec<Item>) -> Vec<Item> {
    all.sort_by_key(|i| (i.body, i.kind, i.i));
    all
}

#[test]
fn a_rule_picks_what_is_there_on_a_chance_part() {
    for seed in 1..=6 {
        let (shape, tools) = part(seed);
        let mut a = among(&shape);
        let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
        let edge = |i: &Item, a: &Among| a.bodies[0].known.net.edges[i.i as usize].line.clone();
        // all of a kind whose whole line, or place, says yes
        let edges = |a: &Among, yes: &dyn Fn([f64; 3]) -> bool| -> Vec<Item> {
            a.all(HandleKind::Edge)
                .filter(|i| edge(i, a).iter().all(|p| yes(*p)))
                .collect()
        };
        let faces = |a: &Among, yes: &dyn Fn([f64; 3], [f64; 3]) -> bool| -> Vec<Item> {
            a.all(HandleKind::Face)
                .filter(|i| yes(a.is(*i).at, a.is(*i).out[0]))
                .collect()
        };
        let sum = |of: &dyn Fn(&Tool) -> usize| tools.iter().map(of).sum::<usize>();
        let corners = sum(&|t| 2 * t.sides);
        assert_eq!(a.all(HandleKind::Point).count(), 8 + corners, "part {seed}");
        let top = faces(&a, &|p, out| near(p[2], TOP) && out[2] > 0.9);
        assert_eq!(top.len(), 1);
        for (n, t) in tools.iter().enumerate() {
            let what = format!("part {seed}, tool {n} with {} sides", t.sides);
            let rim = edges(&a, &|p| t.holds(p) && near(p[2], TOP));
            let end = edges(&a, &|p| t.holds(p) && near(p[2], t.end()));
            let floor = faces(&a, &|p, _| t.holds(p) && near(p[2], t.end()));
            let walls = faces(&a, &|p, out| t.holds(p) && out[2].abs() < 0.01);
            let upright: Vec<Item> = edges(&a, &|p| t.holds(p));
            let upright: Vec<Item> = upright
                .into_iter()
                .filter(|i| !rim.contains(i) && !end.contains(i))
                .collect();
            assert_eq!([rim.len(), end.len(), walls.len()], [t.many(); 3], "{what}");
            assert_eq!([upright.len(), floor.len()], [t.sides, 1], "{what}");

            assert_eq!(rule(&mut a, &rim[..1], "parts_loop", []), rim, "{what}: the seam");
            let side = a.anchor(floor[0]).write();
            assert_eq!(
                rule(&mut a, &end[..1], "parts_loop", [("side", side)]),
                end,
                "{what}: around the floor"
            );
            assert_eq!(rule(&mut a, &floor, "parts_loop", []), end, "{what}: the border");
            if t.sides == 0 {
                let both = sorted([rim.clone(), end.clone()].concat());
                assert_eq!(rule(&mut a, &rim, "parts_ring", []), both, "{what}");
            } else {
                assert_eq!(rule(&mut a, &upright[..1], "parts_ring", []), upright, "{what}");
            }
            let own = sorted([floor.clone(), walls.clone()].concat());
            assert_eq!(
                rule(&mut a, &walls[..1], "parts_linked", [("by", "STEP".into())]),
                own,
                "{what}"
            );
            assert_eq!(rule(&mut a, &floor, "parts_linked", []), floor, "{what}: flat");
            assert_eq!(rule(&mut a, &floor, "parts_grow", []), own, "{what}");
            assert_eq!(rule(&mut a, &own, "parts_shrink", []), floor, "{what}");

            assert_eq!(
                rule(&mut a, &floor, "parts_convert", [("kind", "EDGE".into())]),
                end,
                "{what}"
            );
            assert_eq!(
                rule(&mut a, &end, "parts_convert", [("kind", "FACE".into())]),
                floor,
                "{what}"
            );

            // twice as big in the world
            a.picked = [floor.clone(), end.clone()].concat();
            let sizes = a.sizes();
            let around = match t.sides {
                0 => std::f64::consts::TAU * t.half[0],
                4 => 4.0 * (t.half[0] + t.half[1]),
                _ => 6.0 * t.half[0],
            };
            assert_eq!([sizes.edges, sizes.faces], [t.many(), 1], "{what}");
            // a circle is followed by a line of many pieces
            assert!((sizes.length / (2.0 * around) - 1.0).abs() < 1e-3, "{what}: {sizes:?}");
            assert!(
                (sizes.area.unwrap() / (4.0 * t.area()) - 1.0).abs() < 1e-3,
                "{what}: {sizes:?}"
            );

            let same = |o: &&Tool| near(o.area(), t.area());
            let found = rule(&mut a, &floor, "parts_similar", [("by", "AREA".into())]);
            assert_eq!(found.len(), tools.iter().filter(same).count(), "{what}: areas");
            if t.sides == 0 {
                let found = rule(&mut a, &walls, "parts_similar", []);
                let same = tools.iter().filter(|o| o.sides == 0 && near(o.half[0], t.half[0]));
                assert_eq!(found.len(), same.count(), "{what}: radius");
            } else {
                let found = rule(&mut a, &upright[..1], "parts_similar", []);
                let same = tools.iter().filter(|o| near(o.tall, t.tall)).map(|o| o.sides);
                assert_eq!(found.len(), same.sum::<usize>(), "{what}: lengths");
                // half way around, along the shorter side first or last
                let points = rule(&mut a, &end, "parts_convert", [("kind", "POINT".into())]);
                assert_eq!(points.len(), t.sides);
                let far = |i: &Item| {
                    let (p, q) = (a.is(points[0]).at, a.is(*i).at);
                    (p[0] - q[0]).hypot(p[1] - q[1])
                };
                let across = *points.iter().max_by(|p, q| far(p).total_cmp(&far(q))).unwrap();
                let way = rule(&mut a, &[points[0], across], "parts_path", []);
                assert_eq!(way.len(), t.sides / 2 + 1, "{what}: the way");
                assert!(
                    way.iter().all(|p| points.contains(p)),
                    "{what}: the way stays on the floor"
                );
                let half = rule(&mut a, &end, "parts_every", []);
                assert_eq!(half.len(), t.sides / 2, "{what}: every second");
                assert_eq!(
                    rule(&mut a, &half, "parts_every", []).len(),
                    half.len(),
                    "{what}: they don't touch"
                );
            }
        }
        let up = rule(&mut a, &top, "parts_similar", [("by", "DIRECTION".into())]);
        assert_eq!(up.len(), 1 + tools.len(), "part {seed}: all that faces up");
        let all: Vec<Item> = a.all(HandleKind::Face).collect();
        assert_eq!(rule(&mut a, &top, "parts_linked", [("by", "PIECE".into())]), all);
        assert_eq!(rule(&mut a, &all, "parts_invert", []), []);
        let has = |a: &mut Among, what: &str| rule(a, &[], "parts_by_trait", [("has", what.into())]).len();
        assert_eq!(has(&mut a, "ROUND"), sum(&|t| usize::from(t.sides == 0)));
        let inner = sum(&|t| if t.cuts { t.many() + t.sides } else { t.many() });
        assert_eq!(has(&mut a, "INNER_EDGE"), inner, "part {seed}");

        // whoever is beside an edge has it beside itself, a round rim without a point too
        let all: Vec<Item> = a.all(HandleKind::Edge).collect();
        let beside: Vec<Vec<Item>> = all.iter().map(|i| rule(&mut a, &[*i], "parts_grow", [])).collect();
        for (i, near) in all.iter().zip(&beside) {
            let back = near
                .iter()
                .all(|j| beside[all.iter().position(|k| k == j).unwrap()].contains(i));
            assert!(back, "part {seed}: {i:?} and {near:?}");
        }
        let points: Vec<Item> = a.all(HandleKind::Point).collect();
        let across = |i: &Item, j: &Item| {
            let (p, q) = (a.is(*i).at, a.is(*j).at);
            (p[0] + q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2]) < 1e-3
        };
        let there = points.iter().filter(|j| points.iter().any(|i| across(i, j)));
        let there: Vec<Item> = there.copied().collect();
        let size = [("size", 0.002.into())]; // the object is twice as big in the scene
        assert_eq!(rule(&mut a, &points, "parts_mirrored", size), there, "part {seed}");
    }
}

fn solid(outline: Contour, at: [f64; 3], half: [f64; 2], tall: f64) -> Arc<Shape> {
    named("solid", outline, at, half, tall)
}

fn named(by: &str, outline: Contour, at: [f64; 3], half: [f64; 2], tall: f64) -> Arc<Shape> {
    let none = Bend::default();
    let solid = ShapeKind::Pulled(Pulled {
        off: [0.0; 3],
        at,
        degrees: [0.0; 3],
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
    });
    Shape::new(solid, &by.into())
}

/// A box scaled to four times its height answers as the box it looks like.
#[test]
fn a_scaled_object_is_judged_as_it_looks() {
    let scaled = |tall: f64, by: f64| {
        let mut a = among(&solid(Contour::Box, [0.0; 3], [0.5; 2], tall));
        a.bodies[0].place.turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, by]];
        a
    };
    for (what, mut a) in [("made", scaled(4.0, 1.0)), ("scaled", scaled(1.0, 4.0))] {
        let side = a
            .all(HandleKind::Face)
            .find(|i| a.is(*i).out[0][2].abs() < 0.1)
            .unwrap();
        let like = rule(&mut a, &[side], "parts_similar", [("by", "AREA".into())]);
        assert_eq!(like.len(), 4, "{what}: as big as a side");
        let thin = [("has", "THIN_WALL".into()), ("size", 1.2.into())];
        assert_eq!(rule(&mut a, &[], "parts_by_trait", thin).len(), 4, "{what}: thin");
    }
}

/// A plate that is mirrored over its own cut face: the long edges are two each, without a point where they meet.
#[test]
fn a_loop_goes_on_over_the_middle_of_a_mirror() {
    let half = solid(Contour::Box, [0.2, 0.0, 0.0], [0.3, 0.2], 0.1);
    let of = ShapeKind::Changed {
        of: half,
        change: Change::Mirror(0),
    };
    let mut a = among(&Shape::new(of, &"mirror".into()));
    let around = |i: &Item, a: &Among| {
        let line = &a.bodies[0].known.net.edges[i.i as usize].line;
        line.iter().all(|p| p[2] > 0.09)
    };
    let top: Vec<Item> = a.all(HandleKind::Edge).filter(|i| around(i, &a)).collect();
    assert_eq!(top.len(), 6);
    for edge in &top {
        assert_eq!(rule(&mut a, &[*edge], "parts_loop", []), top);
    }
}

/// Ends when nothing is left to do.
/// A pocket over two blocks that lie flush: its long edges are two each, and nobody sees where one ends. A loop took only some of them.
#[test]
fn a_loop_goes_on_where_blocks_lie_flush() {
    let named = |by, at, half, tall| named(by, Contour::Box, at, half, tall);
    let joined = |a, b, how| {
        let seam = Seam::SHARP;
        Shape::new(
            ShapeKind::Joined {
                a,
                b: vec![b],
                how,
                seam,
            },
            &"join".into(),
        )
    };
    let (left, right) = (
        named("left", [-0.2, 0.0, 0.0], [0.2, 0.2], 0.1),
        named("right", [0.2, 0.0, 0.0], [0.2, 0.2], 0.1),
    );
    let pocket = named("pocket", [0.05, 0.0, 0.1], [0.15, 0.1], 0.05);
    let part = joined(joined(left, right, Operation::Union), pocket, Operation::Subtract);
    let mut a = among(&part);
    let line = |i: &Item, a: &Among| a.bodies[0].known.net.edges[i.i as usize].line.clone();
    let rim: Vec<Item> = a
        .all(HandleKind::Edge)
        .filter(|i| line(i, &a).iter().all(|p| p[2] > 0.09 && p[1].abs() < 0.15))
        .collect();
    assert_eq!(rim.len(), 6);
    for edge in &rim {
        assert_eq!(rule(&mut a, &[*edge], "parts_loop", []), rim);
        // and it is drawn from corner to corner
        let known = &a.bodies[0].known;
        let drawn = known.twin.line(&known.net.edges[edge.i as usize].is, 1e-3);
        let long = (0..3)
            .map(|k| (drawn[drawn.len() - 1][k] - drawn[0][k]).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!((long - 0.2).abs().min((long - 0.3).abs()) < 2e-3, "{long}");
    }
}

fn done(desk: &Desk) {
    let began = std::time::Instant::now();
    while desk.behind() || desk.python().running().is_some() || !desk.jobs().now().is_empty() {
        assert!(began.elapsed().as_secs() < 30, "it does not end");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Has the shapes of all objects worked out, as the 3D view does.
fn shown(desk: &Desk) {
    let scene = desk.now().scene.clone();
    let nodes = scene.objects().iter().map(|(_, object)| object.node().unwrap().clone());
    let wants: Vec<_> = nodes.map(|node| orrastra_nodes::Want { node, facts: false }).collect();
    let (time, all) = (desk.time(&scene), wants.clone());
    let hand = orrastra_core::Urgency::Hand;
    desk.engine().want("view", 1, &scene, time, hand, move |_| all);
    done(desk);
    let results = desk.engine().results("view");
    assert!(wants.iter().all(|want| results.all[want].data.is_some()));
}

/// What comes back from a job doesn't take the place of what was done since, and never picks what is gone.
#[test]
fn a_late_answer_changes_nothing_newer() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    done(&desk);
    shown(&desk);
    let from = desk.now();
    desk.run("parts_all", [("kind", "FACE".into())]);
    done(&desk);
    let faces = desk.now().parts.clone();
    let side = |face: &str| {
        let is = |p: &&Anchor| format!("{:?}", p.write()).contains(&format!("{face:?}"));
        faces.iter().find(is).unwrap().clone()
    };
    // the workers are busy, so what is asked of a rule comes back after all this was asked
    let asked = |what: &dyn Fn()| {
        let held = Arc::new(std::sync::Mutex::new(()));
        let hold = held.lock().unwrap();
        for _ in 0..64 {
            let held = held.clone();
            let wait = move |_: &_| {
                drop(held.lock());
                Ok(())
            };
            desk.jobs()
                .start("", "busy", orrastra_core::Urgency::Hand, wait, |_| {});
        }
        desk.run("parts_all", [("kind", "FACE".into())]);
        what();
        while desk.behind() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!desk.jobs().now().is_empty(), "the rule still waits");
        drop(hold);
        done(&desk);
        let now = desk.now();
        let hidden = orrastra_core::hidden_parts(&now.scene).len();
        desk.run("show_parts", []);
        desk.run(
            "select_parts",
            [("parts", Value::List([].into())), ("stay", true.into())],
        );
        done(&desk);
        (now.parts.clone(), hidden)
    };
    let click = |how| desk.pick(PickParts::new(vec![side("+y")].into(), how, true, from.clone()));
    let (parts, _) = asked(&|| click("new"));
    assert_eq!(parts[..], [side("+y")], "the click came last");
    let (parts, _) = asked(&|| {
        desk.run("parts_grow", []);
        click("new");
    });
    assert_eq!(parts[..], [side("+y")], "nothing grows from a click after it");
    let (parts, hidden) = asked(&|| {
        desk.run("hide_parts", []);
        click("new");
    });
    assert_eq!(
        (parts.len(), hidden),
        (0, 6),
        "what was there first is hidden, and nothing hidden is picked"
    );
    assert_eq!(asked(&|| click("less")).0.len(), 5, "one of them all is taken out");
    desk.pick(PickParts::new(vec![side("+x")].into(), "new", true, from.clone()));
    done(&desk);
    assert_eq!(desk.now().parts.len(), 1);

    // Select > Invert takes the parts when parts are picked, and the object stays
    desk.run("select_invert", []);
    done(&desk);
    let now = desk.now();
    assert_eq!((now.parts.len(), now.picked.len()), (5, 1), "the other five sides");

    desk.run("delete", []);
    desk.pick(PickParts::new(vec![side("+x")].into(), "new", true, from.clone()));
    done(&desk);
    let now = desk.now();
    assert!(now.parts.is_empty() && now.picked.is_empty(), "the cube is gone");
}

/// The origin goes onto what is picked, with its axes along it: in the middle of a hole, although the drill sticks out, and under an
/// object that is turned, mirrored and sized unevenly.
#[test]
fn an_origin_goes_to_what_is_picked() {
    let desk = Desk::open(|| {});
    let code = r#"
app.add_cylinder()
drill = next(iter(app.get_nodes()))
app.set_node_param(node=drill, param="center", value=[0.25, 0, 0.3])
app.set_node_param(node=drill, param="radius", value=0.1)
app.set_node_param(node=drill, param="height", value=3)
app.add_cube()
app.select(objects="Cylinder,Cube")
app.cut()
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    done(&desk);
    assert_eq!(desk.now().scene.objects().len(), 1, "{:?}", desk.python().log());
    let cube = desk.now().scene.objects().iter().next().unwrap().0.clone();
    for (param, value) in [
        ("location", [1.0, 2.0, 3.0]),
        ("rotation", [20.0, 30.0, 40.0]),
        ("scale", [2.0, -1.0, 0.5]),
    ] {
        desk.run(
            "set_object_param",
            [
                ("object", Value::Text(cube.clone())),
                ("param", param.into()),
                ("value", value.into()),
            ],
        );
    }
    done(&desk);
    shown(&desk);
    let place = |frame: bool| {
        let now = desk.now();
        let mut places = orrastra_nodes::places(&now.scene, desk.time(&now.scene));
        if frame {
            places.frame(&cube)
        } else {
            places.world(&cube)
        }
        .unwrap()
    };
    let world = place(false);
    let unit = |v| orrastra_scene::unit(v).unwrap();
    let square = |v| {
        unit(orrastra_scene::way(
            &orrastra_scene::flipped(&world.back().unwrap().turn),
            v,
        ))
    };
    let mut parts: Vec<Anchor> = vec![];
    for kind in ["FACE", "EDGE", "POINT"] {
        desk.run("parts_all", [("kind", kind.into())]);
        done(&desk);
        parts.extend(desk.now().parts.iter().cloned());
    }
    // where the origin has to be in the space of the shape, and one axis of it in the world
    let of = |kind: &str, names: &[&str]| {
        let is = |p: &&Anchor| {
            let of = &p.handle.of;
            p.kind() == kind && of.len() == names.len() && names.iter().all(|n| of.iter().any(|f| *f.side == **n))
        };
        parts
            .iter()
            .find(is)
            .unwrap_or_else(|| panic!("no {kind} {names:?} in {parts:#?}"))
    };
    let z = [0.0, 0.0, 1.0];
    let cases = [
        (of("face", &["wall"]), [0.25, 0.0, 0.0], 2, unit(world.way(z))),
        (of("face", &["+x"]), [0.5, 0.0, 0.0], 2, square([1.0, 0.0, 0.0])),
        (of("edge", &["+z", "wall"]), [0.25, 0.0, 0.5], 2, unit(world.way(z))),
        (of("edge", &["+x", "+y"]), [0.5, 0.5, 0.0], 0, unit(world.way(z))),
    ];
    for (part, at, axis, way) in cases {
        let parts = Value::List([part.write()].into());
        desk.run("origin_to_picked", [("parts", parts)]);
        done(&desk);
        let stands = place(true);
        let off = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
        assert!(
            off(stands.at, world.point(at)) < 1e-6,
            "{at:?}: {:?}, {:?}",
            world.back().unwrap().point(stands.at),
            desk.notice()
        );
        let axis = stands.apart().unwrap().0.map(|row| row[axis]);
        assert!(
            off(axis, way).min(off(axis, way.map(|x| -x))) < 1e-6,
            "{at:?}: {axis:?} is not {way:?}"
        );
        assert!(place(false).same(&world, 1.0), "the shape moved");
    }
    // the middle of several, with the axes as they were
    let corners: Vec<Value> = parts
        .iter()
        .filter(|p| p.kind() == "point")
        .map(Anchor::write)
        .collect();
    assert_eq!(corners.len(), 8);
    let before = place(true);
    desk.run("origin_to_picked", [("parts", Value::List(corners.into()))]);
    done(&desk);
    let stands = place(true);
    let there = orrastra_scene::Matrix { at: world.at, ..before };
    assert!(stands.same(&there, 1.0), "{stands:?} is not {there:?}");
}

/// What a newer build wrote about parts is still there after this one hid, showed and saved others.
#[test]
fn parts_of_a_newer_build_stay_in_the_file() {
    let desk = Desk::open(|| {});
    let code = r#"
app.add_cube()
app.parts_all(kind="FACE")
app.save_selection(name="Theirs")
app.hide_parts()
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    done(&desk);
    let written = desk.now().scene.write();
    let folder = std::env::temp_dir().join(format!("orrastra newer parts {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("newer.orrastra");
    let count = |text: &str| text.matches("\"kind\": \"volume\"").count();
    let newer = written.replace("\"face\",", "\"volume\",");
    assert_eq!(count(&newer), 12, "six hidden, six in the selection:\n{newer}");
    std::fs::write(&file, newer).unwrap();
    desk.run("load_scene", [("path", file.to_string_lossy().as_ref().into())]);
    done(&desk);
    std::fs::remove_dir_all(&folder).unwrap();
    let code = r#"
app.select(objects="Cube")
app.parts_all(kind="EDGE")
app.save_selection(name="Ours")
app.hide_parts()
app.show_parts()
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    done(&desk);
    let now = desk.now().scene.write();
    assert_eq!(count(&now), 12, "{:?}", desk.python().log());
    assert!(now.contains("Ours"));
}

/// A script gets the same picks, and by hand the settings of a rule can be changed afterwards.
#[test]
fn a_rule_works_for_scripts_and_can_be_adjusted() {
    let desk = Desk::open(|| {});
    let code = r#"
app.add_cube()
app.parts_all(kind="EDGE")
print(len(app.get_parts()))
top = [p for p in app.get_parts() if any(s["face"] == "+z" for s in p["of"])]
app.select_parts(parts=top[:1])
app.parts_loop(way="FACE", side={"object": app.get_active(), "kind": "face", "of": [{"shape": top[0]["of"][0]["shape"], "face": "+z"}]})
print(len(app.get_parts()))
app.parts_similar(by="LENGTH")
print(len(app.get_parts()))
app.parts_linked(by="FLAT", angle=90)
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    done(&desk);
    let (log, _) = desk.python().log();
    let said: Vec<&str> = log
        .iter()
        .filter(|l| l.kind == LineKind::Printed)
        .map(|l| &*l.text)
        .collect();
    assert_eq!(said, ["12", "4", "12"], "{log:?}");
    assert!(desk.now().last.is_none(), "what a script did has nothing to adjust");

    // by hand, as the window asks for it: once the shapes are there
    // Of so many faces chance never takes all or none: each new cube has a name of its own, and with it other faces are taken.
    for _ in 1..5 {
        desk.run("add_cube", []);
    }
    desk.run("select_all", []);
    done(&desk);
    shown(&desk);
    let until = |what: &dyn Fn() -> bool| {
        let began = std::time::Instant::now();
        while !what() {
            assert!(began.elapsed().as_secs() < 20, "it never came: {:?}", desk.notice());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    desk.run("parts_all", [("kind", "FACE".into())]);
    until(&|| desk.now().parts.len() == 30);
    desk.run("parts_random", [("percent", 100.0.into())]);
    until(&|| desk.now().last.as_ref().is_some_and(|l| l.command.id == "parts_random"));
    let steps = desk.now().version;
    let inputs = Value::read(r#"{"percent": 50, "seed": 3}"#).unwrap();
    desk.run("adjust_last", [("inputs", inputs)]);
    until(&|| (1..30).contains(&desk.now().parts.len()));
    // it begins again at the thirty faces, not at what it left
    desk.run("adjust_last", [("inputs", Value::read(r#"{"percent": 100}"#).unwrap())]);
    until(&|| desk.now().parts.len() == 30);
    assert_eq!(desk.now().version, steps, "picking is no step to undo");
}

/// A slanted cut right through a cube, and a ball in the hollow of another one. Each loose piece becomes an object, together they fill what
/// was filled before, and what nothing flat can part stays together.
#[test]
fn loose_pieces_become_objects() {
    let desk = Desk::open(|| {});
    let code = r#"
app.add_cube(size=[1, 2, 1])
app.add_cube(size=[4, 4, 0.05], location=[0, 0, 0.5], rotation=[35, 20, 0])
app.select(objects="Cube.001,Cube")
app.cut(objects="Cube.001,Cube")
app.add_sphere(location=[6, 0, 0], size=[2, 2, 2])
app.add_sphere(location=[6, 0, 0.2], size=[1.6, 1.6, 1.6])
app.select(objects="Sphere.001,Sphere")
app.cut()
app.add_sphere(location=[6, 0, 0.6])
app.select(objects="Sphere.001,Sphere")
app.join()
app.select_all()
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    done(&desk);
    shown(&desk);
    let filled = |spot: [f64; 3]| {
        let now = desk.now();
        let mut places = orrastra_nodes::places(&now.scene, desk.time(&now.scene));
        let results = desk.engine().results("view");
        now.scene
            .objects()
            .iter()
            .filter(|(id, object)| {
                let want = orrastra_nodes::Want {
                    node: object.node().unwrap().clone(),
                    facts: false,
                };
                let data = results.all[&want].data.clone().unwrap();
                let orrastra_nodes::Data::Field(shape) = &data[0] else {
                    panic!("no solid")
                };
                let own = places.world(id).unwrap().back().unwrap().point(spot);
                orrastra_field::Gauge::new(shape).probe().value(own) < 0.0
            })
            .count()
    };
    let mut spots = vec![];
    for i in 0..14 {
        for j in 0..14 {
            for k in 0..14 {
                spots.push([
                    f64::from(i) * 0.6 - 0.59,
                    f64::from(j) * 0.17 - 1.07,
                    f64::from(k) * 0.17 - 0.03,
                ]);
            }
        }
    }
    let before: Vec<_> = spots.iter().map(|p| filled(*p)).collect();
    let many = before.iter().sum::<usize>();
    assert!(many > 50, "{many}: {:?}", desk.python().log());
    // what changed while it was looked through isn't cut by what was found before
    desk.run("separate_loose", []);
    desk.run("add_empty", []);
    done(&desk);
    let refused = |m: &orrastra_core::Notice| m.text.contains("changed meanwhile");
    assert!(desk.messages().iter().any(refused), "{:?}", desk.messages());
    desk.run("undo", []);
    desk.run("select_all", []);
    desk.run("separate_loose", []);
    done(&desk);
    let labels = |desk: &Desk| {
        let now = desk.now();
        let all = now
            .scene
            .objects()
            .iter()
            .map(|(id, _)| now.scene.label(id).to_string());
        all.collect::<Vec<_>>()
    };
    assert_eq!(labels(&desk).len(), 3, "{:?}, {:?}", labels(&desk), desk.messages());
    assert!(
        desk.messages().iter().any(|m| m.text.contains("stayed together")),
        "{:?}",
        desk.messages()
    );
    shown(&desk);
    let after: Vec<_> = spots.iter().map(|p| filled(*p)).collect();
    assert_eq!(before, after);
}
