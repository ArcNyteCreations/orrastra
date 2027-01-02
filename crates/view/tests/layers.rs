// SPDX-License-Identifier: GPL-3.0-or-later
//! Layers that lie on a material, and how it was worked, as the picture engine shows them. All of it in even white light from everywhere,
//! where a surface is as bright as the part of light it gives back.

mod stage;

use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use orrastra_core::Desk;
use orrastra_gpu::Card;
use orrastra_render::{Lamp, LampKind, Limits, Quality, Subject, Tracer, trials};
use orrastra_scene::{Material, Object, READY_FINISHES, Scene, matter};
use orrastra_view::Parts;
use stage::{made, wired, with_looks};

/// The picture's pixels from a place above, looking straight down.
fn picture(subject: &Subject, at: [f64; 3], half: f64) -> Vec<[f32; 3]> {
    picture_of(subject, at, half, 6)
}

fn picture_of(subject: &Subject, at: [f64; 3], half: f64, bounces: u32) -> Vec<[f32; 3]> {
    let subject = Subject {
        sky: [1.0; 3],
        lamps: vec![],
        ..subject.clone()
    };
    taken(&subject, at, half, bounces)
}

fn taken(subject: &Subject, at: [f64; 3], half: f64, bounces: u32) -> Vec<[f32; 3]> {
    static ONE: LazyLock<Mutex<Tracer>> = LazyLock::new(|| {
        let mut tracer = Tracer::new(&Arc::new(Card::open(None).unwrap()), Limits::default()).unwrap();
        tracer.ready().unwrap();
        Mutex::new(tracer)
    });
    let mut tracer = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let quality = Quality {
        samples: 64,
        bounces,
        ..Quality::default()
    };
    // a hair aslant, for straight down has no side that is up
    let view = trials::look(at, [at[0], at[1] + 1e-4 * at[2], 0.0], half);
    tracer.begin(subject, false, &view, SIZE, quality, None).unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    tracer
        .light()
        .unwrap()
        .pixels()
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect()
}

const SIZE: [u32; 2] = [32, 16];

fn mean(all: impl IntoIterator<Item = [f32; 3]>) -> [f32; 3] {
    let (many, sum) = all.into_iter().fold((0.0, [0.0; 3]), |(n, sum): (f32, [f32; 3]), p| {
        (n + 1.0, std::array::from_fn(|k| sum[k] + p[k]))
    });
    sum.map(|x| x / many)
}

fn near(a: [f32; 3], b: [f64; 3], by: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k] as f32).abs() <= by)
}

/// Without any shine, so that it gives back its color.
fn dull(of: &str, color: [f64; 3]) -> Material {
    let mut made = Material::new(of, matter(of).unwrap());
    made.set("principled.base_color", color.into());
    made.set("principled.specular_ior_level", 0.0.into());
    made
}

const RED: [f64; 3] = [0.7, 0.2, 0.1];
const GRAY: [f64; 3] = [0.4, 0.4, 0.4];
const BLUE: [f64; 3] = [0.1, 0.2, 0.6];

/// A large plate. `worn` and `share` are numbers by where it is: how far along X, and 0 or 1 in stripes, of which 3 in 10 are 1.
fn plate() -> Scene {
    let nodes = [
        ("place", "value_position", "{}"),
        ("parts", "value_separate", "{}"),
        ("along", "value_math", r#"{"operation": "multiply", "b": 0.0001}"#),
        ("many", "value_math", r#"{"operation": "multiply", "b": 7.3}"#),
        ("turns", "value_math", r#"{"operation": "fraction"}"#),
        ("stripes", "value_math", r#"{"operation": "less_than", "b": 0.3}"#),
        ("leans", "value_math", r#"{"operation": "multiply", "b": 0.7}"#),
        ("aside", "value_math", r#"{"operation": "subtract", "b": 0.35}"#),
        ("fibers", "value_combine", r#"{"z": 1.0, "as": "vector"}"#),
        ("plate", "field_box", r#"{"size": [400, 400, 0.2]}"#),
    ];
    let wires = [
        "place.position parts.value",
        "parts.x along.a",
        "parts.x many.a",
        "many.value turns.a",
        "turns.value stripes.a",
        "stripes.value leans.a",
        "leans.value aside.a",
        "aside.value fibers.x",
    ];
    wired(&nodes, &wires)
}

fn shown(scene: &mut Scene, base: Material) -> Subject {
    scene.set_material("base", Some(base));
    let (id, object) = scene.objects().iter().next().unwrap();
    let (id, mut object) = (id.clone(), Object::clone(object));
    object.set("material", "base".into());
    scene.set_object(&id, object);
    let desk = Desk::open(|| {});
    let parts = made(&desk, scene, &Parts::default()).0;
    let (subject, wrong, _) = with_looks(&desk, scene, &parts);
    assert!(wrong.is_empty(), "{wrong:?}");
    subject
}

/// A scratch goes through as many layers as it is deep: red paint, gray primer, and the blue below.
#[test]
fn a_scratch_shows_what_is_below() {
    let mut scene = plate();
    scene.set_material("primer", Some(dull("primer", GRAY)));
    scene.set_material("paint", Some(dull("paint", RED)));
    let mut base = dull("plastic", BLUE);
    base.add_layer("l1", "primer", 1e-4);
    base.add_layer("l2", "paint", 1e-4);
    base.feed("worn", Some(("along", "value")));
    let subject = shown(&mut scene, base.clone());
    // from half a meter below zero to three and a half, and the layers end at one and two
    let all = picture(&subject, [1.5, 0.0, 10.0], 0.1);
    let column = |from: usize, to: usize| {
        let all = all
            .iter()
            .enumerate()
            .filter(|(i, _)| (from..to).contains(&(i % SIZE[0] as usize)));
        mean(all.map(|(_, p)| *p))
    };
    let seen = [column(1, 11), column(13, 19), column(21, 31)];
    let wants = [RED, GRAY, BLUE];
    assert!(seen.iter().zip(wants).all(|(a, b)| near(*a, b, 0.01)), "{seen:?}");
    // the other way round nothing is left but the upper one where the lower one is gone
    base.feed("worn", None);
    base.set("layers.l2.thickness", 0.0.into());
    let subject = shown(&mut scene, base);
    let seen = mean(picture(&subject, [1.5, 0.0, 10.0], 0.1));
    assert!(near(seen, GRAY, 0.01), "{seen:?}");
}

/// Each layer adds a surface or two to the mixture, and not as many as there are already: else three that are worn were too many to draw.
#[test]
fn worn_layers_stay_few_surfaces() {
    let mut scene = plate();
    for of in ["paint", "varnish"] {
        scene.set_material(of, Some(Material::new(of, matter(of).unwrap())));
    }
    let mut primer = dull("paint", GRAY);
    primer.set("principled.subsurface_weight", 1.0.into());
    primer.set("principled.subsurface_scale", 2e-5.into());
    scene.set_material("primer", Some(primer));
    for (layers, most) in [
        (&["paint"][..], 2),
        (&["primer", "paint", "varnish"], 9),
        (&["varnish"; 3], 15),
        (&["paint"; 6], 7),
    ] {
        let mut base = Material::new("Steel", matter("steel").unwrap());
        for (i, of) in layers.iter().enumerate() {
            let id = format!("l{i}");
            base.add_layer(&id, of, 1e-5);
            base.set(&format!("layers.{id}.coverage"), 0.6.into());
        }
        base.feed("worn", Some(("along", "value")));
        let subject = shown(&mut scene, base);
        let made = &subject.materials[subject.things[0].material as usize];
        let many = made.mixture.as_ref().map_or(1, |m| m.parts.len());
        assert!(many <= most, "{layers:?}: {many} surfaces");
    }
}

/// A cut through layers that lie on a shape shows each of them from its side, as wide as it is thick, and what they lie on inside. Also
/// where the shape is turned, copied and made larger after the cut.
#[test]
fn a_cut_shows_what_is_inside() {
    let seen = |coated: bool, moved: bool, at: [f64; 3]| {
        let nodes = [
            ("block", "field_box", r#"{"size": [0.4, 0.4, 0.4]}"#),
            ("top", "field_box", r#"{"size": [1, 1, 1], "center": [0, 0, 0.5]}"#),
            ("coat", "field_uncut", "{}"),
            (
                "turned",
                "field_transform",
                r#"{"rotate": [0, 0, 90], "translate": [0.5, 0, 0]}"#,
            ),
            ("copies", "field_array", r#"{"count": 2, "step": [1, 0, 0]}"#),
            ("cut", "field_boolean", r#"{"mode": "subtract"}"#),
        ];
        let first = if coated {
            "coat.field cut.a"
        } else {
            "block.field cut.a"
        };
        let wires = [
            "block.field coat.field",
            first,
            "top.field cut.b",
            "cut.field turned.field",
            "turned.field copies.field",
        ];
        let mut scene = wired(&nodes, &wires);
        let (id, object) = scene.objects().iter().next().unwrap();
        let (id, mut object) = (id.clone(), Object::clone(object));
        if moved {
            object.set("node", "copies".into());
            object.set("scale", [2.0; 3].into());
        }
        scene.set_object(&id, object);
        scene.set_material("primer", Some(dull("primer", GRAY)));
        scene.set_material("paint", Some(dull("paint", RED)));
        let mut base = dull("plastic", BLUE);
        base.add_layer("l1", "primer", 0.003);
        base.add_layer("l2", "paint", 0.002);
        // ten millimeters inward from the side of it
        let all = picture(&shown(&mut scene, base), at, 0.0025);
        [RED, GRAY, BLUE].map(|color| all.iter().filter(|p| near(**p, color, 0.02)).count() as f64 / all.len() as f64)
    };
    let strips = |seen: [f64; 3]| seen.iter().zip([0.2, 0.3, 0.5]).all(|(a, b)| (a - b).abs() < 0.05);
    let cut = seen(true, false, [-0.195, 0.0, 1.0]);
    assert!(strips(cut), "{cut:?}");
    let second = seen(true, true, [2.605, 0.0, 1.0]);
    assert!(strips(second), "{second:?}");
    let bare = seen(false, false, [-0.195, 0.0, 1.0]);
    assert_eq!(bare, [1.0, 0.0, 0.0]);
}

/// A bolt that stands in a hole has its paint, and the bottom of the hole beside it is bare. After a cut through both, each shows its
/// layers from the side.
#[test]
fn what_stands_in_a_hole_keeps_its_layers() {
    let seen = |node: &str, at: [f64; 2]| {
        let nodes = [
            ("block", "field_box", r#"{"size": [0.4, 0.4, 0.4]}"#),
            ("coat", "field_uncut", "{}"),
            (
                "hole",
                "field_box",
                r#"{"size": [0.2, 0.2, 0.3], "center": [0, 0, 0.2]}"#,
            ),
            ("cut", "field_boolean", r#"{"mode": "subtract"}"#),
            (
                "bolt",
                "field_box",
                r#"{"size": [0.1, 0.1, 0.2], "center": [0, 0, 0.05]}"#,
            ),
            ("both", "field_boolean", r#"{"mode": "union"}"#),
            ("top", "field_box", r#"{"size": [1, 1, 1], "center": [0, 0, 0.6]}"#),
            ("again", "field_boolean", r#"{"mode": "subtract"}"#),
        ];
        let wires = [
            "block.field coat.field",
            "coat.field cut.a",
            "hole.field cut.b",
            "cut.field both.a",
            "bolt.field both.b",
            "both.field again.a",
            "top.field again.b",
        ];
        let mut scene = wired(&nodes, &wires);
        let (id, object) = scene.objects().iter().next().unwrap();
        let (id, mut object) = (id.clone(), Object::clone(object));
        object.set("node", node.into());
        scene.set_object(&id, object);
        scene.set_material("paint", Some(dull("paint", RED)));
        let mut base = dull("plastic", BLUE);
        base.add_layer("l1", "paint", 0.005);
        // ten millimeters wide
        let all = picture(&shown(&mut scene, base), [at[0], at[1], 1.0], 0.0025);
        // it is darker in the hole
        let red = all.iter().filter(|p| p[0] > 2.0 * p[2]).count() as f64 / all.len() as f64;
        let blue = all.iter().filter(|p| p[2] > 2.0 * p[0]).count() as f64 / all.len() as f64;
        [red, blue]
    };
    assert_eq!(seen("both", [0.0, 0.0]), [1.0, 0.0], "the bolt");
    assert_eq!(seen("both", [0.15, 0.15]), [1.0, 0.0], "the top of the block");
    assert_eq!(seen("both", [0.075, 0.0]), [0.0, 1.0], "the bottom of the hole");
    for (at, what) in [(0.045, "the bolt"), (0.195, "the block")] {
        let strip = seen("again", [at, 0.0]);
        assert!(strip.iter().all(|part| (part - 0.5).abs() < 0.05), "{what}: {strip:?}");
    }
}

/// Paint in stripes too fine to see is as much of the picture as of the surface, near and far, and never a third color or a half metal.
#[test]
fn shares_are_the_same_at_every_distance() {
    let mut scene = plate();
    scene.set_material("paint", Some(dull("paint", RED)));
    let metal = |roughness: f64| {
        let mut steel = Material::new("Steel", matter("steel").unwrap());
        steel.set("principled.base_color", BLUE.into());
        steel.set("principled.roughness", roughness.into());
        steel
    };
    let alone = mean(picture(&shown(&mut scene, metal(0.3)), [0.0, 0.0, 10.0], 0.2));
    let mut base = metal(0.3);
    base.add_layer("l1", "paint", 1e-5);
    base.feed("layers.l1.coverage", Some(("stripes", "value")));
    let subject = shown(&mut scene, base);
    let want: [f64; 3] = std::array::from_fn(|k| 0.3 * RED[k] + 0.7 * f64::from(alone[k]));
    for far in [4.0, 30.0, 300.0] {
        // a whole number of stripes across the picture
        let wide = (far * 0.2_f64 * 7.3).round().max(1.0) / 7.3;
        let seen = mean(picture(&subject, [0.0, 0.0, far], wide / far));
        assert!(near(seen, want, 0.01), "from {far} m: {seen:?} and not {want:?}");
    }
}

/// Oil adds a shine and leaves the color, as thick as it may be. With a depth of its own it deepens the color with its thickness.
#[test]
fn oil_only_adds_shine() {
    let mut scene = plate();
    let oil = Material::new("Oil", matter("oil").unwrap());
    scene.set_material("oil", Some(oil.clone()));
    let mut wood = dull("oak", RED);
    let bare = mean(picture(&shown(&mut scene, wood.clone()), [0.0, 0.0, 10.0], 0.1));
    wood.add_layer("l1", "oil", 1e-4);
    let oiled = mean(picture(&shown(&mut scene, wood.clone()), [0.0, 0.0, 10.0], 0.1));
    // straight on it sends back 36 in 1000, and what is left comes from the wood
    let want: [f64; 3] = std::array::from_fn(|k| 0.036 + 0.964 * f64::from(bare[k]));
    assert!(near(oiled, want, 0.012), "{oiled:?} and not {want:?}");
    wood.set("layers.l1.thickness", 1e-3.into());
    let thick = mean(picture(&shown(&mut scene, wood.clone()), [0.0, 0.0, 10.0], 0.1));
    assert!(near(thick, oiled.map(f64::from), 0.005), "{thick:?}");

    let mut amber = oil;
    amber.set("principled.base_color", [1.0, 0.5, 0.25].into());
    amber.set("principled.transmission_depth", 2e-3.into());
    scene.set_material("oil", Some(amber));
    let seen = mean(picture(&shown(&mut scene, wood), [0.0, 0.0, 10.0], 0.1));
    // a millimeter down and a millimeter up
    let want: [f64; 3] = std::array::from_fn(|k| 0.036 + 0.964 * f64::from(bare[k]) * [1.0, 0.5, 0.25][k]);
    assert!(near(seen, want, 0.015), "{seen:?} and not {want:?}");
}

/// The shine of wood moves with the light, for its fibers lean this way in one stripe and that way in the next. Under oil it moves as far.
#[test]
fn the_shine_of_wood_moves_under_oil() {
    let mut scene = plate();
    scene.set_material("oil", Some(Material::new("Oil", matter("oil").unwrap())));
    let mut wood = Material::new("oak", matter("oak").unwrap());
    wood.set("principled.metallic", 0.5.into());
    wood.set("principled.roughness", 0.4.into());
    wood.feed("normal", Some(("fibers", "value")));
    // how much brighter the fibers that lean to one side are, with a light from either
    let mut sides = |wood: &Material| {
        let mut subject = shown(&mut scene, wood.clone());
        subject.sky = [0.0; 3];
        [1.0, -1.0].map(|x| {
            subject.lamps = vec![Lamp::new(
                [3.0; 3],
                LampKind::Sun {
                    to: [x * 0.64, 0.0, 0.768],
                    wide: 0.1,
                },
            )];
            let all = taken(&subject, [0.0, 0.0, 10.0], 0.002, 2);
            let lit = |right: bool| {
                let side = |i: usize| (i % SIZE[0] as usize >= 16) == right;
                mean(all.iter().enumerate().filter(|(i, _)| side(*i)).map(|(_, p)| *p))[1]
            };
            lit(true) / lit(false)
        })
    };
    let bare = sides(&wood);
    wood.add_layer("l1", "oil", 1e-4);
    let oiled = sides(&wood);
    assert!(bare[0] > 1.5 && bare[1] < 0.67, "{bare:?}");
    assert!(
        (0..2).all(|i| (oiled[i] / bare[i] - 1.0).abs() < 0.05),
        "{oiled:?} and not {bare:?}"
    );
}

/// Paint that light goes through a little shows less of what is below the thicker it is, and on white nobody sees white paint.
#[test]
fn thin_paint_lets_light_through() {
    let mut scene = plate();
    let mut paint = dull("paint", [1.0; 3]);
    paint.set("principled.subsurface_weight", 1.0.into());
    paint.set("principled.subsurface_radius", [1.0; 3].into());
    paint.set("principled.subsurface_scale", 2e-5.into());
    scene.set_material("paint", Some(paint));
    let seen = |scene: &mut Scene, color: [f64; 3], thickness: f64| {
        let mut base = dull("plastic", color);
        base.add_layer("l1", "paint", thickness);
        mean(picture(&shown(scene, base), [0.0, 0.0, 10.0], 0.1))[0]
    };
    for thickness in [1e-6, 2e-5, 2e-4] {
        let white = seen(&mut scene, [1.0; 3], thickness);
        assert!((white - 1.0).abs() < 0.02, "{white} at {thickness}");
    }
    let mut glass = Material::new("Glass", matter("glass").unwrap());
    glass.set("principled.base_color", [1.0; 3].into());
    glass.add_layer("l1", "paint", 2e-5);
    let glass = shown(&mut scene, glass);
    let through = mean(picture_of(&glass, [0.0, 0.0, 10.0], 0.1, 24))[0];
    assert!((through - 1.0).abs() < 0.03, "{through} through paint on glass");
    // on black: what Kubelka and Munk have for white paint, x / (1 + x)
    for (thickness, far) in [(1e-5, 0.5), (4e-5, 2.0), (2e-4, 10.0)] {
        let (black, x) = (seen(&mut scene, [0.0; 3], thickness), 0.75 * far);
        let want = x / (1.0 + x);
        assert!((black - want).abs() < 0.02, "{black} and not {want} at {thickness}");
    }
}

/// A finish changes the shine and not the color, a part of it is a share of the surface, and the numbers of the other model are its own.
#[test]
fn a_finish_changes_how_it_shines() {
    let mut scene = plate();
    let steel = || Material::new("Steel", matter("steel").unwrap());
    let ready = |id: &str| READY_FINISHES.iter().find(|f| f.id == id).unwrap();
    let look = |subject: &Subject| subject.materials[subject.things[0].material as usize].clone();
    let plain = look(&shown(&mut scene, steel()));
    let mut polished = steel();
    polished.add_finish("f1", ready("polished"));
    let mut by_hand = steel();
    by_hand.set("principled.roughness", 0.04.into());
    let by_hand = look(&shown(&mut scene, by_hand));
    assert_eq!(look(&shown(&mut scene, polished.clone())), by_hand);
    polished.set("finishes.f1.amount", 0.0.into());
    assert_eq!(look(&shown(&mut scene, polished.clone())), plain);
    polished.set("finishes.f1.amount", 0.25.into());
    let parts = look(&shown(&mut scene, polished)).mixture.unwrap().parts;
    let much: Vec<_> = parts.iter().map(|p| p.much.everywhere().unwrap()[0]).collect();
    assert_eq!(much, [0.25, 0.75]);
    // brushed steel has real marks, which are gone once it is polished again
    let mut brushed = steel();
    brushed.add_finish("f1", ready("brushed"));
    assert_eq!(look(&shown(&mut scene, brushed.clone())).reliefs.len(), 3);
    brushed.add_finish("f2", ready("polished"));
    assert!(look(&shown(&mut scene, brushed)).reliefs.is_empty());
    let mut open = steel();
    open.set("look.model", "openpbr".into());
    open.add_finish("f1", ready("matte"));
    let orrastra_render::Look::OpenPbr(of) = look(&shown(&mut scene, open)).look else {
        panic!("another model")
    };
    assert_eq!(of.specular_roughness, 0.75);
}
