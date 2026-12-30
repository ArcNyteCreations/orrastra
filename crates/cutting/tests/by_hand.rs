// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person sees and gets while cutting by hand. The old app lost the cut at two moments: the first drag, and thin cuts
//! after letting go.

use std::sync::Arc;
use std::time::Duration;

use orrastra_cutting::look::Look;
use orrastra_cutting::marks::Letters;
use orrastra_cutting::measure::{draw, shown};
use orrastra_cutting::part::{Kind, example};
use orrastra_cutting::tool::{Button, Key, Tool};
use orrastra_gpu::{Card, Format, Image, Turns};

const SIZE: [f32; 2] = [960.0, 540.0];

/// The picture a moving hand gets: the first one, with a single ray for each pixel. Without the flat marks.
fn seen(card: &Arc<Card>, look: &mut Look, tool: &Tool, letters: &Letters) -> Vec<u8> {
    first(card, look, tool, letters, 1)
}

fn first(card: &Arc<Card>, look: &mut Look, tool: &Tool, letters: &Letters, rays: u32) -> Vec<u8> {
    let mut turns = Turns::new(card).unwrap();
    let canvas = Image::new(card, SIZE.map(|s| s as u32), Format::Color).unwrap();
    let mut shown = shown(tool, letters);
    (shown.marks, shown.lit) = (vec![], [None; 2]);
    look.fixed = Some(rays);
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    look.draw(&mut work, &canvas, &shown).unwrap();
    work.send().unwrap();
    canvas.read(&mut turns).unwrap()
}

/// Draws another part from another place in another size, so nothing of the pictures before is left to go on from. A new
/// `Look` would do the same, but the software driver takes seconds to make its programs.
fn forget(card: &Arc<Card>, look: &mut Look, letters: &Letters) {
    let mut turns = Turns::new(card).unwrap();
    let canvas = Image::new(card, [16, 9], Format::Color).unwrap();
    let mut tool = Tool::new([16.0, 9.0], 1.0);
    tool.camera.yaw += 1.0;
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    look.draw(&mut work, &canvas, &shown(&tool, letters)).unwrap();
    work.send().unwrap();
    turns.finish().unwrap();
}

/// The same once the hand has rested: with all rays.
fn rested(card: &Arc<Card>, look: &mut Look, tool: &Tool, letters: &Letters) -> Vec<u8> {
    look.fixed = None;
    let mut shown = shown(tool, letters);
    (shown.marks, shown.lit) = (vec![], [None; 2]);
    draw(card, look, &shown).unwrap()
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
    // from so far away that the line is two thirds of a pixel wide, and nearly along the face
    for (far, pitch) in [(2200.0, 0.75), (900.0, 0.25)] {
        (tool.camera.far, tool.camera.pitch) = (far, pitch);
        let now = seen(&card, &mut look, &tool, &letters);
        let cut = tool.cuts.pop().unwrap();
        let bare = seen(&card, &mut look, &tool, &letters);
        tool.cuts.push(cut);
        let share = visible(&tool, &now, &bare);
        println!("{far} away at {pitch}: {share}");
        assert!(share > 0.6, "{far} away at {pitch}, {share} of the line shows");
    }
    // once the hand rests all of it shows
    tool.camera.far = 2200.0;
    tool.camera.pitch = 0.75;
    let now = rested(&card, &mut look, &tool, &letters);
    let cut = tool.cuts.pop().unwrap();
    let bare = rested(&card, &mut look, &tool, &letters);
    tool.cuts.push(cut);
    let share = visible(&tool, &now, &bare);
    assert!(share > 0.98, "at rest, {share} of the line shows");
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

#[test]
fn what_the_hand_does_not_touch_stays_still() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one"));
    let letters = Letters::new(14.0).unwrap();
    let mut look = Look::new(&card, &letters).unwrap();
    look.rest = Duration::MAX; // the card here is too slow to tell a pause from a rest
    let mut turns = Turns::new(&card).unwrap();
    let canvas = Image::new(&card, SIZE.map(|s| s as u32), Format::Color).unwrap();
    let mut tool = Tool::new(SIZE, 1.0);
    tool.cuts = example(50);
    let mut picture = |tool: &Tool, hover: Option<usize>| {
        let mut shown = shown(tool, &letters);
        (shown.marks, shown.lit) = (vec![], [None, hover]);
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        look.draw(&mut work, &canvas, &shown).unwrap();
        work.send().unwrap();
        canvas.read(&mut turns).unwrap()
    };
    let first = picture(&tool, None);
    // the slots in the front face, far from everything that changes below
    let at = tool.camera.seen([-60.0, -130.0, 0.0]).unwrap().map(|v| v as usize);
    let slots = |p: &[u8]| -> Vec<u8> {
        let row = |y| 4 * (y * SIZE[0] as usize + at[0] - 60)..4 * (y * SIZE[0] as usize + at[0] + 60);
        (at[1] - 30..at[1] + 30).flat_map(|y| p[row(y)].to_vec()).collect()
    };
    for i in 0..6 {
        tool.cuts[2].half[0] -= 0.7 * (i % 2) as f32; // every other picture the hand has paused
        let now = picture(&tool, None);
        assert!(
            slots(&now) == slots(&first),
            "picture {i} of the drag changed the slots"
        );
    }
    // the pointer passes over the round hole: only that lights up
    let (before, lit) = (picture(&tool, None), picture(&tool, Some(3 + 2)));
    assert!(before != lit, "the cut lights up");
    assert!(slots(&lit) == slots(&first), "lighting one cut changed the slots");
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

#[test]
fn a_heavy_view_after_a_light_one_does_not_stay_slow() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one"));
    let letters = Letters::new(14.0).unwrap();
    let mut look = Look::new(&card, &letters).unwrap();
    look.rest = Duration::ZERO;
    let mut turns = Turns::new(&card).unwrap();
    let mut picture = |tool: &Tool, size: [u32; 2]| {
        let canvas = Image::new(&card, size, Format::Color).unwrap();
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        look.draw(&mut work, &canvas, &shown(tool, &letters)).unwrap();
        work.send().unwrap();
        turns.finish().unwrap();
        (look.rays(), look.finished())
    };
    // a few pixels of the bare block, until the picture is finished
    let mut tool = Tool::new(SIZE, 1.0);
    while !picture(&tool, [16, 9]).1 {}
    tool.camera.yaw += 0.01;
    let rays = picture(&tool, [16, 9]).0;
    assert!(rays > 1, "{rays} rays in a light view");
    // then 50 cuts in a window, which keep moving: a hundred times over the budget on the software driver
    tool.cuts = example(50);
    let rays = [0; 4].map(|_| {
        tool.camera.yaw += 0.01;
        picture(&tool, SIZE.map(|s| s as u32)).0
    });
    // on a real card this may be a light view too
    assert!(rays[3] == 1 || !card.name().contains("llvmpipe"), "{rays:?}");
}

#[test]
fn only_what_a_change_touches_is_drawn_again_and_nothing_is_missed() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one"));
    let letters = Letters::new(14.0).unwrap();
    type Change = Box<dyn Fn(&mut Tool)>;
    let changes: [(&str, Change); 6] = [
        // tall, so it stands before the open and its shadow falls far over the face
        (
            "a block is raised",
            Box::new(|t| {
                let mut new = t.cuts[0];
                (new.kind, new.place.at, new.half, new.depth) =
                    (Kind::Raise, [-150.0, -60.0, 40.0], [15.0, 10.0], 130.0);
                t.cuts.push(new);
            }),
        ),
        ("it moves", Box::new(|t| t.cuts.last_mut().unwrap().place.at[0] -= 25.0)),
        ("a hole grows", Box::new(|t| t.cuts[2].half[0] += 9.0)),
        ("a big bevel", Box::new(|t| t.cuts[0].bevel.size = 4.0)),
        (
            "a cut in the middle of the list goes",
            Box::new(|t| {
                t.cuts.remove(20);
            }),
        ),
        (
            "the block goes",
            Box::new(|t| {
                t.cuts.pop();
            }),
        ),
    ];
    // one goes on from change to change, the other starts anew for each
    let [mut look, mut anew] = [(); 2].map(|()| Look::new(&card, &letters).unwrap());
    // with one ray a pixel a moving picture is drawn another way than with more
    for rays in [1, 2] {
        let mut tool = Tool::new(SIZE, 1.0);
        forget(&card, &mut look, &letters);
        tool.cuts = example(50);
        first(&card, &mut look, &tool, &letters, rays);
        for (what, change) in &changes {
            change(&mut tool);
            let now = first(&card, &mut look, &tool, &letters, rays);
            forget(&card, &mut anew, &letters);
            let fresh = first(&card, &mut anew, &tool, &letters, rays);
            // on an edge single pixels may fall to either side when the cells lie elsewhere, so look for 3 x 3 that differ
            let wide = SIZE[0] as usize;
            let differs = |i: usize| now[4 * i].abs_diff(fresh[4 * i]) > 12;
            let off = (wide + 1..now.len() / 4 - wide - 1)
                .filter(|&i| {
                    let mut near = [i - wide - 1, i - 1, i + wide - 1].into_iter().flat_map(|a| a..a + 3);
                    differs(i) && near.all(differs)
                })
                .count();
            assert_eq!(off, 0, "{what}: spots that differ from a new picture");
        }
    }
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

/// Turning the wheel or pressing another button in the middle of a change once threw away every cut.
#[test]
fn no_cut_is_lost_when_two_things_happen_at_once() {
    let mut tool = Tool::new(SIZE, 1.0);
    tool.cuts = example(10);
    tool.selected = Some(2);
    let old = tool.cuts.clone();
    // a slider is where the wheel changes the cut and not the view
    let camera = tool.camera;
    let slider = (0..120 * 68).map(|i| [(i % 120 * 8) as f32, (i / 120 * 8) as f32]);
    let slider = slider.into_iter().find(|at| {
        tool.moved(*at);
        tool.wheel(1.0);
        tool.camera = camera;
        std::mem::replace(&mut tool.cuts, old.clone()) != old
    });
    let slider = slider.expect("the strip is beside the cut");
    let grip = tool.camera.seen(old[2].place.at).unwrap();
    for from in [slider, grip] {
        for middle in [false, true] {
            for escape in [false, true] {
                tool.camera = camera;
                tool.moved(from);
                tool.pressed(Button::Left);
                tool.moved([from[0] + 9.0, from[1]]);
                if middle {
                    tool.pressed(Button::Middle);
                    tool.released(Button::Middle);
                } else {
                    tool.wheel(1.0);
                }
                assert_ne!(tool.cuts, old);
                if escape {
                    tool.key(Key::Escape);
                }
                tool.released(Button::Left);
                if !escape {
                    tool.key(Key::Undo);
                }
                assert!(tool.cuts == old, "from {from:?}, middle {middle}, escape {escape}");
            }
        }
    }
    // typing, then the wheel: both are steps to undo
    tool.moved(slider);
    tool.pressed(Button::Left);
    tool.released(Button::Left);
    tool.key(Key::Letter('5'));
    tool.wheel(1.0);
    tool.key(Key::Enter);
    tool.key(Key::Undo);
    tool.key(Key::Undo);
    assert_eq!(tool.cuts, old);
}

#[test]
fn a_full_part_refuses_another_cut() {
    let mut tool = Tool::new(SIZE, 1.0);
    tool.cuts = example(50).into_iter().cycle().take(125).collect();
    let from = tool.camera.seen([-120.0, -60.0, 40.0]).unwrap();
    tool.moved(from);
    tool.pressed(Button::Left);
    tool.moved([from[0] + 30.0, from[1] + 30.0]);
    tool.released(Button::Left);
    assert_eq!(tool.cuts.len(), 125);
    assert!(tool.recipe().packed().is_ok());
}
