// SPDX-License-Identifier: GPL-3.0-or-later
//! A made-up scene as big as the biggest real one: a storage hall of 2,406 objects from 5,032 nodes, and 36 lamps. To try
//! and to measure a window with. It has no numbers from chance, so it is always the same.

use orrastra_scene::{Map, Node, Object, Scene, V3, Value, Wire, kind};

struct Hall {
    scene: Scene,
    many: usize,
}

type Settings<'a> = &'a [(&'a str, Value)];

impl Hall {
    fn node(&mut self, id: &str, settings: Settings, column: f64) -> String {
        let name = format!("{}{}", id.trim_start_matches("field_"), self.many);
        let kind = kind(id).expect("one of ours");
        let mut all: Map = kind
            .settings
            .iter()
            .map(|s| (s.id.clone(), s.default.clone()))
            .collect();
        for (name, value) in settings {
            all.set(name, value.clone());
        }
        let row = (self.scene.objects().len() % 60) as f64;
        let block = (self.scene.objects().len() / 60) as f64;
        let at = [block * 650.0 + column * 120.0, row * 52.0];
        self.scene.set_node(&name, Node::new(id, all, at));
        self.many += 1;
        name
    }

    fn wire(&mut self, from: &str, to: &str, into: &str) {
        self.scene.add_wire(Wire::new(from, "field", to, into));
    }

    fn object(&mut self, label: &str, node: &str, at: V3, turned: V3) {
        let name = format!("{label} {}", self.scene.objects().len() + 1);
        let mut object = Object::new(&name, Some(node));
        object.set("location", at.into());
        object.set("rotation", turned.into());
        self.scene.set_object(&name, object);
    }

    /// One solid. Where it stands is given as `center` and `rotation`.
    fn one(&mut self, label: &str, id: &str, settings: Settings) {
        let place = |name| {
            let set = settings.iter().find(|(n, _)| *n == name);
            set.and_then(|(_, v)| v.numbers()).unwrap_or_default()
        };
        let shape: Vec<_> = settings
            .iter()
            .filter(|(n, _)| !["center", "rotation"].contains(n))
            .cloned()
            .collect();
        let node = self.node(id, &shape, 0.0);
        self.object(label, &node, place("center"), place("rotation"));
    }

    /// A box with two hand holes, set down somewhere.
    fn crate_(&mut self, at: [f64; 3], size: [f64; 3], turn: f64) {
        let [x, y, z] = size;
        let round = ("corner_radius", 0.02.into());
        let whole = self.node("field_box", &[("size", size.into()), round.clone()], 0.0);
        let mut holes = vec![];
        for side in [-1.0, 1.0] {
            let center = ("center", [side * x / 2.0, 0.0, z * 0.2].into());
            let hole = ("size", [0.08, y * 0.35, 0.05].into());
            holes.push(self.node("field_box", &[center, hole, round.clone()], 0.0));
        }
        let mode = [
            ("mode", "subtract".into()),
            ("seam", "round".into()),
            ("radius", 0.008.into()),
        ];
        let cut = self.node("field_boolean", &mode, 1.0);
        self.wire(&whole, &cut, "a");
        holes.iter().for_each(|h| self.wire(h, &cut, "b"));
        self.object("Crate", &cut, at, [0.0, 0.0, turn]);
    }

    fn barrel(&mut self, at: [f64; 3]) {
        let body = [
            ("radius", 0.29.into()),
            ("height", 0.88.into()),
            ("edge_radius", 0.03.into()),
            ("center", [0.0, 0.0, 0.44].into()),
        ];
        let body = self.node("field_cylinder", &body, 0.0);
        let lid = [
            ("radius", 0.25.into()),
            ("height", 0.04.into()),
            ("center", [0.0, 0.0, 0.88].into()),
        ];
        let lid = self.node("field_cylinder", &lid, 0.0);
        let cut = self.node("field_boolean", &[("mode", "subtract".into())], 1.0);
        self.wire(&body, &cut, "a");
        self.wire(&lid, &cut, "b");
        self.object("Barrel", &cut, at, [0.0; 3]);
    }
}

/// Seems to come from chance, 0 to 1, and is always the same for a number.
fn some(i: usize) -> f64 {
    let x = (i as u32).wrapping_mul(0x9E37_79B9);
    f64::from((x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B) >> 8) / f64::from(1 << 24)
}

pub fn hall() -> Scene {
    let lamp = |i: usize| {
        let at = [(i / 3) as f64 * 5.0 - 27.5, (i % 3) as f64 * 7.5 - 7.5, 6.9];
        let lamp = [
            ("name", Value::from(format!("Lamp {}", i + 1).as_str())),
            ("type", "area".into()),
            ("position", at.into()),
            ("enabled", true.into()),
        ];
        Value::Map(lamp.into_iter().map(|(n, v)| (n.into(), v)).collect())
    };
    let lamps = Value::List((0..36).map(lamp).collect());
    let light = Value::Map([("lights".into(), lamps)].into_iter().collect());
    let file = Value::Map([("lighting".into(), light)].into_iter().collect());
    let mut h = Hall {
        scene: Scene::read(&file.write()).expect("just written"),
        many: 1,
    };
    let block = |size: [f64; 3], at: [f64; 3]| [("size", size.into()), ("center", at.into())];
    h.one("Floor", "field_box", &block([60.0, 24.0, 0.2], [0.0, 0.0, -0.1]));
    for y in [-12.1, 12.1] {
        h.one("Wall", "field_box", &block([60.0, 0.2, 8.0], [0.0, y, 4.0]));
    }
    h.one("End wall", "field_box", &block([0.2, 24.0, 8.0], [-30.1, 0.0, 4.0]));
    for i in 0..20 {
        for y in [-11.8, 11.8] {
            let x = f64::from(i) * 3.0 - 28.5;
            h.one("Pillar", "field_box", &block([0.3, 0.4, 8.0], [x, y, 4.0]));
        }
    }
    let mut crates = 0;
    // 4 rows of 20 racks, 5 boards each, and 10 crates in each rack
    for row in 0..4 {
        for i in 0..20 {
            let (x, y) = (f64::from(i) * 2.9 - 27.6, f64::from(row) * 5.0 - 7.5);
            for (dx, dy) in [(-1.35, -0.5), (1.35, -0.5), (-1.35, 0.5), (1.35, 0.5)] {
                h.one("Post", "field_box", &block([0.08, 0.08, 4.4], [x + dx, y + dy, 2.2]));
            }
            for level in 0..5 {
                let z = 0.2 + f64::from(level) * 0.95;
                h.one("Board", "field_box", &block([2.7, 1.1, 0.05], [x, y, z]));
                for side in [-0.65, 0.65] {
                    let n = h.many + crates; // so it looks as it did when each had a node more
                    crates += 1;
                    let size = [0.7 + 0.4 * some(n), 0.6 + 0.3 * some(n + 1), 0.4 + 0.35 * some(n + 2)];
                    let turn = (some(n + 3) * 16.0 - 8.0).round();
                    h.crate_([x + side, y, z + 0.025 + size[2] / 2.0], size, turn);
                }
            }
        }
    }
    for i in 0..113 {
        let (x, side) = (f64::from(i / 4) * 2.0 - 28.0, f64::from(i % 4));
        let y = if side < 2.0 {
            -11.0 + side * 0.65
        } else {
            11.0 - (side - 2.0) * 0.65
        };
        h.barrel([x + some(i as usize) * 0.3, y, 0.0]);
    }
    for i in 0..24 {
        let y = f64::from(i) - 11.5;
        let set = [
            ("radius", (0.05 + 0.1 * some(i as usize)).into()),
            ("height", 60.0.into()),
            ("center", [0.0, y, 7.4].into()),
            ("rotation", [0.0, 90.0, 0.0].into()),
        ];
        h.one("Pipe", "field_cylinder", &set);
    }
    // what is left of the 2,406 lies along the middle
    let mut i = 0;
    while h.scene.objects().len() < 2406 {
        let n = i as usize;
        let at = [f64::from(i / 6) * 0.45 - 28.0, f64::from(i % 6) * 0.3 - 0.75];
        let turned = ("rotation", [0.0, 0.0, (some(n) * 360.0).round()].into());
        match i % 6 {
            0 => h.one(
                "Ball",
                "field_sphere",
                &[("radius", 0.1.into()), ("center", [at[0], at[1], 0.1].into())],
            ),
            1 | 4 => {
                let set = [
                    ("size", [0.2, 0.2, 0.2].into()),
                    ("center", [at[0], at[1], 0.1].into()),
                    turned,
                ];
                h.one("Cube", "field_box", &set);
            }
            2 => {
                let set = [
                    ("bottom_radius", 0.12.into()),
                    ("top_radius", 0.02.into()),
                    ("height", 0.4.into()),
                    ("center", [at[0], at[1], 0.2].into()),
                ];
                h.one("Cone", "field_cone", &set);
            }
            3 => {
                let set = [
                    ("major_radius", 0.1.into()),
                    ("minor_radius", 0.03.into()),
                    ("center", [at[0], at[1], 0.03].into()),
                ];
                h.one("Ring", "field_torus", &set);
            }
            _ => {
                let set = [
                    ("length", 0.2.into()),
                    ("radius", 0.05.into()),
                    ("center", [at[0], at[1], 0.05].into()),
                    ("rotation", [90.0, 0.0, (some(n) * 180.0).round()].into()),
                ];
                h.one("Pill", "field_capsule", &set);
            }
        }
        i += 1;
    }
    h.scene
}

/// A made-up block with a round tower and a rounded bar, 400 mm long, with so many cuts of all kinds on it, at most 50, as someone making a
/// panel might have them. `crowded`: half of them into each other on a spot as big as a palm.
pub fn panel(cuts: usize, crowded: bool) -> Scene {
    let mut h = Hall {
        scene: Scene::new(),
        many: 0,
    };
    let mut made = h.node(
        "field_box",
        &[("size", [0.4, 0.26, 0.08].into()), ("corner_radius", 0.004.into())],
        0.0,
    );
    let tower = [
        ("radius", 0.062.into()),
        ("height", 0.105.into()),
        ("center", [0.11, 0.0, 0.0525].into()),
    ];
    let bar = [
        ("size", [0.05, 0.18, 0.044].into()),
        ("corner_radius", 0.012.into()),
        ("center", [-0.205, 0.0, 0.0].into()),
    ];
    for (id, settings) in [("field_cylinder", &tower), ("field_box", &bar)] {
        let b = h.node(id, settings, 0.0);
        let seam = [
            ("mode", "union".into()),
            ("seam", "round".into()),
            ("radius", 0.006.into()),
        ];
        let joined = h.node("field_boolean", &seam, 1.0);
        h.wire(&made, &joined, "a");
        h.wire(&b, &joined, "b");
        made = joined;
    }
    for i in 0..cuts.min(50) {
        let cut = if crowded && i >= 25 {
            crowded_cut(i - 25)
        } else {
            panel_cut(i)
        };
        let next = h.node("cut", &cut, 2.0 + i as f64);
        h.wire(&made, &next, "field");
        made = next;
    }
    h.object("Panel", &made, [0.0; 3], [0.0; 3]);
    h.scene
}

type Cut = Vec<(&'static str, Value)>;

/// Its center, size and depth are in millimeters. `more` counts over what is usual.
fn cut(shape: &str, center: V3, size: [f64; 2], depth: f64, more: Cut) -> Cut {
    let m = |x: f64| x * 0.001;
    let mut all = vec![
        ("shape", shape.into()),
        ("center", center.map(m).into()),
        ("size", size.map(m).into()),
        ("depth", m(depth).into()),
        ("corner", if shape == "box" { 0.003 } else { 0.0 }.into()),
        ("bevel", 0.0008.into()),
        ("bevel_style", "flat".into()),
    ];
    all.extend(more);
    all
}

fn panel_cut(i: usize) -> Cut {
    match i {
        0 => return cut("box", [-95.0, 0.0, 40.0], [150.0, 190.0], 6.0, vec![]),
        1 => {
            return cut(
                "box",
                [0.0, 0.0, 40.0],
                [380.0, 240.0],
                3.0,
                vec![("band", 0.0015.into())],
            );
        }
        2 => return cut("circle", [110.0, 0.0, 105.0], [90.0; 2], 30.0, vec![]),
        3 => {
            let front = ("rotation", [90.0, 0.0, 0.0].into());
            return cut("box", [-60.0, -130.0, 0.0], [120.0, 48.0], 18.0, vec![front]);
        }
        _ => {}
    }
    let n = i - 4;
    let at = [-156.0 + 17.4 * (n % 8) as f64, -77.0 + 30.0 * (n / 8) as f64, 34.0];
    let size = 10.0 + (n * 7 % 5) as f64;
    match n % 5 {
        0 => cut("circle", at, [size; 2], 12.0, vec![]),
        1 => cut("ngon", at, [size; 2], 8.0, vec![]),
        2 => cut("box", at, [size, size + 10.0], 1.5, vec![("band", 0.001.into())]),
        3 => cut("box", at, [size, size + 8.0], 5.0, vec![("mode", "add".into())]),
        _ => cut(
            "box",
            at,
            [size, size + 6.0],
            9.0,
            vec![("turn", 30.0.into()), ("floor", 0.0015.into())],
        ),
    }
}

fn crowded_cut(i: usize) -> Cut {
    let k = i as f64;
    let [x, y] = [k * 0.755 % 1.0, k * 0.57 % 1.0].map(|x| 80.0 * x - 40.0);
    let shape = ["box", "circle", "ngon"][i % 3];
    let wide = 16.0 + 6.0 * (i % 5) as f64;
    let high = if shape == "box" { 0.7 * wide } else { wide };
    let more = vec![
        ("bevel", (0.0008 + 0.0004 * (i % 4) as f64).into()),
        ("bevel_style", if i.is_multiple_of(2) { "flat" } else { "round" }.into()),
        ("turn", (25.0 * k % 90.0).into()),
    ];
    cut(
        shape,
        [x - 95.0, y, 40.0],
        [wide, high],
        8.0 + 2.0 * (i % 7) as f64,
        more,
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_as_big_as_the_biggest_real_scene() {
        let scene = super::hall();
        assert_eq!((scene.objects().len(), scene.nodes().len()), (2406, 5032));
    }
}
