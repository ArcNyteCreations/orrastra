// SPDX-License-Identifier: GPL-3.0-or-later
//! Cameras made of nodes, against what the old app answered (`tests/old-app/cameras.py`).

mod works;

use orrastra_geometry::vector::{dot, long};
use orrastra_jobs::Urgency;
use orrastra_nodes::camera::{Around, READY_SHOTS, Shot, cameras, carried, cuts, in_use};
use orrastra_nodes::{Data, Time};
use orrastra_scene::{Action, Map, Node, Object, Scene, Value};
use works::{Works, want, wire};

fn lines() -> Vec<Map> {
    let text = std::fs::read_to_string("../../tests/old-app/answers/cameras.jsonl").unwrap();
    let read = |line| Value::read(line).unwrap().map().unwrap().clone();
    text.lines().map(read).collect()
}

fn list<'a>(all: &'a Map, name: &str) -> &'a [Value] {
    all.get(name).and_then(Value::list).unwrap_or_default()
}

fn numbers<const N: usize>(all: &Map, name: &str) -> [f64; N] {
    all.get(name).unwrap().numbers().unwrap()
}

/// Goes evenly from one to the next.
fn keyed(all: &[(f64, f64)]) -> Value {
    let key = |(frame, value): &(f64, f64)| Value::List([(*frame).into(), (*value).into(), "linear".into()].into());
    Value::List(all.iter().map(key).collect())
}

fn scene_of(case: &Map) -> Scene {
    let mut scene = Scene::new();
    let [width, height, pixel] = numbers(case, "picture");
    let mut render = scene.top("render").unwrap().map().unwrap().clone();
    let mut options = render.map("options").unwrap().clone();
    options.set("pixel_aspect", pixel.into());
    render.set("width", width.into());
    render.set("height", height.into());
    render.set("options", Value::Map(options));
    scene.set_top("render", Value::Map(render));

    let mut own = Map::default();
    let mut last = None;
    for (i, one) in list(case, "nodes").iter().enumerate() {
        let one = one.map().unwrap();
        let (kind, settings) = (one.text("type").unwrap(), one.map("params").unwrap());
        if &**kind == "camera_output" {
            own = settings.clone();
            continue;
        }
        let name = format!("n{i}");
        let mut node = Node::new(kind, settings.clone(), [0.0; 2]);
        if let Some(keys) = one.map("keys") {
            let mut action = Action::new("Keys");
            for (channel, keys) in keys.iter() {
                action.set_channel(channel, Some(keys.clone()));
            }
            scene.set_action(&name, Some(action));
            node.set_all("action", (&*name).into());
        }
        scene.set_node(&name, node);
        if let Some(last) = last {
            wire(&mut scene, &format!("{last}.camera"), &format!("{name}.camera"));
        }
        if let Some(track) = case.map("track").filter(|_| &**kind == "camera_rig") {
            let track = Node::new(
                track.text("type").unwrap(),
                track.map("params").unwrap().clone(),
                [0.0; 2],
            );
            scene.set_node("track", track);
            wire(&mut scene, "track.geometry", &format!("{name}.track"));
        }
        last = Some(name);
    }
    scene.set_node("camera", Node::new("camera_output", own, [0.0; 2]));
    wire(&mut scene, &format!("{}.camera", last.unwrap()), "camera.camera");

    let mover = list(case, "mover");
    if !mover.is_empty() {
        let mut action = Action::new("Goes");
        for k in 0..3 {
            let key = |key: &Value| {
                let [frame, place] = key.list().unwrap() else { panic!() };
                (frame.number().unwrap(), place.numbers::<3>().unwrap()[k])
            };
            let keys: Vec<_> = mover.iter().map(key).collect();
            action.set_channel(&format!("location.{}", ["x", "y", "z"][k]), Some(keyed(&keys)));
        }
        scene.set_action("goes", Some(action));
        let mut object = Object::new("mover", None);
        object.set("action", "goes".into());
        scene.set_object("one", object);
    }
    scene
}

fn shot(works: &Works, scene: &Scene, frame: f64) -> Result<Shot, String> {
    shot_of(works, scene, "camera", frame)
}

fn shot_of(works: &Works, scene: &Scene, camera: &str, frame: f64) -> Result<Shot, String> {
    let time = Time { frame, fps: 24.0 };
    let results = works.ask_at(scene, time, vec![want(camera)], Urgency::View);
    match results.all[&want(camera)].data.as_deref() {
        Some([Data::CameraPath(path)]) if path.notes.is_empty() => Ok(path.at(frame)),
        Some([Data::CameraPath(path)]) => Err(path.notes.join(", ")),
        _ => Err(format!("{:?}", results.wrong)),
    }
}

fn same(name: &str, ours: &[f64], theirs: &[f64], off: f64) -> Result<(), String> {
    let near = |(a, b): (&f64, &f64)| (a - b).abs() <= off * b.abs().max(1.0);
    match ours.len() == theirs.len() && ours.iter().zip(theirs).all(near) {
        true => Ok(()),
        false => Err(format!("{name} is {ours:?}, not {theirs:?}")),
    }
}

fn as_theirs(shot: &Shot, theirs: &Map, off: f64) -> Result<(), String> {
    let vector = |name| numbers::<3>(theirs, name);
    same("eye", &shot.eye, &vector("eye"), off)?;
    same("target", &shot.target, &vector("target"), off)?;
    same("up", &shot.up, &vector("up"), off)?;
    same(
        "fov",
        &[shot.angle],
        &[theirs.get("fov").unwrap().number().unwrap()],
        off,
    )?;
    let size = theirs.get("size").map(|s| s.numbers::<2>().unwrap());
    if shot.size.map(|s| s.map(f64::from)) != size {
        return Err(format!("size is {:?}, not {size:?}", shot.size));
    }
    let lens = theirs.map("lens").cloned().unwrap_or_default();
    let lens = orrastra_nodes::camera::Lens::of(lens.iter());
    for (id, _) in lens.all().iter().chain(shot.lens.all().iter()) {
        match (shot.lens.get(id).number(), lens.get(id).number()) {
            (Some(a), Some(b)) => same(id, &[a], &[b], off)?,
            _ if shot.lens.get(id) == lens.get(id) => {}
            _ => return Err(format!("{id} is {:?}, not {:?}", shot.lens.get(id), lens.get(id))),
        }
    }
    Ok(())
}

#[test]
fn a_camera_is_where_the_old_app_had_it() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut wrong = vec![];
    let mut many = 0;
    for case in lines().iter().filter(|line| line.text("case").is_some()) {
        let scene = scene_of(case);
        // the points of a track are kept in 32 bits, all else is as exact as the answers are written
        let off = if case.map("track").is_some() { 1e-6 } else { 1e-8 };
        for (frame, theirs) in case.map("at").unwrap().iter() {
            many += 1;
            let ours = shot(&works, &scene, frame.parse().unwrap());
            if let Err(why) = ours.and_then(|ours| as_theirs(&ours, theirs.map().unwrap(), off)) {
                wrong.push(format!("{} at {frame}: {why}", case.text("case").unwrap()));
            }
        }
    }
    assert!(many > 600);
    assert!(wrong.is_empty(), "{} of {many}:\n{}", wrong.len(), wrong.join("\n"));
}

/// The wider side for "auto", as in Blender.
#[test]
fn another_size_of_the_picture_keeps_what_the_fit_says() {
    let works = Works::new(2, 1 << 30, &[]);
    for fit in ["auto", "horizontal", "vertical"] {
        let kept = [[1920.0, 1080.0], [1080.0, 1920.0], [1000.0, 1000.0], [4096.0, 858.0]].map(|[wide, high]| {
            let body = format!(r#"{{"type":"camera_body","params":{{"sensor_fit":"{fit}"}}}}"#);
            let case = format!(r#"{{"nodes":[{body}],"picture":[{wide},{high},1.0]}}"#);
            let scene = scene_of(Value::read(&case).unwrap().map().unwrap());
            let up = (0.5 * shot(&works, &scene, 0.0).unwrap().angle).to_radians().tan();
            let along = up * wide / high;
            match fit {
                "auto" => along.max(up),
                "horizontal" => along,
                _ => up,
            }
        });
        let sensor = if fit == "vertical" { 24.0 } else { 36.0 };
        same(fit, &kept, &[0.5 * sensor / 50.0; 4], 1e-9).unwrap();
    }
}

fn set(scene: &mut Scene, node: &str, setting: &str, value: Value) {
    let mut changed = (**scene.nodes().get(node).unwrap()).clone();
    changed.set(setting, value);
    scene.set_node(node, changed);
}

/// What it shows is worked out anew when anything it goes by changes: a node behind another camera's end, a followed object, a cut.
#[test]
fn a_camera_goes_with_the_scene() {
    let works = Works::new(2, 1 << 30, &[]);
    let line = |name: &str| {
        lines()
            .into_iter()
            .find(|l| l.text("case").is_some_and(|c| **c == *name))
            .unwrap()
    };
    let mut scene = scene_of(&line("tripod after the mover"));
    let first = shot(&works, &scene, 24.0).unwrap();
    assert!((first.eye[0] - 2.0).abs() < 1e-9);

    let mut mover = (**scene.objects().get("one").unwrap()).clone();
    mover.take("action");
    mover.set("location", [1.0, 0.0, 0.0].into());
    scene.set_object("one", mover);
    assert_eq!(
        shot(&works, &scene, 24.0).unwrap().eye,
        [0.0, -6.0, 1.6],
        "it stands still now"
    );

    // a second camera goes on where the first one ends
    let roll = [("move", "roll".into()), ("amount", 30.0.into()), ("length", 0.0.into())];
    works::node(&mut scene, "more", "camera_move", roll);
    works::node(&mut scene, "second", "camera_output", [("name", "Second".into())]);
    wire(&mut scene, "camera.camera", "more.camera");
    wire(&mut scene, "more.camera", "second.camera");
    works::node(&mut scene, "seen", "scene_camera", []);
    let eye_and_up = |scene: &Scene, frame: f64| {
        let time = Time { frame, fps: 24.0 };
        let results = works.ask_at(scene, time, vec![want("seen")], Urgency::View);
        let Some([Data::Matrix(place), ..]) = results.all[&want("seen")].data.as_deref() else {
            panic!("{:?}", results.wrong)
        };
        [3, 1].map(|k| place[0][k].everywhere().unwrap()[0])
    };
    let mut render = scene.top("render").unwrap().map().unwrap().clone();
    render.set("active_camera", "camera".into());
    scene.set_top("render", Value::Map(render));
    assert_eq!(eye_and_up(&scene, 30.0), [0.0, 0.0]);
    let cut = r#"[{"frame":20,"name":"Second","note":""}]"#;
    scene.set_top("markers", Value::read(cut).unwrap());
    assert!(
        (eye_and_up(&scene, 30.0)[1] + 0.5).abs() < 1e-6,
        "rolled by 30 degrees after the cut"
    );
    assert_eq!(eye_and_up(&scene, 10.0)[1], 0.0, "not before it");
    set(&mut scene, "n0", "position", [3.0, -6.0, 1.6].into());
    assert_eq!(eye_and_up(&scene, 30.0)[0], 3.0);

    // what it hangs on takes it along
    let mut object = Object::new("Second", Some("second"));
    object.set("location", [0.0, 0.0, 5.0].into());
    scene.set_object("holds", object);
    let time = Time { frame: 30.0, fps: 24.0 };
    let by = carried(&scene, "second", time);
    assert_eq!(shot(&works, &scene, 30.0).unwrap().carried(&by).eye, [3.0, -6.0, 6.6]);

    // and it still sees what it follows where that is
    let line = lines()
        .into_iter()
        .find(|line| line.text("case").is_some_and(|name| &**name == "focus on the mover"));
    let mut scene = scene_of(&line.unwrap());
    let mut object = Object::new("Camera", Some("camera"));
    object.set("location", [1.0, -2.0, 3.0].into());
    object.set("rotation", [0.0, 0.0, 20.0].into());
    scene.set_object("holds", object);
    let shot = shot(&works, &scene, 130.0).unwrap().carried(&carried(
        &scene,
        "camera",
        Time {
            frame: 130.0,
            fps: 24.0,
        },
    ));
    let to = |at: [f64; 3]| [0, 1, 2].map(|k| at[k] - shot.eye[k]);
    let (ahead, mover) = (to(shot.target), to([0.0, 4.0, 1.0]));
    let deep = dot(ahead, mover) / long(ahead);
    assert!((shot.lens.number("focus") - deep).abs() < 1e-6, "{shot:?}, not {deep}");
}

/// Also one that hangs on something.
#[test]
fn the_cameras_of_an_old_scene_open_with_their_numbers() {
    let works = Works::new(2, 1 << 30, &[]);
    let line = lines().into_iter().find(|line| line.get("scene").is_some()).unwrap();
    let text = std::fs::read_to_string("../../tests/old-app/scenes/cameras.orrun").unwrap();
    let scene = Scene::read(&text).unwrap();
    let known = cameras(&scene);
    for (frame, theirs) in line.map("cameras").unwrap().iter() {
        let (time, theirs) = (
            Time {
                frame: frame.parse().unwrap(),
                fps: 24.0,
            },
            theirs.map().unwrap(),
        );
        let used = in_use(&scene, time.frame).unwrap();
        let used = known.iter().find(|camera| *camera.id == used).unwrap();
        assert_eq!(used.name, theirs.text("in_use").unwrap());
        assert_eq!(cuts(&scene), [30.0]);
        let theirs = theirs.map("cameras").unwrap();
        assert_eq!(known.len(), theirs.len());
        for camera in &known {
            let ours = shot_of(&works, &scene, camera.id, time.frame).unwrap();
            let ours = ours.carried(&carried(&scene, camera.id, time));
            let theirs = theirs.map(camera.name).unwrap().map("at").unwrap();
            as_theirs(&ours, theirs, 1e-8).unwrap_or_else(|why| panic!("{} at {frame}: {why}", camera.name));
        }
        // picked and turned about where it stands
        let object = scene.objects().get(known[0].object.unwrap()).unwrap();
        assert_eq!(object.transform().origin, [1.0, -4.0, 2.0]);
    }

    // another object has the name of the camera's node: what it hangs on stays its own
    let named = r#""objects": {"camera_output1": {"node": "crate"}, "#;
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.replacen(r#""objects": { "crate_moves""#, &format!("{named} \"crate_moves\""), 1);
    let scene = Scene::read(&text).unwrap();
    let object = scene.objects().get("camera_output1").unwrap();
    assert_eq!(object.node().map(|n| &**n), Some("crate"));
    assert_eq!(object.parent().map(|p| &**p), Some("crate_moves"));
    assert_eq!(
        cameras(&scene).iter().filter(|c| c.object.is_some()).count(),
        known.len()
    );
}

#[test]
fn ready_shots_stand_where_the_old_app_put_them() {
    let mut wrong = vec![];
    for line in lines().iter().filter(|line| line.text("shot").is_some()) {
        let id = line.text("shot").unwrap();
        let shot = READY_SHOTS.iter().find(|shot| *shot.id == **id).unwrap();
        let subject = line.text("subject").unwrap();
        let round = Around {
            subject: (!subject.is_empty()).then(|| (&**subject).into()),
            center: numbers(line, "center"),
            size: numbers(line, "size"),
            aspect: line.get("aspect").unwrap().number().unwrap(),
        };
        let ours = shot.build(&round);
        for (ours, theirs) in ours.iter().zip(list(line, "nodes")) {
            let theirs = theirs.map().unwrap();
            let settings = theirs.map("params").unwrap();
            let mut same = *ours.0 == **theirs.text("type").unwrap() && ours.1.len() == settings.len();
            for (id, value) in settings.iter() {
                same &= ours
                    .1
                    .get(id)
                    .is_some_and(|ours| match (ours.numbers::<3>(), ours.number()) {
                        (Some(ours), _) => self::same(id, &ours, &value.numbers::<3>().unwrap(), 1.1e-3).is_ok(),
                        (_, Some(ours)) => self::same(id, &[ours], &[value.number().unwrap()], 1.1e-4).is_ok(),
                        _ => ours == value,
                    });
            }
            if !same {
                wrong.push(format!("{id}: {ours:?}, not {theirs:?}"));
            }
        }
        assert_eq!(ours.len(), list(line, "nodes").len(), "{id}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
