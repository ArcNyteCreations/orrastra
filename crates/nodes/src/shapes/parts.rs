// SPDX-License-Identifier: GPL-3.0-or-later
//! Real parts on a hull: panels with a thickness and set gaps between them, ribs behind them, bolts that cut their own holes
//! through all they join, and hinges. The hull is only the surface they follow. Meters and degrees.
//!
//! A panel is the layer between the hull and the hull moved in by its thickness, cut by one plane for each edge of its outline.
//! The plane goes through the edge's two corners and along the hull's normal between them, then moves in by half the gap. Two
//! panels that share an edge share its plane, so the gap between them is the set one, square to the surface.

use std::cell::RefCell;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::outline::straight_line;
use orrastra_field::{
    Bend, Change, Contour, Gauge, Material, Operation, Probe, Seam, SeamKind, Shape, ShapeKind, Spot, add, cross, dot,
    long, scale, sub, unit,
};
use orrastra_scene::{Map, Value};

use super::{P3, ZERO, changed, shape, straight};
use crate::{Call, Data};

/// Parts that lie on each other stay this far apart, so they are two.
const SEAT: f64 = 0.0001;
/// How far under the face a countersunk head sits.
const SUNK: f64 = 0.0002;
/// The radius of a hinge, and how far it stands off the face.
const BARREL: f64 = 0.005;
const LIFT: f64 = 0.0005;
/// The plate of a hinge: along the edge, across it, thick.
const PLATE: P3 = [0.04, 0.026, 0.0023];
/// Of its length: a panel or rib thinner than this can't be made whole.
const THIN: f64 = 1.0 / 900.0;

/// A metric bolt in millimeters: ISO 273 holes, ISO 10642 countersunk, ISO 4762 socket and ISO 4017 hex heads.
struct Size {
    name: &'static str,
    wide: f64,
    /// Close, medium and free.
    holes: [f64; 3],
    /// How wide the head is, and the key that turns it.
    sunk: [f64; 2],
    socket: [f64; 2],
    /// How wide and how high the head is.
    hex: [f64; 2],
}

#[rustfmt::skip]
const SIZES: [Size; 7] = [
    Size { name: "M3", wide: 3.0, holes: [3.2, 3.4, 3.6], sunk: [5.54, 2.0], socket: [5.5, 2.5], hex: [5.5, 2.0] },
    Size { name: "M4", wide: 4.0, holes: [4.3, 4.5, 4.8], sunk: [7.53, 2.5], socket: [7.0, 3.0], hex: [7.0, 2.8] },
    Size { name: "M5", wide: 5.0, holes: [5.3, 5.5, 5.8], sunk: [9.43, 3.0], socket: [8.5, 4.0], hex: [8.0, 3.5] },
    Size { name: "M6", wide: 6.0, holes: [6.4, 6.6, 7.0], sunk: [11.34, 4.0], socket: [10.0, 5.0], hex: [10.0, 4.0] },
    Size { name: "M8", wide: 8.0, holes: [8.4, 9.0, 10.0], sunk: [15.24, 5.0], socket: [13.0, 6.0], hex: [13.0, 5.3] },
    Size { name: "M10", wide: 10.0, holes: [10.5, 11.0, 12.0], sunk: [19.22, 6.0], socket: [16.0, 8.0], hex: [16.0, 6.4] },
    Size { name: "M12", wide: 12.0, holes: [13.0, 13.5, 14.5], sunk: [23.12, 8.0], socket: [18.0, 10.0], hex: [18.0, 7.5] },
];

struct Panel {
    id: Arc<str>,
    name: String,
    corners: Vec<P3>,
    thick: f64,
    corner: f64,
    edge: f64,
    /// Its edge as it is set, which may be more than fits.
    room: f64,
    flat: bool,
    /// Its outer face, as a distance from the hull.
    outer: f64,
    lifted: f64,
    /// How far its sides lean in under the outer face.
    slope: f64,
    material: String,
    /// Which edge it turns about.
    hinge: Option<usize>,
    open: f64,
    off: bool,
}

struct Rib {
    id: Arc<str>,
    name: String,
    ends: [P3; 2],
    wide: f64,
    deep: f64,
    material: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Head {
    Countersunk,
    Socket,
    Hex,
}

struct Bolt {
    at: P3,
    size: &'static Size,
    head: Head,
    /// How deep a head that isn't countersunk sits in the panel.
    sink: f64,
    /// 0: as long as it has to be.
    long: f64,
}

/// One part as it is written down.
struct Read<'a> {
    of: &'a Map,
    name: String,
}

impl Read<'_> {
    fn number(&self, id: &str, none: f64, low: f64, high: f64) -> Result<f64> {
        let x = match self.of.get(id) {
            None => none,
            Some(x) => x
                .number()
                .with_context(|| format!("{}: {id} must be a number", self.name))?,
        };
        ensure!(
            (low..=high).contains(&x),
            "{}: {id} must be from {low} to {high}",
            self.name
        );
        Ok(x)
    }

    fn word<'b>(&'b self, id: &str, among: &[&'b str]) -> Result<&'b str> {
        let word = self.of.text(id).map_or(among[0], |t| &**t);
        let has = among.contains(&word);
        ensure!(has, "{}: {id} must be one of {}", self.name, among.join(", "));
        Ok(word)
    }

    fn on(&self, id: &str) -> bool {
        self.of.get(id) == Some(&Value::Bool(true))
    }

    fn point(&self, x: Option<&Value>) -> Result<P3> {
        let p = x
            .and_then(Value::numbers::<3>)
            .filter(|p| p.iter().all(|x| x.abs() <= 1e4));
        p.with_context(|| format!("{}: a point of it can't be read", self.name))
    }

    fn material(&self) -> String {
        self.of.text("material").map_or("steel", |m| &**m).into()
    }
}

fn panel(read: &Read, id: &Arc<str>) -> Result<Panel> {
    let corners = read.of.get("corners").and_then(Value::list).unwrap_or_default();
    let corners = corners
        .iter()
        .map(|c| read.point(Some(c)))
        .collect::<Result<Vec<P3>>>()?;
    ensure!(corners.len() >= 3, "{}: an outline needs at least 3 corners", read.name);
    ensure!(
        pairs(&corners).all(|(a, b)| long(sub(b, a)) >= 1e-4),
        "{}: two of its corners are in the same place",
        read.name
    );
    let thick = read.number("t", 0.005, 1e-4, 1.0)?;
    let lifted = read.number("lift", 0.0, 0.0, 5.0)?;
    let up = match read.word("side", &["in", "centre", "out"])? {
        "centre" => 0.5 * thick,
        "out" => thick,
        _ => 0.0,
    };
    let (mut hinge, mut open) = (None, 0.0);
    if let Some(of) = read.of.map("hinge") {
        let read = Read {
            of,
            name: format!("The hinge of {}", read.name),
        };
        hinge = Some(read.number("edge", 0.0, 0.0, corners.len() as f64 - 1.0)? as usize);
        open = read.number("limit", 110.0, 1.0, 180.0)?;
    }
    let edge = read.number("edge", 0.0008, 0.0, 1.0)?;
    Ok(Panel {
        id: id.clone(),
        name: read.name.clone(),
        thick,
        corner: read.number("corner", 0.012, 0.0, 10.0)?,
        edge: edge.min(0.45 * thick),
        room: edge,
        flat: read.word("style", &["round", "flat"])? == "flat",
        outer: up + lifted,
        lifted,
        slope: libm::tan(read.number("slope", 0.0, 0.0, 45.0)?.to_radians()),
        material: read.material(),
        hinge,
        open: read.number("open", 0.0, 0.0, 180.0)?.min(open),
        off: read.on("off"),
        corners,
    })
}

fn rib(read: &Read, id: &Arc<str>) -> Result<Rib> {
    let ends = [read.point(read.of.get("a"))?, read.point(read.of.get("b"))?];
    ensure!(
        long(sub(ends[1], ends[0])) >= 1e-3,
        "{}: its two ends are in the same place",
        read.name
    );
    Ok(Rib {
        id: id.clone(),
        name: read.name.clone(),
        ends,
        wide: read.number("w", 0.05, 1e-4, 10.0)?,
        deep: read.number("depth", 0.012, 1e-4, 10.0)?,
        material: read.material(),
    })
}

fn bolt(read: &Read, _: &Arc<str>) -> Result<Bolt> {
    let size = read.of.text("size").map_or("M6", |s| &**s);
    Ok(Bolt {
        at: read.point(read.of.get("at"))?,
        size: SIZES
            .iter()
            .find(|s| s.name == size)
            .with_context(|| format!("There is no bolt of the size {size}"))?,
        head: match read.word("head", &["countersunk", "socket", "hex"])? {
            "socket" => Head::Socket,
            "hex" => Head::Hex,
            _ => Head::Countersunk,
        },
        sink: read.number("sink", 0.0, 0.0, 1.0)?,
        long: read.number("length", 0.0, 0.0, 5.0)?,
    })
}

/// All parts of a kind, each with an id of its own.
fn read<T>(all: &Map, kind: &str, one: fn(&Read, &Arc<str>) -> Result<T>) -> Result<Vec<T>> {
    let list = match all.get(kind) {
        None => &[],
        Some(list) => list.list().with_context(|| format!("The {kind} must be a list"))?,
    };
    let mut ids = std::collections::HashSet::new();
    let each = list.iter().map(|x| {
        let Value::Map(of) = x else {
            bail!("One of the {kind} can't be read")
        };
        let id = of.text("id").with_context(|| format!("One of the {kind} has no id"))?;
        ensure!(ids.insert(id.clone()), "Two of the {kind} have the id {id}");
        let name = of.text("name").filter(|n| !n.is_empty()).unwrap_or(id).to_string();
        one(&Read { of, name }, id)
    });
    each.collect()
}

/// Each point with the next one, and the last with the first.
fn pairs(points: &[P3]) -> impl Iterator<Item = (P3, P3)> {
    points.iter().copied().zip(points.iter().copied().cycle().skip(1))
}

fn middle(points: &[P3]) -> P3 {
    let all = points.iter().fold(ZERO, |all, p| add(all, *p));
    scale(all, 1.0 / points.len() as f64)
}

/// Axes whose Z is `up`, and X as near to `x` as it goes.
fn frame(up: P3, x: Option<P3>) -> [P3; 3] {
    let up = unit(up);
    let x = x.filter(|x| long(cross(up, *x)) >= 1e-9);
    let x = x.unwrap_or(if up[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    });
    let x = unit(sub(x, scale(up, dot(x, up))));
    [x, cross(up, x), up]
}

fn at(at: P3, axes: [P3; 3]) -> Spot {
    Spot { at, size: 1.0, axes }
}

/// What a panel or rib takes up as seen along the hull's normals: inside of every plane, and of a box.
struct Region {
    /// Which way each plane faces, and how far it is from the middle of everything.
    planes: Vec<(P3, f64)>,
    spot: Spot,
    half: P3,
}

impl Region {
    /// How far in from the outline a place is, across the surface. Below 0 outside of it, or above or below the box.
    fn depth(&self, p: P3) -> f64 {
        let d = self
            .planes
            .iter()
            .map(|(m, c)| c - dot(p, *m))
            .fold(f64::INFINITY, f64::min);
        let up = self.half[2] - dot(sub(p, self.spot.at), self.spot.axes[2]).abs();
        if up < 0.0 { d.min(up) } else { d }
    }
}

/// Where a bolt stands.
struct Held {
    /// The panel under its head, and the others it goes through.
    panel: Option<usize>,
    under: Vec<usize>,
    ribs: Vec<usize>,
    /// On the hull, and on the outer face of the panel.
    foot: P3,
    at: Spot,
}

struct Build<'a> {
    call: &'a Call<'a>,
    hull: Arc<Shape>,
    probe: RefCell<Probe<'a>>,
    gap: f64,
    /// Of [`Size::holes`].
    fit: usize,
    panels: Vec<Panel>,
    ribs: Vec<Rib>,
    bolts: Vec<Bolt>,
    /// Of each panel, then of each rib.
    regions: Vec<Region>,
    /// How far each rib's outer face is from the hull: against the deepest panel over it.
    tops: Vec<f64>,
    held: Vec<Held>,
}

pub(super) fn parts(call: &Call) -> Result<Vec<Data>> {
    let hull = call.shape("field")?;
    let text = call.word("parts");
    let all = if text.is_empty() {
        Value::Map(Map::default())
    } else {
        Value::read(text)?
    };
    let Value::Map(all) = all else {
        bail!("The parts can't be read")
    };
    let read_all = Read {
        of: &all,
        name: "The parts".into(),
    };
    read_all.number("version", 1.0, 1.0, 1.0)?;
    let gauge = Gauge::new(&hull);
    let mut build = Build {
        call,
        hull: hull.clone(),
        probe: gauge.probe().into(),
        gap: read_all.number("gap", 0.004, 0.0, 0.5)?,
        fit: match read_all.word("fit", &["medium", "close", "free"])? {
            "close" => 0,
            "medium" => 1,
            _ => 2,
        },
        panels: read(&all, "panels", panel)?,
        ribs: read(&all, "ribs", rib)?,
        bolts: read(&all, "bolts", bolt)?,
        regions: vec![],
        tops: vec![],
        held: vec![],
    };
    if build.panels.is_empty() && build.ribs.is_empty() && build.bolts.is_empty() {
        return Ok(vec![Data::Field(hull)]);
    }
    ensure!(!gauge.is_empty(), "There is no hull to put parts on");
    build.look()?;
    let mut made = build.pieces()?;
    if made.is_empty() {
        // every part is pulled off
        return Ok(vec![Data::Field(changed(call, hull, Change::Copies(vec![])))]);
    }
    let first = made.remove(0);
    super::joined(call, Operation::Union, first, made)
}

impl Build<'_> {
    /// The place on the hull that a place comes to along the normals.
    fn onto(&self, mut p: P3) -> Result<P3> {
        for _ in 0..12 {
            let d = self.probe.borrow_mut().value(p);
            if d.abs() < 1e-7 {
                break;
            }
            p = sub(p, scale(self.normal(p)?, d));
        }
        Ok(p)
    }

    fn normal(&self, p: P3) -> Result<P3> {
        let n = self.probe.borrow_mut().normal(p, 1e-5);
        ensure!(long(n) > 0.5, "The hull has no clear outside at one of the parts");
        Ok(n)
    }

    /// Finds where everything is.
    fn look(&mut self) -> Result<()> {
        self.call.bench.job.check()?;
        let mut regions = vec![];
        for panel in &self.panels {
            regions.push(
                self.region_of_panel(panel)
                    .with_context(|| format!("{} can't be made", panel.name))?,
            );
        }
        let lifted = self.panels.iter().filter(|p| p.lifted > 0.0);
        let over = lifted.map(|p| p.lifted + p.thick).fold(0.0, f64::max);
        for rib in &self.ribs {
            regions.push(
                self.region_of_rib(rib, over)
                    .with_context(|| format!("{} can't be made", rib.name))?,
            );
        }
        self.regions = regions;
        let names = self.panels.iter().map(|p| (&p.name, p.thick));
        let names = names.chain(self.ribs.iter().map(|r| (&r.name, r.deep)));
        for ((name, thick), region) in names.zip(&self.regions) {
            let least = 2.0 * THIN * region.half[0].max(region.half[1]);
            ensure!(
                thick >= least,
                "{name} is too thin for its size: it needs at least {:.2} mm, or split it",
                1000.0 * least
            );
        }
        self.tops = (0..self.ribs.len()).map(|i| self.top(i)).collect::<Result<_>>()?;
        self.held = self.bolts.iter().map(|b| self.hold(b)).collect::<Result<_>>()?;
        self.probe.borrow().check()
    }

    fn region_of_panel(&self, p: &Panel) -> Result<Region> {
        let mut planes = vec![];
        for (a, b) in pairs(&p.corners) {
            let between = scale(add(a, b), 0.5);
            let m = cross(sub(b, a), self.normal(self.onto(between)?)?);
            ensure!(long(m) >= 1e-9, "An edge of its outline runs straight into the hull");
            let m = unit(m);
            planes.push((m, dot(m, between) - 0.5 * self.gap));
        }
        let center = self.onto(middle(&p.corners))?;
        ensure!(
            planes.iter().all(|(m, c)| dot(center, *m) <= *c),
            "Its outline is no wider than the gap, or its corners go round the wrong way"
        );
        let sides: Vec<P3> = pairs(&p.corners).map(|(a, b)| sub(b, a)).collect();
        for ((a, b), (_, corner)) in pairs(&sides).zip(pairs(&p.corners)) {
            ensure!(
                dot(cross(a, b), self.normal(self.onto(corner)?)?) >= -1e-9,
                "An outline can't bend inward: split it into two panels"
            );
        }
        let room = 2.0 * p.room + 0.002;
        self.region(
            &p.corners,
            planes,
            sides[0],
            p.outer.max(0.0) + room,
            room - (p.outer - p.thick).min(0.0),
        )
    }

    /// `over`: how far the highest lifted panel stands off, which the box has to clear.
    fn region_of_rib(&self, rib: &Rib, over: f64) -> Result<Region> {
        let [a, b] = rib.ends;
        let along = sub(b, a);
        let way = |n: P3| unit(sub(along, scale(n, dot(along, n))));
        let normal = |p: P3| self.normal(self.onto(p)?);
        let side = unit(cross(along, normal(scale(add(a, b), 0.5))?));
        let (from, to) = (way(normal(a)?), way(normal(b)?));
        let half = 0.5 * rib.wide;
        let planes = vec![
            (side, dot(side, a) + half),
            (scale(side, -1.0), half - dot(side, a)),
            (scale(from, -1.0), -dot(from, a)),
            (to, dot(to, b)),
        ];
        let w = scale(side, half);
        let corners = [sub(a, w), sub(b, w), add(b, w), add(a, w)];
        self.region(&corners, planes, along, 0.002 + over, rib.deep + 0.06)
    }

    /// With a box round what the hull does inside the outline.
    fn region(&self, corners: &[P3], planes: Vec<(P3, f64)>, x: P3, up: f64, down: f64) -> Result<Region> {
        const MANY: usize = 9;
        let center = middle(corners);
        let axes = frame(self.normal(self.onto(center)?)?, Some(x));
        let seen = |p: P3| axes.map(|a| dot(sub(p, center), a));
        let [low, high] = super::filter::round(corners.iter().map(|p| seen(*p)), 0.0);
        let (mut first, mut last) = (low[2], high[2]);
        for i in 0..MANY * MANY {
            // down onto the hull from outside, along the normal
            let part = [i % MANY, i / MANY].map(|k| k as f64 / (MANY - 1) as f64);
            let from = [0, 1].map(|k| low[k] + part[k] * (high[k] - low[k]));
            let p = self.onto(at(center, axes).outside([from[0], from[1], high[2]]))?;
            if planes.iter().all(|(m, c)| c - dot(p, *m) > -1e-3) {
                (first, last) = (first.min(seen(p)[2]), last.max(seen(p)[2]));
            }
        }
        let (first, last) = (first - down, last + up);
        let room = up + down;
        let half = |k: usize| 0.5 * (high[k] - low[k]) + room;
        let between = [0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1]), 0.5 * (first + last)];
        Ok(Region {
            planes,
            spot: at(at(center, axes).outside(between), axes),
            half: [half(0), half(1), 0.5 * (last - first)],
        })
    }

    fn top(&self, i: usize) -> Result<f64> {
        const MANY: usize = 25;
        let (rib, across) = (&self.ribs[i], self.regions[self.panels.len() + i].planes[0].0);
        // along its middle and near both sides: one behind a seam has a panel on either side of its middle
        let mut line = vec![];
        for side in [-0.45, 0.0, 0.45] {
            for k in 0..MANY {
                let t = 0.02 + 0.96 * k as f64 / (MANY - 1) as f64;
                let p = add(rib.ends[0], scale(sub(rib.ends[1], rib.ends[0]), t));
                line.push(self.onto(add(p, scale(across, side * rib.wide)))?);
            }
        }
        let over = self.panels.iter().zip(&self.regions);
        let over = over.filter(|(_, region)| line.iter().any(|p| region.depth(*p) > 0.0));
        let deepest = over.map(|(p, _)| p.outer - p.thick).reduce(f64::min);
        Ok(deepest.unwrap_or(0.0) - SEAT)
    }

    fn hold(&self, bolt: &Bolt) -> Result<Held> {
        let foot = self.onto(bolt.at)?;
        let n = self.normal(foot)?;
        let depth: Vec<f64> = self.regions.iter().map(|r| r.depth(foot)).collect();
        let (panels, ribs) = depth.split_at(self.panels.len());
        let over = || (0..panels.len()).filter(|i| panels[*i] > 0.0);
        // the outermost, and of those the one it is farthest in
        let how = |i: usize| ((self.panels[i].outer * 1e6).round(), panels[i]);
        let panel = over().reduce(|a, b| if how(b) > how(a) { b } else { a });
        let up = panel.map_or(0.0, |i| self.panels[i].outer);
        Ok(Held {
            panel,
            under: over().filter(|i| Some(*i) != panel).collect(),
            ribs: (0..ribs.len()).filter(|i| ribs[*i] > 0.0).collect(),
            foot,
            at: at(add(foot, scale(n, up)), frame(n, None)),
        })
    }

    fn shape(&self, kind: ShapeKind) -> Arc<Shape> {
        shape(self.call, kind)
    }

    fn join(&self, how: Operation, a: Arc<Shape>, b: Vec<Arc<Shape>>, seam: Seam) -> Arc<Shape> {
        if b.is_empty() {
            return a;
        }
        self.shape(ShapeKind::Joined { a, b, how, seam })
    }

    fn all(&self, mut shapes: Vec<Arc<Shape>>) -> Arc<Shape> {
        let first = shapes.remove(0);
        self.join(Operation::Union, first, shapes, Seam::SHARP)
    }

    fn put(&self, spot: Spot, of: Arc<Shape>) -> Arc<Shape> {
        self.shape(ShapeKind::Placed(spot, of))
    }

    fn cuboid(&self, spot: Spot, half: P3) -> Arc<Shape> {
        let solid = straight(Contour::Box, [half[0], half[1]], half[2], Bend::default());
        self.put(spot, self.shape(ShapeKind::Pulled(solid)))
    }

    /// Its middle is this high.
    fn rod(&self, radius: f64, tall: f64, up: f64) -> Arc<Shape> {
        self.shape(ShapeKind::Pulled(orrastra_field::Pulled {
            at: [0.0, 0.0, up],
            ..straight(Contour::Circle, [radius; 2], 0.5 * tall, Bend::default())
        }))
    }

    /// Six sides, `wide` from one to the one across.
    fn hexagon(&self, wide: f64, tall: f64, up: f64) -> Arc<Shape> {
        let far = 0.5 * wide / libm::cos(std::f64::consts::FRAC_PI_6);
        let corner = |k: u32| {
            let (sin, cos) = libm::sincos(f64::from(k) * std::f64::consts::FRAC_PI_3);
            [far * cos, far * sin]
        };
        let outline = Contour::Drawn(straight_line((0..6).map(corner)));
        self.shape(ShapeKind::Pulled(orrastra_field::Pulled {
            at: [0.0, 0.0, up],
            ..straight(outline, [0.0; 2], 0.5 * tall, Bend::default())
        }))
    }

    /// The hull moved out by this much.
    fn skin(&self, by: f64) -> Arc<Shape> {
        match by {
            0.0 => self.hull.clone(),
            by => changed(self.call, self.hull.clone(), Change::Offset(by)),
        }
    }

    /// What is inside a region between two distances from the hull. `corner` and `edge` are what its corners and its outer
    /// edges get.
    fn sheet(
        &self,
        region: &Region,
        planes: Vec<(P3, f64)>,
        [outer, inner]: [f64; 2],
        corner: Seam,
        edge: Seam,
    ) -> Arc<Shape> {
        let mut sides = planes
            .into_iter()
            .map(|(normal, offset)| self.shape(ShapeKind::HalfSpace { normal, offset }));
        let first = sides.next().expect("an outline has sides");
        let sides = self.join(Operation::Intersect, first, sides.collect(), corner);
        let face = self.join(Operation::Intersect, sides, vec![self.skin(outer)], edge);
        let sheet = self.join(Operation::Subtract, face, vec![self.skin(inner)], Seam::SHARP);
        let around = self.cuboid(region.spot, region.half);
        self.join(Operation::Intersect, sheet, vec![around], Seam::SHARP)
    }

    fn panel(&self, i: usize) -> Result<Arc<Shape>> {
        let (p, region) = (&self.panels[i], &self.regions[i]);
        let mut planes = region.planes.clone();
        if p.slope > 0.0 {
            for ((m, c), (a, b)) in planes.iter_mut().zip(pairs(&p.corners)) {
                // from under the bevel of its outer face down it leans in, so the gap at the face stays as it is set
                let on = self.onto(scale(add(a, b), 0.5))?;
                let n = self.normal(on)?;
                let on = add(on, scale(n, p.outer - p.edge));
                let n = unit(sub(n, scale(*m, dot(n, *m))));
                let leaning = sub(*m, scale(n, p.slope));
                *c = (*c - p.slope * dot(on, n)) / long(leaning);
                *m = unit(leaning);
            }
        }
        let kind = if p.flat { SeamKind::Chamfer } else { SeamKind::Round };
        let seam = |size: f64| Seam { kind, size, steps: 0 };
        let made = self.sheet(
            region,
            planes,
            [p.outer, p.outer - p.thick],
            seam(p.corner),
            seam(p.edge),
        );
        Ok(self.drilled(made, region, true))
    }

    fn rib(&self, i: usize) -> Arc<Shape> {
        let region = &self.regions[self.panels.len() + i];
        let top = self.tops[i];
        let faces = [top, top - self.ribs[i].deep];
        let made = self.sheet(region, region.planes.clone(), faces, Seam::SHARP, Seam::SHARP);
        self.drilled(made, region, false)
    }

    /// With the holes of all bolts that come through. In a panel they are wider than the bolt and have room for its head.
    fn drilled(&self, of: Arc<Shape>, region: &Region, is_panel: bool) -> Arc<Shape> {
        let faces = self.panels.iter().flat_map(|p| [p.outer, p.outer - p.thick]);
        let ribs = self
            .ribs
            .iter()
            .zip(&self.tops)
            .flat_map(|(r, top)| [*top, top - r.deep]);
        let [low, high] = faces
            .chain(ribs)
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], x| [a.min(x), b.max(x)]);
        let tall = (2.0 * (high - low) + 0.01).max(0.1); // half of it stands out of the face
        let mut holes = vec![];
        for (bolt, held) in self.bolts.iter().zip(&self.held) {
            let size = bolt.size;
            if region.depth(held.foot) <= -0.0005 * size.sunk[0].max(1.9 * size.hex[0]) {
                continue;
            }
            let radius = 0.0005
                * if is_panel {
                    size.holes[self.fit]
                } else {
                    size.wide + 0.1
                };
            let mut hole = vec![self.rod(radius, tall, 0.0)];
            if is_panel && bolt.head == Head::Countersunk {
                // the cone goes on past the face, so the hole has no lid
                let (top, over) = (0.0005 * size.sunk[0], 0.001);
                let deep = size.sunk_deep() + SUNK;
                hole.push(self.shape(ShapeKind::Cone {
                    at: [0.0, 0.0, 0.5 * (over - deep)],
                    degrees: ZERO,
                    off: ZERO,
                    size: [top - deep + SUNK, top + SUNK + over, 0.5 * (deep + over)],
                }));
            } else if is_panel && bolt.sink > 0.0 {
                // a wrench has to fit round a hex head
                let wide = if bolt.head == Head::Socket {
                    size.socket[0]
                } else {
                    1.9 * size.hex[0]
                };
                hole.push(self.rod(0.0005 * wide + 0.0002, 2.0 * bolt.sink, 0.0));
            }
            holes.push(self.put(held.at, self.all(hole)));
        }
        self.join(Operation::Subtract, of, holes, Seam::SHARP)
    }

    /// The set length, or through what it holds and a little more, to the millimeter.
    fn bolt_long(&self, bolt: &Bolt, held: &Held) -> f64 {
        if bolt.long > 0.0 {
            return bolt.long;
        }
        let panel = held.panel.map(|i| &self.panels[i]);
        let top = |i: &usize| panel.map_or(0.0, |p| p.outer - self.tops[*i]) + self.ribs[*i].deep;
        let ribs = held.ribs.iter().map(top).reduce(f64::min);
        let under = held.under.iter().zip(panel.iter().cycle());
        let under = under.map(|(i, p)| p.outer - self.panels[*i].outer + self.panels[*i].thick + 0.003);
        // into the nearest rib, or through every panel
        let need = ribs
            .or(under.reduce(f64::max))
            .unwrap_or(panel.map_or(0.005, |p| p.thick) + 0.003);
        let sink = if bolt.head == Head::Countersunk { 0.0 } else { bolt.sink };
        (1000.0 * (need + 0.001 - sink)).ceil() / 1000.0
    }

    /// Standing along Z. The face it sits on is at 0.
    fn bolt(&self, bolt: &Bolt, tall: f64) -> Arc<Shape> {
        let size = bolt.size;
        let radius = 0.0005 * size.wide;
        let base = if bolt.head == Head::Countersunk {
            0.0
        } else {
            -bolt.sink
        };
        let (head, face, start, key) = match bolt.head {
            Head::Countersunk => {
                let deep = size.sunk_deep();
                let cone = ShapeKind::Cone {
                    at: [0.0, 0.0, -SUNK - 0.5 * deep],
                    degrees: ZERO,
                    off: ZERO,
                    size: [radius, 0.0005 * size.sunk[0], 0.5 * deep],
                };
                (
                    self.shape(cone),
                    -SUNK,
                    -SUNK - deep,
                    Some((size.sunk[1], 0.45 * size.wide)),
                )
            }
            Head::Socket => {
                let (high, start) = (0.001 * size.wide, base + SEAT);
                let head = self.rod(0.0005 * size.socket[0], high, start + 0.5 * high);
                (head, start + high, start, Some((size.socket[1], 0.5 * size.wide)))
            }
            Head::Hex => {
                let (high, start) = (0.001 * size.hex[1], base + SEAT);
                (
                    self.hexagon(0.001 * size.hex[0], high, start + 0.5 * high),
                    start + high,
                    start,
                    None,
                )
            }
        };
        let (from, to) = (base - tall, start + 0.0004);
        let shank = self.rod(radius, to - from, 0.5 * (from + to));
        let whole = self.all(vec![head, shank]);
        let Some((wide, deep)) = key else { return whole };
        let key = self.hexagon(0.001 * wide, 0.002 * deep, face);
        self.join(Operation::Subtract, whole, vec![key], Seam::SHARP)
    }

    /// The line a panel turns about: its middle, the way it goes and the way out, and how long the edge is.
    fn axis(&self, p: &Panel, edge: usize) -> Result<(P3, [P3; 2], f64)> {
        const MANY: usize = 33;
        let (a, b) = pairs(&p.corners).nth(edge).expect("it was checked");
        let along = |i: usize| add(a, scale(sub(b, a), i as f64 / (MANY - 1) as f64));
        let mut probe = self.probe.borrow_mut();
        let bow = (0..MANY).map(|i| probe.value(along(i)).abs()).fold(0.0, f64::max);
        drop(probe);
        ensure!(
            bow <= 0.001,
            "{}: that edge bows by {:.1} mm, and a hinge needs a straight one to turn about",
            p.name,
            1000.0 * bow
        );
        let on = self.onto(scale(add(a, b), 0.5))?;
        let (n, way) = (self.normal(on)?, unit(sub(b, a)));
        let n = unit(sub(n, scale(way, dot(n, way))));
        Ok((add(on, scale(n, p.outer + LIFT + BARREL)), [way, n], long(sub(b, a))))
    }

    /// Where its opening puts a panel.
    fn swing(&self, p: &Panel) -> Result<Option<Spot>> {
        let Some(edge) = p.hinge.filter(|_| p.open != 0.0) else {
            return Ok(None);
        };
        let (on, [way, _], _) = self.axis(p, edge)?;
        let (sin, cos) = libm::sincos(p.open.to_radians());
        let axes = orrastra_field::turned(ZERO).map(|x| {
            let along = scale(way, dot(way, x) * (1.0 - cos));
            add(add(scale(x, cos), scale(cross(way, x), sin)), along)
        });
        Ok(Some(at(sub(on, at(ZERO, axes).turn(on)), axes)))
    }

    /// The half of all of a panel's hinges that is on it, or the half that stays.
    fn hinge(&self, p: &Panel, edge: usize, own: bool) -> Result<Arc<Shape>> {
        const SLACK: f64 = 0.0002;
        let (on, [way, out], edge_long) = self.axis(p, edge)?;
        let axes = [way, cross(out, way), out];
        let many = ((edge_long / 0.5).round_ties_even() + 1.0).max(2.0);
        let reach = PLATE[0].min(0.3 * edge_long);
        let third = reach / 3.0;
        let side = if own { 1.0 } else { -1.0 };
        let face = -(LIFT + BARREL); // as seen from the axis
        let plate = |x: f64, wide: f64, y: [f64; 2]| {
            let middle = [x, side * 0.5 * (y[0] + y[1]), face];
            self.cuboid(
                at(at(on, axes).outside(middle), axes),
                [0.5 * wide, 0.5 * (y[1] - y[0]), 0.02],
            )
        };
        let rod = |x: f64, wide: f64, radius: f64| {
            let spot = at(add(on, scale(way, x)), frame(way, None));
            self.put(spot, self.rod(radius, wide, 0.0))
        };
        let (mut solid, mut pins) = (vec![], vec![]);
        for k in 0..many as u32 {
            let x = ((f64::from(k) + 0.5) / many - 0.5) * edge_long;
            let mut flat = vec![plate(x, reach, [BARREL + 0.001, BARREL + 0.001 + PLATE[1]])];
            let around = if own { vec![x] } else { vec![x - third, x + third] };
            for x in around {
                let wide = third - 2.0 * SLACK;
                flat.push(plate(x, wide, [0.0, BARREL + 0.002]));
                solid.push(rod(x, wide, BARREL));
            }
            let skin = self.skin(p.outer + SEAT + PLATE[2]);
            let leaf = self.join(Operation::Intersect, self.all(flat), vec![skin], Seam::SHARP);
            solid.push(self.join(Operation::Subtract, leaf, vec![self.skin(p.outer + SEAT)], Seam::SHARP));
            pins.push(rod(x, third + 0.002, 0.45 * BARREL + if own { 0.00015 } else { 0.0 }));
        }
        if own {
            return Ok(self.join(Operation::Subtract, self.all(solid), pins, Seam::SHARP));
        }
        solid.extend(pins);
        Ok(self.all(solid))
    }

    /// Every solid. A panel that is pulled off is left out with its hinges and bolts, and the ribs keep their holes.
    fn pieces(&self) -> Result<Vec<Arc<Shape>>> {
        let tagged = |of: Arc<Shape>, by: &Arc<str>, name: &str, thickness: Option<f64>| {
            let material = Material {
                by: by.clone(),
                name: name.into(),
                thickness,
                grain: ZERO,
                bar: None,
            };
            changed(self.call, of, Change::Material(material.into()))
        };
        let mut all = vec![];
        let mut swings = vec![];
        for (i, p) in self.panels.iter().enumerate() {
            self.call.bench.job.check()?;
            let swing = if p.off { None } else { self.swing(p)? };
            swings.push(swing);
            if p.off {
                continue;
            }
            let turn = |of| match swing {
                Some(spot) => self.put(spot, of),
                None => of,
            };
            all.push(tagged(turn(self.panel(i)?), &p.id, &p.material, Some(p.thick)));
            if let Some(edge) = p.hinge {
                all.push(turn(self.hinge(p, edge, true)?));
                all.push(self.hinge(p, edge, false)?);
            }
        }
        for (i, r) in self.ribs.iter().enumerate() {
            all.push(tagged(self.rib(i), &r.id, &r.material, None));
        }
        // bolts of one kind are copies of one
        let mut kinds: Vec<(&Bolt, f64, Vec<Spot>)> = vec![];
        for (bolt, held) in self.bolts.iter().zip(&self.held) {
            if held.panel.is_some_and(|i| self.panels[i].off) {
                continue;
            }
            let spot = match held.panel.and_then(|i| swings[i]) {
                Some(swing) => at(swing.outside(held.at.at), held.at.axes.map(|a| swing.turn(a))),
                None => held.at,
            };
            let tall = self.bolt_long(bolt, held);
            let same = |(b, long, _): &&mut (&Bolt, f64, _)| {
                b.size.name == bolt.size.name && b.head == bolt.head && b.sink == bolt.sink && *long == tall
            };
            match kinds.iter_mut().find(same) {
                Some((_, _, spots)) => spots.push(spot),
                None => kinds.push((bolt, tall, vec![spot])),
            }
        }
        for (bolt, tall, spots) in kinds {
            all.push(changed(
                self.call,
                self.bolt(bolt, tall),
                Change::Copies((0..).zip(spots).collect()),
            ));
        }
        Ok(all)
    }
}

impl Size {
    /// How high a countersunk head is.
    fn sunk_deep(&self) -> f64 {
        0.0005 * (self.sunk[0] - self.wide)
    }
}
