// SPDX-License-Identifier: GPL-3.0-or-later
//! What changes only what this window shows.

use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail};
use orrastra_scene::{Map, Matrix, Scene, Value, lengths};

use super::{Args, Command, Run, Where, maybe, plain, text};
use crate::look::{Look, Opens, Seen, Shading, Task, Ways};
use crate::{Camera, Edit, SIDES, solid_settings};

pub(super) fn list() -> Vec<Command> {
    let window = Run::Window;
    let mut all = vec![
        Command {
            keys: &["Ctrl+Q"],
            words: "exit close",
            ..plain(
                "quit",
                "Quit",
                ("File", 9),
                "Close Orrastra",
                window(|l, _| l.quit = true),
            )
        },
        Command {
            keys: &["Ctrl+K", "F3"],
            words: "find command",
            ..plain(
                "search",
                "Search...",
                ("Edit", 2),
                "Find any tool by name",
                window(|l, _| l.search = true),
            )
        },
        Command {
            keys: &["Num .", "3D Fit"],
            words: "zoom to focus",
            at: Where::Anywhere,
            ..plain(
                "frame_picked",
                "Frame Selected",
                ("View", 0),
                "Show what is picked, or everything when nothing is",
                window(|l, _| l.frame = Some(Seen::Picked)),
            )
        },
        Command {
            keys: &["Home"],
            words: "zoom fit everything",
            ..plain(
                "frame_all",
                "Frame All",
                ("View", 0),
                "Show everything",
                window(|l, _| l.frame = Some(Seen::All)),
            )
        },
        Command {
            keys: &["T"],
            words: "tools column",
            ..plain(
                "toggle_tools",
                "Toolbar",
                ("Window", 0),
                "Show or hide the tool column",
                window(|l, _| l.tools = !l.tools),
            )
        },
        Command {
            words: "speed fps measure stop",
            ..plain(
                "toggle_meter",
                "Speed",
                ("Window", 6),
                "Show how fast the window is, and how busy the PC",
                window(|l, _| l.meter = !l.meter),
            )
        },
        Command {
            words: "benchmark fps measure",
            ..plain(
                "run_trial",
                "Speed Trial",
                ("Window", 6),
                "Play half a minute of work in the storage hall and show how fast the window was",
                window(|l, _| l.trial = true),
            )
        },
    ];
    all.extend(sides());
    all.extend(moves());
    all.extend(shown());
    all.extend([align_to_view(), set_solid()]);
    all.extend(saved());
    all
}

/// Where a view looks from.
fn sides() -> Vec<Command> {
    let ids = [
        "view_right",
        "view_back",
        "view_top",
        "view_left",
        "view_front",
        "view_bottom",
    ];
    let keys: [&[&str]; 6] = [
        &["Num 3", "3D Right"],
        &["Ctrl+Num 1"],
        &["Num 7", "3D Top"],
        &["Ctrl+Num 3"],
        &["Num 1", "3D Front"],
        &["Ctrl+Num 7"],
    ];
    let runs: [fn(&mut Look, &Args); 6] = [
        |l, _| l.look_from(0, false),
        |l, _| l.look_from(1, false),
        |l, _| l.look_from(2, false),
        |l, _| l.look_from(3, false),
        |l, _| l.look_from(4, false),
        |l, _| l.look_from(5, false),
    ];
    let help = [
        "Look from the right, without perspective",
        "Look from the back, without perspective",
        "Look from above, without perspective",
        "Look from the left, without perspective",
        "Look from the front, without perspective",
        "Look from below, without perspective",
    ];
    [4, 0, 2, 1, 3, 5]
        .into_iter()
        .map(|i| Command {
            at: Where::View,
            keys: keys[i],
            words: "side axis above below",
            ..plain(ids[i], SIDES[i].0, ("View", 1), help[i], Run::Window(runs[i]))
        })
        .collect()
}

/// Id, name, keys, other words, place in the menu, help and what it does, of a command of the view under the mouse.
pub(super) type Row = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
    u8,
    &'static str,
    fn(&mut Look, &Args),
);

pub(super) fn rows(menu: &'static str, all: Vec<Row>) -> impl Iterator<Item = Command> {
    all.into_iter()
        .map(move |(id, name, keys, words, group, help, run)| Command {
            at: Where::View,
            keys,
            words,
            ..plain(id, name, (menu, group), help, Run::Window(run))
        })
}

/// Turning, sliding and zooming with keys, and how the mouse does it.
fn moves() -> Vec<Command> {
    let view: Vec<Row> = vec![
        (
            "zoom_box",
            "Zoom to Box",
            &["Shift+B"],
            "region border area",
            0,
            "Draw a box: the view fills with what is in it",
            |l, _| l.task = Some(Task::ZoomBox),
        ),
        (
            "center_view",
            "Center on Mouse",
            &["Alt+C"],
            "pivot middle",
            0,
            "Put what is under the mouse in the middle, and turn about it",
            |l, _| l.task = Some(Task::Center),
        ),
        (
            "previous_view",
            "Previous View",
            &["Shift+Home"],
            "back undo camera",
            0,
            "Look from where the view was before it jumped",
            |l, _| l.view_mut().go_back(),
        ),
        (
            "view_opposite",
            "Opposite Side",
            &["Num 9"],
            "behind back",
            1,
            "Look from the other end",
            |l, _| l.view_mut().turn_round(),
        ),
        (
            "view_flat",
            "Perspective",
            &["Num 5"],
            "orthographic isometric parallel",
            2,
            "Turn perspective on or off",
            |l, _| {
                let camera = &mut l.view_mut().camera;
                camera.perspective(camera.flat)
            },
        ),
        (
            "walk",
            "Walk",
            &["Shift+`"],
            "fly first person",
            2,
            "Look with the mouse, go with W A S D, up and down with E and Q. A click stays, Escape goes back",
            |l, _| l.task = Some(Task::Walk),
        ),
        (
            "view_alone",
            "Only Selected",
            &["Num /", "/"],
            "isolate local hide solo",
            2,
            "Show only what is picked, in this view. Again: show all as before",
            |l, _| l.task = Some(Task::Alone),
        ),
        (
            "view_without",
            "Leave Out Selected",
            &["Alt+Num /"],
            "isolate local hide remove",
            2,
            "Leave what is picked out of this view. It stays in the scene",
            |l, _| l.task = Some(Task::Without),
        ),
        (
            "view_through",
            "Look Through Object",
            &["Num 0"],
            "camera lamp aim",
            2,
            "Look from the active object, along its axis. Again: look from where it was before",
            |l, _| l.task = Some(Task::Through),
        ),
        (
            "camera_to_view",
            "Align Active Camera to View",
            &["Ctrl+Alt+Num 0"],
            "put move place set lock match current here",
            2,
            "Put the camera where you look from, and look through it: the picked one, or else the one in use",
            |l, _| l.task = Some(Task::CameraToView),
        ),
        (
            "view_moves_object",
            "Move Object with View",
            &[],
            "lock camera to view",
            2,
            "While looking through an object, moving the view moves the object",
            |l, _| {
                if let Some(through) = &mut l.view_mut().through {
                    through.moves = !through.moves;
                }
            },
        ),
        (
            "view_follow",
            "Follow Object",
            &["Shift+Num ."],
            "lock track center",
            2,
            "Keep the active object in the middle while it moves. Again: stop",
            |l, _| l.task = Some(Task::Follow),
        ),
        (
            "one_view",
            "One View",
            &[],
            "single join",
            3,
            "Only the view the mouse is in",
            |l, _| l.split(1),
        ),
        (
            "two_views",
            "Two Views",
            &[],
            "split area side",
            3,
            "Two views beside each other",
            |l, _| l.split(2),
        ),
        (
            "four_views",
            "Four Views",
            &["Ctrl+Alt+Q"],
            "quad split top front side",
            3,
            "From above, the front and the right beside your own. Again: only your own",
            |l, _| l.four_views(),
        ),
        (
            "lock_turning",
            "Lock Turning",
            &[],
            "rotation link sync",
            3,
            "This view slides where it would turn, and slides and zooms together with the others that are locked",
            |l, _| {
                let view = l.view_mut();
                view.locked = !view.locked;
            },
        ),
    ];
    let steps: Vec<Row> = vec![
        (
            "turn_left",
            "Turn Left",
            &["Num 4"],
            "orbit step",
            0,
            "Turn the view by a step, 15 degrees unless the preferences say otherwise",
            |l, _| l.step(1.0, 0.0),
        ),
        (
            "turn_right",
            "Turn Right",
            &["Num 6"],
            "orbit step",
            0,
            "Turn the view by a step, 15 degrees unless the preferences say otherwise",
            |l, _| l.step(-1.0, 0.0),
        ),
        (
            "turn_up",
            "Turn Up",
            &["Num 8"],
            "orbit step",
            0,
            "Turn the view by a step, 15 degrees unless the preferences say otherwise",
            |l, _| l.step(0.0, 1.0),
        ),
        (
            "turn_down",
            "Turn Down",
            &["Num 2"],
            "orbit step",
            0,
            "Turn the view by a step, 15 degrees unless the preferences say otherwise",
            |l, _| l.step(0.0, -1.0),
        ),
        (
            "roll_left",
            "Roll Left",
            &["Shift+Num 4", "Ctrl+Alt+Num 4"],
            "tilt canvas",
            1,
            "Tip the view by a step, like a sheet of paper",
            |l, _| l.roll(-1.0),
        ),
        (
            "roll_right",
            "Roll Right",
            &["Shift+Num 6", "Ctrl+Alt+Num 6"],
            "tilt canvas",
            1,
            "Tip the view by a step, like a sheet of paper",
            |l, _| l.roll(1.0),
        ),
        (
            "level_view",
            "Level Horizon",
            &[],
            "reset roll",
            1,
            "Take back what the view is tipped",
            |l, _| {
                let view = l.view_mut();
                let mut to = view.camera;
                (to.roll, to.tilt) = (0.0, to.tilt.sin().asin());
                if view.camera.upside_down() {
                    to.turn += std::f64::consts::PI;
                }
                view.go(to);
            },
        ),
        (
            "slide_left",
            "Slide Left",
            &["Ctrl+Num 4"],
            "pan step",
            2,
            "Slide the view a little",
            |l, _| slide(l, [0.2, 0.0]),
        ),
        (
            "slide_right",
            "Slide Right",
            &["Ctrl+Num 6"],
            "pan step",
            2,
            "Slide the view a little",
            |l, _| slide(l, [-0.2, 0.0]),
        ),
        (
            "slide_up",
            "Slide Up",
            &["Ctrl+Num 8"],
            "pan step",
            2,
            "Slide the view a little",
            |l, _| slide(l, [0.0, -0.2]),
        ),
        (
            "slide_down",
            "Slide Down",
            &["Ctrl+Num 2"],
            "pan step",
            2,
            "Slide the view a little",
            |l, _| slide(l, [0.0, 0.2]),
        ),
        (
            "zoom_in",
            "Zoom In",
            &["Num +"],
            "nearer step",
            2,
            "Go a little nearer to the middle",
            |l, _| zoom(l, 1.0),
        ),
        (
            "zoom_out",
            "Zoom Out",
            &["Num -"],
            "further step",
            2,
            "Go a little away from the middle",
            |l, _| zoom(l, -1.0),
        ),
        (
            "ways_blender",
            "Mouse as in Blender",
            &[],
            "keymap preset navigation",
            3,
            "Middle button turns, with Shift it slides, with Ctrl it zooms. Alt and the left button do the same",
            |l, _| l.navigation.ways = Ways::Blender,
        ),
        (
            "ways_maya",
            "Mouse as in Maya",
            &[],
            "keymap preset navigation",
            3,
            "Alt with the left button turns, with the middle one slides, with the right one zooms",
            |l, _| l.navigation.ways = Ways::Maya,
        ),
        (
            "ways_max",
            "Mouse as in 3ds Max",
            &[],
            "keymap preset navigation",
            3,
            "Middle button slides, with Alt it turns, with Ctrl and Alt it zooms",
            |l, _| l.navigation.ways = Ways::Max,
        ),
        (
            "ways_houdini",
            "Mouse as in Houdini",
            &[],
            "keymap preset navigation",
            3,
            "Space or Alt with the left button turns, with the middle one slides, with the right one zooms",
            |l, _| l.navigation.ways = Ways::Houdini,
        ),
        (
            "turn_about_picked",
            "Turn About Selected",
            &[],
            "orbit selection pivot",
            4,
            "Turn about what is picked, not about what is under the mouse",
            |l, _| l.navigation.about_picked = !l.navigation.about_picked,
        ),
        (
            "turn_as_ball",
            "Turn Without Horizon",
            &[],
            "trackball free",
            4,
            "The view rolls like a ball under the mouse",
            |l, _| l.navigation.ball = !l.navigation.ball,
        ),
        (
            "zoom_to_mouse",
            "Zoom to Mouse",
            &[],
            "cursor",
            4,
            "Zoom to what is under the mouse, not to the middle",
            |l, _| l.navigation.zoom_to_mouse = !l.navigation.zoom_to_mouse,
        ),
        (
            "glide",
            "Gliding Views",
            &[],
            "smooth animate",
            4,
            "The view glides to a new place in a fifth of a second",
            |l, _| l.navigation.glides = !l.navigation.glides,
        ),
        (
            "digits_are_pad",
            "Digits as Number Pad",
            &[],
            "emulate numpad laptop",
            4,
            "In the view, the digits above the letters look from the sides",
            |l, _| l.navigation.digits = !l.navigation.digits,
        ),
        (
            "two_fingers_turn",
            "Two Fingers Turn",
            &[],
            "touchpad trackpad laptop",
            4,
            "Two fingers on a touchpad turn the view; with Shift they slide, with Ctrl or a pinch they zoom",
            |l, _| l.navigation.touchpad = !l.navigation.touchpad,
        ),
    ];
    rows("View", view).chain(rows("Navigate", steps)).collect()
}

fn slide(look: &mut Look, by: [f64; 2]) {
    let view = look.view_mut();
    let mut to = view.camera;
    to.pan(to.target, by);
    view.through = None;
    view.go(to);
    look.together();
}

fn zoom(look: &mut Look, steps: f64) {
    let view = look.view_mut();
    let mut to = view.camera;
    to.zoom(to.target, steps);
    view.through = None;
    view.go(to);
    look.together();
}

fn color_by(look: &mut Look, what: &str) {
    let view = look.view_mut();
    view.shading = Shading::Color;
    view.solid.set("color_by", what.into()).expect("it is one of them");
}

/// For scripts: all that [`Opens::Solid`] has.
fn set_solid() -> Command {
    Command {
        menu: None,
        inputs: solid_settings().iter().cloned().map(maybe).collect(),
        words: "shading viewport cavity color matcap light",
        ..plain(
            "set_solid",
            "Set Solid",
            ("", 0),
            "How shapes look in Solid and Color, in the view the mouse was in last. What is left out stays as it is",
            Run::Window(|l, args| {
                let solid = &mut l.view_mut().solid;
                for (id, value) in args.0.iter().filter(|(_, v)| **v != Value::Null) {
                    let _ = solid.set(id, value.clone()); // the inputs were checked before
                }
            }),
        )
    }
}

/// What lies over the shapes, and how they are drawn.
fn shown() -> Vec<Command> {
    let all: Vec<Row> = vec![
        (
            "shade_solid",
            "Solid",
            &[],
            "shading",
            0,
            "Every object in the same gray",
            |l, _| l.view_mut().shading = Shading::Solid,
        ),
        (
            "shade_color",
            "Color",
            &[],
            "shading random",
            0,
            "Each object in a color of its own, or in that of its material",
            |l, _| l.view_mut().shading = Shading::Color,
        ),
        (
            "shade_rendered",
            "Rendered",
            &[],
            "shading render cycles path tracing light materials",
            0,
            "With its real light and materials, as a render shows it",
            |l, _| l.view_mut().shading = Shading::Rendered,
        ),
        (
            "toggle_denoise",
            "Denoise",
            &["Alt+N"],
            "grain noise raw clean shading render cycles samples",
            0,
            "In Rendered, take the grain out while something moves, and after that until there are enough samples. Off shows the plain samples at once. What a camera blurs by its lens keeps its grain",
            |l, _| {
                let view = l.view_mut();
                view.denoise = !view.denoise;
            },
        ),
        (
            "color_by_random",
            "Color by Object",
            &[],
            "shading random viewport",
            1,
            "Each object in a color of its own",
            |l, _| color_by(l, "random"),
        ),
        (
            "color_by_material",
            "Color by Material",
            &[],
            "shading viewport",
            1,
            "Shapes in the plain color of what they are made of, without its textures",
            |l, _| color_by(l, "material"),
        ),
        (
            "toggle_cavity",
            "Cavity",
            &[],
            "ambient occlusion ao ridge valley curvature edges corners shading",
            1,
            "In Solid and Color, edges that stand out are lighter and corners darker, so that small cuts and bevels can be read",
            |l, _| {
                let solid = &mut l.view_mut().solid;
                let on = !solid.is("cavity");
                solid.set("cavity", on.into()).expect("it is a switch");
            },
        ),
        (
            "flip_matcap",
            "Flip MatCap",
            &[],
            "shading mirror solid light",
            1,
            "In Solid and Color with a MatCap, its light comes from the other side",
            |l, _| {
                let solid = &mut l.view_mut().solid;
                let on = !solid.is("flip");
                solid.set("flip", on.into()).expect("it is a switch");
            },
        ),
        (
            "solid_options",
            "Solid Options",
            &[],
            "shading viewport cavity ridge valley reach color popover settings matcap studio light flat rotation",
            1,
            "How shapes look in Solid and Color, in this view",
            |l, _| l.opens = Some(Opens::Solid),
        ),
        (
            "toggle_xray",
            "X-Ray",
            &["Alt+Z"],
            "transparent see through",
            1,
            "Shapes let through what is behind them",
            |l, _| {
                let view = l.view_mut();
                view.xray = !view.xray;
            },
        ),
        (
            "xray_clearer",
            "X-Ray Clearer",
            &[],
            "transparent see through opacity",
            1,
            "With X-ray on, more is seen through shapes",
            |l, _| l.view_mut().see_through(1.25),
        ),
        (
            "xray_denser",
            "X-Ray Denser",
            &[],
            "transparent see through opacity",
            1,
            "With X-ray on, shapes hide more of what is behind them",
            |l, _| l.view_mut().see_through(0.8),
        ),
        (
            "toggle_overlays",
            "Overlays",
            &["Shift+Alt+Z"],
            "hide clean guides",
            1,
            "Show or hide everything that lies over the shapes, all at once",
            |l, _| {
                let view = l.view_mut();
                view.overlays = !view.overlays;
            },
        ),
        (
            "toggle_grid",
            "Grid",
            &[],
            "ground floor",
            2,
            "Show or hide the grid",
            |l, _| {
                let view = l.view_mut();
                view.grid = !view.grid;
            },
        ),
        (
            "toggle_axes",
            "Axes",
            &[],
            "lines world x y z",
            2,
            "Show or hide the lines of X, Y and Z",
            |l, _| {
                let view = l.view_mut();
                view.axes = !view.axes;
            },
        ),
        (
            "toggle_origins",
            "All Origins",
            &[],
            "pivot dots parents relationship lines",
            2,
            "Show the origins of all objects, with a line to each one's parent",
            |l, _| {
                let view = l.view_mut();
                view.origins = !view.origins;
            },
        ),
        (
            "toggle_names",
            "Names",
            &[],
            "labels text",
            2,
            "Show the names of objects in the view",
            |l, _| {
                let view = l.view_mut();
                view.names = !view.names;
            },
        ),
        (
            "toggle_counts",
            "Statistics",
            &[],
            "count objects memory points edges faces triangles volume area weight mass",
            2,
            "Show how many objects and nodes there are, and of what is picked the points, edges, faces, area, volume and weight",
            |l, _| {
                let view = l.view_mut();
                view.counts = !view.counts;
            },
        ),
        (
            "toggle_sizes",
            "Sizes of What Is Picked",
            &[],
            "length area distance gap angle radius measure edge face",
            2,
            "Show how long the picked edges and how big the picked faces are, and how far two picked parts are apart",
            |l, _| {
                let view = l.view_mut();
                view.sizes = !view.sizes;
            },
        ),
        (
            "toggle_stripes",
            "Stripes",
            &[],
            "zebra smoothness continuity curvature reflection kink surface check",
            2,
            "Show shapes as if lamps were mirrored in them. Lines that break show a kink, lines with a corner a sudden bend",
            |l, _| {
                let view = l.view_mut();
                view.stripes = !view.stripes;
            },
        ),
        (
            "toggle_wires",
            "Wireframe",
            &[],
            "edges mesh lines topology overlay creases seams",
            2,
            "Dark lines over Solid and Color, along the edges of shapes, where their steps meet, and around the faces of meshes",
            |l, _| {
                let solid = &mut l.view_mut().solid;
                let on = !solid.is("wires");
                solid.set("wires", on.into()).expect("it is a switch");
            },
        ),
        (
            "toggle_sides",
            "Front and Back of Faces",
            &[],
            "face orientation normals flipped inside out direction",
            2,
            "Show faces in blue from the front and in red from the back. A solid is blue from everywhere outside",
            |l, _| {
                let view = l.view_mut();
                view.sides = !view.sides;
            },
        ),
        (
            "toggle_lens_blur",
            "Depth of Field in View",
            &[],
            "lens blur focus sharp camera f-stop rendered",
            2,
            "Rendered blurs what the lens of the camera you look through blurs. Off, all is sharp while you work; renders keep it",
            |l, _| {
                let view = l.view_mut();
                view.lens_blur = !view.lens_blur;
            },
        ),
        (
            "toggle_peaking",
            "Focus Peaking",
            &[],
            "sharp focus plane distance highlight camera depth of field",
            2,
            "Marks what is sharp in the camera you look through",
            |l, _| {
                let view = l.view_mut();
                view.peaking = !view.peaking;
            },
        ),
        (
            "show_shapes",
            "Show Shapes",
            &[],
            "visibility kind",
            3,
            "Show objects with a shape in this view",
            |l, _| {
                let all = &mut l.view_mut().shows;
                all.shapes = !all.shapes;
            },
        ),
        (
            "show_empties",
            "Show Empties",
            &[],
            "visibility kind",
            3,
            "Show empties in this view",
            |l, _| {
                let all = &mut l.view_mut().shows;
                all.empties = !all.empties;
            },
        ),
        (
            "pick_shapes",
            "Pick Shapes",
            &[],
            "selectability kind",
            4,
            "Let clicks in this view pick objects with a shape",
            |l, _| {
                let all = &mut l.view_mut().picks;
                all.shapes = !all.shapes;
            },
        ),
        (
            "pick_empties",
            "Pick Empties",
            &[],
            "selectability kind",
            4,
            "Let clicks in this view pick empties",
            |l, _| {
                let all = &mut l.view_mut().picks;
                all.empties = !all.empties;
            },
        ),
    ];
    rows("Overlays", all).collect()
}

/// Puts an object where a view looks from, turned as it looks: its Z toward the person, its Y up.
fn align_to_view() -> Command {
    Command {
        at: Where::View,
        words: "camera lamp aim place object",
        refuses: |s| s.active.is_none().then_some("Nothing is picked"),
        inputs: vec![
            maybe(text("object", "Object", "The active one when left out")),
            maybe(text(
                "view",
                "View",
                "The three axes of the view, right, up and back, and the eye, twelve numbers",
            )),
        ],
        ..plain(
            "align_to_view",
            "Align Object to View",
            ("View", 2),
            "Put the active object where you look from, turned as you look",
            Run::Change(|e, a| {
                let id = match (a.text("object"), &e.state.active) {
                    ("", None) => bail!("Which object?"),
                    ("", Some(active)) => active.clone(),
                    (id, _) => id.into(),
                };
                let view = a.0.get("view").and_then(Value::numbers::<12>);
                let view = view.ok_or_else(|| anyhow!("A view is twelve numbers: its axes and where it looks from"))?;
                super::places::free(e, &id)?;
                let mut object = e.object(&id)?;
                let was = object.transform();
                let size = lengths(&e.frame_of(&id).turn);
                let to = Matrix {
                    turn: std::array::from_fn(|r| std::array::from_fn(|c| view[c * 3 + r] * size[c])),
                    at: [view[9], view[10], view[11]],
                };
                let held = e.carried(&id).back();
                let place = held.and_then(|h| was.at(&h.of(&to)));
                let place = place.ok_or_else(|| anyhow!("{} or its parent has a scale of zero", e.label(&id)))?;
                object.set_transform(&object.unlocked(&was, place));
                e.put_object(&id, object);
                Ok(())
            }),
        )
    }
}

/// Places to look from that are kept with the scene.
fn saved() -> Vec<Command> {
    let one = |id, name, help, inputs, run| Command {
        words: "bookmark camera",
        inputs,
        ..plain(id, name, ("View", 4), help, Run::Change(run))
    };
    vec![
        Command {
            menu: None,
            ..plain(
                "list_views",
                "Saved Views",
                ("", 0),
                "The saved views in the order of their keys, in meters and radians",
                Run::Answer(|s, _| Ok(Value::List(kept(&s.scene).into()))),
            )
        },
        one(
            "save_view",
            "Save View",
            "Keep where this view looks from, with the scene. Alt and a digit go back to it",
            vec![
                text("name", "Name", "View 1, View 2 and so on when left out"),
                maybe(text(
                    "view",
                    "View",
                    "Its target, distance, yaw, pitch and fov, in meters and radians",
                )),
            ],
            |e, a| {
                let camera = match a.0.get("view") {
                    Some(Value::Map(all)) => Camera::read(all),
                    _ => None,
                };
                let mut new = camera
                    .ok_or_else(|| anyhow!("A view has a target, a distance, a yaw and a pitch"))?
                    .write();
                let mut all = views(e);
                let called = |all: &[Value], name: &str| {
                    all.iter()
                        .position(|v| of(v).text("name").is_some_and(|n| **n == *name))
                };
                let name = match a.text("name").trim() {
                    "" => (1..)
                        .map(|i| format!("View {i}"))
                        .find(|n| called(&all, n).is_none())
                        .expect("one is free"),
                    name => name.to_owned(),
                };
                new.set("name", name.as_str().into());
                match called(&all, &name) {
                    Some(i) => all[i] = Value::Map(new),
                    None => all.push(Value::Map(new)),
                }
                e.scene().set_top("views", Value::List(all.into()));
                Ok(())
            },
        ),
        one(
            "rename_view",
            "Rename Saved View...",
            "Give a saved view another name",
            vec![
                text("name", "Name", "What it is called now"),
                text("label", "New Name", "Its new name"),
            ],
            |e, a| {
                let (mut all, to) = (views(e), a.text("label").trim().to_owned());
                let at = named(&all, a.text("name"))?;
                if to.is_empty() || named(&all, &to).is_ok_and(|i| i != at) {
                    bail!("Give it a name that no other saved view has");
                }
                let mut view = of(&all[at]).clone();
                view.set("name", to.as_str().into());
                all[at] = Value::Map(view);
                e.scene().set_top("views", Value::List(all.into()));
                Ok(())
            },
        ),
        one(
            "remove_view",
            "Remove Saved View...",
            "Forget a saved view",
            vec![text("name", "Name", "Which one")],
            |e, a| {
                let mut all = views(e);
                all.remove(named(&all, a.text("name"))?);
                e.scene().set_top("views", Value::List(all.into()));
                Ok(())
            },
        ),
    ]
}

fn views(e: &Edit) -> Vec<Value> {
    kept(&e.state.scene).to_vec()
}

fn kept(scene: &Scene) -> &[Value] {
    scene.top("views").and_then(Value::list).unwrap_or_default()
}

fn of(view: &Value) -> &Map {
    static NONE: LazyLock<Map> = LazyLock::new(Map::default);
    match view {
        Value::Map(all) => all,
        _ => &NONE,
    }
}

fn named(all: &[Value], name: &str) -> Result<usize> {
    let at = all
        .iter()
        .position(|v| of(v).text("name").is_some_and(|n| **n == *name.trim()));
    at.ok_or_else(|| anyhow!("There is no saved view {name}"))
}
