// SPDX-License-Identifier: GPL-3.0-or-later
//! A town of linked districts, as File > Town makes it: it is drawn, and one tree of one district can be changed in the town alone.
//! And the woods of File > Forest.

mod stage;

use orrastra_core::{Camera, Desk, Woods, forest, write_town};
use orrastra_gpu::Turns;
use orrastra_scene::{Node, Wire, open};
use orrastra_view::{Parts, Viewer};
use stage::{in_a_job, made, pixels, seen, with_looks};

#[test]
fn one_tree_of_a_linked_district_can_go() {
    let folder = tempfile::tempdir().unwrap();
    let [was, is] = ["was", "is"].map(|name| folder.path().join(name));
    std::fs::create_dir(&was).unwrap();
    let stopped = write_town(&was.join("town.orrastra"), 2, 16, |part| match part > 0.0 {
        true => anyhow::bail!("stopped"),
        false => Ok(()),
    });
    assert!(stopped.is_err() && std::fs::read_dir(&was).unwrap().next().is_none());
    write_town(&was.join("town.orrastra"), 2, 16, |_| Ok(())).unwrap();
    std::fs::rename(&was, &is).unwrap(); // a town goes elsewhere with its districts
    let file = is.join("town.orrastra");
    let mut town = open(&file, |_| Ok(())).unwrap();
    assert_eq!(town.objects().len(), 2);

    let desk = Desk::open(|| {});
    let card = stage::card();
    let mut turns = Turns::new(&card).unwrap();
    let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    let before = made(&desk, &town, &Parts::default()).0;
    assert_eq!(before.all.len(), 2);

    // from above, a district of 120 m: what a ray meets that lies in copies of copies is a tree
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (60.0, 1.5);
    camera.target = before.all[0].place.at;
    let object = before.all[0].object.clone();
    let (parts, id) = (before.clone(), object.clone());
    let (at, copy) = in_a_job(&desk, move |bench| {
        for i in 0..900 {
            let off = [f64::from(i % 30) - 15.0, f64::from(i / 30) - 15.0];
            let from = [camera.target[0] + off[0], camera.target[1] + off[1], 100.0];
            if let Some(copy) = parts.copy_at(&id, from, [0.0, 0.0, -1.0], [0.0; 2], bench)?
                && copy.len() == 2
            {
                return Ok((from, copy));
            }
        }
        anyhow::bail!("there is no tree")
    });
    let node = town.objects().get(&object).unwrap().node().unwrap().clone();
    let copy = format!("{}/{}", copy[0], copy[1]);
    let settings = [("copy".into(), (*copy).into()), ("hide".into(), true.into())];
    town.set_node(
        "without",
        Node::new("change_copy", settings.into_iter().collect(), [0.0; 2]),
    );
    town.add_wire(Wire::new(&node, "geometry", "without", "geometry"));
    let mut district = (**town.objects().get(&object).unwrap()).clone();
    district.set("node", "without".into());
    town.set_object(&object, district);
    let after = made(&desk, &town, &before).0;

    let size = [480, 270];
    let [was, is] = [&before, &after].map(|parts| pixels(1, &mut turns, &mut viewer, &seen(parts, &camera), size));
    let [x, y, _] = camera.place([at[0], at[1], 0.0]);
    let half = f64::from(size[1]) / 2.0;
    let tree = [f64::from(size[0]) / 2.0 + x * half, half - y * half];
    let (mut near, mut far) = (0, 0);
    for (i, (a, b)) in was.as_chunks::<4>().0.iter().zip(is.as_chunks::<4>().0).enumerate() {
        let (x, y) = (i % size[0] as usize, i / size[0] as usize);
        let off = (x as f64 - tree[0]).hypot(y as f64 - tree[1]);
        if a != b {
            *(if off < 40.0 { &mut near } else { &mut far }) += 1;
        }
    }
    assert!(
        near > 20 && far == 0,
        "{near} pixels of the tree and {far} others changed"
    );
    assert_eq!(card.mistakes(), 0);
}

/// Every node in them works, and twice as thick is about twice as many.
#[test]
fn woods_grow() {
    let desk = Desk::open(|| {});
    for woods in [Woods::River, Woods::Valley] {
        let many = [1.0, 2.0].map(|thick| {
            let scene = forest(woods, 60.0, thick);
            let parts = made(&desk, &scene, &Parts::default()).0;
            let (subject, wrong, results) = with_looks(&desk, &scene, &parts);
            assert!(
                wrong.is_empty() && results.wrong.is_empty(),
                "{wrong:?} {:?}",
                results.wrong
            );
            subject.things.len()
        });
        assert!(many[0] > 1000 && many[1] > many[0] * 3 / 2, "{woods:?}: {many:?}");
    }
    desk.close();
}
