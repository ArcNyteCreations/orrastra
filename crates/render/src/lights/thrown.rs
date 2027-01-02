// SPDX-License-Identifier: GPL-3.0-or-later
//! Where chosen lamps send their light, for the bright patterns that glass and mirrors throw: shaders/thrown.slang.

use orrastra_field::V3;

use super::{DISK, SUN, THROWN};
use crate::paths::{AimOnCard, LampOnCard};

/// Every line asks all boxes of its lamp, so things that are near each other share one.
const MOST: usize = 8;

type Around = [V3; 2];

fn both(a: &Around, b: &Around) -> Around {
    [
        std::array::from_fn(|k| a[0][k].min(b[0][k])),
        std::array::from_fn(|k| a[1][k].max(b[1][k])),
    ]
}

fn size(a: &Around) -> f32 {
    let [x, y, z]: V3 = std::array::from_fn(|k| a[1][k] - a[0][k]);
    2.0 * (x * y + y * z + z * x)
}

/// `things`: the boxes of all that throws such patterns. Empty when no lamp is to.
pub(crate) fn aims(lamps: &[LampOnCard], things: Vec<Around>) -> Vec<AimOnCard> {
    let mut boxes: Vec<Around> = vec![];
    for one in things {
        boxes.push(one);
        if boxes.len() > MOST {
            let pairs = (1..boxes.len()).flat_map(|b| (0..b).map(move |a| (a, b)));
            let more = |&(a, b): &(usize, usize)| size(&both(&boxes[a], &boxes[b])) - size(&boxes[a]) - size(&boxes[b]);
            let (a, b) = pairs
                .min_by(|x, y| more(x).total_cmp(&more(y)))
                .expect("there are some");
            let last = boxes.swap_remove(b);
            boxes[a] = both(&boxes[a], &last);
        }
    }
    let mut aims = vec![];
    for (number, lamp) in (0..).zip(lamps).filter(|(_, l)| l.flags & THROWN != 0) {
        // about how much light gets there; a wrong guess makes grain and no wrong picture
        let bright = lamp.light.iter().sum::<f32>();
        let large = match lamp.kind {
            SUN => lamp.half_x,
            2..=DISK if lamp.half_y > 0.0 => 4.0 * lamp.half_x * lamp.half_y,
            _ => 3.0 * lamp.half_x * lamp.half_x,
        };
        for around in &boxes {
            let off: f32 = (0..3)
                .map(|k| 0.5 * (around[0][k] + around[1][k]) - lamp.at[k])
                .map(|x| x * x)
                .sum();
            let far = if lamp.kind == SUN { 1.0 } else { off + size(around) };
            aims.push(AimOnCard {
                low: around[0],
                lamp: number,
                high: around[1],
                share: (bright * large * size(around) / far).max(1e-30),
                ..Default::default()
            });
        }
    }
    let all: f32 = aims.iter().map(|a| a.share).sum();
    let mut upto = 0.0;
    for aim in &mut aims {
        // the faintest is not forgotten either
        aim.share = 0.9 * aim.share / all + 0.1 / (lamps.len() * boxes.len()) as f32;
        upto += aim.share;
        aim.upto = upto;
    }
    for aim in &mut aims {
        (aim.share, aim.upto) = (aim.share / upto, aim.upto / upto);
    }
    aims
}
