// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures of single results, for the cards of the node editor. Drawn by a job, without the graphics card.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::Gauge;
use orrastra_geometry::Bench;
use orrastra_nodes::Data;
use orrastra_scene::{Frames, Matrix, V3};

use crate::Surfaces;
use crate::parts::{Bodies, Part, Parts, Source, source_of};

/// What a node made, as a picture: rows of pixels from top to bottom, none where nothing is.
#[derive(Clone, Debug, PartialEq)]
pub struct Small {
    pub wide: usize,
    pub pixels: Vec<Option<[u8; 3]>>,
}

/// More triangles than this take too long for a card.
const MOST: u64 = 2_000_000;
/// Points without faces are drawn as dots; no more of them than this.
const DOTS: usize = 20_000;

/// The box around a shape, in meters. None for what has none or goes on without an end, and for a geometry, whose facts say it.
pub fn reach(data: &Data) -> Option<[V3; 2]> {
    let Data::Field(shape) = data else { return None };
    let gauge = Gauge::new(shape);
    (!gauge.is_empty() && !gauge.is_endless()).then(|| gauge.size())
}

/// What is drawn of a result. Shapes that need a mesh get one that is fine enough for a card.
fn part_of(from: &Source, beside: &Surfaces, bench: &Bench) -> Result<Arc<Part>> {
    let mut surfaces = beside.anew();
    loop {
        let bodies = Bodies::of(from, &mut HashSet::new(), &surfaces, false, false, bench)?;
        let mut parts = Parts::default();
        parts.needs = bodies.needs().collect();
        if !surfaces.lack(&parts, false) {
            return Ok(alone(bodies));
        }
        while surfaces.lack(&parts, false) {
            bench.job.check()?;
            surfaces = surfaces.more(&parts, bench)?;
        }
    }
}

/// Seen from the front, a little from the right and above. What the view got ready for itself in `beside` isn't made twice.
pub fn small(data: &Data, [wide, tall]: [usize; 2], beside: &Surfaces, bench: &Bench) -> Result<Option<Small>> {
    let job = &bench.job;
    let mut pixels = vec![None; wide * tall];
    let (back, right, up) = ([0.48, -0.72, 0.5], [0.832, 0.555, 0.0], [-0.2775, 0.416, 0.866]);
    let dot = |a: V3, b: V3| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    // the size of a pixel, so that all of a box is seen
    let fit = |low: V3, high: V3| {
        let half: V3 = std::array::from_fn(|i| (high[i] - low[i]) / 2.0);
        let across = |way: V3| (0..3).map(|i| (way[i] * half[i]).abs()).sum::<f64>();
        let room = |many: usize| many as f64 / 2.0 - 1.5;
        (across(right) / room(wide)).max(across(up) / room(tall)).max(1e-9)
    };
    let middle = |low: V3, high: V3| -> V3 { std::array::from_fn(|i| (low[i] + high[i]) / 2.0) };
    let Some(from) = source_of(data) else { return Ok(None) };
    if let Data::Geometry(geometry) = data {
        if geometry.corners.many() > MOST {
            return Ok(None);
        }
        if geometry.faces.many() == 0 && !geometry.may_have_copies() {
            let place = geometry.points.get("P").expect("points have a place");
            let blocks = place.blocks().len().max(1);
            let mut dots: Vec<[f32; 3]> = vec![];
            for i in 0..place.blocks().len() {
                job.check()?;
                place.block(i, |rows: &[f32]| {
                    let rows = rows.as_chunks::<3>().0;
                    let step = (rows.len() * blocks).div_ceil(DOTS).max(1);
                    dots.extend(rows.iter().step_by(step));
                })?;
            }
            let dots: Vec<V3> = dots.into_iter().map(|p| p.map(f64::from)).collect();
            let ends = |pick: fn(f64, f64) -> f64, i: usize| dots.iter().map(|p| p[i]).reduce(pick).unwrap_or_default();
            let (low, high) = (
                std::array::from_fn(|i| ends(f64::min, i)),
                std::array::from_fn(|i| ends(f64::max, i)),
            );
            let (size, middle) = (fit(low, high), middle(low, high));
            for p in &dots {
                let to: V3 = std::array::from_fn(|i| p[i] - middle[i]);
                let x = (dot(to, right) / size + wide as f64 / 2.0) as usize;
                let y = (tall as f64 / 2.0 - dot(to, up) / size) as usize;
                if x < wide && y < tall {
                    pixels[y * wide + x] = Some([0xd8, 0xd8, 0xd8]);
                }
            }
            return Ok((!dots.is_empty()).then_some(Small { wide, pixels }));
        }
    }
    let part = part_of(&from, beside, bench)?;
    let Some((low, high)) = Parts::bounds(std::iter::once(&part)) else {
        return Ok(None);
    };
    let (size, middle) = (fit(low, high), middle(low, high));
    let far = 2.0 * (0..3).map(|i| (high[i] - low[i]).powi(2)).sum::<f64>().sqrt() + size;
    let mut parts = Parts::default();
    parts.all = [part].into();
    let way = back.map(|x| -x);
    let hit = |x: f64, y: f64| {
        let (a, b) = ((x - wide as f64 / 2.0) * size, (tall as f64 / 2.0 - y) * size);
        let from = std::array::from_fn(|i| middle[i] + right[i] * a + up[i] * b + back[i] * far);
        // half a pixel beside it a line still counts
        parts.hit(from, way, [size / 2.0, 0.0]).map(|(far, _)| far)
    };
    for y in 0..tall {
        job.check()?;
        for x in 0..wide {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let Some(here) = hit(px, py) else { continue };
            // how the surface leans, from rays close by; at an edge the one on its other side tells
            let near = 0.05;
            let lean = |to: &dyn Fn(f64) -> Option<f64>| {
                let one = |by: f64| to(by).map(|far| (far - here) / (by * size)).filter(|x| x.abs() < 4.0);
                one(near).or_else(|| one(-near)).unwrap_or_default()
            };
            let (dx, dy) = (lean(&|by| hit(px + by, py)), lean(&|by| hit(px, py - by)));
            let normal: V3 = std::array::from_fn(|i| back[i] + right[i] * dx + up[i] * dy);
            let long = dot(normal, normal).sqrt();
            // light from above, the front and the left, each a little
            let light = dot(normal, [-0.35, -0.55, 0.76]) / long;
            let shade = (0.42 + 0.5 * light.max(-0.4)).clamp(0.12, 1.0);
            pixels[y * wide + x] = Some([196.0, 200.0, 206.0].map(|c| (c * shade) as u8));
        }
    }
    Ok(Some(Small { wide, pixels }))
}

fn alone(shape: Bodies) -> Arc<Part> {
    Arc::new(Part {
        object: "".into(),
        node: "".into(),
        place: Matrix::moved([0.0; 3]),
        back: Matrix::moved([0.0; 3]),
        origin: [0.0; 3],
        shape: Arc::new(shape),
        color: [1.0; 3],
        selectable: true,
        frames: Frames::ALL,
        alone: None,
    })
}
