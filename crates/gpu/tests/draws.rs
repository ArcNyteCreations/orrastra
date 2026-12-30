// SPDX-License-Identifier: GPL-3.0-or-later
//! The card draws what it is told, and uses Vulkan without mistakes. Runs on any card, or on Mesa's software
//! driver where there is none (CLAUDE.md).

use orrastra_gpu::{Box2, Card, Drawing, Picture};

#[test]
fn a_picture_shows_the_boxes_drawn() {
    let card = Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one");
    println!("drawn by {}", card.name());
    let (gray, amber, blue) = ([43, 43, 43], [245, 168, 46], [10, 20, 200]);
    let boxes = vec![
        Box2 {
            at: [10, 5],
            size: [20, 8],
            color: amber,
        },
        Box2 {
            at: [50, -4],
            size: [999, 10],
            color: blue,
        }, // reaches out of the picture on two sides
        Box2 {
            at: [64, 10],
            size: [5, 5],
            color: amber,
        }, // lies outside it
    ];
    let p = Picture::draw(
        &card,
        &Drawing {
            background: gray,
            boxes,
        },
        64,
        32,
    )
    .unwrap();
    for y in 0..32 {
        for x in 0..64 {
            let want = match (x, y) {
                (10..30, 5..13) => amber,
                (50.., 0..6) => blue,
                _ => gray,
            };
            assert_eq!(p.at(x, y), want, "at {x}, {y}");
        }
    }
    for (width, height) in [(0, 0), (0, 8), (8, 0), (u32::MAX, 8)] {
        assert!(
            Picture::draw(&card, &Drawing::default(), width, height).is_err(),
            "{width} x {height}"
        );
    }
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

#[test]
fn threads_share_the_card() {
    let card = Card::open(None).unwrap();
    std::thread::scope(|s| {
        for n in 0..4 {
            let card = &card;
            s.spawn(move || {
                let drawing = Drawing {
                    background: [n, 0, 0],
                    boxes: vec![],
                };
                for _ in 0..50 {
                    assert_eq!(Picture::draw(card, &drawing, 8, 8).unwrap().at(4, 4), [n, 0, 0]);
                }
            });
        }
    });
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}
