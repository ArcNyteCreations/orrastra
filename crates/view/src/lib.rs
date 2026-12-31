// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view. [`Parts`] is what a scene looks like, worked out in a job from what changed; a [`Viewer`] draws it on the
//! thread that draws. A shape stays what it is: every pixel follows its ray through the recipe of the object it meets. Geometry
//! is drawn as triangles, lines and dots, its copies all at once.

mod body;
mod camera;
mod crowd;
mod engine;
mod making;
mod mesh;
mod parts;
mod pick;
mod small;
mod surfaces;
mod viewer;

pub use camera::through;
pub use orrastra_render::{Projection, View};
pub use parts::{Bodies, Empty, HOLD, Part, Parts, Placed};
pub use pick::Region;
pub use small::{Small, reach, small};
pub use surfaces::Surfaces;
pub use viewer::{Eye, Shown, Viewer};
