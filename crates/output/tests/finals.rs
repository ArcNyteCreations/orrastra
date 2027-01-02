// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders into files as a person has them: asked for in one program, made by another, killed and gone on with.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use orrastra_core::{
    Allow, Desk, Eye, Final, FinalNow, Finals, Folders, RENDER, SIMULATE, Stage, Start, simulate_here,
};
use orrastra_output::{is_whole, render_here};
use orrastra_scene::{Map, Material, Name, Node, Object, SURFACE, Scene, Value, Wire, matter};
use orrastra_store::Shelf;

const EYE: Eye = Eye {
    at: [0.0, -4.0, 1.0],
    axes: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
    half: 0.4,
    flat: false,
};

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some(RENDER) => return render_here(),
        Some(SIMULATE) => return simulate_here(),
        _ => {}
    }
    // Without a card the driver takes up to a minute to make the engine's programs, and a few seconds when it doesn't improve them
    if std::env::var_os("GALLIVM_PERF").is_none_or(|v| v.is_empty()) {
        let mut again = Command::new(std::env::current_exe().unwrap());
        let did = again
            .args(std::env::args_os().skip(1))
            .env("GALLIVM_PERF", "nopt")
            .status();
        return if did.unwrap().success() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    // On Windows GitHub shares these tests between two machines
    let (mut only, mut skip) = (Vec::new(), Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match &*arg {
            "--skip" => skip.extend(args.next()),
            _ if arg.starts_with('-') => {}
            _ => only.push(arg),
        }
    }
    type Test = (&'static str, fn(&Path));
    let all: [Test; 13] = [
        ("cuts_and_takes", cameras),
        ("a_region_and_more_around", region),
        ("large_geometry_and_a_time_limit", large),
        ("the_window_goes_and_all_frames_come", window_goes),
        ("killed_again_and_again_it_comes_to_the_same_picture", killed),
        ("pause_stop_and_go_on", paused),
        (
            "a_window_opens_before_the_process_is_there",
            opens_before_it_holds_its_turn,
        ),
        ("broken_pictures_are_made_again", broken_pictures),
        ("a_simulation_is_waited_for", simulated),
        ("an_animation_is_steady_however_it_is_made", steady),
        ("its_grain_goes_and_stays_in_the_file", grain),
        ("what_moves_blurs", blurs),
        ("a_compositor_gets_its_passes", passes),
    ];
    // the programs for the card are made once: on a processor that takes longer than all the rest
    let programs = tempfile::tempdir().unwrap();
    let copy = |from: &Path, to: &Path| {
        for file in fs::read_dir(from).unwrap().flatten() {
            fs::copy(file.path(), to.join(file.file_name())).unwrap();
        }
    };
    let run = |&(name, test): &Test, keeps: bool| {
        let home = tempfile::tempdir().unwrap();
        let began = Instant::now();
        let local = home.path().join("local/programs");
        fs::create_dir_all(&local).unwrap();
        copy(programs.path(), &local);
        test(home.path());
        if keeps {
            copy(&local, programs.path());
        }
        println!("test {name} ... ok, {:.1} s", began.elapsed().as_secs_f32());
    };
    let is_in = |name: &str, all: &[String]| all.iter().any(|a| name.contains(&**a));
    let all: Vec<Test> = all
        .into_iter()
        .filter(|(name, _)| !is_in(name, &skip) && (only.is_empty() || is_in(name, &only)))
        .collect();
    // The first one makes the programs. Then two at a time: each renders in processes of its own, which keep about half of the
    // processor busy. A test that fails takes its thread with it, and `scope` fails the run.
    if let Some((first, rest)) = all.split_first() {
        run(first, true);
        let rest = Mutex::new(rest.iter());
        let next = || rest.lock().unwrap_or_else(PoisonError::into_inner).next();
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    while let Some(test) = next() {
                        run(test, false);
                    }
                });
            }
        });
    }
    ExitCode::SUCCESS
}

/// A ball on a box.
fn scene(settings: &[(&str, Value)]) -> Scene {
    let mut scene = Scene::new();
    let map = |all: &[(&str, Value)]| -> Map { all.iter().map(|(n, v)| ((*n).into(), v.clone())).collect() };
    scene.set_node(
        "ball",
        Node::new("field_sphere", map(&[("radius", 0.5.into())]), [0.0; 2]),
    );
    scene.set_node(
        "box",
        Node::new("field_box", map(&[("size", [3.0, 3.0, 0.5].into())]), [0.0; 2]),
    );
    for name in ["ball", "box"] {
        let mut object = Object::new(name, Some(name));
        if name == "ball" {
            object.set("location", [0.0, 0.0, 0.8].into());
        }
        scene.set_object(&Name::from(format!("object {name}")), object);
    }
    for (id, value) in settings {
        scene.set_render(id, value.clone());
    }
    scene
}

fn finals(home: &Path) -> Finals {
    Finals::new(home.join("local/renders"))
}

fn ask(home: &Path, id: &str, scene: &Scene, frames: &[i64], output: &str, every: f64) -> Finals {
    let finals = finals(home);
    let one = Final {
        every,
        ..asked(home, id, frames, output)
    };
    finals.add(&one, scene).unwrap();
    finals
}

fn asked(home: &Path, id: &str, frames: &[i64], output: &str) -> Final {
    Final {
        id: id.into(),
        title: "test".into(),
        home: None,
        beside: None,
        eye: Some(EYE),
        camera: None,
        frames: frames.into(),
        still: frames.len() == 1,
        output: home.join(output),
        renders: true,
        video: None,
        card: "".into(),
        limits: [1 << 30, 1 << 30],
        servers: Arc::new([]),
        scripts: ["Up".into()].into(),
        every: 0.0,
    }
}

fn start(finals: &Finals) -> Child {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.arg(RENDER).arg(finals.folder());
    command.stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap()
}

fn until(home: &Path, what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        // a slow PC without a card makes its programs for two minutes, and some of these wait for three processes
        assert!(
            began.elapsed() < Duration::from_secs(450),
            "{what} never came. {}",
            told(home)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// All there is to know about the finals, for when something went wrong.
fn told(home: &Path) -> String {
    let finals = finals(home);
    let one = |id: Arc<str>| {
        let log = fs::read_to_string(finals.log_file(&id));
        format!(
            "{id}: {:?} {:?}\n{}\n",
            finals.wanted(&id),
            finals.progress(&id),
            log.unwrap_or_default()
        )
    };
    finals.ids().into_iter().map(one).collect()
}

fn wait(finals: &Finals, id: &str) {
    let now = finals.progress(id).unwrap();
    let log = fs::read_to_string(finals.log_file(id)).unwrap();
    assert_eq!(now.stage, Stage::Done, "{now:?}\n{log}");
}

fn read(file: PathBuf) -> Vec<u8> {
    assert!(is_whole(&file), "{}", file.display());
    fs::read(file).unwrap()
}

fn killed(home: &Path) {
    let scene = scene(&[
        ("width", 192.into()),
        ("height", 108.into()),
        ("spp", 100.into()),
        ("metadata", false.into()), // it says how long it took
    ]);
    let alone = home.join("alone");
    fs::create_dir(&alone).unwrap();
    let whole = ask(&alone, "whole", &scene, &[1], "whole.exr", 300.0);
    let mut making = start(&whole);
    let finals = ask(home, "killed", &scene, &[1], "killed.exr", 0.2);
    let (mut kills, mut had) = (0, 0.0);
    // by chance, but the same each time: a failure can be looked into
    let mut chance = 7u32;
    while kills < 2 && !finals.progress("killed").is_some_and(|p| p.stage.is_over()) {
        let mut all = start(&finals);
        chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // it got further, and something of it is on the disk: how long that takes is another thing on each machine
        until(home, "more of the picture", || {
            let now = finals.progress("killed").unwrap();
            now.stage.is_over() || now.kept > 0 && now.samples > had
        });
        std::thread::sleep(Duration::from_millis(u64::from(chance >> 24) * 2));
        had = finals.progress("killed").unwrap().samples;
        all.kill().unwrap(); // the one it started sees that, and goes too
        all.wait().unwrap();
        kills += 1;
    }
    start(&finals).wait().unwrap();
    wait(&finals, "killed");
    making.wait().unwrap();
    wait(&whole, "whole");
    let log = fs::read_to_string(finals.log_file("killed")).unwrap();
    assert!(
        log.contains("goes on after"),
        "after {kills} kills it never went on from what was there:\n{log}"
    );
    assert!(read(alone.join("whole.exr")) == read(home.join("killed.exr")), "{log}");
}

fn open(home: &Path) -> Desk {
    let folders = Folders {
        person: home.join("person"),
        local: home.join("local"),
    };
    Desk::open_in(Some(folders), Start::default(), || {})
}

/// Asked for by a command, as with a key. The scene changes and the window closes, and all frames show the scene as it was.
fn window_goes(home: &Path) {
    let settings = [
        ("width", 32.into()),
        ("height", 18.into()),
        ("spp", 1.into()),
        ("output", "out/{scene}_####.png".into()),
        ("video", true.into()),
    ];
    let mut scene = scene(&settings);
    let last = 40;
    scene.set_top(
        "settings",
        Value::read(&format!(r#"{{"frame_start": 1, "frame_end": {last}}}"#)).unwrap(),
    );
    let glow = [("kind", "glow".into()), ("colour", [0.0, 0.5, 0.0].into())];
    let glow = glow.map(|(n, v): (&str, Value)| (n.into(), v)).into_iter().collect();
    scene.set_node("glow", Node::new("look_lobe", glow, [0.0; 2]));
    let mut green = Material::new("Green", matter("plastic").unwrap());
    green.feed(SURFACE, Some(("glow", "shader")));
    scene.set_material("green", Some(green));
    let mut ball = Object::clone(scene.objects().get("object ball").unwrap());
    ball.set("material", "green".into());
    scene.set_object("object ball", ball);
    let up = "app.set_object_param('object box', 'location', [0, 0, app.get_frame() * 0.01])";
    let scripts = [("Up", up, "frame"), ("Bad", "nonsense", "before_render")];
    let scripts = scripts.map(|(name, code, on)| {
        let script = [("code", code), ("on", on)].map(|(n, v)| (n.into(), v.into()));
        (name.into(), Value::Map(script.into_iter().collect()))
    });
    scene.set_top("scripts", Value::Map(scripts.into_iter().collect()));
    let file = home.join("shot.orrastra");
    fs::write(&file, scene.write()).unwrap();
    let desk = open(home);
    desk.open_now(&file).unwrap();
    desk.allow(Allow::Once);
    desk.run("render_animation", [("eye", EYE.write())]);
    until(home, "the render", || !desk.finals().is_empty());
    desk.run("delete_nodes", [("nodes", "ball".into())]);
    until(home, "the change", || desk.now().scene.nodes().get("ball").is_none());
    desk.close();
    drop(desk);
    let desk = open(home);
    until(home, "the last frame", || {
        desk.finals().first().is_some_and(|f| f.now.stage.is_over())
    });
    let one: FinalNow = desk.finals()[0].clone();
    assert_eq!((one.now.stage, one.now.done), (Stage::Done, last), "{one:?}");
    assert!(one.now.why.contains("The script Bad failed"), "{one:?}");
    until(home, "the word that it is done", || {
        let said = |m: &str| m.contains("40 pictures") && m.contains("shot.mp4");
        desk.messages().iter().any(|m| said(&m.text))
    });
    desk.close();
    let picture = |frame: usize| read(home.join(format!("out/shot_{frame:04}.png")));
    let first = picture(1);
    let middle = {
        let mut reader = png::Decoder::new(std::io::Cursor::new(&first)).read_info().unwrap();
        let mut all = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut all).unwrap();
        <[u8; 3]>::try_from(&all[(12 * 32 + 16) * 3..][..3]).unwrap() // on the ball
    };
    assert!(
        middle[1] > 60 && middle[0] < 30,
        "the ball glows green, as its node says: {middle:?}"
    );
    let all: std::collections::HashSet<_> = (1..=last).map(picture).collect();
    assert_eq!(all.len(), last, "each frame has its own picture");
    assert_eq!(
        fs::read_dir(home.join("out")).unwrap().count(),
        last + 1,
        "and the video"
    );
}

/// The list says two frames are made, but one picture was taken away and one broken since: both are made again.
fn broken_pictures(home: &Path) {
    let scene = scene(&[("width", 32.into()), ("height", 18.into()), ("spp", 1.into())]);
    let finals = ask(home, "broken", &scene, &[1, 2, 3], "a_####.png", 300.0);
    finals.has_made("broken", 1).unwrap();
    finals.has_made("broken", 2).unwrap();
    fs::write(
        home.join("a_0002.png"),
        b"\x89PNG\r\n\x1a\n cut off here, and longer than a head",
    )
    .unwrap();
    start(&finals).wait().unwrap();
    wait(&finals, "broken");
    assert_eq!(finals.progress("broken").unwrap().done, 3);
    for frame in 1..=3 {
        read(home.join(format!("a_{frame:04}.png")));
    }
    // a folder that can't be reached for one start costs nothing of what is listed
    let away = ask(home, "away", &scene, &[1, 2], "out/a_####.png", 300.0);
    away.has_made("away", 1).unwrap();
    fs::write(home.join("out"), "no folder").unwrap();
    start(&away).wait().unwrap();
    assert_eq!(away.made("away"), [1]);
    assert_eq!(away.progress("away").unwrap().done, 0);
}

/// A window that opens while the process of the one before is on its way leaves its renders alone.
fn opens_before_it_holds_its_turn(home: &Path) {
    let scene = scene(&[("width", 32.into()), ("height", 18.into()), ("spp", 1.into())]);
    let finals = ask(home, "coming", &scene, &[1], "a.png", 300.0);
    finals.starts().unwrap(); // as the window that asked did, before it closed
    let desk = open(home);
    until(home, "the render in the list", || !desk.finals().is_empty());
    assert_eq!(desk.finals()[0].now.stage, Stage::Waits);
    assert!(!finals.wanted("coming").pause);
    start(&finals).wait().unwrap();
    wait(&finals, "coming");
    assert!(!finals.is_starting());
    desk.close();
}

fn paused(home: &Path) {
    // side by side: each process makes the card's programs anew, which keeps little more than one processor busy
    std::thread::scope(|all| {
        for (stop, stage) in [("pause_render", Stage::Paused), ("stop_render", Stage::Stopped)] {
            let home = home.join(stop);
            all.spawn(move || goes_on_after(&home, stop, stage));
        }
    });
}

fn goes_on_after(home: &Path, stop: &str, stopped: Stage) {
    fs::create_dir(home).unwrap();
    let mut scene = scene(&[
        ("width", 96.into()),
        ("height", 54.into()),
        ("spp", 250.into()),
        ("metadata", false.into()),
    ]);
    let by_noise = stop == "stop_render";
    if by_noise {
        scene.set_render("noise_limit", 0.01.into());
    }
    let file = home.join("shot.orrastra");
    fs::write(&file, scene.write()).unwrap();
    let desk = open(home);
    desk.open_now(&file).unwrap();
    desk.run("render_still", [("eye", EYE.write()), ("output", "a.exr".into())]);
    let now = || desk.finals().first().cloned();
    let is = |stage| now().is_some_and(|f| f.now.stage == stage);
    until(home, "the first samples", || now().is_some_and(|f| f.now.samples > 0.0));
    desk.run(stop, []);
    until(home, stop, || is(stopped));
    assert!(!home.join("a.exr").exists());
    desk.run("resume_render", []);
    until(home, "the end", || is(Stage::Done));
    let log = finals(home).log_file(&now().unwrap().of.id);
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains("goes on after"), "{log}");
    assert_eq!(log.contains("under the Noise Limit"), by_noise, "{log}");
    read(home.join("a.exr"));
    desk.close();
}

/// Size and pixels of a PNG.
fn pixels(file: PathBuf) -> ([usize; 2], Vec<u8>) {
    let bytes = read(file);
    let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes)).read_info().unwrap();
    let mut all = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut all).unwrap();
    ([info.width as usize, info.height as usize], all)
}

/// The scene cuts from one camera to another that has a size of its own. Takes show all of it through each of them.
fn cameras(home: &Path) {
    let scene = scene(&[
        ("width", 64.into()),
        ("height", 36.into()),
        ("spp", 4.into()),
        ("output", "a_####.png".into()),
        ("metadata", false.into()),
        ("denoise_steady", false.into()), // a picture goes by others then, and a cut ends that
    ]);
    let file = home.join("shot.orrastra");
    fs::write(&file, scene.write()).unwrap();
    let desk = open(home);
    desk.open_now(&file).unwrap();
    desk.run("render_still", []);
    until(home, "the word that there is no camera", || {
        desk.messages().iter().any(|m| m.text.contains("needs a camera"))
    });
    let said = |desk: &Desk| -> bool {
        let last = desk.messages().last().map(|m| m.text.to_string());
        assert!(last.as_ref().is_none_or(|t| t.contains("needs a camera")), "{last:?}");
        false
    };
    for (name, location) in [("Wide", [0.0, -6.0, 2.0]), ("Near", [2.0, -2.0, 1.0])] {
        let aim = ("aim", [0.0, 0.0, 0.5].into());
        desk.run("create_camera", [("name", name.into()), ("eye", location.into()), aim]);
    }
    until(home, "the cameras", || {
        orrastra_nodes::camera::cameras(&desk.now().scene).len() == 2 || said(&desk)
    });
    let near = {
        let scene = desk.now().scene.clone();
        let all = orrastra_nodes::camera::cameras(&scene);
        all.iter().find(|c| **c.name == *"Near").unwrap().id.clone()
    };
    for id in ["width", "height"] {
        let size = [
            ("node", near.as_ref().into()),
            ("param", id.into()),
            ("value", 40.into()),
        ];
        desk.run("set_node_param", size);
    }
    desk.run("use_camera", [("camera", "Wide".into())]);
    desk.run("cut_to_camera", [("camera", "Near".into()), ("frame", 2.into())]);
    let frames = || ("frames", "1, 2".into());
    desk.run("render_animation", [frames()]);
    desk.run("render_takes", [frames()]);
    until(home, "the end", || {
        let all = desk.finals();
        all.len() == 3 && all.iter().all(|f| f.now.stage == Stage::Done)
    });
    let [first, second] = ["a_0001.png", "a_0002.png"].map(|f| pixels(home.join(f)));
    assert_eq!([first.0, second.0], [[64, 36], [40, 40]]);
    for (take, same) in [("Wide_0001", &first), ("Near_0002", &second)] {
        assert!(pixels(home.join(format!("a_{take}.png"))) == *same, "{take}");
    }
    assert!(home.join("a_Wide_0002.png").exists() && home.join("a_Near_0001.png").exists());
    desk.close();
}

/// The red, green and blue of an EXR, of the picture or one beside it.
fn lights(file: &Path, of: &str) -> Vec<[f32; 3]> {
    let read = exr::prelude::read_all_flat_layers_from_file(file).unwrap();
    let all = &read.layer_data[0].channel_data.list;
    let one = |color: &str| -> Vec<f32> {
        let name = format!("{of}{color}");
        let found = all.iter().find(|c| c.name == *name);
        let found = found.unwrap_or_else(|| panic!("no {name}"));
        found.sample_data.values_as_f32().collect()
    };
    let [r, g, b] = ["R", "G", "B"].map(one);
    r.into_iter().zip(g).zip(b).map(|((r, g), b)| [r, g, b]).collect()
}

/// A picture without its grain is nearer to one of many more samples, and its file also has what came of the samples, to the bit.
fn grain(home: &Path) {
    let one = |name: &str, samples: i64, denoise: bool| {
        let settings = [("width", 256), ("height", 144), ("spp", samples)];
        let mut scene = scene(&settings.map(|(id, value)| (id, value.into())));
        scene.set_render("denoise", denoise.into());
        // fine squares, whose sides cross many pixels: what one sample says of such a pixel would leave them ragged
        let scale = [("scale".into(), 9.0.into())].into_iter().collect();
        scene.set_node("checks", Node::new("value_checker", scale, [0.0; 2]));
        scene.set_node("look", Node::new("look_lobe", Map::default(), [0.0; 2]));
        scene.add_wire(Wire::new("checks", "colour", "look", "colour"));
        let mut checked = Material::new("Checked", matter("plastic").unwrap());
        checked.feed(SURFACE, Some(("look", "shader")));
        scene.set_material("checked", Some(checked));
        let mut floor = Object::clone(scene.objects().get("object box").unwrap());
        floor.set("material", "checked".into());
        scene.set_object("object box", floor);
        ask(home, name, &scene, &[1], &format!("{name}.exr"), 300.0)
    };
    let finals = one("clean", 8, true);
    one("raw", 8, false);
    one("long", 64, false);
    start(&finals).wait().unwrap();
    for name in ["clean", "raw", "long"] {
        wait(&finals, name);
    }
    assert!(finals.progress("clean").unwrap().why.is_empty(), "{}", told(home));
    let light = |name: &str| lights(&home.join(format!("{name}.exr")), "");
    let [clean, raw, long] = ["clean", "raw", "long"].map(light);
    assert!(lights(&home.join("clean.exr"), "ViewLayer.Noisy Image.") == raw);
    let off = |from: &[[f32; 3]]| -> f32 {
        let all = from.iter().flatten().zip(long.iter().flatten());
        all.map(|(a, b)| (a.sqrt() - b.sqrt()).powi(2)).sum::<f32>()
    };
    let (clean, raw) = (off(&clean), off(&raw));
    assert!(clean < raw * 0.85, "{clean} {raw}");
}

/// Blender's way of putting the passes together gives the picture, and a mask picked by an object's name covers that object.
fn passes(home: &Path) {
    let on = ["layers", "light_passes", "mattes"].map(|id| (id, true.into()));
    // the passes keep their grain
    let size = [
        ("width", 96.into()),
        ("height", 54.into()),
        ("spp", 8.into()),
        ("denoise", false.into()),
    ];
    let mut scene = scene(&[&on[..], &size].concat());
    scene.set_material("glaze", Some(Material::new("Glaze", matter("plastic").unwrap())));
    let mut ball = Object::clone(scene.objects().get("object ball").unwrap());
    ball.set("material", "glaze".into());
    scene.set_object("object ball", ball);
    let finals = ask(home, "one", &scene, &[1], "one.exr", 300.0);
    start(&finals).wait().unwrap();
    wait(&finals, "one");
    let file = home.join("one.exr");
    let of = |pass: &str| lights(&file, &format!("ViewLayer.{pass}."));
    let picture = of("Combined");
    let mut sum = of("Emit");
    for more in ["Env", "VolumeDir", "VolumeInd"] {
        for (to, more) in sum.iter_mut().zip(of(more)) {
            (0..3).for_each(|c| to[c] += more[c]);
        }
    }
    for way in ["Diff", "Gloss", "Trans"] {
        let [direct, indirect, color] = ["Dir", "Ind", "Col"].map(|which| of(&format!("{way}{which}")));
        for (i, to) in sum.iter_mut().enumerate() {
            (0..3).for_each(|c| to[c] += (direct[i][c] + indirect[i][c]) * color[i][c]);
        }
    }
    for (sum, light) in sum.iter().zip(&picture) {
        assert!(
            (0..3).all(|c| (sum[c] - light[c]).abs() < 1e-4 * light[c].max(1.0)),
            "{sum:?} {light:?}"
        );
    }

    let read = exr::prelude::read_all_flat_layers_from_file(&file).unwrap();
    let all = &read.layer_data[0].channel_data.list;
    let channel = |name: &str| -> Vec<f32> {
        let found = all.iter().find(|c| c.name == *format!("ViewLayer.{name}"));
        let found = found.unwrap_or_else(|| panic!("no {name}"));
        found.sample_data.values_as_f32().collect()
    };
    let says = |what: &str| -> Vec<String> {
        let both = read.attributes.other.iter().chain(&read.layer_data[0].attributes.other);
        let both =
            both.filter(|(name, _)| name.to_string().starts_with("cryptomatte/") && name.to_string().ends_with(what));
        both.map(|(_, said)| match said {
            exr::prelude::AttributeValue::Text(text) => text.to_string(),
            other => panic!("{other:?}"),
        })
        .collect()
    };
    let mask = |layer: &str, name: &str| -> Vec<f32> {
        let named = format!("\"{name}\":\"");
        let all = says("/manifest");
        let list = all
            .iter()
            .find(|m| m.contains(&named))
            .unwrap_or_else(|| panic!("{name}: {all:?}"));
        let id = &list.split_once(&named).unwrap().1[..8];
        let id = f32::from_bits(u32::from_str_radix(id, 16).unwrap());
        let mut share = vec![0.0; picture.len()];
        for pair in [
            "00.r 00.g",
            "00.b 00.a",
            "01.r 01.g",
            "01.b 01.a",
            "02.r 02.g",
            "02.b 02.a",
        ] {
            let (ids, much) = pair.split_once(' ').unwrap();
            let both = channel(&format!("{layer}{ids}"))
                .into_iter()
                .zip(channel(&format!("{layer}{much}")));
            let mine = share.iter_mut().zip(both).filter(|(_, (of, _))| *of == id);
            mine.for_each(|(to, (_, much))| *to += much);
        }
        share
    };
    assert_eq!(says("/name").len(), 2);
    let (ball, box_) = (mask("CryptoObject", "ball"), mask("CryptoObject", "box"));
    assert!(ball == mask("CryptoMaterial", "Glaze"));
    let (sky, number, height) = (of("Env"), channel("IndexOB.X"), channel("Position.Z"));
    let mut soft = 0;
    for i in 0..picture.len() {
        let all = ball[i] + box_[i];
        assert!(all <= 1.0 && (all < 1.0) == (sky[i] != [0.0; 3]), "{all} {:?}", sky[i]);
        if ball[i] == 1.0 {
            // all of it, so also what depth and the others were taken from
            assert!(
                number[i] != 0.0 && (0.25..1.35).contains(&height[i]),
                "{} {}",
                number[i],
                height[i]
            );
        }
        soft += u32::from(ball[i] > 0.0 && ball[i] < 1.0);
    }
    assert!(soft > 20 && ball.contains(&1.0) && box_.contains(&1.0), "{soft}");
}

/// An animation flickers much less when each frame goes by those beside it, and is no farther from the truth. However its frames come to be
/// made, they are the same: in one go, after it was ended by force, one alone that was missing, or by two PCs.
fn steady(home: &Path) {
    let of = |home: &Path, id: &str, folder: &str, frames: &[i64], settings: &[(&str, Value)]| {
        let size = [("width", 128.into()), ("height", 72.into()), ("spp", 4.into())];
        let mut scene = scene(&size);
        for (id, value) in [("denoise", true.into()), ("metadata", false.into())]
            .iter()
            .chain(settings)
        {
            scene.set_render(id, value.clone());
        }
        let mut ball = Object::clone(scene.objects().get("object ball").unwrap());
        let moves = [("location.x".into(), "F * 0.04 - 0.1".into())];
        ball.set("expr", Value::Map(moves.into_iter().collect()));
        scene.set_object("object ball", ball);
        ask(home, id, &scene, frames, &format!("{folder}/####.exr"), 0.0)
    };
    let one =
        |id: &str, folder: &str, frames: &[i64], settings: &[(&str, Value)]| of(home, id, folder, frames, settings);
    for folder in ["steady", "alone", "long", "killed", "shared", "one", "other"] {
        fs::create_dir(home.join(folder)).unwrap();
    }
    let on = ("denoise_steady", Value::from(true));
    let off = [("denoise_steady", Value::from(false)), ("animate_seed", true.into())];
    let all: Vec<i64> = (1..=7).collect();
    let folder = |name: &str| home.join(name).to_str().unwrap().to_owned();
    // side by side, each process with a folder of its own for its renders: they make the card's programs anew
    let long = home.join("one");
    let finals = one("steady", "steady", &all, std::slice::from_ref(&on));
    one("alone", "alone", &all, &off);
    let many = [&off[..], &[("spp", 64.into())]].concat();
    let long = of(&long, "long", &folder("long"), &all, &many);
    let mut making = start(&long);
    start(&finals).wait().unwrap();
    making.wait().unwrap();
    for (finals, id) in [(&finals, "steady"), (&finals, "alone"), (&long, "long")] {
        wait(finals, id);
    }
    let file = |folder: &str, frame: i64| home.join(format!("{folder}/{frame:04}.exr"));
    let picture = |folder: &str, frame| {
        let light = lights(&file(folder, frame), "");
        orrastra_render::judge::Picture::new([128, 72], light).unwrap()
    };
    let flickers = |folder: &str| {
        let pairs = all.iter().map(|f| Ok((picture("long", *f), picture(folder, *f))));
        orrastra_render::judge::flicker(pairs).unwrap().mean
    };
    let off = |folder: &str| -> f32 {
        let one = |f: &i64| orrastra_render::judge::flip(&picture("long", *f), &picture(folder, *f)).unwrap();
        all.iter().map(|f| one(f).score().mean).sum()
    };
    let (now, before) = (flickers("steady"), flickers("alone"));
    println!(
        "flickers {now}, by themselves {before}; off {} and {}",
        off("steady"),
        off("alone")
    );
    // what the many samples of "long" left flickers too, so this is less than a person sees
    assert!(now < before * 0.88, "{now} {before} {}", told(home));
    assert!(off("steady") < off("alone"));

    let whole: Vec<Vec<u8>> = all.iter().map(|f| read(file("steady", *f))).collect();
    fs::remove_file(file("steady", 4)).unwrap();
    // two PCs for the pictures of one folder, and what makes the missing one as a third process beside them
    let keeps = ("overwrite", Value::from(false));
    let pcs = ["one", "other"].map(|pc| {
        let shares = [on.clone(), ("placeholders", true.into()), keeps.clone()];
        let finals = of(&home.join(pc), pc, &folder("shared"), &all, &shares);
        (start(&finals), finals)
    });
    let missing = one("missing", "steady", &all, &[on.clone(), keeps.clone()]);
    let making = start(&missing);
    for (mut process, finals) in pcs.into_iter().chain([(making, missing)]) {
        process.wait().unwrap();
        finals.ids().iter().for_each(|id| wait(&finals, id));
    }
    let same = |folder: &str| {
        for (frame, whole) in all.iter().zip(&whole) {
            assert!(read(file(folder, *frame)) == *whole, "{folder} {frame}: {}", told(home));
        }
    };
    same("steady");
    same("shared");

    let finals = one("killed", "killed", &all, &[on]);
    let mut first = start(&finals);
    until(home, "the first files", || finals.made("killed").len() >= 2);
    first.kill().unwrap();
    first.wait().unwrap();
    start(&finals).wait().unwrap();
    wait(&finals, "killed");
    let log = fs::read_to_string(finals.log_file("killed")).unwrap();
    assert!(log.contains("goes on after"), "{log}");
    same("killed");
}

/// A ball that goes along, a bar that turns, a lamp that swings and a camera that is carried past them, while the shutter is open: as many pictures
/// of a slowed down scene, each of one moment, added up. A ball that jumps at the frame leaves nothing behind.
fn blurs(home: &Path) {
    const MANY: i64 = 16;
    let object = |scene: &mut Scene, id: &str, node: Option<&str>, place: [f64; 3], moves: &[(&str, String)]| {
        let mut object = Object::new(id, node);
        object.set("location", place.into());
        let moves = moves.iter().map(|(what, how)| ((*what).into(), (&**how).into()));
        object.set("expr", Value::Map(moves.collect()));
        scene.set_object(&Name::from(id), object);
    };
    let render = |id: &str, frames: &[i64], [time, jumps]: [&str; 2], settings: &[(&str, Value)]| {
        let (size, output) = ([("width", 64.into()), ("height", 36.into())], format!("{id}_####.exr"));
        let all = [
            &size[..],
            &[("denoise", false.into()), ("metadata", false.into())],
            settings,
        ]
        .concat();
        let mut scene = Scene::new();
        all.iter().for_each(|(id, value)| scene.set_render(id, value.clone()));
        let map = |all: &[(&str, Value)]| -> Map { all.iter().map(|(n, v)| ((*n).into(), v.clone())).collect() };
        for (id, kind, settings) in [
            ("ball", "field_sphere", map(&[("radius", 0.4.into())])),
            ("bar", "field_box", map(&[("size", [1.6, 0.3, 0.2].into())])),
            ("floor", "field_box", map(&[("size", [6.0, 6.0, 0.1].into())])),
            ("plate", "field_box", map(&[("size", [1.8, 0.2, 1.0].into())])),
            ("drill", "field_sphere", map(&[("radius", 0.35.into())])),
            ("at", "field_transform", map(&[])),
            ("cut", "field_boolean", map(&[("mode", "subtract".into())])),
            ("rod", "field_box", map(&[("size", [1.6, 0.2, 0.2].into())])),
            ("bent", "field_simple_deform", map(&[("mode", "bend".into())])),
            (
                "lamp",
                "light",
                map(&[("kind", "point".into()), ("power", 300.into()), ("radius", 0.05.into())]),
            ),
            (
                "body",
                "camera_body",
                map(&[
                    ("position", [0.0, -5.0, 3.0].into()),
                    ("target", [0.0, 0.0, 0.3].into()),
                ]),
            ),
        ] {
            scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
        }
        // the nodes of these change their shape: a cut that runs through a plate, and a rod that bends
        for (from, to, socket) in [
            ("drill", "at", "field"),
            ("plate", "cut", "a"),
            ("at", "cut", "b"),
            ("rod", "bent", "field"),
        ] {
            scene.add_wire(Wire::new(from, "field", to, socket));
        }
        for (id, setting, how) in [
            ("at", "translate.x", format!("{time} * 1.4")),
            ("bent", "angle", format!("{time} * 200")),
        ] {
            let mut node = Node::clone(scene.nodes().get(id).unwrap());
            node.set_all(
                "expr",
                Value::Map([(setting.into(), (&*how).into())].into_iter().collect()),
            );
            scene.set_node(id, node);
        }
        object(&mut scene, "plate", Some("cut"), [1.1, 0.4, 0.6], &[]);
        object(&mut scene, "rod", Some("bent"), [-1.4, 1.2, 1.4], &[]);
        scene.set_node("camera", Node::new("camera_output", Map::default(), [0.0; 2]));
        scene.add_wire(Wire::new("body", "camera", "camera", "camera"));
        object(
            &mut scene,
            "ball",
            Some("ball"),
            [0.0, 1.0, 0.5],
            &[("location.x", format!("{time} * 1.2"))],
        );
        object(
            &mut scene,
            "bar",
            Some("bar"),
            [-1.0, -0.6, 0.5],
            &[("rotation.z", format!("{time} * 160"))],
        );
        object(&mut scene, "floor", Some("floor"), [0.0, 0.0, -0.05], &[]);
        object(
            &mut scene,
            "lamp",
            Some("lamp"),
            [0.0, -1.0, 2.5],
            &[("location.x", format!("{time} * 1.5"))],
        );
        object(
            &mut scene,
            "camera",
            Some("camera"),
            [0.0; 3],
            &[("location.z", format!("{time} * 0.5"))],
        );
        object(
            &mut scene,
            "jumper",
            Some("ball"),
            [0.0, -1.2, 0.5],
            &[("location.x", format!("4 * ({jumps}) - 2.6"))],
        );
        let finals = finals(home);
        let one = Final {
            eye: None,
            camera: Some("camera".into()),
            ..asked(home, id, frames, &output)
        };
        finals.add(&one, &scene).unwrap();
        start(&finals).wait().unwrap();
        wait(&finals, id);
        let picture = |frame: &i64| lights(&home.join(format!("{id}_{frame:04}.exr")), "");
        frames.iter().map(picture).collect::<Vec<_>>()
    };
    let samples = |many: i64| ("spp", many.into());
    let open = [samples(128), ("motion_blur", true.into()), ("shutter", 0.8.into())];
    let blurred = render("blurred", &[2], ["(F - 2)", "F >= 2"], &open).remove(0);
    let frames: Vec<i64> = (1..=MANY).collect();
    let slow = format!("((F - {MANY} / 2 - 0.5) * 0.8 / {MANY})");
    let single = render(
        "single",
        &frames,
        [&slow, "1"],
        &[samples(16), ("animate_seed", true.into())],
    );
    let mean: Vec<[f32; 3]> = (0..blurred.len())
        .map(|i| std::array::from_fn(|k| single.iter().map(|p| p[i][k]).sum::<f32>() / MANY as f32))
        .collect();
    let of = |light: &[[f32; 3]]| orrastra_render::judge::Picture::new([64, 36], light.to_vec()).unwrap();
    let off = |light: &[[f32; 3]]| {
        orrastra_render::judge::flip(&of(&mean), &of(light))
            .unwrap()
            .score()
            .mean
    };
    let (now, sharp) = (off(&blurred), off(&single[MANY as usize / 2]));
    println!("{now} off, a sharp picture {sharp}");
    assert!(now < 0.2 * sharp, "{now} {sharp} {}", told(home));
}

/// Renders one scene as a view sees it, with other settings each time.
fn one_region(home: &Path, change: impl Fn(&Desk)) -> ([usize; 2], Vec<u8>) {
    fs::create_dir(home).unwrap();
    let scene = scene(&[
        ("denoise", false.into()), // grain is taken out of a region as if nothing was around it
        ("width", 64.into()),
        ("height", 36.into()),
        ("spp", 4.into()),
        ("metadata", false.into()),
    ]);
    let file = home.join("shot.orrastra");
    fs::write(&file, scene.write()).unwrap();
    // the picture that is there stays around a region
    let white = fs::File::create(home.join("a.png")).unwrap();
    let mut white = png::Encoder::new(white, 64, 36);
    white.set_color(png::ColorType::Rgb);
    let mut white = white.write_header().unwrap();
    white.write_image_data(&[255; 64 * 36 * 3]).unwrap();
    white.finish().unwrap();
    let desk = open(home);
    desk.open_now(&file).unwrap();
    change(&desk);
    desk.run("render_still", [("eye", EYE.write()), ("output", "a.png".into())]);
    until(home, "the end", || {
        desk.finals().first().is_some_and(|f| f.now.stage == Stage::Done)
    });
    desk.close();
    pixels(home.join("a.png"))
}

/// A region in the picture that is there, the region alone, and all of it with some more around.
fn region(home: &Path) {
    let region = |desk: &Desk, crop: bool| {
        let region = [
            ("region", true.into()),
            ("region_x0", 0.25.into()),
            ("region_y1", 0.5.into()),
            ("region_crop", crop.into()),
        ];
        desk.run("set_render_settings", region);
    };
    // what the view leaves out to save memory is in the picture all the same
    let more = |desk: &Desk| {
        desk.run("set_render_settings", [("overscan", 12.5.into())]);
        desk.run("unload", [("objects", "object ball".into())]);
        until(home, "the ball to be unloaded", || {
            let now = desk.now();
            now.scene.objects().get("object ball").unwrap().unloaded().is_some()
        });
    };
    // side by side: each process makes the card's programs anew, which keeps little more than one processor busy
    let [filled, cropped, whole] = std::thread::scope(|all| {
        let filled = all.spawn(|| one_region(&home.join("filled"), |desk| region(desk, false)));
        let cropped = all.spawn(|| one_region(&home.join("cropped"), |desk| region(desk, true)));
        let whole = all.spawn(|| one_region(&home.join("whole"), more));
        [filled, cropped, whole].map(|one| one.join().unwrap())
    });
    assert_eq!([filled.0, cropped.0, whole.0], [[64, 36], [48, 18], [80, 46]]);
    for (x, y) in (0..36).flat_map(|y| (0..64).map(move |x| (x, y))) {
        let inside = x >= 16 && y < 18;
        let same = if inside { at(&whole, x + 8, y + 5) } else { [255; 3] };
        assert_eq!(at(&filled, x, y), same, "{x} {y}");
        if inside {
            assert_eq!(at(&cropped, x - 16, y), same, "{x} {y} alone");
        }
    }
    assert!(at(&whole, 40, 20) != at(&whole, 2, 2), "the ball is there");
}

fn at(of: &([usize; 2], Vec<u8>), x: usize, y: usize) -> [u8; 3] {
    let i = (y * of.0[0] + x) * 3;
    [of.1[i], of.1[i + 1], of.1[i + 2]]
}

/// Large geometry gets ready beside a view, and a render waits for it. A time limit ends it with what is there by then, and that is no
/// less than one sample for each pixel.
fn large(home: &Path) {
    let mut large = Scene::new();
    let grid = Value::read(r#"{"size": [9, 9, 0], "rows": 300, "columns": 300}"#).unwrap();
    large.set_node("grid", Node::new("grid", grid.map().unwrap().clone(), [0.0; 2]));
    large.set_object(&Name::from("object grid"), Object::new("grid", Some("grid")));
    for (id, value) in [("width", 32), ("height", 18), ("spp", 1_000_000)] {
        large.set_render(id, value.into());
    }
    large.set_render("time_limit", 0.1.into());
    let finals = ask(home, "large", &large, &[1], "f.png", 300.0);
    start(&finals).wait().unwrap();
    wait(&finals, "large");
    let picture = pixels(home.join("f.png"));
    assert!(at(&picture, 16, 16) != at(&picture, 16, 0), "the ground is there");
    let log = fs::read_to_string(finals.log_file("large")).unwrap();
    let made = log.split(" samples in").next().unwrap().rsplit(' ').next().unwrap();
    assert!((1.0..1e6).contains(&made.parse().unwrap()), "{log}");
}

/// Nothing is simulated when the render begins, and the window wants the same frames meanwhile.
fn simulated(home: &Path) {
    const LAST: i64 = 12;
    let mut scene = scene(&[("width", 32.into()), ("height", 18.into()), ("spp", 1.into())]);
    scene.set_top(
        "settings",
        Value::read(&format!(r#"{{"frame_start": 1, "frame_end": {LAST}}}"#)).unwrap(),
    );
    let mut before: Option<&str> = None;
    for (kind, settings) in [
        ("grid", vec![("rows", 28.into()), ("columns", 28.into())]),
        ("sim_begin", vec![("start", 1.into()), ("substeps", 10.into())]),
        ("push_apart", vec![]),
        ("particle_step", vec![]),
        ("sim_end", vec![]),
    ] {
        let settings: Map = settings
            .into_iter()
            .map(|(n, v): (&str, Value)| (n.into(), v))
            .collect();
        scene.set_node(kind, Node::new(kind, settings, [0.0; 2]));
        if let Some(before) = before.replace(kind) {
            scene.add_wire(Wire::new(before, "geometry", kind, "geometry"));
        }
    }
    scene.add_wire(Wire::new("sim_begin", "zone", "sim_end", "zone"));
    scene.set_object("points", Object::new("points", Some("sim_end")));
    let file = home.join("shot.orrastra");
    fs::write(&file, scene.write()).unwrap();
    let desk = open(home);
    desk.open_now(&file).unwrap();
    let frames = ("frames", LAST.to_string().as_str().into());
    desk.run(
        "render_animation",
        [("eye", EYE.write()), ("output", "a.png".into()), frames],
    );
    desk.run("simulate", []);
    until(home, "the picture", || home.join("a.png").exists());
    let shelf = Shelf::new(&home.join("shot.orrastra.data/runs"));
    shelf.look().unwrap();
    assert!(
        shelf.keys().len() >= LAST as usize,
        "it was rendered early: {}",
        told(home)
    );
    until(home, "the end", || desk.finals()[0].now.stage == Stage::Done);
    until(home, "the end of both", || desk.simulating().now.is_none());
    desk.close();
}
