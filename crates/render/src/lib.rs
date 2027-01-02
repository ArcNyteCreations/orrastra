// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture engine: a picture from paths of light, and the only way there is to work one out. It knows shapes, materials and light as
//! plain numbers ([`Subject`]), and nothing of scenes, windows or the 3D view.
//!
//! - A [`Tracer`] makes one picture on one card, work by work. Paths wait in queues on the card between their bounces; each work brings
//!   as many of them to their next surface as fit its time.
//! - A [`Renderer`] keeps a thread that gives a [`Tracer`] all it needs, for whoever draws a window on the same card.
//!
//! [`judge`] compares pictures. A [`reference()`] is what others are held to.
//!
//! The programs are in `shaders`: `bounce.slang` is what happens at a surface, `rays.slang` and `walk.slang` find it.

mod calm;
mod camera;
mod detail;
mod elsewhere;
mod fog;
pub mod judge;
mod lights;
mod masked;
mod matcap;
mod material;
mod moved;
mod pace;
mod pages;
mod paths;
mod placed;
mod plain;
mod programs;
mod recipes;
mod reference;
mod renderer;
mod screen;
mod shutter;
mod smoke;
mod solid;
mod strands;
mod subject;
mod surface;
mod tables;
mod tracer;
mod tree;
pub mod trials;

pub use calm::Calm;
pub use camera::{Bend, Iris, Part, Projection, Ray, View};
pub use detail::{Branch, Detail};
pub use elsewhere::{MAKE, can_make_elsewhere, make_here};
pub use fog::Fog;
pub use lights::{Doors, Front, Lamp, LampKind, Slide};
pub use masked::{Masked, MaskedOnCard, MaskedThere};
pub use matcap::{MATCAPS, MatCap};
pub use material::{
    Column, GlassShadow, KNOWN, Lobe, Look, Material, Mixed, Mixture, NITS, OpenPbr, Principled, Relief, Slot,
};
pub use moved::{Finder, Moved, Sight};
pub use plain::{Plain, Point};
pub use reference::{Reference, reference};
pub use renderer::{Drawn, Follows, Heard, OnCard, Order, Renderer, Shown, Wanted};
pub use screen::{Lay, ToScreen};
pub use shutter::{Exposure, Lines, Rolling};
pub use smoke::Smoke;
pub use solid::{Cavity, Looks, Pane, Seen, Shine};
pub use subject::{Crowd, CrowdPlaced, Form, Kind, Large, Moves, Object, Rows, Strands, Subject, Thing};
pub use surface::{ONLY_WAY, Spot, Surface, Way};
pub use tracer::{Done, Given, Limits, Load, Pixel, Plainly, Quality, Saved, Tracer};
