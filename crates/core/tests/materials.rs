// SPDX-License-Identifier: GPL-3.0-or-later
//! Making, giving, changing and cleaning up materials, as a person does it.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, Start, State, command};
use orrastra_nodes::{Measure, Portion, weight};
use orrastra_scene::{Kind, Material, Name, Node, Scene, Value, matter};
use orrastra_strokes::{Brush, Point, Stroke};

const SCENE: &str = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
    "nodes": {"n1": {"type": "field_box"}, "n2": {"type": "field_box"}, "n3": {"type": "field_box"}}, "links": [],
    "objects": {"a": {"label": "A", "node": "n1"}, "b": {"label": "B", "node": "n2"}, "c": {"label": "C", "node": "n3"}, "e": {"label": "Empty"}}}}"#;

struct Bench(Desk);

impl Bench {
    fn new() -> Bench {
        let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("three.orrastra");
        std::fs::write(&path, SCENE).unwrap();
        desk.begin_here(|desk| desk.open_now(&path).unwrap());
        let bench = Bench(desk);
        bench.until(|s| s.scene.objects().get("a").is_some());
        bench
    }

    fn until(&self, there: impl Fn(&State) -> bool) {
        let start = Instant::now();
        while self.0.behind() || !there(&self.0.now()) {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "{:?}",
                self.0.notice().map(|n| n.text.clone())
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Does it, and gives what the bench says when it is done.
    fn run<const N: usize>(&self, id: &str, args: [(&str, Value); N]) {
        self.0.run(id, args);
        self.until(|_| true);
    }

    fn material(&self, object: &str) -> (Option<Name>, Material) {
        let now = self.0.now();
        let (id, material) = now.scene.material_of(now.scene.objects().get(object).unwrap());
        (id.cloned(), material.clone())
    }

    fn many(&self) -> usize {
        self.0.now().scene.materials().iter().count()
    }
}

impl Bench {
    /// The material in a file of its own, and what was said of that.
    fn exported(&self, name: &str, to: &std::path::Path, size: &str) -> String {
        let all = [
            ("path", to.to_str().unwrap().into()),
            ("material", name.into()),
            ("size", size.into()),
        ];
        self.run("export_material", all);
        let start = Instant::now();
        loop {
            let said = self.0.notice().map(|n| n.text.clone()).unwrap_or_default();
            if said.contains(&format!("Exported {name} ")) && to.exists() {
                return said.to_string();
            }
            assert!(start.elapsed() < Duration::from_secs(30), "{said}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The materials of a file, as the scene has them then.
    fn imported(&self, file: &std::path::Path) -> Material {
        let old = self.0.now();
        self.run("import_materials_of", [("path", file.to_str().unwrap().into())]);
        self.until(|now| now.scene.materials().iter().count() > old.scene.materials().iter().count());
        let now = self.0.now();
        let new = now
            .scene
            .materials()
            .iter()
            .find(|(id, _)| old.scene.materials().get(id).is_none());
        Material::clone(new.unwrap().1)
    }
}

/// What came in goes out as it was: each number of glTF, and what nobody here knows.
#[test]
fn a_material_goes_out_and_comes_back() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let all = [
        r#""pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.4, 0.6, 1], "metallicFactor": 0, "roughnessFactor": 0.3}, "extensions": {
            "KHR_materials_clearcoat": {"clearcoatFactor": 0.5, "clearcoatRoughnessFactor": 0.25},
            "KHR_materials_sheen": {"sheenColorFactor": [0.5, 0.25, 0.1], "sheenRoughnessFactor": 0.4},
            "KHR_materials_iridescence": {"iridescenceFactor": 1, "iridescenceIor": 1.7, "iridescenceThicknessMaximum": 350},
            "KHR_materials_specular": {"specularFactor": 0.75, "specularColorFactor": [1, 0.5, 0.25]},
            "MAKER_sparkle": {"much": 2}}"#,
        r#""pbrMetallicRoughness": {"metallicFactor": 0, "roughnessFactor": 0.1}, "emissiveFactor": [1, 0.5, 0], "extensions": {
            "KHR_materials_transmission": {"transmissionFactor": 0.9}, "KHR_materials_volume": {"thicknessFactor": 2,
                "attenuationColor": [0.8, 0.4, 0.2], "attenuationDistance": 0.03}, "KHR_materials_dispersion": {"dispersion": 0.5},
            "KHR_materials_ior": {"ior": 1.8}, "KHR_materials_emissive_strength": {"emissiveStrength": 4}}"#,
        r#""pbrMetallicRoughness": {"baseColorFactor": [0.9, 0.6, 0.3, 1], "roughnessFactor": 0.35}, "extensions": {
            "KHR_materials_anisotropy": {"anisotropyStrength": 0.3, "anisotropyRotation": 0.5}}"#,
        r#""alphaMode": "BLEND", "pbrMetallicRoughness": {"baseColorFactor": [0.1, 0.5, 0.1, 0.5], "metallicFactor": 0}, "extensions": {
            "KHR_materials_diffuse_transmission": {"diffuseTransmissionFactor": 0.4}}"#,
        r#""pbrMetallicRoughness": {"baseColorFactor": [1, 0.5, 0, 1]}, "extensions": {"KHR_materials_unlit": {}}"#,
    ];
    for (i, one) in all.iter().enumerate() {
        let (from, to) = (
            folder.path().join(format!("{i}.gltf")),
            folder.path().join(format!("{i}.glb")),
        );
        let text = format!(r#"{{"asset": {{"version": "2.0"}}, "materials": [{{"name": "One {i}", {one}}}]}}"#);
        std::fs::write(&from, text).unwrap();
        let first = bench.imported(&from);
        let said = bench.exported(&format!("One {i}"), &to, "auto");
        assert!(!said.contains("Not in it") && !said.contains("pictures"), "{said}");
        let second = bench.imported(&to);
        for (_, settings) in orrastra_scene::material_settings("principled") {
            for setting in settings.iter().filter(|s| s.id.starts_with("principled.")) {
                let of = |m: &Material| {
                    let value = m.setting(&setting.id).unwrap_or(&setting.default).clone();
                    value
                        .numbers::<3>()
                        .map(|all| all.to_vec())
                        .or(value.number().map(|x| vec![x]))
                        .ok_or(value)
                };
                let same = match (of(&first), of(&second)) {
                    (Ok(a), Ok(b)) => a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-4 * a.abs().max(1.0)),
                    (a, b) => a == b,
                };
                assert!(same, "{i} {}: {:?} {:?}", setting.id, of(&first), of(&second));
            }
        }
        let kept = |m: &Material| m.all().map("from_file").and_then(|of| of.get("kept").cloned());
        assert_eq!(kept(&first), kept(&second));
        // in the words of OpenPBR, and from these back into Blender's
        let (through, last) = (
            folder.path().join(format!("{i}.mtlx")),
            folder.path().join(format!("{i} again.glb")),
        );
        let said = bench.exported(&format!("One {i}"), &through, "auto");
        if said.contains("which way it is brushed") {
            continue; // the one thing that gets lost there
        }
        let open = bench.imported(&through);
        bench.exported(open.label().unwrap(), &last, "auto");
        alike(&first, &bench.imported(&last));
    }
}

/// The numbers of a look, by their names, where they aren't as usual.
fn numbers(of: &Material) -> Vec<(String, Vec<f64>)> {
    let all = orrastra_scene::material_settings(of.model()).flat_map(|(_, all)| all);
    let all = all.filter(|s| s.id.starts_with(of.model())).map(|s| {
        let value = of.setting(&s.id).unwrap_or(&s.default);
        let one = || match value {
            Value::Bool(on) => vec![f64::from(*on)],
            value => vec![value.number().unwrap()],
        };
        (
            s.id.to_string(),
            value.numbers::<3>().map_or_else(one, |all| all.to_vec()),
        )
    });
    all.collect()
}

fn alike(a: &Material, b: &Material) {
    for ((name, a), (_, b)) in numbers(a).iter().zip(numbers(b)) {
        let same = a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-4 * a.abs().max(1.0));
        assert!(same, "{name}: {a:?} became {b:?}");
    }
}

/// An OpenPBR surface goes out and comes back as it was, with what nobody here shows. Standard Surface becomes one. What only other
/// programs know is shown by what can be guessed, said, and kept with the scene word for word.
#[test]
fn a_material_goes_through_materialx() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, kind: &str, inputs: &str| {
        let inputs: String = (inputs.split(';').map(|i| i.split(' ').collect::<Vec<_>>()))
            .map(|i| {
                format!(
                    r#"<input name="{}" type="{}" value="{}" {}/>"#,
                    i[0],
                    i[1],
                    i[2],
                    i.get(3).unwrap_or(&"")
                )
            })
            .collect();
        let text = format!(
            r#"<?xml version="1.0"?><materialx version="1.39" colorspace="lin_rec709"><{kind} name="s" type="surfaceshader">{inputs}</{kind}>
            <surfacematerial name="{name}" type="material"><input name="surfaceshader" type="surfaceshader" nodename="s"/></surfacematerial></materialx>"#
        );
        let at = folder.path().join(format!("{name}.mtlx"));
        std::fs::write(&at, &text).unwrap();
        (bench.imported(&at), text)
    };
    let (open, _) = file(
        "Open",
        "open_pbr_surface",
        "base_color color3 0.1,0.2,0.3;base_metalness float 0.5;specular_roughness float 0.45;specular_roughness_anisotropy float 0.25;\
         transmission_weight float 0.3;transmission_color color3 1,0.5,0.5;transmission_depth float 20 unit=\"centimeter\";transmission_scatter color3 0.1,0.2,0.3;\
         transmission_dispersion_scale float 1;transmission_dispersion_abbe_number float 36;coat_weight float 0.7;subsurface_weight float 0.5;\
         subsurface_radius float 3 unit=\"millimeter\";subsurface_radius_scale color3 2,0.5,0.25;coat_ior float 1.8;fuzz_weight float 0.2;thin_film_weight float 1;thin_film_thickness float 400 unit=\"nanometer\";\
         emission_luminance float 500;geometry_opacity float 0.9;geometry_thin_walled boolean true"
            .replace("         ", "")
            .as_str(),
    );
    assert_eq!(open.setting("openpbr.thin_film_thickness").unwrap().number(), Some(0.4));
    let to = folder.path().join("back.mtlx");
    let said = bench.exported("Open", &to, "auto");
    assert!(!said.contains("Not in it") && !said.contains("pictures"), "{said}");
    let back = bench.imported(&to);
    alike(&open, &back);
    let text = std::fs::read_to_string(&to).unwrap();
    assert!(text.contains(r#"name="transmission_depth" type="float" value="0.2" unittype="distance" unit="meter""#));

    // the same in a package of USD, which counts in meters
    let to = folder.path().join("back.usdz");
    bench.exported("Open", &to, "auto");
    let back = bench.imported(&to);
    alike(&open, &back);
    assert_eq!(back.setting("openpbr.transmission_depth").unwrap().number(), Some(0.2));
    assert_eq!(back.setting("openpbr.subsurface_radius").unwrap().number(), Some(0.003));

    let (standard, _) = file(
        "Standard",
        "standard_surface",
        "base float 1;base_color color3 0.5,0.4,0.3;coat float 0.5;coat_color color3 1,0,0;emission float 2;transmission_dispersion float 55;subsurface float 0.5;subsurface_scale float 0.01;thin_film_thickness float 300;opacity color3 0.5,0.5,0.5",
    );
    let said = |of: &Material, what: &str| of.not_shown().any(|l| l.contains(what));
    assert!(said(&standard, "taken as meters") && !said(&open, "taken as meters"));
    for (name, x) in [
        ("specular_roughness", 0.2),
        ("coat_weight", 0.5),
        ("emission_luminance", 2000.0),
        ("transmission_dispersion_scale", 1.0),
        ("transmission_dispersion_abbe_number", 55.0),
        ("subsurface_radius", 0.01),
        ("thin_film_thickness", 0.3),
        ("geometry_opacity", 0.5),
    ] {
        assert_eq!(
            standard.setting(&format!("openpbr.{name}")).unwrap().number(),
            Some(x),
            "{name}"
        );
    }

    let (strange, text) = file(
        "Strange",
        "glitter_surface",
        "base_color color3 0.5,0.25,0.125;flakes float 9",
    );
    assert_eq!(
        strange.setting("principled.base_color"),
        Some(&[0.5, 0.25, 0.125].into())
    );
    let kept = strange.all().map("from_file").unwrap();
    assert!(
        kept.get("lost").unwrap().list().unwrap()[0]
            .text()
            .unwrap()
            .contains("glitter_surface")
    );
    assert_eq!(kept.map("kept").unwrap().text("mtlx").map(|t| &**t), Some(&*text));
}

/// Nodes that nobody here knows, each wired to the one before in every way that is tried: an hour if each way asked anew.
#[test]
fn unknown_nodes_behind_each_other_end() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let mut nodes = String::from(r#"<riddle name="n0" type="color3"/>"#);
    for i in 1..=12 {
        let wires = ["in", "in1", "fg", "bg", "value", "default"]
            .map(|way| format!(r#"<input name="{way}" type="color3" nodename="n{}"/>"#, i - 1));
        nodes += &format!(r#"<riddle name="n{i}" type="color3">{}</riddle>"#, wires.concat());
    }
    let text = format!(
        r#"<?xml version="1.0"?><materialx version="1.39">{nodes}<open_pbr_surface name="s" type="surfaceshader">
        <input name="base_color" type="color3" nodename="n12"/><input name="base_metalness" type="float" value="0.5"/></open_pbr_surface>
        <surfacematerial name="Riddle" type="material"><input name="surfaceshader" type="surfaceshader" nodename="s"/></surfacematerial></materialx>"#
    );
    let at = folder.path().join("riddle.mtlx");
    std::fs::write(&at, text).unwrap();
    let riddle = bench.imported(&at);
    assert_eq!(riddle.setting("openpbr.base_metalness").unwrap().number(), Some(0.5));
    assert!(riddle.not_shown().any(|lost| lost.contains("riddle")));
}

/// What is told in Blender's words looks the same when OpenPBR's words tell it.
#[test]
fn nodes_go_out_to_materialx() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/materialx/values.mtlx");
    bench.run("import_materials_of", [("path", file.into())]);
    bench.until(|s| s.scene.material_said("tiledimage").is_some());
    let to = folder.path().join("tiles.mtlx");
    let said = bench.exported("tiledimage", &to, "512");
    assert!(said.contains("512 by 512"), "{said}");
    let back = bench.imported(&to);
    let (node, out) = back.fed("openpbr.emission_color").unwrap();
    let now = bench.0.now();
    let image = now.scene.nodes().get(node).unwrap();
    let shown = folder.path().join("tiles_textures/emission_color.png");
    assert_eq!(out, "colour");
    assert_eq!(
        std::path::Path::new(image.setting("image").unwrap().text().unwrap()),
        shown
    );
    assert_eq!(image.setting("holds").unwrap(), &"colour".into());
    assert!(shown.is_file());

    // in a package of USD the pictures lie in the file itself, and are read from there
    let to = folder.path().join("tiles.usdz");
    bench.exported("tiledimage", &to, "512");
    let back = bench.imported(&to);
    let (node, _) = back.fed("openpbr.emission_color").unwrap();
    let now = bench.0.now();
    let image = now.scene.nodes().get(node).unwrap();
    assert_eq!(image.setting("image").unwrap(), &to.to_str().unwrap().into());
    assert_eq!(image.setting("inside").unwrap(), &"textures/emission_color.png".into());
    let last = folder.path().join("last.mtlx");
    bench.exported(back.label().unwrap(), &last, "512");
    let png = |path: &std::path::Path| std::fs::read(path).unwrap();
    assert!(png(&folder.path().join("last_textures/emission_color.png")) == png(&shown));
}

/// A stage of USD as studios put them together: materials in a file of their own, lengths in centimeters, normals and roughness in one
/// picture, a shader of some renderer beside the plain one. Each material comes once, however many things wear it.
#[test]
fn materials_come_out_of_usd() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    std::fs::create_dir(at("maps")).unwrap();
    let dots = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/materialx/dots.png");
    std::fs::copy(dots, at("maps/dots.png")).unwrap();
    let looks = r#"#usda 1.0
def Scope "Looks" {
    def Material "Plain" {
        token outputs:surface.connect = </Looks/Plain/S.outputs:surface>
        token outputs:displacement.connect = </Looks/Plain/S.outputs:displacement>
        token outputs:glint:surface.connect = </Looks/Plain/G.outputs:out>
        color3f inputs:paint = (0.5, 0.25, 0.125)
        def Shader "G" { uniform token info:id = "Glint"
            token outputs:out }
        def Shader "S" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor.connect = </Looks/Plain.inputs:paint>
            float inputs:roughness.connect = </Looks/Plain/T.outputs:g>
            normal3f inputs:normal.connect = </Looks/Plain/N.outputs:rgb>
            float inputs:displacement.connect = </Looks/Plain/T.outputs:b>
            token outputs:surface
            token outputs:displacement
        }
        def Shader "T" { uniform token info:id = "UsdUVTexture"
            asset inputs:file = @./maps/dots.png@
            token inputs:sourceColorSpace = "raw"
            token inputs:wrapS = "repeat"
            token inputs:wrapT = "repeat"
            float outputs:g
            float outputs:b }
        def Shader "N" { uniform token info:id = "UsdUVTexture"
            asset inputs:file = @./maps/dots.png@
            float4 inputs:scale = (2, 2, 2, 1)
            float4 inputs:bias = (-1, -1, -1, 0)
            token inputs:sourceColorSpace = "raw"
            float3 outputs:rgb }
    }
    def Material "Strange" {
        token outputs:glint:surface.connect = </Looks/Strange/G.outputs:out>
        def Shader "G" { uniform token info:id = "Glint"
            color3f inputs:base_color = (0.1, 0.2, 0.3)
            token outputs:out }
    }
}"#;
    std::fs::write(at("looks.usda"), looks).unwrap();
    let wears = |name: &str| format!("def Xform \"{name}\" (references = @./looks.usda@</Looks>) {{}}\n");
    let stage = format!("#usda 1.0\n(metersPerUnit = 0.01)\n{}{}", wears("A"), wears("B"));
    std::fs::write(at("stage.usda"), stage).unwrap();

    bench.run(
        "import_materials_of",
        [("path", at("stage.usda").to_str().unwrap().into())],
    );
    bench.until(|s| s.scene.material_said("Strange").is_some());
    let now = bench.0.now();
    assert_eq!(now.scene.materials().len(), 2);
    let (_, plain) = now.scene.material_said("Plain").unwrap();
    assert_eq!(plain.setting("principled.base_color"), Some(&[0.5, 0.25, 0.125].into()));
    let node = |id: &str| now.scene.nodes().get(id).unwrap();
    let behind = |id: &str, into: &str| {
        let wire = now.scene.wires_in(id).find(|w| *w.into == *into).unwrap();
        node(&wire.from)
    };
    let (map, _) = plain.fed("normal").unwrap();
    let picture = behind(map, "colour");
    // Windows has a short and a long name for one folder
    let image = picture.setting("image").and_then(Value::text).unwrap();
    let whole = |path: &Path| path.canonicalize().unwrap();
    assert_eq!(whole(Path::new(image)), whole(&at("maps/dots.png")));
    assert!(!image.contains('?'), "{image}");
    // black where nothing else is said, and numbers as they are
    assert_eq!(picture.setting("outside"), Some(&"nothing outside".into()));
    assert_eq!(picture.setting("holds"), Some(&"data".into()));
    assert!(plain.fed("principled.roughness").is_some());
    let (moves, _) = plain.fed("displacement").unwrap();
    assert_eq!(node(moves).setting("scale").and_then(Value::number), Some(0.01));
    let (_, strange) = now.scene.material_said("Strange").unwrap();
    assert_eq!(strange.setting("principled.base_color"), Some(&[0.1, 0.2, 0.3].into()));
    let kept = strange.all().map("from_file").unwrap().map("kept").unwrap();
    assert!(kept.text("usd").unwrap().contains(r#"info:id = "Glint""#));
}

/// Opening it would tell the server who asks, and on Windows sends it the person's login. What can't be brought in is said.
#[test]
fn a_file_cannot_make_us_ask_a_server() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("far.usda");
    let far = r#"#usda 1.0
def Material "Far" {
    token outputs:surface.connect = <S.outputs:surface>
    def Shader "S" { uniform token info:id = "UsdPreviewSurface"
        color3f inputs:diffuseColor.connect = <../T.outputs:rgb>
        token outputs:surface }
    def Shader "T" { uniform token info:id = "UsdUVTexture"
        asset inputs:file = @//far.invalid/share/x.usdz[a.png]@
        float3 outputs:rgb }
}
def Material "Round" {
    token outputs:surface.connect = <S.outputs:surface>
    def Shader "S" { uniform token info:id = "UsdPreviewSurface"
        float inputs:roughness.connect = <../S.outputs:surface>
        token outputs:surface }
}"#;
    std::fs::write(&file, far).unwrap();
    bench.run("import_materials_of", [("path", file.to_str().unwrap().into())]);
    bench.until(|s| s.scene.material_said("Far").is_some());
    let now = bench.0.now();
    let pictures: Vec<_> = now
        .scene
        .nodes()
        .iter()
        .filter_map(|(_, n)| n.setting("image"))
        .collect();
    assert_eq!(pictures, [&folder.path().join("x.usdz").to_str().unwrap().into()]);
    let said = bench.0.notice().unwrap().text.to_string();
    assert!(said.contains("one material is left out: its nodes go round"), "{said}");
}

/// A length that is far off for the thing a material is on is named, and one that fits is not.
#[test]
fn far_too_long_bumps_are_named() {
    use orrastra_core::far_off;
    let bench = Bench::new();
    let node = |scene: &mut Scene, id: &str, kind: &str, settings: &str| {
        let Value::Map(settings) = Value::read(settings).unwrap() else {
            panic!()
        };
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
    };
    let mut scene = bench.0.now().scene.clone();
    node(&mut scene, "bump", "look_bump", r#"{"distance": 1}"#);
    let mut material = Material::usual().clone();
    material.feed("normal", Some(("bump", "normal")));
    let found = |scene: &Scene, longest| {
        far_off(scene, &material, longest)
            .iter()
            .map(|f| f.is_large)
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&scene, 0.1), [true]);
    assert_eq!(found(&scene, 2.0), [false; 0]);
    assert_eq!(found(&scene, 200_000.0), [false]);
}

/// A flat square with nodes on it: what differs from place to place is in the pictures of the file, and bumps rise along the UV map.
#[test]
fn nodes_go_out_as_pictures() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    bench.run(
        "new_material",
        [
            ("label", "Tiles".into()),
            ("stuff", "plastic".into()),
            ("objects", names(&["a"])),
        ],
    );
    let now = bench.0.now();
    let id = now.scene.material_said("Tiles").unwrap().0.clone();
    bench.run("use_material_nodes", [("material", Value::Text(id))]);
    let surface = bench.0.now().nodes.last().unwrap().clone();
    let node = |kind: &str, settings: &[(&str, Value)]| {
        bench.run("add_node", [("type", kind.into())]);
        let id = bench.0.now().nodes.last().unwrap().clone();
        for (name, value) in settings {
            let all = [
                ("node", Value::Text(id.clone())),
                ("param", (*name).into()),
                ("value", value.clone()),
            ];
            bench.run("set_node_param", all);
        }
        id
    };
    let wire = |from: &Name, out: &str, to: &Name, into: &str| {
        let text = |x: &Name| Value::Text(x.clone());
        bench.run(
            "connect",
            [
                ("source", text(from)),
                ("output", out.into()),
                ("target", text(to)),
                ("input", into.into()),
            ],
        );
    };
    // the height goes up to the right, one meter on two
    let uv = node("look_place", &[]);
    let parts = node("value_separate", &[]);
    wire(&uv, "uv", &parts, "value");
    let bump = node("look_bump", &[("distance", 0.5.into())]);
    wire(&parts, "x", &bump, "height");
    wire(&bump, "normal", &surface, "normal");
    wire(&parts, "x", &surface, "roughness");
    wire(&uv, "uv", &surface, "colour");
    let to = folder.path().join("tiles.glb");
    let said = bench.exported("Tiles", &to, "512");
    assert!(said.contains("512 by 512") && !said.contains("Not in it"), "{said}");

    let bytes = std::fs::read(&to).unwrap();
    let text = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + text]).unwrap();
    let data = &bytes[28 + text..];
    let picture = |of: &serde_json::Value| {
        let image = &json["images"][json["textures"][of["index"].as_u64().unwrap() as usize]["source"]
            .as_u64()
            .unwrap() as usize];
        let view = &json["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
        let [at, long] = ["byteOffset", "byteLength"].map(|n| view[n].as_u64().unwrap() as usize);
        let mut reader = png::Decoder::new(std::io::Cursor::new(&data[at..at + long]))
            .read_info()
            .unwrap();
        let mut dots = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut dots).unwrap();
        let wide = dots.len() / (512 * 512);
        assert_eq!((info.width, info.height), (512, 512));
        // a quarter from the left and an eighth from the top
        move |k: usize| dots[(64 * 512 + 128) * wide + k]
    };
    let material = &json["materials"][0];
    let color = picture(&material["pbrMetallicRoughness"]["baseColorTexture"]);
    let screen = |x: f64| ((1.055 * x.powf(1.0 / 2.4) - 0.055) * 255.0).round() as i32;
    let near = |a: u8, b: i32| (i32::from(a) - b).abs() <= 1;
    assert!(near(color(0), screen(0.2510)) && near(color(1), screen(0.8740)) && color(2) == 0);
    let rough = picture(&material["pbrMetallicRoughness"]["metallicRoughnessTexture"]);
    assert!(near(rough(1), 64), "{}", rough(1));
    let normal = picture(&material["normalTexture"]);
    let slant = 1.25f64.sqrt();
    let expected = [-0.5 / slant, 0.0, 1.0 / slant].map(|x| ((x * 0.5 + 0.5) * 255.0).round() as i32);
    assert!(
        (0..3).all(|k| near(normal(k), expected[k])),
        "{:?} {expected:?}",
        [0, 1, 2].map(normal)
    );
}

/// A mix is told as one surface. Light of its own stays as bright as it is, also above white and on what one sees through, and what no
/// part of the mix has is neither in the file nor on the list.
#[test]
fn mixes_go_out_as_they_look() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let text = |x: &Name| Value::Text(x.clone());
    let node = |kind: &str, settings: &[(&str, Value)]| {
        bench.run("add_node", [("type", kind.into())]);
        let id = bench.0.now().nodes.last().unwrap().clone();
        for (name, value) in settings {
            let all = [("node", text(&id)), ("param", (*name).into()), ("value", value.clone())];
            bench.run("set_node_param", all);
        }
        id
    };
    let wire = |from: &Name, out: &str, to: &Name, into: &str| {
        let all = [
            ("source", text(from)),
            ("output", out.into()),
            ("target", text(to)),
            ("input", into.into()),
        ];
        bench.run("connect", all);
    };
    let lobe = |kind: &str, color: [f64; 3], strength: f64| {
        let mut all = vec![("kind", Value::from(kind)), ("colour", color.into())];
        if kind == "glow" {
            all.push(("strength", strength.into()));
        }
        node("look_lobe", &all)
    };
    let goes = |name: &str, surface: &Name| {
        let all = [
            ("label", name.into()),
            ("stuff", "plastic".into()),
            ("objects", names(&["a"])),
        ];
        bench.run("new_material", all);
        let id = bench.0.now().scene.material_said(name).unwrap().0.clone();
        let all = [
            ("material", text(&id)),
            ("param", "surface".into()),
            ("node", text(surface)),
        ];
        bench.run("feed_material", all);
        let to = folder.path().join(format!("{name}.glb"));
        let said = bench.exported(name, &to, "512");
        let bytes = std::fs::read(&to).unwrap();
        let long = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + long]).unwrap();
        (json["materials"][0].clone(), said)
    };
    let mix = |mode: &str, a: &Name, b: &Name| {
        let mix = node("look_mix", &[("mode", mode.into())]);
        wire(a, "shader", &mix, "a");
        wire(b, "shader", &mix, "b");
        mix
    };
    // what comes of its light: its color, its strength and how much of it is seen
    let light = |of: &serde_json::Value| -> [f64; 3] {
        let plain = &of["pbrMetallicRoughness"]["baseColorFactor"];
        let seen = if of["alphaMode"] == "BLEND" {
            plain[3].as_f64().unwrap()
        } else {
            1.0
        };
        let more = &of["extensions"];
        let strong = more["KHR_materials_emissive_strength"]["emissiveStrength"]
            .as_f64()
            .unwrap_or(1.0);
        let color = if more["KHR_materials_unlit"].is_null() {
            &of["emissiveFactor"]
        } else {
            plain
        };
        [0, 1, 2].map(|k| color[k].as_f64().unwrap_or(0.0) * strong * seen)
    };
    let is = |got: [f64; 3], all: [f64; 3]| {
        let same = got.iter().zip(all).all(|(a, b)| (a - b).abs() < 1e-3 * b.max(1.0));
        assert!(same, "{got:?} {all:?}");
    };

    let red = [1.0, 0.2, 0.1];
    let (sign, _) = goes("Sign", &lobe("glow", red, 1.0));
    assert!(!sign["extensions"]["KHR_materials_unlit"].is_null());
    is(light(&sign), red);
    let (lamp, _) = goes("Lamp", &lobe("glow", red, 5.0));
    assert!(lamp["extensions"]["KHR_materials_unlit"].is_null());
    is(light(&lamp), [5.0, 1.0, 0.5]);
    // the same where a pattern says how bright: up to 4 on the right
    let (uv, parts, glow) = (
        node("look_place", &[]),
        node("value_separate", &[]),
        lobe("glow", red, 1.0),
    );
    let more = node("value_math", &[("operation", "multiply".into()), ("b", 4.0.into())]);
    wire(&uv, "uv", &parts, "value");
    wire(&parts, "x", &more, "a");
    wire(&more, "value", &glow, "strength");
    let (screen, _) = goes("Screen", &glow);
    assert!(!screen["emissiveTexture"].is_null(), "{screen}");
    assert!((light(&screen)[0] - 4.0).abs() < 0.05, "{screen}");

    let (clear, glow) = (lobe("transparent", [1.0; 3], 0.0), lobe("glow", red, 1.0));
    let (half, _) = goes("Half", &mix("mix", &clear, &glow));
    assert_eq!(half["pbrMetallicRoughness"]["baseColorFactor"][3], 0.5);
    is(light(&half), [0.5, 0.1, 0.05]);
    let (shield, _) = goes("Shield", &mix("add", &clear, &glow));
    assert!(shield["pbrMetallicRoughness"]["baseColorFactor"][3].as_f64().unwrap() < 0.03);
    is(light(&shield), red);

    let (matt, shiny) = (lobe("matt", [0.1, 0.2, 0.8], 0.0), lobe("glossy", [1.0; 3], 0.0));
    let (mix, rim) = (mix("mix", &matt, &shiny), node("look_fresnel", &[]));
    wire(&rim, "fresnel", &mix, "factor");
    let (car, said) = goes("Car", &mix);
    assert!(
        car["extensions"]["KHR_materials_clearcoat"].is_null() && car["alphaMode"].is_null(),
        "{car}"
    );
    assert!(
        !said.contains("coat") && !said.contains("film") && !said.contains("under"),
        "{said}"
    );
}

fn names(all: &[&str]) -> Value {
    Value::List(all.iter().map(|n| Value::from(*n)).collect())
}

/// On what is picked, and on a new ball when nothing is.
#[test]
fn an_energy_surface_from_the_add_menu() {
    let bench = Bench::new();
    bench.run("select", [("objects", names(&["a"]))]);
    bench.run("add_energy_surface", []);
    bench.run("select_none", []);
    bench.run("add_energy_surface", [("pattern", "hexagons".into())]);
    let now = bench.0.now();
    let ball = now.active.clone().unwrap();
    assert!(now.scene.objects().iter().count() == 5 && &*ball != "a");
    for (object, pattern) in [("a", "plasma"), (&*ball, "hexagons")] {
        let (_, material) = bench.material(object);
        let (node, out) = material.fed("surface").unwrap();
        let node = now.scene.nodes().get(node).unwrap();
        assert_eq!((&*node.kind, out), ("energy_surface", "shader"));
        assert_eq!(node.setting("pattern"), Some(&pattern.into()));
    }
}

/// Between two that are picked it hangs from one to the other and keeps its length when one moves. With none picked it hangs by itself.
#[test]
fn a_cable_from_the_add_menu() {
    let bench = Bench::new();
    bench.run("move", [("objects", names(&["b"])), ("by", [3.0, 0.0, 4.0].into())]);
    for (picked, held) in [(&["a", "b"][..], ["a", "b"]), (&[], ["", ""])] {
        bench.run("select_none", []);
        if !picked.is_empty() {
            bench.run("select", [("objects", names(picked))]);
        }
        bench.run("hang_cable", [("kind", "chain".into())]);
        let now = bench.0.now();
        let object = now.active.clone().unwrap();
        let node = now.scene.objects().get(&object).unwrap().node().unwrap().clone();
        let node = now.scene.nodes().get(&node).unwrap();
        let word = |id: &str| node.setting(id).and_then(Value::text).map_or("", |t| t).to_owned();
        assert_eq!([word("start_on"), word("end_on")], held);
        assert_eq!((word("from").as_str(), word("kind").as_str()), (&*object, "chain"));
        assert_eq!(bench.material(&object).1.stuff().unwrap().id, "steel");
        if !picked.is_empty() {
            assert_eq!(node.setting("end"), Some(&[3.0, 0.0, 4.0].into()));
            let long = node.setting("length").unwrap().number().unwrap();
            assert!(long > 5.0 && long < 5.5, "{long}");
        }
    }
}

/// One object with its parts in it. All of it gets brighter with the frame.
#[test]
fn each_ready_window_from_the_add_menu() {
    let bench = Bench::new();
    let command = command("create_window").unwrap();
    let Kind::Choice(kinds) = &command.inputs.iter().find(|i| &*i.id == "kind").unwrap().kind else {
        panic!("no choice")
    };
    for kind in kinds {
        let before = bench.0.now().scene.objects().iter().count();
        bench.run("create_window", [("kind", (&**kind).into()), ("title", "Mine".into())]);
        let now = bench.0.now();
        assert_eq!(
            now.scene.objects().iter().count(),
            before + 1,
            "{kind}: {:?}",
            bench.0.notice().map(|n| n.text.clone())
        );
        let window = now.nodes.iter().next().unwrap();
        assert_eq!(
            now.scene.nodes().get(window).unwrap().setting("title"),
            Some(&"Mine".into())
        );
        assert_eq!(now.scene.wires_in(window).count() == 0, &**kind == "empty");
        let lights: Vec<&Name> = now.scene.wires_out(window).map(|w| &w.to).collect();
        assert_eq!(lights.len(), 6, "five layers, and what else stands in it");
    }
}

#[test]
fn a_material_goes_through_its_life() {
    let bench = Bench::new();
    let number = |m: &Material, path: &str| m.setting(path).unwrap().number().unwrap();
    bench.run(
        "new_material",
        [("objects", names(&["a", "b", "e"])), ("stuff", "steel".into())],
    );
    let (steel, material) = bench.material("a");
    let steel = steel.unwrap();
    assert_eq!(
        (bench.material("b").0.as_ref(), bench.material("c").0),
        (Some(&steel), None)
    );
    assert_eq!(
        (material.density(), number(&material, "principled.metallic")),
        (7850.0, 1.0)
    );
    let empty = bench.0.now().scene.objects().get("e").unwrap().material().cloned();
    assert_eq!(empty, None, "what has no shape takes none");

    // its look goes along with what it is made of until someone changes it
    let set = |param: &str, value: Value| {
        let id = Value::Text(steel.clone());
        bench.run(
            "set_material_param",
            [("material", id), ("param", param.into()), ("value", value)],
        );
        bench.material("a").1
    };
    let oak = set("made_of.stuff", "oak".into());
    assert_eq!((oak.density(), number(&oak, "principled.metallic")), (750.0, 0.0));
    assert_eq!(
        oak.label().unwrap().as_ref(),
        "Oak",
        "it was only called what it was made of"
    );
    let red = set("principled.base_color.r", 0.9.into());
    assert_eq!(
        red.setting("principled.base_color").unwrap().list().unwrap()[0],
        0.9.into()
    );
    let gold = set("made_of.stuff", "Gold".into());
    assert_eq!((gold.density(), number(&gold, "principled.metallic")), (19300.0, 0.0));
    assert_eq!(set("principled.roughness", 7.0.into()), gold, "past the end is refused");

    // a copy for one of them, and back
    bench.run("copy_material", [("objects", names(&["b"]))]);
    let own = bench.material("b");
    assert!(own.0.as_ref() != Some(&steel) && own.1.density() == 19300.0 && bench.many() == 2);
    bench.run("undo", []);
    assert_eq!((bench.many(), bench.material("b").0), (1, Some(steel.clone())));

    bench.run("set_default_material", [("material", "Gold".into())]);
    assert_eq!(bench.material("c").0, Some(steel.clone()));
    bench.run("remove_material", [("material", Value::Text(steel.clone()))]);
    assert_eq!((bench.many(), bench.material("a").0), (0, None));
    bench.run("undo", []);
    assert_eq!(bench.material("c").0, Some(steel));
}

/// Paint is laid over primer, scratched, moved and taken off, each as one step, and weighs what is there of it.
#[test]
fn layers_and_finishes_lie_on_a_material() {
    let bench = Bench::new();
    bench.run("new_material", [("objects", names(&["a"])), ("stuff", "steel".into())]);
    let id = bench.material("a").0.unwrap();
    let on = |command: &str, name: &str, value: Value| {
        bench.run(command, [("material", Value::Text(id.clone())), (name, value)]);
        bench.material("a").1
    };
    let of = |m: &Material, name: &str| -> Vec<String> {
        let now = bench.0.now();
        let called = |id: &Name| {
            now.scene
                .materials()
                .get(id)
                .and_then(|m| m.label())
                .map(|l| l.to_string())
        };
        assert!(m.layers_of().all(|id| called(id).is_some()), "{name}");
        m.layers_of().filter_map(called).collect()
    };
    on("add_material_layer", "of", "primer".into());
    let two = on("add_material_layer", "of", "paint".into());
    assert_eq!(of(&two, "both"), ["Primer", "Paint"]);
    let paths: Vec<String> = two.layers().map(|l| format!("layers.{}", l.id)).collect();
    let set = |path: &str, value: Value| {
        let all = [
            ("material", Value::Text(id.clone())),
            ("param", path.into()),
            ("value", value),
        ];
        bench.run("set_material_param", all);
        bench.material("a").1
    };
    let thick = set(&format!("{}.thickness", paths[1]), 2e-4.into());
    assert_eq!(thick.layers().map(|l| l.thickness).collect::<Vec<_>>(), [1e-4, 2e-4]);
    assert_eq!(
        set(&format!("{}.coverage", paths[1]), 3.0.into()),
        thick,
        "more than all is refused"
    );
    assert_eq!(
        set(&format!("{}.material", paths[1]), Value::Text(id.clone())),
        thick,
        "not on itself"
    );

    // six square meters of both, on a cubic meter of steel
    let now = bench.0.now();
    let object = now.scene.objects().get("a").unwrap();
    let portion = Portion {
        volume: 1.0,
        area: 6.0,
        ..Portion::default()
    };
    let measure = Measure {
        portions: vec![portion],
        ..Measure::default()
    };
    let kilos = weight(&now.scene, object, || Ok(Arc::new(measure))).unwrap().kilos;
    let stuff = |id| matter(id).unwrap().density;
    let want = 7850.0 + 6.0 * (1e-4 * stuff("primer") + 2e-4 * stuff("paint"));
    assert!((kilos - want).abs() < 1e-6, "{kilos} and not {want}");

    bench.run(
        "move_on_material",
        [
            ("material", Value::Text(id.clone())),
            ("item", Value::Text(paths[1].as_str().into())),
            ("way", "down".into()),
        ],
    );
    assert_eq!(of(&bench.material("a").1, "moved"), ["Paint", "Primer"]);
    bench.run("undo", []);
    assert_eq!(bench.material("a").1, thick);
    let polished = on("add_material_finish", "finish", "polished".into());
    assert_eq!(polished.finishes().count(), 1);
    assert_eq!(polished.density(), 7850.0);
    let item = Value::Text(paths[0].as_str().into());
    assert_eq!(of(&on("remove_on_material", "item", item), "taken off"), ["Paint"]);
    for _ in 0..3 {
        bench.run("undo", []);
    }
    assert_eq!(bench.material("a").1, two);
}

/// A node takes over how a material looks, with its numbers. Copies and pasted ones have nodes of their own.
#[test]
fn a_material_is_made_with_nodes() {
    let bench = Bench::new();
    bench.run(
        "new_material",
        [("objects", names(&["a", "b"])), ("stuff", "gold".into())],
    );
    let id = Value::Text(bench.material("a").0.unwrap());
    let feed = |param: &str, node: Value| {
        let args = [("material", id.clone()), ("param", param.into()), ("node", node)];
        bench.run("feed_material", args);
        bench.material("a").1
    };
    let setting = |node: &str, id: &str| bench.0.now().scene.nodes().get(node).unwrap().setting(id).cloned();
    let node = |m: &Material, what: &str| m.fed(what).map(|(node, _)| Name::from(node));
    let nodes = || bench.0.now().scene.nodes().len();

    bench.run("add_node", [("type", "value_math".into())]);
    let math = Value::Text(bench.0.now().nodes[0].clone());
    assert_eq!(
        node(&feed("principled.roughness", math.clone()), "principled.roughness").as_deref(),
        math.text()
    );
    assert_eq!(node(&feed("surface", math.clone()), "surface"), None, "it is no shader");
    assert_eq!(node(&feed("made_of.density", math.clone()), "made_of.density"), None);

    bench.run("use_material_nodes", [("material", id.clone())]);
    let shader = node(&bench.material("a").1, "surface").unwrap();
    assert_eq!(setting(&shader, "metallic"), Some(1.0.into()), "its numbers go along");
    let wires: Vec<_> = bench.0.now().scene.wires_in(&shader).map(|w| w.into.clone()).collect();
    assert_eq!(wires, ["roughness".into()], "and what a node gave");
    assert_eq!(nodes(), 5);

    // a copy looks the same, and a change to its nodes shows nowhere else
    bench.run("copy_material", [("objects", names(&["b"]))]);
    let copied = node(&bench.material("b").1, "surface").unwrap();
    assert!(copied != shader && nodes() == 7);
    assert_eq!(setting(&copied, "metallic"), Some(1.0.into()));

    // two objects pasted over and over bring nothing that is there already
    let piece = {
        let now = bench.0.now();
        now.scene.piece(&["a".into()], &[], &[]).write()
    };
    for _ in 0..2 {
        bench.run("paste", [("piece", piece.as_str().into())]);
    }
    assert_eq!((bench.many(), nodes()), (2, 9), "only two boxes more");

    // cleaning up leaves what a material is made with
    bench.run("select_none", []);
    bench.run("delete_unused", []);
    let now = bench.0.now();
    assert!([&shader, &copied].iter().all(|n| now.scene.nodes().get(n).is_some()));
    assert_eq!(node(&feed("surface", "".into()), "surface"), None);
}

#[test]
fn unused_ones_are_cleaned_up_and_the_same_are_found() {
    let bench = Bench::new();
    for (of, objects) in [
        ("steel", &["a", "c"][..]),
        ("oak", &["b"]),
        ("glass", &["b"]),
        ("brick", &["b"]),
    ] {
        bench.run("new_material", [("objects", names(objects)), ("stuff", of.into())]);
    }
    let oak = [
        ("material", "Oak".into()),
        ("param", "keep".into()),
        ("value", true.into()),
    ];
    bench.run("set_material_param", oak);
    bench.run("remove_unused", []);
    let now = bench.0.now();
    let mut left: Vec<String> = now
        .scene
        .materials()
        .iter()
        .map(|(_, m)| m.label().unwrap().to_string())
        .collect();
    left.sort();
    assert_eq!(
        left,
        ["Brick", "Oak", "Steel"],
        "{:?}",
        bench.0.notice().map(|n| n.text.clone())
    );
    bench.run("select", [("objects", names(&["a"]))]);
    bench.run("select_linked", [("shares", "MATERIAL".into())]);
    let mut picked = bench.0.now().picked.to_vec();
    picked.sort();
    assert_eq!(picked, ["a".into(), "c".into()] as [Name; 2]);
}

/// Whatever is done to the nodes that make a material, it is made by one that is there and gives what it takes, or it says that it isn't.
#[test]
fn a_material_follows_its_nodes() {
    let bench = Bench::new();
    bench.run("new_material", [("objects", names(&["a"])), ("stuff", "gold".into())]);
    let id = Value::Text(bench.material("a").0.unwrap());
    bench.run("use_material_nodes", [("material", id.clone())]);
    let new = |kind: &str| {
        bench.run("add_node", [("type", kind.into())]);
        bench.0.now().nodes[0].clone()
    };
    // the type of node that gives the surface, and by what name
    let surface = || {
        let m = bench.material("a").1;
        let (node, out) = m.fed("surface")?;
        let scene = &bench.0.now().scene;
        let kind = scene.kind(scene.nodes().get(node).expect("it is there")).unwrap();
        let out = kind.outputs.iter().find(|o| *o.id == *out).expect("it gives that");
        assert_eq!(&*out.carries, "shader");
        Some((Name::from(node), kind.id.to_string()))
    };
    let said = || bench.0.notice().map(|n| n.text.clone()).unwrap_or_default();
    let look = surface().unwrap().0;

    // a group with nothing but the shader in it becomes an asset, is opened, and closed again
    bench.run("group_nodes", [("nodes", names(&[&look]))]);
    bench.run("create_asset", [("name", "Look".into())]);
    let (asset, kind) = surface().unwrap();
    assert_eq!(kind, "asset.look", "{}", said());
    bench.run("edit_asset", [("node", Value::Text(asset))]);
    assert_eq!(surface().unwrap().1, "look_surface", "{}", said());
    bench.run("finish_asset_edit", []);
    let look = surface().unwrap();
    assert_eq!(look.1, "asset.look", "{}", said());

    // a mix in between: without it the look is what went into it
    let mix = new("look_mix");
    bench.run("link_nodes", [("nodes", names(&[&look.0, &mix]))]);
    let feed = || {
        let args = [
            ("material", id.clone()),
            ("param", "surface".into()),
            ("node", Value::Text(mix.clone())),
        ];
        bench.run("feed_material", args);
        assert_eq!(surface().unwrap().0, mix);
    };
    feed();
    bench.run("dissolve_nodes", [("nodes", names(&[&mix]))]);
    assert_eq!(surface(), Some(look), "{}", said());
    bench.run("undo", []);

    // another type goes on where it can, and says so where not
    let swap = |to: &str| bench.run("swap_node", [("nodes", names(&[&mix])), ("type", to.into())]);
    swap("look_lobe");
    assert_eq!(surface().unwrap(), (mix.clone(), "look_lobe".into()));
    swap("value_math");
    assert_eq!(surface(), None);
    assert!(said().contains("the look of"), "{}", said());
    bench.run("undo", []);

    bench.run("delete_nodes", [("nodes", names(&[&mix]))]);
    assert_eq!(surface(), None);
    assert!(said().contains("lost what nodes gave"), "{}", said());
}

/// Layers of paint come and go with their objects, and a layer that is deleted leaves those below it.
#[test]
fn paint_lies_on_objects() {
    let bench = Bench::new();
    let paint = |object: &str| {
        let now = bench.0.now();
        now.scene.objects().get(object).and_then(|o| o.paint().cloned())
    };
    let nodes = || bench.0.now().scene.nodes().len();
    let on = |all: &[&str]| ("objects", names(all));
    bench.run("add_paint_layer", [on(&["a", "b"])]);
    let first = paint("a").unwrap();
    assert_eq!((paint("b"), nodes()), (Some(first.clone()), 4), "both have one layer");
    bench.run("add_paint_layer", [on(&["a"]), ("layer", "filter".into())]);
    let top = paint("a").unwrap();
    let below: Vec<Name> = bench.0.now().scene.wires_in(&top).map(|w| w.from.clone()).collect();
    assert_eq!((below, paint("b")), (vec![first.clone()], Some(first.clone())));

    bench.run("duplicate", [on(&["a"])]);
    let copy = bench.0.now().active.clone().unwrap();
    let copied = paint(&copy).unwrap();
    assert!(copied != top && nodes() == 8, "a copy has paint of its own");
    bench.run("delete", [on(&[&copy])]);
    assert_eq!(nodes(), 5, "that goes with it");

    bench.run("show_paint", [on(&["b"]), ("node", (&*top).into())]);
    bench.run("make_single_user", [on(&["b"])]);
    let own = paint("b").unwrap();
    assert!(own != top && paint("a").as_ref() == Some(&top), "one alone is changed");
    bench.run("show_paint", [on(&["b"]), ("node", (&*first).into())]);
    bench.run("remove_unused", []);

    bench.run("delete_nodes", [("nodes", names(&[&top]))]);
    assert_eq!(paint("a"), Some(first.clone()));
    bench.run("remove_paint", [on(&["a"])]);
    assert_eq!((paint("a"), nodes()), (None, 4), "b still has it");
    bench.run("show_paint", [on(&["c"]), ("node", (&*first).into())]);
    assert_eq!(paint("c"), Some(first));
    bench.run("show_paint", [on(&["a"]), ("node", "n1".into())]);
    assert!(paint("a").is_none() && bench.0.notice().unwrap().text.contains("no layer of paint"));
    bench.run("remove_unused", []);
    assert_eq!(nodes(), 4);
}

/// Strokes hang on faces of the steps of an object. Those of its copy hang on the copies of the steps.
#[test]
fn strokes_of_a_copy_hang_on_the_copy() {
    let bench = Bench::new();
    bench.run("add_cube", []);
    let cube = bench.0.now().active.clone().unwrap();
    let step = bench
        .0
        .now()
        .scene
        .objects()
        .get(&cube)
        .unwrap()
        .node()
        .unwrap()
        .clone();
    bench.run("add_node", [("type", "paint_strokes".into())]);
    let layer = bench.0.now().nodes[0].clone();
    let part = |step: &str| {
        let on = r#"{"s1": [{"kind": "face", "of": [{"shape": "STEP", "face": "+z"}], "rest": [0, 0, 1], "from": 0}]}"#;
        Value::read(&on.replace("STEP", step)).unwrap()
    };
    let set = [
        ("node", (&*layer).into()),
        ("param", "on".into()),
        ("value", part(&step)),
    ];
    bench.run("set_node_param", set);
    bench.run("show_paint", [("objects", names(&[&cube])), ("node", (&*layer).into())]);
    bench.run("duplicate", [("objects", names(&[&cube]))]);
    let now = bench.0.now();
    let copy = now.scene.objects().get(now.active.as_ref().unwrap()).unwrap();
    let (new, paint) = (copy.node().unwrap(), copy.paint().unwrap());
    assert!(*new != step && *paint != layer);
    let on = |layer: &Name| now.scene.nodes().get(layer).unwrap().setting("on").cloned();
    assert_eq!((on(&layer), on(paint)), (Some(part(&step)), Some(part(new))));
}

/// Two objects wear one layer with a stroke for each. However they are copied or parted, each has its stroke on a step of its own.
#[test]
fn strokes_stay_with_their_object() {
    let on = |step: &str| {
        let face = r#"[{"kind": "face", "of": [{"shape": "STEP", "face": "+z"}], "rest": [0, 0, 1], "from": 0}]"#;
        Value::read(&face.replace("STEP", step)).unwrap()
    };
    let wear = |bench: &Bench, objects: &[&str]| {
        bench.run("add_node", [("type", "paint_strokes".into())]);
        let layer = bench.0.now().nodes[0].clone();
        let all = Value::Map([("s1".into(), on("n1")), ("s2".into(), on("n2"))].into_iter().collect());
        bench.run(
            "set_node_param",
            [("node", (&*layer).into()), ("param", "on".into()), ("value", all)],
        );
        bench.run("show_paint", [("objects", names(objects)), ("node", (&*layer).into())]);
    };
    let begin = || {
        let bench = Bench::new();
        wear(&bench, &["a", "b"]);
        bench
    };
    // of each object: which strokes hang on its own steps, and whether nobody else wears its paint
    let told = |bench: &Bench, skip: &[&str]| -> Vec<(Vec<bool>, bool)> {
        let scene = &bench.0.now().scene;
        let all = scene.objects().iter().filter(|(id, _)| !skip.contains(&&***id));
        let all = all.filter_map(|(_, o)| Some((o.node()?, o.paint()?)));
        let one = |(node, paint): (&Name, &Name)| {
            let steps = scene.steps(node, usize::MAX);
            let makers = scene.nodes().get(paint).unwrap().makers("on");
            let own = makers.iter().map(|m| steps.contains(m)).collect();
            (own, scene.painted_by(paint).count() == 1)
        };
        let mut told: Vec<_> = all.map(one).collect();
        told.sort();
        told
    };
    let both = names(&["a", "b"]);
    let (first, second) = (vec![true, false], vec![false, true]);

    let bench = begin();
    bench.run("duplicate", [("objects", both.clone())]);
    let pair = [(second.clone(), false), (first.clone(), false)];
    assert_eq!(told(&bench, &["a", "b"]), pair, "copied together");

    let bench = begin();
    bench.run("duplicate_linked", [("objects", names(&["a"]))]);
    let copy = bench.0.now().active.clone().unwrap();
    wear(&bench, &[&copy]);
    bench.run("make_single_user", [("objects", names(&[&copy]))]);
    assert_eq!(told(&bench, &["a", "b"]), [(first.clone(), true)], "made single");
    assert_eq!(told(&bench, &[&copy]), pair);

    let bench = begin();
    bench.run("join", [("objects", both)]);
    assert_eq!(told(&bench, &[]), [(vec![true, true], true)], "joined");
    bench.run("separate_joined", [("objects", names(&["b"]))]);
    let each = [(second, true), (first.clone(), true)];
    assert_eq!(told(&bench, &[]), each, "parted again");

    let bench = begin();
    let boxes = Value::read("[[[[0, 0, 1, 2, 2, 2, 0, 0, 0]]]]").unwrap();
    bench.run("separate_boxes", [("objects", names(&["a"])), ("pieces", boxes)]);
    assert_eq!(told(&bench, &["b"]), [(first.clone(), true), (first, true)], "a piece");
}

/// A stroke goes into the topmost layer while that is of strokes and can be seen, else into a new one over it; into a picked one wherever that is.
#[test]
fn a_stroke_finds_its_layer() {
    let bench = Bench::new();
    let paint = || {
        let point = Point {
            at: [0.0, 0.0, 0.5],
            out: [0.0, 0.0, 1.0],
            radius: 0.1,
            apart: 0.02,
            pressure: 1.0,
            tilt: [0.0; 2],
            turn: 0.0,
            time: 0.0,
        };
        let stroke = Stroke {
            points: vec![point],
            ..Stroke::new(Brush::default())
        };
        let text = Value::Map(stroke.write()).write_short();
        bench.run(
            "paint_stroke",
            [("object", "a".into()), ("stroke", text.as_str().into())],
        );
        let now = bench.0.now();
        now.scene.objects().get("a").unwrap().paint().unwrap().clone()
    };
    let many = |layer: &str| {
        let now = bench.0.now();
        let strokes = now.scene.nodes().get(layer).unwrap().setting("strokes").cloned();
        strokes
            .as_ref()
            .and_then(Value::map)
            .map_or(0, |all| all.iter().count())
    };
    let set = |node: &str, param: &str, value: Value| {
        bench.run(
            "set_node_param",
            [("node", node.into()), ("param", param.into()), ("value", value)],
        );
    };
    let first = paint();
    assert_eq!((paint(), many(&first)), (first.clone(), 2));
    set(&first, "opacity", 0.0.into());
    let second = paint();
    assert_ne!(second, first);
    assert_eq!((many(&first), many(&second)), (2, 1));
    // picked, it is meant, once it shows again
    set(&first, "opacity", 0.5.into());
    bench.run("select_nodes", [("nodes", names(&[&first]))]);
    assert_eq!((paint(), many(&first), many(&second)), (second, 3, 1));
}

/// Layers are moved among each other, into a folder and out of it, copied with their masks, and deleted without the others.
#[test]
fn layers_are_moved_and_copied() {
    let bench = Bench::new();
    let on = |object: &str| ("objects", names(&[object]));
    let picked = || bench.0.now().nodes.last().cloned().unwrap();
    // from above, and what goes into one in brackets
    let told = |object: &str| -> String {
        fn row(scene: &orrastra_scene::Scene, mut at: Option<Name>) -> String {
            let mut all = vec![];
            while let Some(id) = at {
                let into = |input: &str| scene.wires_in(&id).find(|w| *w.into == *input).map(|w| w.from.clone());
                let is_mask = scene.nodes().get(&id).unwrap().kind.starts_with("mask");
                let held = ["inside", if is_mask { "" } else { "mask" }].map(|i| row(scene, into(i)));
                let held = held.into_iter().filter(|h| !h.is_empty()).map(|h| format!("({h})"));
                all.push(scene.title(&id) + &held.collect::<String>());
                at = into(if is_mask { "mask" } else { "layers" });
            }
            all.join(" ")
        }
        let now = bench.0.now();
        row(&now.scene, now.scene.objects().get(object).unwrap().paint().cloned())
    };
    let mut ids = vec![];
    for (layer, name) in [("fill", "A"), ("fill", "B"), ("folder", "F"), ("fill", "C")] {
        bench.run("add_paint_layer", [on("a"), ("layer", layer.into())]);
        bench.run("rename_nodes", [("label", name.into())]);
        ids.push(picked());
    }
    let [a, b, f, c] = [0, 1, 2, 3].map(|i| &*ids[i]);
    let go = |nodes: &[&str], place: &str, at: &str| {
        bench.run(
            "move_layers",
            [("nodes", names(nodes)), ("where", place.into()), ("at", at.into())],
        );
    };
    assert_eq!(told("a"), "C F B A");
    go(&[a], "over", c);
    assert_eq!(told("a"), "A C F B");
    go(&[b, c], "inside", f);
    assert_eq!(told("a"), "A F(C B)");
    go(&[a], "under", b);
    assert_eq!(told("a"), "F(C B A)");
    go(&[f], "under", b);
    assert_eq!(told("a"), "F(C B A)");
    assert!(bench.0.notice().unwrap().text.contains("can't go into itself"));
    go(&[c], "over", f);
    assert_eq!(told("a"), "C F(B A)");

    for (mask, name) in [("dust", "D"), ("edge wear", "E")] {
        bench.run("add_mask", [("nodes", names(&[b])), ("mask", mask.into())]);
        bench.run("rename_nodes", [("label", name.into())]);
    }
    assert_eq!(told("a"), "C F(B(E D) A)");
    // as wide as it suits a cube of 1 m, where nobody sees the 1 cm it has by itself
    let worn = bench.0.now().scene.nodes().get(&picked()).unwrap().clone();
    assert_eq!(worn.setting("width"), Some(&0.08.into()));
    go(&[&picked()], "inside", c);
    assert_eq!(told("a"), "C(E) F(B(D) A)");
    // a new one goes right over what is picked, also when that is a mask on it
    bench.run("select_nodes", [("nodes", names(&[b]))]);
    bench.run("add_paint_layer", [on("a")]);
    bench.run("rename_nodes", [("label", "N".into())]);
    assert_eq!(told("a"), "C(E) F(N B(D) A)");

    bench.run("duplicate_layers", [("nodes", names(&[b, f]))]);
    assert_eq!(
        told("a"),
        "C(E) F(N B(D) A) F(N B(D) A)",
        "what is inside goes along once"
    );
    bench.run("delete_layers", []);
    assert_eq!(told("a"), "C(E) F(N B(D) A)");
    bench.run("add_paint_layer", [on("b")]);
    bench.run(
        "copy_layers",
        [("nodes", names(&[c, b])), ("objects", names(&["a", "b", "c"]))],
    );
    assert_eq!([told("b"), told("c")], ["C(E) B(D) Fill Layer", "C(E) B(D)"]);
    let many = bench.0.now().scene.nodes().len();
    bench.run("delete_layers", [("nodes", names(&[c, f]))]);
    assert_eq!(
        (told("a"), bench.0.now().scene.nodes().len()),
        (String::new(), many - 7)
    );
}

/// Two objects share a layer, and each has one of its own over it. A layer that is moved on one never leaves the other bare, and both ways
/// to the same order end the same.
#[test]
fn a_shared_layer_is_moved_and_stays() {
    for (own, first) in [(false, true), (false, false), (true, true), (true, false)] {
        let bench = Bench::new();
        let add = |on: &[&str], name: &str| {
            bench.run("select_nodes", [("nodes", names(&[]))]);
            bench.run("add_paint_layer", [("objects", names(on))]);
            bench.run("rename_nodes", [("label", name.into())]);
            bench.0.now().nodes.last().cloned().unwrap()
        };
        let ground = add(&["a", "b"], "Ground");
        let rust = add(&["a"], "Rust");
        if own {
            add(&["b"], "Dust");
        }
        bench.run("select", [("objects", names(&["a"]))]);
        let (moved, place, at) = if first {
            (&ground, "over", &rust)
        } else {
            (&rust, "under", &ground)
        };
        bench.run(
            "move_layers",
            [
                ("nodes", names(&[moved])),
                ("where", place.into()),
                ("at", Value::Text(at.clone())),
            ],
        );
        let scene = bench.0.now().scene.clone();
        let told = ["a", "b"].map(|object| {
            let top = scene.objects().get(object).unwrap().paint().unwrap();
            let all = scene.steps(top, usize::MAX);
            all.iter().map(|id| scene.title(id)).collect::<Vec<_>>().join(" ")
        });
        let b = if own { "Dust Ground Rust" } else { "Ground Rust" };
        assert_eq!(told, ["Ground Rust", b], "{place}");
        let said = bench.0.notice().unwrap().text.to_string();
        assert!(said.contains("Ground is shared, so this changes"), "{said}");
    }

    // what is set on a shared layer goes to both, and nothing says that they have none
    let bench = Bench::new();
    bench.run("add_paint_layer", [("objects", names(&["a", "b"]))]);
    let ground = bench.0.now().nodes.last().cloned().unwrap();
    bench.run(
        "set_node_param",
        [
            ("node", Value::Text(ground)),
            ("param", "opacity".into()),
            ("value", 0.5.into()),
            ("objects", names(&["a", "b"])),
        ],
    );
    let said = bench.0.notice().map_or(String::new(), |n| n.text.to_string());
    assert!(!said.contains("step"), "{said}");

    // with a shared one between, the other object can't keep it
    let bench = Bench::new();
    let add = |on: &[&str]| {
        bench.run("select_nodes", [("nodes", names(&[]))]);
        bench.run("add_paint_layer", [("objects", names(on))]);
        bench.0.now().nodes.last().cloned().unwrap()
    };
    let ground = add(&["a", "b"]);
    add(&["a", "b"]);
    let top = add(&["a"]);
    bench.run(
        "move_layers",
        [
            ("nodes", names(&[&ground])),
            ("where", "over".into()),
            ("at", Value::Text(top)),
        ],
    );
    let said = bench.0.notice().unwrap().text.to_string();
    assert!(said.contains("was shared and is gone from"), "{said}");
}

/// Layers that go into an asset stay on the objects that wear them: with the shape of one in it, alone, opened again and put back.
#[test]
fn an_asset_gives_paint() {
    for with_shape in [false, true] {
        let bench = Bench::new();
        let on = |all: &[&str]| ("objects", names(all));
        bench.run("add_paint_layer", [on(&["a", "b"])]);
        bench.run("add_paint_layer", [on(&["a", "b"])]);
        let object = |id: &str| bench.0.now().scene.objects().get(id).unwrap().clone();
        let worn = || ["a", "b"].map(|id| object(id).paint().cloned().unwrap());
        let (top, shape) = (worn()[0].clone(), object("a").node().cloned().unwrap());
        let below = bench.0.now().scene.wires_in(&top).next().unwrap().from.clone();
        let inside: Vec<&str> = if with_shape {
            vec![&top, &shape]
        } else {
            vec![&below, &top]
        };
        bench.run("group_nodes", [("nodes", names(&inside))]);
        bench.run("create_asset", [("name", "Rust".into())]);
        let asset = bench.0.now().nodes[0].clone();
        let is_asset = || {
            assert_eq!(worn(), [&asset, &asset].map(Clone::clone), "{with_shape}");
            assert_eq!(object("a").node() == Some(&asset), with_shape);
        };
        is_asset();
        bench.run("edit_asset", []);
        let [opened, other] = worn();
        let scene = bench.0.now().scene.clone();
        assert_eq!(&*scene.nodes().get(&opened).unwrap().kind, "paint_fill");
        assert!(opened == other && scene.wires_in(&opened).count() == 1);
        bench.run("finish_asset_edit", []);
        is_asset();
        bench.run("remove_paint", [on(&["a"])]);
        bench.run("show_paint", [on(&["a"]), ("node", (&*asset).into())]);
        is_asset();
    }
}

/// Lengths go by the object's size, as far as each setting goes.
#[test]
fn masks_come_on_objects_of_any_size() {
    let bench = Bench::new();
    bench.run("add_paint_layer", [("objects", names(&["a"]))]);
    let layer = bench
        .0
        .now()
        .scene
        .objects()
        .get("a")
        .unwrap()
        .paint()
        .cloned()
        .unwrap();
    for size in [0.0005, 2000.0] {
        let box_size = [
            ("node", "n1".into()),
            ("param", "size".into()),
            ("value", [size; 3].into()),
        ];
        bench.run("set_node_param", box_size);
        for mask in [
            "cavity",
            "cavity grime",
            "curvature",
            "dirt",
            "drips",
            "dust",
            "edge wear",
            "noise",
            "region",
        ] {
            let many = bench.0.now().scene.nodes().len();
            bench.run("add_mask", [("nodes", names(&[&layer])), ("mask", mask.into())]);
            let why = bench.0.notice().map(|n| n.text.clone());
            assert_eq!(
                bench.0.now().scene.nodes().len(),
                many + 1,
                "{mask} at {size} m: {why:?}"
            );
        }
    }
}

/// A normal or roughness map read as colors looks wrong in a way nobody finds.
#[test]
fn a_picture_named_like_a_normal_map_holds_numbers() {
    let bench = Bench::new();
    bench.run("add_node", [("type", "value_image".into())]);
    let node = bench.0.now().nodes.last().unwrap().clone();
    let holds = || {
        let node = bench.0.now().scene.nodes().get(&node).unwrap().clone();
        node.setting("holds").map(|v| v.text().unwrap().to_string())
    };
    let pick = |file: &str| {
        let to: [(&str, Value); 3] = [
            ("node", (&*node).into()),
            ("param", "image".into()),
            ("value", file.into()),
        ];
        bench.run("set_node_param", to);
    };
    pick("/maps/normal days/brick_wall.png");
    assert_ne!(holds().as_deref(), Some("data"));
    pick("/maps/BrickWall_2K_NormalGL.png");
    assert_eq!(holds().as_deref(), Some("data"));
    assert!(bench.0.notice().unwrap().text.contains("normal"));
    pick("/maps/BrickWall_2K_Color.png");
    assert_eq!(holds().as_deref(), Some("colour"));
}

/// What comes into a node, by the kinds of nodes it goes through.
fn comes(scene: &Scene, surface: &str) -> Vec<String> {
    let mut comes: Vec<String> = vec![];
    for wire in scene.wires_in(surface) {
        let (mut said, mut at) = (format!("{}:", wire.into), wire.clone());
        loop {
            said += &format!(" {}.{}", scene.nodes().get(&at.from).unwrap().kind, at.out);
            let next = scene.wires_in(&at.from).next().cloned();
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
        comes.push(said);
    }
    comes.sort();
    comes
}

/// Two of one file share its materials, and one that is gone comes back when it is asked for.
#[test]
fn a_model_brings_its_materials() {
    let bench = Bench::new();
    let before = bench.many();
    let file = r#"{"Hull": {"look": {"base_color": [1, 0.5, 0.5], "alpha": 0.5}, "see_through": true, "cut": 0.3,
            "pictures": {"color": {"image": "/m/ship.glb", "inside": "Rust", "outside": "mirror"},
                "rough": {"image": "/m/ship.glb", "inside": "Worn", "roughness": 0.5, "metallic": 1},
                "normal": {"image": "/m/up.png", "strength": 2}}},
        "Lamp": {"look": {"emission_color": [0, 1, 0], "emission_strength": 5}}}"#;
    let materials = || Value::read(file).unwrap();
    let add = || {
        bench.run(
            "add_model",
            [("path", "/m/ship.glb".into()), ("materials", materials())],
        );
        let now = bench.0.now();
        let scene = &now.scene;
        let (node, _, slots) = scene
            .material_slots(scene.objects().get(&now.picked[0]).unwrap())
            .remove(0);
        (node, slots)
    };
    let (node, slots) = add();
    assert_eq!(bench.many(), before + 2);
    let now = bench.0.now();
    let scene = &now.scene;
    let of = |name: &str| scene.materials().get(slots.text(name).unwrap()).unwrap();
    let lamp = |path: &str| of("Lamp").setting(path).unwrap().number();
    assert_eq!(lamp("principled.emission_strength"), Some(5.0));
    assert_eq!(of("Lamp").feeds().count(), 0);

    // what comes into the surface, by the kinds of nodes it goes through
    let (surface, _) = of("Hull").fed("surface").unwrap();
    assert_eq!(
        comes(scene, surface),
        [
            "colour: value_mix.value value_image.colour",
            "metallic: value_separate.z value_image.colour",
            "normal: look_normal_map.normal value_image.colour",
            "opacity: value_math.value value_math.value value_image.alpha",
            "roughness: value_math.value value_separate.y value_image.colour",
        ]
    );
    let pictures = scene.nodes().iter().filter(|(_, n)| *n.kind == *"value_image");
    let mut pictures: Vec<_> = pictures
        .map(|(_, n)| ["inside", "holds", "outside"].map(|s| n.setting(s).unwrap().text().unwrap().to_owned()))
        .collect();
    pictures.sort();
    let all = [
        ["", "data", "repeat"],
        ["Rust", "colour", "mirror"],
        ["Worn", "data", "repeat"],
    ];
    assert_eq!(pictures, all);

    assert_eq!(add().1, slots);
    assert_eq!(bench.many(), before + 2);
    bench.run(
        "remove_material",
        [(
            "material",
            slots.text("Lamp").map(|id| Value::Text(id.clone())).unwrap(),
        )],
    );
    bench.run(
        "add_materials",
        [("node", Value::Text(node)), ("materials", materials())],
    );
    assert_eq!(bench.many(), before + 2);
}

/// Most programs write a picture for each number, and some write how smooth it is.
#[test]
fn a_model_brings_a_picture_for_each_number() {
    let bench = Bench::new();
    let materials = r#"{"Hull": {"look": {}, "see_through": true, "pictures": {
        "color": {"image": "/m/c.png"}, "opacity": {"image": "/m/o.png", "channel": "x", "by": 1},
        "roughness": {"image": "/m/g.png", "channel": "x", "by": 1, "upside_down": 1},
        "metallic": {"image": "/m/c.png", "channel": "alpha", "by": 0.5}, "height": {"image": "/m/h.png"}}}}"#;
    let materials = Value::read(materials).unwrap();
    bench.run("add_model", [("path", "/m/ship.fbx".into()), ("materials", materials)]);
    let now = bench.0.now();
    let object = now.scene.objects().get(&now.picked[0]).unwrap();
    let (_, _, slots) = now.scene.material_slots(object).remove(0);
    let hull = now.scene.materials().get(slots.text("Hull").unwrap()).unwrap();
    assert_eq!(
        comes(&now.scene, hull.fed("surface").unwrap().0),
        [
            "colour: value_image.colour",
            "metallic: value_math.value value_image.alpha",
            "normal: look_bump.normal value_image.colour",
            "opacity: value_separate.x value_image.colour",
            "roughness: value_math.value value_separate.x value_image.colour",
        ]
    );
}

/// A file's materials without its model: one goes on what is picked, and what can't be shown of it is kept and told.
#[test]
fn a_material_comes_without_its_model() {
    let bench = Bench::new();
    bench.run("add_model", [("path", "/m/ship.fbx".into())]);
    let object = bench.0.now().picked[0].clone();
    let materials = r#"{"Silk": {"look": {"sheen_weight": 1, "anisotropic": 0.5, "anisotropic_rotation": 0.25}, "lost": ["EXT_moss"], "kept": {"extensions": {"EXT_moss": {"deep": 2}}},
        "pictures": {"sheen_tint": {"image": "/m/s.png", "move": [0.5, 0, 0], "turn": [0, 0, 90], "scale": [2, 2, 1]},
            "brushed": {"image": "/m/b.png", "by": 0.5, "plus": 0.25},
            "coat": {"image": "/m/c.png", "channel": "x", "by": 1}, "film_thickness": {"image": "/m/c.png", "channel": "y", "by": 400, "plus": 100}}}}"#;
    let materials = Value::read(materials).unwrap();
    bench.run(
        "add_file_materials",
        [("path", "/m/silk.glb".into()), ("materials", materials)],
    );
    let (_, silk) = bench.material(&object);
    assert_eq!(silk.label().map(|l| &**l), Some("Silk"));
    assert_eq!(silk.not_shown().collect::<Vec<_>>(), ["EXT_moss"]);
    let kept = silk.all().map("from_file").and_then(|of| of.map("kept")).unwrap();
    assert_eq!(
        Value::Map(kept.clone()),
        Value::read(r#"{"extensions": {"EXT_moss": {"deep": 2}}}"#).unwrap()
    );
    let said = bench.0.notice().unwrap().text.clone();
    assert!(said.contains("silk.glb") && said.contains("EXT_moss"), "{said}");

    let now = bench.0.now();
    let (surface, _) = silk.fed("surface").unwrap();
    let turned = now
        .scene
        .nodes()
        .get(surface)
        .unwrap()
        .setting("anisotropy_rotation")
        .cloned();
    assert_eq!(turned, Some(0.25.into()));
    assert_eq!(
        comes(&now.scene, surface),
        [
            "anisotropy: value_math.value value_separate.z value_image.colour",
            "anisotropy_rotation: value_math.value value_math.value value_math.value value_math.value value_separate.y value_image.colour",
            "coat: value_separate.x value_image.colour",
            "film_thickness: value_math.value value_math.value value_separate.y value_image.colour",
            "sheen_tint: value_image.colour value_mapping.value look_place.uv",
            "tangent: look_face.tangent",
        ]
    );
}

/// From the file on the disk to the material, in the words of the Principled BSDF.
#[test]
fn a_file_of_materials_alone_is_read() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("two.gltf");
    let text = r#"{"asset": {"version": "2.0"}, "materials": [
        {"name": "Brass", "pbrMetallicRoughness": {"roughnessFactor": 0.1}, "extensions": {"KHR_materials_anisotropy": {"anisotropyStrength": 0.25}}},
        {"name": "Sign", "pbrMetallicRoughness": {"baseColorFactor": [0, 1, 0, 1]}, "extensions": {"KHR_materials_unlit": {}},
            "emissiveFactor": [1, 0, 0], "emissiveTexture": {"index": 0}}],
        "textures": [{"source": 0}], "images": [{"uri": "glow.png"}]}"#;
    std::fs::write(&file, text).unwrap();
    let many = bench.many();
    bench.run("import_materials_of", [("path", file.to_str().unwrap().into())]);
    bench.until(|now| now.scene.materials().iter().count() == many + 2);
    let now = bench.0.now();
    let of = |name: &str| now.scene.material_said(name).unwrap().1.clone();
    let number = |of: &Material, id: &str| of.setting(id).and_then(Value::number).unwrap();
    // as rough across the grain as the file says, and along it as much as glTF makes of that strength
    let brass = of("Brass");
    let (rough, much) = (
        number(&brass, "principled.roughness"),
        number(&brass, "principled.anisotropic"),
    );
    let longer = (1.0 - 0.9 * much).sqrt();
    let (along, across) = (rough * rough / longer, rough * rough * longer);
    assert!(
        (across - 0.01).abs() < 1e-6 && (along - 0.071875).abs() < 1e-6,
        "{along} {across}"
    );
    let sign = of("Sign");
    assert_eq!(
        sign.setting("principled.emission_color").unwrap(),
        &[0.0, 1.0, 0.0].into()
    );
    assert_eq!(number(&sign, "principled.emission_strength"), 1.0);
    assert!(
        sign.fed("surface").is_none(),
        "the picture of its glow is for who doesn't know that it needs no light"
    );
    assert_eq!(sign.setting("principled.base_color").unwrap(), &[0.0; 3].into());
}

/// Files hold numbers that a setting doesn't take. That must never keep the model out.
#[test]
fn a_model_with_odd_numbers_comes_in() {
    let bench = Bench::new();
    let materials = r#"{"Odd": {"look": {"base_color": [1.2, -0.001, 1.0], "roughness": 1.01, "metallic": -1, "ior": 1e300,
            "emission_color": [3, 0, 0], "emission_strength": 1e300, "alpha": 2}, "see_through": true, "cut": 1e300,
        "pictures": {"color": {"image": "/m/a.png"}, "normal": {"image": "/m/b.png", "strength": -5000},
            "rough": {"image": "/m/c.png", "roughness": 1e300, "metallic": -1e300}}}}"#;
    let materials = Value::read(materials).unwrap();
    bench.run("add_model", [("path", "/m/odd.glb".into()), ("materials", materials)]);
    let now = bench.0.now();
    let (_, _, slots) = now
        .scene
        .material_slots(now.scene.objects().get(&now.picked[0]).unwrap())
        .remove(0);
    let odd = now.scene.materials().get(slots.text("Odd").unwrap()).unwrap();
    assert_eq!(odd.setting("principled.base_color").unwrap(), &[1.0, 0.0, 1.0].into());
    assert_eq!(odd.setting("principled.roughness").unwrap().number(), Some(1.0));
    // bumps the other way round are not flat
    let of = |kind: &str| now.scene.nodes().iter().find(|(_, n)| *n.kind == *kind).unwrap();
    assert_eq!(
        of("look_normal_map").1.setting("strength").unwrap().number(),
        Some(1000.0)
    );
    let (turns, _) = of("value_vector_math");
    assert!(
        now.scene
            .wires_in(of("look_normal_map").0)
            .any(|wire| wire.from == *turns)
    );
}

/// Posts copied together with their cable hold the copy of it, and a post that is deleted leaves the end where it stood.
#[test]
fn a_cable_goes_along_with_copies_and_outlives_its_post() {
    let bench = Bench::new();
    bench.run("move", [("objects", names(&["b"])), ("by", [3.0, 0.0, 4.0].into())]);
    bench.run("select", [("objects", names(&["a", "b"]))]);
    bench.run("hang_cable", [("kind", "cable".into())]);
    let active = || bench.0.now().active.clone().unwrap();
    let of = |object: &Name, setting: &str| {
        let now = bench.0.now();
        let node = now.scene.objects().get(object).unwrap().node().unwrap().clone();
        now.scene.nodes().get(&node).unwrap().setting(setting).unwrap().clone()
    };
    let cable = active();
    bench.run("duplicate", [("objects", names(&["a", "b", &cable]))]);
    let now = bench.0.now();
    let is_new = |id: &&Name| !["a", "b", "c", "e", &*cable].contains(&&***id);
    let copies: Vec<Name> = now
        .scene
        .objects()
        .iter()
        .map(|(id, _)| id)
        .filter(is_new)
        .cloned()
        .collect();
    let copy = copies
        .iter()
        .find(|id| {
            let node = now.scene.objects().get(id).unwrap().node().unwrap();
            *now.scene.nodes().get(node).unwrap().kind == *"hanging_cable"
        })
        .unwrap();
    for setting in ["start_on", "end_on", "from"] {
        let named = Name::from(of(copy, setting).text().unwrap());
        assert!(copies.contains(&named), "{setting}: {named}");
    }
    bench.run("move", [("objects", names(&["b"])), ("by", [0.0, 2.0, 0.0].into())]);
    bench.run("delete", [("objects", names(&["b"]))]);
    assert_eq!(of(&cable, "end"), [3.0, 2.0, 4.0].into());
    assert_eq!(of(&cable, "start_on").text().map(ToString::to_string), Some("a".into()));
}
