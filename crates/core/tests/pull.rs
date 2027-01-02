// SPDX-License-Identifier: GPL-3.0-or-later
//! Pushing and pulling: what is held goes where the hand goes, all other sides stay, and it is still the same step.

use std::sync::Arc;

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_field::{Eye, Gauge, HandleKind, Kinds, Reached, Shape, Standing, Twin};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Anchor, Data, stands_now};
use orrastra_scene::{Map, Matrix, Name, Rotation, Scene, V3, Value, back, flipped, minus, unit, way};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

fn go<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, Value); N]) {
    let args = command(id).unwrap().ready(&args(all));
    change(edit, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
}

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// One object, with the step that is shown.
struct Bench {
    works: Works,
    edit: Edit,
    object: Name,
}

impl Bench {
    /// A shape of this kind on an object that is moved, turned and sized.
    fn new(kind: &str, settings: &str, scale: V3) -> Bench {
        let mut edit = Edit::new(State::default());
        go(&mut edit, "add_object", [("type", kind.into())]);
        let object = edit.state.active.clone().unwrap();
        let bench = &mut Bench {
            works: Works::new(2, 1 << 30, &[]),
            edit,
            object,
        };
        for (param, value) in [
            ("location", [0.7, -0.2, 0.4]),
            ("rotation", [20.0, -35.0, 50.0]),
            ("scale", scale),
        ] {
            bench.sets_object(param, value.into());
        }
        bench.sets(settings);
        Bench {
            works: Works::new(2, 1 << 30, &[]),
            edit: Edit::new(bench.edit.state.clone()),
            object: bench.object.clone(),
        }
    }

    fn sets_object(&mut self, param: &str, value: Value) {
        let object = Value::Text(self.object.clone());
        go(
            &mut self.edit,
            "set_object_param",
            [("object", object), ("param", param.into()), ("value", value)],
        );
    }

    fn step(&self) -> Name {
        self.edit.object(&self.object).unwrap().node().unwrap().clone()
    }

    fn sets(&mut self, settings: &str) {
        let node = Value::Text(self.step());
        for (param, value) in Value::read(settings).unwrap().map().unwrap().iter() {
            let given = [
                ("node", node.clone()),
                ("param", Value::Text(param.clone())),
                ("value", value.clone()),
            ];
            go(&mut self.edit, "set_node_param", given);
        }
    }

    fn setting(&self, name: &str) -> Value {
        let step = self.edit.node(&self.step()).unwrap();
        step.setting(name).cloned().unwrap_or(Value::Null)
    }

    fn shape(&self) -> Arc<Shape> {
        let step = self.step();
        let results = self.works.ask(&self.edit.state.scene, vec![want(&step)], Urgency::View);
        let outcome = &results.all[&want(&step)];
        assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
        match &outcome.data.as_ref().unwrap()[0] {
            Data::Field(shape) => shape.clone(),
            _ => panic!("no shape"),
        }
    }

    fn place(&self) -> Matrix {
        self.edit.world(&self.object)
    }

    fn pull(&mut self, parts: &[&Reached], more: (&str, Value)) -> anyhow::Result<()> {
        self.pull_with(parts, vec![more])
    }

    fn pull_with(&mut self, parts: &[&Reached], more: Vec<(&str, Value)>) -> anyhow::Result<()> {
        let anchors = parts.iter().map(|r| {
            Anchor {
                object: Some(self.object.clone()),
                handle: r.handle.clone(),
                on: r.on,
                rest: r.rest,
                at: r.at,
                axes: Some(r.axes),
                out: (r.out.len() == 1).then(|| r.out[0]),
            }
            .write()
        });
        let parts = ("parts", Value::List(anchors.collect()));
        let all = more.into_iter().chain([parts]).map(|(n, v)| (n.into(), v)).collect();
        change(&mut self.edit, "pull", &command("pull").unwrap().ready(&all))
    }
}

/// All that a hand can take hold of, seen from all around.
fn handles(shape: &Arc<Shape>, fine: i32) -> Vec<Reached> {
    let twin = Twin::new(shape);
    let [low, high] = twin.gauge().size();
    let middle: V3 = std::array::from_fn(|i| 0.5 * (low[i] + high[i]));
    let size = dot(minus(high, low), minus(high, low)).sqrt();
    let mut all: Vec<Reached> = vec![];
    for i in 0..26 {
        // to the sides, edges and corners of a cube, a little beside
        let k = if i < 13 { i } else { i + 1 };
        let to = [k % 3, k / 3 % 3, k / 9].map(|x| f64::from(x) - 1.0);
        let ahead = unit([to[0] + 0.03, to[1] + 0.05, to[2] + 0.02]).unwrap();
        let beside = if ahead[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let cross =
            |a: V3, b: V3| std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3]);
        let right = unit(cross(ahead, beside)).unwrap();
        let per = 100.0 / size;
        let eye = Eye {
            from: std::array::from_fn(|i| middle[i] - 2.0 * size * ahead[i]),
            ahead,
            right: right.map(|x| x * per),
            up: cross(right, ahead).map(|x| x * per),
            flat: true,
        };
        for x in -fine..=fine {
            for y in -fine..=fine {
                for one in twin.under(
                    &eye,
                    [x, y].map(|x| 50.0 * f64::from(x) / f64::from(fine)),
                    7.0,
                    Kinds::ALL,
                ) {
                    if !all.iter().any(|a| a.handle == one.handle) {
                        all.push(one);
                    }
                }
            }
        }
    }
    all
}

/// Where the place of a part is now, along the way its side faces.
fn now(twin: &Twin, r: &Reached) -> Option<Reached> {
    match twin.stands(&r.handle, r.on, r.rest) {
        Standing::Here(r) => Some(*r),
        _ => None,
    }
}

/// Where it is now, also when something else is there.
fn went_to(bench: &Bench, r: &Reached) -> V3 {
    match Twin::new(&bench.shape()).stands(&r.handle, r.on, r.rest) {
        Standing::Here(now) => now.at,
        Standing::Covered(at) => at,
        other => panic!("{:?} is {other:?}", r.handle),
    }
}

const DRAWN: &str = r#"[[-0.5, -0.4, "a"], [0.6, -0.4, "b"], [0.6, 0.1, "c"], [0.1, 0.5, "d"], [-0.5, 0.5, "e"]]"#;

/// Every face of every solid goes as far as it was told to, along the way it faces in the scene, and no other flat face goes at all.
#[test]
fn a_pulled_face_goes_alone_and_as_far_as_told() {
    let drawn = format!(
        r#"{{"shape": "lasso", "size": [1, 1, 0.4], "points": {}}}"#,
        Value::from(DRAWN).write_short()
    );
    let uneven = [1.5, 0.6, 2.0];
    for (kind, settings, scale, least) in [
        (
            "field_box",
            r#"{"size": [1, 0.7, 0.4], "center": [0.1, 0, 0.2], "rotation": [0, 30, 10]}"#,
            uneven,
            6,
        ),
        (
            "field_cylinder",
            r#"{"radius": 0.4, "height": 0.7, "center": [0.1, 0, 0.2]}"#,
            [2.0; 3],
            3,
        ),
        (
            "field_cone",
            r#"{"bottom_radius": 0.5, "top_radius": 0.2, "height": 0.7}"#,
            [2.0; 3],
            3,
        ),
        ("field_sphere", r#"{"radius": 0.4}"#, [-1.5, 1.5, 1.5], 1),
        (
            "field_torus",
            r#"{"major_radius": 0.5, "minor_radius": 0.1}"#,
            [1.0; 3],
            1,
        ),
        ("field_outline", drawn.as_str(), uneven, 7),
    ] {
        let start = Bench::new(kind, settings, scale);
        let shape = start.shape();
        let all = handles(&shape, 5);
        let faces: Vec<&Reached> = all.iter().filter(|r| r.handle.kind == HandleKind::Face).collect();
        assert!(faces.len() >= least, "{kind}: only {} faces", faces.len());
        let place = start.place();
        let square = flipped(&back(&place.turn).unwrap());
        for held in &faces {
            let mut bench = Bench {
                works: Works::new(2, 1 << 30, &[]),
                edit: Edit::new(start.edit.state.clone()),
                object: start.object.clone(),
            };
            bench.pull(&[held], ("distance", 0.05.into())).unwrap();
            let twin = Twin::new(&bench.shape());
            let went = |r: &Reached| {
                let out = unit(way(&square, r.out[0])).unwrap();
                // past the end of a side that got shorter it still says where that goes on
                let at = match twin.stands(&r.handle, r.on, r.rest) {
                    Standing::Here(now) => now.at,
                    Standing::Covered(at) => at,
                    _ => return None,
                };
                Some(dot(place.way(minus(at, r.at)), out))
            };
            let far = match kind {
                // how deep the place lies now under the round skin
                "field_sphere" | "field_torus" => {
                    let out = way(&square, held.out[0]);
                    -twin.gauge().probe().value(held.at) / dot(out, out).sqrt()
                }
                _ => went(held).unwrap_or_else(|| panic!("{kind}: {:?} is gone", held.handle)),
            };
            assert!((far - 0.05).abs() < 1e-6, "{kind}: {:?} went {far}", held.handle);
            for other in faces
                .iter()
                .filter(|o| o.handle != held.handle && kind != "field_sphere")
            {
                let far = went(other);
                assert!(
                    far.is_none_or(|far| far.abs() < 1e-6),
                    "{kind}: {:?} took {:?} along by {far:?}",
                    held.handle,
                    other.handle
                );
            }
        }
    }
}

/// The ends of a capsule are half balls: one goes out with the length, and the other stays. Its wall is its radius.
#[test]
fn a_capsule_goes_by_its_length_or_its_radius() {
    let start = Bench::new("field_capsule", r#"{"radius": 0.2, "length": 0.6}"#, [2.0; 3]);
    let all = handles(&start.shape(), 5);
    for (side, want) in [("+z", [0.2, 0.625, 0.0125]), ("wall", [0.225, 0.6, 0.0])] {
        let is = |r: &&Reached| r.handle.kind == HandleKind::Face && r.handle.of[0].side.as_str() == side;
        let mut bench = Bench {
            works: Works::new(2, 1 << 30, &[]),
            edit: Edit::new(start.edit.state.clone()),
            object: start.object.clone(),
        };
        bench
            .pull(&[all.iter().find(is).unwrap()], ("distance", 0.05.into()))
            .unwrap();
        let off = bench.setting("off").numbers::<3>().unwrap_or_default()[2];
        let is = ["radius", "length"].map(|n| bench.setting(n).number().unwrap());
        let is = [is[0], is[1], off];
        assert!((0..3).all(|i| (is[i] - want[i]).abs() < 1e-9), "{side}: {is:?}");
    }
}

/// A corner lands where the hand is; the corner across it, and the solid's own axes, stay.
#[test]
fn a_corner_goes_with_the_hand_and_the_far_one_stays() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.5, 0.6, 2.0]);
    let all = handles(&bench.shape(), 5);
    let corners: Vec<&Reached> = all.iter().filter(|r| r.handle.kind == HandleKind::Point).collect();
    assert_eq!(corners.len(), 8);
    let held = corners[0];
    let across = *corners
        .iter()
        .max_by(|a, b| {
            let far = |r: &Reached| dot(minus(r.at, held.at), minus(r.at, held.at));
            far(a).total_cmp(&far(b))
        })
        .unwrap();
    let by = [0.03, -0.05, 0.02];
    bench.pull(&[held], ("by", by.into())).unwrap();
    let (twin, place) = (Twin::new(&bench.shape()), bench.place());
    let moved = place.way(minus(now(&twin, held).unwrap().at, held.at));
    assert!((0..3).all(|i| (moved[i] - by[i]).abs() < 1e-6), "{moved:?}");
    let stays = minus(now(&twin, across).unwrap().at, across.at);
    assert!(dot(stays, stays) < 1e-12, "{stays:?}");
    assert!(bench.setting("center").numbers::<3>().is_none_or(|c| c == [0.0; 3]));

    // two corners at one side take it along once
    let side = corners
        .iter()
        .filter(|r| r.out.iter().any(|o| dot(*o, [1.0, 0.0, 0.0]) > 0.9));
    let side: Vec<Reached> = side.filter_map(|r| now(&twin, r)).collect();
    let was = bench.setting("size").numbers::<3>().unwrap();
    let along = way(&place.turn, [0.1, 0.0, 0.0]);
    bench
        .pull(&side.iter().collect::<Vec<_>>(), ("by", along.into()))
        .unwrap();
    let size = bench.setting("size").numbers::<3>().unwrap();
    assert!(
        (size[0] - was[0] - 0.1).abs() < 1e-6 && size[1..] == was[1..],
        "{size:?}"
    );
}

/// What was cut into a side rides on it and keeps its size, its own walls and floor go alone, and a bevel stays as wide as it was.
#[test]
fn what_hangs_on_a_side_rides_along() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.0; 3]);
    let top = |all: &[Reached], by: &str| {
        let is = |r: &&Reached| {
            r.handle.kind == HandleKind::Face && *r.handle.of[0].by == *by && r.handle.of[0].side.as_str() == "+z"
        };
        all.iter().find(is).cloned().unwrap()
    };
    let plate = bench.step();
    let on = top(&handles(&bench.shape(), 5), &plate);
    let anchor = Anchor {
        object: Some(bench.object.clone()),
        handle: on.handle.clone(),
        on: 0,
        rest: [0.2, 0.1, 0.2],
        at: [0.2, 0.1, 0.2],
        axes: Some(on.axes),
        out: None,
    };
    let place = bench.place();
    let degrees = orrastra_scene::Rotation::of(&place.turn);
    go(
        &mut bench.edit,
        "draw_cut",
        [
            ("objects", Value::List([Value::Text(bench.object.clone())].into())),
            ("location", place.point(anchor.at).into()),
            ("rotation", degrees.into()),
            ("on", Value::List([anchor.write()].into())),
            ("size", [0.2, 0.1].into()),
            ("depth", 0.05.into()),
            ("bevel", 0.004.into()),
            ("bevel_style", "round".into()),
        ],
    );
    let cut = bench.step();
    let all = handles(&bench.shape(), 12);
    let top = top(&all, &plate);
    let of_cut: Vec<&Reached> = all
        .iter()
        .filter(|r| r.handle.kind == HandleKind::Face && *r.handle.of[0].by == *cut)
        .collect();
    let floors = of_cut.iter().filter(|r| r.handle.of[0].side.as_str() == "-z");
    assert_eq!((of_cut.len(), floors.count()), (5, 1));

    bench.pull(&[&top], ("distance", 0.1.into())).unwrap();
    let twin = Twin::new(&bench.shape());
    for r in &of_cut {
        let went = minus(now(&twin, r).unwrap().at, r.at);
        assert!(
            (went[2] - 0.1).abs() < 1e-6 && dot(went, went) < 0.01 + 1e-6,
            "{:?}: {went:?}",
            r.handle
        );
    }
    for (name, value) in [
        ("depth", 0.05.into()),
        ("size", [0.2, 0.1].into()),
        ("bevel", Value::from(0.004)),
    ] {
        assert_eq!(bench.setting(name), value);
    }

    // out of the shape is into the pocket: it gets smaller, and the far wall stays
    let wall = |side: &str| of_cut.iter().find(|r| r.handle.of[0].side.as_str() == side).unwrap();
    let (held, across) = (now(&twin, wall("+x")).unwrap(), now(&twin, wall("-x")).unwrap());
    bench.pull(&[&held], ("distance", 0.03.into())).unwrap();
    let size = bench.setting("size").numbers::<2>().unwrap();
    assert!(
        (size[0] - 0.17).abs() < 1e-6 && (size[1] - 0.1).abs() < 1e-9,
        "{size:?}"
    );
    let twin = Twin::new(&bench.shape());
    assert!((now(&twin, &held).unwrap().at[0] - held.at[0] + 0.03).abs() < 1e-6);
    assert!((now(&twin, &across).unwrap().at[0] - across.at[0]).abs() < 1e-6);
    // the floor as deep as it is pushed, and never so far up that it is gone
    let floor = now(&twin, wall("-z")).unwrap();
    bench.pull(&[&floor], ("distance", (-0.02).into())).unwrap();
    assert!((bench.setting("depth").number().unwrap() - 0.07).abs() < 1e-6);
    bench.pull(&[&floor], ("distance", 1.0.into())).unwrap();
    let depth = bench.setting("depth").number().unwrap();
    assert!(depth > 0.0 && depth < 1e-3, "{depth}");

    // walls of every kind of outline go out of the shape, also turned ones
    let points = Value::from(r#"[[-0.1, -0.05, "a"], [0.1, -0.05, "b"], [0.02, 0.08, "c"]]"#).write_short();
    let drawn = format!(r#"{{"shape": "drawn", "points": {points}}}"#);
    for (settings, walls) in [
        (
            r#"{"depth": 0.05, "bevel": 0, "turn": 20, "shape": "ngon", "sides": 5}"#,
            5,
        ),
        (r#"{"shape": "circle"}"#, 1),
        (r#"{"shape": "box", "corner": 0.001}"#, 4),
        (r#"{"mode": "slice", "gap": 0.004, "corner": 0}"#, 4),
        (drawn.as_str(), 3),
    ] {
        bench.sets(settings);
        let is_wall = |r: &Reached| {
            let of = &r.handle.of[0];
            r.handle.kind == HandleKind::Face && *of.by == *cut && of.side.as_str() != "-z"
        };
        let all = handles(&bench.shape(), 12);
        let all: Vec<&Reached> = all.iter().filter(|r| is_wall(r)).collect();
        assert_eq!(all.len(), walls, "{settings}");
        let was = bench.edit.state.clone();
        for r in all {
            bench.pull(&[r], ("distance", 0.01.into())).unwrap();
            let to = went_to(&bench, r);
            // held in a corner it faces half another way, so only how far it went counts
            let went = minus(to, r.at);
            let far = dot(went, went).sqrt() * dot(went, r.out[0]).signum();
            assert!((far - 0.01).abs() < 1e-4, "{settings}: {:?} went {far}", r.handle);
            bench.edit = Edit::new(was.clone());
        }
    }

    // walls and a floor that lean go square to themselves
    for shape in [r#""box""#, r#""circle""#, r#""ngon", "sides": 5"#] {
        bench.sets(&format!(
            r#"{{"mode": "cut", "corner": 0, "depth": 0.05, "taper": 20, "wedge": 0.01, "shape": {shape}}}"#
        ));
        let was = bench.edit.state.clone();
        let all = handles(&bench.shape(), 12);
        let of_cut = |r: &&Reached| r.handle.kind == HandleKind::Face && *r.handle.of[0].by == *cut;
        assert!(all.iter().filter(of_cut).count() > 1, "{shape}");
        for r in all.iter().filter(of_cut) {
            bench.pull(&[r], ("distance", 0.005.into())).unwrap();
            let to = went_to(&bench, r);
            let far = dot(minus(to, r.at), r.out[0]);
            assert!((far - 0.005).abs() < 1e-6, "{shape}: {:?} went {far}", r.handle);
            bench.edit = Edit::new(was.clone());
        }
    }
    bench.sets(r#"{"taper": 0, "wedge": 0}"#);

    // the floor of one that goes up to a face keeps its distance to that
    bench.sets(r#"{"mode": "cut", "shape": "box", "until": "face", "past": -0.1}"#);
    let all = handles(&bench.shape(), 12);
    let side = |by: &str, side: &str| {
        let is = |r: &&Reached| *r.handle.of[0].by == *by && r.handle.of[0].side.as_str() == side;
        all.iter()
            .find(|r| r.handle.kind == HandleKind::Face && is(r))
            .cloned()
            .unwrap()
    };
    let below = side(&plate, "-z");
    let to = Anchor {
        handle: below.handle.clone(),
        rest: below.rest,
        at: below.at,
        axes: Some(below.axes),
        ..anchor
    };
    let mut up_to = Map::default();
    up_to.set("up_to", Value::List([to.write()].into()));
    bench.sets(&Value::Map(up_to).write_short());
    let floor = handles(&bench.shape(), 12)
        .into_iter()
        .find(|r| {
            r.handle.kind == HandleKind::Face && *r.handle.of[0].by == *cut && r.handle.of[0].side.as_str() == "-z"
        })
        .unwrap();
    assert!((floor.at[2] - below.at[2] - 0.1).abs() < 1e-6);
    bench.pull(&[&floor], ("distance", (-0.02).into())).unwrap();
    assert!((bench.setting("past").number().unwrap() + 0.08).abs() < 1e-6);
}

/// The side and the corner that were held go, whichever way round the outline was written, with names or without, and also where its
/// corners are cut flat.
#[test]
fn an_outline_moves_what_was_held_however_it_is_written() {
    let clockwise = r#"[[-0.5, 0.5], [0.1, 0.5], [0.6, 0.1], [0.6, -0.4], [-0.5, -0.4]]"#;
    let plain = r#"[[-0.5, -0.4], [0.6, -0.4], [0.6, 0.1], [0.1, 0.5], [-0.5, 0.5]]"#;
    for corner in ["0", "0.05"] {
        for (shape, points) in [
            ("lasso", DRAWN),
            ("lasso", plain),
            ("lasso", clockwise),
            ("ngon", ""),
            ("box", ""),
        ] {
            let text = Value::from(points).write_short();
            let settings = format!(
                r#"{{"shape": "{shape}", "size": [1, 1, 0.4], "sides": 5, "points": {text}, "corner": {corner}, "corner_style": "flat"}}"#
            );
            let mut bench = Bench::new("field_outline", &settings, [1.0; 3]);
            let start = bench.edit.state.clone();
            let mut went = 0;
            for held in handles(&bench.shape(), 8) {
                bench.edit = Edit::new(start.clone());
                let (kind, name) = (held.handle.kind, held.handle.of[0].side.clone());
                let by = way(&bench.place().turn, [0.03, 0.02, 0.0]);
                let pulled = match kind {
                    HandleKind::Face => bench.pull(&[&held], ("distance", 0.03.into())),
                    // upright, called by its one point
                    HandleKind::Edge if held.handle.of.len() == 1 && shape == "lasso" && corner == "0" => {
                        bench.pull(&[&held], ("by", by.into()))
                    }
                    _ => continue,
                };
                if let Err(why) = pulled {
                    assert!(
                        corner != "0" && why.to_string().contains("cut flat"),
                        "{settings} {name}: {why:#}"
                    );
                    continue;
                }
                let twin = Twin::new(&bench.shape());
                let to = match twin.stands(&held.handle, held.on, held.rest) {
                    Standing::Here(now) => now.at,
                    Standing::Covered(at) => at,
                    other => panic!("{settings} {name}: {other:?}"),
                };
                let to = minus(to, held.at);
                let far = match kind {
                    HandleKind::Face => dot(to, held.out[0]) - 0.03,
                    _ => dot(minus(to, [0.03, 0.02, to[2]]), minus(to, [0.03, 0.02, to[2]])).sqrt(),
                };
                assert!(far.abs() < 1e-6, "{settings} {name} went {to:?}");
                went += 1;
            }
            assert!(went >= if shape == "box" { 6 } else { 7 }, "{settings}: only {went}");
        }
    }
}

/// Round sides, and those of a hole: each goes as far as it is pulled, and what ran on smoothly still does.
#[test]
fn a_round_side_is_pulled() {
    // a slot with a round hole, a plate with two round corners, and half a disc
    let slot = r#"[[[-0.3, -0.2, "a"], [0.3, -0.2, "b", 1], [0.3, 0.2, "c"], [-0.3, 0.2, "d", 1]], [[-0.1, 0, "e", 1], [0.1, 0, "f", 1]]]"#;
    let plate = r#"[[-0.4, -0.3], [0.4, -0.3], [0.4, 0.2, 0.41421356237309503], [0.3, 0.3], [-0.3, 0.3, 0.41421356237309503], [-0.4, 0.2]]"#;
    let half = r#"[[-0.4, 0], [0.4, 0, 1]]"#;
    // inwards at the plate: outwards its corners get too small to be seen
    for (points, sharp, by) in [(slot, 0, 0.03), (plate, 2, -0.03), (half, 2, 0.03)] {
        let text = Value::from(points).write_short();
        let settings = format!(r#"{{"shape": "lasso", "size": [1, 1, 0.4], "points": {text}}}"#);
        let mut bench = Bench::new("field_outline", &settings, [1.0; 3]);
        let start = bench.edit.state.clone();
        let mut went = std::collections::HashSet::new();
        for held in handles(&bench.shape(), 8) {
            let name = held.handle.of[0].side.clone();
            if held.handle.kind != HandleKind::Face || name.contains('z') {
                continue;
            }
            bench.edit = Edit::new(start.clone());
            bench.pull(&[&held], ("distance", by.into())).unwrap();
            let text = bench.setting("points");
            let lines = Value::read(text.text().unwrap()).unwrap().outline().unwrap();
            let line: Vec<[f64; 3]> = lines[0].iter().map(|p| [p.at[0], p.at[1], p.bend]).collect();
            let corners = (0..line.len()).filter(|i| {
                let [a, b] = orrastra_field::outline::ways(&line, *i);
                a[0] * b[0] + a[1] * b[1] < 0.9999
            });
            assert_eq!(corners.count(), sharp, "{name}: {text:?}");
            let now = match Twin::new(&bench.shape()).stands(&held.handle, held.on, held.rest) {
                Standing::Here(now) => now,
                // taken hold of at its very end, and the straight side is longer now
                Standing::Covered(_) if held.radius.is_some() => continue,
                other => panic!("{points} {name}: {other:?}"),
            };
            // in its middle it went just so far, and nowhere farther
            let far = dot(minus(now.at, held.at), held.out[0]) * f64::signum(by);
            assert!(far > 0.005 && far < 0.03 + 1e-6, "{points} {name} went {far}");
            went.insert(name);
        }
        assert!(went.len() >= if points == half { 2 } else { 5 }, "{points}: {went:?}");
    }
}

/// A side beside one that goes nearly the same way throws no point far off, and an outline stops before it goes through itself.
#[test]
fn an_outline_never_goes_through_itself() {
    let triangle = r#"[[-0.5, -0.4], [0.6, -0.4], [0.1, 0.5]]"#;
    let steep = r#"[[-0.5, -0.4], [0.6, -0.4], [0.605, 0.0], [0.61, 0.5], [-0.5, 0.5]]"#;
    // with a point in the middle of a straight side
    let straight = r#"[[0, 0], [0.5, 0], [1, 0], [1, 1], [0, 1]]"#;
    let numbers = |bench: &Bench| -> Vec<[f64; 2]> {
        let all = Value::read(bench.setting("points").text().unwrap()).unwrap();
        all.outline().unwrap()[0].iter().map(|p| p.at).collect()
    };
    let turn = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    for points in [DRAWN, triangle, steep, straight] {
        let text = Value::from(points).write_short();
        let settings = format!(r#"{{"shape": "lasso", "size": [1, 1, 0.4], "points": {text}}}"#);
        let mut bench = Bench::new("field_outline", &settings, [1.0; 3]);
        let (start, was) = (bench.edit.state.clone(), numbers(&bench));
        for held in handles(&bench.shape(), 8) {
            let name = held.handle.of[0].side.clone();
            let pulls: Vec<(&str, Value)> = match held.handle.kind {
                HandleKind::Face if !name.contains('z') => {
                    [-0.05, -0.5, -2.0, 0.05, 5.0].map(|x| ("distance", x.into())).into()
                }
                HandleKind::Edge if held.handle.of.len() == 1 => {
                    [[-3.0, 0.1], [3.0, 0.0], [0.0, 3.0], [0.2, -3.0], [-3.0, 0.0]]
                        .map(|[x, y]| ("by", way(&bench.place().turn, [x, y, 0.0]).into()))
                        .into()
                }
                _ => continue,
            };
            for pull in pulls {
                bench.edit = Edit::new(start.clone());
                bench.pull(&[&held], pull.clone()).unwrap();
                let (now, n) = (numbers(&bench), was.len());
                let area = |all: &[[f64; 2]]| (0..n).map(|i| turn([0.0; 2], all[i], all[(i + 1) % n])).sum::<f64>();
                assert!(
                    area(&was) * area(&now) > 0.0,
                    "{points} {name} {pull:?}: turned over, {now:?}"
                );
                for i in 0..n {
                    let (a, b) = (now[i], now[(i + 1) % n]);
                    let long = (b[0] - a[0]).hypot(b[1] - a[1]);
                    assert!(long > 0.99e-3, "{points} {name} {pull:?}: a side is gone, {now:?}");
                    for p in (0..n).filter(|p| *p != i && *p != (i + 1) % n).map(|p| now[p]) {
                        let part = ((p[0] - a[0]) * (b[0] - a[0]) + (p[1] - a[1]) * (b[1] - a[1])) / (long * long);
                        let on = [0, 1].map(|k| a[k] + part.clamp(0.0, 1.0) * (b[k] - a[k]));
                        let gap = (p[0] - on[0]).hypot(p[1] - on[1]);
                        assert!(gap > 0.99e-3, "{points} {name} {pull:?}: {gap} left, {now:?}");
                    }
                    for j in 0..n {
                        let (c, d) = (now[j], now[(j + 1) % n]);
                        let crosses = turn(a, b, c) * turn(a, b, d) < 0.0 && turn(c, d, a) * turn(c, d, b) < 0.0;
                        assert!(!crosses, "{points} {name} {pull:?}: goes through itself, {now:?}");
                    }
                    if let ("distance", Some(far)) = (pull.0, pull.1.number()) {
                        let went = (a[0] - was[i][0]).hypot(a[1] - was[i][1]);
                        assert!(went <= 3.0 * far.abs() + 1e-9, "{points} {name} by {far}: {went}");
                    }
                }
            }
        }
    }
}

/// Apply Scale takes a pulled solid along as it stands, mirrored or not.
#[test]
fn a_pulled_solid_keeps_its_place_when_its_scale_is_applied() {
    for kind in ["field_box", "field_cylinder", "field_cone", "field_capsule"] {
        for scale in [[2.0; 3], [2.0, 2.0, 0.5], [-1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.5; 3]] {
            let mut bench = Bench::new(kind, "{}", scale);
            let all = handles(&bench.shape(), 5);
            let is_top = |r: &&Reached| r.handle.kind == HandleKind::Face && r.handle.of[0].side.as_str() == "+z";
            bench
                .pull(&[all.iter().find(is_top).unwrap()], ("distance", 0.3.into()))
                .unwrap();
            let skin: Vec<V3> = handles(&bench.shape(), 5)
                .iter()
                .filter(|r| r.handle.kind == HandleKind::Face)
                .map(|r| bench.place().point(r.at))
                .collect();
            go(&mut bench.edit, "apply_scale", []);
            let (twin, back) = (Twin::new(&bench.shape()), bench.place().back().unwrap());
            for p in &skin {
                let v = twin.gauge().probe().value(back.point(*p));
                assert!(v.abs() < 1e-3, "{kind} {scale:?}: {v} off at {p:?}");
            }
        }
    }
}

/// A size with keys would leave the middle wrong at the other frames. And numbers in a file that can't be read are no reason to stop.
#[test]
fn keys_and_damaged_numbers_are_met_with_words() {
    let start = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.0; 3]);
    let all = handles(&start.shape(), 5);
    let face = all.iter().find(|r| r.handle.kind == HandleKind::Face).unwrap();
    let bench = || Bench {
        works: Works::new(2, 1 << 30, &[]),
        edit: Edit::new(start.edit.state.clone()),
        object: start.object.clone(),
    };
    let mut keyed = bench();
    let key = [
        ("node", Value::Text(keyed.step())),
        ("param", "size".into()),
        ("value", [1.0, 0.7, 0.4].into()),
    ];
    go(&mut keyed.edit, "set_key", key);
    let why = keyed.pull(&[face], ("distance", 0.1.into())).unwrap_err().to_string();
    assert!(why.contains("has keys"), "{why}");
    for (setting, value) in [("size", "[1, 0.7]"), ("size", "2"), ("off", "[0.1]"), ("off", "\"a\"")] {
        let mut bench = bench();
        let id = bench.step();
        let mut node = bench.edit.node(&id).unwrap();
        node.set(setting, Value::read(value).unwrap());
        bench.edit.put_node(&id, node);
        bench.pull(&[face], ("distance", 0.1.into())).unwrap();
    }
}

/// What can't be pulled says why, and nothing has changed.
#[test]
fn what_cannot_be_pulled_says_so() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.0; 3]);
    let all = handles(&bench.shape(), 5);
    let lock = [
        ("node", Value::Text(bench.step())),
        ("param", "size".into()),
        ("on", true.into()),
    ];
    go(&mut bench.edit, "lock_node_param", lock);
    let face = all.iter().find(|r| r.handle.kind == HandleKind::Face).unwrap();
    let why = bench.pull(&[face], ("distance", 0.1.into())).unwrap_err().to_string();
    assert!(why.contains("locked"), "{why}");
    let edge = all.iter().find(|r| r.handle.kind == HandleKind::Edge).unwrap();
    let before = bench.edit.state.scene.write();
    let why = bench.pull(&[edge], ("by", [0.1; 3].into())).unwrap_err().to_string();
    assert!(why.contains("a lock"), "{why}");
    assert_eq!(bench.edit.state.scene.write(), before);
}

/// Each edge of a box goes with the hand while the other eleven stay. The box is an outline then, of the same shape and with the same
/// names, so what hangs on it goes on.
#[test]
fn one_edge_of_a_box_goes_alone() {
    for (round, scale) in [(0.0, [1.0, 1.4, 0.8]), (0.05, [1.0; 3])] {
        let settings = format!(
            r#"{{"size": [1, 0.7, 0.4], "off": [0.1, -0.05, 0.2], "center": [0.2, 0, 0.1], "rotation": [10, 20, 30], "corner_radius": {round}}}"#
        );
        let first = Bench::new("field_box", &settings, scale);
        let was = first.shape();
        let all = handles(&was, 5);
        let edges: Vec<&Reached> = all.iter().filter(|r| r.handle.kind == HandleKind::Edge).collect();
        assert_eq!(edges.len(), 12);
        for edge in &edges {
            let mut bench = Bench {
                works: Works::new(2, 1 << 30, &[]),
                edit: Edit::new(first.edit.state.clone()),
                object: first.object.clone(),
            };
            let place = bench.place();
            // so little that it is the same solid
            bench.pull(&[edge], ("by", [1e-13; 3].into())).unwrap();
            assert_eq!(bench.setting("shape"), "lasso".into());
            // and it is one in the file as well: the view was right until the scene was opened again
            bench.edit.state.scene = Scene::read(&bench.edit.state.scene.write()).unwrap();
            let (a, b) = (Gauge::new(&was), Gauge::new(&bench.shape()));
            let (mut a, mut b) = (a.probe(), b.probe());
            for i in 0..500 {
                let p = [7, 11, 13].map(|k| f64::from(i * k % 101) / 50.0 - 0.9);
                let (x, y) = (a.value(p), b.value(p));
                assert!((x - y).abs() < 1e-9, "{:?} at {p:?}: {x} is {y}", edge.handle);
            }

            let by = [0.05, 0.04, -0.06];
            bench.pull(&[edge], ("by", by.into())).unwrap();
            let twin = Twin::new(&bench.shape());
            // along the edge there is nothing to go
            let along = unit(place.way(cross(edge.out[0], edge.out[1]))).unwrap();
            for one in &edges {
                let there = lies(&twin, one);
                let went = minus(place.point(there), place.point(one.at));
                // what is on an edge that is slanted now may also slide along it
                let here = one.handle == edge.handle;
                let same = dot(one.out[0], edge.out[0]).abs() + dot(one.out[1], edge.out[1]).abs() > 1.99
                    || dot(one.out[0], edge.out[1]).abs() + dot(one.out[1], edge.out[0]).abs() > 1.99;
                if same {
                    let asked = if here { by } else { [0.0; 3] };
                    let off = minus(went, asked);
                    let off = minus(off, along.map(|x| x * dot(off, along)));
                    assert!(
                        dot(off, off).sqrt() < 1e-6,
                        "{:?} with {:?}: {off:?}",
                        one.handle,
                        edge.handle
                    );
                }
            }
            for face in all.iter().filter(|r| r.handle.kind == HandleKind::Face) {
                let now = lies(&twin, face);
                let beside = edge.handle.of.contains(&face.handle.of[0]);
                // one that was met on a round edge lies beside its plane
                let off = dot(minus(now, face.at), face.out[0]);
                assert!(
                    beside || round > 0.0 || off.abs() < 1e-6,
                    "{:?} goes {off}",
                    face.handle
                );
            }
            // and back again
            bench.pull(&[edge], ("by", by.map(|x| -x).into())).unwrap();
            let back = Gauge::new(&bench.shape());
            let mut back = back.probe();
            for i in 0..100 {
                let p = [7, 11, 13].map(|k| f64::from(i * k % 101) / 50.0 - 0.9);
                assert!((a.value(p) - back.value(p)).abs() < 1e-6);
            }
            // an edge that runs another way says what is the matter
            let other = edges
                .iter()
                .find(|e| dot(unit(place.way(cross(e.out[0], e.out[1]))).unwrap(), along).abs() < 0.9);
            let why = bench
                .pull(&[other.unwrap()], ("by", by.into()))
                .unwrap_err()
                .to_string();
            assert!(why.contains("can go alone yet"), "{why}");
        }
    }
}

fn cross(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

/// Where a part is, also where this place of it was pushed in since.
#[track_caller]
fn lies(twin: &Twin, r: &Reached) -> V3 {
    match twin.stands(&r.handle, r.on, r.rest) {
        Standing::Here(now) => now.at,
        Standing::Covered(at) => at,
        gone => panic!("{:?}: {gone:?}", r.handle),
    }
}

const ALONE: (&str, Value) = ("alone", Value::Bool(true));

impl Bench {
    /// Another one as this one is now.
    fn again(&self) -> Bench {
        Bench {
            works: Works::new(2, 1 << 30, &[]),
            edit: Edit::new(self.edit.state.clone()),
            object: self.object.clone(),
        }
    }

    /// Pulls with the key for letting a part go alone.
    fn give(&mut self, part: &Reached, by: V3, turn: bool) {
        let more = [("by", by.into()), ("turn_fold", turn.into())];
        self.pull_with(&[part], more.into_iter().chain([ALONE]).collect())
            .unwrap_or_else(|e| panic!("{:?}: {e:#}", part.handle));
    }

    /// Which of its faces are folded, and whether out of the solid.
    fn folds(&self) -> Vec<(String, bool)> {
        let (points, faces) = orrastra_nodes::read_cage(&self.setting("cage")).unwrap();
        let fold = |f: &orrastra_field::CageFace| Some((f.id.to_string(), f.folds_out(&points)?));
        faces.iter().filter_map(fold).collect()
    }
}

fn corners(shape: &Arc<Shape>) -> Vec<Reached> {
    let all = handles(shape, 5).into_iter();
    all.filter(|r| r.handle.kind == HandleKind::Point).collect()
}

/// Choices 1 and 2: one corner of a box goes alone, wherever the hand takes it, and the three faces at it fold: out when it is pulled out,
/// in when it is pushed in, and the other way when a person turns them.
#[test]
fn one_corner_goes_alone_and_its_faces_fold() {
    let settings =
        r#"{"size": [1, 0.7, 0.4], "off": [0.1, -0.05, 0.2], "center": [0.2, 0, 0.1], "rotation": [10, 20, 30]}"#;
    let first = Bench::new("field_box", settings, [1.0, 1.4, 0.8]);
    let all = corners(&first.shape());
    assert_eq!(all.len(), 8);
    let place = first.place();
    for held in &all {
        for (way_out, turn) in [(1.0, false), (-1.0, false), (1.0, true), (-1.0, true)] {
            let mut bench = first.again();
            // along the sum of the ways its faces look: out of all three, or into all three
            let out: V3 = std::array::from_fn(|i| held.out.iter().map(|o| 0.06 * way_out * o[i]).sum());
            bench.give(held, place.way(out), turn);
            assert_eq!(bench.step(), first.step());
            let twin = Twin::new(&bench.shape());
            for one in &all {
                let went = minus(lies(&twin, one), one.at);
                let asked = if one.handle == held.handle { out } else { [0.0; 3] };
                let off = minus(went, asked);
                assert!(dot(off, off).sqrt() < 1e-6, "{:?}: {off:?}", one.handle);
            }
            let folds = bench.folds();
            assert_eq!(folds.len(), 3);
            assert!(folds.iter().all(|f| f.1 == ((way_out > 0.0) != turn)), "{folds:?}");
            // further the same way, or to the other side of the plane: what was turned stays turned
            bench.give(held, place.way(out), false);
            assert_eq!(bench.folds(), folds);
            bench.give(held, place.way(out.map(|x| -3.0 * x)), false);
            assert!(bench.folds().iter().all(|f| f.1 != folds[0].1), "{:?}", bench.folds());
            // back where it was it is a box again, as far as anyone can see
            bench.give(held, place.way(out), false);
            let (a, b) = (Gauge::new(&first.shape()), Gauge::new(&bench.shape()));
            let (mut a, mut b) = (a.probe(), b.probe());
            for i in 0..200 {
                let p = [7, 11, 13].map(|k| f64::from(i * k % 101) / 50.0 - 0.9);
                assert!((a.value(p) - b.value(p)).abs() < 1e-9);
            }
        }
    }
}

/// Choice 6: a corner goes on through the far side. Nothing stops it, the place is known, and all of it stays solid.
#[test]
fn a_corner_goes_through_the_other_side() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 1, 1]}"#, [1.0; 3]);
    let held = corners(&bench.shape()).into_iter().max_by(|a, b| {
        let sum = |r: &Reached| r.at.iter().sum::<f64>();
        sum(a).total_cmp(&sum(b))
    });
    let held = held.unwrap();
    let by = [-0.7, -0.8, -1.6];
    bench.give(&held, bench.place().way(by), false);
    let shape = bench.shape();
    let orrastra_field::ShapeKind::Cage(cage) = &shape.kind else {
        panic!("no cage")
    };
    assert!(!cage.crossings.is_empty());
    let (gauge, tip) = (Gauge::new(&shape), [-0.2, -0.3, -1.1]);
    let mut probe = gauge.probe();
    assert!(probe.value(tip).abs() < 1e-9);
    assert!(probe.value([-0.2, -0.3, -1.05]) < 0.0, "what came through is solid");
    assert!(probe.value([-0.4, -0.4, -0.4]) < 0.0, "and what it came through");
    // and it can be held again
    let again = now(&Twin::new(&shape), &held).unwrap();
    bench.give(&again, bench.place().way(by.map(|x| -x)), false);
    assert_eq!(bench.folds(), []);
}

/// What hangs on a box hangs on when it is a free shape, and when it is a box again. Keys of its size sleep meanwhile, and all of it
/// comes back from a file.
#[test]
fn a_free_shape_keeps_its_names_and_goes_back_to_a_box() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.0; 3]);
    let step = bench.step();
    let shape = bench.shape();
    let all = handles(&shape, 5);
    let held = corners(&shape).remove(0);
    let key = [
        ("node", Value::Text(step.clone())),
        ("param", "size".into()),
        ("value", [1.0, 0.7, 0.4].into()),
    ];
    go(&mut bench.edit, "set_key", key);
    let keyed = bench.edit.state.scene.write();
    let by = held
        .out
        .iter()
        .fold([0.0; 3], |sum: V3, o| std::array::from_fn(|i| sum[i] + 0.1 * o[i]));
    bench.give(&held, bench.place().way(by), false);
    let twin = Twin::new(&bench.shape());
    for one in &all {
        lies(&twin, one);
    }

    // a face goes as a whole, and the keys have no say in it
    let far = all
        .iter()
        .find(|r| r.handle.kind == HandleKind::Face && held.handle.of.iter().all(|f| f.side != r.handle.of[0].side));
    let far = far.unwrap();
    let was = lies(&twin, far);
    bench.pull(&[far], ("distance", 0.2.into())).unwrap();
    let went = minus(lies(&Twin::new(&bench.shape()), far), was);
    assert!((dot(went, far.out[0]) - 0.2).abs() < 1e-9, "{went:?}");

    let saved = bench.edit.state.scene.write();
    let opened = orrastra_scene::Scene::read(&saved).unwrap();
    assert_eq!(opened.write(), saved);
    assert_ne!(keyed, saved);
    bench.edit.state.scene = opened;
    let wide = Gauge::new(&bench.shape()).size();

    go(&mut bench.edit, "back_to_box", []);
    assert_eq!(bench.step(), step);
    let shape = bench.shape();
    let now = Gauge::new(&shape).size();
    assert!(
        (0..2).all(|i| (0..3).all(|k| (now[i][k] - wide[i][k]).abs() < 1e-6)),
        "{now:?} was {wide:?}"
    );
    let twin = Twin::new(&shape);
    for one in &all {
        lies(&twin, one);
    }
    // its size has its key again, with what is there now
    let node = bench.edit.node(&step).unwrap();
    assert!(bench.edit.state.scene.driven(node.all()).contains(&"size"));
}

/// An outline drawn by hand gives a corner free as a box does, its points round either way, with names and without.
#[test]
fn a_corner_of_an_outline_goes_alone() {
    for (points, along) in [
        (DRAWN, "z"),
        ("[[-0.5, 0.5], [0.1, 0.5], [0.6, 0.1], [0.6, -0.4], [-0.5, -0.4]]", "x"),
    ] {
        let points = Value::from(points).write_short();
        let settings = format!(
            r#"{{"shape": "lasso", "size": [0.4, 1, 0.4], "off": [0, 0, 0.1], "along": "{along}", "points": {points}}}"#
        );
        let first = Bench::new("field_outline", &settings, [1.0; 3]);
        let was = first.shape();
        for held in corners(&was) {
            let mut bench = first.again();
            bench.give(&held, [1e-13; 3], false);
            let (a, b) = (Gauge::new(&was), Gauge::new(&bench.shape()));
            let (mut a, mut b) = (a.probe(), b.probe());
            for i in 0..200 {
                let p = [7, 11, 13].map(|k| f64::from(i * k % 101) / 50.0 - 0.9);
                let (x, y) = (a.value(p), b.value(p));
                assert!((x - y).abs() < 1e-9, "{:?} at {p:?}: {x} is {y}", held.handle);
            }
        }
    }
}

/// What has edges of its own or no corners says so, and stays what it is.
#[test]
fn what_gives_no_corner_says_why() {
    for (kind, settings) in [
        ("field_box", r#"{"size": [1, 0.7, 0.4], "corner_radius": 0.05}"#),
        ("field_cylinder", "{}"),
    ] {
        let mut bench = Bench::new(kind, settings, [1.0; 3]);
        let all = handles(&bench.shape(), 5);
        let edge = all.iter().find(|r| r.handle.kind == HandleKind::Edge).unwrap();
        let before = bench.edit.state.scene.write();
        let why = bench.pull_with(&[edge], vec![("by", [0.1; 3].into()), ALONE]);
        assert!(why.unwrap_err().to_string().contains("free shape"));
        assert_eq!(bench.edit.state.scene.write(), before);
    }
}

/// A bevel and a pocket on a box stay as they are when it becomes a free shape, and a bevel is as round as was typed on an edge that is
/// slanted since.
#[test]
fn bevels_and_cuts_on_a_free_shape_measure_what_was_typed() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.0; 3]);
    let base = bench.step();
    let all = handles(&bench.shape(), 5);
    let named = |sides: &[&str]| -> Reached {
        let is = |r: &&Reached| {
            r.handle.of.len() == sides.len() && r.handle.of.iter().all(|f| sides.contains(&f.side.as_str()))
        };
        all.iter().find(is).unwrap().clone()
    };
    let place = bench.place();
    let anchor = |r: &Reached| Anchor {
        object: Some(bench.object.clone()),
        handle: r.handle.clone(),
        on: r.on,
        rest: r.rest,
        at: r.at,
        axes: Some(r.axes),
        out: None,
    };
    let (edge, top, far, held) = (
        named(&["+x", "+z"]),
        anchor(&named(&["+z"])),
        anchor(&named(&["-x", "-z"])),
        named(&["+x", "+y", "+z"]),
    );
    const ROUND: f64 = 0.03;
    let edges = Value::List(vec![anchor(&edge).write(), far.write()].into());
    let cut = [
        ("objects", Value::List([Value::Text(bench.object.clone())].into())),
        ("location", place.point([-0.2, -0.1, 0.2]).into()),
        ("rotation", orrastra_scene::Rotation::of(&place.turn).into()),
        ("on", Value::List([top.write()].into())),
        ("size", [0.2, 0.1].into()),
        ("depth", 0.05.into()),
        ("bevel", 0.0.into()),
    ];
    go(&mut bench.edit, "draw_cut", cut);
    go(&mut bench.edit, "bevel", [("parts", edges), ("size", ROUND.into())]);
    let was = bench.shape();
    bench.give(&held, [1e-13; 3], false);
    assert_eq!(&*bench.edit.node(&base).unwrap().kind, "cage");
    let (a, b) = (Gauge::new(&was), Gauge::new(&bench.shape()));
    let (mut a, mut b) = (a.probe(), b.probe());
    for i in 0..1000 {
        let p = [7, 11, 13].map(|k| f64::from(i * k % 101) / 80.0 - 0.63);
        let (x, y) = (a.value(p), b.value(p));
        assert!((x - y).abs() < 1e-9, "at {p:?}: {x} is {y}");
    }

    // the corner goes up and out: the walls at the beveled edge are planes through its moved end now
    bench.give(&held, place.way([0.1, 0.0, 0.1]), false);
    let gauge = Gauge::new(&bench.shape());
    let mut probe = gauge.probe();
    let (one, two) = ([0.5, -0.35, 0.2], [0.6, 0.35, 0.3]);
    // each face folds from its unmoved neighbors, so beside the edge lie the pieces to the next corner of the near end
    let normal = |p: V3, out: V3| {
        let n = unit(cross(minus(two, one), minus(p, one))).unwrap();
        if dot(n, out) < 0.0 { n.map(|x| -x) } else { n }
    };
    let (n, m) = (
        normal([-0.5, -0.35, 0.2], [0.0, 0.0, 1.0]),
        normal([0.5, -0.35, -0.2], [1.0, 0.0, 0.0]),
    );
    let out = unit(std::array::from_fn(|i| n[i] + m[i])).unwrap();
    // it gets narrower only near the corner that was pulled, where five planes meet
    for part in [0.1, 0.5, 0.75] {
        let skin: V3 = std::array::from_fn(|i| {
            let on = one[i] + part * (two[i] - one[i]);
            on - ROUND * (n[i] + m[i]) / (1.0 + dot(n, m)) + ROUND * out[i]
        });
        assert!(probe.value(skin).abs() < 1e-6, "{part}: {}", probe.value(skin));
    }
}

/// On the graphics card of a person a thin skin closed the cut: its face folds, and stands out over the plane the cut starts from.
#[test]
fn a_cut_stays_open_when_its_face_folds() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 1, 1]}"#, [1.0; 3]);
    let all = handles(&bench.shape(), 5);
    let named = |sides: &[&str]| -> Reached {
        let is = |r: &&Reached| {
            r.handle.of.len() == sides.len() && r.handle.of.iter().all(|f| sides.contains(&f.side.as_str()))
        };
        all.iter().find(is).unwrap().clone()
    };
    let place = bench.place();
    let anchor = |r: &Reached| Anchor {
        object: Some(bench.object.clone()),
        handle: r.handle.clone(),
        on: r.on,
        rest: r.rest,
        at: r.at,
        axes: Some(r.axes),
        out: None,
    };
    let (top, held) = (anchor(&named(&["+z"])), named(&["+x", "+y", "+z"]));
    let cut = [
        ("objects", Value::List([Value::Text(bench.object.clone())].into())),
        ("location", place.point([0.0, 0.0, 0.5]).into()),
        ("rotation", orrastra_scene::Rotation::of(&place.turn).into()),
        ("on", Value::List([top.write()].into())),
        ("shape", "circle".into()),
        ("size", [0.3, 0.3].into()),
        ("depth", 0.2.into()),
        ("bevel", 0.0.into()),
    ];
    go(&mut bench.edit, "draw_cut", cut);
    for up in [0.014, 0.03, 0.1, 0.3] {
        bench.give(&held, place.way([0.195, 0.0, up]), false);
        let gauge = Gauge::new(&bench.shape());
        let mut probe = gauge.probe();
        for [x, y] in [[0.0, 0.0], [0.07, 0.07], [-0.07, -0.07], [0.07, -0.07], [-0.07, 0.07]] {
            let met = probe.crossings([x, y, 2.0], [0.0, 0.0, -1.0], 4.0, 1e-6);
            assert!(met.len() == 2 && 2.0 - met[0] < 0.4, "{up}: {met:?} at {x} {y}");
        }
    }
}

/// Loops change nothing of the form. What hung on a face hangs on the piece of it that it lies on, and goes along with that.
#[test]
fn a_loop_cut_keeps_the_form_and_what_hangs_on_it() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.0; 3]);
    let base = bench.step();
    let all = handles(&bench.shape(), 5);
    let named = |all: &[Reached], sides: &[&str]| -> Reached {
        let is = |r: &&Reached| {
            r.handle.of.len() == sides.len() && r.handle.of.iter().all(|f| sides.contains(&f.side.as_str()))
        };
        all.iter().find(is).unwrap_or_else(|| panic!("no {sides:?}")).clone()
    };
    let place = bench.place();
    let object = bench.object.clone();
    let anchor = |r: &Reached| Anchor {
        object: Some(object.clone()),
        handle: r.handle.clone(),
        on: r.on,
        rest: r.rest,
        at: r.at,
        axes: Some(r.axes),
        out: (r.out.len() == 1).then(|| r.out[0]),
    };
    let (top, edge) = (named(&all, &["+z"]), named(&all, &["+y", "+z"]));
    for x in [-0.3, 0.3] {
        let mut on = anchor(&top);
        on.rest = [x, 0.0, 0.2];
        on.at = [x, 0.0, 0.2];
        let cut = [
            ("objects", Value::List([Value::Text(object.clone())].into())),
            ("location", place.point([x, 0.0, 0.2]).into()),
            ("rotation", orrastra_scene::Rotation::of(&place.turn).into()),
            ("on", Value::List([on.write()].into())),
            ("size", [0.1, 0.1].into()),
            ("depth", 0.05.into()),
            ("bevel", 0.0.into()),
        ];
        go(&mut bench.edit, "draw_cut", cut);
    }
    let edges = Value::List([anchor(&edge).write()].into());
    go(
        &mut bench.edit,
        "bevel",
        [("parts", edges.clone()), ("size", 0.03.into())],
    );
    let was = bench.shape();
    let cut = [("parts", edges), ("cuts", 2i64.into()), ("slide", 0.1.into())];
    go(&mut bench.edit, "loop_cut", cut);
    assert_eq!(&*bench.edit.node(&base).unwrap().kind, "cage");
    assert_eq!(bench.edit.state.parts.len(), 8, "the new edges are picked");
    let (a, b) = (Gauge::new(&was), Gauge::new(&bench.shape()));
    let (mut a, mut b) = (a.probe(), b.probe());
    for i in 0..1000 {
        let p = [7, 11, 13].map(|k| f64::from(i * k % 101) / 80.0 - 0.63);
        let (x, y) = (a.value(p), b.value(p));
        assert!((x - y).abs() < 1e-9, "at {p:?}: {x} is {y}");
    }
    // at 1/3 and 2/3 of a meter, and 10 cm on
    let at: Vec<f64> = bench.edit.state.parts.iter().map(|p| p.rest[0]).collect();
    let is_at = |x: &f64| (x + 0.5 - 1.0 / 3.0 - 0.1).abs() < 1e-6 || (x + 0.5 - 2.0 / 3.0 - 0.1).abs() < 1e-6;
    assert!(at.iter().all(is_at), "{at:?}");

    // the far piece of the top goes up, with the pocket in it
    let twin = Twin::new(&bench.shape());
    let far = twin.face_at([0.45, 0.2, 0.2], 1e-6).unwrap();
    assert!(far.handle.of[0].side.starts_with("+z~"), "{:?}", far.handle);
    bench.pull(&[&far], ("distance", 0.1.into())).unwrap();
    let gauge = Gauge::new(&bench.shape());
    let mut probe = gauge.probe();
    let mut floor = |x: f64| 2.0 - probe.crossings([x, 0.01, 2.0], [0.0, 0.0, -1.0], 4.0, 1e-6)[0];
    for (x, z) in [(-0.3, 0.15), (-0.1, 0.2), (0.3, 0.25), (0.45, 0.3)] {
        assert!((floor(x) - z).abs() < 1e-6, "at {x} it is {} high, not {z}", floor(x));
    }
}

/// A line goes where it is held: near its end the end alone, in between the whole side with the corners at both of its ends.
#[test]
fn a_line_is_pulled_point_by_point() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 1, 0.4]}"#, [1.0; 3]);
    for name in ["location", "rotation"] {
        bench.sets_object(name, [0.0; 3].into());
    }
    let first = [[-0.3, 0.0], [0.1, 0.0], [0.1, 0.4]];
    let points = r#"[[-0.3, 0, "a"], [0.1, 0, "b"], [0.1, 0.4, "c"]]"#;
    for follow in [false, true] {
        let mut bench = Bench {
            works: Works::new(2, 1 << 30, &[]),
            edit: Edit::new(bench.edit.state.clone()),
            object: bench.object.clone(),
        };
        let all = [
            ("location", [0.0, 0.0, 0.2].into()),
            ("shape", "line".into()),
            ("points", points.into()),
            ("band", 0.04.into()),
            ("depth", 0.03.into()),
            ("follow", follow.into()),
        ];
        go(&mut bench.edit, "draw_cut", all);
        let start = bench.edit.state.clone();
        // the middle of the outline is its own
        let middle = [-0.1, 0.2];
        let side = handles(&bench.shape(), 30).into_iter().find(|held| {
            let is_wall = held.handle.kind == HandleKind::Face && held.handle.of[0].side.starts_with('s');
            is_wall && held.at[1] < 0.02 + 1e-6 && held.out[0][1].abs() > 0.999
        });
        let mut held = side.expect("a wall of the first side can be held");
        for (x, goes) in [
            (-0.28, [1.0, 0.0, 0.0]),
            (-0.1, [1.0, 1.0, 0.0]),
            (0.07, [0.0, 1.0, 0.0]),
        ] {
            held.rest[0] += x - held.at[0];
            held.at[0] = x;
            bench.edit = Edit::new(start.clone());
            bench.pull(&[&held], ("distance", 0.02.into())).unwrap();
            let text = bench.setting("points");
            let now = Value::read(text.text().unwrap()).unwrap().outline().unwrap().remove(0);
            for ((p, was), goes) in now.iter().zip(first).zip(goes) {
                let far = (p.at[0] + middle[0] - was[0]).hypot(p.at[1] + middle[1] - was[1]);
                assert!((far - 0.02 * goes).abs() < 1e-6, "held at {x}: {now:?}");
            }
        }
    }
}

/// A screw goes as far as told in the world: on a face that was tilted after it was put there, and around a round wall, facing out of it
/// all the way.
#[test]
fn a_screw_goes_along_its_face() {
    let near = |a: V3, b: V3| assert!(dot(minus(a, b), minus(a, b)).sqrt() < 1e-3, "{a:?}, not {b:?}");
    for (kind, settings, side, scale) in [
        ("field_box", r#"{"size": [1, 1, 0.4]}"#, "+z", [-2.0, 2.0, 2.0]),
        ("field_cylinder", r#"{"radius": 0.5, "height": 2}"#, "wall", [2.0; 3]),
    ] {
        let mut bench = Bench::new(kind, settings, scale);
        let all = handles(&bench.shape(), 5);
        let is = |r: &&Reached| r.handle.kind == HandleKind::Face && r.handle.of[0].side == side;
        let face = all.iter().find(is).unwrap();
        let place = bench.place();
        let out = unit(place.way(face.out[0])).unwrap();
        let along = unit(place.way(face.axes[if side == "wall" { 2 } else { 0 }])).unwrap();
        let round: V3 = std::array::from_fn(|i| {
            let (a, b) = ((i + 1) % 3, (i + 2) % 3);
            along[a] * out[b] - along[b] * out[a]
        });
        let turn = flipped(&[round, along, out]);
        let anchor = Anchor {
            object: Some(bench.object.clone()),
            handle: face.handle.clone(),
            on: face.on,
            rest: face.rest,
            at: face.at,
            axes: Some(face.axes),
            out: Some(face.out[0]),
        };
        let solid = bench.step();
        let put = [
            ("location", place.point(face.at).into()),
            ("rotation", Rotation::of(&turn).into()),
            ("on", Value::List([anchor.write()].into())),
            ("what", "screw".into()),
        ];
        go(&mut bench.edit, "put_hardware", put);
        let screw = bench.edit.state.nodes[0].clone();
        let stands = |bench: &Bench| {
            let (now, _) = stands_now(&bench.edit.state.scene, &screw, bench.edit.time()).unwrap();
            let z = [0, 1, 2].map(|i| now.turn[i][2]);
            (place.point(now.at), unit(place.way(z)).unwrap())
        };
        near(stands(&bench).0, place.point(face.at));
        near(stands(&bench).1, out);
        let by = |v: V3| {
            [
                ("by", v.into()),
                ("orientation", "AXES".into()),
                ("axes", Rotation::of(&turn).into()),
            ]
        };
        if side == "wall" {
            // a quarter of the way round, and up: the wall has a radius of a meter in the world
            go(
                &mut bench.edit,
                "move_on_face",
                by([std::f64::consts::FRAC_PI_2, 0.3, 0.2]),
            );
            let (at, faces) = stands(&bench);
            near(faces, round);
            let want = std::array::from_fn(|i| place.point(face.at)[i] - out[i] + round[i] + 0.3 * along[i]);
            near(at, want);
            // a wall that got twice as wide takes it along, and a quarter of that is twice as far
            let wider = [
                ("node", Value::Text(solid)),
                ("param", "radius".into()),
                ("value", 1.0.into()),
            ];
            go(&mut bench.edit, "set_node_param", wider);
            let middle: V3 = std::array::from_fn(|i| place.point(face.at)[i] - out[i] + 0.3 * along[i]);
            near(stands(&bench).0, std::array::from_fn(|i| middle[i] + 2.0 * round[i]));
            let turn = flipped(&[out.map(|x| -x), along, round]);
            let goes = [
                ("by", [std::f64::consts::PI, 0.0, 0.0].into()),
                ("orientation", "AXES".into()),
                ("axes", Rotation::of(&turn).into()),
            ];
            go(&mut bench.edit, "move_on_face", goes);
            let (at, faces) = stands(&bench);
            near(faces, out.map(|x| -x));
            near(at, std::array::from_fn(|i| middle[i] - 2.0 * out[i]));
        } else {
            let tilt = [
                ("node", Value::Text(solid)),
                ("param", "rotation".into()),
                ("value", [30.0, 0.0, 20.0].into()),
            ];
            go(&mut bench.edit, "set_node_param", tilt);
            let (was, faces) = stands(&bench);
            assert!(dot(faces, out) < 0.9, "the face didn't tilt");
            let goes = unit([faces[1], -faces[0], 0.0]).unwrap().map(|x| 0.1 * x);
            // what leads out of the face doesn't count
            let by: V3 = std::array::from_fn(|i| goes[i] + 0.2 * faces[i]);
            go(&mut bench.edit, "move_on_face", [("by", by.into())]);
            let (at, still) = stands(&bench);
            near(at, std::array::from_fn(|i| was[i] + goes[i]));
            near(still, faces);
        }
    }
}

/// A screw is as large in the world as its size says, however the object is scaled, and the nut of a mirrored one is where it was put.
#[test]
fn hardware_is_as_large_in_any_object() {
    for scale in [1.0, -0.5] {
        let mut bench = Bench::new(
            "field_box",
            r#"{"size": [1, 1, 0.1]}"#,
            [scale, scale.abs(), scale.abs()],
        );
        for name in ["location", "rotation"] {
            bench.sets_object(name, [0.0; 3].into());
        }
        let all = [
            ("location", [0.0, 0.0, 0.05 * scale.abs()].into()),
            ("what", "screw".into()),
            ("size", "M10".into()),
            ("places", "[[0.1, 0.05], [-0.05, 0]]".into()),
        ];
        go(&mut bench.edit, "put_hardware", all);
        let shape = bench.shape();
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        let mut is = |x: f64, y: f64, over: f64| {
            let world = [x, y, 0.05 * scale.abs() + over];
            let own = [world[0] / scale, world[1] / scale.abs(), world[2] / scale.abs()];
            probe.value(own) < 0.0
        };
        // the head is 16 mm across and 10 high
        for (x, y) in [(0.1, 0.05), (-0.05, 0.0)] {
            assert!(is(x + 0.0079, y, 0.004) && !is(x + 0.0081, y, 0.004));
            assert!(is(x + 0.006, y, 0.0098) && !is(x + 0.006, y, 0.0102));
        }
        assert!(!is(-0.1, 0.05, 0.004));
    }
}

/// What is drawn on a face is picked right away. It is pulled out, in through the surface and out again, is the same face all the way, and
/// so are its edges. The rest of the face stays.
#[test]
fn a_drawn_face_is_pulled_through_the_surface() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 0.7, 0.4]}"#, [1.5; 3]);
    let all = handles(&bench.shape(), 5);
    let top = all
        .iter()
        .find(|r| r.handle.of.len() == 1 && r.handle.of[0].side == "+z");
    let place = bench.place();
    let top = anchor_of(&bench, top.unwrap());
    let turn = place.turn.map(|row| row.map(|x| x / 1.5));
    let cut = [
        ("objects", Value::List([Value::Text(bench.object.clone())].into())),
        ("location", place.point([0.1, -0.1, 0.2]).into()),
        ("rotation", orrastra_scene::Rotation::of(&turn).into()),
        ("on", Value::List([top.write()].into())),
        ("size", [0.3, 0.15].into()),
        ("turn", 30.0.into()),
        ("mode", "face".into()),
    ];
    go(&mut bench.edit, "draw_cut", cut);
    let [drawn] = &bench.edit.state.parts[..] else {
        panic!("one is picked")
    };
    let (drawn, twin) = (drawn.clone(), Twin::new(&bench.shape()));
    let Standing::Here(held) = twin.stands(&drawn.handle, drawn.on, drawn.rest) else {
        panic!("it is not there")
    };
    for k in 0..3 {
        let axes = drawn.axes.unwrap();
        let off = minus(axes[k], held.axes[k]);
        assert!(
            dot(off, off) < 1e-12 && (drawn.at[k] - held.at[k]).abs() < 1e-9,
            "{axes:?}"
        );
    }

    let mut high = 0.2;
    for far in [0.15, -0.3, 0.15, -0.0015, 0.0045] {
        let held = now(&Twin::new(&bench.shape()), &held).unwrap();
        bench.pull(&[&held], ("distance", far.into())).unwrap();
        high += far / 1.5;
        let p = [0.1, -0.1, high];
        let found = Twin::new(&bench.shape()).face_at(p, 1e-6).unwrap();
        assert_eq!(found.handle, drawn.handle, "{far}");
        assert!(dot(minus(found.at, p), minus(found.at, p)) < 1e-18);
        let beside = Twin::new(&bench.shape()).face_at([-0.3, -0.1, 0.2], 1e-6).unwrap();
        assert_eq!(beside.handle, top.handle);
    }

    // flat again, its outline goes with the hand too
    let held = now(&Twin::new(&bench.shape()), &held).unwrap();
    bench.pull(&[&held], ("distance", (1.5 * (0.2 - high)).into())).unwrap();
    assert_eq!(bench.setting("height").number(), Some(0.0));
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let side = handles(&bench.shape(), 8);
    let side = side.iter().find(|r| {
        let names: Vec<_> = r.handle.of.iter().map(|f| f.side.as_str()).collect();
        names == ["+x", "+z"] && r.handle.of.iter().all(|f| f.by == drawn.handle.of[0].by)
    });
    let out = place.way([0.15 * cos / 1.5, 0.15 * sin / 1.5, 0.0]);
    bench
        .pull(&[side.expect("its edge is there")], ("by", out.into()))
        .unwrap();
    let [wide, tall] = bench.setting("size").numbers::<2>().unwrap();
    assert!((wide - 0.3).abs() < 1e-9 && (tall - 0.1).abs() < 1e-9, "{wide} {tall}");
}

fn anchor_of(bench: &Bench, r: &Reached) -> Anchor {
    Anchor {
        object: Some(bench.object.clone()),
        handle: r.handle.clone(),
        on: r.on,
        rest: r.rest,
        at: r.at,
        axes: Some(r.axes),
        out: (r.out.len() == 1).then(|| r.out[0]),
    }
}

/// A hand's place on a round wall comes from the view, a hair off, and so does the way out of it. Once the drawn face lay beside the wall
/// then, where nothing could pick or pull it.
#[test]
fn a_face_drawn_on_a_round_wall_is_pulled() {
    let mut bench = Bench::new("field_cylinder", r#"{"radius": 0.25, "height": 1}"#, [1.0; 3]);
    let all = handles(&bench.shape(), 5);
    let is = |r: &&Reached| r.handle.kind == HandleKind::Face && r.handle.of[0].side == "wall";
    let wall = all.iter().find(is).unwrap();
    let place = bench.place();
    let (out, up) = (place.way(wall.out[0]), place.way(wall.axes[2]));
    let out = unit([0, 1, 2].map(|i| out[i] + 3e-5 * up[i])).unwrap();
    let up = unit([0, 1, 2].map(|i| up[i] - 3e-5 * out[i])).unwrap();
    let round: V3 = std::array::from_fn(|i| {
        let (a, b) = ((i + 1) % 3, (i + 2) % 3);
        up[a] * out[b] - up[b] * out[a]
    });
    let pressed = place.point(wall.at);
    let cut = [
        ("objects", Value::List([Value::Text(bench.object.clone())].into())),
        (
            "location",
            [0, 1, 2].map(|i| pressed[i] + 0.09 * (round[i] + up[i])).into(),
        ),
        ("rotation", Rotation::of(&flipped(&[round, up, out])).into()),
        ("on", Value::List([anchor_of(&bench, wall).write()].into())),
        ("size", [0.2, 0.15].into()),
        ("mode", "face".into()),
    ];
    go(&mut bench.edit, "draw_cut", cut);
    let drawn = bench.edit.state.parts[0].clone();
    let there = |bench: &Bench| match Twin::new(&bench.shape()).stands(&drawn.handle, drawn.on, drawn.rest) {
        Standing::Here(held) => held,
        _ => panic!("it is not there"),
    };
    let far = |p: V3| p[0].hypot(p[1]);
    let held = there(&bench);
    assert!((far(held.at) - 0.25).abs() < 1e-9);
    bench.pull(&[&held], ("distance", 0.05.into())).unwrap();
    let pulled = Twin::new(&bench.shape()).face_at([0, 1, 2].map(|i| held.at[i] + 0.05 * held.out[0][i]), 1e-6);
    let pulled = pulled.unwrap();
    assert_eq!(pulled.handle, drawn.handle);
    assert!((far(pulled.at) - 0.3).abs() < 1e-6, "{:?}", pulled.at);
}

/// A script that says only where on the face its screws are gets them on top. Once they were down at the middle of the world.
#[test]
fn a_screw_put_nowhere_is_on_top() {
    let mut bench = Bench::new("field_box", r#"{"size": [1, 1, 0.4]}"#, [1.0; 3]);
    let world = bench.place();
    let put = |places: &str| {
        [
            ("rotation", Rotation::of(&world.turn).into()),
            ("places", places.into()),
            ("what", "screw".into()),
            ("size", "M24".into()),
        ]
    };
    let wrong = args(put("[[0, -0.4, 1]]"));
    let wrong = change(
        &mut bench.edit,
        "put_hardware",
        &command("put_hardware").unwrap().ready(&wrong),
    );
    assert!(wrong.unwrap_err().to_string().contains("two numbers"));
    go(&mut bench.edit, "put_hardware", put("[[0, -0.4]]"));
    let (shape, over) = (bench.shape(), [0.0, -0.4, 0.201]);
    assert!(Gauge::new(&shape).probe().value(over) < 0.0);
    // and its head, 36 mm wide and 24 high, is all that it gets larger by
    let [low, high] = Gauge::new(&shape).told();
    assert!((high[2] - 0.224).abs() < 1e-3, "{high:?}");
    for k in 0..2 {
        assert!((high[k] - low[k] - 1.0).abs() < 1e-9, "{low:?} {high:?}");
    }
}
