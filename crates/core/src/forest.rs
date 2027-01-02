// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up woods, to try and to measure plants with: a river through a jungle, and an open valley. A few plants grow out of nodes, and copies
//! of them stand on the ground. The same numbers always give the same woods.

use orrastra_scene::{Map, Material, Node, Object, Scene, Value, Wire, matter};

/// Which woods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woods {
    /// A river with trees up to its banks, which close over what stands below them.
    River,
    /// Meadows along a stream, and trees up the slopes.
    Valley,
}

struct Maker {
    scene: Scene,
    /// How many numbers of chance were given out.
    seeds: i64,
}

type Settings<'a> = &'a [(&'a str, Value)];

/// What grows on a stem: a node that gives it along +Z from the origin on, and how.
struct Grows<'a> {
    what: &'a str,
    many: usize,
    /// From which part of the stem on.
    from: f64,
    /// How large the first and the last are.
    sizes: [f64; 2],
    /// How far they lean away from the stem, in degrees, the first and the last.
    leans: [f64; 2],
}

/// A stem along +Z from the origin on, in meters.
struct Stem<'a> {
    long: f64,
    radius: f64,
    /// So far it goes aside up to its end.
    bends: f64,
    sides: usize,
    made_of: &'a str,
}

impl Maker {
    fn node(&mut self, id: &str, kind: &str, settings: Settings) {
        let settings: Map = settings
            .iter()
            .map(|(name, value)| ((*name).into(), value.clone()))
            .collect();
        let many = self.scene.nodes().len();
        let at = [(many / 12) as f64 * 220.0, (many % 12) as f64 * 120.0];
        self.scene.set_node(id, Node::new(kind, settings, at));
    }

    /// From what a node gives to an input of another.
    fn wire(&mut self, from: &str, to: &str, into: &str) {
        let out = match self.scene.nodes().get(from).map(|node| &*node.kind) {
            Some("value_code") => "value",
            _ => "geometry",
        };
        self.scene.add_wire(Wire::new(from, out, to, into));
    }

    /// Of one geometry after the other what code makes of its points.
    fn code(&mut self, id: &str, from: &str, code: &str) {
        self.node(id, "point_code", &[("code", code.into())]);
        self.wire(from, id, "geometry");
    }

    fn made_of(&mut self, id: &str, from: &str, material: &str) {
        let says = [
            ("name", "material".into()),
            ("element", "prim".into()),
            ("type", "string".into()),
            ("text", material.into()),
        ];
        self.node(id, "attribute_create", &says);
        self.wire(from, id, "geometry");
    }

    fn seed(&mut self) -> i64 {
        self.seeds += 1;
        self.seeds
    }

    /// A leaf of two triangles along +Z, folded in the middle.
    fn leaf(&mut self, id: &str, long: f64, wide: f64, material: &str) {
        let flat = format!("{id} flat");
        let size = [1.0, 1.0, 0.0];
        let settings = [
            ("size", size.into()),
            ("rows", 2.into()),
            ("columns", 2.into()),
            ("plane", "XZ".into()),
        ];
        self.node(&flat, "grid", &settings);
        let bent = format!("{id} bent");
        let code = format!(
            "x = @P.x\nz = @P.z\n@P = vec((x - z) * {}, abs(x - z) * {}, (x + z + 1) * {})",
            wide / 2.0,
            wide / 6.0,
            long / 2.0
        );
        self.code(&bent, &flat, &code);
        self.made_of(id, &bent, material);
    }

    /// A stem with things on it, all of it real triangles.
    fn stem(&mut self, id: &str, stem: &Stem, grows: &Grows) {
        let of = |what: &str| format!("{id} {what}");
        let Stem { long, bends, .. } = *stem;
        let line = [("length", long.into()), ("points", 5.into())];
        self.node(&of("line"), "line", &line);
        let thin = "t = index / (count - 1)\n@pscale = 1 - 0.85 * t";
        self.code(&of("bent"), &of("line"), &format!("{thin}\n@P.x += {bends} * t * t"));
        let tube = [("radius", stem.radius.into()), ("sides", (stem.sides as i64).into())];
        self.node(&of("tube"), "curve_tube", &tube);
        self.wire(&of("bent"), &of("tube"), "geometry");
        self.made_of(&of("wood"), &of("tube"), stem.made_of);

        let seed = self.seed();
        self.node(&of("places"), "line", &[("points", (grows.many as i64).into())]);
        let ([size, last], [lean, least]) = (grows.sizes, grows.leans.map(f64::to_radians));
        let from = grows.from;
        let code = format!(
            "u = index / (count - 1)\n\
             t = {from} + (1 - {from}) * u\n\
             @P = vec({bends} * t * t, 0, {long} * t)\n\
             a = index * 2.39996 + rand(index, {seed}) * 1.2\n\
             w = mix({lean}, {least}, u) * (0.8 + 0.4 * rand(index, {seed} + 0.5))\n\
             @heading = vec(cos(a) * sin(w), sin(a) * sin(w), cos(w))\n\
             @pscale = mix({size}, {last}, u) * (0.8 + 0.4 * rand(index, {seed} + 0.25))"
        );
        self.code(&of("spots"), &of("places"), &code);
        let along = [("face", "z".into()), ("point_size", true.into())];
        self.node(&of("grown"), "instance_on_points", &along);
        self.wire(&of("spots"), &of("grown"), "points");
        self.wire(grows.what, &of("grown"), "things");
        self.node(&of("real"), "instance_realize", &[]);
        self.wire(&of("grown"), &of("real"), "geometry");
        self.node(id, "merge_geometry", &[]);
        self.wire(&of("wood"), id, "geometry");
        self.wire(&of("real"), id, "geometry");
    }

    /// Many of one thing on a small patch of ground.
    fn patch(&mut self, id: &str, what: &str, many: usize, wide: f64, leans: f64) {
        let of = |what: &str| format!("{id} {what}");
        let seed = self.seed();
        self.node(&of("places"), "line", &[("points", (many as i64).into())]);
        let code = format!(
            "a = rand(index, {seed}) * tau\n\
             w = rand(index, {seed} + 0.5) * {leans}\n\
             @P = vec(rand(index, {seed} + 0.1) - 0.5, rand(index, {seed} + 0.2) - 0.5, 0) * {wide}\n\
             @heading = vec(cos(a) * sin(w), sin(a) * sin(w), cos(w))\n\
             @pscale = 0.6 + 0.8 * rand(index, {seed} + 0.3)"
        );
        self.code(&of("spots"), &of("places"), &code);
        let along = [("face", "z".into()), ("point_size", true.into())];
        self.node(&of("grown"), "instance_on_points", &along);
        self.wire(&of("spots"), &of("grown"), "points");
        self.wire(what, &of("grown"), "things");
        self.node(id, "instance_realize", &[]);
        self.wire(&of("grown"), id, "geometry");
    }

    /// Plants on the ground, so many for each hectare, where code gives a number above 0. Each is one of `kinds`.
    fn stands(&mut self, label: &str, kinds: &[&str], [across, thick]: [f64; 2], varies: f64, grows: &str) {
        let of = |what: &str| format!("{label} {what}");
        let count = (across * across / 10_000.0 * thick).round() as i64;
        let seed = self.seed();
        self.node(
            &of("spots"),
            "scatter",
            &[("count", count.into()), ("seed", seed.into())],
        );
        self.wire("ground", &of("spots"), "geometry");
        self.node(&of("where"), "value_code", &[("code", grows.into())]);
        let turned = [
            ("random_turn", 360.0.into()),
            ("random_size", varies.into()),
            ("seed", seed.into()),
        ];
        self.node(label, "instance_on_points", &turned);
        self.wire(&of("spots"), label, "points");
        self.wire(&of("where"), label, "where");
        kinds.iter().for_each(|kind| self.wire(kind, label, "things"));
        self.object(label, label, [0.0; 3]);
    }

    fn object(&mut self, label: &str, node: &str, at: [f64; 3]) -> Object {
        let mut object = Object::new(label, Some(node));
        object.set("location", at.into());
        self.scene.set_object(label, object.clone());
        object
    }

    /// The one that renders go by.
    fn camera(&mut self, at: [f64; 3], to: [f64; 3]) {
        self.node("body", "camera_body", &[("position", at.into()), ("target", to.into())]);
        self.node("lens", "camera_lens", &[("focal", 24.0.into())]);
        self.node("camera", "camera_output", &[("name", "Camera".into())]);
        self.scene.add_wire(Wire::new("body", "camera", "lens", "camera"));
        self.scene.add_wire(Wire::new("lens", "camera", "camera", "camera"));
        self.object("Camera", "camera", [0.0; 3]);
        let render: Map = [("active_camera".into(), "camera".into())].into_iter().collect();
        self.scene.set_top("render", Value::Map(render));
    }

    fn material(&mut self, name: &str, stuff: &str, settings: Settings) {
        let mut material = Material::new(name, matter(stuff).expect("it is in the table"));
        for (path, value) in settings {
            material.set(&format!("principled.{path}"), value.clone());
        }
        self.scene.set_material(name, Some(material));
    }

    fn looks(&mut self) {
        let leaf = |color: [f64; 3]| {
            [
                ("base_color", color.into()),
                ("roughness", 0.45.into()),
                ("thin_wall", true.into()),
                ("subsurface_weight", 0.5.into()),
            ]
        };
        self.material("Leaf", "plastic", &leaf([0.09, 0.19, 0.035]));
        self.material("Needle", "plastic", &leaf([0.045, 0.1, 0.035]));
        self.material("Grass", "plastic", &leaf([0.17, 0.26, 0.06]));
        let wood = |color: [f64; 3]| [("base_color", color.into()), ("roughness", 0.9.into())];
        self.material("Bark", "oak", &wood([0.12, 0.085, 0.06]));
        self.material("Soil", "sandstone", &wood([0.14, 0.1, 0.06]));
        let water = [
            ("base_color", [0.02, 0.05, 0.04].into()),
            ("roughness", 0.03.into()),
            ("ior", 1.33.into()),
        ];
        self.material("Water", "plastic", &water);
        // a frond is a flat sheet, and its leaflets are cut out of it by a formula
        self.material("Fern", "plastic", &leaf([0.1, 0.23, 0.04]));
        let out = "u = abs(@uv.x - 0.5) * 2\n\
                   v = @uv.y\n\
                   edge = (1 - v) * smoothstep(0, 0.15, v)\n\
                   gap = fract(v * 18 - u * 2)\n\
                   out = where(u < 0.04, 1, where(u > edge, 0, step(gap, 0.68)))";
        self.node("leaflets", "value_code", &[("code", out.into())]);
        let fern = self.scene.materials().get("Fern").expect("just made");
        let mut fern = Material::clone(fern);
        fern.feed("principled.alpha", Some(("leaflets", "value")));
        self.scene.set_material("Fern", Some(fern));
    }

    /// The plants: nodes called "oak", "tall tree", "spruce", "bush", "fern" and "grass".
    fn plants(&mut self) {
        let grows = |what, many, from, sizes, leans| Grows {
            what,
            many,
            from,
            sizes,
            leans,
        };
        let stem = |long, radius, bends, sides, made_of| Stem {
            long,
            radius,
            bends,
            sides,
            made_of,
        };
        self.leaf("leaf", 0.17, 0.14, "Leaf");
        let twig = stem(0.55, 0.005, 0.06, 3, "Bark");
        self.stem("twig", &twig, &grows("leaf", 14, 0.15, [1.0, 0.8], [70.0, 25.0]));
        let branch = stem(3.0, 0.035, 0.35, 4, "Bark");
        self.stem("branch", &branch, &grows("twig", 22, 0.2, [1.2, 0.8], [65.0, 20.0]));
        let trunk = stem(9.0, 0.22, 0.5, 9, "Bark");
        self.stem("oak", &trunk, &grows("branch", 42, 0.28, [1.2, 0.45], [85.0, 15.0]));
        let trunk = stem(20.0, 0.35, 1.2, 9, "Bark");
        self.stem(
            "tall tree",
            &trunk,
            &grows("branch", 46, 0.62, [1.7, 0.8], [95.0, 20.0]),
        );

        self.leaf("needle", 0.09, 0.014, "Needle");
        let twig = stem(0.5, 0.004, 0.0, 3, "Bark");
        self.stem("needles", &twig, &grows("needle", 40, 0.05, [1.0, 0.7], [60.0, 35.0]));
        let branch = stem(2.4, 0.022, -0.3, 4, "Bark");
        self.stem("bough", &branch, &grows("needles", 20, 0.1, [1.3, 0.6], [60.0, 25.0]));
        let trunk = stem(14.0, 0.19, 0.0, 8, "Bark");
        self.stem("spruce", &trunk, &grows("bough", 60, 0.08, [1.25, 0.15], [105.0, 40.0]));

        let stalk = stem(1.1, 0.012, 0.1, 4, "Bark");
        self.stem("stalk", &stalk, &grows("twig", 9, 0.25, [0.9, 0.6], [60.0, 20.0]));
        self.patch("bush", "stalk", 11, 0.5, 0.8);

        let frond = [
            ("size", [0.3, 0.9, 0.0].into()),
            ("center", [0.0, 0.0, 0.45].into()),
            ("rows", 2.into()),
            ("columns", 6.into()),
            ("plane", "XZ".into()),
        ];
        self.node("frond flat", "grid", &frond);
        self.code(
            "frond bent",
            "frond flat",
            "@P.y += @P.z * @P.z * 0.5\n@P.z *= 1 - 0.25 * @P.z",
        );
        self.made_of("frond", "frond bent", "Fern");
        self.patch("fern", "frond", 14, 0.1, 1.0);

        self.leaf("blade", 0.34, 0.016, "Grass");
        self.patch("grass", "blade", 420, 1.1, 0.45);
    }
}

/// Woods so many meters wide and long. `thick`: 1 has as many plants as real ones, 2 twice as many. In the middle there is water, and it goes
/// along Y.
pub fn forest(woods: Woods, across: f64, thick: f64) -> Scene {
    let mut all = Maker {
        scene: Scene::new(),
        seeds: 0,
    };
    all.looks();
    all.plants();
    let rows = ((across / 2.0).round() as i64).clamp(21, 601);
    let size = [across, across, 0.0];
    let flat = [("size", size.into()), ("rows", rows.into()), ("columns", rows.into())];
    all.node("flat", "grid", &flat);
    // how far a place is from the middle of the water, and the slopes from there
    let bed = "far = abs(@P.x - 14 * sin(@P.y / 45))\n";
    let high = match woods {
        Woods::River => "@P.z = smoothstep(5, 11, far) * 2.2 - 1.4 + fbm(@P / 30) * 1.2 + max(far - 20, 0) * 0.06",
        Woods::Valley => {
            "@P.z = smoothstep(2, 7, far) * 1.8 - 1.2 + fbm(@P / 60) * 2 * smoothstep(5, 30, far) \
             + pow(max(far - 60, 0) / 100, 1.6) * 26 * (1 + 0.5 * fbm(@P / 140))"
        }
    };
    all.code("land", "flat", &format!("{bed}{high}"));
    all.made_of("ground", "land", "Soil");
    all.object("Ground", "ground", [0.0; 3]);
    let water = [("size", size.into()), ("rows", 2.into()), ("columns", 2.into())];
    all.node("water flat", "grid", &water);
    all.made_of("water", "water flat", "Water");
    all.object("Water", "water", [0.0; 3]);

    let dry = "out = where(@P.z > 0.25, 1, 0)";
    match woods {
        Woods::River => {
            all.stands("Trees", &["tall tree", "oak"], [across, 420.0 * thick], 0.35, dry);
            all.stands("Bushes", &["bush"], [across, 2500.0 * thick], 0.5, dry);
            all.stands("Ferns", &["fern"], [across, 7000.0 * thick], 0.5, dry);
            all.stands("Grass", &["grass"], [across, 3000.0 * thick], 0.3, dry);
        }
        Woods::Valley => {
            let wood = "out = where(@P.z > 3 + fbm(@P / 50) * 4, 1, 0)";
            let open = "out = where(@P.z > 0.3, 1, 0) * step(rand(index), 0.35 + fbm(@P / 25))";
            all.stands(
                "Trees",
                &["spruce", "spruce", "oak"],
                [across, 380.0 * thick],
                0.4,
                wood,
            );
            all.stands("Bushes", &["bush"], [across, 500.0 * thick], 0.6, open);
            all.stands("Grass", &["grass"], [across, 9000.0 * thick], 0.4, dry);
        }
    }

    let sky = [
        ("sun_elevation", 38.0.into()),
        ("sun_rotation", 115.0.into()),
        ("strength", 0.1.into()),
    ];
    all.node("sky", "sky", &sky);
    all.object("Sky", "sky", [0.0; 3]);

    // over the water, or from where the meadows end
    let first = -0.45 * across;
    let water = |y: f64, z: f64| [14.0 * (y / 45.0).sin(), y, z];
    match woods {
        Woods::River => all.camera(water((-0.4 * across).max(-30.0), 2.5), water(0.0, 3.0)),
        Woods::Valley => all.camera([20.0, first, 15.0], [-10.0, first + 0.5 * across, 12.0]),
    }
    all.scene
}
