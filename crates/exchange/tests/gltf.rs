// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files made here, read back.

use std::path::{Path, PathBuf};

use orrastra_exchange::{Channel, Form, Gives, Lies, Model, Outside, Piece, SeeThrough, picture};
use serde_json::{Value, json};

/// A file in the making: what each list of numbers says of itself is kept in `json`.
struct Made {
    json: Value,
    bytes: Vec<u8>,
}

impl Made {
    fn new(json: Value) -> Made {
        let mut json = json;
        json["asset"] = json!({"version": "2.0"});
        json["bufferViews"] = json!([]);
        json["accessors"] = json!([]);
        Made { json, bytes: vec![] }
    }

    fn list(&mut self, kind: u64, of: &str, count: usize, bytes: &[u8]) -> usize {
        let at = self.bytes.len();
        self.bytes.extend(bytes);
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let views = self.json["bufferViews"].as_array_mut().unwrap();
        views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": bytes.len()}));
        let view = views.len() - 1;
        let accessors = self.json["accessors"].as_array_mut().unwrap();
        accessors.push(json!({"bufferView": view, "componentType": kind, "type": of, "count": count}));
        accessors.len() - 1
    }

    fn floats<const N: usize>(&mut self, all: &[[f32; N]]) -> usize {
        let of = ["SCALAR", "VEC2", "VEC3", "VEC4"][N - 1];
        let bytes: Vec<u8> = all.as_flattened().iter().flat_map(|x| x.to_le_bytes()).collect();
        self.list(5126, of, all.len(), &bytes)
    }

    fn corners(&mut self, all: &[u16]) -> usize {
        let bytes: Vec<u8> = all.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.list(5123, "SCALAR", all.len(), &bytes)
    }

    fn glb(&self, name: &str, folder: &Path) -> PathBuf {
        let mut json = self.json.clone();
        json["buffers"] = json!([{"byteLength": self.bytes.len()}]);
        let mut text = json.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let whole = 12 + 8 + text.len() + 8 + self.bytes.len();
        let mut file = b"glTF\x02\0\0\0".to_vec();
        file.extend((whole as u32).to_le_bytes());
        for (kind, data) in [(b"JSON", &text), (b"BIN\0", &self.bytes)] {
            file.extend((data.len() as u32).to_le_bytes());
            file.extend(kind);
            file.extend(data);
        }
        let path = folder.join(name);
        std::fs::write(&path, file).unwrap();
        path
    }

    /// As text, with its numbers in `uri`.
    fn text(&self, uri: &str, folder: &Path) -> PathBuf {
        let mut json = self.json.clone();
        json["buffers"] = json!([{"byteLength": self.bytes.len(), "uri": uri}]);
        let path = folder.join("model.gltf");
        std::fs::write(&path, json.to_string()).unwrap();
        path
    }
}

const TRIANGLE: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]];

/// One triangle that looks at whoever stands in front of it.
fn triangle() -> Made {
    let mut made = Made::new(json!({
        "nodes": [{"mesh": 0, "name": "Sail"}], "scenes": [{"nodes": [0]}], "scene": 0,
    }));
    let points = made.floats(&TRIANGLE);
    let corners = made.corners(&[0, 1, 2]);
    made.json["meshes"] = json!([{"primitives": [{"attributes": {"POSITION": points}, "indices": corners}]}]);
    made
}

fn pieces(model: &Model, frame: f64) -> Vec<Piece> {
    let mut all = vec![];
    let chosen = model.chosen("");
    model
        .read(frame, &chosen, |piece| {
            all.push(piece);
            Ok(())
        })
        .unwrap();
    all
}

fn near(a: &[[f32; 3]], b: &[[f32; 3]]) {
    let far = a
        .iter()
        .flatten()
        .zip(b.iter().flatten())
        .any(|(a, b)| (a - b).abs() > 1e-5);
    assert!(a.len() == b.len() && !far, "{a:?} is not {b:?}");
}

/// What a person reads when it can't be opened or read.
fn says(path: &Path) -> String {
    let read = Model::open(path, 24.0).and_then(|model| model.read(0.0, &model.chosen(""), |_| Ok(())));
    format!("{:#}", read.expect_err("it should not be readable"))
}

#[test]
fn a_model_stands_upright_in_meters_wherever_its_numbers_are() {
    let folder = tempfile::tempdir().unwrap();
    let made = triangle();
    std::fs::write(folder.path().join("its numbers.bin"), &made.bytes).unwrap();
    let inside = {
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(&made.bytes);
        format!("data:application/octet-stream;base64,{data}")
    };
    for path in [
        made.glb("a.glb", folder.path()),
        made.text("its%20numbers.bin", folder.path()),
        made.text(&inside, folder.path()),
    ] {
        let model = Model::open(&path, 24.0).unwrap();
        assert_eq!(&*model.things[0].name, "Sail");
        let all = pieces(&model, 0.0);
        // up is Y there and Z here
        near(&all[0].points, &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
        assert_eq!(all[0].corners, [0, 1, 2]);
    }
}

#[test]
fn a_mirrored_part_is_not_inside_out() {
    let folder = tempfile::tempdir().unwrap();
    let mut made = triangle();
    let normals = made.floats(&[[0.6, 0.0, 0.8]; 3]);
    made.json["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(normals);
    made.json["nodes"] = json!([
        {"children": [1], "translation": [0, 0, 5]},
        {"mesh": 0, "scale": [-2, 1, 1]},
    ]);
    let model = Model::open(&made.glb("a.glb", folder.path()), 24.0).unwrap();
    let piece = &pieces(&model, 0.0)[0];
    near(&piece.points, &[[0.0, -5.0, 0.0], [-2.0, -5.0, 0.0], [0.0, -5.0, 2.0]]);
    assert_eq!(piece.corners, [2, 1, 0]);
    // it stays at a right angle to the surface, whose width is doubled
    let long = (0.3f32 * 0.3 + 0.8 * 0.8).sqrt();
    near(&piece.normals, &[[-0.3 / long, -0.8 / long, 0.0]; 3]);
}

#[test]
fn strips_fans_lines_and_dots_become_what_they_are() {
    let folder = tempfile::tempdir().unwrap();
    let mut made = triangle();
    let points = made.floats(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]);
    let part = |mode: u64| json!({"attributes": {"POSITION": points}, "mode": mode});
    made.json["meshes"] = json!([{"primitives": (0..=6).map(part).collect::<Vec<_>>()}]);
    let model = Model::open(&made.glb("a.glb", folder.path()), 24.0).unwrap();
    let all = pieces(&model, 0.0);
    let all: Vec<_> = all.iter().map(|p| (p.form, &p.corners[..], &p.many[..])).collect();
    // its surface comes first, then what lies loose
    assert_eq!(
        all,
        [
            (Form::Faces, &[0, 1, 2][..], &[][..]),
            (Form::Faces, &[0, 1, 2, 1, 3, 2], &[]),
            (Form::Faces, &[1, 2, 0, 2, 3, 0], &[]),
            (Form::Dots, &[], &[]),
            (Form::Curves, &[0, 1, 2, 3], &[2, 2]),
            (Form::Curves, &[0, 1, 2, 3, 0], &[5]),
            (Form::Curves, &[0, 1, 2, 3], &[4]),
        ]
    );
}

#[test]
fn small_numbers_and_a_moved_picture_are_read() {
    let folder = tempfile::tempdir().unwrap();
    let mut made = triangle();
    // in bytes that count from 0 to 1, each followed by two that mean nothing
    let uv = made.list(5121, "VEC2", 3, &[0, 0, 9, 9, 255, 0, 9, 9, 0, 255, 9, 9]);
    let view = made.json["accessors"][uv]["bufferView"].as_u64().unwrap() as usize;
    made.json["bufferViews"][view]["byteStride"] = json!(4);
    made.json["accessors"][uv]["normalized"] = json!(true);
    made.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(uv);
    made.json["meshes"][0]["primitives"][0]["material"] = json!(1);
    let moved = json!({"KHR_texture_transform": {"offset": [0.5, 0.25], "scale": [2, 1], "texCoord": 1}});
    made.json["materials"] = json!([
        {"name": "Paint"},
        {"name": "Paint", "pbrMetallicRoughness": {
            "baseColorFactor": [0.5, 0.25, 0, 1], "baseColorTexture": {"index": 0, "extensions": moved},
        }},
    ]);
    // the second point is another one
    let other = made.floats(&[[3.0, 0.0, 0.0]]);
    let which = made.corners(&[1]);
    let [values, indices] = [other, which].map(|a| made.json["accessors"][a]["bufferView"].clone());
    made.json["accessors"][0]["sparse"] = json!({
        "count": 1, "values": {"bufferView": values}, "indices": {"bufferView": indices, "componentType": 5123},
    });
    let model = Model::open(&made.glb("a.glb", folder.path()), 24.0).unwrap();
    let piece = &pieces(&model, 0.0)[0];
    assert_eq!(piece.points[1], [3.0, 0.0, 0.0]);
    // from below to above here, from above to below there
    assert_eq!(piece.uv, [[0.5, 0.75], [2.5, 0.75], [0.5, -0.25]]);
    let material = &model.materials[piece.materials[0].1.unwrap()];
    assert_eq!((&*material.name, material.color), ("Paint.001", [0.5, 0.25, 0.0]));
}

#[test]
fn bones_shapes_and_movement_take_the_points_along() {
    let folder = tempfile::tempdir().unwrap();
    let mut made = triangle();
    let times = made.floats(&[[0.0], [1.0]]);
    let up = made.floats(&[[0.0, 0.0, 0.0], [0.0, 4.0, 0.0]]);
    let counts = made.floats(&[[0.0], [1.0]]);
    let wider = made.floats(&[[0.0; 3], [2.0, 0.0, 0.0], [0.0; 3]]);
    let joints = made.list(5121, "VEC4", 3, &[0, 1, 0, 0].repeat(3));
    let weights = made.floats(&[[1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]]);
    made.json["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION": wider}]);
    let mut bent = made.json["meshes"][0].clone();
    bent["primitives"][0]["attributes"]["JOINTS_0"] = json!(joints);
    bent["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(weights);
    made.json["meshes"].as_array_mut().unwrap().push(bent);
    made.json["nodes"] = json!([
        {"mesh": 0, "name": "Wider"}, {"mesh": 1, "skin": 0, "name": "Bent", "translation": [9, 9, 9]},
        {"name": "still"}, {"name": "goes up"}, {"mesh": 0, "name": "Still"},
    ]);
    made.json["scenes"][0]["nodes"] = json!([0, 1, 2, 3, 4]);
    made.json["skins"] = json!([{"joints": [2, 3]}]);
    made.json["animations"] = json!([{
        "samplers": [{"input": times, "output": counts}, {"input": times, "output": up}],
        "channels": [
            {"sampler": 0, "target": {"node": 0, "path": "weights"}},
            {"sampler": 1, "target": {"node": 3, "path": "translation"}},
        ],
    }]);
    let model = Model::open(&made.glb("a.glb", folder.path()), 24.0).unwrap();
    assert_eq!(model.frames, [0.0, 24.0]);
    let moving: Vec<_> = model.things.iter().filter(|t| t.moves).map(|t| &*t.name).collect();
    assert_eq!(moving, ["Wider", "Bent", "goes up"]);
    let half = pieces(&model, 12.0);
    near(&half[0].points, &[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
    near(&half[1].points, &[[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 4.0]]);
    near(&half[2].points, &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let made = triangle();
    let good = std::fs::read(made.glb("good.glb", folder)).unwrap();
    // cut anywhere, it is never read as if it were whole, and never ends the app
    for long in 0..good.len() {
        let path = folder.join("cut.glb");
        std::fs::write(&path, &good[..long]).unwrap();
        assert!(says(&path).contains("cut short"), "{long}: {}", says(&path));
    }
    let with = |change: &dyn Fn(&mut Value)| {
        let mut made = triangle();
        change(&mut made.json);
        says(&made.glb("bad.glb", folder))
    };
    assert!(with(&|j| j["accessors"][0]["count"] = json!(u64::MAX)).contains("cut short"));
    assert!(with(&|j| j["bufferViews"][0]["byteOffset"] = json!(u64::MAX)).contains("cut short"));
    assert!(with(&|j| j["accessors"][1]["componentType"] = json!(5126)).contains("cut short"));
    assert!(with(&|j| j["accessors"][0]["count"] = json!(2)).contains("points that are not there"));
    assert!(with(&|j| j["nodes"][0]["children"] = json!([0])).contains("damaged"));
    assert!(with(&|j| j["nodes"][0]["mesh"] = json!(7)).contains("a mesh is missing"));
    assert!(with(&|j| j["asset"]["version"] = json!("1.0")).contains("only 2"));
    let packed = with(&|j| j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]));
    assert!(packed.contains("Export it again without compression"), "{packed}");

    assert!(says(&made.text("gone.bin", folder)).contains("gone.bin"));
    // a model from somewhere else doesn't get to read other files
    std::fs::write(folder.join("secret"), &made.bytes).unwrap();
    std::fs::create_dir(folder.join("model")).unwrap();
    let outside = folder.join("secret");
    for uri in [
        "../secret",
        "%2e%2e/secret",
        outside.to_str().unwrap(),
        "file:///secret",
    ] {
        let said = says(&made.text(uri, &folder.join("model")));
        assert!(said.contains("folder"), "{uri}: {said}");
    }
}

#[test]
fn a_material_comes_with_its_numbers_and_pictures() {
    let folder = tempfile::tempdir().unwrap();
    let mut made = triangle();
    let at = made.bytes.len();
    made.bytes.extend(b"rust and worn");
    let views = made.json["bufferViews"].as_array_mut().unwrap();
    views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": 4}));
    views.push(json!({"buffer": 0, "byteOffset": at + 9, "byteLength": 4}));
    made.json["images"] = json!([
        {"bufferView": 2, "name": "Hull"}, {"bufferView": 3, "name": " Hull "}, {"uri": "normal%20map.png"}, {"uri": "../out.png"},
    ]);
    made.json["samplers"] = json!([{"wrapS": 33071}]);
    made.json["textures"] = json!([{"source": 0}, {"source": 1, "sampler": 0}, {"source": 2}, {"source": 3}]);
    made.json["materials"] = json!([
        {"name": "Hull", "alphaMode": "MASK", "emissiveFactor": [2, 1, 0], "normalTexture": {"index": 2, "scale": 0.5},
            "emissiveTexture": {"index": 3}, "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 4}},
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 1}, "roughnessFactor": 0.25}},
        {"name": "Hull", "alphaMode": "BLEND", "pbrMetallicRoughness": {"baseColorFactor": [0, 0, 1, 0.5], "metallicFactor": 0},
            "extensions": {"KHR_materials_ior": {"ior": 0}}},
    ]);
    let path = made.glb("hull.glb", folder.path());
    let model = Model::open(&path, 24.0).unwrap();
    let [hull, pane] = &model.materials[..] else { panic!() };
    assert_eq!((&*hull.name, &*pane.name), ("Hull", "Hull.001"));
    assert_eq!(
        (hull.see_through, hull.glow, hull.glow_strength),
        (SeeThrough::Cut(0.5), [1.0, 0.5, 0.0], 8.0)
    );
    assert_eq!((hull.metallic, hull.roughness, hull.bump), (1.0, 0.25, 0.5));
    assert_eq!(
        (pane.see_through, pane.opacity, pane.metallic, pane.ior),
        (SeeThrough::Mixed, 0.5, 0.0, 1.5)
    );

    let inside = |shown: &Option<orrastra_exchange::Shown>| {
        let shown = shown.as_ref().unwrap();
        (
            picture(&shown.file, shown.inside.as_ref().unwrap()).unwrap(),
            shown.outside,
        )
    };
    assert_eq!(inside(&hull.color_picture), (b"rust".to_vec(), Outside::Repeat));
    assert_eq!(inside(&hull.rough_picture), (b"worn".to_vec(), Outside::Hold));
    let normal = hull.normal_picture.as_ref().unwrap();
    assert_eq!(
        (&normal.file, &normal.inside),
        (&folder.path().join("normal map.png"), &None)
    );
    assert!(hull.glow_picture.is_none(), "it lies outside the folder");
    assert_eq!(model.left_out, ["pictures outside the folder of the model"]);
    assert_eq!(picture(&path, "").unwrap(), b"rust");
    let gone = format!("{:#}", picture(&path, "Paint").unwrap_err());
    assert_eq!(
        gone,
        "No picture can be read from hull.glb: there is no picture Paint in it any more"
    );
}

/// What Khronos' extensions say, and what stays of it that nobody here can show.
#[test]
fn a_material_with_extensions_comes_whole() {
    let folder = tempfile::tempdir().unwrap();
    let mut made = triangle();
    made.json["images"] = json!([{"uri": "a.png"}, {"uri": "b.png"}]);
    made.json["textures"] = json!([{"source": 0}, {"source": 1}]);
    let lies = json!({"KHR_texture_transform": {"offset": [0.25, 0.5], "rotation": 0.5, "scale": [2, 3]}});
    made.json["materials"] = json!([
        {"name": "Cloth", "normalTexture": {"index": 0, "extensions": lies}, "extras": {"made by": "me"}, "extensions": {
            "KHR_materials_sheen": {"sheenColorFactor": [1, 0.5, 0], "sheenRoughnessFactor": 0.5,
                "sheenRoughnessTexture": {"index": 1}},
            "KHR_materials_clearcoat": {"clearcoatFactor": 0, "clearcoatTexture": {"index": 1}},
            "KHR_materials_specular": {"specularFactor": 0.5},
            "KHR_materials_anisotropy": {"anisotropyStrength": 0.5, "anisotropyRotation": -std::f64::consts::FRAC_PI_2},
            "EXT_moss": {"mossTexture": {"index": 1}, "deep": 2}}},
        {"name": "Bubble", "extensions": {
            "KHR_materials_transmission": {"transmissionFactor": 1},
            "KHR_materials_iridescence": {"iridescenceFactor": 1, "iridescenceThicknessMinimum": 100,
                "iridescenceThicknessMaximum": 500, "iridescenceThicknessTexture": {"index": 0}}}},
        {"name": "Glass", "extensions": {"KHR_materials_transmission": {"transmissionFactor": 1},
            "KHR_materials_volume": {"thicknessFactor": 0.1, "attenuationColor": [1, 0, 0], "attenuationDistance": 0.5}, "KHR_materials_dispersion": {"dispersion": 0.3}}},
        {"name": "Sign", "pbrMetallicRoughness": {"baseColorFactor": [0, 1, 0, 1]}, "extensions": {"KHR_materials_unlit": {}}},
        {"name": "Old", "extensions": {"KHR_materials_pbrSpecularGlossiness":
            {"diffuseFactor": [0, 0, 1, 1], "glossinessFactor": 0.75, "specularFactor": [0.5, 0.5, 0.5]}}},
    ]);
    let model = Model::open(&made.glb("all.glb", folder.path()), 24.0).unwrap();
    let [cloth, bubble, glass, sign, old] = &model.materials[..] else {
        panic!()
    };
    assert_eq!(
        (cloth.sheen, cloth.sheen_roughness, cloth.specular),
        ([1.0, 0.5, 0.0], 0.5, 0.5)
    );
    assert_eq!((cloth.brushed, cloth.brushed_turn), (0.5, 0.75));
    let [rough] = &cloth.pictures[..] else {
        panic!("no picture of a coat that isn't there")
    };
    assert_eq!(
        (rough.gives, rough.by, rough.shown.channel),
        (Gives::SheenRoughness, 0.5, Channel::Alpha)
    );
    assert_eq!(cloth.lost, ["EXT_moss"]);
    let kept: Value = serde_json::from_str(cloth.kept.as_ref().unwrap()).unwrap();
    assert_eq!(
        kept,
        json!({"extras": {"made by": "me"}, "extensions": {"EXT_moss": {"mossTexture": {"picture": "b.png"}, "deep": 2}}})
    );

    // the model's points lie as its bumps do, and what lies otherwise is turned from there
    let normal = cloth.normal_picture.as_ref().unwrap();
    assert_eq!(normal.lies, Lies::default());
    let look = |lies: Lies, [u, v]: [f64; 2]| {
        let ([x, y], (sin, cos)) = ([u * lies.size[0], v * lies.size[1]], lies.turn.sin_cos());
        [cos * x - sin * y + lies.away[0], sin * x + cos * y + lies.away[1]]
    };
    let (sin, cos) = 0.5f64.sin_cos();
    let is = |got: [f64; 2], down: [f64; 2]| {
        let off = (got[0] - down[0]).abs() + (got[1] - (1.0 - down[1])).abs();
        assert!(off < 1e-6, "{got:?} {down:?}");
    };
    for [u, v] in [[0.0, 0.0], [0.3, 0.8], [1.0, 0.1]] {
        // as the extension says it, counted downward
        let down = [
            cos * 2.0 * u + sin * 3.0 * v + 0.25,
            -sin * 2.0 * u + cos * 3.0 * v + 0.5,
        ];
        is(look(normal.lies_alone, [u, 1.0 - v]), down);
        assert_eq!(rough.shown.lies_alone, Lies::default());
    }

    assert!(bubble.thin && !glass.thin);
    assert_eq!((bubble.film, bubble.film_ior), (500.0, 1.3));
    let film = &bubble.pictures[0];
    assert_eq!((film.gives, film.by, film.plus), (Gives::Film, 400.0, 100.0));
    assert_eq!((glass.inside, glass.splits), (([1.0, 0.0, 0.0], 0.5), 0.3));
    assert!(glass.lost.is_empty() && glass.kept.is_none());
    assert!(sign.unlit && sign.color == [0.0, 1.0, 0.0]);
    assert_eq!((old.metallic, old.roughness, old.ior), (0.0, 0.25, 1000.0));
    assert_eq!((old.color, old.specular_color), ([0.0, 0.0, 1.0], [0.5; 3]));
}
