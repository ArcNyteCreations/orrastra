// SPDX-License-Identifier: GPL-3.0-or-later
//! The cases of the cutting trial (`orrastra-cutting --measure`) as the view draws them, in the middle of the hand's move and at rest. The
//! pictures in `cutting` are what stage 2 drew, the bar for whatever draws the view after it. They are never made again.

mod stage;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Camera, Desk, Urgency};
use orrastra_cutting::measure::cases;
use orrastra_cutting::tool::Tool;
use orrastra_field::{
    Bend, Contour, Ends, Join, Operation, Outline, Pulled, Recipe, Seam, SeamKind, Shape, ShapeKind, Solid, Spot,
};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_nodes::{Data, Results, Time};
use orrastra_render::judge::{Limits, Picture, flip, write_png};
use orrastra_render::{Limits as Works, Pane, Tracer};
use orrastra_scene::Scene;
use orrastra_view::{Parts, Shown};
use stage::{meshed, of, seen, wired};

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

/// What an object shows whose node made this shape.
fn parts(desk: &Desk, shape: Arc<Shape>) -> Parts {
    let scene: Scene = wired(&[("part", "field_box", "{}")], &[]);
    let time = Time::first(&scene);
    let engine = desk.engine();
    engine.want("view", 1, &scene, time, Urgency::View, move |s| Parts::wants(s, time));
    let results = loop {
        let results = engine.results("view");
        if results.done && results.version == 1 {
            break results;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let mut all = HashMap::clone(&results.all);
    all.values_mut()
        .for_each(|o| o.data = Some([Data::Field(shape.clone())].into()));
    let results = Arc::new(Results {
        all: Arc::new(all),
        ..Results::clone(&results)
    });
    meshed(desk, true, |surfaces| {
        of(desk, &scene, 1, time, &results, surfaces, &Parts::default())
    })
}

/// As it is drawn while a hand moves, and once it rests.
fn drawn(desk: &Desk, turns: &mut Turns, tracer: &mut Tracer, shown: &Shown) -> [Vec<u8>; 2] {
    let subject = stage::subject(desk, &shown.parts, &Scene::new(), &Arc::new(Results::default())).0;
    let plainly = shown.plainly(&Arc::new(subject));
    let mut pane = Pane::new(tracer.card(), SIZE).unwrap();
    let into = Image::new(tracer.card(), SIZE, Format::Color).unwrap();
    tracer.plain(&mut pane, &plainly, None, &into).unwrap();
    let moving = into.read(turns).unwrap();
    (0..16).for_each(|n| tracer.plain(&mut pane, &plainly, Some(n), &into).unwrap());
    [moving, into.read(turns).unwrap()]
}

/// Draws some of the cases into this folder, and gives for each what it is called, as it moves and as it rests.
fn draw(folder: &Path, wanted: impl Fn(usize) -> bool) -> Vec<(String, [Picture; 2])> {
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
        let both = drawn(&desk, &mut turns, &mut tracer, &seen(&parts, &camera(&case.tool)));
        for (bytes, file) in both.iter().zip(files(folder, &name)) {
            let shown: Vec<[u8; 3]> = bytes.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
            write_png(&file, SIZE.map(|s| s as usize), &shown).unwrap();
        }
        let pictures = read(folder, &name);
        all.push((name, pictures));
    }
    assert_eq!(card.mistakes(), 0);
    all
}

fn files(folder: &Path, name: &str) -> [PathBuf; 2] {
    ["moving", "rest"].map(|how| folder.join(format!("{name}-{how}.png")))
}

fn read(folder: &Path, name: &str) -> [Picture; 2] {
    files(folder, name).map(|file| Picture::read(&file).unwrap())
}

/// The view's edges are no worse than those of stage 2, whose pictures are kept here, while the hand moves and at rest. `-large` is stage 2's
/// drawing too, taken four times as wide and high and made small again: it says what there is to see, and both are held against it. A few of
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
        let truth = Picture::read(&kept().join(format!("{name}-large.png"))).unwrap();
        // With one ray for each pixel a line thinner than a pixel comes out as dashes, in any drawing. Where they fall is chance, and decides
        // the worst tile of a moving picture.
        for (how, is, was, chance) in is
            .iter()
            .zip(&read(&kept(), &name))
            .zip([("moving", 0.02), ("rest", 0.0)])
            .map(|((is, was), (how, chance))| (how, is, was, chance))
        {
            let [is, was] = [is, was].map(|p| flip(&truth, p).unwrap().score());
            println!("{name}, {how}: {is:?}, was {was:?}");
            let most = Limits {
                mean: was.mean,
                p99: was.p99 + 0.5 * chance,
                worst_tile: was.worst_tile + chance,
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
