// SPDX-License-Identifier: GPL-3.0-or-later
//! The card does what it is told, and uses Vulkan without mistakes. Runs on any card, or on Mesa's software
//! driver where there is none (CLAUDE.md).

use std::sync::Arc;
use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{
    BoxTree, Buffer, Card, Code, Compute, Format, How, Image, Memory, Paint, Placed, PlacedTree, Turns,
};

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

/// Steps that are kept go to the card together, in their order, whoever asks for them: the next work, or one that waits.
#[test]
fn kept_steps_go_together() {
    let card = card();
    let mut turns = Turns::new(&card).unwrap();
    let sent = || card.works().unwrap()[0];
    let (there, back) = (Buffer::new(&card, 400, Memory::Card).unwrap(), |n| {
        Buffer::new(&card, n, Memory::Read).unwrap()
    });
    let before = sent();
    let all = back(400);
    for i in 0..100u32 {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        work.write(&i.to_le_bytes(), &there, u64::from(i) * 4).unwrap();
        work.copy(&there, 0, &all, 0, 400);
        work.keep().unwrap();
    }
    // one that breaks off takes nothing with it
    drop(turns.begin(Duration::MAX).unwrap().unwrap());
    turns.finish().unwrap();
    assert_eq!(all.read::<u32>(), (0..100).collect::<Vec<_>>());
    assert_eq!(sent() - before, 2, "so many only hold on to so much");
    // large ones don't all wait, and leave no room behind that nobody needs
    drop(all);
    for _ in 0..40 {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        work.put(&[0u8; 900_000]).unwrap();
        work.keep().unwrap();
    }
    for _ in 0..4 {
        turns.begin(Duration::MAX).unwrap().unwrap().send().unwrap();
    }
    turns.finish().unwrap();
    assert!(card.memory_used() <= 2 << 20, "{} bytes", card.memory_used());
    // one that is never handed over holds nothing back
    let mut left = Turns::new(&card).unwrap();
    left.begin(Duration::MAX).unwrap().unwrap().keep().unwrap();
    drop((left, turns, there));
    assert_eq!(card.memory_used(), 0);
    assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
}

/// The driver's own store can be full, so Orrastra keeps its programs itself. A damaged file must not hurt: drivers trust it.
/// (Mesa's software driver puts nothing but its name in the data. Whether it saves time shows only on a real card.)
#[test]
fn programs_are_kept_for_the_next_start() {
    let folder = std::env::temp_dir().join(format!("orrastra-programs-{}", std::process::id()));
    let start = || {
        let card = card();
        card.keep_programs(&folder);
        let b = Box2 {
            at: [8, 8],
            size: [16, 16],
            color: AMBER,
        };
        let drawn = draw(&card, [32, 32], GRAY, b);
        card.save_programs();
        assert_eq!(card.mistakes(), 0);
        drawn
    };
    let files = || -> Vec<_> {
        let all = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path());
        // beside it lie the names of what was wanted, and what two processes keep each other out with
        all.filter(|f| f.extension().is_none_or(|e| e != "txt" && e != "lock"))
            .collect()
    };
    let first = start();
    let [file] = &files()[..] else {
        panic!("one file, not {:?}", files())
    };
    let good = std::fs::read(file).unwrap();
    let written = || std::fs::metadata(file).unwrap().modified().unwrap();
    let then = written();
    assert_eq!(start(), first);
    assert_eq!(written(), then, "everything was there, so nothing was made anew");

    let mut turned = good.clone();
    turned[good.len() / 2] ^= 1;
    for damaged in [&turned[..], &good[..good.len() / 2], &good[..3]] {
        std::fs::write(file, damaged).unwrap();
        assert_eq!(start(), first);
        assert_ne!(std::fs::read(file).unwrap(), damaged, "another took its place");
        let then = written(); // how long it is, the driver decides anew each time
        assert_eq!(start(), first);
        assert_eq!(written(), then, "and a whole one: the next start takes it as it is");
    }
    assert_eq!(files().len(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A driver holds on to memory for every program it ever made, so another process makes those that nobody wants yet. What it made is in the
/// file then, beside what this one made, and the names of those that were wanted here outlive an update.
#[test]
fn another_process_makes_programs_ahead() {
    const FOLDER: &str = "ORRASTRA_TEST_MAKES_IN";
    let code = orrastra_gpu::code!("bright");
    if let Some(folder) = std::env::var_os(FOLDER) {
        return orrastra_gpu::make_for_another(folder.as_ref(), "", code, "bright").unwrap();
    }
    let folder = std::env::temp_dir().join(format!("orrastra-ahead-{}", std::process::id()));
    let mut other = std::process::Command::new(std::env::current_exe().unwrap());
    other
        .args(["another_process_makes_programs_ahead", "--exact"])
        .env(FOLDER, &folder);
    let card = card();
    assert!(
        !card.make_elsewhere(code, "bright", &mut other, || true),
        "nobody keeps it"
    );
    card.keep_programs(&folder);
    assert!(
        !card.make_elsewhere(code, "bright", &mut other, || false),
        "it was ended"
    );
    let drawing = orrastra_gpu::code!("drawing");
    assert!(card.make_elsewhere(code, "bright", &mut other, || true));
    let wanted = card.wanted_before();
    assert!(!wanted(code, "bright"), "nobody wanted it yet");
    Compute::new(&card, code, "bright").unwrap();
    card.save_programs();

    let mut nothing = std::process::Command::new("no such program");
    let next = self::card();
    next.keep_programs(&folder);
    assert!(
        next.make_elsewhere(code, "bright", &mut nothing, || true),
        "it is there already"
    );
    assert!(next.wanted_before()(code, "bright"));
    for file in std::fs::read_dir(&folder).unwrap() {
        std::fs::remove_file(file.unwrap().path()).unwrap();
    }
    assert!(
        next.make_elsewhere(code, "bright", &mut nothing, || true),
        "it was loaded at the start, so nobody reads the file again"
    );
    assert!(!next.make_elsewhere(drawing, "bright", &mut nothing, || true));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The last step to an HDR screen gives plain light, 1 for each 80 cd/m²: white where the slider says, and past it what goes past white.
#[test]
fn an_hdr_screen_gets_plain_light() {
    let card = card();
    let mut turns = Turns::new(&card).unwrap();
    let [from, into] = [0, 1].map(|_| Image::new(&card, [4, 1], Format::Light).unwrap());
    // 0, 0.5, 1 and 1.5 as numbers of 16 bits
    let pixels = [0u16, 0x3800, 0x3c00, 0x3e00].map(|x| [x, x, x, 0x3c00]);
    let bytes = Buffer::of(&card, &pixels).unwrap();
    let program = Compute::new(&card, orrastra_gpu::code!("bright"), "bright").unwrap();
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    work.fill(&from, [0, 0], [4, 1], &bytes, 0);
    let told = [from.number(), into.number(), 4, 1, (240.0f32 / 80.0).to_bits()];
    work.compute(&program, &told, [1; 3]);
    work.send().unwrap();
    let got = into.read(&mut turns).unwrap();
    let got: Vec<u16> = got.chunks(8).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    // 0, 0.642, 3 and 7.62
    for (got, wants) in got.into_iter().zip([0u16, 0x3923, 0x4200, 0x479f]) {
        assert!(got.abs_diff(wants) < 4, "{got:x}, not {wants:x}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Mesa makes its programs for building trees when the first are built, and two threads that did so at once could crash it, once in
/// some hundred cards.
#[test]
fn threads_build_their_first_trees() {
    for _ in 0..4 {
        let card = card();
        if !card.asks_rays() {
            return;
        }
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let mut turns = Turns::new(&card).unwrap();
                    start.wait();
                    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
                    let tree = BoxTree::new(&card, &mut work).unwrap();
                    let all = PlacedTree::new(&card, 1).unwrap();
                    let whole = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
                    let placed = Buffer::of(&card, &[Placed::new(whole, 0, 1, &tree)]).unwrap();
                    all.build(&mut work, &placed, 1).unwrap();
                    work.send().unwrap();
                    turns.finish().unwrap();
                });
            }
        });
        assert_eq!(card.mistakes(), 0, "Vulkan's checker found mistakes, printed above");
    }
}
