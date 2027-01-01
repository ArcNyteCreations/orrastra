// SPDX-License-Identifier: GPL-3.0-or-later
//! Layers of paint: the old app's answers (tests/old-app/answers/paint.jsonl, its README says how to read one), and what that could not
//! do.

mod works;

use std::path::Path;

use orrastra_geometry::{Bench, Column, Cuts, Domain, Formula, Geometry, ValueKind};
use orrastra_nodes::{CHANNELS, Data, Results, codes};
use orrastra_scene::{Map, Node, Scene, Value};
use orrastra_strokes::{Brush, Point, Stroke};

use works::{Works, node, want, wire};

/// Some places of a surface, with what a picture knows of it as attributes.
struct Ground {
    works: Works,
    bench: Bench,
    places: Geometry,
}

type Given = (&'static str, usize, Vec<f32>);

impl Ground {
    fn new(given: Vec<Given>) -> Ground {
        let works = Works::new(4, 1 << 30, &[]);
        let bench = works.bench();
        let mut places = Geometry::empty();
        for (i, (name, size, all)) in given.into_iter().enumerate() {
            let cuts = Cuts::even((all.len() / size) as u64);
            let make = move |rows: std::ops::Range<u64>| {
                Ok(all[rows.start as usize * size..rows.end as usize * size].to_vec())
            };
            let column = Column::make(&bench, &cuts, size, make).unwrap();
            if i == 0 {
                places = Geometry::points(column, cuts);
            } else {
                places.rows_mut(Domain::Point).set(name, column);
            }
        }
        Ground { works, bench, places }
    }

    fn numbers(&self, f: &Formula) -> Vec<f64> {
        let [all] = self.places.numbers(&self.bench, Domain::Point, [f.clone()]).unwrap();
        all.into_iter().map(f64::from).collect()
    }

    /// What a channel is after the layers a node gives. None where they leave it as it was.
    fn painted(&self, results: &Results, node: &str, look: &[Formula; 11], channel: &str) -> Option<Vec<f64>> {
        let Data::Layers(layers) = given(results, node) else {
            panic!("{node} gives no layers");
        };
        let at = CHANNELS.iter().position(|c| *c == channel).unwrap();
        layers.over(look)[at].as_ref().map(|f| self.numbers(f))
    }
}

fn given<'a>(results: &'a Results, node: &str) -> &'a Data {
    let outcome = &results.all[&want(node)];
    assert!(outcome.wrong.is_none(), "{node}: {:?}", outcome.wrong);
    &outcome.data.as_ref().unwrap()[0]
}

fn reals(value: &Value) -> Vec<f64> {
    value.list().unwrap().iter().map(|x| x.number().unwrap()).collect()
}

fn set(all: &[(&str, Value)]) -> Map {
    all.iter()
        .map(|(name, value)| ((*name).into(), value.clone()))
        .collect()
}

/// How far they are apart where that is most.
fn apart(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
}

/// The look under the paint in the old answers.
fn look(under: &Map) -> [Formula; 11] {
    let normal = Formula::attribute("N", ValueKind::Vector, [0.0; 3]);
    CHANNELS.map(|channel| match channel {
        "normal" => normal.clone(),
        "tangent" => Formula::attribute("under_tangent", ValueKind::Vector, [0.0; 3]),
        "albedo" | "emission" => Formula::fixed(&reals(under.get(channel).unwrap()), ValueKind::Color),
        _ => reals(under.get(channel).unwrap())[0].into(),
    })
}

/// The way that is square to the surface and to z, or to x where the surface faces z.
fn tangents(facing: &[f64]) -> Vec<f32> {
    let one = |n: &[f64; 3]| {
        let [x, y, z] = *n;
        let way = if z.abs() < 0.9 { [-y, x, 0.0] } else { [0.0, -z, y] };
        let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
        way.map(|x| (x / long) as f32)
    };
    facing.as_chunks::<3>().0.iter().flat_map(one).collect()
}

#[test]
fn paint_answers_as_the_old_app_does() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/answers/paint.jsonl");
    let text = std::fs::read_to_string(file).unwrap();
    let lines: Vec<Map> = text
        .lines()
        .map(|line| match Value::read(line).unwrap() {
            Value::Map(map) => map,
            _ => panic!("no case"),
        })
        .collect();
    let (first, cases) = lines.split_first().unwrap();
    let real = |name| -> Vec<f32> { reals(first.get(name).unwrap()).iter().map(|x| *x as f32).collect() };
    let ground = Ground::new(vec![
        ("P", 3, real("places")),
        ("N", 3, real("facing")),
        ("under_tangent", 3, tangents(&reals(first.get("facing").unwrap()))),
        ("sh_curvature", 1, real("curvature")),
        ("sh_cavity", 1, real("cavity")),
        ("sh_open", 1, real("ao")),
        ("sh_thick", 1, real("thickness")),
    ]);
    let look = look(first.map("under").unwrap());

    // these have tests of their own, below and in crates/view/tests/strokes.rs
    let others = ["mask_painted", "tex_image", "paint_path", "paint_strokes"];
    let tried = |of: &str| text.contains(&format!("\"{of}\"")) || others.contains(&of);
    let of_paint = |of: &&str| ["mask_", "paint_", "tex_"].iter().any(|start| of.starts_with(start));
    let left: Vec<&str> = codes()
        .map(|code| code.of)
        .filter(of_paint)
        .filter(|of| !tried(of))
        .collect();
    assert!(left.is_empty(), "no case for {left:?}");

    let mut scene = Scene::new();
    for (i, case) in cases.iter().enumerate() {
        for (name, node) in case.map("nodes").unwrap().iter() {
            let Value::Map(node) = node else { panic!("no node") };
            let node = Node::new(
                node.text("type").unwrap(),
                node.map("params").unwrap().clone(),
                [0.0; 2],
            );
            scene.set_node(&format!("{i}_{name}"), node);
        }
        for ends in case.get("wires").unwrap().list().unwrap() {
            let [from, to] = [0, 1].map(|k| format!("{i}_{}", ends.list().unwrap()[k].text().unwrap()));
            wire(&mut scene, &from, &to);
        }
    }
    let wants = (0..cases.len()).map(|i| want(&format!("{i}_it"))).collect();
    let results = ground.works.ask(&scene, wants, orrastra_jobs::Urgency::View);

    let mut wrong = vec![];
    for (i, case) in cases.iter().enumerate() {
        let name = format!("{i}_it");
        let result = case.get("result").unwrap();
        let mut compare = |what: &str, ours: &[f64], old: &[f64]| {
            let far = apart(ours, old);
            let of = case.map("nodes").unwrap();
            // drips and bumps are thin beside what they are made of, so 32 bits show earlier
            let thin = ["mask_drips", "tex_bump"].contains(&&**of.map("it").unwrap().text("type").unwrap());
            if far > if thin { 2e-4 } else { 1e-5 } || far.is_nan() {
                wrong.push(format!("{far:.2e} {what} of {of:?}"));
            }
        };
        match (given(&results, &name), result) {
            (Data::Value(mask), old) => compare("mask", &ground.numbers(mask), &reals(old)),
            (Data::Texture(texture), Value::Map(old)) => {
                for (channel, old) in old.iter() {
                    let f = match &**channel {
                        "albedo" => &texture.color,
                        "roughness" => &texture.number.pick(0),
                        "normal" => &texture.normal,
                        _ => &texture.tangent,
                    };
                    compare(channel, &ground.numbers(f), &reals(old));
                }
            }
            (Data::Layers(_), Value::Map(old)) => {
                for (channel, under) in CHANNELS.into_iter().zip(&look) {
                    let was = || ground.numbers(under);
                    let ours = ground.painted(&results, &name, &look, channel).unwrap_or_else(was);
                    compare(channel, &ours, &old.get(channel).map_or_else(was, reals));
                }
            }
            (Data::Nothing, old) => compare("no mask", &[1.0; 24], &reals(old)),
            _ => panic!("{name} gives something else"),
        }
    }
    assert!(wrong.is_empty(), "{} of {}: {wrong:#?}", wrong.len(), cases.len());
}

/// Colors that lie flat under the paint of the tests below.
const UNDER: [f64; 3] = [0.5, 0.25, 0.1];

/// A look of that color, and nothing else that these tests ask for.
fn plain() -> [Formula; 11] {
    CHANNELS.map(|channel| match channel {
        "albedo" | "emission" => Formula::fixed(&UNDER, ValueKind::Color),
        "normal" | "tangent" => Formula::attribute("N", ValueKind::Vector, [0.0; 3]),
        _ => 0.5.into(),
    })
}

fn one_place() -> Ground {
    Ground::new(vec![("P", 3, vec![0.1, 0.2, 0.3]), ("N", 3, vec![0.0, 0.0, 1.0])])
}

/// A folder that blends as one layer: what is in it covers only where it does, and each channel has an opacity of its own.
#[test]
fn a_folder_is_blended_as_one_layer() {
    let ground = one_place();
    let mut scene = Scene::new();
    let (red, blue) = ([0.9, 0.2, 0.1], [0.1, 0.3, 0.8]);
    let half = [("opacity", 0.5.into()), ("set_coat", true.into()), ("coat", 1.0.into())];
    let mut fill = |name: &str, color: [f64; 3], more: &[(&str, Value)]| {
        let all = [&[("albedo", color.into())], more].concat();
        scene.set_node(name, Node::new("paint_fill", set(&all), [0.0; 2]));
    };
    fill("low", red, &half);
    fill("high", blue, &[("opacity", 0.5.into())]);
    let folder = [
        ("blend", "multiply".into()),
        ("opacity", 0.8.into()),
        ("opacities", r#"{"albedo": 0.5}"#.into()),
    ];
    scene.set_node("folder", Node::new("paint_folder", set(&folder), [0.0; 2]));
    wire(&mut scene, "low.layers", "high.layers");
    wire(&mut scene, "high.layers", "folder.inside");
    let results = ground.works.work(&scene, ["folder"]);

    // W3C, Compositing and Blending: together they cover 0.75, and the upper one makes up two thirds of that
    let both: Vec<f64> = (0..3).map(|k| (blue[k] * 0.5 + red[k] * 0.25) / 0.75).collect();
    let want: Vec<f64> = (0..3)
        .map(|k| UNDER[k] + 0.75 * 0.8 * 0.5 * (UNDER[k] * both[k] - UNDER[k]))
        .collect();
    let made = ground.painted(&results, "folder", &plain(), "albedo").unwrap();
    assert!(apart(&made, &want) < 1e-6, "{made:?}, not {want:?}");
    let coat = ground.painted(&results, "folder", &plain(), "coat").unwrap();
    assert!(apart(&coat, &[0.5 + 0.5 * 0.8 * (0.5 * 1.0 - 0.5)]) < 1e-6, "{coat:?}");
    assert_eq!(ground.painted(&results, "folder", &plain(), "roughness"), None);

    // off, what it holds goes with it, also when nothing lies below
    let mut off = scene.nodes().get("folder").unwrap().as_ref().clone();
    off.put("flags", Value::read(r#"{"bypass": true}"#).unwrap());
    scene.set_node("folder", off);
    let results = ground.works.work(&scene, ["folder"]);
    assert!(matches!(given(&results, "folder"), Data::Nothing));
}

/// The same places in meters have the same paint on an object that was turned and made longer: it goes along, and a spot keeps its size.
#[test]
fn paint_keeps_real_sizes_and_turns_with_the_object() {
    let places: Vec<[f64; 3]> = (0..20)
        .map(|i| [0, 1, 2].map(|k| f64::from((i * (7 + 4 * k) + k) % 23) / 23.0 - 0.4))
        .collect();
    let ways: Vec<[f64; 3]> = places
        .iter()
        .map(|p| {
            let long = p.iter().map(|x| x * x).sum::<f64>().sqrt();
            p.map(|x| x / long)
        })
        .collect();
    let flat = |all: &[[f64; 3]]| all.iter().flatten().map(|x| *x as f32).collect::<Vec<f32>>();
    let turn = |v: &[f64; 3]| [-v[1], v[0], v[2]]; // a quarter around z
    let turned = |all: &[[f64; 3]]| all.iter().map(turn).collect::<Vec<_>>();
    let still = Ground::new(vec![("P", 3, flat(&places)), ("N", 3, flat(&ways))]);
    let size = [2.0, 0.5, 4.0];
    let own: Vec<[f64; 3]> = places.iter().map(|p| std::array::from_fn(|k| p[k] / size[k])).collect();
    let row = |row: [f64; 3]| flat(&vec![row; places.len()]);
    let moved = Ground::new(vec![
        ("P", 3, flat(&turned(&places))),
        ("N", 3, flat(&turned(&ways))),
        ("obj_own", 3, flat(&own)),
        ("obj_x", 3, row([0.0, 1.0 / size[0], 0.0])),
        ("obj_y", 3, row([-1.0 / size[1], 0.0, 0.0])),
        ("obj_z", 3, row([0.0, 0.0, 1.0 / size[2]])),
        ("obj_back_x", 3, row([0.0, -size[1], 0.0])),
        ("obj_back_y", 3, row([size[0], 0.0, 0.0])),
        ("obj_back_z", 3, row([0.0, 0.0, size[2]])),
    ]);

    let mut scene = Scene::new();
    node(
        &mut scene,
        "drips",
        "mask_drips",
        [("length", 0.4.into()), ("width", 0.1.into()), ("amount", 1.0.into())],
    );
    node(&mut scene, "bump", "tex_bump", [("scale", 0.2.into())]);
    node(&mut scene, "warp", "tex_warp", [("amount", 0.1.into())]);
    node(&mut scene, "marks", "tex_grooves", [("pitch", 0.1.into())]);
    node(&mut scene, "fill", "paint_fill", []);
    for (from, to) in [
        ("drips.mask", "mask"),
        ("bump.texture", "normal"),
        ("marks.texture", "tangent"),
        ("warp.texture", "roughness"),
    ] {
        wire(&mut scene, from, &format!("fill.{to}"));
    }
    wire(&mut scene, "marks.texture", "warp.a");
    let paint = |ground: &Ground, channel| {
        let results = ground.works.work(&scene, ["fill"]);
        ground.painted(&results, "fill", &plain(), channel).unwrap()
    };
    for channel in ["albedo", "roughness", "normal"] {
        let (a, mut b) = (paint(&still, channel), paint(&moved, channel));
        if channel == "normal" {
            let back = b.as_chunks::<3>().0.iter().flat_map(|v| [v[1], -v[0], v[2]]);
            b = back.collect();
        }
        let under = still.numbers(&plain()[CHANNELS.iter().position(|c| *c == channel).unwrap()]);
        assert!(apart(&a, &under) > 0.05, "nothing of {channel} is painted");
        assert!(apart(&a, &b) < 1e-3, "{channel} is {} off", apart(&a, &b));
    }
}

#[test]
fn a_picture_lies_on_every_side() {
    // four squares: red, green over blue, white. The numbers of the red are half of what a screen has at most
    let ground = Ground::new(vec![
        ("P", 3, vec![0.5, 1.5, 9.0, 9.0, 0.5, 1.5, 1.5, 9.0, 0.5]),
        ("N", 3, vec![0.0, 0.0, 1.0, -1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
    ]);
    let file = ground.works.folder.join("squares.png");
    let mut dots = image::RgbaImage::new(2, 2);
    let colors = [[128, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 0]];
    for (i, color) in colors.into_iter().enumerate() {
        dots.put_pixel(i as u32 % 2, i as u32 / 2, image::Rgba(color));
    }
    dots.save(&file).unwrap();
    let mut scene = Scene::new();
    let path = file.to_str().unwrap().into();
    node(
        &mut scene,
        "picture",
        "tex_image",
        [
            ("image", path),
            ("scale", 2.0.into()),
            ("low", 1.0.into()),
            ("high", 3.0.into()),
        ],
    );
    node(&mut scene, "fill", "paint_fill", []);
    wire(&mut scene, "picture.texture", "fill.albedo");
    wire(&mut scene, "picture.texture", "fill.height");
    let results = ground.works.work(&scene, ["fill"]);
    let half = 0.215_860_5; // of the light of a screen, for 128 of 255
    let color = ground.painted(&results, "fill", &plain(), "albedo").unwrap();
    let want = [half, 0.0, 0.0, half, 0.0, 0.0, UNDER[0], UNDER[1], UNDER[2]];
    assert!(apart(&color, &want) < 1e-5, "{color:?}");
    // half of blue over the hole is blue that covers half, whatever color hides in the hole
    let mut over = scene.clone();
    node(&mut over, "blue", "tex_value", [("value", [0.0, 0.0, 1.0].into())]);
    node(&mut over, "both", "tex_blend", [("factor", 0.5.into())]);
    node(&mut over, "over", "paint_fill", []);
    for (from, to) in [("picture", "both.a"), ("blue", "both.b"), ("both", "over.albedo")] {
        wire(&mut over, &format!("{from}.texture"), to);
    }
    let made = ground.works.work(&over, ["over"]);
    let color = ground.painted(&made, "over", &plain(), "albedo").unwrap();
    let want = [UNDER[0] / 2.0, UNDER[1] / 2.0, UNDER[2] / 2.0 + 0.5];
    assert!(apart(&color[6..], &want) < 1e-5, "{color:?}");
    // a number is no color: half is half
    let height = ground.painted(&results, "fill", &plain(), "height").unwrap();
    let half = 1.0 + 2.0 * 128.0 / 255.0;
    assert!(apart(&height, &[half, half, 0.5]) < 1e-5, "{height:?}");
}

/// A Warp moves the edge of what is below it too: the same in a folder that lets its layers through and in one that is blended as one layer.
#[test]
fn a_warp_moves_the_edges_as_well() {
    let places: Vec<f32> = (0..300)
        .map(|i| (i * (7 + 4 * (i % 3)) % 97) as f32 / 97.0 - 0.45)
        .collect();
    let up = [0.0, 0.6, 0.8].repeat(100);
    let ground = Ground::new(vec![("P", 3, places), ("N", 3, up)]);
    let mut scene = Scene::new();
    node(
        &mut scene,
        "ball",
        "mask_region",
        [
            ("shape", "ball".into()),
            ("radius", 0.3.into()),
            ("center", [0.0; 3].into()),
            ("falloff", 0.0.into()),
        ],
    );
    node(&mut scene, "red", "paint_fill", [("albedo", [0.9, 0.1, 0.1].into())]);
    let warp = [("filter", "warp".into()), ("push", 0.3.into()), ("scale", 0.3.into())];
    node(&mut scene, "warp", "paint_filter", warp.clone());
    wire(&mut scene, "ball.mask", "red.mask");
    wire(&mut scene, "red.layers", "warp.layers");
    // in a folder there is nothing that only bends, so Auto is Normal
    let auto = [("blend", "normal".into()), ("blends", r#"{"albedo": "auto"}"#.into())];
    node(&mut scene, "through", "paint_folder", []);
    node(&mut scene, "apart", "paint_folder", auto);
    ["through", "apart"]
        .iter()
        .for_each(|folder| wire(&mut scene, "warp.layers", &format!("{folder}.inside")));
    let results = ground.works.work(&scene, ["red", "through", "apart"]);
    let color = |of| ground.painted(&results, of, &plain(), "albedo").unwrap();
    assert!(apart(&color("through"), &color("apart")) < 1e-5);
    assert!(apart(&color("through"), &color("red")) > 0.1, "it moves nothing");

    // each one makes it twice as long
    for i in 0..20 {
        let of = [&warp[..], &[("strength", 0.9.into())]].concat();
        scene.set_node(&format!("m{i}"), Node::new("mask_filter", set(&of), [0.0; 2]));
        let before = if i == 0 { "ball".into() } else { format!("m{}", i - 1) };
        wire(&mut scene, &format!("{before}.mask"), &format!("m{i}.mask"));
    }
    let results = ground.works.work(&scene, ["m5", "m19"]);
    given(&results, "m5");
    assert!(format!("{:?}", results.all[&want("m19")].wrong).contains("Waits"));
}

/// Each Blur reads what strokes leave 16 times more. Five once took all memory, as strokes weren't counted.
#[test]
fn many_blurs_over_strokes_are_refused() {
    let ground = one_place();
    let mut scene = Scene::new();
    let mut brush = Brush::default();
    let red = set(&[("albedo", [0.9, 0.1, 0.1].into())]);
    brush.set("paint", Value::Map(red)).unwrap();
    let mut stroke = Stroke::new(brush);
    stroke.points.push(Point {
        at: [0.0; 3],
        out: [0.0, 0.0, 1.0],
        radius: 0.1,
        apart: 0.02,
        pressure: 1.0,
        tilt: [0.0; 2],
        turn: 0.0,
        time: 0.0,
    });
    let text = Value::Map(stroke.write()).write_short();
    let strokes = Value::Map(set(&[("one", text.as_str().into())]));
    node(&mut scene, "b0", "paint_strokes", [("strokes", strokes)]);
    for i in 1..=5 {
        node(
            &mut scene,
            &format!("b{i}"),
            "paint_filter",
            [("filter", "blur".into())],
        );
        wire(&mut scene, &format!("b{}.layers", i - 1), &format!("b{i}.layers"));
    }
    let results = ground.works.work(&scene, ["b1", "b3", "b5"]);
    given(&results, "b1");
    for refused in ["b3", "b5"] {
        let why = format!("{:?}", results.all[&want(refused)].wrong);
        assert!(
            why.contains("Too many of Blur") || why.contains("Waits"),
            "{refused}: {why}"
        );
    }
}

/// A shape goes on without paint that can't be made.
#[test]
fn a_shape_goes_on_without_its_paint() {
    let ground = one_place();
    let mut scene = Scene::new();
    node(&mut scene, "ball", "field_sphere", []);
    node(&mut scene, "data", "tex_data", []);
    node(&mut scene, "red", "paint_fill", []);
    node(&mut scene, "painted", "field_paint", []);
    wire(&mut scene, "ball.field", "painted.field");
    wire(&mut scene, "data.texture", "red.albedo");
    wire(&mut scene, "red.layers", "painted.layers");
    let results = ground.works.work(&scene, ["red", "painted"]);
    assert!(results.all[&want("red")].wrong.is_some());
    let Data::Field(shape) = given(&results, "painted") else {
        panic!()
    };
    assert!(shape.partly);
}
