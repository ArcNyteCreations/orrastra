// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view. [`Parts`] is what a scene looks like, worked out in a job from what changed; a [`Viewer`] draws it on the
//! thread that draws. A shape stays what it is: every pixel follows its ray through the recipe of the object it meets. Geometry
//! is drawn as triangles, lines and dots, as fine as its pixels can show and as the card has room for.

mod body;
mod camera;
mod choose;
mod coats;
mod columns;
mod deep;
mod engine;
mod fall;
mod laid;
mod layers;
mod making;
mod materials;
mod meet;
mod moved;
mod moves;
mod paint;
mod parts;
mod pick;
mod pool;
mod ray;
mod small;
mod solid;
mod surfaces;
mod viewer;

pub use camera::through;
pub use engine::{ByRays, Lag, Late, Left, Rendering, Subjects, Tells};
pub use fall::{Fall, Faller, Rest, Toward};
pub use meet::Facet;
pub use moves::{Carried, Shutter};
pub use orrastra_render::{Iris, Projection, View};
pub use parts::{BOUNDS, Bodies, Empty, HOLD, Part, Parts, Placed, UNLOADED};
pub use pick::Region;
pub use small::{Small, reach, small};
pub use surfaces::Surfaces;
pub use viewer::{Eye, Shown, Viewer};
