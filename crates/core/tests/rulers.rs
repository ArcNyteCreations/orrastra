// SPDX-License-Identifier: GPL-3.0-or-later
//! A ruler says what a formula says, and goes along with what it was put on.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_core::{
    Among, Args, Body, Desk, Edit, Known, LineKind, Reading, ReadingKind, Ruler, Standpoint, State, Tip, TipSpot,
    change, command,
};
use orrastra_field::{Bend, Contour, Ends, HandleKind, NetMaker, Pulled, Shape, ShapeKind, Twin};
use orrastra_scene::{Matrix, Scene, V3, Value, minus};

struct Dice(u64);

impl Dice {
    /// Between two numbers.
    fn of(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + (high - low) * (self.0 >> 33) as f64 / (1u64 << 31) as f64
    }
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn long(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn angle(a: V3, b: V3) -> f64 {
    long(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

/// A part of a box or a cylinder, taken as if it had no end, worked out from the corners in the world alone.
#[derive(Clone, Copy, Debug)]
enum True {
    Point(V3),
    /// Two places on it. The first one is nearer to what it is measured with, when it meets that.
    Line(V3, V3),
    /// A place on it, and out of it.
    Plane(V3, V3),
}

/// What lies between them: meters, or degrees.
fn formula(a: True, b: True) -> (ReadingKind, f64) {
    use ReadingKind::{Angle, Length};
    use True::{Line, Plane, Point};
    let small = 1e-6;
    match (a, b) {
        (Point(p), Point(q)) => (Length, long(minus(p, q))),
        (Point(p), Line(a, b)) => (Length, long(cross(minus(p, a), minus(b, a))) / long(minus(b, a))),
        (Point(p), Plane(q, n)) => (Length, dot(minus(p, q), n).abs() / long(n)),
        (Line(a, b), Plane(q, n)) => {
            let turn = 90.0 - angle(minus(b, a), n);
            if turn.abs() < small {
                formula(Point(a), Plane(q, n))
            } else {
                (Angle, turn.abs())
            }
        }
        (Plane(p, n), Plane(q, m)) => {
            let turn = 180.0 - angle(n, m);
            let level = turn < small || turn > 180.0 - small;
            if level {
                formula(Point(p), Plane(q, m))
            } else {
                (Angle, turn)
            }
        }
        (Line(a, b), Line(c, d)) => {
            let out = cross(minus(b, a), minus(d, c));
            let way = long(out) / long(minus(b, a)) / long(minus(d, c));
            if way < small {
                return formula(Point(a), Line(c, d));
            }
            let far = dot(minus(c, a), out).abs() / long(out);
            if far > small * long(minus(b, a)) {
                return (Length, far);
            }
            // two edges of one box that meet: both ways go from the corner they share
            let both = [(a, b, c), (a, b, d), (b, a, c), (b, a, d)];
            let (at, to, _) = *both.iter().find(|(p, _, q)| long(minus(*p, *q)) < 1e-9).unwrap();
            let other = if long(minus(at, c)) < 1e-9 { d } else { c };
            (Angle, angle(minus(to, at), minus(other, at)))
        }
        _ => formula(b, a),
    }
}

/// A box or a cylinder around its own origin, turned.
struct Block {
    half: [f64; 2],
    tall: f64,
    turn: f64,
    round: bool,
    place: Matrix,
}

impl Block {
    fn chance(dice: &mut Dice, round: bool) -> Block {
        let mut turn = |low, high| dice.of(low, high);
        let (a, b, c) = (turn(-3.0, 3.0), turn(-3.0, 3.0), turn(-3.0, 3.0));
        let ((sa, ca), (sb, cb), (sc, cc)) = (a.sin_cos(), b.sin_cos(), c.sin_cos());
        let even = turn(0.3, 4.0);
        let size = if round {
            [even; 3]
        } else {
            [turn(0.3, 4.0), turn(0.3, 4.0), even]
        };
        let axes = [
            [cb * cc, cb * sc, -sb],
            [sa * sb * cc - ca * sc, sa * sb * sc + ca * cc, sa * cb],
            [ca * sb * cc + sa * sc, ca * sb * sc - sa * cc, ca * cb],
        ];
        let turned = orrastra_scene::flipped(&std::array::from_fn(|i| axes[i].map(|x| x * size[i])));
        let r = turn(0.02, 0.5);
        Block {
            half: [r, if round { r } else { turn(0.02, 0.5) }],
            tall: turn(0.02, 1.0),
            turn: turn(-180.0, 180.0),
            round,
            place: Matrix {
                turn: turned,
                at: [turn(-3.0, 3.0), turn(-3.0, 3.0), turn(-3.0, 3.0)],
            },
        }
    }

    fn body(&self, name: &str) -> Body {
        let none = Bend::default();
        let shape = Shape::new(
            ShapeKind::Pulled(Pulled {
                at: [0.0; 3],
                degrees: [0.0, 0.0, self.turn],
                outline: if self.round { Contour::Circle } else { Contour::Box },
                half: self.half,
                tall: self.tall,
                corner: none,
                low: none,
                high: none,
                turn: 0.0,
                ends: Ends::Edged,
                wall: 0.0,
                names: vec![],
                points: vec![],
            }),
            &name.into(),
        );
        let twin = Arc::new(Twin::new(&shape));
        let maker = NetMaker::new(&twin);
        let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
        Body {
            object: name.into(),
            label: name.into(),
            known: Arc::new(Known::new(twin, net)),
            place: self.place,
            sorts: HashMap::new(),
        }
    }

    /// A place by how far it is to each side, from -1 to 1, in the space of the object.
    fn own(&self, [x, y, z]: V3) -> V3 {
        let (s, c) = self.turn.to_radians().sin_cos();
        let (x, y) = (x * self.half[0], y * self.half[1]);
        [c * x - s * y, s * x + c * y, z * self.tall]
    }

    /// The part of it that lies at a place of the object.
    fn is(&self, kind: HandleKind, at: V3) -> True {
        let world = |p: V3| self.place.point(self.own(p));
        let (s, c) = self.turn.to_radians().sin_cos();
        let by = [
            (c * at[0] + s * at[1]) / self.half[0],
            (c * at[1] - s * at[0]) / self.half[1],
            at[2] / self.tall,
        ];
        let on: Vec<usize> = (0..3).filter(|i| by[*i].abs() > 1.0 - 1e-6).collect();
        let level = by.map(|x| if x.abs() > 1.0 - 1e-6 { x.signum() } else { 0.0 });
        let to = |i: usize, far: f64| {
            let mut p = level;
            p[i] = far;
            world(p)
        };
        match kind {
            HandleKind::Point => True::Point(world(level)),
            _ if self.round && !on.contains(&2) => True::Line(world([0.0, 0.0, -1.0]), world([0.0, 0.0, 1.0])),
            HandleKind::Edge => {
                let i = (0..3).find(|i| !on.contains(i)).unwrap();
                True::Line(to(i, -1.0), to(i, 1.0))
            }
            HandleKind::Face => {
                let i = if self.round { 2 } else { on[0] };
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                let mut level = [0.0; 3];
                level[i] = by[i].signum();
                let at = world(level);
                let [u, v] = [j, k].map(|j| {
                    let mut p = level;
                    p[j] = 1.0;
                    minus(world(p), at)
                });
                let out = cross(u, v);
                let away = dot(out, minus(at, world([0.0; 3]))).signum();
                True::Plane(at, out.map(|x| x * away))
            }
        }
    }
}

/// Every pair of points, edges and faces of two blocks, on one of them and across: boxes sized unevenly, and cylinders.
#[test]
fn what_a_ruler_says_agrees_with_a_formula() {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for seed in 0..6 {
        let mut dice = Dice(seed * 977 + 5);
        let blocks = [Block::chance(&mut dice, false), Block::chance(&mut dice, seed % 2 == 0)];
        let among = Among::new(vec![blocks[0].body("A"), blocks[1].body("B")], &[], &[]);
        let on = |tip: &Tip| {
            let i = usize::from(tip.object.as_deref() == Some("B"));
            Some(Standpoint {
                twin: Some(&among.bodies[i].known.twin),
                place: blocks[i].place,
                origin: blocks[i].place.at,
            })
        };
        let says = |start: &Tip, end: Option<&Tip>| -> Reading {
            let ruler = Ruler {
                start: start.clone(),
                end: end.cloned(),
                corner: None,
                straight: false,
            };
            // as it comes back from a file
            let ruler = Ruler::read(ruler.write(Default::default()).map().unwrap()).unwrap();
            ruler.says(|tip| tip.stands(on(tip).as_ref())).unwrap()
        };
        let size = blocks
            .iter()
            .map(|b| long(minus(b.place.point(b.own([1.0; 3])), b.place.at)));
        let size = size.fold(long(minus(blocks[0].place.at, blocks[1].place.at)), f64::max);
        let kinds = [HandleKind::Point, HandleKind::Edge, HandleKind::Face];
        let mut all = vec![];
        for item in kinds.iter().flat_map(|kind| among.all(*kind)) {
            let (block, part) = (&blocks[item.body], among.is(item));
            let name = &among.bodies[item.body].object;
            let tip = Tip::of(name, part, TipSpot::Here, part.at);
            if block.round && part.handle.kind == HandleKind::Edge {
                let own = says(&tip, None);
                let r = block.half[0] * long(minus(block.place.point([1.0, 0.0, 0.0]), block.place.at));
                assert_eq!(own.kind, ReadingKind::Radius);
                assert!((own.value - r).abs() < 1e-9 * size, "{} is {r}", own.value);
                let center = Tip::of(name, part, TipSpot::Center, part.at);
                let at = center.stands(on(&center).as_ref()).unwrap().at;
                let z = if part.at[2] > 0.0 { 1.0 } else { -1.0 };
                assert!(long(minus(at, block.place.point(block.own([0.0, 0.0, z])))) < 1e-9 * size);
                continue;
            }
            let is = block.is(part.handle.kind, part.at);
            if let (HandleKind::Edge, True::Line(a, b)) = (part.handle.kind, is) {
                let own = says(&tip, None).value;
                assert!((own - long(minus(a, b))).abs() < 1e-9 * size, "an edge is {own} long");
            }
            all.push((tip, is));
        }
        for (i, (start, a)) in all.iter().enumerate() {
            for (end, b) in &all[i + 1..] {
                let (kind, value) = formula(*a, *b);
                // what lies on the other one is measured from place to place
                if kind == ReadingKind::Length && value < 1e-7 * size {
                    continue;
                }
                let said = says(start, Some(end));
                let off = match kind {
                    ReadingKind::Angle => (said.value - value).abs().to_radians(),
                    _ => (said.value - value).abs() / size,
                };
                let what = format!("seed {seed}: {said:?} for {value}\n{a:?}\n{b:?}");
                assert!(said.kind == kind && off < 1e-9, "{what}");
                if kind == ReadingKind::Length {
                    let ends = long(minus(said.ends[1], said.ends[0]));
                    assert!(
                        (ends - value).abs() < 1e-9 * size,
                        "it is drawn as long as it says. {what}"
                    );
                }
                let name = |t: &True| format!("{t:?}").split('(').next().unwrap().to_owned();
                *seen.entry(format!("{} {} {kind:?}", name(a), name(b))).or_default() += 1;
            }
        }
    }
    assert_eq!(seen.len(), 10, "every sort of pair was there: {seen:?}");
}

fn done(desk: &Desk) {
    let began = std::time::Instant::now();
    while desk.behind() || desk.python().running().is_some() || !desk.jobs().now().is_empty() {
        assert!(began.elapsed().as_secs() < 30, "it does not end");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Runs a script, and says what each ruler says after it.
fn says(desk: &Desk, code: &str) -> Vec<String> {
    let old = desk.python().log().0.len();
    let code = format!(
        r#"
{code}
for r in app.get_rulers():
    print(r.get("why") or f"{{r['kind']}} {{r['value']:.6f}}" + (" covered" if r.get("covered") else ""))
"#
    );
    desk.run("run_script", [("code", code.as_str().into()), ("name", "Test".into())]);
    done(desk);
    let (log, _) = desk.python().log();
    let said = log[old..].iter().filter(|l| l.kind == LineKind::Printed);
    let said: Vec<String> = said.map(|l| l.text.to_string()).collect();
    assert!(!said.is_empty(), "{:?}", &log[old..]);
    said
}

#[test]
fn a_ruler_goes_along_with_what_it_is_on() {
    let desk = Desk::open(|| {});
    let go = |what: &str, code: &str, is: &[&str]| assert_eq!(says(&desk, code), is, "{what}");
    go(
        "new",
        r#"
app.add_cube()
app.parts_all(kind="FACE")
of = lambda face: next(p for p in app.get_parts() if p["of"][0]["face"] == face)
app.add_ruler(start=of("-z"), end=of("+z"))
app.add_ruler(start=of("+z"), end=[0, 0, 7])
"#,
        &["length 1.000000", "length 6.000000"],
    );
    go(
        "moved",
        "app.move(by=[0, 0, 1])",
        &["length 1.000000", "length 5.000000"],
    );
    go(
        "sized",
        "app.scale(by=[2, 1, 3])",
        &["length 3.000000", "length 4.000000"],
    );
    let all = ["length 3.000000", "length 4.000000", "radius 0.125000"];
    go(
        "cut",
        r#"
cube = app.get_active()
app.add_cylinder()
app.scale(by=[0.5, 0.5, 1])
app.move(by=[0.1, 0.1, 2.2])
app.parts_all(kind="EDGE")
app.add_ruler(start=next(p for p in app.get_parts() if p["of"][0]["face"] == "-z"))
app.select(objects=[app.get_active(), cube])
app.cut()
"#,
        &all,
    );
    go(
        "asset",
        r#"
app.select_nodes(nodes=[n for n in app.get_nodes()])
app.group_nodes()
app.create_asset(name="Part")
"#,
        &all,
    );
    let within = |scene: &str| {
        let rulers = &scene[scene.find("\"rulers\"").unwrap()..];
        rulers.lines().any(|l| l.contains("\"shape\"") && l.contains('/'))
    };
    assert!(within(&desk.now().scene.write()), "the parts are inside an asset now");
    go("opened", "app.edit_asset()", &all);
    assert!(!within(&desk.now().scene.write()));
    go("deleted", "app.delete()\nprint('none')", &["none"]);
    desk.run("undo", []);
    done(&desk);
    go("back", "", &all);
}

/// What a newer build wrote of a ruler stays when this one changes another end of it, and a ruler this one can't read stays whole.
#[test]
fn rulers_of_a_newer_build_stay_in_the_file() {
    let rulers = r#"{
        "one": {"start": {"at": [0, 0, 0]}, "end": {"at": [1, 0, 0]}, "color": "red"},
        "two": {"start": {"kind": "volume", "object": "O"}, "later": [1, 2]}
    }"#;
    let text = format!(r#"{{"format": "orrun", "version": 69, "graph": {{}}, "rulers": {rulers}}}"#);
    let mut edit = Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    });
    let was = edit.state.scene.top("rulers").unwrap().map().unwrap().clone();
    assert_eq!(orrastra_core::rulers(&edit.state.scene).len(), 1);
    let args = [("ruler", "one".into()), ("end", [0.0, 0.0, 5.0].into())];
    let args: Args = args.into_iter().map(|(n, v): (&str, Value)| (n.into(), v)).collect();
    change(
        &mut edit,
        "change_ruler",
        &command("change_ruler").unwrap().ready(&args),
    )
    .unwrap();
    let now = edit.state.scene.top("rulers").unwrap().map().unwrap().clone();
    assert_eq!(now.get("two"), was.get("two"));
    let (one, end) = (now.map("one").unwrap(), [0.0, 0.0, 5.0].into());
    assert_eq!(one.text("color").map(|c| &**c), Some("red"));
    assert_eq!(one.map("end").unwrap().get("at"), Some(&end));
}
