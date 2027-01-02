// SPDX-License-Identifier: GPL-3.0-or-later
//! Materials in scene files: nothing of one is lost, old scenes keep their looks, and copies share what is the same.

use orrastra_scene::{Material, Scene, Value, matter};

/// One with all four parts, among them what this version doesn't know.
const ALL_FOUR: &str = r#"{"label": "Cup, blue", "made_of": {"stuff": "ceramic", "density": 2410.0, "grain": [0.1, 2]},
    "look": {"model": "of_tomorrow", "of_tomorrow": {"glow": 1e-7}, "principled": {"base_color": [0.1, 0.2, 0.7], "roughness": 0.05, "later": {}},
        "openpbr": {"coat_weight": 1.0}},
    "finishes": [{"id": "f1", "label": "Glaze", "look": {"model": "principled", "principled": {"coat_weight": 1.0}}, "where": {"faces": ["top"]}}],
    "layers": [{"id": "l1", "material": "paint", "thickness": 0.00012, "coverage": 0.8, "by": "hand"}],
    "priority": 3, "keep": true, "note": "é", "wish": null}"#;

#[test]
fn a_material_comes_back_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("cup.orrastra");
    let paint =
        r#"{"label": "Paint", "made_of": {"stuff": "plastic", "density": 1300.0}, "look": {"model": "openpbr"}}"#;
    let text = format!(
        r#"{{"format": {{"name": "orrastra-scene", "version": 3}}, "graph": {{
            "nodes": {{"n": {{"type": "field_material", "params": {{"material": "glass"}}}}}}, "links": [],
            "objects": {{"cup": {{"node": "n", "material": "cup_blue", "weigh": "HOLLOW", "wall": 0.004}}}},
            "materials": {{"cup_blue": {ALL_FOUR}, "paint": {paint}}}, "default_material": "paint"}}}}"#
    );
    std::fs::write(&path, &text).unwrap();
    let mut scene = orrastra_scene::open(&path, |_| Ok(())).unwrap();
    let save = |scene: &Scene| {
        orrastra_scene::save(
            scene,
            &path,
            orrastra_scene::How {
                from: Some(&path),
                older: 1,
            },
        )
        .unwrap();
        std::fs::read_to_string(&path).unwrap()
    };
    let first = save(&scene);
    let graph = |text: &str| match Value::read(text).unwrap() {
        Value::Map(all) => all.map("graph").unwrap().clone(),
        _ => panic!(),
    };
    let (was, is) = (graph(&text), graph(&first));
    for part in ["materials", "default_material", "nodes"] {
        assert_eq!(
            is.get(part).unwrap().write_short(),
            was.get(part).unwrap().write_short()
        );
    }
    // a change beside it, and one of the material itself, leave all the rest
    let mut cup = scene.objects().get("cup").unwrap().as_ref().clone();
    cup.set("location", [1.0, 0.0, 0.0].into());
    scene.set_object("cup", cup);
    let mut blue = Material::clone(scene.materials().get("cup_blue").unwrap());
    blue.set("principled.roughness", 0.25.into());
    scene.set_material("cup_blue", Some(blue));
    let expected = ALL_FOUR.replace("0.05", "0.25");
    let is = graph(&save(&scene))
        .map("materials")
        .unwrap()
        .get("cup_blue")
        .unwrap()
        .write_short();
    assert_eq!(is, Value::read(&expected).unwrap().write_short());
    assert_eq!(scene.unused_materials(), Vec::<orrastra_scene::Name>::new());
}

#[test]
fn old_scenes_keep_their_looks() {
    let old = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {"slab": {"type": "field_box"}, "tag": {"type": "field_material", "params": {"material": "oak"}}, "faces": {"type": "box_mesh"}},
        "links": [{"from": "slab", "out": "field", "to": "tag", "in": "field"}],
        "objects": {
            "plain": {"node": "slab"}, "mesh": {"node": "faces"},
            "red": {"node": "slab", "look": {"material": "steel", "colour": [1, 0, 0], "roughness": 0.1}},
            "red_too": {"node": "slab", "look": {"material": "steel", "colour": [1, 0, 0], "roughness": 0.1}},
            "tagged": {"node": "tag", "look": {"roughness": 0.2}},
            "strange": {"node": "slab", "look": {"material": "of_tomorrow", "shine": 2}}}}}"#;
    let scene = Scene::read(old).unwrap();
    let of = |id: &str| {
        let (id, material) = scene.material_of(scene.objects().get(id).unwrap());
        (id.unwrap().to_string(), material.clone())
    };
    let number = |m: &Material, name: &str| m.setting(&format!("principled.{name}")).unwrap().number().unwrap();
    let stuff = |m: &Material| m.stuff().unwrap().id;
    // what had no look was drawn as clay, and what has faces as plastic
    assert_eq!(
        (stuff(&of("plain").1), number(&of("plain").1, "roughness")),
        ("clay", 0.6)
    );
    assert_eq!(
        (stuff(&of("mesh").1), number(&of("mesh").1, "roughness")),
        ("plastic", 0.35)
    );
    let (id, red) = of("red");
    assert_eq!(red.setting("principled.base_color"), Some(&[1.0, 0.0, 0.0].into()));
    assert_eq!(
        (stuff(&red), number(&red, "metallic"), number(&red, "roughness")),
        ("steel", 1.0, 0.1)
    );
    assert_eq!(of("red_too").0, id, "the same look is one material");
    // the shape says what it is made of, and the look stays the one it had
    let tagged = of("tagged").1;
    assert_eq!(
        (stuff(&tagged), tagged.density()),
        ("oak", matter("oak").unwrap().density)
    );
    assert_eq!(
        tagged.setting("principled.base_color"),
        of("plain").1.setting("principled.base_color")
    );
    let object = |id: &str| scene.objects().get(id).unwrap().all().clone();
    assert!(object("red").get("look").is_none());
    assert!(object("strange").get("look").is_some(), "what can't be read stays");
    let node = scene.nodes().get("tag").unwrap();
    assert_eq!(node.setting("material"), Some(&"oak".into()));
}

/// An Energy Surface took a geometry and gave it back with light on it. Now it says only how it looks, and a Material Output puts that
/// on the geometry. What was wired to it, showed it or left it out does so with that one.
#[test]
fn old_energy_surfaces_go_through_a_material_output() {
    let old = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
        "nodes": {"ball": {"type": "box_mesh"}, "hits": {"type": "box_mesh"}, "glow_on": {"type": "field_box"},
            "glow": {"type": "energy_surface", "params": {"scale": 0.5}, "pos": [10, 20], "net": "g", "flags": {"bypass": true}},
            "more": {"type": "energy_surface"}, "last": {"type": "transform_geo"}},
        "links": [{"from": "ball", "out": "geometry", "to": "glow", "in": "geometry"},
            {"from": "hits", "out": "geometry", "to": "glow", "in": "hits"},
            {"from": "glow", "out": "geometry", "to": "more", "in": "geometry"},
            {"from": "more", "out": "geometry", "to": "last", "in": "geometry"}],
        "objects": {"shield": {"node": "glow"}, "all": {"node": "last"}}, "display": "more"}}"#;
    let scene = Scene::read(old).unwrap();
    let into = |to: &str| {
        let wires = scene.wires_in(to);
        let mut all: Vec<_> = wires.map(|w| format!("{}.{} {}", w.from, w.out, w.into)).collect();
        all.sort();
        all
    };
    assert_eq!(into("glow"), ["hits.geometry hits"]);
    assert_eq!(into("glow_on2"), ["ball.geometry geometry", "glow.shader shader"]);
    assert_eq!(into("more_on"), ["glow_on2.geometry geometry", "more.shader shader"]);
    assert_eq!(into("last"), ["more_on.geometry geometry"]);
    let node = |id: &str| scene.nodes().get(id).unwrap().clone();
    assert!(node("glow_on2").muted() && !node("more_on").muted());
    assert_eq!(node("glow").setting("scale"), Some(&0.5.into()));
    let shows = |id: &str| scene.objects().get(id).unwrap().node().unwrap().to_string();
    assert_eq!((shows("shield"), shows("all")), ("glow_on2".into(), "last".into()));

    // one inside an asset too, with what goes in there and comes out
    let old = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {"nodes": {"s": {"type": "asset.shield"}}, "links": [],
        "assets": {"asset.shield": {"1": {"format": "orrun-asset", "type": "asset.shield", "label": "Shield", "version": 1,
            "graph": {"nodes": {"glow": {"type": "energy_surface"}}, "links": []}, "params": [],
            "inputs": [{"name": "geometry", "type": "geometry", "to": [["glow", "geometry"]]}, {"name": "hits", "type": "geometry", "to": [["glow", "hits"]]}],
            "outputs": [{"name": "geometry", "type": "geometry", "node": "glow", "socket": "geometry"}]}}}}}"#;
    let scene = Value::read(&Scene::read(old).unwrap().write()).unwrap();
    let assets = scene.map().unwrap().map("graph").unwrap().map("assets").unwrap();
    let text = assets.map("asset.shield").unwrap().get("1").unwrap().write_short();
    for says in [
        r#"["glow_on", "geometry"]"#,
        r#"["glow", "hits"]"#,
        r#""node": "glow_on""#,
        r#""type": "look_output""#,
    ] {
        assert!(text.contains(says), "{says} is not in {text}");
    }
}

/// A Hanging Cable gave faces and gives a shape now. Its Material Output goes along, and what can only take faces gets a mesh.
#[test]
fn old_cables_are_shapes() {
    let old = r#"{"format": {"name": "orrastra-scene", "version": 4}, "graph": {
        "nodes": {"rope": {"type": "hanging_cable"}, "brown": {"type": "look_surface"}, "look": {"type": "look_output"},
            "shown": {"type": "effect_output"}, "all": {"type": "merge_geometry"}, "on": {"type": "hang_along"}},
        "links": [{"from": "rope", "out": "geometry", "to": "look", "in": "geometry"},
            {"from": "brown", "out": "shader", "to": "look", "in": "shader"},
            {"from": "look", "out": "geometry", "to": "shown", "in": "geometry"},
            {"from": "look", "out": "geometry", "to": "all", "in": "geometry"},
            {"from": "rope", "out": "curve", "to": "on", "in": "curve"}],
        "objects": {"a": {"node": "rope"}, "b": {"node": "look"}}}}"#;
    let scene = Scene::read(old).unwrap();
    let into = |to: &str| {
        let wires = scene.wires_in(to);
        let mut all: Vec<_> = wires.map(|w| format!("{}.{} {}", w.from, w.out, w.into)).collect();
        all.sort();
        all
    };
    assert_eq!(into("look"), ["brown.shader shader", "rope.field field"]);
    assert_eq!(into("shown"), ["look.field geometry"]);
    assert_eq!(into("all"), ["look_mesh.geometry geometry"]);
    assert_eq!(into("look_mesh"), ["look.field field"]);
    assert_eq!(into("on"), ["rope.curve curve"]);
    assert_eq!(&*scene.nodes().get("look").unwrap().kind, "field_look");

    // an asset goes on giving faces
    let old = r#"{"format": {"name": "orrastra-scene", "version": 4}, "graph": {"nodes": {"s": {"type": "asset.rope"}}, "links": [],
        "assets": {"asset.rope": {"1": {"format": "orrun-asset", "type": "asset.rope", "label": "Rope", "version": 1,
            "graph": {"nodes": {"rope": {"type": "hanging_cable"}}, "links": []}, "params": [], "inputs": [],
            "outputs": [{"name": "geometry", "type": "geometry", "node": "rope", "socket": "geometry"}]}}}}}"#;
    let text = Scene::read(old).unwrap().write();
    assert!(text.contains(r#""node": "rope_mesh""#) && text.contains(r#""type": "field_to_mesh""#));
}

/// Copies from one scene to another. What is the same is shared, what only has the same id is not mixed up, and nothing changes how
/// it looks because the other scene has another default.
#[test]
fn what_is_brought_in_keeps_its_material() {
    let scene = |default: &str, blue: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {"n1": {"type": "field_box"}, "n2": {"type": "field_box"}}, "links": [],
            "objects": {"a": {"node": "n1", "material": "m"}, "b": {"node": "n2"}},
            "materials": {"m": {"label": "M", "look": {"principled": {"base_color": BLUE}}},
                "d": {"label": "D", "made_of": {"stuff": "DEFAULT"}}}, "default_material": "d"}}"#;
        Scene::read(&text.replace("BLUE", blue).replace("DEFAULT", default)).unwrap()
    };
    let one = scene("steel", "[0, 0, 1]");
    let ids = |all: &[&str]| all.iter().map(|id| (*id).into()).collect::<Vec<_>>();
    let piece = one.piece(&ids(&["a", "b"]), &ids(&["n1", "n2"]), &[]);
    for (default, blue, same_default, same_blue) in
        [("steel", "[0, 0, 1]", true, true), ("oak", "[0, 1, 1]", false, false)]
    {
        let mut other = scene(default, blue);
        let new = piece
            .ids()
            .into_iter()
            .map(|id| (id.clone(), format!("{id}_new").as_str().into()))
            .collect();
        let came = other.take_in(&piece.with_ids(&new));
        for (id, object) in came.objects().iter() {
            other.set_object(id, object.as_ref().clone());
        }
        for id in ["a", "b"] {
            let was = one.material_of(one.objects().get(id).unwrap()).1;
            let is = other.material_of(other.objects().get(&format!("{id}_new")).unwrap()).1;
            assert_eq!(
                (is.setting("principled.base_color"), is.stuff().map(|s| s.id)),
                (was.setting("principled.base_color"), was.stuff().map(|s| s.id)),
                "{id} in {default}"
            );
        }
        let more = usize::from(!same_default) + usize::from(!same_blue);
        assert_eq!(other.materials().iter().count(), 2 + more, "{default}");
    }
}

/// A made-up scene can say anything. It opens, and gives numbers that can be worked with.
#[test]
fn a_broken_material_does_no_harm() {
    for broken in [
        r#"{"made_of": 3, "look": [], "layers": {"a": 1}}"#,
        r#"{"made_of": {"density": "heavy"}, "look": {"principled": {"roughness": "x", "base_color": [1]}}, "layers": [1, {"material": "m"}]}"#,
        r#"{"made_of": {"density": -5}}"#,
    ] {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {"nodes": {}, "links": [], "objects": {"a": {"material": "m"}},
            "materials": {"m": BROKEN}, "default_material": "m"}}"#;
        let scene = Scene::read(&text.replace("BROKEN", broken)).unwrap();
        let (_, material) = scene.material_of(scene.objects().get("a").unwrap());
        assert!(material.density() >= 0.0);
        assert!(scene.unused_materials().is_empty());
        assert!(scene.write().contains("\"m\""));
    }
}

/// A file leaves out what is as usual, so what is usual never changes for the scenes there are. When this fails, a step has to write
/// the old numbers down in them, and then the list changes. Blender 5.3 and OpenPBR 1.1.
#[test]
fn what_files_leave_out_stays_the_same() {
    let mut all = String::new();
    for model in orrastra_scene::MODELS {
        for (_, settings) in orrastra_scene::material_settings(model).filter(|(part, _)| *part != "Made Of") {
            for s in settings
                .iter()
                .filter(|s| s.id.contains('.') && !s.id.starts_with("look."))
            {
                all += &format!("{} {}\n", s.id, s.default.write_short());
            }
        }
    }
    assert_eq!(all, include_str!("look-defaults.txt"));
}

/// Paint on steel, brought in three times into a scene with another paint of the same id: one more paint, one more steel.
#[test]
fn layers_come_along_once() {
    let scene = |color: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {"n": {"type": "field_box"}}, "links": [], "objects": {"a": {"node": "n", "material": "m"}},
            "materials": {"m": {"label": "M", "layers": [{"id": "l", "material": "paint", "thickness": 0.0001}]},
                "paint": {"label": "Paint", "look": {"principled": {"base_color": COLOR}}}}}}"#;
        Scene::read(&text.replace("COLOR", color)).unwrap()
    };
    let piece = scene("[1.0, 0.0, 0.0]").piece(&["a".into()], &["n".into()], &[]);
    let mut other = scene("[0, 1, 0]");
    for i in 0..3 {
        let new = piece
            .ids()
            .into_iter()
            .map(|id| (id.clone(), format!("{id}_{i}").as_str().into()));
        let came = other.take_in(&piece.with_ids(&new.collect()));
        let object = came.objects().iter().next().unwrap().1.as_ref().clone();
        let of = other.materials().get(object.material().unwrap()).unwrap();
        let paint = other.materials().get(of.layers_of().next().unwrap()).unwrap();
        assert_eq!(paint.setting("principled.base_color"), Some(&[1.0, 0.0, 0.0].into()));
        other.set_object(&format!("a{i}"), object);
    }
    assert_eq!(other.materials().len(), 4);
}

/// The journal of a session from before there were materials has five lists of numbers.
#[test]
fn an_older_journal_opens() {
    let scene = Scene::read(r#"{"graph": {"nodes": {"n": {"type": "field_box"}}}}"#).unwrap();
    let Value::List(all) = scene.numbers() else { panic!() };
    let older = Value::List(all[..5].to_vec().into());
    assert_eq!(scene.clone().with_numbers(&older).unwrap().numbers(), scene.numbers());
}

/// The plain look that is given to what had none takes no id from a material that is there.
#[test]
fn the_usual_material_replaces_no_other() {
    let from = Scene::read(
        r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
        "nodes": {"n1": {"type": "field_box"}, "n2": {"type": "field_box"}}, "links": [],
        "objects": {"a": {"node": "n1", "material": "material_default"}, "b": {"node": "n2"}},
        "materials": {"material_default": {"label": "Red", "made_of": {"stuff": "steel"}}}}}"#,
    )
    .unwrap();
    let mut into = Scene::read(
        r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {"materials": {"d": {"made_of": {"stuff": "oak"}}}, "default_material": "d"}}"#,
    )
    .unwrap();
    let came = into.take_in(&from.piece(&["a".into(), "b".into()], &["n1".into(), "n2".into()], &[]));
    let stuff = |id: &str| into.material_of(came.objects().get(id).unwrap()).1.stuff().unwrap().id;
    assert_eq!([stuff("a"), stuff("b")], ["steel", "plastic"]);
}

/// Faces name a material by its name. In a scene where another has that name, and another default, they stay as they were.
#[test]
fn materials_of_faces_come_along() {
    let scene = |stuff: &str, default: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {"b": {"type": "box_mesh"}, "r": {"type": "material_change", "params": {"old": "steel", "new": "Paint"}}},
            "links": [{"from": "b", "out": "geometry", "to": "r", "in": "geometry"}], "objects": {"a": {"node": "r"}},
            "materials": {"m": {"label": "Paint", "made_of": {"stuff": "STUFF"}}, "d": {"made_of": {"stuff": "DEFAULT"}}},
            "default_material": "d"}}"#;
        Scene::read(&text.replace("STUFF", stuff).replace("DEFAULT", default)).unwrap()
    };
    for (into, many) in [(("oak", "glass"), 4), (("steel", "glass"), 3)] {
        let mut into = scene(into.0, into.1);
        let came = into.take_in(&scene("steel", "oak").piece(&["a".into()], &["r".into()], &[]));
        let said = came.nodes().get("r").unwrap().setting("new").unwrap().text().unwrap();
        assert_eq!(into.material_said(said).unwrap().1.stuff().unwrap().id, "steel");
        assert!(!into.has_material(came.objects().get("a").unwrap()));
        assert!(into.materials().len() <= many, "{}", into.materials().len());
    }
}

/// What stands for the materials of a model file is used by it, and is still that in a scene that has others by these ids.
#[test]
fn materials_of_model_files_come_along() {
    let scene = |stuff: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {"f": {"type": "file_geometry", "params": {"materials": {"Hull": "m", "Gone": "x"}}}}, "links": [],
            "objects": {"a": {"node": "f"}}, "materials": {"m": {"made_of": {"stuff": "STUFF"}}, "n": {}}}}"#;
        Scene::read(&text.replace("STUFF", stuff)).unwrap()
    };
    let mut into = scene("oak");
    assert_eq!(into.unused_materials(), ["n".into()]);
    let came = into.take_in(&scene("steel").piece(&["a".into()], &["f".into()], &[]));
    let [(_, _, slots)] = &came.material_slots(came.objects().get("a").unwrap())[..] else {
        panic!()
    };
    let hull = into.materials().get(slots.text("Hull").unwrap()).unwrap();
    assert_eq!(hull.stuff().unwrap().id, "steel");
}

/// A scene's default can also lie on another material, and one with the same words can have another below it.
#[test]
fn a_default_brings_its_layers() {
    let scene = |default: &str, paint: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {"n": {"type": "field_box"}, "p": {"type": "field_box"}}, "links": [],
            "objects": {"named": {"node": "n", "material": "m"}, "plain": {"node": "p"}},
            "materials": {"m": {"layers": [{"material": "paint"}]}, "paint": {"made_of": {"stuff": "PAINT"}}},
            "default_material": "DEFAULT"}}"#;
        Scene::read(&text.replace("PAINT", paint).replace("DEFAULT", default)).unwrap()
    };
    for (default, object, node) in [("paint", "named", "n"), ("m", "plain", "p")] {
        let mut into = scene("m", "oak");
        let came = into.take_in(&scene(default, "steel").piece(&[object.into()], &[node.into()], &[]));
        let (_, m) = into.material_of(came.objects().get(object).unwrap());
        let paint = into.materials().get(m.layers_of().next().unwrap()).unwrap();
        assert_eq!(paint.stuff().unwrap().id, "steel", "{object}");
    }
}

/// A material that comes from another scene is the one here only if the nodes that make it have the same keys.
#[test]
fn keys_tell_materials_apart() {
    let scene = |to: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {"b": {"type": "field_box"}, "l": {"type": "look_lobe", "action": "act"}}, "links": [],
            "objects": {"a": {"node": "b", "material": "m"}},
            "materials": {"m": {"look": {"nodes": {"surface": "l.shader"}}}},
            "actions": {"act": {"channels": {"strength": {"keys": [[1, 0.0], [24, TO]]}}}}}}"#;
        Scene::read(&text.replace("TO", to)).unwrap()
    };
    for (to, many) in [("1.0", 1), ("9.0", 2)] {
        let mut into = scene("1.0");
        let piece = scene(to).piece(&["a".into()], &["b".into()], &[]);
        let new = piece
            .ids()
            .into_iter()
            .map(|id| (id.clone(), format!("{id}_new").as_str().into()));
        into.take_in(&piece.with_ids(&new.collect()));
        assert_eq!(into.materials().iter().count(), many, "{to}");
    }
}

/// A node made of nodes names a material as one beside it does: the material is in use, comes along with a piece, and goes by another
/// name there when that one is taken. So does the text that an attribute called "material" gets.
#[test]
fn what_nodes_name_comes_along() {
    let scene = |stuff: &str, nodes: &str, more: &str| {
        let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
            "nodes": {NODES}, "links": [], "objects": {"a": {"node": "r"}}, "default_material": "d" MORE,
            "materials": {"m": {"label": "Paint", "made_of": {"stuff": "STUFF"}}, "d": {"made_of": {"stuff": "STUFF"}}}}}"#;
        Scene::read(
            &text
                .replace("STUFF", stuff)
                .replace("NODES", nodes)
                .replace("MORE", more),
        )
        .unwrap()
    };
    let asset = |id: &str, node: &str, shown: &str| {
        let text = r#""asset.ID": {"1": {"type": "asset.ID", "version": 1, "label": "ID", "inputs": [], "params": [SHOWN],
            "outputs": [{"name": "geometry", "type": "geometry", "node": "x", "socket": "geometry"}],
            "graph": {"nodes": {"x": NODE}, "links": []}}}"#;
        text.replace("ID", id).replace("NODE", node).replace("SHOWN", shown)
    };
    let names = r#"{"type": "attribute_create", "params": {"name": "material", "element": "prim", "type": "string", "text": "Paint"}}"#;
    let red = asset("red", names, r#"{"name": "paint", "target": "x.text"}"#);
    let plain = asset(
        "red",
        &names.replace("Paint", "other"),
        r#"{"name": "paint", "target": "x.text"}"#,
    );
    let around = asset("around", r#"{"type": "asset.red", "version": 1}"#, "");
    for (what, node, theirs, ours) in [
        ("beside", names, String::new(), String::new()),
        (
            "inside",
            r#"{"type": "asset.around", "version": 1}"#,
            format!("{red}, {around}"),
            format!("{red}, {around}"),
        ),
        (
            "shown",
            r#"{"type": "asset.red", "version": 1, "params": {"paint": "Paint"}}"#,
            plain.clone(),
            plain,
        ),
    ] {
        let all = |assets: &str| format!(r#", "assets": {{{assets}}}"#);
        let from = scene("steel", &format!(r#""r": {node}"#), &all(&theirs));
        assert!(from.unused_materials().is_empty(), "{what}");
        let mut into = scene("copper", &format!(r#""r": {node}"#), &all(&ours));
        let before = into.clone();
        let came = into.take_in(&from.piece(&["a".into()], &[], &[]));
        assert_eq!(
            came.objects().get("a").unwrap().material(),
            None,
            "{what}: that would hide the faces"
        );
        let mut both = into.clone();
        both.set_node("came", came.nodes().get("r").unwrap().as_ref().clone());
        let both = both.with_assets_opened().unwrap_or(both);
        for (id, stuff) in [("r", "copper"), ("came", "steel")] {
            let node = both.steps(&id.into(), 9).pop().unwrap();
            let said = both
                .nodes()
                .get(&node)
                .unwrap()
                .setting("text")
                .unwrap()
                .text()
                .unwrap();
            assert_eq!(
                both.material_said(said).unwrap().1.stuff().unwrap().id,
                stuff,
                "{what}: {id}"
            );
        }
        for (kind, versions) in before.graph_part("assets").into_iter().flat_map(|all| all.iter()) {
            assert_eq!(into.graph_part("assets").unwrap().get(kind), Some(versions), "{what}");
        }
    }
    // the name of an attribute is no material
    let other = r#""r": {"type": "attribute_create", "params": {"name": "Paint", "type": "string", "text": "x"}}"#;
    assert_eq!(scene("steel", other, "").unused_materials(), ["m".into()]);
}

/// What is the id of one material and the name of another means the first, also where the second gets another name.
#[test]
fn an_id_wins_over_a_name() {
    let read = |materials: &str, nodes: &str, objects: &str| {
        let text = format!(
            r#"{{"format": {{"name": "orrastra-scene", "version": 3}}, "graph": {{"nodes": {{{nodes}}}, "links": [],
            "objects": {{{objects}}}, "materials": {{{materials}}}}}}}"#
        );
        Scene::read(&text).unwrap()
    };
    let says = |text: &str| {
        format!(
            r#"{{"type": "attribute_create", "params": {{"name": "material", "type": "string", "text": "{text}"}}}}"#
        )
    };
    let from = read(
        r#""m": {"label": "Steel"}, "x": {"label": "m"}"#,
        &format!(r#""r": {}, "s": {}"#, says("m"), says("x")),
        r#""a": {"node": "r"}, "b": {"node": "s"}"#,
    );
    let mut into = read(r#""q": {"label": "m"}"#, "", "");
    let came = into.take_in(&from.piece(&["a".into(), "b".into()], &[], &[]));
    let node = came.nodes().get("r").unwrap();
    let said = into.material_said(node.setting("text").unwrap().text().unwrap());
    assert_eq!(said.unwrap().1.label().unwrap().as_ref(), "Steel");
}

/// A Spline and a Curve to Tube that were saved when they went from point to point go on doing so. New ones are smooth.
#[test]
fn old_curves_look_as_they_did() {
    let old = r#"{"format": {"name": "orrastra-scene", "version": 5}, "graph": {
        "nodes": {"a": {"type": "field_spline", "params": {"radius": 0.2}}, "b": {"type": "field_curve"}, "c": {"type": "field_box"}},
        "links": []}}"#;
    let scene = Scene::read(old).unwrap();
    let setting = |scene: &Scene, node: &str, id: &str| scene.nodes().get(node).unwrap().setting(id).cloned();
    assert_eq!(setting(&scene, "a", "smooth"), Some(false.into()));
    assert_eq!(setting(&scene, "a", "radius"), Some(0.2.into()));
    assert_eq!(setting(&scene, "b", "corner_angle"), Some(0.0.into()));
    let new = Scene::read(&old.replace("\"version\": 5", "\"version\": 6")).unwrap();
    assert_eq!(setting(&new, "a", "smooth"), None);
    assert_eq!(setting(&new, "b", "corner_angle"), None);
}
