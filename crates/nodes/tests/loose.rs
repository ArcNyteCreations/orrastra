// SPDX-License-Identifier: GPL-3.0-or-later
//! Solids in loose pieces: what comes apart, and that nothing of it is lost or there twice.

mod works;

use orrastra_field::Gauge;
use orrastra_nodes::{Data, Pieces, Room, loose};
use orrastra_scene::{Node, Scene, V3, Value, turned};
use works::{Works, node, want, wire};

/// The pieces of boxes with a middle, a size and a rotation, and how many of them have each of these places, which lie in a box.
fn parted(boxes: &[[V3; 3]], places: &[V3]) -> (Pieces, Vec<usize>) {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "all", "field_boolean", [("mode", "union".into())]);
    for (i, [center, size, rotation]) in boxes.iter().enumerate() {
        let name = format!("box{i}");
        let settings: [(&str, Value); 3] = [
            ("center", (*center).into()),
            ("size", (*size).into()),
            ("rotation", (*rotation).into()),
        ];
        let settings = settings.into_iter().map(|(name, value)| (name.into(), value));
        scene.set_node(&name, Node::new("field_box", settings.collect(), [0.0; 2]));
        wire(
            &mut scene,
            &format!("{name}.field"),
            if i == 0 { "all.a" } else { "all.b" },
        );
    }
    let results = works.work(&scene, ["all"]);
    let Data::Field(shape) = &results.all[&want("all")].data.as_ref().unwrap()[0] else {
        panic!("no solid")
    };
    let pieces = loose(shape, &works.bench()).unwrap();
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    let is_in = |room: &Room, p: V3| {
        let (turn, off) = (turned(room.rotation), orrastra_scene::minus(p, room.center));
        (0..3).all(|k| (0..3).map(|i| turn[i][k] * off[i]).sum::<f64>().abs() <= room.size[k] / 2.0)
    };
    let have = places.iter().map(|p| {
        assert!(probe.value(*p) < 0.0, "{p:?} is in none of the boxes");
        let of = |l: &&orrastra_nodes::Loose| is_in(&l.within, *p) && !l.without.iter().any(|room| is_in(room, *p));
        pieces.beside.iter().filter(of).count()
    });
    let have = have.collect();
    (pieces, have)
}

/// A speck that the cells miss stays with the largest piece; a thin bar that leans isn't broken into bits, and it says so.
#[test]
fn small_and_thin_things_are_not_lost() {
    let (one, two) = ([[0.0; 3], [1.0; 3], [0.0; 3]], [[5.0, 0.0, 0.0], [0.9; 3], [0.0; 3]]);
    let speck = [[2.5, 0.0, 0.0], [0.012; 3], [0.0; 3]];
    let (pieces, have) = parted(&[one, two, speck], &[one[0], two[0], speck[0]]);
    assert_eq!((pieces.beside.len(), pieces.caught, have), (1, 0, vec![0, 1, 0]));

    let bar = |thick: f64| [[2.0, 0.0, 0.0], [thick, thick, 1.0], [0.0, 30.0, 10.0]];
    let along = |far: f64| {
        let turn = turned([0.0, 30.0, 10.0]);
        std::array::from_fn(|i| [2.0, 0.0, 0.0][i] + turn[i][2] * far)
    };
    let places = [one[0], along(-0.4), along(0.0), along(0.33)];
    let (pieces, have) = parted(&[one, bar(0.004)], &places);
    assert!(pieces.beside.is_empty() && pieces.thin > 0, "{pieces:?}");
    assert_eq!(have, [0; 4]);
    // twice as thick as the finer cells it is a piece of its own
    let (pieces, have) = parted(&[one, bar(0.016)], &places);
    assert_eq!((pieces.beside.len(), pieces.thin, have), (1, 0, vec![0, 1, 1, 1]));
}
