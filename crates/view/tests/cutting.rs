// SPDX-License-Identifier: GPL-3.0-or-later
//! The cases of the cutting trial (`orrastra-cutting --measure`) as the view draws them, in the middle of the hand's move and at rest. The
//! pictures in `cutting` are what stage 2 drew, the bar for whatever draws the view after it. They are never made again.

mod stage;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use orrastra_core::{Camera, Desk};
use orrastra_cutting::measure::cases;
use orrastra_cutting::tool::Tool;
use orrastra_field::{
    Bend, Contour, Ends, Join, Operation, Outline, Pulled, Recipe, Seam, SeamKind, Shape, ShapeKind, Solid, Spot,
};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_nodes::Results;
use orrastra_render::judge::{Limits, Picture, flip, write_png};
use orrastra_render::{Limits as Works, Pane, Tracer};
use orrastra_scene::Scene;
use orrastra_view::{Part, Shown};
use stage::{parts, seen};

const SIZE: [u32; 2] = [640, 360];
/// Pictures into the move. By then the hand is well away from where it began.
const MIDDLE: usize = 12;

const M: f64 = 0.001;

/// A solid of a recipe in millimeters, as a shape in meters. A line along a box is four thin bars: a node has no wall for that, so the view
/// would draw a mesh of all of it.
fn solids(solid: &Solid) -> Vec<Arc<Shape>> {
    let by: Arc<str> = "part".into();
    let place = solid.place;
    let bend = |e: orrastra_field::Edge| Bend {
        size: f64::from(e.size) * M,
        flat: e.flat,
    };
    let one = |middle: [f32; 2], half: [f32; 2], corner| {
        let kind = ShapeKind::Pulled(Pulled {
            at: [0.0; 3],
            off: [0.0; 3],
            degrees: [0.0; 3],
            outline: match solid.outline {
                Outline::Box => Contour::Box,
                Outline::Circle => Contour::Circle,
                Outline::Sides(many) => Contour::Sides(many),
                _ => panic!("the trial has no such cut"),
            },
            half: half.map(|h| f64::from(h) * M),
            tall: f64::from(solid.high - solid.low) * 0.5 * M,
            corner: bend(corner),
            low: bend(solid.low_edge),
            high: bend(solid.high_edge),
            turn: 0.0,
            ends: Ends::Edged,
            wall: 0.0,
            names: vec![],
            points: vec![],
            along: 2,
        });
        let shape = Shape::new(kind, &by);
        let axes = [place.x, place.y, place.out].map(|a| a.map(f64::from));
        (0..solid.copies).map(move |i| {
            let along = middle[0] + i as f32 * solid.spacing;
            let at = place.outside([along, middle[1], 0.5 * (solid.low + solid.high)]);
            let spot = Spot {
                at: at.map(|x| f64::from(x) * M),
                size: 1.0,
                axes,
            };
            Shape::new(ShapeKind::Placed(spot, shape.clone()), &shape.by)
        })
    };
    if solid.wall == 0.0 {
        return one([0.0; 2], solid.half, solid.corner).collect();
    }
    let (thin, [x, y]) = (0.5 * solid.wall, solid.half);
    let sharp = orrastra_field::Edge::SHARP;
    [
        ([0.0, y - thin], [x, thin]),
        ([0.0, thin - y], [x, thin]),
        ([x - thin, 0.0], [thin, y]),
        ([thin - x, 0.0], [thin, y]),
    ]
    .into_iter()
    .flat_map(|(middle, half)| one(middle, half, sharp).collect::<Vec<_>>())
    .collect()
}

fn shape(recipe: &Recipe) -> Arc<Shape> {
    let mut steps = recipe.steps.iter();
    let mut made = solids(&steps.next().unwrap().solid).remove(0);
    for step in steps {
        for b in solids(&step.solid) {
            let kind = ShapeKind::Joined {
                a: made,
                b: vec![b],
                how: match step.join {
                    Join::Add => Operation::Union,
                    Join::Cut => Operation::Subtract,
                    Join::Keep => Operation::Intersect,
                },
                seam: Seam {
                    kind: if step.seam.flat {
                        SeamKind::Chamfer
                    } else {
                        SeamKind::Round
                    },
                    size: f64::from(step.seam.size) * M,
                    steps: 0,
                },
            };
            made = Shape::new(kind, &"part".into());
        }
    }
    made
}

/// The view's camera, where the trial's is.
fn camera(tool: &Tool) -> Camera {
    let c = &tool.camera;
    Camera {
        target: c.target.map(|x| f64::from(x) * M),
        distance: f64::from(c.far) * M,
        turn: f64::from(c.yaw),
        tilt: f64::from(c.pitch),
        spread: 0.27,
        ..Camera::FIRST
    }
}

/// As it is drawn while a hand moves, once it rests, and four times as wide and high, made small again.
fn drawn(desk: &Desk, turns: &mut Turns, tracer: &mut Tracer, shown: &Shown) -> [Vec<u8>; 3] {
    let subject = stage::subject(desk, &shown.parts, &Scene::new(), &Arc::new(Results::default())).0;
    let plainly = shown.plainly(&Arc::new(subject));
    let mut pane = Pane::new(tracer.card(), SIZE).unwrap();
    let into = Image::new(tracer.card(), SIZE, Format::Color).unwrap();
    tracer.plain(&mut pane, &plainly, None, &into).unwrap();
    let moving = into.read(turns).unwrap();
    (0..16).for_each(|n| tracer.plain(&mut pane, &plainly, Some(n), &into).unwrap());
    let rest = into.read(turns).unwrap();
    let wide = SIZE.map(|s| s * 4);
    let mut pane = Pane::new(tracer.card(), wide).unwrap();
    let into = Image::new(tracer.card(), wide, Format::Color).unwrap();
    tracer.plain(&mut pane, &plainly, None, &into).unwrap();
    let dots = into.read(turns).unwrap();
    let row = wide[0] as usize * 4;
    let large = (0..(SIZE[0] * SIZE[1] * 4) as usize).map(|i| {
        let (x, y) = (i / 4 % SIZE[0] as usize * 4, i / 4 / SIZE[0] as usize * 4);
        let all = (0..16).map(|k| u32::from(dots[(y + k / 4) * row + (x + k % 4) * 4 + i % 4]));
        (all.sum::<u32>() / 16) as u8
    });
    [moving, rest, large.collect()]
}

/// Draws some of the cases into this folder, and gives for each what it is called, as it moves and as it rests.
fn draw(folder: &Path, wanted: impl Fn(usize) -> bool) -> Vec<(String, [Picture; 3])> {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut tracer = Tracer::new(&card, Works::default()).unwrap();
    let mut all = vec![];
    let cases = cases(SIZE.map(|s| s as f32)).unwrap().into_iter().enumerate();
    for (_, mut case) in cases.filter(|(i, _)| wanted(*i)) {
        (0..=MIDDLE).for_each(|i| (case.step)(&mut case.tool, i));
        let parts = parts(&desk, shape(&case.tool.recipe()));
        let shape = &parts.all[0].shape;
        assert!(!shape.partly && shape.bodies.iter().all(|b| b.levels().is_none()));
        let name = case.name.trim().replace(", ", "-").replace(' ', "-");
        // the color it has in the pictures that are kept
        let mut part = Part::clone(&parts.all[0]);
        part.color = [0.8, 0.59052, 0.42];
        let mut shown = seen(&parts, &camera(&case.tool));
        shown.parts.all = [Arc::new(part)].into();
        let drawn = drawn(&desk, &mut turns, &mut tracer, &shown);
        for (bytes, file) in drawn.iter().zip(files(folder, &name)) {
            let shown: Vec<[u8; 3]> = bytes.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
            write_png(&file, SIZE.map(|s| s as usize), &shown).unwrap();
        }
        let pictures = read(folder, &name);
        all.push((name, pictures));
    }
    assert_eq!(card.mistakes(), 0);
    all
}

fn files(folder: &Path, name: &str) -> [PathBuf; 3] {
    ["moving", "rest", "large"].map(|how| folder.join(format!("{name}-{how}.png")))
}

fn read(folder: &Path, name: &str) -> [Picture; 3] {
    files(folder, name).map(|file| Picture::read(&file).unwrap())
}

/// The view's edges are no worse than those of stage 2, whose pictures are kept here, while the hand moves and at rest. `-large` is stage 2's
/// drawing too, taken four times as wide and high and made small again: it says what there is to see. Each is held against its own, as the
/// light has changed since, and the two of them are roughly the same. A few of
/// the cases, from all parts of the list; on a real card, and before the view is drawn in another way, set `ORRASTRA_ALL_CASES`.
#[test]
fn edges_are_no_worse_than_they_were() {
    let every = if std::env::var_os("ORRASTRA_ALL_CASES").is_some() {
        1
    } else {
        11
    };
    let now = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let mut worse = vec![];
    for (name, is) in draw(&now, |i| i % every == every / 2) {
        let before = read(&kept(), &name);
        let light = flip(&before[2], &is[2]).unwrap().score();
        println!("{name}: the light {light:?}");
        if light.mean > 0.05 {
            worse.push(format!("{name} shows something else: {light:?}"));
        }
        // With one ray for each pixel a line thinner than a pixel comes out as dashes, in any drawing. Where they fall is chance, and decides
        // the worst tile of a moving picture.
        let large = &is[2];
        for (how, is, was, chance) in is
            .iter()
            .zip(&before)
            .zip([("moving", 0.02), ("rest", 0.0)])
            .map(|((is, was), (how, chance))| (how, is, was, chance))
        {
            let is = flip(large, is).unwrap().score();
            let was = flip(&before[2], was).unwrap().score();
            println!("{name}, {how}: {is:?}, was {was:?}");
            // Stage 2 took its two pictures from the same places in a pixel, so they are alike by a little more than they are right.
            let most = Limits {
                mean: was.mean + 0.0006,
                p99: was.p99 + 0.03 + 0.5 * chance,
                worst_tile: was.worst_tile + 0.006 + chance,
            };
            let broken = most.broken_by(&is);
            if !broken.is_empty() {
                worse.push(format!("{name}, {how}: {}", broken.join("; ")));
            }
        }
    }
    assert!(worse.is_empty(), "{}\nSee {}", worse.join("\n"), now.display());
}

fn kept() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/cutting")
}
