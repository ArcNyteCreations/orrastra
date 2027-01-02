// SPDX-License-Identifier: GPL-3.0-or-later
//! A line drawn on a face makes what is in it a face of its own, and the shape stays as it was.

use std::f64::consts::PI;
use std::sync::Arc;

use orrastra_field::{
    Bend, Change, Contour, Ends, Eye, Gauge, HandleKind, Kinds, Lean, Net, NetMaker, Operation, Pulled, Seam, SeamKind,
    Shape, ShapeKind, Standing, Twin, outline,
};

type P3 = [f64; 3];

fn bar(by: &str, outline: Contour, at: P3, half: [f64; 2], tall: f64, ends: Ends) -> Arc<Shape> {
    let none = Bend::default();
    let solid = Pulled {
        at,
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline,
        half,
        tall,
        corner: none,
        low: none,
        high: none,
        turn: 0.0,
        lean: Lean::default(),
        ends,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    };
    Shape::new(ShapeKind::Pulled(solid), &by.into())
}

fn plate() -> Arc<Shape> {
    bar("plate", Contour::Box, [0.0; 3], [0.2, 0.1], 0.02, Ends::Edged)
}

/// With a face drawn on the top of a plate.
fn drawn(a: Arc<Shape>, by: &str, outline: Contour, [x, y]: [f64; 2], half: [f64; 2]) -> Arc<Shape> {
    on(a, by, bar(by, outline, [x, y, 0.015], half, 0.005, Ends::Drawn))
}

fn on(a: Arc<Shape>, by: &str, face: Arc<Shape>) -> Arc<Shape> {
    let b = vec![face];
    let seam = Seam {
        kind: SeamKind::Drawn,
        size: 1e-10,
        steps: 0,
    };
    let how = Operation::Subtract;
    Shape::new(ShapeKind::Joined { a, b, how, seam }, &by.into())
}

fn net(shape: &Arc<Shape>) -> Net {
    let maker = NetMaker::new(&Arc::new(Twin::new(shape)));
    maker.join((0..maker.many()).map(|i| maker.piece(i)).collect())
}

fn name(net: &Net, face: u32) -> String {
    let face = &net.faces[face as usize].is.handle.of[0];
    format!("{} {}", face.by, face.side)
}

fn face(net: &Net, called: &str) -> u32 {
    let all = 0..net.faces.len() as u32;
    let found: Vec<u32> = all.filter(|i| name(net, *i) == called).collect();
    assert_eq!(found.len(), 1, "{called}");
    found[0]
}

#[test]
fn a_circle_splits_a_face_and_stays_a_circle() {
    let shape = drawn(plate(), "ring", Contour::Circle, [0.05, 0.0], [0.03; 2]);
    let (before, after) = (Gauge::new(&plate()), Gauge::new(&shape));
    for i in 0..500 {
        let p = [0.61803, 0.75488, 0.56984].map(|step: f64| (f64::from(i) * step).fract() - 0.5);
        let p = [0.6 * p[0], 0.4 * p[1], 0.1 * p[2]];
        assert_eq!(before.probe().value(p), after.probe().value(p));
    }

    let net = net(&shape);
    assert_eq!((net.faces.len(), net.edges.len(), net.points.len()), (7, 13, 8));
    let (inside, around) = (face(&net, "ring +z"), face(&net, "plate +z"));
    let round = PI * 0.03 * 0.03;
    let area = |face: u32| net.faces[face as usize].area.unwrap();
    assert!((area(inside) - round).abs() < 1e-4 * round, "{}", area(inside));
    assert!((area(around) - 0.08 + round).abs() < 1e-4 * round, "{}", area(around));
    assert!(net.faces[around as usize].flush.is_empty());
    let line = net.edges.iter().find(|e| e.closed).unwrap();
    assert_eq!(line.angle(), 0.0);
    assert_eq!(
        (line.faces.contains(&inside), line.faces.contains(&around)),
        (true, true)
    );
    let outline = net.outline(around, 1e-6, |p| p).unwrap();
    assert_eq!(outline.lines.len(), 2);

    // a hand gets each of them, and finds it again by its name
    let twin = Twin::new(&shape);
    let eye = Eye {
        from: [0.0, 0.0, 1.0],
        ahead: [0.0, 0.0, -1.0],
        right: [1000.0, 0.0, 0.0],
        up: [0.0, 1000.0, 0.0],
        flat: true,
    };
    let all = Kinds {
        points: true,
        edges: true,
        faces: true,
    };
    let at = |x: f64, y: f64| twin.under(&eye, [1000.0 * x, 1000.0 * y], 8.0, all);
    for (x, by) in [(0.05, "ring"), (-0.1, "plate")] {
        let found = at(x, 0.0);
        assert_eq!(found.len(), 1);
        assert_eq!((&*found[0].handle.of[0].by, &*found[0].handle.of[0].side), (by, "+z"));
        assert!(matches!(
            twin.stands(&found[0].handle, found[0].on, found[0].rest),
            Standing::Here(_)
        ));
    }
    let found = at(0.05, 0.03);
    assert_eq!(found[0].handle.kind, HandleKind::Edge, "{found:?}");
    let names: Vec<_> = found[0]
        .handle
        .of
        .iter()
        .map(|f| format!("{} {}", f.by, f.side))
        .collect();
    assert_eq!(names, ["ring +z", "ring wall"]);
    assert!(matches!(
        twin.stands(&found[0].handle, found[0].on, found[0].rest),
        Standing::Here(_)
    ));
    let course = twin.course(&found[0]);
    let center = course.center.expect("it is round");
    assert!((center[0] - 0.05).abs() < 1e-9 && center[1].abs() < 1e-9, "{center:?}");

    // the lines around both are what is made out of them
    let rims = |by: &str, x: f64| {
        let face = &at(x, 0.0)[0];
        assert_eq!(&*face.handle.of[0].by, by);
        twin.rims(&face.handle.of[0], face.rest, face.at, &[])
            .unwrap()
            .unwrap()
            .all
    };
    let inside = rims("ring", 0.05);
    assert_eq!(inside.len(), 1);
    assert!((inside[0].circle.unwrap().1 - 0.03).abs() < 1e-9);
    let around = rims("plate", -0.1);
    assert_eq!((around.len(), around[1].is_hole), (2, true));
    assert!((around[1].circle.unwrap().1 - 0.03).abs() < 1e-9);
}

#[test]
fn a_line_over_the_rim_and_one_over_another_end_where_they_should() {
    // over a corner of the plate: five points on top, where three were
    let corner = drawn(plate(), "one", Contour::Box, [0.2, 0.1], [0.05, 0.04]);
    let found = net(&corner);
    assert_eq!((found.faces.len(), found.edges.len(), found.points.len()), (7, 16, 11));
    let area = |net: &Net, called: &str| net.faces[face(net, called) as usize].area.unwrap();
    assert!((area(&found, "one +z") - 0.002).abs() < 1e-9);
    assert!((area(&found, "plate +z") - 0.078).abs() < 1e-9);
    // the later of two covers the earlier
    let both = drawn(corner, "two", Contour::Box, [0.15, 0.06], [0.02, 0.02]);
    let found = net(&both);
    assert!((area(&found, "two +z") - 0.0016).abs() < 1e-9);
    assert!((area(&found, "one +z") - 0.0016).abs() < 1e-9);
    assert!((area(&found, "plate +z") - 0.0768).abs() < 1e-9);
}

#[test]
fn the_line_around_it_shows_only_where_it_ends_in_the_face() {
    let long = |shape: &Arc<Shape>| -> f64 {
        let lines = shape.partings();
        assert!(lines.iter().all(|(_, out)| out[2] > 0.999_999));
        lines.iter().map(|([a, b], _)| (a[0] - b[0]).hypot(a[1] - b[1])).sum()
    };
    let ring = long(&drawn(plate(), "ring", Contour::Circle, [0.05, 0.0], [0.03; 2]));
    assert!((ring - 0.06 * PI).abs() < 1e-3, "{ring}");
    // over the corner of the plate two of its sides are left
    let corner = long(&drawn(plate(), "one", Contour::Box, [0.2, 0.1], [0.05, 0.04]));
    assert!((corner - 0.09).abs() < 1e-6, "{corner}");

    // what is round is shown round: a box with round corners, a frame, and a slot
    let with = |outline: Contour, half: [f64; 2], corner: f64, wall: f64| {
        let face = bar("one", outline, [0.0, 0.0, 0.015], half, 0.005, Ends::Drawn);
        let ShapeKind::Pulled(of) = &face.kind else {
            unreachable!()
        };
        let mut of = of.clone();
        (of.corner.size, of.wall) = (corner, wall);
        long(&on(plate(), "one", Shape::new(ShapeKind::Pulled(of), &"one".into())))
    };
    let all = [
        with(Contour::Box, [0.05, 0.04], 0.01, 0.0),
        with(Contour::Box, [0.05, 0.04], 0.01, 0.02),
        with(
            Contour::Drawn(vec![[-0.05, 0.0, 0.0], [0.05, 0.0, outline::LIFTED]]),
            [0.06, 0.01],
            0.01,
            0.0,
        ),
        with(
            Contour::Drawn(vec![[-0.05, 0.0, 0.0], [0.05, 0.0, 0.0], [0.0, 0.05, 0.0]]),
            [0.06; 2],
            0.0,
            0.0,
        ),
    ];
    let round = 0.36 - 0.08 + 0.02 * PI;
    let told = [
        round,
        round + 0.36 - 8.0 * 0.02,
        0.2 + 0.02 * PI,
        0.1 + 0.1 * 2f64.sqrt(),
    ];
    for (is, told) in all.into_iter().zip(told) {
        assert!((is - told).abs() < 2e-4, "{is} and not {told}");
    }
}

#[test]
fn an_offset_leaves_a_drawn_face_its_own() {
    let of = drawn(plate(), "ring", Contour::Circle, [0.05, 0.0], [0.03; 2]);
    for by in [0.005, -0.005, -0.009] {
        let change = Change::Offset(by);
        let gauge = Gauge::new(&Shape::new(
            ShapeKind::Changed { of: of.clone(), change },
            &"more".into(),
        ));
        let face = |x: f64, z: f64| gauge.probe().face([x, 0.0, z + by]).unwrap();
        assert_eq!(&*face(0.05, 0.02).by, "ring", "{by}");
        assert_eq!(&*face(0.077, 0.02).by, "ring", "{by}");
        assert_eq!(&*face(0.083, 0.02).by, "plate", "{by}");
        assert_eq!(face(0.05, -0.02 - 2.0 * by).side, "-z", "{by}");
    }
}

/// The edge of a drawn face ends at its corners. Once it lit up across the whole face below.
#[test]
fn an_edge_of_a_drawn_face_ends_at_its_corners() {
    let square = drawn(plate(), "one", Contour::Box, [0.0; 2], [0.05, 0.04]);
    let twin = Twin::new(&square);
    for (x, y, called, long) in [
        (0.05, 0.01, "+x", 0.08),
        (-0.05, -0.02, "-x", 0.08),
        (0.01, 0.04, "+y", 0.1),
    ] {
        let eye = Eye {
            from: [0.0, 0.0, 1.0],
            ahead: [0.0, 0.0, -1.0],
            right: [1000.0, 0.0, 0.0],
            up: [0.0, 1000.0, 0.0],
            flat: true,
        };
        let edges = Kinds {
            points: false,
            edges: true,
            faces: false,
        };
        let found = twin.under(&eye, [1000.0 * x, 1000.0 * y], 8.0, edges);
        let edge = &found[0];
        assert!(edge.handle.of.iter().any(|f| &*f.side == called), "{:?}", edge.handle);
        let line = twin.line(edge, 1e-4);
        let ends = [line[0], line[line.len() - 1]];
        let is = (ends[0][0] - ends[1][0]).hypot(ends[0][1] - ends[1][1]);
        assert!((is - long).abs() < 1e-5, "{called}: {is}, not {long}");
    }
}
