// SPDX-License-Identifier: GPL-3.0-or-later
//! A ruler says what a formula says, and goes along with what it was put on.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_core::{
    Among, Args, Body, Desk, Edit, Known, LineKind, Reading, ReadingKind, Ruler, Standpoint, State, Tip, TipSpot,
    change, command,
};
use orrastra_field::{
    Bend, Contour, Ends, HandleKind, Lean, NetMaker, Operation, Pulled, Seam, Shape, ShapeKind, Twin,
};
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
                off: [0.3, -0.2, 0.5], // as after pulling its sides
                outline: if self.round { Contour::Circle } else { Contour::Box },
                half: self.half,
                tall: self.tall,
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

/// A ruler to the middle line of a round wall stays one when the wall gets another radius, as does a picked wall's own.
#[test]
fn a_round_wall_keeps_its_middle_when_its_radius_changes() {
    let desk = Desk::open(|| {});
    let code = r#"
app.add_cube()
app.move(by=[-1, 0, 0])
app.parts_all(kind="EDGE")
edge = next(p for p in app.get_parts() if sorted(f["face"] for f in p["of"]) == ["+x", "-z"])
app.add_cylinder()
app.scale(by=[0.5, 0.5, 0.5])
app.move(by=[2, 0, 0])
app.parts_all(kind="FACE")
wall = next(p for p in app.get_parts() if p["of"][0]["face"] == "wall")
app.add_ruler(start=edge, end=wall)
app.add_ruler(start=wall)
app.set_node_param(node=wall["of"][0]["shape"], param="radius", value=RADIUS)
"#;
    for radius in ["0.25", "0.4", "0.1", "1.5"] {
        desk.run("new_scene", []);
        done(&desk);
        let own = format!("radius {:.6}", radius.parse::<f64>().unwrap() / 2.0);
        assert_eq!(
            says(&desk, &code.replace("RADIUS", radius)),
            ["length 2.500000", &own],
            "{radius}"
        );
    }
}

/// What a newer build wrote of a ruler stays when this one changes another end of it, and a ruler this one can't read stays whole.
#[test]
fn rulers_of_a_newer_build_stay_in_the_file() {
    let face = r#"{"object": "O", "kind": "face", "of": [{"shape": "b", "face": "+x", "later": 3}], "rest": [0.5, 0, 0], "at": [0.5, 0, 0], "offset": 0.25}"#;
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{
            "nodes": {{"b": {{"type": "field_box", "size": [1, 1, 1]}}}}, "wires": [],
            "objects": {{"O": {{"node": "b", "scale": [2, 2, 2]}}, "P": {{"node": "b"}}}}}},
        "hidden_parts": [{face}],
        "rulers": {{
            "one": {{"start": {face}, "end": {{"at": [1, 0, 0], "label": "x"}}, "color": "red"}},
            "two": {{"start": {{"kind": "volume", "object": "O"}}, "later": [1, 2]}}
        }}}}"#
    );
    let mut edit = Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    });
    let mut run = |id: &str, args: Vec<(&str, Value)>| {
        let args: Args = args.into_iter().map(|(n, v)| (n.into(), v)).collect();
        change(&mut edit, id, &command(id).unwrap().ready(&args)).unwrap();
        let top = |name: &str| edit.state.scene.top(name).cloned();
        (
            top("rulers").unwrap().map().unwrap().clone(),
            top("hidden_parts").unwrap(),
        )
    };
    let is_whole = |face: &Value| {
        let face = face.map().unwrap();
        let of = face.get("of").unwrap().list().unwrap()[0].map().unwrap();
        assert_eq!(
            (of.get("later"), face.get("offset")),
            (Some(&Value::Int(3)), Some(&0.25.into()))
        );
        of.text("shape").unwrap().clone()
    };
    run("change_ruler", vec![("ruler", "one".into()), ("straight", true.into())]);
    run("select", vec![("objects", Value::List(["O".into()].into()))]);
    run("make_single_user", vec![]);
    let (now, hidden) = run("apply_scale", vec![]);
    let one = now.map("one").unwrap();
    assert_eq!(one.map("end").unwrap().text("label").map(|l| &**l), Some("x"));
    assert_eq!(one.map("start").unwrap().get("at"), Some(&[1.0, 0.0, 0.0].into()));
    assert_ne!(&*is_whole(one.get("start").unwrap()), "b", "it goes by the copy");
    is_whole(&hidden.list().unwrap()[0]);
    // an end that is given anew is a new one
    let (now, _) = run(
        "change_ruler",
        vec![("ruler", "one".into()), ("end", [0.0, 0.0, 5.0].into())],
    );
    let one = now.map("one").unwrap();
    assert_eq!(one.text("color").map(|c| &**c), Some("red"));
    let end = one.map("end").unwrap();
    assert_eq!((end.get("at"), end.get("label")), (Some(&[0.0, 0.0, 5.0].into()), None));
    let two = r#"{"start": {"kind": "volume", "object": "O"}, "later": [1, 2]}"#;
    assert_eq!(
        now.get("two").unwrap().write_short().replace(' ', ""),
        two.replace(' ', "")
    );
    // it goes with its object, and what isn't understood stays
    let (now, _) = run("delete", vec![]);
    assert_eq!((now.len(), now.get("two").is_some()), (1, true));
}

/// Has the shapes of all objects worked out, as the 3D view does.
fn show(desk: &Desk) {
    let scene = desk.now().scene.clone();
    let nodes = scene.objects().iter().filter_map(|(_, o)| o.node().cloned());
    let wants: Vec<_> = nodes.map(|node| orrastra_nodes::Want { node, facts: false }).collect();
    let (time, version) = (desk.time(&scene), desk.now().version);
    desk.engine()
        .want("view", version, &scene, time, orrastra_core::Urgency::Hand, move |_| {
            wants
        });
    done(desk);
}

/// Typing what a ruler says moves the other object, or changes the one setting that counts, and nothing beside it.
#[test]
fn a_typed_value_is_what_the_ruler_says_then() {
    let desk = Desk::open(|| {});
    says(
        &desk,
        r#"
app.add_cube()
cube = app.get_active()
app.scale(by=[2, 1, 1])
app.rotate(by=[0, 0, 30])
app.add_cylinder()
app.scale(by=[0.5, 0.5, 1])
app.move(by=[0.1, 0.1, 0.3])
app.parts_all(kind="EDGE")
rim = next(p for p in app.get_parts() if p["of"][0]["face"] == "-z")
app.parts_all(kind="FACE")
wall = next(p for p in app.get_parts() if p["of"][0]["face"] == "wall")
app.select(objects=cube)
app.parts_all(kind="FACE")
of = lambda face: next(p for p in app.get_parts() if p["of"][0]["face"] == face)
low, top, left = of("-z"), of("+z"), of("-x")
app.add_ruler(start=low, end=top)
app.add_ruler(start=rim)
app.add_ruler(start=left, end=wall)
app.select(objects=[wall["object"], cube])
app.cut()
app.add_cube()
app.move(by=[4, 1, 0])
app.parts_all(kind="POINT")
app.add_ruler(start=low, end=app.get_parts()[0])
"#,
    );
    let ids: Vec<_> = orrastra_core::rulers(&desk.now().scene)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let new = [
        "length 0.770000",
        "radius 0.200000",
        "length 0.900000",
        "length 0.600000",
    ];
    for (i, id) in ids.into_iter().enumerate() {
        show(&desk);
        let (was, before) = (says(&desk, ""), desk.now().scene.write());
        let value: f64 = new[i].split(' ').nth(1).unwrap().parse().unwrap();
        desk.run("set_ruler", [("ruler", Value::Text(id)), ("value", value.into())]);
        done(&desk);
        let now = says(&desk, "");
        assert!(
            now[i] == new[i],
            "{was:?} became {now:?}: {:?}",
            desk.notice().map(|n| n.text.clone())
        );
        // one step, and back again
        desk.run("undo", []);
        done(&desk);
        assert_eq!(desk.now().scene.write(), before);
    }
    // what only a setting with keys could do is refused, and the words say so
    let code = r#"
app.add_sphere()
app.parts_all(kind="FACE")
wall = next(p for p in app.get_parts() if p["of"][0]["face"] == "wall")
app.add_ruler(start=wall, end={"object": app.get_active(), "at": [0, 0, 0]})
for param in ["radius", "center"]:
    app.set_key(node=wall["of"][0]["shape"], param=param, frame=3)
"#;
    let was = says(&desk, code);
    show(&desk);
    let id = orrastra_core::rulers(&desk.now().scene).into_iter().last().unwrap().0;
    desk.run("set_ruler", [("ruler", Value::Text(id)), ("value", 0.7.into())]);
    done(&desk);
    let why = desk.notice().unwrap().text.to_string();
    assert!(why.contains(" has keys or an expression"), "{was:?}: {why}");
}

/// Upright around the origin, with round ends.
fn round_ends(name: &str, outline: Contour, z: f64, half: f64, tall: f64, round: f64) -> Arc<Shape> {
    let (none, ends) = (
        Bend::default(),
        Bend {
            size: round,
            ..Bend::default()
        },
    );
    let solid = Pulled {
        at: [0.0, 0.0, z],
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline,
        half: [half; 2],
        tall,
        corner: none,
        low: ends,
        high: ends,
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    };
    Shape::new(ShapeKind::Pulled(solid), &name.into())
}

/// On a ball and on the round rim of a rod: from the surface that is seen, and through the whole of it.
#[test]
fn a_ruler_starts_on_what_is_round() {
    let ball = round_ends("ball", Contour::Circle, 0.0, 0.5, 0.5, 0.5);
    let rod = round_ends("rod", Contour::Circle, 0.0, 0.5, 0.5, 0.1);
    let far: V3 = [5.0, 1.0, 0.0];
    for (shape, up) in [0.0, 0.3, 0.765, 1.05, 1.57, std::f64::consts::FRAC_PI_2]
        .into_iter()
        .map(|up| (&ball, up))
        .chain([(&rod, std::f64::consts::FRAC_PI_4)])
    {
        let twin = Twin::new(shape);
        let out: V3 = [f64::cos(up), 0.0, f64::sin(up)];
        // the middle of what is round there, and how round it is
        let (middle, r) = if Arc::ptr_eq(shape, &ball) {
            ([0.0; 3], 0.5)
        } else {
            ([0.4, 0.0, 0.4], 0.1)
        };
        let at: V3 = std::array::from_fn(|k| middle[k] + r * out[k]);
        let on = Standpoint {
            twin: Some(&twin),
            place: Matrix::NONE,
            origin: [0.0; 3],
        };
        let hit = twin.through(middle.map(|x| x * 0.9), out).unwrap();
        let tip = Tip::of(&"it".into(), &hit, TipSpot::Here, hit.at);
        let says = |ruler: Ruler| ruler.says(|t| t.stands(Some(&on))).unwrap();
        let to = says(Ruler {
            start: tip.clone(),
            end: Some(Tip::free(far)),
            corner: None,
            straight: false,
        });
        let start = to.ends[0];
        assert!(
            (long(minus(start, middle)) - r).abs() < 1e-8,
            "{up}: starts at {start:?}, not {at:?}"
        );
        assert!((to.value - long(minus(far, start))).abs() < 1e-9, "{up}: to a place");
        let thick = says(Ruler::through(&tip, &on).unwrap()).value;
        // straight through the ball, and through the rod from rim to rim
        let wanted = 2.0 * (long(middle) + r);
        assert!((thick - wanted).abs() < 1e-8, "{up}: {thick} thick, not {wanted}");
    }
}

/// Cubes that stand on each other or side by side are one thing, and a gap between them is none.
#[test]
fn a_thickness_goes_through_what_is_joined_flush() {
    let cube = |name: &str, at: V3| {
        let shape = round_ends(name, Contour::Box, at[2], 0.5, 0.5, 0.0);
        match at[0] {
            0.0 => shape,
            x => {
                let ShapeKind::Pulled(solid) = &shape.kind else {
                    unreachable!()
                };
                let mut solid = solid.clone();
                solid.at[0] = x;
                Shape::new(ShapeKind::Pulled(solid), &name.into())
            }
        }
    };
    for (at, from, wanted) in [
        ([0.0, 0.0, 1.0], [0.2, 0.3, 1.5], 2.0),
        ([0.0, 0.0, 1.0001], [0.2, 0.3, 1.5001], 1.0),
        // right on the seam, all the way down
        ([1.0, 0.0, 0.0], [0.5, 0.1, 0.5], 1.0),
    ] {
        let (a, b) = (cube("a", [0.0; 3]), vec![cube("b", at)]);
        let (how, seam) = (Operation::Union, Seam::SHARP);
        let twin = Twin::new(&Shape::new(ShapeKind::Joined { a, b, how, seam }, &"both".into()));
        let end = twin.through(from, [0.0, 0.0, -1.0]).unwrap();
        assert!(
            (from[2] - end.at[2] - wanted).abs() < 1e-9,
            "{at:?}: ends at {:?}",
            end.at
        );
    }
}

/// What changes only how a scene is written down leaves every ruler as it is, also when a linked copy keeps the old shape.
#[test]
fn a_ruler_stays_when_only_the_shape_is_written_another_way() {
    let desk = Desk::open(|| {});
    let code = r#"
def of(face, kind="FACE"):
    app.parts_all(kind=kind)
    return next(p for p in app.get_parts() if any(o["face"] == face for o in p["of"]))
def says():
    return [(r.get("why"), r.get("value")) + tuple(r.get("from", ())) + tuple(r.get("to", ())) for r in app.get_rulers()]
def stays(what, do):
    was = says()
    do()
    now = says()
    same = len(was) == len(now) and all(
        a == b if isinstance(a, (str, type(None))) else abs(a - b) < 1e-6 for x, y in zip(was, now) for a, b in zip(x, y))
    assert was and same, (what, was, now)

app.add_cube(); cube = app.get_active()
app.add_cylinder(); app.scale(by=[.5, .5, 1]); app.move(by=[.1, .1, .7]); rod = app.get_active()
app.duplicate_linked(); app.move(by=[4, 0, 0]); copy = app.get_active()
app.select(objects=[copy]); app.add_ruler(start=of("-z"), end=of("+z"))
app.select(objects=[rod]); app.add_ruler(start=of("-z", "EDGE"))
stays("single user", lambda: (app.select(objects=[copy]), app.make_single_user()))
app.select(objects=[rod]); app.duplicate_linked(); app.move(by=[0, 4, 0])
stays("cut", lambda: (app.select(objects=[rod, cube]), app.cut()))

app.add_cube(); a = app.get_active()
app.move(by=[1, 2, 3]); app.rotate(by=[0, 0, 90]); app.scale(by=[2, 3, 1.5])
side = dict(of("+x"))
side["rest"] = [side["rest"][0], .2, -.1]
app.add_ruler(start=side, end={"object": a, "at": [.5, .5, .5]}, straight=True)
for name in ["apply_scale", "apply_rotation", "apply_location", "origin_to_cursor"]:
    stays(name, lambda: (app.select(objects=[a]), getattr(app, name)()))
app.add_sphere(); ball = app.get_active()
app.move(by=[7, 0, 1]); app.rotate(by=[20, 0, 30]); app.scale(by=[1.5, 1.5, 1.5])
app.add_ruler(start=of("wall"))
for name in ["apply_scale", "apply_rotation"]:
    stays("ball " + name, lambda: (app.select(objects=[ball]), getattr(app, name)()))
print("all of them")
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    done(&desk);
    let log: Vec<_> = desk.python().log().0.iter().map(|l| l.text.to_string()).collect();
    assert!(log.iter().any(|l| l == "all of them"), "{log:#?}");
}
