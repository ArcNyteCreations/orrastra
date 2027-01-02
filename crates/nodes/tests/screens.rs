// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows and their parts look as in the old app, and show what goes on.

mod works;

use std::sync::Arc;

use orrastra_geometry::Geometry;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time};
use orrastra_scene::{Action, Map, Scene, Value};

use works::{Works, node, want, wire};

/// What comes out of a node, by its outputs.
fn made(works: &Works, scene: &Scene, name: &str, frame: f64) -> Vec<Arc<Geometry>> {
    let results = works.ask_at(scene, Time { frame, fps: 24.0 }, vec![want(name)], Urgency::View);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    let all = results.all[&want(name)].data.as_deref().unwrap();
    let geometry = |data: &Data| match data {
        Data::Geometry(geometry) => geometry.clone(),
        _ => panic!("no geometry"),
    };
    all.iter().map(geometry).collect()
}

fn rows<const N: usize>(of: &Geometry, name: &str) -> Vec<[f64; N]> {
    let all = of.points.get(name).unwrap().all::<f32>().unwrap();
    all.as_chunks::<N>().0.iter().map(|p| p.map(f64::from)).collect()
}

fn ends<const N: usize>(all: &[[f64; N]]) -> [[f64; N]; 2] {
    let with = |how: fn(f64, f64) -> f64, from: f64| {
        all.iter()
            .fold([from; N], |sum, p| std::array::from_fn(|k| how(sum[k], p[k])))
    };
    [with(f64::min, f64::MAX), with(f64::max, f64::MIN)]
}

/// How far from each other two boxes round all values are.
fn off<const N: usize>(ours: &Geometry, old: &Map, name: &str) -> f64 {
    let old = old.map(name).unwrap();
    let mut most = 0.0;
    for (ours, end) in ends(&rows::<N>(ours, name)).iter().zip(["min", "max"]) {
        let old: [f64; N] = old.get(end).unwrap().numbers().unwrap();
        most = ours.iter().zip(old).map(|(a, b)| (a - b).abs()).fold(most, f64::max);
    }
    most
}

#[test]
fn each_part_is_as_large_and_as_bright_as_in_the_old_app() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut wrong = vec![];
    for line in include_str!("../../../tests/old-app/answers/node-results.jsonl").lines() {
        let Value::Map(line) = Value::read(line).unwrap() else {
            panic!()
        };
        let kind = line.text("type").unwrap();
        if !kind.starts_with("window") {
            continue;
        }
        let mut scene = Scene::new();
        node(&mut scene, "it", kind, []);
        let ours = made(&works, &scene, "it", 0.0);
        for ((out, old), ours) in line.map("result").unwrap().iter().zip(ours) {
            let old = old.map().unwrap();
            let empty = old.map("counts").unwrap().get("point").unwrap().number() == Some(0.0);
            assert_eq!(ours.points.many() == 0, empty, "{kind} {out}");
            if empty {
                continue;
            }
            let old = old.map("attributes").unwrap().map("point").unwrap();
            let far = [
                off::<3>(&ours, old, "P"),
                off::<3>(&ours, old, "Cd"),
                off::<1>(&ours, old, "energy"),
            ];
            if far[0] > 1e-3 || far[1] > 1e-3 || far[2] > 1e-3 {
                wrong.push(format!("{kind} {out}: {far:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How far its points go to the left, down, to the right and up, as one who reads it sees them.
fn edges(of: &Geometry) -> [f64; 4] {
    let [low, high] = ends(&rows::<3>(of, "P"));
    [low[0], low[2], high[0], high[2]]
}

#[test]
fn a_window_lays_its_parts_out_in_its_own_width() {
    let works = Works::new(2, 1 << 30, &[]);
    let words = "The bridge is out, and the market opens in two days. Find another way across.";
    let size = |width: f64, turned: bool| {
        let mut scene = Scene::new();
        node(&mut scene, "words", "window_text", [("text", words.into())]);
        node(&mut scene, "bar", "window_bar", []);
        node(
            &mut scene,
            "moved",
            "transform_geometry",
            [("scale", [1.0, 1.0, 1.5].into())],
        );
        node(&mut scene, "it", "window", [("width", width.into())]);
        wire(&mut scene, "words.geometry", "it.items");
        wire(&mut scene, "bar.geometry", "moved.geometry");
        wire(
            &mut scene,
            if turned { "moved.geometry" } else { "bar.geometry" },
            "it.items",
        );
        let all = made(&works, &scene, "it", 0.0);
        let [frame, text] = [edges(&all[2]), edges(&all[4])];
        assert!((frame[2] - frame[0] - width).abs() < 0.02 * width, "{frame:?}");
        let inside = text[0] > frame[0] && text[1] > frame[1] && text[2] < frame[2] && text[3] < frame[3];
        assert!(inside, "{text:?} in {frame:?}");
        // what another node changed stands in the window as it is, and lights up as the part it was
        assert_eq!(all[5].points.many() > 0, turned);
        frame[3] - frame[1]
    };
    let wide = size(1.2, false);
    assert!(size(0.5, false) > 1.3 * wide, "the lines break");
    size(1.2, true);
}

#[test]
fn a_window_opens_and_closes_in_each_way() {
    let works = Works::new(2, 1 << 30, &[]);
    // how much light there is of the panel and of the text
    let light = |opening: &str, frame: f64| {
        let mut scene = Scene::new();
        node(&mut scene, "words", "window_text", [("text", "It opens".into())]);
        let settings = [
            ("opening", opening.into()),
            ("start", 24.0.into()),
            ("close", 120.0.into()),
        ];
        node(&mut scene, "it", "window", settings);
        wire(&mut scene, "words.geometry", "it.items");
        let all = made(&works, &scene, "it", frame);
        [0, 4].map(|sheet: usize| {
            if all[sheet].points.many() == 0 {
                return 0.0;
            }
            let (p, level) = (rows::<3>(&all[sheet], "P"), rows::<1>(&all[sheet], "energy"));
            let corners = all[sheet].build.point.all::<i64>().unwrap();
            let starts = all[sheet].starts().unwrap();
            (0..all[sheet].faces.many() as usize)
                .map(|face| {
                    let of: Vec<usize> = corners[starts[face] as usize..starts[face + 1] as usize]
                        .iter()
                        .map(|c| *c as usize)
                        .collect();
                    let own = of.iter().map(|c| level[*c][0]).sum::<f64>() / of.len() as f64;
                    let area: f64 = (1..of.len() - 1)
                        .map(|k| {
                            let [a, b, c] = [p[of[0]], p[of[k]], p[of[k + 1]]];
                            0.5 * ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])).abs()
                        })
                        .sum();
                    own * area
                })
                .sum::<f64>()
        })
    };
    for opening in ["unfold", "roll down", "grow", "fade", "scan", "tiles", "glitch"] {
        let [before, during, open, closed] = [20.0, 29.0, 100.0, 140.0].map(|frame| light(opening, frame));
        assert_eq!((before, closed), ([0.0; 2], [0.0; 2]), "{opening}");
        assert!(open[0] > 0.0 && open[1] > 0.0, "{opening}");
        assert!(
            during[0] > 0.0 && during[0] < 0.99 * open[0],
            "{opening}: {during:?} of {open:?}"
        );
        assert!(during[1] < open[1], "{opening}: {during:?} of {open:?}");
    }
}

#[test]
fn a_graph_shows_what_its_value_was() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    let settings = [
        ("signal", "steady".into()),
        ("label", "".into()),
        ("least", 0.0.into()),
        ("most", 10.0.into()),
        ("span", 4.0.into()),
    ];
    node(&mut scene, "it", "window_graph", settings);
    let mut action = Action::new("Keys");
    let keys = r#"{"keys": [[0, 1], [95, 1], [96, 9]]}"#;
    action.set_channel("value", Some(Value::read(keys).unwrap()));
    scene.set_action("keys", Some(action));
    let mut keyed = (**scene.nodes().get("it").unwrap()).clone();
    keyed.put("action", "keys".into());
    scene.set_node("it", keyed);
    // at 6 s it shows from 2 s to 6 s, and the value rose at 4 s
    let all = made(&works, &scene, "it", 144.0);
    let line = rows::<3>(&all[0], "P");
    let [low, high] = ends(&line);
    let middle = |from: f64, to: f64| {
        let part = |k: usize, much: f64| low[k] + much * (high[k] - low[k]);
        let some: Vec<f64> = line
            .iter()
            .filter(|p| p[0] > part(0, from) && p[0] < part(0, to))
            .map(|p| p[1])
            .collect();
        assert!(!some.is_empty());
        (some.iter().sum::<f64>() / some.len() as f64 - low[1]) / (high[1] - low[1])
    };
    assert!(
        middle(0.05, 0.45) < 0.3 && middle(0.55, 0.9) > 0.7,
        "{} {}",
        middle(0.05, 0.45),
        middle(0.55, 0.9)
    );
}
