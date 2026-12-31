// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person sees of AI programs, and does about them.

#[path = "../../window/tests/stage/mod.rs"]
mod stage;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use orrastra_core::ai::{Window, ask_window, windows};
use orrastra_core::{Arrange, Desk, Editor, Folders, Start, wall_is_at};
use orrastra_scene::{Map, Value};
use stage::{Camera, Stage};

/// An AI program asks for something while the window goes on; `meanwhile` is what the person does.
fn ask(s: &mut Stage, window: &Window, tool: &str, args: &str, meanwhile: impl FnMut(&mut Stage)) -> Map {
    ask_as(s, window, "Claude Code", tool, args, meanwhile)
}

fn ask_as(
    s: &mut Stage,
    window: &Window,
    agent: &str,
    tool: &str,
    args: &str,
    mut meanwhile: impl FnMut(&mut Stage),
) -> Map {
    let Value::Map(args) = Value::read(args).unwrap() else {
        panic!("{args}")
    };
    std::thread::scope(|all| {
        let asks = all.spawn(|| ask_window(window, agent, tool, args, &mut |_| true).unwrap());
        let began = Instant::now();
        while !asks.is_finished() {
            s.step(vec![]);
            meanwhile(s);
            assert!(began.elapsed() < Duration::from_secs(60), "it never ends");
            std::thread::sleep(Duration::from_millis(2));
        }
        asks.join().unwrap()
    })
}

fn until(s: &mut Stage, what: &str, done: impl Fn(&Stage) -> bool) {
    let began = Instant::now();
    while !done(s) {
        s.step(vec![]);
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{what}: {:?}",
            s.window.desk().notice()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    s.step(vec![]);
}

#[test]
fn the_person_sees_allows_and_takes_back_what_an_ai_does() {
    wall_is_at(Path::new(env!("CARGO_BIN_EXE_orrastra-wall")));
    let folder = std::env::temp_dir().join(format!("orrastra-panel-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let film = folder.join("film");
    fs::create_dir_all(&film).unwrap();
    fs::write(folder.join("rock.obj"), "v 0 0 0").unwrap();
    let folders = Folders {
        person: folder.join("person"),
        local: folder.join("local"),
    };
    let mut s = Stage::of(Desk::open_in(Some(folders), Start::default(), || {}));
    s.size = [1920.0, 1080.0];
    let mut camera = Camera::new(&s);
    let to = film.join("a.orrastra");
    s.window
        .desk()
        .run("save_scene", [("path", (&*to.to_string_lossy()).into())]);
    s.until(|n| n.file.is_some());

    // off until the person turns it on, and then the window says so
    assert!(windows(&folder.join("local/ai")).is_empty() && s.find("AI programs can connect. None is there").is_none());
    s.window.look().arrange.push(Arrange::Toggle(Editor::Ai));
    s.step(vec![]);
    camera.save(&mut s, "ai-off");
    s.click_on("AI programs can connect");
    until(&mut s, "it is on", |s| s.window.desk().ai().on());
    assert!(s.find("AI programs can connect. None is there").is_some());
    let window = windows(&folder.join("local/ai")).remove(0);

    let code = r#"{"code": "for i in range(3):\n    c = app.add_cube()\n    app.move(objects=c, by=[2 * i - 2, 0, 0])\nprint('three in a row')", "label": "Three cubes", "request": "A row of cubes, and a ball on top"}"#;
    ask(&mut s, &window, "run_script", code, |_| {});
    let code = r#"{"code": "b = app.add_sphere()\napp.move(objects=b, by=[0, 0, 1])", "label": "The ball", "request": "A row of cubes, and a ball on top"}"#;
    ask(&mut s, &window, "run_script", code, |_| {});
    // It happened: another AI between two scripts of one request, and with a screen reader Orrastra ended.
    let other = r#"{"code": "print('hello')", "label": "Hello", "request": "Say hello"}"#;
    ask_as(&mut s, &window, "Other AI", "run_script", other, |_| {});
    let code = r#"{"code": "print(len(app.get_objects()))", "label": "Counted", "request": "A row of cubes, and a ball on top"}"#;
    ask(&mut s, &window, "run_script", code, |_| {});
    s.step(vec![]);
    let objects = |s: &Stage| s.now().scene.objects().len();
    assert_eq!(objects(&s), 4);

    // what it is shown is the scene, though the window has not drawn it
    let said = ask(
        &mut s,
        &window,
        "look",
        r#"{"on": ["Sphere"], "from": "front", "width": 320, "height": 200}"#,
        |_| {},
    );
    let text = said.text("text").unwrap();
    assert!(text.contains("Sphere") && text.contains("seen"), "{said:?}");
    let picture = said.text("picture").unwrap();
    assert!(
        picture.starts_with("iVBORw0KGgo") && picture.len() > 2000,
        "{}",
        picture.len()
    );
    if let Some(to) = std::env::var_os("ORRASTRA_PICTURES") {
        fs::write(Path::new(&to).join("ai-look.txt"), &**picture).unwrap();
    }

    s.click_on("Show");
    until(&mut s, "the ball is picked", |s| s.now().picked.len() == 1);
    until(&mut s, "all is quiet", |s| !s.window.desk().behind());
    camera.save(&mut s, "ai-panel");

    // a file elsewhere: only the person can say yes
    let rock = folder.join("rock.obj").to_string_lossy().replace('\\', "/");
    let code = format!(
        r#"{{"code": "n = app.add_node(type='file_geometry')\napp.set_node_param(node=n, param='path', value='{rock}')", "label": "The rock"}}"#
    );
    let mut seen = false;
    let said = ask(&mut s, &window, "run_script", &code, |s| {
        if s.find("Allow Once").is_some() {
            if !seen {
                camera.save(s, "ai-asks");
            }
            seen = true;
            s.click_on("Allow Once");
        }
    });
    assert!(seen && said.get("bad") == Some(&Value::Bool(false)), "{said:?}");

    // all of the first request goes, and what came after it
    s.click_on("Undo All");
    until(&mut s, "they are gone", |s| objects(s) == 0);

    // It happened: nothing of a far row was named, though it was in the picture
    let row = r#"{"code": "for i in range(60):\n    app.move(objects=app.add_cube(), by=[2 * i, 0, 0])"}"#;
    ask(&mut s, &window, "run_script", row, |_| {});
    let said = ask(&mut s, &window, "look", r#"{"from": "front"}"#, |_| {});
    let text = said.text("text").unwrap();
    assert!(
        text.matches("Cube").count() >= 40 && text.contains(r#""more_seen": 20"#),
        "{text}"
    );

    s.click_on("AI programs can connect");
    until(&mut s, "it is off", |s| !s.window.desk().ai().on());
    assert!(windows(&folder.join("local/ai")).is_empty());
    s.window.desk().close();
    let _ = fs::remove_dir_all(&folder);
}
