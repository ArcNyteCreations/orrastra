// SPDX-License-Identifier: GPL-3.0-or-later
//! Whatever a tool moves is where the dot was shown, to the last digit, also when all of it is turned and sized unevenly.

use std::sync::Arc;

use orrastra_core::{Args, Ask, Camera, Edit, Pivot, Pointer, State, Target, Targets, change, command, commands};
use orrastra_field::{Bend, Contour, Ends, Lean, Pulled, Shape, ShapeKind, Twin};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, V3, Value, after, flipped, minus, plus, sized, turned};
use orrastra_tools::{Around, Drag, End, Follows, Guide, Hold, Input, Landing, Lock, Search, Tool, tool};

const HALF: V3 = [0.2, 0.13, 0.04];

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

fn far(a: V3, b: V3) -> f64 {
    dot(minus(a, b), minus(a, b)).sqrt()
}

/// A plate to land on.
fn plate() -> Arc<Shape> {
    let none = Bend::default();
    let plate = Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline: Contour::Box,
        half: [HALF[0], HALF[1]],
        tall: HALF[2],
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
    };
    Shape::new(ShapeKind::Pulled(plate), &"plate".into())
}

/// Turned, sized unevenly and slanted by a parent of its own.
fn place() -> Matrix {
    let own = after(&turned([20.0, -35.0, 50.0]), &sized([1.5, 0.4, 2.2]));
    Matrix {
        turn: after(&after(&turned([0.0, 25.0, 0.0]), &sized([1.0, 1.3, 0.8])), &own),
        at: [1.37, -0.61, 0.83],
    }
}

fn camera() -> Camera {
    Camera {
        target: place().at,
        distance: 6.0,
        ..Camera::FIRST
    }
}

fn pointer(camera: &Camera, p: V3, off: f64) -> Pointer {
    let [x, y, _] = camera.place(p);
    Pointer {
        at: [x + off, y],
        ..Pointer::default()
    }
}

/// What a pointer a few points beside a place lands on.
fn landing(camera: &Camera, on: V3, to: &[Target], from: Option<V3>) -> Landing {
    let point = 2.0 / 900.0;
    let search = Search {
        camera,
        at: pointer(camera, on, 3.0 * point).at,
        point,
        reach: 12.0,
        to: Targets::of(to),
        from,
        planes: &[],
    };
    let found = search.of_shape(&Twin::new(&plate()), &place(), &"plate".into());
    let all = search.sorted(found.near.into_iter().chain(found.known));
    all.into_iter().next().unwrap_or_else(|| panic!("nothing at {on:?}"))
}

/// A cube that is turned and sized, on a parent that is so too.
fn scene() -> State {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", []);
    go(&mut edit, "rotate", [("by", [10.0, 20.0, 30.0].into())]);
    go(&mut edit, "scale", [("by", [0.7, 1.4, 0.9].into())]);
    let parent = edit.state.picked[0].clone();
    go(&mut edit, "add_cube", []);
    let child = edit.state.picked[0].clone();
    go(&mut edit, "move", [("by", [0.4, -0.3, 0.2].into())]);
    go(&mut edit, "rotate", [("by", [-40.0, 15.0, 65.0].into())]);
    go(&mut edit, "scale", [("by", [0.31, 0.12, 0.23].into())]);
    let both = [&child, &parent].map(|id| Value::Text(id.clone()));
    go(
        &mut edit,
        "select",
        [("objects", Value::List(both.into())), ("how", "new".into())],
    );
    go(&mut edit, "parent", []);
    let one = [("objects", Value::Text(child)), ("how", "new".into())];
    go(&mut edit, "select", one);
    edit.state
}

/// The corners of what is picked. The cube is two meters wide before its sizes.
fn corners(state: &State) -> Vec<V3> {
    let mut places = places(&state.scene, Time::default());
    let frame = places.frame(&state.picked[0]).unwrap();
    let corner = |i: usize| std::array::from_fn(|k| if i >> k & 1 == 0 { -1.0 } else { 1.0 });
    (0..8).map(|i| frame.point(corner(i))).collect()
}

/// Places that go along with what the tool moves: corners of the thing, or the ends of the axes of its origin, which has no size.
fn carried(tool: &Tool, state: &State) -> Vec<V3> {
    if !tool.command.id.ends_with("_origin") {
        return corners(state);
    }
    let frame = places(&state.scene, Time::default()).frame(&state.picked[0]).unwrap();
    let axes = frame.apart().unwrap().0;
    let end = |i: usize| std::array::from_fn(|k| frame.at[k] + 0.4 * axes[k][i]);
    (0..3).map(end).collect()
}

/// Every tool with this look at its axes, held where the first corner is.
fn begin(tool: &Arc<Tool>, state: &State, camera: &Camera, set: impl Fn(&mut orrastra_core::Handling)) -> Use {
    let mut handling = orrastra_core::Handling::default();
    let snapping = &mut handling.snapping;
    (snapping.on, snapping.moves, snapping.turns, snapping.sizes) = (true, true, true, true);
    set(&mut handling);
    let around = Around {
        view: flipped(&camera.axes()),
        corners: carried(tool, state),
        ..Around::default()
    };
    let hold = Hold::of_objects(state, Time::default(), &state.picked, tool, handling, around).unwrap();
    let from = pointer(camera, carried(tool, state)[0], 0.0);
    let mut drag = Drag::new(tool.clone(), hold, &Default::default(), 1, camera, from);
    let ask = drag.first();
    Use { drag, ask }
}

/// A tool, and the last command it gave.
struct Use {
    drag: Drag,
    ask: Option<Ask>,
}

impl Use {
    fn take(&mut self, input: Input, camera: &Camera) -> Option<End> {
        let told = self.drag.take(input, camera);
        self.ask = told.ask.or(self.ask.take());
        told.end
    }

    /// The first corner after what the tool does.
    fn moved(&self, state: &State) -> V3 {
        self.all_moved(state)[0]
    }

    fn all_moved(&self, state: &State) -> Vec<V3> {
        carried(self.drag.tool(), &self.after(state))
    }

    fn after(&self, state: &State) -> State {
        let ask = self.ask.as_ref().expect("it asked for something");
        let mut edit = Edit::new(state.clone());
        let args = command(&ask.id).unwrap().ready(&ask.args);
        change(&mut edit, &ask.id, &args).unwrap_or_else(|e| panic!("{}: {e:#}", ask.id));
        edit.state
    }
}

/// All that take whole objects. What takes faces goes along the face, not to a place, what repeats steps moves no corner, and what
/// moves a part of a sculpt asks for a mask.
fn tools() -> Vec<Arc<Tool>> {
    let of_part = |id: &str| ["parts", "nodes"].contains(&id);
    let whole = commands().iter().filter(|c| !c.inputs.iter().any(|i| of_part(&i.id)));
    let whole = whole.filter(|c| !c.id.starts_with("sculpt_"));
    whole.filter_map(|c| tool(c.id)).collect()
}

#[test]
fn every_tool_lands_where_the_dot_is() {
    let (camera, state) = (camera(), scene());
    let place = place();
    let corner = place.point([HALF[0], -HALF[1], HALF[2]]);
    let to = landing(&camera, corner, &[Target::Point, Target::Edge], None);
    assert!(to.target == Target::Point && far(to.at, corner) < 1e-12, "{to:?}");
    let all = tools();
    assert!(all.len() >= 5);
    // how far the hand is from an edge is no place to land on
    let lands = |tool: &Arc<Tool>| tool.numbers.iter().all(|n| !matches!(n.follows, Follows::Away));
    // a mirror is no object, and a section moves a ring of it: its corners stay
    let lands = |tool: &Arc<Tool>| lands(tool) && !matches!(tool.id, "move_mirror" | "add_section");
    for tool in all.into_iter().filter(lands) {
        let name = tool.command.id;
        for number in &tool.numbers {
            // all go through the same part, but for what the wheel turns
            assert!(
                !matches!(number.follows, Follows::Wheel) || tool.numbers.len() > 1,
                "{name}"
            );
        }
        let mut drag = begin(&tool, &state, &camera, |_| {});
        let held = carried(&tool, &state)[0];
        let middle = drag.drag.seeks().unwrap_or_else(|| panic!("{name} does not snap")).1;
        drag.take(Input::Base(held), &camera);
        let shown = |drag: &Use| {
            let guides = drag.drag.guides();
            guides.iter().any(|g| *g == Guide::Landing(to.clone()))
        };
        // Shift does not blur it, and Ctrl leaves it out
        for (steps, fine) in [(false, false), (false, true), (true, false), (true, true)] {
            let pointer = Pointer {
                steps,
                fine,
                ..pointer(&camera, corner, 3e-3)
            };
            drag.take(Input::Pointer(pointer), &camera);
            drag.take(Input::Snap(Some(to.clone())), &camera);
            assert_eq!(shown(&drag), !steps, "{name}");
            let now = drag.moved(&state);
            let off = match tool.numbers[0].follows {
                Follows::Place => far(now, corner),
                Follows::Turn => {
                    // about the axis that points to the person: as far round as the dot
                    let about = (0..3)
                        .max_by(|a, b| {
                            let much = |i: &usize| camera.axes()[2][*i].abs();
                            much(a).total_cmp(&much(b))
                        })
                        .unwrap();
                    let flat = |p: V3| {
                        let p = minus(p, middle);
                        [p[(about + 1) % 3], p[(about + 2) % 3]]
                    };
                    let ([a, b], [c, d]) = (flat(now), flat(corner));
                    assert!(steps || a * c + b * d > 0.0);
                    (a * d - b * c) / a.hypot(b) / c.hypot(d)
                }
                Follows::Times => far(now, middle) - far(corner, middle),
                other => panic!("say here where {other:?} lands"),
            };
            if steps {
                assert!(off.abs() > 1e-6, "{name} still lands with Ctrl");
            } else {
                assert!(off.abs() < 1e-12, "{name} is {off:e} beside the dot");
            }
        }
        let end = drag.take(Input::GiveUp, &camera);
        match end {
            Some(End::GivenUp(1)) => {}
            Some(End::Left) if tool.leaves => {
                let left = drag.moved(&state);
                assert!(far(left, held) < 1e-12, "{name} left it elsewhere");
            }
            other => panic!("{name}: {other:?}"),
        }
    }
}

/// Turned and sized with "Closest", a corner lands on the dot, wherever the hand has hold of it. With a number typed nothing lands.
#[test]
fn without_a_base_the_nearest_corner_lands() {
    let (camera, state) = (camera(), scene());
    let place = place();
    let on = place.point([HALF[0], -HALF[1], HALF[2]]);
    let to = landing(&camera, on, &[Target::Point], None);
    for id in ["rotate", "scale"] {
        let mut drag = begin(&tool(id).unwrap(), &state, &camera, |_| {});
        let middle = drag.drag.seeks().unwrap().1;
        // it began in the middle of an edge
        let [a, b] = [corners(&state)[0], corners(&state)[1]];
        let from = pointer(&camera, plus(a, b).map(|x| x / 2.0), 0.0);
        drag.take(Input::Here(from), &camera);
        drag.take(Input::Pointer(pointer(&camera, on, 3e-3)), &camera);
        let by_hand = drag.all_moved(&state);
        drag.take(Input::Snap(Some(to.clone())), &camera);
        // turned: in the plane it turns in, seen from the middle. Sized: as far from the middle
        let about = (0..3).max_by(|a, b| {
            let much = |i: &usize| camera.axes()[2][*i].abs();
            much(a).total_cmp(&much(b))
        });
        let off = |p: V3| {
            let [p, to] = [p, on].map(|p| minus(p, middle));
            if id == "scale" {
                return (dot(p, p).sqrt() - dot(to, to).sqrt()).abs();
            }
            let i = about.unwrap();
            let [a, b, c, d] = [p[(i + 1) % 3], p[(i + 2) % 3], to[(i + 1) % 3], to[(i + 2) % 3]];
            (a * d - b * c).atan2(a * c + b * d).abs()
        };
        let nearest = (0..8).min_by(|a, b| far(by_hand[*a], on).total_cmp(&far(by_hand[*b], on)));
        let landed = drag.all_moved(&state)[nearest.unwrap()];
        assert!(off(landed) < 1e-9, "{id}: {:e} beside the dot", off(landed));
        let lands = |drag: &Use| drag.drag.guides().iter().any(|g| matches!(g, Guide::Landing(_)));
        assert!(lands(&drag));
        drag.take(Input::Typed(0, Some(2.0)), &camera);
        assert!(!lands(&drag), "{id}: the dot stays while a number is typed");
    }
}

/// What turns to stand on a face says how far its origin went, not how far the tool moved it.
#[test]
fn numbers_say_how_far_it_went() {
    let (camera, state) = (camera(), scene());
    let on = place().point([0.0, 0.0, HALF[2]]);
    let to = landing(&camera, on, &[Target::Face], None);
    assert!(to.out.is_some());
    let stood = |state: &State| {
        places(&state.scene, Time::default())
            .frame(&state.picked[0])
            .unwrap()
            .at
    };
    for lock in [None, Some(Lock::Plane(2))] {
        let mut drag = begin(&tool("move").unwrap(), &state, &camera, |h| {
            (h.snapping.align, h.pivot) = (true, Pivot::Active);
        });
        lock.map(|lock| drag.take(Input::Lock(lock), &camera));
        drag.take(Input::Base(corners(&state)[0]), &camera);
        drag.take(Input::Pointer(pointer(&camera, on, 3e-3)), &camera);
        drag.take(Input::Snap(Some(to.clone())), &camera);
        let went = minus(stood(&drag.after(&state)), stood(&state));
        let (said, by) = (drag.drag.went(0), drag.drag.numbers(0));
        for (_, i) in drag.drag.slots() {
            assert!((said[i] - went[i]).abs() < 1e-9, "{lock:?}: {said:?} is not {went:?}");
        }
        assert!((0..3).any(|i| (said[i] - by[i]).abs() > 1e-3), "the turn moved nothing");
    }
}

#[test]
fn a_locked_axis_and_a_place_to_land_on_hold_together() {
    use orrastra_core::Axes;
    let (camera, state) = (camera(), scene());
    let corner = place().point([HALF[0], -HALF[1], HALF[2]]);
    let to = landing(&camera, corner, &[Target::Point], None);
    let held = corners(&state)[0];
    let (own, stood) = {
        let mut places = places(&state.scene, Time::default());
        let frame = places.frame(&state.picked[0]).unwrap();
        (frame.apart().unwrap().0, frame.at)
    };
    for axes in [Axes::Global, Axes::Local, Axes::View, Axes::Parent] {
        for i in 0..3 {
            for lock in [Lock::Axis(i), Lock::Plane(i)] {
                for id in ["move", "scale"] {
                    let tool = tool(id).unwrap();
                    let mut drag = begin(&tool, &state, &camera, |h| (h.axes, h.pivot) = (axes, Pivot::Active));
                    drag.take(Input::Lock(lock), &camera);
                    drag.take(Input::Base(held), &camera);
                    drag.take(Input::Pointer(pointer(&camera, corner, 3e-3)), &camera);
                    drag.take(Input::Snap(Some(to.clone())), &camera);
                    let axis = drag.drag.guides().into_iter().find_map(|g| match g {
                        Guide::Axis { way, axis, .. } if axis == i || lock == Lock::Plane(i) => Some((way, axis)),
                        _ => None,
                    });
                    let (way, axis) = axis.unwrap();
                    let now = drag.moved(&state);
                    let say = format!("{id} {axes:?} {lock:?}");
                    if id == "scale" {
                        if axes == Axes::Parent && far(way, own.map(|r| r[axis])) > 1e-6 {
                            continue; // of a slanted one see the corners of places.rs
                        }
                        let along = |p: V3| dot(minus(p, stood), way);
                        if lock == Lock::Axis(i) {
                            assert!((along(now) - along(corner)).abs() < 1e-11, "{say}");
                        }
                        continue;
                    }
                    let by = minus(now, held);
                    // it is level with the dot along the free axes, and went no other way
                    assert!((dot(by, way) - dot(minus(corner, held), way)).abs() < 1e-12, "{say}");
                    if lock == Lock::Axis(i) {
                        let along = way.map(|x| x * dot(by, way));
                        assert!(far(by, along) < 1e-12, "{say} left its axis");
                    }
                }
            }
        }
    }
    // about a point elsewhere its origin goes along the world's axis and the rest along its own: as near to the dot as that comes
    let scale = tool("scale").unwrap();
    let mut drag = begin(&scale, &state, &camera, |h| h.pivot = Pivot::Cursor);
    drag.take(Input::Lock(Lock::Axis(0)), &camera);
    drag.take(Input::Base(held), &camera);
    drag.take(Input::Pointer(pointer(&camera, corner, 3e-3)), &camera);
    drag.take(Input::Snap(Some(to)), &camera);
    let now = drag.moved(&state);
    assert!(far(now, held) > 1e-3 && dot(minus(corner, now), minus(now, held)).abs() < 1e-12);
}

#[test]
fn land_between_counts_each_place_once() {
    let (camera, state) = (camera(), scene());
    let place = place();
    let spots = [1.0, -1.0].map(|side| place.point([side * HALF[0], -HALF[1], HALF[2]]));
    let [one, two] = spots.map(|at| landing(&camera, at, &[Target::Point], None));
    let held = corners(&state)[0];
    let mut drag = begin(&tool("move").unwrap(), &state, &camera, |_| {});
    drag.take(Input::Base(held), &camera);
    for to in [one, two] {
        drag.take(Input::Snap(Some(to)), &camera);
        drag.take(Input::Add, &camera);
    }
    // the click comes while the pointer is still on the second one
    let middle = std::array::from_fn(|i| 0.5 * (spots[0][i] + spots[1][i]));
    assert!(far(drag.moved(&state), middle) < 1e-12);
}

#[test]
fn what_stands_on_a_face_stands_on_it() {
    let camera = camera();
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", []);
    go(&mut edit, "rotate", [("by", [10.0, 20.0, 30.0].into())]);
    let state = edit.state;
    // a face that leans, beside the cube
    let place = place();
    let corner = place.point([HALF[0], -HALF[1], HALF[2]]);
    let out = [0.6, 0.0, 0.8];
    let to = Landing {
        target: Target::Face,
        out: Some(out),
        ..landing(&camera, corner, &[Target::Point], None)
    };
    let tool = tool("move").unwrap();
    let mut drag = begin(&tool, &state, &camera, |h| h.snapping.align = true);
    drag.take(Input::Snap(Some(to.clone())), &camera);
    let above: Vec<f64> = drag
        .all_moved(&state)
        .iter()
        .map(|c| dot(minus(*c, to.at), out))
        .collect();
    let low = above.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(
        low.abs() < 1e-9 && above.iter().filter(|a| a.abs() < 1e-9).count() == 4,
        "{above:?}"
    );
    // the step says where the origin went, as the label at the mouse does
    let went = drag.drag.went(0);
    let after = drag.after(&state);
    let origin = |state: &State| {
        places(&state.scene, Time::default())
            .frame(&state.picked[0])
            .unwrap()
            .at
    };
    let moved = minus(origin(&after), origin(&state));
    assert!(far([went[0], went[1], went[2]], moved) < 1e-9, "{went:?} {moved:?}");
    let by = drag
        .ask
        .as_ref()
        .unwrap()
        .args
        .0
        .get("by")
        .unwrap()
        .list()
        .unwrap()
        .to_vec();
    let by: Vec<f64> = by.iter().map(|v| v.number().unwrap()).collect();
    assert!(far([by[0], by[1], by[2]], moved) < 1e-9, "{by:?} {moved:?}");
}

#[test]
fn all_kinds_of_places_are_found_where_they_are() {
    let camera = camera();
    let place = place();
    let [x, y, z] = HALF;
    let at = |p: V3| place.point(p);
    let edge = [at([x, -y, z]), at([x, y, z])];
    let is = |got: Landing, target: Target, want: V3| {
        assert_eq!(got.target, target);
        assert!(far(got.at, want) < 1e-12, "{target:?}: {:?} is not {want:?}", got.at);
    };
    let middle = at([x, 0.0, z]);
    is(
        landing(&camera, middle, &[Target::Middle, Target::Edge], None),
        Target::Middle,
        middle,
    );
    let top = at([0.0, 0.0, z]);
    is(
        landing(&camera, top, &[Target::FaceMiddle, Target::Face], None),
        Target::FaceMiddle,
        top,
    );
    // square to the edge as the world sees it, not as the shape does
    let line = minus(edge[1], edge[0]);
    let foot: V3 = std::array::from_fn(|i| edge[0][i] + 0.3 * line[i]);
    let out = minus(camera.eye(), foot);
    let off = dot(out, line) / dot(line, line);
    let from: V3 = std::array::from_fn(|i| foot[i] + 0.2 * (out[i] - off * line[i]));
    is(
        landing(&camera, foot, &[Target::Square, Target::Edge], Some(from)),
        Target::Square,
        foot,
    );
    // on the edge it is on its line, and the way out of a face is square to it though all is slanted
    let on = landing(&camera, foot, &[Target::Edge], None);
    let share = dot(minus(on.at, edge[0]), line) / dot(line, line);
    let there = plus(edge[0], line.map(|l| l * share));
    assert!(far(on.at, there) < 1e-12);
    let out = landing(&camera, at([0.05, 0.03, z]), &[Target::Face], None)
        .out
        .unwrap();
    for way in [place.way([1.0, 0.0, 0.0]), place.way([0.0, 1.0, 0.0])] {
        assert!(dot(out, way).abs() < 1e-12);
    }
}

/// Two cubes on the X axis of the world, the second a quarter turn about Z, sized along X with the axes that are usual.
#[test]
fn places_go_along_the_axis_and_sizes_along_each_own() {
    let mut edit = Edit::new(State::default());
    for (x, turn) in [(1.0, 0.0), (-1.0, 90.0)] {
        go(&mut edit, "add_cube", []);
        go(&mut edit, "move", [("by", [x, 0.0, 0.0].into())]);
        go(&mut edit, "rotate", [("by", [0.0, 0.0, turn].into())]);
    }
    go(&mut edit, "select_all", []);
    let (state, camera) = (edit.state, camera());
    let mut drag = begin(&tool("scale").unwrap(), &state, &camera, |_| {});
    drag.take(Input::Lock(Lock::Axis(0)), &camera);
    drag.take(Input::Typed(0, Some(2.0)), &camera);
    let ask = drag.ask.unwrap();
    let mut edit = Edit::new(state);
    change(&mut edit, "scale", &command("scale").unwrap().ready(&ask.args)).unwrap();
    let mut places = places(&edit.state.scene, Time::default());
    let mut stand: Vec<(f64, V3)> = (edit.state.picked.iter())
        .map(|id| {
            (
                places.frame(id).unwrap().at[0],
                edit.state.scene.objects().get(id).unwrap().transform().scale,
            )
        })
        .collect();
    stand.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(stand, [(-2.0, [2.0, 1.0, 1.0]), (2.0, [2.0, 1.0, 1.0])]);
}

/// The center of a rim lies in the plane of the rim, also when the pointer is on the wall below it, and in a slanted family.
#[test]
fn the_center_of_a_rim_faces_along_the_axis() {
    let round = Shape::new(
        ShapeKind::Pulled(Pulled {
            off: [0.0; 3],
            at: [0.0; 3],
            degrees: [0.0; 3],
            outline: Contour::Circle,
            half: [0.5, 0.5],
            tall: 0.4,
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
        }),
        &"round".into(),
    );
    let (place, camera) = (place(), camera());
    let square = |v: V3| orrastra_scene::unit(orrastra_scene::way(&flipped(&place.back().unwrap().turn), v)).unwrap();
    let mut seen = 0;
    for i in 0..24 {
        let (sin, cos) = (f64::from(i) * 0.2618).sin_cos();
        for (top, off) in [(0.4, 0.05), (0.4, -0.05), (-0.4, 0.05), (-0.4, -0.05)] {
            // a little above or below the rim
            let on = place.point([0.5 * cos, 0.5 * sin, top + off]);
            let point = 2.0 / 900.0;
            let search = Search {
                camera: &camera,
                at: pointer(&camera, on, 0.0).at,
                point,
                reach: 40.0,
                to: Targets::of(&[Target::Center]),
                from: None,
                planes: &[],
            };
            let found = search.of_shape(&Twin::new(&round), &place, &"round".into());
            let rims = [[0.0, 0.0, 0.4], [0.0, 0.0, -0.4]].map(|p| place.point(p));
            for center in found.known.iter().filter(|c| rims.iter().any(|r| far(*r, c.at) < 1e-6)) {
                seen += 1;
                let along = dot(center.out.unwrap(), square([0.0, 0.0, 1.0])).abs();
                assert!((along - 1.0).abs() < 1e-9, "{center:?}: {along}");
            }
        }
    }
    assert!(seen > 20, "{seen}");
}
