// SPDX-License-Identifier: GPL-3.0-or-later
//! Large geometry that the engine asks for bit by bit.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use anyhow::Result;
use orrastra_gpu::Card;
use orrastra_render::trials::look;
use orrastra_render::{
    Branch, Detail, Form, Kind, Large, Limits, Looks, Material, Object, Pane, Plainly, Point, Subject, Tracer,
};

const SAME: [[f64; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// A floor whose mesh can't be had the first time.
struct Floor(AtomicBool);

impl Detail for Floor {
    fn whole(&self) -> Option<Branch> {
        Some(Branch {
            place: SAME,
            low: [-5.0, -5.0, 0.0],
            high: [5.0, 5.0, 0.0],
            off: 0.0,
            key: [1; 32],
            bytes: 1000,
            own: [0, 0],
        })
    }

    fn finer(&self, _: &Branch) -> Result<Vec<Branch>> {
        Ok(vec![])
    }

    fn forms(&self, _: &Branch, _: bool) -> Result<Vec<Form>> {
        assert!(self.0.swap(true, SeqCst), "this breaks once, as the test wants it to");
        let corner = |x: f32, y: f32| Point::new([x, y, 0.0], None);
        let corners = [
            corner(-5.0, -5.0),
            corner(5.0, -5.0),
            corner(5.0, 5.0),
            corner(-5.0, 5.0),
        ];
        let form = Form::plain(Kind::Triangles, &corners, &[[0, 1, 2], [0, 2, 3]])?;
        Ok(form.into_iter().collect())
    }
}

/// What went wrong once, as for want of room on the card, is told, and then it is tried again: nothing stays missing.
#[test]
fn a_large_shape_comes_back_after_a_failure() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let mut pane = Pane::new(&card, [32, 32]).unwrap();
    let subject = Arc::new(Subject {
        larges: vec![Large {
            detail: Arc::new(Floor(false.into())),
            place: SAME,
            material: 0,
            id: 7,
            object: 0,
        }],
        materials: vec![Material::plain([0.5; 3])],
        objects: vec![Object::default()],
        ..Subject::default()
    });
    let mut sees = |aside: f64| -> Result<usize> {
        let view = look([aside, 0.0, 6.0], [0.0; 3], 0.5);
        let plainly = Plainly {
            subject: subject.clone(),
            view,
            looks: Looks::default(),
        };
        tracer.watch([(&plainly, pane.size())].into_iter())?;
        tracer.see(&mut pane, &subject, &view, None)?;
        Ok(tracer.seen(&pane)?.iter().filter(|s| s.id == 7).count())
    };
    assert!(sees(0.0).is_err(), "it is told");
    let seen: Vec<usize> = (1..4).map(|i| sees(0.1 * f64::from(i)).unwrap()).collect();
    assert_eq!(seen.last(), Some(&1024), "{seen:?}");
}
