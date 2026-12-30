// SPDX-License-Identifier: GPL-3.0-or-later
//! The card does what it is told, and uses Vulkan without mistakes. Runs on any card, or on Mesa's software
//! driver where there is none (CLAUDE.md).

use std::sync::Arc;
use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, How, Image, Memory, Paint, Turns};

const CODE: Code = orrastra_gpu::code!("drawing");
const GRAY: [f32; 3] = [43.0 / 255.0; 3];
const AMBER: [f32; 3] = [245.0 / 255.0, 168.0 / 255.0, 46.0 / 255.0];

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Box2 {
    at: [i32; 2],
    size: [i32; 2],
    color: [f32; 3],
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Told {
    boxes: u64,
    whole: [f32; 2],
    image: u32,
    _gap: u32,
    sum: u64,
}

fn card() -> Arc<Card> {
    let card = Card::open(None).expect("a Vulkan driver; CLAUDE.md says how to get the software one");
    println!("on {}", card.name());
    Arc::new(card)
}

/// Draws one box, swaps red and blue in a compute step, and counts what that step saw.
fn draw(card: &Arc<Card>, size: [u32; 2], back: [f32; 3], b: Box2) -> (Vec<u8>, u32) {
    let how = How {
        into: Format::Color,
        over: false,
        sorts: false,
    };
    let paint = Paint::new(card, CODE, "corner", "color", how).unwrap();
    let swap = Compute::new(card, CODE, "swap").unwrap();
    let mut turns = Turns::new(card).unwrap();
    let image = Image::new(card, size, Format::Color).unwrap();
    let sum = Buffer::new(card, 4, Memory::Card).unwrap();
    let seen = Buffer::new(card, 4, Memory::Read).unwrap();
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    let told = Told {
        boxes: work.put(&[b]).unwrap(),
        whole: size.map(|s| s as f32),
        image: image.number(),
        sum: sum.address(),
        ..Told::default()
    };
    let zero = Buffer::of(card, &[0u32]).unwrap();
    work.copy(&zero, 0, &sum, 0, 4);
    work.paint(&image, None, Some([back[0], back[1], back[2], 1.0]), |p| {
        p.draw(&paint, &told, 6, 1);
    });
    work.compute(&swap, &told, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
    work.copy(&sum, 0, &seen, 0, 4);
    work.send().unwrap();
    // The card may still be at it: what it uses has to stay until it is done.
    drop((paint, swap, sum, zero));
    let pixels = image.read(&mut turns).unwrap();
    (pixels, seen.read()[0])
}

#[test]
fn steps_see_what_the_ones_before_them_wrote() {
    let card = card();
    let b = Box2 {
        at: [10, 5],
        size: [999, 8], // reaches out of the picture
        color: AMBER,
    };
    let (pixels, seen) = draw(&card, [64, 32], GRAY, b);
    assert_eq!(seen, 64 * 32);
    for (i, p) in pixels.chunks(4).enumerate() {
        let (x, y) = (i % 64, i / 64);
        let want = if x >= 10 && (5..13).contains(&y) {
            [46, 168, 245]
        } else {
            [43, 43, 43]
        };
        assert_eq!(p[..3], want, "at {x}, {y}");
    }
    for size in [[0, 0], [0, 8], [8, 0], [u32::MAX, 8]] {
        assert!(Image::new(&card, size, Format::Color).is_err(), "{size:?}");
    }
    assert_eq!(card.memory_used(), 0, "all that was dropped is given back");
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

#[test]
fn threads_share_the_card() {
    let card = card();
    std::thread::scope(|s| {
        for n in 0..4u8 {
            let card = &card;
            s.spawn(move || {
                let b = Box2 {
                    at: [0, 0],
                    size: [8, 8],
                    color: [f32::from(n) / 255.0, 0.0, 1.0],
                };
                for _ in 0..20 {
                    let (pixels, _) = draw(card, [16, 8], GRAY, b);
                    assert_eq!(pixels[..3], [255, 0, n]);
                }
            });
        }
    });
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

/// Each of these went wrong once: found in the review of pull request 2.
#[test]
fn what_is_dropped_goes_when_the_card_is_done() {
    let card = card();
    let begin = |turns: &mut Turns| turns.begin(Duration::MAX).unwrap().is_some();

    // One that sent its work and rests must not keep what others drop.
    let mut rests = Turns::new(&card).unwrap();
    rests.begin(Duration::MAX).unwrap().unwrap().send().unwrap();
    let mut turns = Turns::new(&card).unwrap();
    for _ in 0..8 {
        let big = Buffer::new(&card, 16 << 20, Memory::Card).unwrap();
        turns.begin(Duration::MAX).unwrap().unwrap().send().unwrap();
        drop(big);
        turns.finish().unwrap();
    }
    std::thread::sleep(Duration::from_millis(200)); // the resting one's work is done by now
    assert_eq!(card.memory_used(), 0);

    // An image dropped before its first use: later work must not touch it, work that already names it has to.
    for _ in 0..3 {
        turns.begin(Duration::MAX).unwrap().unwrap().send().unwrap();
        drop(Image::new(&card, [64, 64], Format::Color).unwrap());
    }
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    let image = Image::new(&card, [64, 64], Format::Color).unwrap();
    work.paint(&image, None, Some([0.0; 4]), |_| {});
    drop(image);
    work.send().unwrap();
    std::thread::scope(|s| {
        for n in 0..6 {
            let card = &card;
            s.spawn(move || {
                let mut turns = Turns::new(card).unwrap();
                for _ in 0..300 {
                    if n % 2 == 0 {
                        drop(Image::new(card, [8, 8], Format::Color).unwrap());
                    } else {
                        turns.begin(Duration::MAX).unwrap().unwrap().send().unwrap();
                    }
                }
            });
        }
    });

    // A turn that is dropped is as if it never was.
    for _ in 0..2 {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        work.part("a");
        work.part("b");
    }
    assert!(begin(&mut turns) && begin(&mut turns));

    // Nor does it hide that the card is busy with the one before it.
    let big = Image::new(&card, [4096, 4096], Format::Color).unwrap();
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    for _ in 0..20 {
        work.paint(&big, None, Some([0.0; 4]), |_| {});
    }
    work.send().unwrap();
    drop(turns.begin(Duration::MAX).unwrap().unwrap());
    assert!(turns.free(true, Duration::MAX).unwrap());
    assert!(turns.begin(Duration::ZERO).unwrap().is_some());
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

/// What another toolkit does that draws with our card: its own extensions, our handles, the queue to itself for a while.
#[test]
fn the_card_can_be_shared() {
    let card = Arc::new(Card::open_with(None, &[c"VK_KHR_surface"], &[c"VK_KHR_swapchain"]).unwrap());
    assert!(Card::open_with(None, &[], &[c"VK_no_such_thing"]).is_err());
    let raw = card.raw();
    assert!(
        [raw.instance, raw.physical_device, raw.device, raw.queue]
            .iter()
            .all(|h| *h != 0)
    );
    let mut turns = Turns::new(&card).unwrap();
    let work = turns.begin(Duration::MAX).unwrap().unwrap();
    std::thread::scope(|s| {
        let held = card.hold();
        let sends = s.spawn(move || work.send().unwrap());
        drop(Image::new(&card, [8, 8], Format::Color).unwrap()); // images come and go meanwhile
        std::thread::sleep(Duration::from_millis(50));
        assert!(!sends.is_finished(), "ours waits while the queue is held");
        drop(held);
    });
    turns.finish().unwrap();
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}
