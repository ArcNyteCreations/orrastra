// SPDX-License-Identifier: GPL-3.0-or-later
//! Which pixels of a plain view show something else once only tiles of its shapes changed, as by a stroke. A card that slept takes ten times as
//! long for all of them, and the first picture of a stroke is the one a hand waits for.

use std::sync::Arc;

use crate::camera::View;
use crate::subject::{Form, Kind, Rows, Subject, Thing};

/// The pixels of a view that have to be asked anew: from the first corner to before the second.
pub(crate) type OldPixels = [[u32; 2]; 2];

/// What may be seen of a change beside where it is: a picture is taken up to half a pixel beside another.
const BESIDE: f64 = 2.0;

/// Where a view shows one of these otherwise than the other. None: maybe everywhere.
/// Objects, lamps and smoke aren't looked at: no plain view asks for them.
pub(crate) fn pixels(old: &Subject, new: &Subject, view: &View, size: [u32; 2]) -> Option<OldPixels> {
    let as_before = old.forms.len() == new.forms.len()
        && old.things.len() == new.things.len()
        && old.crowds == new.crowds
        && old.larges == new.larges
        && old.materials == new.materials
        && old.moves == new.moves
        && old.strands == new.strands;
    if !as_before {
        return None;
    }
    let pairs = old.forms.iter().zip(&new.forms);
    let forms: Vec<_> = pairs.map(|(a, b)| unlike(a, b)).collect::<Option<_>>()?;
    let most = size.map(f64::from);
    let (mut low, mut high) = (most, [0.0; 2]);
    for (a, b) in old.things.iter().zip(&new.things) {
        let named = |t: &Thing| (t.form, t.material, t.id, t.object);
        if named(a) != named(b) {
            return None;
        }
        let (one, other) = (&old.forms[a.form as usize], &new.forms[b.form as usize]);
        let Some(boxes) = &forms[a.form as usize] else {
            if a.place != b.place {
                return None;
            }
            continue;
        };
        let to_world = from_shape(other, &b.place)?;
        if !is_near(&from_shape(one, &a.place)?, &to_world) {
            return None;
        }
        for ends in boxes {
            for corner in 0..8 {
                let p: [f64; 3] = std::array::from_fn(|k| ends[corner >> k & 1][k]);
                let at = to_world.map(|row| (0..3).map(|k| row[k] * p[k]).sum::<f64>() + row[3]);
                let at = view.pixel(size, at)?;
                low = [0, 1].map(|k| at[k].min(low[k]));
                high = [0, 1].map(|k| at[k].max(high[k]));
            }
        }
    }
    let inside = |k: usize, x: f64| x.clamp(0.0, most[k]) as u32;
    Some([
        [0, 1].map(|k| inside(k, (low[k] - BESIDE).floor())),
        [0, 1].map(|k| inside(k, (high[k] + BESIDE).ceil())),
    ])
}

/// Where a form is another one: boxes in the space of its shape, and None when it is the same. None for both: maybe everywhere.
#[allow(clippy::type_complexity)]
fn unlike(old: &Arc<Form>, new: &Arc<Form>) -> Option<Option<Vec<[[f64; 3]; 2]>>> {
    if Arc::ptr_eq(old, new) {
        return Some(None);
    }
    let (Kind::Recipe(a), Kind::Recipe(b)) = (&old.kind, &new.kind) else {
        return None;
    };
    if a.made_of != b.made_of {
        return None;
    }
    Some(Some(old.shape.as_ref()?.unlike(new.shape.as_ref()?)?))
}

/// From the space of a form's shape to the world. What a shape is written down in can change with its size.
fn from_shape(form: &Form, place: &Rows) -> Option<Rows> {
    let Kind::Recipe(written) = &form.kind else { return None };
    Some(place.map(|row| {
        let [x, y, z] = [0, 1, 2].map(|k| row[k] / written.unit);
        let middle = written.middle;
        [x, y, z, row[3] - (x * middle[0] + y * middle[1] + z * middle[2])]
    }))
}

/// But for what rounding does.
fn is_near(a: &Rows, b: &Rows) -> bool {
    let most = a.as_flattened().iter().fold(0.0, |most: f64, x| most.max(x.abs()));
    let pairs = a.as_flattened().iter().zip(b.as_flattened());
    pairs.into_iter().all(|(a, b)| (a - b).abs() <= 1e-9 * most)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use orrastra_field::{Change, Shape, ShapeKind, Tile, Tiles, Within, long};
    use orrastra_gpu::{Card, Format, Image, Turns};

    use super::*;
    use crate::trials::{self, NOON, block, look, round, upright};
    use crate::{Limits, Looks, Pane, Plainly, Renderer, Seen, Tracer, Wanted};

    /// As strokes leave it: bumps of a radius and a height, each around a place on the shape.
    fn sculpted(of: &Arc<Shape>, bumps: &[([f64; 3], f64, f64)]) -> Arc<Shape> {
        let mut tiles = Tiles::new(1.0 / 64.0);
        let size = tiles.cell * Tiles::CELLS as f64;
        let bump = |p: [f64; 3]| -> f64 {
            let one = |(at, radius, high): &([f64; 3], f64, f64)| {
                let far = long(std::array::from_fn(|k| p[k] - at[k])) / radius;
                high * (1.0 - far * far).max(0.0).powi(2)
            };
            bumps.iter().map(one).sum()
        };
        for i in 0..32i64.pow(3) {
            let tile = [i % 32, i / 32 % 32, i / 1024].map(|x| x - 16);
            let at = |i| Tiles::corner(tile, i).map(|x| x as f64 * tiles.cell);
            let middle: [f64; 3] = tile.map(|x| (x as f64 + 0.5) * size);
            let near = |(at, radius, _): &([f64; 3], f64, f64)| {
                long(std::array::from_fn(|k| middle[k] - at[k])) < radius + size
            };
            if bumps.iter().any(near) {
                let values = (0..Tiles::CORNERS).map(|i| -bump(at(i)) as f32);
                tiles.put(tile, Some(Tile::new(values.collect(), None).into()));
            }
        }
        let room = [[-1.5; 3], [1.5; 3]];
        let all = vec![(Within::Blend, Arc::new(tiles))];
        let (of, change) = (of.clone(), Change::Tiles { all, room });
        Shape::new(ShapeKind::Changed { of, change }, &"sculpt".into())
    }

    /// After a stroke the pixels that it changed are asked alone, and the picture is the one that all of them make: for the first stroke, one
    /// more, its undo, one at the edge of the view, one behind another thing, and one that moves the outline of the shape.
    #[test]
    fn a_stroke_looks_as_in_a_whole_picture() {
        let card = Arc::new(Card::open(None).unwrap());
        let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
        let size = [180, 120];
        let ball = round(1.0);
        let post = block([0.1, 0.1, 1.5]);
        let view = look([0.5, -4.0, 1.5], [0.4, 0.0, 0.3], 0.2);
        let front = ([0.1, -0.95, 0.3], 0.25, 0.08);
        let steps = [
            ("bare", vec![]),
            ("first", vec![front]),
            ("second", vec![front, ([-0.35, -0.9, 0.2], 0.2, -0.1)]),
            ("undone", vec![front]),
            ("at the edge", vec![front, ([-0.75, -0.5, 0.43], 0.3, 0.1)]),
            ("behind a post", vec![front, ([0.75, -0.6, 0.2], 0.2, 0.1)]),
            ("outline", vec![front, ([0.1, 0.0, 1.0], 0.3, 0.2)]),
            ("none", vec![]),
        ];
        let image = || Image::new(&card, size, Format::Color).unwrap();
        let (into, whole) = (image(), image());
        let mut pane = Pane::new(&card, size).unwrap();
        let mut turns = Turns::new(&card).unwrap();
        let mut old: Option<(Plainly, Vec<Seen>)> = None;
        for (name, bumps) in &steps {
            let shape = match bumps.is_empty() {
                true => ball.clone(),
                false => sculpted(&ball, bumps),
            };
            let things = [(0, upright([0.0; 3], 1.0)), (1, upright([0.9, -1.5, 0.0], 1.0))];
            let subject = trials::subject(&[shape, post.clone()], &things, NOON);
            // the post stands before it, and what is picked is seen through that
            let mut marked = subject.clone();
            marked.things.retain(|t| t.id == 0);
            let plainly = Plainly {
                subject: Arc::new(subject),
                view,
                looks: Looks {
                    marked: Some(Arc::new(marked)),
                    tints: [true, false].map(|on| Looks::tint([0.5; 3], on, on)).into(),
                    ..Looks::default()
                },
            };
            let is_part = tracer.plain_part(&mut pane, &plainly, &into).unwrap();
            assert_eq!(is_part, old.is_some(), "{name}");
            if !is_part {
                tracer.plain(&mut pane, &plainly, None, &into).unwrap();
            }
            let is = tracer.seen(&pane).unwrap();
            let mut all = Pane::new(&card, size).unwrap();
            tracer.plain(&mut all, &plainly, None, &whole).unwrap();
            let was = tracer.seen(&all).unwrap();

            let only = old
                .as_ref()
                .map(|(old, _)| pixels(&old.subject, &plainly.subject, &view, size).unwrap());
            let [low, high] = only.unwrap_or([[0; 2], size]);
            let inside = |i: usize| {
                let at = [i as u32 % size[0], i as u32 / size[0]];
                (0..2).all(|k| low[k] <= at[k] && at[k] < high[k])
            };
            let share = (0..is.len()).filter(|i| inside(*i)).count() as f64 / is.len() as f64;
            let changed = old.map_or(0, |(_, old)| is.iter().zip(&old).filter(|(a, b)| a != b).count());
            // beside them a ray may end a part of a pixel elsewhere, as its steps go by the whole shape: the colors are held to each other below
            let differs = |(i, (a, b)): &(usize, (&Seen, &Seen))| match inside(*i) {
                true => a != b,
                false => a.id != b.id,
            };
            let off = is.iter().zip(&was).enumerate().filter(differs).count();
            let [a, b] = [&into, &whole].map(|i| i.read(&mut turns).unwrap());
            let pairs = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
            let colors = pairs.filter(|(a, b)| (0..4).any(|k| a[k].abs_diff(b[k]) > 4)).count();
            println!("{name}: {low:?} to {high:?}, {share:.2} asked, {changed} changed, {off} and {colors} are off");
            assert!(!is_part || share < 0.7 && changed > 100, "{name}");
            assert_eq!((off, colors), (0, 0), "{name}");
            old = Some((plainly, is));
        }
        assert_eq!(card.mistakes(), 0);
    }

    /// A picture of a part is none of those whose mean makes edges smooth: they all come after it.
    #[test]
    fn edges_get_smooth_after_a_stroke() {
        let card = Arc::new(Card::open(None).unwrap());
        let renderer = Renderer::start(Limits::default(), |_| {}).unwrap();
        let _lent = renderer.use_card(&card);
        let ball = round(1.0);
        let view = look([0.5, -4.0, 1.5], [0.4, 0.0, 0.3], 0.2);
        for shape in [ball.clone(), sculpted(&ball, &[([0.1, -0.95, 0.3], 0.25, 0.08)])] {
            let subject = trials::subject(&[shape], &[(0, upright([0.0; 3], 1.0))], NOON);
            let plainly = Plainly {
                subject: Arc::new(subject),
                view,
                looks: Looks::default(),
            };
            let wanted = Wanted {
                plainly,
                size: [90, 60],
                lit: false,
                calm: false,
            };
            let (number, began) = (renderer.view(0, Some(wanted)), Instant::now());
            while !renderer.drawn(0).is_some_and(|d| d.number == number && d.finished) {
                assert!(
                    began.elapsed() < Duration::from_secs(120),
                    "picture {number} stays rough"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// What moved, or is another shape, may change any pixel.
    #[test]
    fn only_strokes_change_a_part() {
        let view = look([0.5, -4.0, 1.5], [0.0; 3], 0.3);
        let bumps = [([0.0, -1.0, 0.0], 0.2, 0.1)];
        let ball = round(1.0);
        let stands = |shape: &Arc<Shape>, x: f64| {
            trials::subject(std::slice::from_ref(shape), &[(0, upright([x, 0.0, 0.0], 1.0))], NOON)
        };
        let sculpt = sculpted(&ball, &bumps);
        let old = stands(&ball, 0.0);
        let find = |new: &Subject, view: &View| pixels(&old, new, view, [300, 200]);
        assert!(find(&stands(&sculpt, 0.0), &view).is_some());
        assert!(find(&stands(&sculpt, 0.1), &view).is_none());
        assert!(find(&stands(&sculpted(&round(1.1), &bumps), 0.0), &view).is_none());
        // the eye is where the stroke is
        assert!(find(&stands(&sculpt, 0.0), &look([0.0, -1.0, 0.0], [0.0; 3], 0.3)).is_none());
    }

    #[test]
    fn a_ray_leads_back_to_its_pixel() {
        let mut view = look([0.5, -4.0, 1.5], [0.0; 3], 0.3);
        (view.pixel, view.shift) = (1.3, [0.1, -0.2]);
        for kind in [view.kind, crate::Projection::Flat { half: 2.0, before: 5.0 }] {
            view.kind = kind;
            let ray = view.ray([300, 200], [70.5, 30.0]).unwrap();
            let at = view
                .pixel([300, 200], std::array::from_fn(|k| ray.from[k] + 7.0 * ray.way[k]))
                .unwrap();
            assert!((at[0] - 70.5).abs() < 1e-6 && (at[1] - 30.0).abs() < 1e-6, "{at:?}");
        }
    }
}
