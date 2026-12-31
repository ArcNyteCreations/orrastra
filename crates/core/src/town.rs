// SPDX-License-Identifier: GPL-3.0-or-later
//! A made-up town of any size, to try and to measure a scene with that no memory holds. Each district is a scene file of its own,
//! and the town links them. No house is quite like another, so nothing but the trees and lamps are copies. The same number always
//! gives the same town.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use orrastra_scene::{How, Map, Node, Object, Scene, Value, Wire, save};

/// From the middle of a district to the middle of the next, in meters.
const DISTRICT: f64 = 120.0;
/// Houses along each side of a district.
const HOUSES: usize = 8;
/// So many kinds of house there are before each is bent its own way.
const KINDS: usize = 5;

struct Maker(Scene);

impl Maker {
    fn node<const N: usize>(&mut self, id: &str, kind: &str, settings: [(&str, Value); N]) {
        let settings: Map = settings.into_iter().map(|(name, value)| (name.into(), value)).collect();
        let at = [
            (self.0.nodes().len() / 12) as f64 * 220.0,
            (self.0.nodes().len() % 12) as f64 * 120.0,
        ];
        self.0.set_node(id, Node::new(kind, settings, at));
    }

    /// From "node.output" to "node.input".
    fn wire(&mut self, from: &str, to: &str) {
        let split = |text: &str| text.split_once('.').map(|(a, b)| (a.to_owned(), b.to_owned()));
        let ((from, out), (to, into)) = split(from).zip(split(to)).expect("each has a dot");
        self.0.add_wire(Wire::new(&from, &out, &to, &into));
    }

    fn object(&mut self, label: &str, node: &str, at: [f64; 3]) {
        let mut object = Object::new(label, Some(node));
        object.set("location", at.into());
        self.0.set_object(node, object);
    }

    /// A house with a roof and rows of windows, as a mesh.
    fn house(&mut self, i: usize, detail: f64) {
        let (wide, long) = (6.0 + 1.0 * (i % 3) as f64, 7.0 + 0.8 * (i % 4) as f64);
        let tall = 3.0 * (1 + i % 3) as f64;
        let id = |what: &str| format!("{what} {i}");
        self.node(
            &id("walls"),
            "field_box",
            [
                ("size", [wide, long, tall].into()),
                ("center", [0.0, 0.0, tall / 2.0].into()),
            ],
        );
        self.node(
            &id("roof"),
            "field_cone",
            [
                ("bottom_radius", (wide * 0.8).into()),
                ("top_radius", 0.3.into()),
                ("height", 2.5.into()),
                ("center", [0.0, 0.0, tall + 1.2].into()),
            ],
        );
        self.node(&id("whole"), "field_boolean", [("mode", "union".into())]);
        self.wire(&(id("walls") + ".field"), &(id("whole") + ".a"));
        self.wire(&(id("roof") + ".field"), &(id("whole") + ".b"));
        self.node(&id("open"), "field_boolean", [("mode", "subtract".into())]);
        self.wire(&(id("whole") + ".field"), &(id("open") + ".a"));
        for floor in 0..1 + i % 3 {
            for side in 0..3 {
                let window = format!("window {i} {floor} {side}");
                let at = [0.0, (side as f64 - 1.0) * long * 0.3, 3.0 * floor as f64 + 1.6];
                self.node(
                    &window,
                    "field_box",
                    [("size", [wide + 1.0, 1.0, 1.3].into()), ("center", at.into())],
                );
                self.wire(&format!("{window}.field"), &(id("open") + ".b"));
            }
        }
        self.node(
            &id("house"),
            "field_to_mesh",
            [("resolution", detail.into()), ("faces", "quads".into())],
        );
        self.wire(&(id("open") + ".field"), &(id("house") + ".field"));
        self.wire(&(id("house") + ".geometry"), "houses.things");
    }
}

/// One district. `detail` is how many cells lie along the longest side of a house.
pub fn district(number: usize, detail: usize) -> Scene {
    let mut town = Maker(Scene::new());
    let seed = Value::from(number as i64);
    let across = |step: f64, many: usize| step * (many - 1) as f64;
    let wide = across(DISTRICT / HOUSES as f64, HOUSES);
    let spots = |many: usize| {
        [
            ("rows", Value::from(many as i64)),
            ("columns", Value::from(many as i64)),
        ]
    };
    let [rows, columns] = spots(HOUSES);
    town.node("plots", "grid", [("size", [wide, wide, 0.0].into()), rows, columns]);
    town.node(
        "houses",
        "instance_on_points",
        [
            ("random_size", 0.15.into()),
            ("seed", seed.clone()),
            ("random_turn", 25.0.into()),
        ],
    );
    town.wire("plots.geometry", "houses.points");
    for i in 0..KINDS {
        town.house((i + number) % KINDS, detail as f64);
    }
    town.node("standing", "instance_realize", []);
    town.wire("houses.geometry", "standing.geometry");
    // walls that lean a little, so each house is its own
    let lean = [("strength", 0.25.into()), ("size", 4.0.into()), ("seed", seed.clone())];
    town.node("old", "point_noise", lean);
    town.wire("standing.geometry", "old.geometry");
    town.object("Houses", "old", [0.0; 3]);

    let [rows, columns] = spots(2 * detail);
    town.node(
        "ground",
        "grid",
        [("size", [DISTRICT, DISTRICT, 0.0].into()), rows, columns],
    );
    town.object("Ground", "ground", [0.0; 3]);

    town.node(
        "trunk",
        "field_cylinder",
        [
            ("radius", 0.15.into()),
            ("height", 2.0.into()),
            ("center", [0.0, 0.0, 1.0].into()),
        ],
    );
    town.node(
        "leaves",
        "field_sphere",
        [("radius", 1.4.into()), ("center", [0.0, 0.0, 3.0].into())],
    );
    town.node(
        "crown",
        "field_displace",
        [
            ("pattern", "bumps".into()),
            ("amplitude", 0.25.into()),
            ("scale", 0.9.into()),
        ],
    );
    town.wire("leaves.field", "crown.field");
    town.node("whole tree", "field_boolean", [("mode", "union".into())]);
    town.wire("trunk.field", "whole tree.a");
    town.wire("crown.field", "whole tree.b");
    town.node("tree", "field_to_mesh", [("resolution", 48.0.into())]);
    town.wire("whole tree.field", "tree.field");
    town.node("spots", "scatter", [("count", 400.into()), ("seed", seed.clone())]);
    town.wire("ground.geometry", "spots.geometry");
    town.node(
        "trees",
        "instance_on_points",
        [
            ("random_turn", 360.0.into()),
            ("random_size", 0.5.into()),
            ("seed", seed),
        ],
    );
    town.wire("spots.geometry", "trees.points");
    town.wire("tree.geometry", "trees.things");
    town.object("Trees", "trees", [0.0; 3]);
    town.0
}

/// Writes a town of so many districts: its scene at `path`, the districts in a folder beside it, which it gives. When it fails, or
/// `goes_on` ends it, that folder goes again.
pub fn write(path: &Path, districts: usize, detail: usize, goes_on: impl FnMut(f32) -> Result<()>) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Give the whole path of the file");
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = |n: usize| match n {
        1 => format!("{stem} districts"),
        _ => format!("{stem} districts {n}"),
    };
    let folder: PathBuf = (1..)
        .map(|n| path.with_file_name(name(n)))
        .find(|f| !f.exists())
        .expect("one is free");
    std::fs::create_dir(&folder).with_context(|| format!("{} can't be made", folder.display()))?;
    let made = fill(&folder, path, districts, detail, goes_on);
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&folder); // a part of a town is of no use
    }
    made.map(|()| folder)
}

fn fill(
    folder: &Path,
    path: &Path,
    districts: usize,
    detail: usize,
    mut goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<()> {
    let mut town = Maker(Scene::new());
    let side = (districts as f64).sqrt().ceil() as usize;
    for i in 0..districts {
        goes_on(i as f32 / districts as f32)?;
        let file = folder.join(format!("district {:04}.orrastra", i + 1));
        save(&district(i, detail), &file, How::default())?;
        let id = format!("district {}", i + 1);
        town.node(&id, "linked_scene", [("path", file.to_string_lossy().as_ref().into())]);
        let at = |k: usize| (k as f64 - (side - 1) as f64 / 2.0) * DISTRICT;
        town.object(&format!("District {}", i + 1), &id, [at(i % side), at(i / side), 0.0]);
    }
    save(&town.0, path, How::default())?;
    Ok(())
}
