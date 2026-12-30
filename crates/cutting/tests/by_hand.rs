// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person sees and gets while cutting by hand. The old app lost the cut at two moments: the first drag, and thin cuts
//! after letting go.

use std::sync::Arc;
use std::time::Duration;

use orrastra_cutting::look::Look;
use orrastra_cutting::marks::Letters;
use orrastra_cutting::measure::shown;
use orrastra_cutting::part::{Kind, example};
use orrastra_cutting::tool::{Button, Key, Tool};
use orrastra_gpu::{Card, Format, Image, Turns};

const SIZE: [f32; 2] = [960.0, 540.0];

/// The picture a moving hand gets: the first one, with a single ray for each pixel. Without the flat marks.
fn seen(card: &Arc<Card>, look: &mut Look, tool: &Tool, letters: &Letters) -> Vec<u8> {
    let mut turns = Turns::new(card).unwrap();
    let canvas = Image::new(card, SIZE.map(|s| s as u32), Format::Color).unwrap();
    let mut shown = shown(tool, letters);
    (shown.marks, shown.lit) = (vec![], [None; 2]);
    look.fixed = Some(1);
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    look.draw(&mut work, &canvas, &shown).unwrap();
    work.send().unwrap();
    canvas.read(&mut turns).unwrap()
}

/// Of the spots along the newest cut's outline, the share where the picture differs from the one before the cut.
fn visible(tool: &Tool, now: &[u8], before: &[u8]) -> f32 {
    let cut = tool.cuts.last().unwrap();
    let (place, [w, h]) = (cut.turned(), cut.half);
    let spots = (0..200).map(|i| {
        let t = (i % 50) as f32 / 25.0 - 1.0;
        match i / 50 {
            0 => [t * w * 0.9, h],
            1 => [t * w * 0.9, -h],
            2 => [w, t * h * 0.9],
            _ => [-w, t * h * 0.9],
        }
    });
    let shows = |[x, y]: [f32; 2]| {
        let at = tool.camera.seen(place.outside([x, y, 0.0])).unwrap();
        (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                let i = 4 * ((at[1] as i32 + dy) * SIZE[0] as i32 + at[0] as i32 + dx) as usize;
                now[i].abs_diff(before[i]) > 12
            })
        })
    };
    spots.filter(|&s| shows(s)).count() as f32 / 200.0
}

#[test]
fn a_thin_cut_shows_from_the_first_drag_on() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one"));
    let letters = Letters::new(14.0).unwrap();
    let mut look = Look::new(&card, &letters).unwrap();
    let mut tool = Tool::new(SIZE, 1.0);
    let before = seen(&card, &mut look, &tool, &letters);
    // the ring: right click, and the panel line lies down and to the left
    tool.moved([400.0, 250.0]);
    tool.pressed(Button::Right);
    tool.released(Button::Right);
    tool.moved([340.0, 310.0]);
    tool.pressed(Button::Left);
    tool.released(Button::Left);
    // a line 1.5 mm wide on a part 400 mm long, about one pixel here
    let from = tool.camera.seen([-120.0, -60.0, 40.0]).unwrap();
    tool.moved(from);
    tool.pressed(Button::Left);
    for to in [[-90.0, -30.0, 40.0], [-60.0, 0.0, 40.0], [0.0, 60.0, 40.0]] {
        tool.moved(tool.camera.seen(to).unwrap());
        assert_eq!(tool.cuts.last().map(|c| c.kind), Some(Kind::Groove));
        let share = visible(&tool, &seen(&card, &mut look, &tool, &letters), &before);
        assert!(share > 0.95, "while drawing to {to:?}, {share} of the line shows");
    }
    tool.released(Button::Left);
    tool.moved([500.0, 300.0]);
    tool.pressed(Button::Left);
    tool.released(Button::Left);
    let share = visible(&tool, &seen(&card, &mut look, &tool, &letters), &before);
    assert!(share > 0.95, "after letting go, {share} of the line shows");
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

#[test]
fn an_old_cut_can_be_changed_and_put_back() {
    let mut tool = Tool::new(SIZE, 1.0);
    tool.cuts = example(50);
    let old = tool.cuts.clone();
    let drag = |tool: &mut Tool, from: [f32; 2], to: [f32; 2]| {
        tool.moved(from);
        tool.pressed(Button::Left);
        tool.moved([0.5 * (from[0] + to[0]), 0.5 * (from[1] + to[1])]);
        tool.moved(to);
        tool.released(Button::Left);
    };
    // a click on the wall of the round hole picks it, and its settings come back
    let wall = tool.camera.seen([110.0 + 31.0, 32.0, 95.0]).unwrap();
    drag(&mut tool, wall, wall);
    assert_eq!(tool.selected, Some(2), "the hole was clicked");
    // its middle handle moves it over the face
    let from = tool.camera.seen(old[2].place.at).unwrap();
    let to = tool.camera.seen([100.0, 5.0, 105.0]).unwrap();
    drag(&mut tool, from, to);
    let at = tool.cuts[2].place.at;
    assert!(
        (at[0] - 100.0).abs() < 0.1 && (at[1] - 5.0).abs() < 0.1,
        "moved to {at:?}"
    );
    assert!(
        (0..50).all(|i| i == 2 || tool.cuts[i] == old[i]),
        "nothing else changed"
    );
    tool.key(Key::Undo);
    assert_eq!(tool.cuts, old);
    tool.key(Key::Redo);
    assert_eq!(tool.cuts[2].place.at, at);
    // giving up in the middle of a drag puts it back too
    let now = tool.cuts.clone();
    tool.moved(to);
    tool.pressed(Button::Left);
    tool.moved(from);
    assert_ne!(tool.cuts, now);
    tool.key(Key::Escape);
    tool.released(Button::Left);
    assert_eq!(tool.cuts, now);
}
