// SPDX-License-Identifier: GPL-3.0-or-later
//! The icons of windows, drawn in a square of 1 by 1 with its corner at 0.

use std::f64::consts::TAU;
use std::sync::OnceLock;

use super::sheets::{P2, rect, smaller};
use crate::shapes::text::area::Area;

/// An icon in a square of 1, and its name.
type Icon = (&'static str, fn() -> Area);

/// By the names that the setting of Window Icon has, in its order.
pub(super) const ICONS: [Icon; 27] = [
    ("heart", || {
        let top = bend([0.5, 0.74], [0.58, 0.95], [0.95, 0.95], [0.95, 0.62]);
        both([top, bend([0.95, 0.62], [0.95, 0.4], [0.7, 0.24], [0.5, 0.06])].concat())
    }),
    ("drop", || {
        let top = bend([0.5, 0.97], [0.55, 0.78], [0.82, 0.6], [0.82, 0.35]);
        both([top, bend([0.82, 0.35], [0.82, 0.15], [0.67, 0.04], [0.5, 0.04])].concat())
    }),
    ("bolt", || {
        area(&[
            [0.6, 1.0],
            [0.16, 0.46],
            [0.46, 0.46],
            [0.36, 0.0],
            [0.84, 0.58],
            [0.52, 0.58],
        ])
    }),
    ("flame", flame),
    ("star", || star(5, 0.5, 0.4, [0.5, 0.48])),
    ("sword", || {
        let blade = area(&[[0.44, 0.3], [0.56, 0.3], [0.56, 0.93], [0.5, 1.04], [0.44, 0.93]]);
        let blade = blade.without(&rect(0.492, 0.34, 0.508, 0.88));
        let hilt = all([
            rect(0.3, 0.22, 0.7, 0.285),
            rect(0.465, 0.02, 0.535, 0.22),
            disc(0.5, 0.0, 0.055),
        ]);
        turned(&blade.and(&hilt), -45.0)
    }),
    ("shield", || {
        let top = [
            vec![[0.5, 0.97]],
            bend([0.5, 0.97], [0.62, 0.88], [0.78, 0.84], [0.9, 0.84]),
        ];
        let side = bend([0.9, 0.84], [0.92, 0.5], [0.82, 0.18], [0.5, 0.03]);
        let out = both([top.concat(), side].concat());
        let inner = smaller(&out, 0.1);
        let half = smaller(&inner, 0.05).within(&rect(0.5, 0.0, 1.0, 1.0));
        out.without(&inner).and(&half)
    }),
    ("skull", || {
        let jaw = smaller(&rect(0.28, 0.1, 0.72, 0.45), 0.05).grown(0.05, 32);
        let teeth = [0.41, 0.565, 0.4875].map(|x| rect(x, 0.08, x + 0.025, 0.24));
        disc(0.5, 0.6, 0.38)
            .and(&jaw)
            .without(&disc(0.355, 0.52, 0.105).and(&disc(0.645, 0.52, 0.105)))
            .without(&area(&[[0.5, 0.42], [0.455, 0.32], [0.545, 0.32]]))
            .without(&all(teeth))
    }),
    ("gem", || {
        let out = area(&[[0.27, 0.86], [0.73, 0.86], [0.97, 0.6], [0.5, 0.06], [0.03, 0.6]]);
        let lines = [
            bar([0.03, 0.6], [0.97, 0.6], 0.035),
            bar([0.33, 0.6], [0.5, 0.06], 0.03),
            bar([0.67, 0.6], [0.5, 0.06], 0.03),
            bar([0.33, 0.6], [0.42, 0.88], 0.03),
            bar([0.67, 0.6], [0.58, 0.88], 0.03),
        ];
        out.without(&all(lines))
    }),
    ("coin", || {
        let inner = disc(0.5, 0.5, 0.33).without(&star(4, 0.22, 0.35, [0.5, 0.5]));
        circle(0.46, 0.39).and(&inner)
    }),
    ("potion", || {
        let glass = all([
            disc(0.5, 0.36, 0.33),
            rect(0.4, 0.6, 0.6, 0.86),
            rect(0.33, 0.84, 0.67, 0.93),
        ]);
        let drink = disc(0.5, 0.36, 0.225).within(&rect(0.0, 0.0, 1.0, 0.42));
        let room = disc(0.5, 0.36, 0.265)
            .and(&rect(0.455, 0.6, 0.545, 0.8))
            .without(&drink);
        glass.without(&room).and(&disc(0.58, 0.52, 0.035))
    }),
    ("book", || {
        let top = bend([0.53, 0.8], [0.65, 0.9], [0.82, 0.9], [0.97, 0.84]);
        let foot = bend([0.97, 0.2], [0.82, 0.26], [0.65, 0.25], [0.53, 0.14]);
        let page = area(&[top, vec![[0.97, 0.84]], foot, vec![[0.53, 0.14]]].concat());
        let lines = [0.7, 0.56, 0.42].map(|y| bar([0.61, y], [0.89, y + 0.03], 0.035));
        let page = page.without(&all(lines));
        page.and(&page.put(|[x, y]| [1.0 - x, y]))
    }),
    ("eye", || {
        let top = bend([0.02, 0.5], [0.25, 0.86], [0.75, 0.86], [0.98, 0.5]);
        let lid = area(&[top, bend([0.98, 0.5], [0.75, 0.14], [0.25, 0.14], [0.02, 0.5])].concat());
        let pupil = disc(0.5, 0.5, 0.15).without(&disc(0.56, 0.56, 0.05));
        lid.without(&disc(0.5, 0.5, 0.215)).and(&pupil)
    }),
    ("crown", || {
        let points = [
            [0.12, 0.26],
            [0.05, 0.75],
            [0.3, 0.5],
            [0.5, 0.88],
            [0.7, 0.5],
            [0.95, 0.75],
            [0.88, 0.26],
        ];
        let balls = all([disc(0.05, 0.78, 0.05), disc(0.5, 0.91, 0.055), disc(0.95, 0.78, 0.05)]);
        area(&points).and(&rect(0.12, 0.1, 0.88, 0.2)).and(&balls)
    }),
    ("key", || {
        let head = disc(0.27, 0.5, 0.23).without(&disc(0.27, 0.5, 0.12));
        let stem = all([
            rect(0.48, 0.455, 0.98, 0.545),
            rect(0.75, 0.3, 0.82, 0.46),
            rect(0.88, 0.33, 0.95, 0.46),
        ]);
        turned(&head.and(&stem), 45.0)
    }),
    ("lock", || {
        let bow = disc(0.5, 0.6, 0.27).without(&disc(0.5, 0.6, 0.17));
        let bow = bow.within(&rect(0.0, 0.6, 1.0, 1.0));
        let legs = rect(0.23, 0.45, 0.33, 0.6).and(&rect(0.67, 0.45, 0.77, 0.6));
        let body = smaller(&rect(0.13, 0.06, 0.87, 0.52), 0.05).grown(0.05, 32);
        let hole = disc(0.5, 0.32, 0.07).and(&rect(0.47, 0.16, 0.53, 0.32));
        bow.and(&legs).and(&body).without(&hole)
    }),
    ("hourglass", || {
        let glass = area(&[
            [0.2, 0.88],
            [0.8, 0.88],
            [0.55, 0.5],
            [0.8, 0.12],
            [0.2, 0.12],
            [0.45, 0.5],
        ]);
        let hole = smaller(&glass, 0.055);
        let sand = hole.within(&rect(0.0, 0.12, 1.0, 0.3).and(&rect(0.0, 0.5, 1.0, 0.72)));
        let ends = rect(0.12, 0.88, 0.88, 0.97).and(&rect(0.12, 0.03, 0.88, 0.12));
        glass.without(&hole).and(&smaller(&sand, 0.012)).and(&ends)
    }),
    ("check", || {
        area(&[
            [0.03, 0.5],
            [0.13, 0.6],
            [0.38, 0.34],
            [0.87, 0.86],
            [0.97, 0.76],
            [0.38, 0.13],
        ])
    }),
    ("cross", || {
        bar([0.14, 0.14], [0.86, 0.86], 0.14).and(&bar([0.14, 0.86], [0.86, 0.14], 0.14))
    }),
    ("plus", || {
        rect(0.43, 0.12, 0.57, 0.88).and(&rect(0.12, 0.43, 0.88, 0.57))
    }),
    ("warning", || {
        let sign = smaller(&area(&[[0.5, 1.0], [1.02, 0.07], [-0.02, 0.07]]), 0.05).grown(0.05, 32);
        let mark = area(&[[0.435, 0.66], [0.565, 0.66], [0.54, 0.36], [0.46, 0.36]]);
        sign.without(&mark.and(&disc(0.5, 0.25, 0.065)))
    }),
    ("info", || {
        let mark = rect(0.44, 0.22, 0.56, 0.58).and(&disc(0.5, 0.72, 0.07));
        disc(0.5, 0.5, 0.46).without(&mark)
    }),
    ("question", || {
        let arc = |r: f64| {
            (0..24).map(move |i| {
                let (sin, cos) = libm::sincos((170.0 - 235.0 * f64::from(i) / 23.0).to_radians());
                [0.5 + r * cos, 0.62 + r * sin]
            })
        };
        let hook = area(&arc(0.2).chain(arc(0.1).rev()).collect::<Vec<_>>());
        let mark = all([hook, rect(0.45, 0.33, 0.55, 0.5), disc(0.5, 0.22, 0.062)]);
        disc(0.5, 0.5, 0.46).without(&mark)
    }),
    ("up", || {
        area(&[
            [0.5, 0.95],
            [0.92, 0.5],
            [0.66, 0.5],
            [0.66, 0.06],
            [0.34, 0.06],
            [0.34, 0.5],
            [0.08, 0.5],
        ])
    }),
    ("arrow", || {
        rect(0.06, 0.45, 0.7, 0.55).and(&area(&[[0.95, 0.5], [0.62, 0.74], [0.62, 0.26]]))
    }),
    ("dot", || disc(0.5, 0.5, 0.2)),
    ("diamond", || {
        area(&[[0.5, 0.92], [0.82, 0.5], [0.5, 0.08], [0.18, 0.5]])
    }),
];

pub(super) fn icon(which: usize) -> &'static Area {
    static MADE: [OnceLock<Area>; ICONS.len()] = [const { OnceLock::new() }; ICONS.len()];
    MADE[which].get_or_init(ICONS[which].1)
}

pub(super) fn named(name: &str) -> Option<usize> {
    ICONS.iter().position(|(own, _)| *own == name)
}

fn area(line: &[P2]) -> Area {
    Area::new(&[line.to_vec()])
}

fn all<const N: usize>(areas: [Area; N]) -> Area {
    let mut areas = areas.into_iter();
    let first = areas.next().unwrap_or_else(|| Area::new(&[]));
    areas.fold(first, |a, b| a.and(&b))
}

fn disc(x: f64, y: f64, r: f64) -> Area {
    super::sheets::disc(r).put(|p| [p[0] + x, p[1] + y])
}

fn circle(out: f64, inner: f64) -> Area {
    disc(0.5, 0.5, out).without(&disc(0.5, 0.5, inner))
}

/// A straight stroke.
fn bar(a: P2, b: P2, wide: f64) -> Area {
    let way = [b[0] - a[0], b[1] - a[1]];
    let [x, y] = way.map(|x| 0.5 * wide * x / libm::hypot(way[0], way[1]));
    area(&[
        [a[0] - y, a[1] + x],
        [b[0] - y, b[1] + x],
        [b[0] + y, b[1] - x],
        [a[0] + y, a[1] - x],
    ])
}

/// Points of one bend, without the last.
fn bend(a: P2, b: P2, c: P2, d: P2) -> Vec<P2> {
    const MANY: usize = 24;
    let at = |i: usize| {
        let t = i as f64 / MANY as f64;
        let s = 1.0 - t;
        [0, 1].map(|k| s * s * s * a[k] + 3.0 * t * s * s * b[k] + 3.0 * t * t * s * c[k] + t * t * t * d[k])
    };
    (0..MANY).map(at).collect()
}

/// A shape from the line of its right half, from the middle at the top to the middle at the foot.
fn both(mut half: Vec<P2>) -> Area {
    let left: Vec<P2> = half.iter().skip(1).rev().map(|[x, y]| [1.0 - x, *y]).collect();
    half.extend(left);
    area(&half)
}

fn star(points: usize, r: f64, inner: f64, at: P2) -> Area {
    let line = (0..2 * points).map(|i| {
        let (sin, cos) = libm::sincos(0.25 * TAU + 0.5 * TAU * i as f64 / points as f64);
        let r = if i % 2 == 0 { r } else { r * inner };
        [at[0] + r * cos, at[1] + r * sin]
    });
    area(&line.collect::<Vec<_>>())
}

fn turned(of: &Area, degrees: f64) -> Area {
    let (sin, cos) = libm::sincos(degrees.to_radians());
    of.put(|[x, y]| {
        let (x, y) = (x - 0.5, y - 0.5);
        [0.5 + x * cos - y * sin, 0.5 + x * sin + y * cos]
    })
}

fn flame() -> Area {
    let out = [
        bend([0.55, 1.0], [0.6, 0.78], [0.88, 0.62], [0.85, 0.33]),
        bend([0.85, 0.33], [0.83, 0.12], [0.66, 0.02], [0.5, 0.02]),
        bend([0.5, 0.02], [0.3, 0.02], [0.15, 0.15], [0.15, 0.36]),
        bend([0.15, 0.36], [0.15, 0.52], [0.25, 0.6], [0.29, 0.72]),
        bend([0.29, 0.72], [0.36, 0.66], [0.39, 0.6], [0.4, 0.54]),
        bend([0.4, 0.54], [0.5, 0.65], [0.57, 0.8], [0.55, 1.0]),
    ];
    let core = [
        bend([0.52, 0.44], [0.56, 0.36], [0.66, 0.3], [0.65, 0.2]),
        bend([0.65, 0.2], [0.64, 0.12], [0.57, 0.08], [0.5, 0.08]),
        bend([0.5, 0.08], [0.42, 0.08], [0.35, 0.13], [0.35, 0.22]),
        bend([0.35, 0.22], [0.35, 0.32], [0.48, 0.34], [0.52, 0.44]),
    ];
    area(&out.concat()).without(&area(&core.concat()))
}
