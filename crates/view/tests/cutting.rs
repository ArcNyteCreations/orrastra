// SPDX-License-Identifier: GPL-3.0-or-later
//! The cases of the cutting trial (`orrastra-cutting --measure`) as the view draws them, in the middle of the hand's move and at rest. The
//! pictures in `cutting` are the bar for whatever draws the view after stage 2: its edges are to be no worse.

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
use orrastra_gpu::{Card, Turns};
use orrastra_nodes::{Data, Results, Time};
use orrastra_render::judge::{Limits, Picture, flip, write_png};
use orrastra_scene::Scene;
use orrastra_view::{Parts, Shown, Viewer};
use stage::{meshed, of, pixels, seen, wired};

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
fn drawn(turns: &mut Turns, viewer: &mut Viewer, shown: &Shown) -> [Vec<u8>; 2] {
    viewer.forget(0);
    loop {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        // all of it, however long this card takes
        viewer
            .draw_quickly(&mut work, 0, shown, SIZE, ["rough", "whole"], 60_000.0)
            .unwrap();
        work.send().unwrap();
        if !viewer.waits() {
            break;
        }
    }
    let moving = viewer.picture(0).unwrap().read(turns).unwrap();
    viewer.forget(0); // it gets its finer shapes, as when a hand has let go
    pixels(1, turns, viewer, shown, SIZE);
    while viewer.has_steps(0, 16) {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        viewer.soften_part(&mut work, 0, 0, 1).unwrap();
        work.send().unwrap();
    }
    [moving, viewer.picture(0).unwrap().read(turns).unwrap()]
}

/// Draws some of the cases into this folder, and gives for each what it is called, as it moves and as it rests.
fn draw(folder: &Path, wanted: impl Fn(usize) -> bool) -> Vec<(String, [Picture; 2])> {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    let mut all = vec![];
    let cases = cases(SIZE.map(|s| s as f32)).unwrap().into_iter().enumerate();
    for (_, mut case) in cases.filter(|(i, _)| wanted(*i)) {
        (0..=MIDDLE).for_each(|i| (case.step)(&mut case.tool, i));
        let parts = parts(&desk, shape(&case.tool.recipe()));
        let shape = &parts.all[0].shape;
        assert!(!shape.partly && shape.bodies.iter().all(|b| b.levels().is_none()));
        let name = case.name.trim().replace(", ", "-").replace(' ', "-");
        let both = drawn(&mut turns, &mut viewer, &seen(&parts, &camera(&case.tool)));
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

/// This picture, but where all of a pixel is within 2 of 255 of the kept one it is the kept one. Cards round the shade of a flat face up or
/// down, and over a face that fills the picture a step that nobody sees adds up to more than an edge that is torn. An edge that moved or
/// lost its smoothness is off by far more, and stays.
fn unrounded(picture: &Picture, kept: &Picture) -> Picture {
    let (shown, was) = (picture.shown(), kept.shown());
    let near = |i: usize| (0..3).all(|k| shown[i][k].abs_diff(was[i][k]) <= 2);
    let of = |i: usize| if near(i) { kept } else { picture }.pixels()[i];
    Picture::new(picture.size(), (0..shown.len()).map(of).collect()).unwrap()
}

/// A thin cut stays whole while the hand moves, as far as the pictures kept here have it whole: in no place is a moving picture further from
/// the same one at rest than there. A few of the cases, from all parts of the list; on a real card, and before the view is drawn in another
/// way, set `ORRASTRA_ALL_CASES`.
#[test]
fn edges_in_a_drag_are_no_worse_than_they_were() {
    let every = if std::env::var_os("ORRASTRA_ALL_CASES").is_some() {
        1
    } else {
        11
    };
    let now = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let mut worse = vec![];
    for (name, [moving, rest]) in draw(&now, |i| i % every == every / 2) {
        let [moving_then, rest_then] = read(&kept(), &name);
        let off = |rest: &Picture, moving: &Picture| flip(rest, moving).unwrap().score();
        let (is, was) = (off(&rest, &moving), off(&rest_then, &moving_then));
        println!("{name}: {is:?}, was {was:?}");
        // another driver rounds a few pixels along an edge the other way
        let room = 0.01;
        let most = Limits {
            mean: was.mean + 0.1 * room,
            p99: was.p99 + 2.0 * room,
            worst_tile: was.worst_tile + room,
        };
        let same = Limits::SHORTCUT.broken_by(&off(&rest_then, &unrounded(&rest, &rest_then)));
        let broken = [most.broken_by(&is), same].concat();
        if !broken.is_empty() {
            worse.push(format!("{name}: {}", broken.join("; ")));
        }
    }
    assert!(worse.is_empty(), "{}\nSee {}", worse.join("\n"), now.display());
}

/// For when the view is drawn in another way, not for every small change: they are 3.7 MB, which the repo keeps for good each time.
#[test]
#[ignore = "it makes what the check above reads"]
fn keep_the_pictures() {
    std::fs::create_dir_all(kept()).unwrap();
    draw(&kept(), |_| true);
}

fn kept() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/cutting")
}
