// SPDX-License-Identifier: GPL-3.0-or-later
//! What brushes may not touch, which plain views show darker.

use std::sync::Arc;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_geometry::Coat;
use orrastra_gpu::{Buffer, Memory, Work};

use crate::placed::undone;
use crate::subject::Rows;

/// Of one object.
#[derive(Clone, Debug)]
pub struct Masked {
    /// In the object's own space, and the channel of it that says how much is masked.
    pub coat: Arc<Coat>,
    pub channel: u32,
    /// What the coat leaves free is masked.
    pub inverted: bool,
}

impl PartialEq for Masked {
    fn eq(&self, o: &Masked) -> bool {
        Arc::ptr_eq(&self.coat, &o.coat) && (self.channel, self.inverted) == (o.channel, o.inverted)
    }
}

/// `Masked` in shaders/masked.slang.
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub struct MaskedOnCard {
    words: u64,
    channel: u32,
    inverted: u32,
    id: u32,
    spare: u32,
    back: [[f32; 4]; 3],
    rows: [[f32; 4]; 3],
}

/// The last coat of a mask that whoever draws has used, on the card.
#[derive(Default)]
pub struct MaskedThere(Option<(Arc<Coat>, Buffer)>);

impl MaskedThere {
    /// Sends what of it is not there yet.
    pub fn ready(&mut self, work: &mut Work, masked: Option<&Masked>) -> Result<()> {
        let Some(Masked { coat, .. }) = masked else {
            self.0 = None;
            return Ok(());
        };
        let mut old = self.0.take();
        if old.as_ref().is_some_and(|(of, _)| Arc::ptr_eq(of, coat)) {
            self.0 = old;
            return Ok(());
        }
        let bytes = 4 * coat.many() as u64;
        old = old.filter(|(of, there)| coat.goes_on(of) && bytes <= there.bytes());
        let (of, there) = match old {
            Some((of, there)) => (Some(of), there),
            // with room for some more strokes
            None => (None, Buffer::new(work.card(), bytes + bytes / 4, Memory::Card)?),
        };
        for (at, words) in coat.unlike(of.as_deref()) {
            work.write(bytemuck::cast_slice(words), &there, 4 * at as u64)?;
        }
        self.0 = Some((coat.clone(), there));
        Ok(())
    }

    /// What the card is told of it. `place`: where the thing `id` stands. Nothing is masked before [`MaskedThere::ready`].
    pub fn told(&self, masked: Option<&Masked>, id: u32, place: &Rows, eye: [f64; 3]) -> MaskedOnCard {
        let (Some(masked), Some((_, words))) = (masked, &self.0) else {
            return MaskedOnCard::default();
        };
        let back = undone(place).map(|row| {
            let at = (0..3).map(|k| row[k] * (eye[k] - place[k][3])).sum();
            [row[0], row[1], row[2], at]
        });
        if !back.as_flattened().iter().all(|x| x.is_finite()) {
            return MaskedOnCard::default(); // it is flat
        }
        MaskedOnCard {
            words: words.address(),
            channel: masked.channel,
            inverted: masked.inverted.into(),
            id,
            spare: 0,
            back: back.map(|row| row.map(|x| x as f32)),
            rows: place.map(|[x, y, z, _]| [x as f32, y as f32, z as f32, 0.0]),
        }
    }

    pub fn bytes(&self) -> u64 {
        self.0.as_ref().map_or(0, |(_, there)| there.bytes())
    }
}
