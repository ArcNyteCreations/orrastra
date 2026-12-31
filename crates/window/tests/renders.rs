// SPDX-License-Identifier: GPL-3.0-or-later
//! A person renders what they see, watches it, lets it rest, goes on, and closes the window meanwhile.

mod stage;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, RENDER, Stage as At, Start};
use orrastra_output::render_here;
use stage::{Camera, Stage};

fn main() -> ExitCode {
    if std::env::args().nth(1).is_some_and(|a| a == RENDER) {
        return render_here();
    }
    a_view_is_rendered_and_closing_leaves_it_going();
    ExitCode::SUCCESS
}

fn wait(s: &mut Stage, what: &str, is: impl Fn(&Stage) -> bool) {
    let began = Instant::now();
    while !is(s) {
        let all = s.window.desk().finals();
        // a slow PC without a card makes its programs for half a minute
        assert!(
            began.elapsed() < Duration::from_secs(150),
            "{what} never came: {all:?} {:?}",
            s.window.desk().messages()
        );
        s.step(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn a_view_is_rendered_and_closing_leaves_it_going() {
    let home = tempfile::tempdir().unwrap();
    let folders = Folders {
        person: home.path().join("person"),
        local: home.path().join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    let mut s = Stage::of(desk.clone());
    let place = home.path().join("out.png");
    s.window.desk().run("add_cube", []);
    s.until(|now| now.scene.objects().len() == 1);
    let settings = [
        ("width", 320.into()),
        ("height", 180.into()),
        ("spp", 65_536.into()),
        ("time_limit", 8.0.into()),
        ("output", place.to_string_lossy().as_ref().into()),
    ];
    s.window.desk().run("set_render_settings", settings);
    wait(&mut s, "the settings", |s| {
        s.now().scene.render_setting("spp").number() == Some(65_536.0)
    });
    let is = |stage: At| move |s: &Stage| s.window.desk().finals().first().is_some_and(|f| f.now.stage == stage);

    // F12 has no camera to look through, and says what to do
    s.key("F12");
    wait(&mut s, "the refusal", |s| {
        s.window.desk().notice().is_some_and(|n| n.text.contains("Render View"))
    });
    s.click_on("Render");
    s.click_on("Render View");
    wait(&mut s, "the first samples", |s| {
        s.window.desk().finals().first().is_some_and(|f| f.now.samples > 1.0)
    });
    s.click_on("Pause");
    wait(&mut s, "the pause", is(At::Paused));
    wait(&mut s, "the button to go on", |s| s.find("Go On").is_some());
    s.click_on("Go On");
    wait(&mut s, "more of it", is(At::Renders));
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        s.window.desk().run("select_none", []);
        s.click_on("Render");
        s.click_on("Renders");
        (0..5).for_each(|_| drop(s.step(vec![])));
        Camera::new(&s).save(&mut s, "renders");
        s.key("Escape");
    }
    // the window says that it goes on, and it does
    s.window.look().quit = true;
    s.step(vec![]);
    s.step(vec![]);
    assert!(s.says("goes on after closing"), "closing says nothing of the render");
    s.window.desk().close();
    drop(s);
    let began = Instant::now();
    while !place.exists() {
        assert!(began.elapsed() < Duration::from_secs(60), "the picture never came");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(orrastra_output::is_whole(&place));
    // the process lets go of its folder before that is deleted
    let finals = orrastra_core::Finals::new(home.path().join("local/renders"));
    while finals.is_going() {
        std::thread::sleep(Duration::from_millis(20));
    }
}
