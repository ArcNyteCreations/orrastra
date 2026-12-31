// SPDX-License-Identifier: GPL-3.0-or-later
//! One shape around its own middle, in a unit that fits it: the longest side is 500 to 1,000 units, so the card's numbers are
//! as fine for a hall as for a screw. Two objects of the same shape share one, wherever they stand.

use std::hash::{Hash, Hasher};

use anyhow::Result;
use orrastra_field::{Cells, Packed, Recipe, V3, add, dot, scale, sub};
use orrastra_render::{Form, Kind};

use crate::mesh::{Mesh, MeshKind, Ray};

/// A recipe is searched cell by cell only from here on: for fewer steps, looking at all of them is quicker.
const FEW: usize = 5;

pub struct Body {
    shape: Shape,
    /// The steps, their points, and what [`Recipe::speed_up`] adds.
    packed: Vec<Packed>,
    /// Steps, or the corners that are drawn.
    pub(crate) many: u32,
    /// What it is looked up by.
    word: u64,
    /// Millimeters.
    pub(crate) unit: f32,
    pub(crate) low: V3,
    pub(crate) high: V3,
    pub(crate) cells: Cells,
}

#[derive(PartialEq)]
enum Shape {
    Recipe(Recipe),
    Round(Round),
    Mesh(Mesh),
}

/// The two shapes a recipe has no solid for yet. They can't be joined or cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    pub axes: [V3; 3],
    pub kind: RoundKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RoundKind {
    /// Bottom and top radius, half the height.
    Cone([f32; 3]),
    /// Ring and tube.
    Torus([f32; 2]),
}

impl Body {
    /// From a recipe in millimeters.
    pub fn recipe(mut recipe: Recipe) -> Result<Option<Body>> {
        let Some((low, high)) = recipe.bounds() else {
            return Ok(None);
        };
        let unit = unit(low, high);
        for step in &mut recipe.steps {
            let s = &mut step.solid;
            let all = s.place.at.iter_mut().chain(&mut s.half);
            let rest = [
                &mut s.low,
                &mut s.high,
                &mut s.wall,
                &mut s.spacing,
                &mut step.seam.size,
            ];
            let edges = [&mut s.corner.size, &mut s.low_edge.size, &mut s.high_edge.size];
            all.chain(rest).chain(edges).for_each(|x| *x /= unit);
        }
        recipe.points.iter_mut().flatten().for_each(|x| *x /= unit);
        let (low, high) = recipe.bounds().expect("it had some");
        let (many, much) = (recipe.steps.len(), much(&recipe));
        let sides = sub(high, low);
        let (long, short) = sides.iter().fold((0f32, f32::MAX), |(l, s), x| (l.max(*x), s.min(*x)));
        let most = if much > FEW {
            // more would only take memory, 24 bytes each
            (2 * much as u32).clamp(12, 32)
        } else {
            (long / short.max(0.01)).clamp(1.0, 8.0) as u32
        };
        let cells = recipe.cells(most).expect("it has bounds");
        let packed = recipe.packed()?;
        Ok(Some(Body::new(
            Shape::Recipe(recipe),
            packed,
            many,
            unit,
            low,
            high,
            cells,
        )))
    }

    pub fn round(mut round: Round) -> Body {
        let numbers: &mut [f32] = match &mut round.kind {
            RoundKind::Cone(all) => all,
            RoundKind::Torus(all) => all,
        };
        let long = numbers.iter().sum::<f32>();
        let unit = unit([-long; 3], [long; 3]);
        numbers.iter_mut().for_each(|x| *x /= unit);
        let (out, along, numbers) = match round.kind {
            RoundKind::Cone([a, b, h]) => (a.max(b), h, [a, b, h, 1.0]),
            RoundKind::Torus([ring, tube]) => (ring + tube, tube, [ring, tube, 0.0, 2.0]),
        };
        let [x, y, z] = round.axes;
        // of a disk turned this way, pulled along its axis
        let reach: V3 = std::array::from_fn(|i| out * (x[i] * x[i] + y[i] * y[i]).sqrt() + along * z[i].abs());
        let row = |v: V3| [v[0], v[1], v[2], 0.0];
        let cells = Cells {
            low: [0.0; 3],
            size: 1.0,
            count: [1; 3],
        };
        let packed = vec![[row(x), row(y), row(z), numbers, [0.0; 4], [0.0; 4]]];
        Body::new(Shape::Round(round), packed, 1, unit, reach.map(|r| -r), reach, cells)
    }

    /// From triangles, lines or dots in millimeters.
    pub fn mesh(mut mesh: Mesh) -> Option<Body> {
        let (low, high) = mesh.bounds()?;
        let unit = unit(low, high);
        mesh.points.iter_mut().flat_map(|p| &mut p.at).for_each(|x| *x /= unit);
        let (low, high) = mesh.bounds()?;
        let many = mesh.drawn();
        let cells = Cells {
            low: [0.0; 3],
            size: 1.0,
            count: [0; 3],
        };
        Some(Body::new(Shape::Mesh(mesh), vec![], many, unit, low, high, cells))
    }

    #[allow(clippy::too_many_arguments)]
    fn new(shape: Shape, packed: Vec<Packed>, many: usize, unit: f32, low: V3, high: V3, cells: Cells) -> Body {
        let mut hash = std::hash::DefaultHasher::new();
        (unit.to_bits(), bytemuck::cast_slice::<_, u8>(&packed)).hash(&mut hash);
        if let Shape::Mesh(mesh) = &shape {
            mesh.data().hash(&mut hash);
        }
        Body {
            shape,
            packed,
            many: many as u32,
            word: hash.finish(),
            unit,
            low,
            high,
            cells,
        }
    }

    /// To be done once for each new body, before it is drawn. `stop` is asked now and then.
    pub fn prepare(&mut self, stop: &dyn Fn() -> Result<()>) -> Result<()> {
        match &mut self.shape {
            Shape::Recipe(recipe) => recipe.speed_up(&mut self.packed),
            Shape::Mesh(mesh) => mesh.speed_up(stop)?,
            Shape::Round(_) => {}
        }
        Ok(())
    }

    /// What the card gets: the steps, or the points and corners of a mesh.
    pub(crate) fn data(&self) -> [&[u8]; 2] {
        match &self.shape {
            Shape::Mesh(mesh) => mesh.data(),
            _ => [bytemuck::cast_slice(&self.packed), &[]],
        }
    }

    /// The same for the picture engine. `None` when there is nothing of it to see.
    pub(crate) fn form(&self) -> Option<Form> {
        let kind = match &self.shape {
            Shape::Recipe(_) => Kind::Recipe {
                steps: self.packed.as_slice().into(),
                many: self.many,
                cells: self.cells,
            },
            Shape::Round(round) => match round.kind {
                RoundKind::Cone(_) => Kind::Cone(self.packed[0]),
                RoundKind::Torus(_) => Kind::Torus(self.packed[0]),
            },
            Shape::Mesh(mesh) => return mesh.form(),
        };
        Some(Form {
            kind,
            low: self.low,
            high: self.high,
        })
    }

    pub(crate) fn mesh_kind(&self) -> Option<MeshKind> {
        match &self.shape {
            Shape::Mesh(mesh) => Some(mesh.kind),
            _ => None,
        }
    }

    pub(crate) fn is_round(&self) -> bool {
        matches!(self.shape, Shape::Round(_))
    }

    /// Whether the card sorts its steps into cells. With seams it always does: it then works out how far a ray may go at once.
    pub(crate) fn sorts(&self) -> bool {
        matches!(&self.shape, Shape::Recipe(r) if much(r) > FEW || r.steps.iter().any(|s| s.seam.size > 0.0))
    }

    /// Where a ray meets it, all in millimeters.
    pub(crate) fn hit(&self, ray: Ray) -> Option<f32> {
        let ray = Ray {
            from: scale(ray.from, 1.0 / self.unit),
            near: ray.near / self.unit,
            ..ray
        };
        let enter = ray.enter(self.low, self.high)?;
        // near the box, where numbers are finer, but not on it: what lies in its sides would be behind the ray
        let enter = (enter - 1.0 - enter * 1e-6).max(0.0);
        let far = self.meets(ray.after(enter))?;
        Some((enter + far) * self.unit)
    }

    /// The same in its own unit.
    fn meets(&self, ray: Ray) -> Option<f32> {
        let Ray { from, way, .. } = ray;
        match &self.shape {
            Shape::Recipe(r) => r.hit(from, way).map(|h| h.far),
            Shape::Mesh(mesh) => mesh.hit(ray),
            Shape::Round(r) => {
                let mut far = 0.0;
                let most = dot(from, from).sqrt() + 2.0 * dot(self.high, self.high).sqrt();
                for _ in 0..300 {
                    let d = r.value(add(from, scale(way, far)));
                    if d < 1e-3 {
                        return Some(far);
                    }
                    far += d;
                    if far > most {
                        return None;
                    }
                }
                None
            }
        }
    }
}

/// A ray with a width, in a shape's own space.
pub(crate) struct Beam {
    pub from: V3,
    pub way: V3,
    /// Nothing of the shape is farther along it.
    pub far: f32,
    /// How wide it is at `from`, and how much wider it gets on its way: at least, as it may lie askew here.
    pub wide: [f32; 2],
    pub seen: Seen,
}

/// The same ray as it is in the world, in meters: there its width is square to it and the same all around.
pub(crate) struct Seen {
    /// Takes a way from the shape's own space to the world.
    pub turn: [V3; 3],
    pub way: V3,
    pub wide: [f32; 2],
}

impl Body {
    /// Whether something of it may be in a ray.
    pub(crate) fn is_near(&self, beam: &Beam) -> bool {
        match &self.shape {
            Shape::Recipe(r) => is_near(|p| r.clear(p), beam),
            Shape::Round(r) => is_near(|p| r.value(p), beam),
            Shape::Mesh(mesh) => mesh.is_near(beam),
        }
    }
}

/// `clear` says how far around a point there is surely nothing.
fn is_near(clear: impl Fn(V3) -> f32, beam: &Beam) -> bool {
    let [wide, grows] = beam.wide;
    let mut far = 0.0;
    for _ in 0..200 {
        let free = clear(add(beam.from, scale(beam.way, far)));
        let wide = wide + grows * far;
        if free <= wide + 1e-3 {
            return true;
        }
        // the ball of nothing holds all of the ray up to here, however its width lies
        far += ((free - wide) / (1.0 + grows)).max(1e-3);
        if far > beam.far {
            return false;
        }
    }
    true
}

/// How many plain steps it is as much work as.
fn much(recipe: &Recipe) -> usize {
    recipe.steps.len() + recipe.points.len() / 4
}

/// A power of two, so that dividing by it loses nothing.
fn unit(low: V3, high: V3) -> f32 {
    let long = sub(high, low).into_iter().fold(1e-3, f32::max);
    (long / 1000.0).log2().ceil().exp2()
}

impl Round {
    fn value(&self, p: V3) -> f32 {
        let [x, y, z] = self.axes.map(|a| dot(a, p));
        let out = x.hypot(y);
        match self.kind {
            RoundKind::Torus([ring, tube]) => (out - ring).hypot(z) - tube,
            // the distance to a cut cone, as in shaders/view.slang
            RoundKind::Cone([a, b, h]) => {
                let (k1, k2) = ([b, h], [b - a, 2.0 * h]);
                let ca = [out - out.min(if z < 0.0 { a } else { b }), z.abs() - h];
                let t =
                    (((k1[0] - out) * k2[0] + (k1[1] - z) * k2[1]) / (k2[0] * k2[0] + k2[1] * k2[1])).clamp(0.0, 1.0);
                let cb = [out - k1[0] + k2[0] * t, z - k1[1] + k2[1] * t];
                let s = if cb[0] < 0.0 && ca[1] < 0.0 { -1.0 } else { 1.0 };
                s * (ca[0] * ca[0] + ca[1] * ca[1])
                    .min(cb[0] * cb[0] + cb[1] * cb[1])
                    .sqrt()
            }
        }
    }
}

impl PartialEq for Body {
    fn eq(&self, other: &Body) -> bool {
        self.word == other.word && self.unit == other.unit && self.shape == other.shape
    }
}

impl Eq for Body {}

impl Hash for Body {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.word.hash(state);
    }
}
