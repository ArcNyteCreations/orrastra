// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the work plane lies by what is picked.

use orrastra_field::HandleKind::{self, Edge, Face, Point};
use orrastra_scene::{V3, minus, unit};
use orrastra_tools::plane::{Side, by_parts};

const X: V3 = [1.0, 0.0, 0.0];
const Y: V3 = [0.0, 1.0, 0.0];
const Z: V3 = [0.0, 0.0, 1.0];

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn side(kind: HandleKind, at: V3, out: Option<V3>, along: Option<V3>) -> Side {
    let one = |v: V3| unit(v).unwrap();
    Side {
        kind,
        at,
        out: out.map(one),
        along: along.map(one),
    }
}

/// How far a place is from the plane by these picks, and how much a way leans out of it.
fn off(picks: &[Side], at: V3, way: V3) -> [f64; 2] {
    let (zero, turn) = by_parts(picks).unwrap();
    let out = turn.map(|row| row[2]);
    [dot(minus(at, zero), out), dot(out, way)]
}

#[test]
fn a_work_plane_goes_halfway_square_and_through() {
    let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|i| (a[i] - b[i]).abs() < 1e-12);
    // two sides across from each other
    let across = [
        side(Face, [2.0, 7.0, 1.0], Some(X), Some(Y)),
        side(Face, [-1.0, 3.0, 5.0], Some([-1.0, 0.0, 0.0]), Some(Y)),
    ];
    assert!(near(off(&across, [0.5, 9.0, -4.0], Y), [0.0; 2]));
    assert!(near(off(&across, [0.5, 0.0, 0.0], Z), [0.0; 2]));
    // two sides of a wedge: any place in the plane is as far from one as from the other
    let (n, m) = (unit([1.0, 0.0, 0.4]).unwrap(), unit([-1.0, 0.0, 0.9]).unwrap());
    let (a, b) = ([2.0, 1.0, 1.0], [-1.0, 4.0, 0.5]);
    let wedge = [side(Face, a, Some(n), None), side(Face, b, Some(m), None)];
    let (zero, turn) = by_parts(&wedge).unwrap();
    for (x, y) in [(0.0, 0.0), (3.0, -1.0), (-2.0, 5.0)] {
        let p: V3 = std::array::from_fn(|i| zero[i] + turn[i][0] * x + turn[i][1] * y);
        assert!((dot(minus(p, a), n) - dot(minus(p, b), m)).abs() < 1e-12);
    }
    // a face and an edge: square to the one, with the other in it
    let edge = side(Edge, [0.3, 0.2, 1.0], Some([1.0, 0.0, 1.0]), Some([1.0, 2.0, 0.0]));
    let square = [side(Face, [0.0, 0.0, 1.0], Some(Z), Some(X)), edge];
    assert!(near(off(&square, [1.3, 2.2, 1.0], Z), [0.0; 2]));
    // three points, and an edge with a point
    let points = [[0.0, 0.0, 1.0], [1.0, 0.0, 2.0], [0.0, 1.0, 3.0]].map(|at| side(Point, at, None, None));
    assert!(near(off(&points, [1.0, 1.0, 4.0], [1.0, -1.0, -1.0]), [0.0; 2]));
    let through = [edge, points[1]];
    assert!(near(off(&through, [1.3, 2.2, 1.0], [0.7, -0.2, 1.0]), [0.0; 2]));
    // what fits many planes is said, not guessed
    let up = side(Edge, [0.3, 0.2, 1.0], Some(X), Some(Z));
    assert!(by_parts(&[square[0], up]).is_err());
    assert!(by_parts(&[points[0], points[0]]).is_err());
    assert!(by_parts(&[]).is_err());
}
