// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets for a plain view.

use std::collections::HashSet;
use std::sync::Arc;

use orrastra_render::{Look, Looks, Plainly, Subject, View};
use orrastra_scene::Name;

use crate::viewer::Shown;

/// Of every object when a view doesn't show each in its own color, and of a material that has no single one.
pub(crate) const GRAY: [f32; 3] = [0.62, 0.62, 0.63];

impl Shown {
    /// The same for the engine. Its subject was made of [`Shown::parts`].
    pub fn plainly(&self, subject: &Arc<Subject>) -> Plainly {
        Plainly {
            subject: subject.clone(),
            view: self.view(),
            looks: self.looks(subject),
        }
    }

    /// Where the engine takes it from, and through what.
    pub fn view(&self) -> View {
        View {
            iris: self.lens,
            ..self.eye.view()
        }
    }

    /// The colors of its objects, and what gets a line around it.
    pub fn looks(&self, subject: &Subject) -> Looks {
        let picked: HashSet<&Name> = self.picked.iter().collect();
        let all = self.parts.all.iter();
        let tints = all.map(|part| {
            let color = if self.colors { part.color } else { GRAY };
            let is_active = self.active.as_ref() == Some(&part.object);
            Looks::tint(color, picked.contains(&part.object), is_active)
        });
        let materials = subject.materials.iter().filter(|_| self.by_material);
        let tones: Vec<u32> = materials
            .map(|m| match m.look {
                Look::Principled(look) => Looks::tint(look.base_color, false, false),
                Look::OpenPbr(look) => Looks::tint(look.base_color, false, false),
            })
            .collect();
        let number = |name: &Name| self.parts.places.get(name).copied();
        let hover = self.hover.as_ref().and_then(number);
        // what one looks through shows by its color that it is picked
        let picked = self.picked.iter().filter(|_| self.xray.is_none());
        let marked: HashSet<u32> = picked.filter_map(number).chain(hover).collect();
        let things = subject.things.iter().filter(|t| marked.contains(&t.id));
        let crowds = subject.crowds.iter().filter(|c| marked.contains(&c.id));
        let larges = subject.larges.iter().filter(|l| marked.contains(&l.id));
        let marked = (!marked.is_empty()).then(|| {
            Arc::new(Subject {
                things: things.copied().collect(),
                crowds: crowds.cloned().collect(),
                larges: larges.cloned().collect(),
                ..subject.clone()
            })
        });
        Looks {
            tones: tones.len(),
            tints: tints.chain(tones).collect(),
            marked,
            hover,
            clear: self.xray,
            grid: self.grid,
            axes: self.axes,
            stripes: self.stripes,
            sides: self.sides,
            peaking: self.peaking,
            cavity: self.cavity,
            shine: self.shine,
            wires: self.wires,
            side: self.eye.side,
            major: (self.eye.grid() * 10.0) as f32,
            masked: self.masked.as_ref().and_then(|(object, masked)| {
                let (id, place) = self.parts.placed(object)?;
                Some((masked.clone(), id, place))
            }),
        }
    }
}
