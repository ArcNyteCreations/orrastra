// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts, in the real Python. Set `ORRASTRA_PYTHON` where `python3` (Windows: `python`) is not in the path.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, LineKind, Stage, Start, Who};
use orrastra_scene::{Time, Value};

/// Runs a script to its end, and gives what it printed and why it failed.
fn run(desk: &Desk, code: &str) -> String {
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    ended(desk);
    printed(desk)
}

fn ended(desk: &Desk) {
    let began = Instant::now();
    while desk.behind() || desk.python().running().is_some() {
        assert!(began.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What the last script printed.
fn printed(desk: &Desk) -> String {
    let (log, _) = desk.python().log();
    let from = log.iter().rposition(|l| l.kind == LineKind::Begin).map_or(0, |i| i + 1);
    let said = log[from..].iter().filter(|l| l.kind != LineKind::Note);
    said.map(|l| &*l.text).collect::<Vec<_>>().join("\n").trim_end().into()
}

/// Waits for the script to print something.
fn speaks(desk: &Desk) {
    let began = Instant::now();
    while !desk
        .python()
        .log()
        .0
        .last()
        .is_some_and(|l| l.kind == LineKind::Printed)
    {
        assert!(began.elapsed() < Duration::from_secs(10), "it says nothing");
    }
}

/// What is made of steel weighs as steel, in the size it has in the scene, and what can't be weighed says why.
#[test]
fn a_script_weighs_things() {
    let desk = Desk::open(|| {});
    let said = run(
        &desk,
        "cube, other, empty = app.add_cube(), app.add_cube(), app.add_empty()\n\
         steel = app.new_material(objects=[cube], stuff='steel')\n\
         app.set_object_param(object=cube, param='scale', value=[0.5, 1, -1])\n\
         app.set_material_param(material=steel, param=['principled.roughness', 'note'], value=[0.1, 'cold'])\n\
         w = app.weigh(objects=[cube, other, empty])\n\
         size = app.measure(objects=[other])['objects'][0]['size']\n\
         room = size[0] * size[1] * size[2]\n\
         print([round(o.get('kg', -1) / room) for o in w['objects']], w['objects'][2]['why'], round(w['kg'] / room))\n\
         print(app.list_materials()[steel]['look']['principled']['roughness'], app.list_materials()[steel]['objects'])",
    );
    assert_eq!(said, "[3925, 1050, -1] It has no shape 4975\n0.1 1");
}

/// What it changed itself is in the render, and it hears why one can't be. The process that would make the picture ends at once here.
#[test]
fn a_script_asks_for_renders() {
    let home = tempfile::tempdir().unwrap();
    let folders = Folders {
        person: home.path().join("person"),
        local: home.path().join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    let out = home.path().join("out_####.png");
    let said = run(
        &desk,
        &format!(
            "try:\n    app.render_final(frames='1-3')\nexcept Exception as e:\n    print('no' if 'camera' in str(e) else e)\n\
             app.create_camera()\n\
             app.render_final(frames='1-3', output={:?})\n\
             one = app.renders()[0]\n\
             app.pause_render(render=one['id'])\n\
             print(len(app.renders()), one['output'])",
            out.to_string_lossy()
        ),
    );
    assert_eq!(said, format!("no\n1 {}", out.display()));
    // a scene without a file has a place for them too, and the next one doesn't meet the last
    let said = run(
        &desk,
        "one = app.renders()[0]['id']\n\
         app.render_still()\n\
         new = next(r for r in app.renders() if r['id'] != one)\n\
         app.pause_render(render=new['id'])\n\
         print(new['output'])",
    );
    let place = PathBuf::from(&said);
    assert_eq!(
        place.parent(),
        Some(&*home.path().join("local/pictures/renders")),
        "{said}"
    );
    let name = place.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("untitled 2") && name.ends_with("_####.exr"), "{name}");
    // a script that is stopped takes what it was rendering with it
    let before: Vec<_> = desk.finals().iter().map(|f| f.of.id.clone()).collect();
    let code = "app.render_final(frames='1-3')\nprint('asked')\nwhile True: pass";
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    let until = |what: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !what() {
            assert!(began.elapsed() < Duration::from_secs(20), "{:?}", printed(&desk));
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    until(&|| printed(&desk).contains("asked"));
    desk.python().stop();
    let stops = || {
        desk.finals()
            .iter()
            .any(|f| !before.contains(&f.of.id) && f.now.stage == Stage::Stopped)
    };
    until(&stops);
    desk.close();
}

#[test]
fn a_script_is_one_step_and_a_broken_one_none() {
    let desk = Desk::open(|| {});
    let said = run(
        &desk,
        "ids = [app.add_cube() for i in range(3)]\n\
         app.move(objects=ids, by=[0, 0, 1])\n\
         all = app.get_objects(names=ids)\n\
         print([all[i]['label'] for i in ids], all[ids[0]]['location'], all[ids[0]]['world'][11])",
    );
    assert_eq!(said, "['Cube', 'Cube.001', 'Cube.002'] [0.0, 0.0, 1.5] 1.5");
    assert_eq!(*desk.history().done, [("Test".into(), Who::Script)]);
    assert_eq!(desk.now().scene.nodes().len(), 3);
    let said = run(&desk, "app.add_sphere()\napp.move(by='far')");
    assert_eq!(desk.python().mistake().unwrap().line, 2);
    assert!(said.contains("line 2") && said.contains("By takes 3 numbers"), "{said}");
    assert_eq!(
        desk.now().scene.nodes().len(),
        3,
        "a script that broke leaves nothing behind"
    );
    desk.run("undo", []);
    let began = Instant::now();
    while !desk.now().scene.nodes().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(5), "the whole script is one step");
    }
    desk.close();
}

/// The person goes on working while a script runs. Nothing of theirs may be taken for something of the script's.
#[test]
fn a_script_never_changes_what_the_person_added_meanwhile() {
    let desk = Desk::open(|| {});
    let meanwhile = |code: &str| {
        let nodes = desk.now().scene.nodes().len();
        desk.run("run_script", [("code", code.into())]);
        speaks(&desk);
        desk.run("add_sphere", []);
        while desk.now().scene.nodes().len() == nodes {}
        ended(&desk);
    };
    let radius = |name: &str| {
        let now = desk.now();
        let object = now.scene.objects().get(now.scene.called(name).next().unwrap()).unwrap();
        let node = now.scene.nodes().get(object.node().unwrap()).cloned().unwrap();
        node.setting("radius").and_then(orrastra_scene::Value::number).unwrap()
    };
    meanwhile(
        "import time\nn = app.add_sphere()\nprint(n)\ntime.sleep(.2)\n\
         app.set_node_param(node=n, param='radius', value=7.0)\napp.move(by=[1, 0, 0])",
    );
    assert_eq!(desk.now().scene.nodes().len(), 2);
    assert_eq!((radius("Sphere"), radius("Sphere.001")), (0.5, 7.0));
    // What it read is no longer true, so it does nothing, and says so.
    meanwhile("import time\nall = list(app.list_objects())\nprint(1)\ntime.sleep(.2)\napp.delete(objects=all)");
    assert_eq!(desk.now().scene.nodes().len(), 3);
    assert!(desk.notice().unwrap().text.contains("Run it again"));
    desk.close();
}

/// Scripts call other programs all the time.
#[test]
fn other_programs_and_odd_values_do_no_harm() {
    let desk = Desk::open(|| {});
    desk.run("stop_script", []); // nothing runs: nothing happens
    assert_eq!(run(&desk, "print('\\ud800')"), "?");
    desk.run("stop_script", []);
    let said = run(
        &desk,
        "import os, sys, subprocess, time\nos.system('echo one')\n\
         os.write(1, b'two\\r'); time.sleep(.1); os.write(1, b'\\n')\n\
         subprocess.run([sys.executable, '-c', 'print(\"three\")'])\ntime.sleep(.2)\napp.add_cube()",
    );
    assert_eq!(said, "one\ntwo\nthree");
    for bad in ["float('nan')", "10**400"] {
        let said = run(&desk, &format!("app.move(by=[{bad}, 0, 0])"));
        assert!(
            (said.contains("Infinity and nan") || said.contains("not a number")) && !said.contains("ended by itself"),
            "{said}"
        );
    }
    assert_eq!(desk.now().scene.nodes().len(), 1);
    // One that prints elsewhere is not in the way of the next.
    assert_eq!(
        run(&desk, "import sys\nsys.stdout = sys.stderr = None\napp.add_cube()"),
        ""
    );
    assert_eq!(run(&desk, "print('heard')"), "heard");
    assert_eq!(desk.now().scene.nodes().len(), 2);
    // One that won't be told, with a program of its own that would outlive it.
    let code = "import subprocess, sys\n\
                p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])\nprint(p.pid)\n\
                while True:\n  try:\n    while True: pass\n  except BaseException: pass";
    desk.run("run_script", [("code", code.into())]);
    speaks(&desk);
    desk.run("stop_script", []);
    let began = Instant::now();
    while desk.python().running().is_some() {
        assert!(began.elapsed() < Duration::from_secs(4), "it runs on");
    }
    assert_eq!(run(&desk, "print('still here')"), "still here");
    desk.close();
}

#[test]
fn any_script_can_be_stopped_and_work_goes_on() {
    let desk = Desk::open(|| {});
    let endless = [
        "while True: pass",
        "while True:\n  try:\n    while True: pass\n  except BaseException: pass", // won't be told
        "while True: print('more')",
        "while True: app.add_cube()",
    ];
    for code in endless {
        desk.run("run_script", [("code", code.into())]);
        std::thread::sleep(Duration::from_millis(400));
        let log = desk.python().log().0;
        assert!(desk.python().running().is_some(), "{code} ended: {:?}", log.last());
        // The scene goes on meanwhile.
        let (nodes, began) = (desk.now().scene.nodes().len(), Instant::now());
        desk.run("add_torus", []);
        while desk.now().scene.nodes().len() == nodes {
            assert!(
                began.elapsed() < Duration::from_millis(500),
                "{code}: the scene waits for the script"
            );
        }
        let began = Instant::now();
        desk.run("stop_script", []);
        while desk.python().running().is_some() {
            assert!(began.elapsed() < Duration::from_secs(4), "{code} runs on");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            desk.now().scene.nodes().len(),
            nodes + 1,
            "{code}: nothing of it is left"
        );
    }
    assert_eq!(run(&desk, "print('still here')"), "still here");
    let began = Instant::now();
    run(&desk, "for i in range(10000): app.get_picked()");
    println!("one call of a script takes {:?}", began.elapsed() / 10_000);
    desk.close();
}

/// Each of these would take the window or the PC along, if nobody held it.
#[test]
fn a_flood_and_a_glutton_end_with_a_plain_message() {
    let desk = Desk::open(|| {});
    let began = Instant::now();
    run(&desk, "for i in range(300000): print(i)\nprint('x' * 50_000_000)");
    let (log, left_out) = desk.python().log();
    println!("300,000 lines take {:?}", began.elapsed());
    assert!(log.len() == 5000 && left_out > 290_000, "{} {left_out}", log.len());
    assert!(log.iter().all(|l| l.text.len() < 13_000));
    assert!(log.iter().any(|l| l.text.ends_with("49,990,000 more letters")));

    desk.run("script_memory", [("limit", 0.5.into())]);
    let said = run(&desk, "all = []\nwhile True: all.append(bytearray(50_000_000))");
    assert!(
        said.contains("more memory than the 0.5 GB") || said.contains("ended by itself"),
        "{said}"
    );
    assert_eq!(run(&desk, "print('still here')"), "still here");

    let said = run(&desk, "app.set_custom(name='big', value='x' * 70_000_000)");
    assert!(said.contains("more than 64 MB at once"), "{said}");
    let said = run(&desk, "input('Name? ')");
    assert!(said.starts_with("input() can't ask anything here"), "{said}");
    desk.close();
}

/// A person who mistypes gets told what they meant, and a tool that did nothing says so.
#[test]
fn mistakes_are_answered_with_what_was_meant() {
    let desk = Desk::open(|| {});
    for (code, meant) in [
        ("app.add_cueb()", "There is no command add_cueb. Did you mean add_cube?"),
        (
            "app.add_cube()\napp.move(objects='Cub', by=[1, 0, 0])",
            "There is no object Cub. Did you mean Cube?",
        ),
        ("app.move(bye=[1, 0, 0])", "Move has no input bye. Did you mean by?"),
        (
            "app.move([1, 0, 0])",
            "Write the inputs with their names. app.help('move') lists them",
        ),
        (
            "n = app.add_cube()\napp.set_node_param(node=n, param='siez', value=1)",
            "no setting siez. Did you mean size?",
        ),
    ] {
        let said = run(&desk, code);
        assert!(said.lines().next().unwrap().contains(meant), "{code}: {said}");
    }
    run(&desk, "c = app.add_cube()\napp.move(objects=c, by=[0, 0, 0])");
    let (log, _) = desk.python().log();
    assert!(log.iter().any(|l| &*l.text == "app.move changed nothing"), "{log:?}");
    let said = run(&desk, "app.help('move')\nprint(app.version()['orrastra'])");
    assert!(
        said.contains("app.move(") && said.contains("by: 3 numbers in m"),
        "{said}"
    );
    desk.close();
}

/// Numbers of a big shape reach a script without going through the pipe. Every script that works on points waits for this.
#[test]
fn ten_million_points_are_there_at_once() {
    let desk = Desk::open(|| {});
    let said = run(
        &desk,
        "import time\n\
         g = app.add_node(type='grid')\n\
         app.set_node_param(node=g, param='rows', value=3200)\n\
         app.set_node_param(node=g, param='columns', value=3200)\n\
         print(app.list_data(node=g)['point']['count'])\n\
         start = time.perf_counter()\n\
         p = app.get_data(node=g)\n\
         took = time.perf_counter() - start\n\
         print(p.shape, p.format, p[0, 0] < 0 < p[10239999, 0])\n\
         print(took)",
    );
    println!("{said}");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines[1], "(10240000, 3) f True", "{said}");
    let most = if cfg!(debug_assertions) { 2.0 } else { 0.5 }; // 0.1 on a PC of its own; GitHub's share theirs
    assert!(lines[2].parse::<f64>().unwrap() < most, "{said}");
    let said = run(&desk, "c = app.add_cube()\napp.get_data(object=c, attribute='colour')");
    assert!(
        said.contains("without points") || said.contains("has no colour"),
        "{said}"
    );
    desk.close();
}

/// Things change by themselves over time. A script sees and changes them as they are at the frame that is shown, and does not go
/// on with numbers whose keys someone changed meanwhile.
#[test]
fn a_script_works_at_the_frame_that_is_shown() {
    let desk = Desk::open(|| {});
    desk.go_to(20.0);
    let said = run(
        &desk,
        "g = app.add_node(type='grid')\n\
         for frame, size in [(10, 1), (20, 4)]:\n    app.set_key(node=g, param='size', value=[size, 1, 1], frame=frame)\n\
         c = app.add_cube()\napp.insert_key(objects=c, frame=10)\napp.insert_key(objects=c)\napp.move(objects=c, by=[5, 0, 0])\n\
         wide = lambda **at: max(p[0] for p in app.get_data(node=g, **at).tolist())\n\
         print(app.get_frame(), wide(), wide(frame=10))\n\
         print([app.get_objects(names=[c], frame=f)[c]['world'][3] for f in (10, 20)])",
    );
    assert_eq!(said, "20.0 2.0 0.5\n[0.0, 5.0]");
    let grid = desk
        .now()
        .scene
        .nodes()
        .iter()
        .find(|(_, n)| &*n.kind == "grid")
        .unwrap()
        .0
        .clone();
    let code = "g = app.list_nodes(type='grid')[0]\napp.get_data(node=g)\nprint('read')\nimport time\ntime.sleep(0.5)\napp.add_cube()";
    let code = code.replace("app.list_nodes(type='grid')[0]", &format!("'{grid}'"));
    desk.run("run_script", [("code", (&*code).into())]);
    speaks(&desk);
    let key = [
        ("node", (&*grid).into()),
        ("param", "size".into()),
        ("value", [9.0, 1.0, 1.0].into()),
    ];
    desk.run("set_key", key);
    ended(&desk);
    let said = printed(&desk);
    assert!(said.contains("it had read what changed"), "{said}");
    desk.close();
}

/// A script can do what the person does with files, and only those files stay when it fails.
#[test]
fn a_script_opens_and_saves_scenes() {
    let folder = std::env::temp_dir().join(format!("orrastra-script-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("made.orrastra");
    let text = path.to_string_lossy().replace('\\', "/");
    let desk = Desk::open(|| {});
    run(&desk, &format!("app.add_cube()\napp.save_scene(path='{text}')"));
    let now = desk.now();
    assert_eq!((now.file.as_deref(), now.changed()), (Some(&*path), false));
    let said = run(&desk, "app.add_cube()\napp.undo()\napp.add_sphere()\napp.save()\n1 / 0");
    assert!(said.starts_with("ZeroDivisionError"), "{said}");
    let last = desk.python().log().0.last().unwrap().text.to_string();
    assert!(
        last.contains("The scene is as it was. It had saved") && last.contains("made.orrastra"),
        "{last}"
    );
    assert_eq!(desk.now().scene.objects().len(), 1);
    // opened from its folder, by its short name
    let said = run(
        &desk,
        "app.load_scene(path='made.orrastra')\nprint(len(app.list_objects()))",
    );
    assert_eq!(said, "2");
    let began = Instant::now();
    while desk.now().scene.objects().len() != 2 {
        assert!(began.elapsed() < Duration::from_secs(5), "it is not open");
    }
    assert!(!desk.now().changed());
    desk.run("add_cone", []);
    let said = run(&desk, "app.new_scene()");
    assert!(said.contains("changes that are not saved"), "{said}");
    desk.close();
    std::fs::remove_dir_all(folder).unwrap();
}

/// What the person did, taken from the history and run in an empty scene, makes the same scene.
#[test]
fn the_history_is_a_script_that_does_it_again() {
    let desk = Desk::open(|| {});
    let quiet = |desk: &Desk| while desk.behind() {};
    desk.run("add_cube", []);
    desk.run("move", [("by", [1.0, 2.0, 3.0].into())]);
    desk.run("new_collection", [("label", "Set".into())]);
    desk.run("color_collections", [("color", "Red".into())]);
    desk.run("add_sphere", []);
    desk.run("pick_collections", [("collections", Value::List([].into()))]);
    desk.run("duplicate", []);
    desk.run("rename", [("label", "Moon \"2\"".into())]);
    desk.run("select", [("objects", "Cube, Sphere".into())]);
    desk.run("move", [("by", [0.0, 0.0, 1.0].into())]);
    desk.run(
        "set_object_param",
        [
            ("object", "Cube".into()),
            ("param", "scale".into()),
            ("value", [2.0; 3].into()),
        ],
    );
    desk.go_to(10.0);
    desk.run("insert_key", []);
    desk.go_to(20.0);
    desk.run("move", [("by", [0.0, 7.0, 0.0].into())]);
    quiet(&desk);
    let now = desk.now();
    let code = orrastra_core::lines(&desk.history(), &now.scene).join("\n");
    println!("{code}");
    let other = Desk::open(|| {});
    assert_eq!(run(&other, &code), "", "{code}");
    let places = |desk: &Desk| -> Vec<_> {
        let scene = desk.now().scene.clone();
        let mut all: Vec<_> = scene
            .objects()
            .iter()
            .map(|(id, o)| {
                let within = o.all().get("collections").and_then(Value::list).map_or(0, <[_]>::len);
                let time = Time {
                    frame: 13.0,
                    ..Time::first(&scene)
                };
                let there = format!("{:?}", orrastra_nodes::places(&scene, time).world(id));
                (
                    scene.label(id).to_string(),
                    within,
                    format!("{:?}", o.transform()),
                    there,
                )
            })
            .collect();
        all.sort();
        all
    };
    assert_eq!(places(&other), places(&desk), "{code}");
    let set = |desk: &Desk| {
        let scene = desk.now().scene.clone();
        let (_, one) = scene.collections().iter().next().unwrap();
        (one.label().cloned(), one.color().cloned())
    };
    assert_eq!(set(&other), set(&desk), "{code}");
    desk.close();
    other.close();
}

#[test]
fn the_examples_run() {
    for (name, code) in orrastra_core::EXAMPLES {
        let desk = Desk::open(|| {});
        let said = run(&desk, code);
        assert!(desk.python().mistake().is_none(), "{name}: {said}");
        desk.close();
    }
}

/// Millions of numbers for each frame would fill the memory or the disk.
#[test]
fn numbers_a_script_has_read_do_not_stay() {
    let left = || {
        let of = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
        let all = of("/dev/shm".into()).chain(of(std::env::temp_dir()));
        all.filter(|f| f.file_name().to_string_lossy().starts_with("orrastra-data-"))
            .count()
    };
    let gone = || {
        let began = Instant::now(); // another test may be reading some just now
        while left() > 0 {
            assert!(began.elapsed() < Duration::from_secs(20), "{} are still there", left());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let desk = Desk::open(|| {});
    let read = "g = app.add_node(type='grid')\nold = app.get_data(node=g)\n\
                for i in range(20):\n    p = app.get_data(node=g)\n    assert p.tolist() == old.tolist()\n";
    assert_eq!(run(&desk, &format!("{read}print(len(old) > 3)")), "True");
    gone();
    desk.run(
        "run_script",
        [(
            "code",
            format!("{read}print(1)\nwhile True: app.get_data(node=g)")
                .as_str()
                .into(),
        )],
    );
    speaks(&desk);
    desk.run("stop_script", []);
    ended(&desk);
    gone();
    desk.close();
}
