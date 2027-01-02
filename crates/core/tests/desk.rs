// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does to a scene: it is done once, can be undone, and never keeps the window waiting.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Args, Ask, Desk, Edit, Preferences, Run, Script, State, Where, change, command, commands, search};
use orrastra_nodes::{Anchor, Time, places};
use orrastra_scene::{Matrix, Name, Object, Scene, V3, Value, minus, turned};
use orrastra_strokes::{Brush, Point, Stroke};

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

/// Waits until the desk has done what it was asked.
fn until(desk: &Desk, what: impl Fn(&State) -> bool) -> Arc<State> {
    let began = Instant::now();
    loop {
        let now = desk.now();
        if what(&now) {
            return now;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "it never came; notice: {:?}",
            desk.notice()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Does a command as the desk does: with new ids for what it makes.
fn go(edit: &mut Edit, id: &str, args: Args) {
    let args = command(id).unwrap_or_else(|| panic!("no {id}")).ready(&args);
    change(edit, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
}

fn refused(edit: &mut Edit, id: &str, args: Args) -> String {
    let args = command(id).unwrap().ready(&args);
    let before = edit.state.clone();
    let why = change(edit, id, &args).expect_err(id).to_string();
    edit.state = before;
    why
}

fn id(state: &State, label: &str) -> Name {
    let mut all = state.scene.called(label);
    all.next()
        .unwrap_or_else(|| panic!("nothing is called {label}"))
        .clone()
}

/// From an object's shape to the world, at the first frame.
fn world(scene: &Scene, id: &str) -> Matrix {
    places(scene, Time::first(scene)).world(id).unwrap()
}

/// Where an object stands: the middle of a plain solid, in meters.
fn center(state: &State, label: &str) -> V3 {
    world(&state.scene, &id(state, label)).at
}

/// Everything a change is asked with, enough to run each command once.
fn some_of_each() -> Vec<(&'static str, Args)> {
    let by = |x| args([("by", x)]);
    let objects = |all: &str| args([("objects", all.into())]);
    let of = |object: &str, param: &str, value: Value| {
        args([("object", object.into()), ("param", param.into()), ("value", value)])
    };
    let stroke = {
        let mut stroke = Stroke::new(Brush::default());
        for x in [-0.1, 0.1] {
            stroke.points.push(Point {
                at: [x, 0.0, 1.0],
                out: [0.0, 0.0, 1.0],
                radius: 0.1,
                apart: 0.02,
                pressure: 1.0,
                tilt: [0.0; 2],
                turn: 0.0,
                time: 0.0,
            });
        }
        Value::Map(stroke.write()).write_short()
    };
    vec![
        ("add_cube", args([])),
        ("paint_stroke", args([("stroke", stroke.as_str().into())])),
        ("sculpt_stroke", args([("stroke", stroke.as_str().into())])),
        ("sculpt_mask_invert", args([])),
        ("sculpt_move", args([("by", [0.0, 0.0, 0.1].into())])),
        (
            "sculpt_rotate",
            args([("by", [0.0, 20.0, 30.0].into()), ("about", [0.0, 0.0, 1.0].into())]),
        ),
        ("sculpt_scale", args([("by", [1.0, 1.0, 0.5].into())])),
        ("sculpt_mask_clear", args([])),
        ("add_cube", args([])),
        (
            "sculpt_project",
            args([("object", "Cube".into()), ("onto", "Cube.001".into())]),
        ),
        ("delete", args([])),
        ("select", args([("objects", "Cube".into())])),
        ("sculpt_take_off", args([])),
        ("delete", args([])),
        ("select", args([("objects", "Cube".into())])),
        ("create_camera", args([("name", "Eye".into())])),
        ("aim_camera", args([("eye", [0.0, -9.0, 2.0].into())])),
        ("focus_camera", args([("on", "Cube".into())])),
        (
            "direct_camera",
            args([("shot", Value::read(r#"[{"do": "shake"}]"#).unwrap())]),
        ),
        ("create_camera", args([("name", "Other".into()), ("use", false.into())])),
        (
            "cut_to_camera",
            args([("camera", "Other".into()), ("frame", 9.0.into())]),
        ),
        ("remove_cut", args([("frame", 20.0.into())])),
        ("use_camera", args([])),
        (
            "set_view_settings",
            args([("settings", Value::read(r#"{"thirds": true}"#).unwrap())]),
        ),
        ("delete", args([("objects", "Eye, Other".into())])),
        ("select", args([("objects", "Cube".into())])),
        (
            "set_custom",
            args([
                ("object", "Cube".into()),
                ("name", "Weight".into()),
                ("value", 2.5.into()),
            ]),
        ),
        ("set_custom", args([("name", "Shot".into()), ("value", "A".into())])),
        ("remove_custom", args([("name", "Shot".into())])),
        ("delete", args([("objects", "Cube".into())])),
        ("keep_script", args([("name", "a".into()), ("code", "print(1)".into())])),
        ("remove_script", args([("name", "a".into())])),
        ("add_cube", args([])),
        ("add_cylinder", args([])),
        ("move", by([1.0, 0.0, 0.5].into())),
        ("rotate", by([0.0, 0.0, 45.0].into())),
        ("scale", by([2.0, 2.0, 2.0].into())),
        ("rename", args([("label", "Pipe".into())])),
        (
            "lay_on",
            args([
                ("my_side", Value::List(vec![1.0.into(); 9].into())),
                ("its_side", Value::List(vec![(-1.0).into(); 9].into())),
            ]),
        ),
        ("rename_many", args([("find", "Pipe".into()), ("behind", "s".into())])),
        ("rename_many", args([("new_name", "Pipe".into())])),
        ("set_object_param", of("Pipe", "rotation_mode", "QUATERNION".into())),
        ("new_material", args([("stuff", "oak".into())])),
        (
            "set_material_param",
            args([
                ("material", "Oak".into()),
                ("param", "principled.roughness".into()),
                ("value", 0.25.into()),
            ]),
        ),
        ("add_material_layer", args([("material", "Oak".into()), ("of", "primer".into())])),
        ("add_material_layer", args([("material", "Oak".into()), ("of", "paint".into())])),
        ("move_on_material", args([("material", "Oak".into()), ("item", "layers".into()), ("way", "down".into())])),
        ("remove_on_material", args([("material", "Oak".into()), ("item", "layers".into())])),
        ("add_material_finish", args([("material", "Oak".into()), ("finish", "brushed".into())])),
        ("set_default_material", args([("material", "Oak".into())])),
        ("give_material", args([])),
        ("use_material_nodes", args([("material", "Oak".into())])),
        ("copy_material", args([])),
        (
            "feed_material",
            args([("material", "Oak".into()), ("param", "surface".into())]),
        ),
        ("give_material", args([("material", "Oak".into())])),
        ("remove_material", args([("material", "Oak".into())])),
        ("origin_to_geometry", args([])),
        ("origin_to_side", args([("x", "HIGH".into())])),
        ("set_cursor", args([("location", [0.2, 0.0, 1.0].into())])),
        ("cursor_to_selected", args([])),
        ("cursor_to_active", args([])),
        ("cursor_to_grid", args([])),
        ("selected_to_cursor", args([])),
        ("selected_together", args([])),
        ("selected_to_active", args([])),
        ("selected_to_grid", args([])),
        ("cursor_to_zero", args([])),
        (
            "set_work_plane",
            args([
                ("location", [0.0, 0.0, 1.0].into()),
                ("rotation", [0.0, 30.0, 0.0].into()),
            ]),
        ),
        ("keep_work_plane", args([("name", "Roof".into()), ("new", KEPT.into())])),
        ("work_plane_to_cursor", args([])),
        ("work_plane_to_active", args([])),
        ("use_work_plane", args([("name", "Roof".into())])),
        ("forget_work_plane", args([("name", "Roof".into())])),
        ("work_plane_to_floor", args([])),
        ("set_cursor", args([("location", [0.0, 0.0, 1.0].into())])),
        ("origin_to_cursor", args([])),
        ("set_origin", args([("at", [0.0, 0.0, 3.0].into())])),
        ("apply_location", args([])),
        ("apply_rotation", args([])),
        ("apply_scale", args([])),
        ("move", by([1.0, 0.0, 0.5].into())),
        ("to_deltas", args([])),
        ("rotate", by([0.0, 0.0, 45.0].into())),
        ("apply_rotation_scale", args([])),
        ("apply_all", args([])),
        ("geometry_to_origin", args([])),
        ("set_frames", args([("start", 1.into()), ("end", 12.into())])),
        ("insert_key", args([("frame", 1.0.into())])),
        ("set_key", of("Pipe", "location.x", 2.0.into())),
        ("set_in_between", args([("in_between", "bounce".into())])),
        ("extend_keys", args([("how", "cycle".into())])),
        ("shift_time", by(2.5.into())),
        (
            "delete_setting_key",
            args([
                ("object", "Pipe".into()),
                ("param", "location.x".into()),
                ("frame", 3.5.into()),
            ]),
        ),
        ("delete_key", args([("frame", 3.5.into())])),
        (
            "set_channel",
            args([
                ("object", "Pipe".into()),
                ("param", "scale.x".into()),
                ("keys", "[[1, 1], [5, 2]]".into()),
            ]),
        ),
        ("clear_keys", args([])),
        ("add_empty", args([])),
        ("select", objects("Empty,Pipe")),
        ("select_parts", args([("parts", Value::List([].into()))])),
        (
            "hide_parts",
            args([(
                "parts",
                Value::read(r#"[{"kind": "face", "of": [{"shape": "a", "face": "+z"}]}]"#).unwrap(),
            )]),
        ),
        ("show_parts", args([])),
        ("add_constraint", args([("type", "child_of".into())])),
        ("add_constraint", args([("type", "limit_location".into())])),
        ("move_constraint", args([])),
        ("mute_constraint", args([])),
        ("clear_inverse", args([("constraint", "2".into())])),
        ("set_inverse", args([("constraint", "2".into())])),
        ("apply_constraint", args([("bake_keys", true.into())])),
        ("remove_constraint", args([])),
        ("parent_from_here", args([("frame", 4.0.into())])),
        ("clear_parent_from_here", objects("Empty")),
        ("bake_motion", args([])),
        ("clear_constraints", args([])),
        ("clear_keys", args([])),
        ("set_origins", args([("points", "0.1, 0, -0.2".into())])),
        ("move_origin", by([0.0, 0.2, 0.0].into())),
        ("rotate_origin", by([0.0, 30.0, 0.0].into())),
        ("reset_origin", args([])),
        ("origin_to_pivot", args([("pivot", [0.0, 0.0, 1.0].into())])),
        ("duplicate", args([])),
        ("duplicate_linked", args([])),
        ("make_single_user", args([])),
        ("add_paint_layer", args([])),
        ("show_paint", args([])),
        ("duplicate_layers", args([])),
        ("add_mask", args([("mask", "dust".into())])),
        ("remove_paint", args([])),
        ("turn_towards", args([("at", [3.0, 4.0, 5.0].into())])),
        ("randomize", args([])),
        ("match_active", args([])),
        (
            "paste_place",
            args([(
                "piece",
                "Matrix(((1, 0, 0, 2), (0, 1, 0, 3), (0, 0, 1, 4), (0, 0, 0, 1)))".into(),
            )]),
        ),
        ("mirror", args([("copy", true.into())])),
        ("move", by([1.0, 0.0, 0.0].into())),
        ("repeat_copy", args([("count", 2.into())])),
        ("group", args([("label", "Shelf".into())])),
        ("new_collection", args([("label", "Hall".into())])),
        ("new_collection", args([])),
        ("rename_collection", args([("label", "Corner".into())])),
        ("color_collections", args([("color", "Blue".into())])),
        (
            "move_to_collection",
            args([("collection", "Corner".into()), ("before", "Cube".into())]),
        ),
        ("link_to_collection", args([("collection", "Shelf".into())])),
        ("remove_from_collection", args([])),
        (
            "move_collections",
            args([("collections", "Shelf".into()), ("inside", "Hall".into())]),
        ),
        ("isolate_collection", args([("collection", "Shelf".into())])),
        ("show_only_collection", args([])),
        ("show_collection_too", args([])),
        ("show_collection_too", args([])),
        ("select_collection", args([("collections", "Shelf".into())])),
        (
            "set_switch",
            args([
                ("collections", "Hall".into()),
                ("switch", "render".into()),
                ("children", true.into()),
            ]),
        ),
        ("order_objects", args([])),
        ("select", args([("objects", "Pipe,Cube".into())])),
        ("deselect_collection", args([("collections", "Shelf".into())])),
        ("pick_collections", args([("collections", "Hall".into())])),
        ("delete_collection", args([("collections", "Corner".into())])),
        ("select", args([("objects", "Pipe,Cube".into())])),
        ("make_links", args([("what", "Collections".into())])),
        ("group", args([])),
        ("ungroup", args([])),
        ("delete_collection_hierarchy", args([])),
        ("select", objects("Cube,Pipe")),
        ("parent", args([])),
        ("select", objects("Pipe")),
        ("select_all_children", args([])),
        ("clear_parent", objects("Cube")),
        ("parent_without_inverse", args([])),
        ("clear_origin", objects("Cube")),
        ("clear_parent_jump", objects("Cube")),
        ("parent_to_empty", args([])),
        ("add_empty", args([])),
        ("add_light", args([])),
        ("add_point_light", args([])),
        ("add_sky", args([])),
        ("add_smoke", args([])),
        ("add_fire", args([])),
        ("add_fog", args([])),
        ("add_sky_picture", args([("path", "day.hdr".into())])),
        ("add_flag", args([])),
        ("add_net", args([])),
        ("add_diffusion", args([])),
        ("add_bounce_card", args([])),
        (
            "add_sun_light",
            args([("looks_at", [0.0, 1.0, 2.0].into()), ("looks_wide", 3.0.into())]),
        ),
        (
            "add_spot_light",
            args([("aim", [1.0; 3].into()), ("power", 40.0.into())]),
        ),
        ("paste", args([("piece", PIECE.into())])),
        ("select", objects("Pipe,Cube")),
        ("cut", args([])),
        ("extrude", args([("parts", top()), ("distance", 0.25.into())])),
        ("inset_faces", args([("parts", top()), ("width", 0.1.into())])),
        ("offset_faces", args([("parts", top()), ("distance", 0.1.into())])),
        (
            "tilt_faces",
            args([("parts", top()), ("tilt_x", 5.0.into()), ("new", TILT.into())]),
        ),
        ("remove_parts", args([("parts", top_of(TILT))])),
        (
            "bridge_faces",
            args([(
                "parts",
                Value::List(["+x", "-x"].map(|side| part("Cube", &[side]).write()).to_vec().into()),
            )]),
        ),
        ("clear_location", args([])),
        ("clear_rotation", args([])),
        ("clear_scale", args([])),
        ("add_sphere", args([])),
        (
            "align_to_view",
            args([("view", Value::read("[0, 1, 0, 0, 0, 1, 1, 0, 0, 5, 0, 1]").unwrap())]),
        ),
        (
            "save_view",
            args([(
                "view",
                Value::read(r#"{"target": [1, 2, 3], "distance": 4, "yaw": 0.5, "pitch": 0.2}"#).unwrap(),
            )]),
        ),
        (
            "rename_view",
            args([("name", "View 1".into()), ("label", "Door".into())]),
        ),
        (
            "save_view",
            args([(
                "view",
                Value::read(r#"{"target": [0, 0, 0], "distance": 9, "yaw": 0, "pitch": 1}"#).unwrap(),
            )]),
        ),
        ("remove_view", args([("name", "View 1".into())])),
        ("add_cone", args([])),
        ("add_torus", args([])),
        ("add_capsule", args([])),
        ("select", objects("Cone,Torus")),
        ("hide", args([])),
        ("show_all", args([])),
        ("hide_others", args([])),
        ("show_all", args([])),
        (
            "bevel",
            args([
                ("parts", Value::List([part("Cube", &["+x", "+z"]).write()].into())),
                ("size", 0.1.into()),
            ]),
        ),
        ("select", objects("Cube")),
        ("toggle_view", args([])),
        ("toggle_view", args([])),
        ("toggle_render", args([])),
        ("select_all", args([])),
        ("select_none", args([])),
        ("select_invert", args([])),
        ("select_type", args([("type", "SOLID".into())])),
        ("select_pattern", args([("pattern", "c*e".into())])),
        ("select", objects("Cone")),
        ("select_same_type", args([])),
        ("save_selection", args([("name", "Solids".into())])),
        (
            "rename_selection",
            args([("name", "Solids".into()), ("label", "All".into())]),
        ),
        ("select_saved", args([("name", "All".into())])),
        ("delete_selection", args([("name", "All".into())])),
        ("select", objects("Cone,Torus")),
        ("parent", args([])),
        ("select_children", args([])),
        ("select_parent", args([])),
        ("extend_to_children", args([])),
        ("extend_to_parent", args([])),
        ("select_all_children", args([])),
        ("select_siblings", args([])),
        ("clear_parent", args([])),
        ("select", objects("Cone")),
        ("duplicate_linked", args([])),
        ("select_linked", args([])),
        ("select_none", args([])),
        (
            "add_ruler",
            args([
                ("start", [0.0, 0.0, 1.0].into()),
                ("end", [0.0, 2.0, 1.0].into()),
                ("new", RULER.into()),
            ]),
        ),
        (
            "change_ruler",
            args([("ruler", RULER.into()), ("corner", [0.0; 3].into())]),
        ),
        ("remove_rulers", args([])),
        ("unlock_all", args([])),
        ("add_cube", args([("new", TIED.into())])),
        ("select", objects("Torus")),
        ("cut_with", args([("objects", format!("{TIED},Torus").as_str().into())])),
        ("select", objects("Torus")),
        ("swap_cutter", args([])),
        ("swap_cutter", args([])),
        ("untie", args([])),
        ("select", objects(&format!("{TIED},Torus"))),
        ("join_with", args([("cutters", "solid".into())])),
        ("select", objects(&format!("{TIED},Torus"))),
        ("keep_inside", args([("cutters", "hidden".into())])),
        ("untie", args([])),
        ("select", objects(&format!("{TIED},Torus"))),
        ("slice_with", args([])),
        ("delete", objects(&format!("{TIED},Torus Piece"))),
        ("select", objects("Cone,Torus")),
        ("join", args([])),
        ("separate_joined", args([])),
        (
            "separate_boxes",
            args([
                ("objects", "Torus".into()),
                (
                    "pieces",
                    Value::read("[[[[-1, 0, 0, 2, 9, 9, 0, 0, 0]], [[1, 0, 0, 2, 9, 9, 0, 0, 0]]]]").unwrap(),
                ),
            ]),
        ),
        ("delete", args([])),
        ("delete_hierarchy", objects("Capsule")),
        ("set_unloaded", objects("Sphere")),
        (
            "put_down",
            args([
                ("objects", "Sphere".into()),
                ("moves", Value::List([[0.0, 0.0, -1.0].into()].into())),
            ]),
        ),
        ("load", objects("Sphere")),
        ("link_scene", args([("path", "/tmp/district.orrastra".into())])),
        (
            "add_model",
            args([
                ("path", "/tmp/rock.glb".into()),
                (
                    "materials",
                    Value::read(
                        r#"{"Moss": {"look": {"roughness": 0.9}, "pictures": {"color": {"image": "/tmp/moss.png"}}}}"#,
                    )
                    .unwrap(),
                ),
            ]),
        ),
        (
            "add_file_materials",
            args([
                ("path", "/tmp/fern.glb".into()),
                (
                    "materials",
                    Value::read(r#"{"Fern": {"look": {"roughness": 0.9}, "lost": ["sparkle"]}}"#).unwrap(),
                ),
                ("objects", "Cube".into()),
            ]),
        ),
        ("object_from_nodes", args([("nodes", "Cube".into())])),
        ("add_energy_surface", args([("objects", "Cube".into())])),
        ("curve_new", args([("radius", 0.05.into())])),
        (
            "curve_edit",
            args([("op", "extrude".into()), ("co", [0.4, 0.2, 0.1].into())]),
        ),
        ("curve_split", args([("point", 1.into())])),
        ("curve_join", args([])),
        ("delete", args([])),
        (
            "hang_cable",
            args([("objects", "Cube, Sphere".into()), ("kind", "chain".into())]),
        ),
        ("create_window", args([("kind", "monitor".into())])),
        (
            "add_materials",
            args([
                ("node", "rock".into()),
                ("materials", Value::read(r#"{"Bark": {}}"#).unwrap()),
            ]),
        ),
        (
            "add_model_objects",
            args([
                ("objects", "rock".into()),
                (
                    "trees",
                    Value::read(
                        r#"{"rock": [{"name": "Pile", "part": ""}, {"name": "Stone", "part": "Stone", "parent": 0, "materials": ["Moss"],
                            "place": {"location": [1, 2, 3]}, "keys": {"location.x": [[1, 1, "linear"], [9, 4, "linear"]]}}]}"#,
                    )
                    .unwrap(),
                ),
            ]),
        ),
        (
            "change_copy",
            args([("object", "district".into()), ("copy", "5/7".into())]),
        ),
        ("select_nodes", args([("nodes", "Cube".into())])),
        (
            "set_node_param",
            args([
                ("node", "Sphere".into()),
                ("param", "radius".into()),
                ("value", 0.7.into()),
            ]),
        ),
        (
            "set_expression",
            args([
                ("object", "Sphere".into()),
                ("param", "location.x".into()),
                ("text", "=ch(\"Cube.scale.x\") + F".into()),
            ]),
        ),
        (
            "lock_node_param",
            args([("node", "Sphere".into()), ("param", "radius".into())]),
        ),
        (
            "lock_object_param",
            args([("object", "Sphere".into()), ("param", "location".into())]),
        ),
        (
            "set_units",
            args([("length_unit", "cm".into()), ("separate_units", true.into())]),
        ),
        (
            "set_render_settings",
            args([
                ("spp", 64.into()),
                ("output", "shot_####.exr".into()),
                ("region", true.into()),
            ]),
        ),
        ("clear_render_region", args([])),
        (
            "set_colors",
            args([("view_transform", "AgX".into()), ("exposure", 1.5.into())]),
        ),
        ("move_nodes", args([("by", [10.0, 0.0, 0.0].into())])),
        (
            "add_node",
            args([("type", "field_boolean".into()), ("new", NODE.into())]),
        ),
        (
            "connect",
            args([
                ("source", "Sphere".into()),
                ("output", "field".into()),
                ("target", NODE.into()),
                ("input", "a".into()),
            ]),
        ),
        ("disconnect", args([("target", NODE.into()), ("input", "a".into())])),
        ("delete_nodes", args([("nodes", NODE.into())])),
        (
            "add_node",
            args([("type", "field_boolean".into()), ("new", NODE.into())]),
        ),
        ("keep_nodes", args([("nodes", NODE.into()), ("keep", true.into())])),
        ("add_node", args([("type", "field_boolean".into())])),
        ("remove_unused", args([])),
        ("set_note", args([("note", "For the film".into())])),
        ("change_paths", args([("paths", r#"{"/a/x.png": "/b/x.png"}"#.into())])),
    ]
    .into_iter()
    .chain(some_with_nodes())
    .chain(some_with_simulations())
    .collect()
}

/// The upper face of the box, as it is picked.
fn top() -> Value {
    top_of(BOX)
}

fn top_of(step: &str) -> Value {
    let face = format!(r#"{{"shape": "{step}", "face": "+z"}}"#);
    Value::read(&format!(
        r#"[{{"kind": "face", "of": [{face}], "rest": [0, 0, 1], "at": [0, 0, 1]}}]"#
    ))
    .unwrap()
}

/// Of the second box, which has its usual size of 1 m.
fn corner() -> Value {
    part_of_it("point", &["+x", "+y", "+z"], "[0.5, 0.5, 0.5]")
}

fn part_of_it(kind: &str, sides: &[&str], at: &str) -> Value {
    let of = sides
        .iter()
        .map(|side| format!(r#"{{"shape": "{BALL}", "face": "{side}"}}"#));
    let of: Vec<String> = of.collect();
    let corner = format!(
        r#"[{{"kind": "{kind}", "of": [{}], "rest": {at}, "at": {at}}}]"#,
        of.join(", ")
    );
    Value::read(&corner).unwrap()
}

/// Every command of the node editor, one after the other on a few nodes.
fn some_with_nodes() -> Vec<(&'static str, Args)> {
    let list = |all: &[&str]| Value::List(all.iter().map(|t| (*t).into()).collect());
    let nodes = |all: &[&str]| args([("nodes", list(all))]);
    let wire = |from: &str, to: &str, into: &str| Value::List([list(&[from, "field", to, into])].into());
    let add = |kind: &str, id: &str| args([("type", kind.into()), ("new", id.into()), ("at", [0.0, 900.0].into())]);
    let ends = |from: &str, to: &str, into: &str| {
        args([
            ("source", from.into()),
            ("output", "field".into()),
            ("target", to.into()),
            ("input", into.into()),
        ])
    };
    let with = |mut a: Args, more: &[(&str, Value)]| {
        more.iter().for_each(|(name, value)| a.0.set(name, value.clone()));
        a
    };
    let picked = || args([]);
    vec![
        ("add_node", add("field_box", BOX)),
        ("add_node", add("field_sphere", BALL)),
        ("add_node", add("field_boolean", BOTH)),
        ("add_node", add("field_transform", TURN)),
        ("connect", ends(BOX, BOTH, "a")),
        ("connect", ends(BALL, BOTH, "b")),
        ("insert_node", with(ends(BOX, BOTH, "a"), &[("node", TURN.into())])),
        (
            "set_wire_dots",
            args([
                ("wires", wire(TURN, BOTH, "a")),
                ("dots", Value::read("[[[5, 6]]]").unwrap()),
            ]),
        ),
        ("mute_wires", args([("wires", wire(TURN, BOTH, "a"))])),
        (
            "move_wires",
            args([("wires", wire(TURN, BOTH, "a")), ("source", BOX.into())]),
        ),
        ("cut_wires", args([("wires", wire(BALL, BOTH, "b"))])),
        ("link_nodes", nodes(&[BALL, BOTH])),
        ("detach_nodes", nodes(&[TURN])),
        ("order_wire", ends(BOX, BOTH, "a")),
        ("swap_node", with(nodes(&[BALL]), &[("type", "field_box".into())])),
        ("pull", args([("parts", top()), ("distance", 0.25.into())])),
        (
            "pull",
            args([("parts", corner()), ("by", [0.1; 3].into()), ("alone", true.into())]),
        ),
        (
            "loop_cut",
            args([("parts", part_of_it("edge", &["+y", "+z"], "[0.0, 0.5, 0.5]"))]),
        ),
        ("back_to_box", nodes(&[BALL])),
        ("mute_nodes", nodes(&[TURN])),
        ("number_node", args([("node", BALL.into()), ("number", 3.0.into())])),
        ("select", args([("objects", "Sphere".into())])),
        ("show_node", args([("node", BOTH.into())])),
        ("select_nodes", nodes(&[BOX])),
        ("select_downstream", picked()),
        ("select_upstream", picked()),
        ("select_same_nodes", picked()),
        ("invert_nodes", picked()),
        ("select_no_nodes", picked()),
        ("select_all_nodes", picked()),
        ("select_nodes", nodes(&[BOX, BALL])),
        ("align_nodes", picked()),
        ("arrange_nodes", picked()),
        ("rename_nodes", with(nodes(&[BOX]), &[("label", "Board".into())])),
        ("color_nodes", args([("color", "amber".into())])),
        ("comment_nodes", args([("comment", "Two of them".into())])),
        ("fold_nodes", picked()),
        ("hide_sockets", picked()),
        ("show_all_settings", picked()),
        ("show_pictures", picked()),
        ("widen_nodes", args([("width", 300.0.into())])),
        ("frame_nodes", args([("new", FRAME.into())])),
        (
            "size_frame",
            args([("frame", FRAME.into()), ("rect", [0.0, 0.0, 500.0, 500.0].into())]),
        ),
        ("put_in_frame", with(nodes(&[TURN]), &[("frame", FRAME.into())])),
        ("leave_frame", nodes(&[TURN])),
        ("add_note", args([("text", "Look here".into()), ("new", NOTE.into())])),
        (
            "set_sticky_note",
            args([("note", NOTE.into()), ("text", "And here".into())]),
        ),
        (
            "bookmark_nodes",
            args([
                ("name", "Start".into()),
                ("at", [1.0, 2.0].into()),
                ("zoom", 0.5.into()),
            ]),
        ),
        ("group_nodes", with(nodes(&[BOX, BALL]), &[("new", GROUP.into())])),
        ("put_in_group", with(nodes(&[TURN]), &[("group", GROUP.into())])),
        ("separate_nodes", nodes(&[TURN])),
        ("promote_param", args([("node", BOX.into()), ("param", "size".into())])),
        (
            "set_group_sockets",
            args([
                ("group", GROUP.into()),
                ("sockets", Value::List([list(&[BOX, "field", "Board"])].into())),
            ]),
        ),
        (
            "create_asset",
            args([
                ("group", GROUP.into()),
                ("name", "Two Boxes".into()),
                ("new", ASSET.into()),
            ]),
        ),
        ("edit_asset", args([("node", ASSET.into()), ("new", OPENED.into())])),
        ("finish_asset_edit", args([("group", OPENED.into())])),
        ("edit_asset", args([("node", ASSET.into()), ("new", OPENED.into())])),
        ("ungroup_nodes", nodes(&[OPENED])),
        ("create_zone", args([])),
        ("add_object", args([("type", "field_box".into())])),
        ("add_step", args([("type", "field_transform".into())])),
        ("add_section", args([("size", [1.5; 3].into()), ("reach", 0.2.into())])),
        ("remove_section", args([])),
        (
            "draw_cut",
            args([
                ("location", [0.0, 0.0, 50.0].into()),
                ("size", [200.0, 200.0].into()),
                ("until", "through".into()),
                ("new", HOLE.into()),
            ]),
        ),
        ("put_hardware", args([("location", [0.0, 0.0, 50.0].into())])),
        ("move_on_face", args([("by", [0.0, 0.2, 0.0].into())])),
        (
            "put_kit_piece",
            args([("location", [0.0, 0.0, 50.0].into()), ("piece", PIECE.into())]),
        ),
        (
            "swap_kit_piece",
            args([("piece", PIECE.into()), ("called", "Lid".into())]),
        ),
        (
            "pattern",
            args([("nodes", HOLE.into()), ("count", 4.into()), ("new", ROW.into())]),
        ),
        (
            "leave_out_copies",
            args([("node", ROW.into()), ("copies", "1, 2".into())]),
        ),
        (
            "change_copies",
            args([("node", ROW.into()), ("copies", "3".into()), ("turn", 45.0.into())]),
        ),
        (
            "bring_back_copies",
            args([("node", ROW.into()), ("copies", "2".into())]),
        ),
        ("mirror_part", args([("new", MIRROR.into())])),
        ("move_mirror", args([("node", MIRROR.into()), ("by", (-1.0).into())])),
        (
            "draw_cut",
            args([
                ("location", [-9.0, 0.0, 50.0].into()),
                ("size", [1.0, 1.0].into()),
                ("new", NOTCH.into()),
            ]),
        ),
        ("one_side_only", args([("nodes", NOTCH.into())])),
        ("on_both_sides", args([("nodes", NOTCH.into())])),
        (
            "draw_cut",
            args([
                ("location", [0.0, 0.0, 50.0].into()),
                ("size", [200.0, 200.0].into()),
                ("until", "through".into()),
                ("mode", "extract".into()),
            ]),
        ),
        ("piece_of_cut", args([])),
        // the box is given two steps, which change places, are done again and for another, and go
        ("add_object", args([("type", "field_box".into())])),
        ("rename", args([("label", "Other Plate".into())])),
        (
            "add_object",
            args([("type", "field_box".into()), ("new", PLATE.into())]),
        ),
        ("rename", args([("label", "Plate".into())])),
        ("follow_part", {
            let top = format!(
                r#"[{{"object": "Plate", "kind": "face", "of": [{{"shape": "{PLATE_BOX}", "face": "+z"}}], "rest": [0, 0, 0.5], "at": [0, 0, 0.5]}}]"#
            );
            args([("objects", "Other Plate".into()), ("parts", Value::read(&top).unwrap())])
        }),
        (
            "add_step",
            args([("type", "field_transform".into()), ("new", LIFT.into())]),
        ),
        (
            "add_step",
            args([("type", "field_transform".into()), ("new", LEAN.into())]),
        ),
        ("move_steps", with(nodes(&[LEAN]), &[("after", PLATE.into())])),
        ("duplicate_steps", nodes(&[LEAN])),
        ("copy_steps", with(nodes(&[LEAN]), &[("objects", "Other Plate".into())])),
        ("delete_steps", nodes(&[LIFT])),
        (
            "add_step",
            args([("type", "cut".into()), ("object", "Plate".into()), ("new", HOOK.into())]),
        ),
        ("attach_step", {
            let top = format!(
                r#"[{{"object": "Plate", "kind": "face", "of": [{{"shape": "{PLATE_BOX}", "face": "+z"}}], "rest": [0, 0, 0.5], "at": [0, 0, 0.5], "out": [0, 0, 1]}}]"#
            );
            args([("node", HOOK.into()), ("on", Value::read(&top).unwrap())])
        }),
        ("add_paint_layer", args([("new", LOW.into())])),
        ("add_paint_layer", args([("new", HIGH.into())])),
        (
            "move_layers",
            with(nodes(&[HIGH]), &[("at", LOW.into()), ("where", "under".into())]),
        ),
        ("copy_layers", with(nodes(&[LOW]), &[("objects", "Other Plate".into())])),
        ("delete_layers", nodes(&[LOW])),
        ("duplicate_nodes", nodes(&[BOTH])),
        ("dissolve_nodes", nodes(&[TURN])),
    ]
}

/// What a bake writes into the scene, and what takes it out.
fn some_with_simulations() -> [(&'static str, Args); 3] {
    let bakes = [(END.into(), Value::from("ab"))].into_iter().collect();
    [
        ("add_node", args([("type", "sim_end".into()), ("new", END.into())])),
        ("keep_bakes", args([("bakes", Value::Map(bakes))])),
        ("free_bake", args([])),
    ]
}

const BOX: &str = "~00000000000000000000010000";
const BALL: &str = "~00000000000000000000020000";
const BOTH: &str = "~00000000000000000000030000";
const TURN: &str = "~00000000000000000000040000";
const FRAME: &str = "~00000000000000000000050000";
const NOTE: &str = "~00000000000000000000060000";
const GROUP: &str = "~00000000000000000000070000";
const ASSET: &str = "~00000000000000000000080000";
const OPENED: &str = "~00000000000000000000090000";

const HOLE: &str = "~00000000000000000000120000";
const MIRROR: &str = "~00000000000000000000130000";
const NOTCH: &str = "~00000000000000000000140000";
const ROW: &str = "~00000000000000000000110000";
const PLATE: &str = "~000000000000000000000b0000";
const PLATE_BOX: &str = "~000000000000000000000b0001";
const LIFT: &str = "~000000000000000000000c0000";
const LEAN: &str = "~000000000000000000000d0000";
const HOOK: &str = "~000000000000000000000e0000";
const TIED: &str = "~000000000000000000000c0001";
const LOW: &str = "~000000000000000000000f0000";
const HIGH: &str = "~00000000000000000000100000";
const TILT: &str = "~00000000000000000000110000";
const RULER: &str = "~000000000000000000000e0000";

const END: &str = "~000000000000000000000a0000";

const PIECE: &str =
    r#"{"graph": {"nodes": {"a": {"type": "field_box"}}, "objects": {"a": {"node": "a", "label": "Lid"}}}}"#;
const KEPT: &str = "~00000000000000000000000ac0";
const NODE: &str = "~00000000000000000000000abc";
const COPIES: &str = "~00000000000000000000000abf";
const OTHER: &str = "~00000000000000000000000abd";
const THIRD: &str = "~00000000000000000000000abe";

/// What scripts and recorded sessions rest on: a command is data, and gives the same again.
#[test]
fn commands_can_be_written_down_and_done_again() {
    let mut first = Edit::new(State::default());
    let mut journal = String::new();
    let all = some_of_each();
    for (id, args) in &all {
        let args = command(id).unwrap().ready(args);
        change(&mut first, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        let line = [("id".into(), Value::from(*id)), ("args".into(), Value::Map(args.0))];
        journal += &(Value::Map(line.into_iter().collect()).write_short() + "\n");
    }
    let mut second = Edit::new(State::default());
    for line in journal.lines() {
        let Value::Map(line) = Value::read(line).unwrap() else {
            panic!()
        };
        change(
            &mut second,
            line.text("id").unwrap(),
            &Args(line.map("args").unwrap().clone()),
        )
        .unwrap();
    }
    assert_eq!(first.state.scene.write(), second.state.scene.write());
    assert_eq!(first.state.nodes, second.state.nodes);
    assert_eq!(first.state.picked, second.state.picked);
    for c in commands().iter().filter(|c| matches!(c.run, Run::Change(_))) {
        assert!(all.iter().any(|(id, _)| *id == c.id), "{} is not in this test", c.id);
    }
}

/// A side of one thing on a side of another, in a family that is turned and sized: the spots meet and the sides face each other.
#[test]
fn a_side_is_laid_on_another() {
    let mut edit = Edit::new(State::default());
    for (name, turn) in [
        ("Shelf", [10.0, 20.0, 30.0]),
        ("Box", [-35.0, 5.0, 80.0]),
        ("Lid", [0.0; 3]),
    ] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", name.into())]));
        go(&mut edit, "scale", args([("by", [1.0, 0.5, 2.0].into())]));
        go(&mut edit, "rotate", args([("by", turn.into())]));
        go(&mut edit, "move", args([("by", [3.0, turn[0], 1.0].into())]));
    }
    go(
        &mut edit,
        "parent",
        args([("objects", "Lid".into()), ("to", "Box".into())]),
    );
    // a spot on the side of a cube that looks along X, the way out of it and the way of an edge
    let side = |edit: &Edit, name: &str| -> [V3; 3] {
        let all = corners(&edit.state, name);
        let of = |i: usize| all[i];
        let mid = |a: V3, b: V3| std::array::from_fn(|k| (a[k] + b[k]) / 2.0);
        // the corners count up along X, then Y, then Z
        [mid(of(1), of(7)), minus(of(1), of(0)), minus(of(3), of(1))]
    };
    let nine = |side: [V3; 3]| Value::List(side.concat().into_iter().map(Value::from).collect());
    let length = |v: V3| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let angle = |a: V3, b: V3| (0..3).map(|k| a[k] * b[k]).sum::<f64>() / length(a) / length(b);
    for (flush, edges, gap) in [(false, false, 0.0), (false, true, 0.0), (true, true, 0.25)] {
        let its = side(&edit, "Shelf");
        let input = args([
            ("objects", "Box".into()),
            ("my_side", nine(side(&edit, "Box"))),
            ("its_side", nine(its)),
            ("flush", flush.into()),
            ("edges", edges.into()),
            ("gap", gap.into()),
        ]);
        let lid = length(minus(corners(&edit.state, "Lid")[0], corners(&edit.state, "Box")[0]));
        go(&mut edit, "lay_on", input);
        let mine = side(&edit, "Box");
        assert!((length(minus(mine[0], its[0])) - gap).abs() < 1e-9);
        assert!((angle(mine[1], its[1]) - if flush { 1.0 } else { -1.0 }).abs() < 1e-9);
        if edges {
            assert!(angle(mine[2], its[2]).abs() > 1.0 - 1e-9);
        }
        // what hangs on it comes along
        let now = length(minus(corners(&edit.state, "Lid")[0], corners(&edit.state, "Box")[0]));
        assert!((now - lid).abs() < 1e-9);
    }
    // both look the same way, but for what rounding or a click leaves: half round, about an edge, so what was in line stays in line
    for off in [0.0, 1e-12, 1e-9, 1e-5] {
        let mut edit = Edit::new(State::default());
        for (name, x) in [("Shelf", 0.0), ("Box", 7.0)] {
            go(&mut edit, "add_cube", args([]));
            go(&mut edit, "rename", args([("label", name.into())]));
            go(&mut edit, "rotate", args([("by", [12.0, 20.0, 35.0].into())]));
            go(&mut edit, "move", args([("by", [x, 1.0, 2.0].into())]));
        }
        let (its, mut mine) = (side(&edit, "Shelf"), side(&edit, "Box"));
        mine[1][1] += off;
        let input = args([
            ("objects", "Box".into()),
            ("my_side", nine(mine)),
            ("its_side", nine(its)),
        ]);
        go(&mut edit, "lay_on", input);
        let now = side(&edit, "Box");
        assert!(length(minus(now[0], its[0])) < 1e-9);
        let tilt = length(orrastra_scene::across(now[1], its[1])) / length(now[1]) / length(its[1]);
        assert!(tilt < 1.1 * off + 1e-10, "{off}: {tilt}");
        assert!(angle(now[2], its[2]).abs() > 1.0 - 1e-9, "{off}: {now:?}");
    }
}

/// A constraint is turned off and the object stays where that had it; turned on again it is ruled by it as before.
#[test]
fn a_constraint_goes_off_without_a_jump() {
    let mut edit = Edit::new(State::default());
    for (name, x) in [("Lamp", 0.0), ("Hook", 4.0)] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", name.into())]));
        go(&mut edit, "rotate", args([("by", [0.0, 20.0, x].into())]));
        go(&mut edit, "move", args([("by", [x, 1.0, 2.0].into())]));
    }
    go(&mut edit, "select", args([("objects", "Lamp".into())]));
    let follows = args([("type", "copy_location".into()), ("to", "Hook".into())]);
    go(&mut edit, "add_constraint", follows);
    let held = corners(&edit.state, "Lamp");
    go(&mut edit, "mute_constraint", args([("stay", true.into())]));
    assert!(same_place(&corners(&edit.state, "Lamp"), &held));
    go(&mut edit, "move", args([("by", [0.0, 0.0, 5.0].into())]));
    assert!(!same_place(&corners(&edit.state, "Lamp"), &held));
    go(&mut edit, "mute_constraint", args([]));
    assert!(same_place(&corners(&edit.state, "Lamp"), &held));
}

/// No silent going back: where a constraint says what a number is, moving the thing says so. A number that still counts says nothing.
#[test]
fn moving_what_a_constraint_holds_says_why_it_stays() {
    let desk = Desk::open(|| ());
    for label in ["Arm", "Lamp"] {
        desk.run("add_cube", []);
        desk.run("rename", [("label", label.into())]);
    }
    desk.run(
        "add_constraint",
        [("type", "copy_location".into()), ("to", "Arm".into())],
    );
    until(&desk, |n| {
        n.last.as_ref().is_some_and(|l| l.command.id == "add_constraint")
    });
    let now = desk.now();
    let lamp = now.scene.called("Lamp").next().unwrap().clone();
    let rule = now
        .scene
        .objects()
        .get(&lamp)
        .unwrap()
        .constraints()
        .next()
        .unwrap()
        .id()
        .to_owned();
    desk.run(
        "set_object_param",
        [
            ("object", "Lamp".into()),
            ("param", format!("constraints.{rule}.use_z").as_str().into()),
            ("value", false.into()),
        ],
    );
    desk.run("move", [("by", [0.0, 0.0, 2.0].into())]);
    let heard = |desk: &Desk| desk.messages().iter().any(|m| m.text.contains("says where it stands"));
    until(&desk, |n| n.last.as_ref().is_some_and(|l| l.command.id == "move"));
    assert!(!heard(&desk), "{:?}", desk.messages());
    desk.run("move", [("by", [1.0, 0.0, 0.0].into())]);
    until(&desk, |_| heard(&desk));
    let now = desk.now();
    let held = places(&now.scene, Time::first(&now.scene)).overruled(&lamp);
    let held: Vec<&str> = held.iter().map(|(channel, _)| &**channel).collect();
    assert_eq!(held, ["location.x", "location.y"]);
}

/// Rules for many names at once, also when they trade places, and none is there twice.
#[test]
fn many_get_new_names_by_a_rule() {
    let mut edit = Edit::new(State::default());
    for name in ["Leg_01", "Leg_02", "leg.007"] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", name.into())]));
    }
    let ids: Vec<Name> = ["Leg_01", "Leg_02", "leg.007"]
        .map(|l| edit.state.scene.called(l).next().unwrap().clone())
        .into();
    let labels = |edit: &Edit| -> Vec<String> { ids.iter().map(|id| edit.state.scene.label(id).to_string()).collect() };
    let mut rename = |rules: Vec<(&str, Value)>| {
        let all = [("all", true.into())].into_iter().chain(rules);
        let all: Args = all.map(|(k, v)| (Name::from(k), v)).collect();
        go(&mut edit, "rename_many", all);
        labels(&edit)
    };
    let found = rename(vec![("find", "leg".into()), ("replace", "Foot $1".into())]);
    assert_eq!(found, ["Foot $1_01", "Foot $1_02", "Foot $1.007"]);
    let turned = [
        ("find", r"foot \$1.0*(\d+)".into()),
        ("replace", "$1 of table".into()),
        ("pattern", true.into()),
        ("letters", "TITLE".into()),
    ];
    assert_eq!(rename(turned.into()), ["1 Of Table", "2 Of Table", "7 Of Table"]);
    // each gets the name another has now
    let trade = [
        ("new_name", "Of Table".into()),
        ("number_all", true.into()),
        ("first_number", 9i64.into()),
    ];
    assert_eq!(rename(trade.into()), ["Of Table 09", "Of Table 10", "Of Table 11"]);
    let trade = [
        ("new_name", "Of Table".into()),
        ("number_all", true.into()),
        ("first_number", 10i64.into()),
    ];
    assert_eq!(rename(trade.into()), ["Of Table 10", "Of Table 11", "Of Table 12"]);
    let ends = [
        ("strip", "NUMBER".into()),
        ("in_front", "Old ".into()),
        ("behind", "!".into()),
    ];
    let ends = rename(ends.into());
    assert_eq!(ends[0], "Old Of Table!");
    assert!(ends[1] != ends[0] && ends[2] != ends[1], "{ends:?}");
    for (find, says) in [("(", "pattern"), (".*", "Nothing would be left")] {
        let rule = args([("all", true.into()), ("find", find.into()), ("pattern", true.into())]);
        let why = refused(&mut edit, "rename_many", rule);
        assert!(why.contains(says), "{why}");
    }
}

/// Numbers go down the scene list, however it was picked, or in the order of the picks when asked.
#[test]
fn many_are_numbered_as_the_list_has_them() {
    let mut edit = Edit::new(State::default());
    for name in ["D", "B 10", "A", "C", "B 9"] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", name.into())]));
    }
    let named = ["A", "B 9", "B 10", "C", "D"];
    let by_hand = ["D", "B 10", "A", "C", "B 9"];
    let picked = ["C", "A", "D", "B 10", "B 9"];
    for (order, names) in [(None, named), (Some("BY_HAND"), by_hand), (Some("PICKED"), picked)] {
        let mut edit = Edit::new(State::clone(&edit.state));
        let ids = names.map(|l| edit.state.scene.called(l).next().unwrap().clone());
        go(
            &mut edit,
            "select",
            args([("objects", picked.join(",").as_str().into())]),
        );
        let mut all = args([("new_name", "Leg".into()), ("number_all", true.into())]);
        if let Some(order) = order {
            all.0.set("order", order.into());
        }
        go(&mut edit, "rename_many", all);
        let found = ids.map(|id| edit.state.scene.label(&id).to_string());
        assert_eq!(found, ["Leg 1", "Leg 2", "Leg 3", "Leg 4", "Leg 5"], "{order:?}");
    }
}

/// What goes along is copied too when asked, and among the copies it is as among the originals. Deleting says who went by it.
#[test]
fn a_family_is_copied_whole_and_nobody_is_left_without_a_word() {
    let desk = Desk::open(|| {});
    for name in ["Hand", "Arm", "Eye"] {
        desk.run("add_cube", []);
        desk.run("rename", [("label", name.into())]);
    }
    desk.run("parent", [("objects", "Hand".into()), ("to", "Arm".into())]);
    desk.run("add_constraint", [("type", "track_to".into()), ("to", "Arm".into())]);
    desk.run("duplicate", [("objects", "Arm".into()), ("children", true.into())]);
    let now = until(&desk, |n| n.scene.objects().len() == 5);
    let parent = |state: &State, label: &str| {
        let id = state.scene.called(label).next().unwrap();
        state
            .scene
            .objects()
            .get(id)
            .unwrap()
            .parent()
            .map(|p| state.scene.label(p).to_string())
    };
    assert_eq!(parent(&now, "Hand.001").as_deref(), Some("Arm.001"));
    desk.run("delete", [("objects", "Arm".into())]);
    let now = until(&desk, |n| n.scene.objects().len() == 4);
    assert!(parent(&now, "Hand").is_none());
    let said = desk.messages();
    assert!(said.iter().any(|m| m.text.contains("Eye has a constraint")), "{said:?}");
}

/// What the journal rests on: whatever a command does is noted, and can be done and taken back from what was noted.
#[test]
fn every_change_can_be_written_down_and_taken_back() {
    let mut now = State::default();
    // objects that have a parent already get another: what they consist of then comes in another order
    let label = |to: &str| args([("label", to.into())]);
    let again = [
        ("add_cube", args([])),
        ("rename", label("First")),
        ("add_cube", args([])),
        ("rename", label("Child")),
        ("select", args([("objects", "Child,First".into())])),
        ("parent", args([])),
        ("to_deltas", args([])),
        ("select", args([("objects", "Child".into())])),
        ("parent_to_empty", args([])),
        ("select", args([("objects", "First".into())])),
        ("parent_to_empty", args([])),
    ];
    let paths = Value::Map([("C:/old/a.png".into(), "C:/new/a.png".into())].into_iter().collect());
    // a change of every place that names a file
    let files = [
        (
            "set_custom",
            args([("name", "Picture".into()), ("value", "C:/old/a.png".into())]),
        ),
        ("change_paths", args([("paths", paths)])),
        ("set_note", args([("note", "For the hall".into())])),
    ];
    // what is copied is deleted, which keeps its place, and another gets that place
    let node = |kind: &str, new: &str| args([("type", kind.into()), ("new", new.into())]);
    let copied = |from: &str| {
        args([
            ("source", from.into()),
            ("output", "geometry".into()),
            ("target", COPIES.into()),
            ("input", "things".into()),
        ])
    };
    let lost = [
        ("add_node", node("instance_on_points", COPIES)),
        ("add_node", node("scatter", OTHER)),
        ("connect", copied(OTHER)),
        ("delete_nodes", args([("nodes", OTHER.into())])),
        ("add_node", node("scatter", THIRD)),
        ("connect", copied(THIRD)),
    ];
    for (id, args) in some_of_each().into_iter().chain(again).chain(files).chain(lost) {
        let mut edit = Edit::new(now.clone());
        go(&mut edit, id, args);
        let (old, touched) = (now.scene, edit.state.scene.take_touched());
        let change = Value::Map(old.change_to(&edit.state.scene, touched)).write_short();
        let Value::Map(change) = Value::read(&change).unwrap() else {
            panic!()
        };
        let new = old.changed_by(&change, true).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert_eq!(new.write(), edit.state.scene.write(), "{id}");
        assert_eq!(new.numbers(), edit.state.scene.numbers(), "{id}");
        let again = new.changed_by(&change, false).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert_eq!(again.write(), old.write(), "{id} taken back");
        now = edit.state;
    }
    assert!(now.scene.outside().contains_key("C:/new/a.png"));
    let wires: Vec<_> = now.scene.wires_in(COPIES).collect();
    assert!(
        wires.len() == 1 && &*wires[0].from == THIRD,
        "it took the lost one's place"
    );
}

/// An origin that is moved by hand goes where the hand went and turns as far as it turned, also in an object that is turned, sized
/// unevenly and mirrored.
#[test]
fn an_origin_goes_where_the_hand_puts_it() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    for (param, value) in [
        ("location", [1.0, 2.0, 3.0]),
        ("rotation", [20.0, 30.0, 40.0]),
        ("scale", [2.0, -1.0, 0.5]),
        ("origin_rotation", [0.0, 25.0, 10.0]),
    ] {
        let args = args([
            ("object", "Cube".into()),
            ("param", param.into()),
            ("value", value.into()),
        ]);
        go(&mut edit, "set_object_param", args);
    }
    let cube = id(&edit.state, "Cube");
    let stands = |edit: &Edit| {
        let frame = places(&edit.state.scene, Time::first(&edit.state.scene))
            .frame(&cube)
            .unwrap();
        (frame.at, frame.apart().unwrap().0)
    };
    let same = |a: (V3, orrastra_scene::Turn), b: (V3, orrastra_scene::Turn)| {
        let turns = (0..3).all(|r| far(a.1[r], b.1[r]) < 1e-7);
        assert!(far(a.0, b.0) < 1e-9 && turns, "{a:?} is not {b:?}");
    };
    let shape = corners(&edit.state, "Cube");
    let (at, turn) = stands(&edit);
    go(&mut edit, "move_origin", args([("by", [0.5, -1.0, 2.0].into())]));
    let at = orrastra_scene::plus(at, [0.5, -1.0, 2.0]);
    same(stands(&edit), (at, turn));
    let by = turned([0.0, 0.0, 70.0]);
    go(&mut edit, "rotate_origin", args([("by", [0.0, 0.0, 70.0].into())]));
    let turn = orrastra_scene::after(&by, &turn);
    same(stands(&edit), (at, turn));
    // along its own axes, and turned to face a way with the point that lands held
    let own = [("orientation", "LOCAL".into()), ("by", [0.0, 0.0, 1.0].into())];
    go(&mut edit, "move_origin", args(own));
    let at = orrastra_scene::plus(at, turn.map(|row| row[2]));
    same(stands(&edit), (at, turn));
    go(&mut edit, "move_origin", args([("facing", [0.0, -1.0, 0.0].into())]));
    assert!(far(stands(&edit).1.map(|row| row[2]), [0.0, -1.0, 0.0]) < 1e-7);
    assert!(same_place(&corners(&edit.state, "Cube"), &shape));
    // the side is one of the shape's own, wherever that points now
    let side = [("x", "HIGH".into()), ("y", "LOW".into()), ("z", "HIGH".into())];
    go(&mut edit, "origin_to_side", args(side));
    assert!(shape.iter().any(|corner| far(stands(&edit).0, *corner) < 1e-9));
}

/// Ten copies in the same step stand in equal steps, also where a step turns and sizes, in a slanted family. So do as many at once,
/// and those between.
#[test]
fn copies_go_on_in_equal_steps() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.run("scale", [("by", [1.0, 3.0, 0.5].into())]);
    desk.run("rotate", [("by", [20.0, 30.0, 40.0].into())]);
    desk.run("add_cube", []);
    desk.run("select", [("objects", "Cube.001, Cube".into())]);
    desk.run("parent", []);
    desk.run("select", [("objects", "Cube.001".into())]);
    desk.run("duplicate_linked", []);
    desk.run("move", [("by", [0.3, -0.1, 0.7].into())]);
    desk.run(
        "rotate",
        [("by", [5.0, 0.0, 36.0].into()), ("about", [2.0, 1.0, 0.0].into())],
    );
    desk.run("scale", [("by", [1.1, 1.1, 1.1].into())]);
    let last = |desk: &Desk| {
        while desk.behind() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let now = desk.now();
        world(&now.scene, &now.picked[0])
    };
    let first = world(
        &until(&desk, |s| s.scene.objects().len() == 3).scene,
        &id(&desk.now(), "Cube.001"),
    );
    let step = last(&desk).of(&first.back().unwrap());
    let mut there = first;
    let mut stood = vec![last(&desk)];
    for i in 0..10 {
        desk.run("repeat_last", []);
        stood.push(last(&desk));
        assert_eq!(desk.now().scene.objects().len(), 4 + i, "{:?}", desk.notice());
    }
    for now in &stood {
        there = step.of(&there);
        assert!(now.same(&there, 10.0), "{now:?} is not {there:?}");
    }
    // ten steps to undo, and then all at once
    (0..10).for_each(|_| desk.run("undo", []));
    until(&desk, |s| s.scene.objects().len() == 3);
    desk.run("repeat_copy", [("count", 10.into())]);
    assert!(last(&desk).same(&stood[10], 10.0));
    desk.run("undo", []);
    // four more between: five steps make the whole way
    desk.run("repeat_copy", [("count", 4.into()), ("where", "BETWEEN".into())]);
    assert!(last(&desk).same(&stood[0], 1.0));
    let now = desk.now();
    let mut all: Vec<Matrix> = (3..7)
        .map(|i| world(&now.scene, &id(&now, &format!("Cube.{i:03}"))))
        .collect();
    all.push(stood[0]);
    let small = all[0].of(&first.back().unwrap());
    let mut there = first;
    for now in &all {
        there = small.of(&there);
        assert!(now.same(&there, 10.0), "{now:?} is not {there:?}");
    }
}

/// A ring closes without two in one place, a stair climbs, and numbers stay as they were typed.
#[test]
fn copies_make_a_row_a_ring_and_a_stair() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    let start = edit.state.clone();
    let places_of = |edit: &Edit| -> Vec<Matrix> {
        let scene = &edit.state.scene;
        let all = scene.objects().iter().map(|(id, _)| world(scene, id));
        all.collect()
    };
    let row = args([
        ("by", [6.0, 0.0, 0.0].into()),
        ("count", 3.into()),
        ("fill", true.into()),
    ]);
    go(&mut edit, "duplicate", row);
    let mut xs: Vec<f64> = places_of(&edit).iter().map(|m| m.at[0]).collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!(xs, [0.0, 2.0, 4.0, 6.0]);
    let mut edit = Edit::new(start.clone());
    let ring = args([
        ("turn", [0.0, 0.0, 360.0].into()),
        ("about", [3.0, 0.0, 0.0].into()),
        ("by", [0.0, 0.0, 8.0].into()),
        ("grow", [2.0, 1.0, 1.0].into()),
        ("count", 7.into()),
        ("fill", true.into()),
    ]);
    go(&mut edit, "duplicate_linked", ring);
    let all = places_of(&edit);
    assert_eq!(all.len(), 8);
    let mut round: Vec<f64> = all
        .iter()
        .map(|m| m.at[1].atan2(m.at[0] - 3.0).to_degrees().rem_euclid(360.0))
        .collect();
    round.sort_by(f64::total_cmp);
    assert!(
        round
            .iter()
            .enumerate()
            .all(|(i, a)| (a - 45.0 * i as f64).abs() < 1e-9),
        "{round:?}"
    );
    let last = edit.object(&edit.state.picked[0]).unwrap().transform();
    assert_eq!(last.rotation.degrees().1, [0.0, 0.0, 315.0]);
    assert!((last.scale[0] - 2.0).abs() < 1e-12);
    // a turn about two axes shared out ends where the whole turn does
    let turns = |count: i64, fill: bool| {
        let mut edit = Edit::new(start.clone());
        let turn = ("turn", [90.0, 90.0, 0.0].into());
        go(
            &mut edit,
            "duplicate",
            args([turn, ("count", count.into()), ("fill", fill.into())]),
        );
        edit.object(&edit.state.picked[0]).unwrap().transform().rotation.turn()
    };
    let (once, shared) = (turns(1, false), turns(3, true));
    assert!(
        (0..9).all(|i| (once[i / 3][i % 3] - shared[i / 3][i % 3]).abs() < 1e-9),
        "{shared:?}"
    );
    // along axes that turn with each copy, four times a quarter comes back to the original
    let mut edit = Edit::new(start.clone());
    let way = [("by", [1.0, 0.0, 0.0].into()), ("turn", [0.0, 0.0, 90.0].into())];
    let [by, turn] = way;
    go(
        &mut edit,
        "duplicate",
        args([by, turn, ("orientation", "LOCAL".into()), ("count", 4i64.into())]),
    );
    let scene = &edit.state.scene;
    let round: Vec<Matrix> = scene
        .objects()
        .in_order()
        .iter()
        .map(|(id, _)| world(scene, id))
        .collect();
    let steps: Vec<f64> = round.windows(2).map(|two| far(two[0].at, two[1].at)).collect();
    assert!(steps.iter().all(|s| (s - 1.0).abs() < 1e-9), "{steps:?}");
    assert!(far(round[0].at, round[4].at) < 1e-9, "{round:?}");
    // no size and no picture without one
    let why = refused(&mut edit, "duplicate", args([("grow", [0.0; 3].into())]));
    assert!(why.contains("flat"), "{why}");
}

/// Across an axis every corner is on the other side as far away, turned and slanted things too, and twice is as before.
#[test]
fn a_mirror_shows_all_on_the_other_side() {
    let mut edit = Edit::new(State::default());
    for name in ["Top", "Leaf"] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", name.into())]));
        go(&mut edit, "move", args([("by", [1.0, 0.5, 2.0].into())]));
        go(&mut edit, "rotate", args([("by", [10.0, 20.0, 30.0].into())]));
        go(&mut edit, "scale", args([("by", [1.0, 2.0, 0.4].into())]));
    }
    go(
        &mut edit,
        "parent",
        args([("objects", "Leaf".into()), ("to", "Top".into())]),
    );
    let before = ["Top", "Leaf"].map(|o| corners(&edit.state, o));
    let over = |p: &V3| [4.0 - p[0], p[1], p[2]];
    let across = [("objects", "Leaf, Top".into()), ("about", [2.0, 0.0, 0.0].into())];
    go(&mut edit, "mirror", args(across.clone()));
    for (name, before) in ["Top", "Leaf"].iter().zip(&before) {
        let there: Vec<V3> = before.iter().map(over).collect();
        assert!(same_place(&corners(&edit.state, name), &there), "{name}");
    }
    go(&mut edit, "mirror", args(across));
    for (name, before) in ["Top", "Leaf"].iter().zip(&before) {
        assert!(same_place(&corners(&edit.state, name), before), "{name}");
    }
    // a straight one gets one size below zero and no rotation, whichever way it is mirrored
    go(&mut edit, "add_cube", args([]));
    for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
        go(&mut edit, "mirror", args([("axis", axis.into())]));
        let now = edit.object(&edit.state.picked[0]).unwrap().transform();
        assert_eq!(now.rotation.degrees().1, [0.0; 3]);
        assert!((0..3).all(|k| (now.scale[k] < 0.0) == (k <= i)), "{:?}", now.scale);
    }
    let many = edit.state.scene.objects().len();
    go(&mut edit, "mirror", args([("copy", true.into())]));
    assert_eq!(edit.state.scene.objects().len(), many + 1);
}

/// Apply Scale takes a mirror into a shape of more than one solid too. It once came out the wrong way round.
#[test]
fn a_mirror_goes_into_a_joined_shape() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "move", args([("by", [2.0, 3.0, 4.0].into())]));
    go(&mut edit, "select_all", args([]));
    go(&mut edit, "join", args([]));
    let spans = |edit: &Edit| {
        let scene = &edit.state.scene;
        let (id, object) = scene.objects().iter().next().unwrap();
        let (low, high) = scene.bounds(object.node().unwrap()).unwrap();
        let ends = [low, high].map(|p| world(scene, id).point(p));
        let edge = |pick: fn(f64, f64) -> f64| -> V3 { std::array::from_fn(|k| pick(ends[0][k], ends[1][k])) };
        [edge(f64::min), edge(f64::max)]
    };
    for axis in ["X", "Y", "Z"] {
        go(
            &mut edit,
            "mirror",
            args([("axis", axis.into()), ("about", [0.0; 3].into())]),
        );
        let before = spans(&edit);
        go(&mut edit, "apply_scale", args([]));
        for (now, was) in spans(&edit).iter().zip(&before) {
            assert!(far(*now, *was) < 1e-6, "{axis}: {now:?} was {was:?}");
        }
    }
}

/// The way an object's own axis points in the world.
fn own_way(state: &State, object: &str, axis: usize) -> V3 {
    let turn = world(&state.scene, &id(state, object)).apart().unwrap().0;
    turn.map(|row| row[axis])
}

/// The front points at the place, and the object stands upright, whichever way it was turned before.
#[test]
fn things_turn_towards_a_place() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "move", args([("by", [3.0, 1.0, 0.5].into())]));
    go(&mut edit, "rotate", args([("by", [30.0, 50.0, -70.0].into())]));
    let at = world(&edit.state.scene, &edit.state.picked[0]).at;
    let up = |by: V3| -> V3 { std::array::from_fn(|k| at[k] + by[k]) };
    let point = |edit: &mut Edit, by: V3, front: &str| {
        let to = [("at", up(by).into()), ("front", front.into())];
        go(edit, "turn_towards", args(to));
    };
    point(&mut edit, [4.0, 0.0, 0.0], "AUTO");
    assert!(far(own_way(&edit.state, "Cube", 1), [-1.0, 0.0, 0.0]) < 1e-9);
    assert!(far(own_way(&edit.state, "Cube", 2), [0.0, 0.0, 1.0]) < 1e-9);
    point(&mut edit, [0.0, 3.0, 4.0], "X");
    assert!(far(own_way(&edit.state, "Cube", 0), [0.0, 0.6, 0.8]) < 1e-9);
    assert!(far(own_way(&edit.state, "Cube", 2), [0.0, -0.8, 0.6]) < 1e-9);
    point(&mut edit, [0.0, 0.0, -2.0], "-Z");
    assert!(far(own_way(&edit.state, "Cube", 2), [0.0, 0.0, 1.0]) < 1e-9);
    assert_eq!(world(&edit.state.scene, &edit.state.picked[0]).at, at);
}

/// A copied place is that of Blender, comes back exactly, also as seen from another object and mirrored.
#[test]
fn a_place_is_copied_and_put_on_another() {
    let mut edit = Edit::new(State::default());
    for label in ["A", "B", "C"] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", label.into())]));
    }
    for (label, by) in [("A", [1.0, 2.0, 3.0]), ("B", [-4.0, 5.0, 0.5])] {
        go(&mut edit, "move", args([("objects", label.into()), ("by", by.into())]));
        go(
            &mut edit,
            "rotate",
            args([("objects", label.into()), ("by", by.map(|x| x * 20.0).into())]),
        );
        go(
            &mut edit,
            "scale",
            args([("objects", label.into()), ("by", by.map(|x| x.abs() + 1.0).into())]),
        );
    }
    let at = |edit: &Edit, label: &str| world(&edit.state.scene, &id(&edit.state, label));
    let (a, b, c) = (at(&edit, "A"), at(&edit, "B"), at(&edit, "C"));
    let row = |r: usize| format!("({}, {}, {}, {})", a.turn[r][0], a.turn[r][1], a.turn[r][2], a.at[r]);
    let piece = format!(
        "Matrix(({},\n        {},\n        {},\n        (0.0, 0.0, 0.0, 1.0)))",
        row(0),
        row(1),
        row(2)
    );
    let paste = |more: &[(&'static str, Value)]| {
        let all = [("objects", "C".into()), ("piece", piece.as_str().into())];
        all.into_iter()
            .chain(more.iter().cloned())
            .map(|(name, value)| (name.into(), value))
            .collect::<Args>()
    };
    go(
        &mut edit,
        "paste_place",
        paste(&[("scale", false.into()), ("rotation", false.into())]),
    );
    assert_eq!((at(&edit, "C").at, at(&edit, "C").turn), (a.at, c.turn));
    go(&mut edit, "paste_place", paste(&[("mirrored", "X".into())]));
    let mirrored = at(&edit, "C");
    assert!(far(mirrored.at, [-a.at[0], a.at[1], a.at[2]]) < 1e-9);
    assert!((mirrored.turn[1][1] - a.turn[1][1]).abs() < 1e-9 && (mirrored.turn[0][1] + a.turn[0][1]).abs() < 1e-9);
    go(&mut edit, "paste_place", paste(&[("beside", "B".into())]));
    assert!(at(&edit, "C").same(&b.of(&a), 1.0));
    go(
        &mut edit,
        "select",
        args([("objects", "C,A".into()), ("how", "new".into())]),
    );
    go(&mut edit, "match_active", args([]));
    assert!(at(&edit, "C").same(&a, 1.0));
    let why = refused(&mut edit, "paste_place", args([("piece", "hello".into())]));
    assert!(why.contains("Copy Place"), "{why}");
}

/// What is added goes where it was told, at its size, with the origin at its bottom if it should.
#[test]
fn a_new_thing_stands_as_it_was_told() {
    let mut edit = Edit::new(State::default());
    let how = [
        ("location", [1.0, 2.0, 3.0].into()),
        ("rotation", [90.0, 0.0, 0.0].into()),
        ("size", [2.0, 1.0, 3.0].into()),
        ("origin", "BOTTOM".into()),
    ];
    go(&mut edit, "add_cube", args(how));
    let object = edit.object(&edit.state.picked[0]).unwrap().transform();
    assert_eq!((object.location, object.scale), ([1.0, 2.0, 3.0], [1.0; 3]));
    let all = corners(&edit.state, "Cube");
    let ends = |k: usize| {
        all.iter()
            .fold([f64::MAX, f64::MIN], |[a, b], p| [a.min(p[k]), b.max(p[k])])
    };
    // lying on its back, its bottom looks along Y
    let is = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-9;
    assert!(
        is(ends(0), [0.0, 2.0]) && is(ends(1), [-1.0, 2.0]) && is(ends(2), [2.5, 3.5]),
        "{all:?}"
    );
}

/// What was joined comes apart where it stood, with the cut that came later on each, and the origin where it was.
#[test]
fn what_was_joined_comes_apart_again() {
    let mut edit = Edit::new(State::default());
    for at in [[0.0; 3], [5.0, 0.0, 0.0], [0.0, 7.0, 0.0]] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "move", args([("by", at.into())]));
        go(&mut edit, "rotate", args([("by", [0.0, 0.0, at[0] * 5.0].into())]));
    }
    let start = ["Cube", "Cube.001", "Cube.002"].map(|label| corners(&edit.state, label));
    go(
        &mut edit,
        "select",
        args([("objects", "Cube.001,Cube.002,Cube".into()), ("active", "Cube".into())]),
    );
    go(&mut edit, "join", args([]));
    go(&mut edit, "add_sphere", args([]));
    go(
        &mut edit,
        "select",
        args([("objects", "Sphere,Cube".into()), ("how", "new".into())]),
    );
    go(&mut edit, "cut", args([]));
    let origin = world(&edit.state.scene, &id(&edit.state, "Cube")).at;
    go(&mut edit, "separate_joined", args([]));
    let scene = &edit.state.scene;
    assert_eq!((scene.objects().len(), edit.state.picked.len()), (3, 3));
    for label in ["Cube", "Cube.001", "Cube.002"] {
        let id = id(&edit.state, label);
        assert_eq!(world(scene, &id).at, origin);
        let node = scene
            .nodes()
            .get(scene.objects().get(&id).unwrap().node().unwrap())
            .unwrap();
        assert_eq!(node.setting("mode").and_then(Value::text), Some("subtract"));
        // below the cut stands one of the three cubes
        let all = corners(&edit.state, label);
        assert!(start.iter().any(|was| same_place(was, &all)), "{label}: {all:?}");
    }
    let used = scene
        .nodes()
        .iter()
        .filter(|(id, _)| scene.wires_out(id).next().is_none())
        .count();
    assert_eq!(used, 3, "nothing is left over");
    let why = refused(&mut edit, "separate_joined", args([("objects", "Cube".into())]));
    assert!(why.contains("Loose Pieces"), "{why}");
}

/// The same number gives the same result, and nothing goes further than was said.
#[test]
fn chance_is_the_same_each_time_and_keeps_its_limits() {
    let made = |seed: f64| {
        let mut edit = Edit::new(State::default());
        for _ in 0..20 {
            go(&mut edit, "add_cube", args([]));
        }
        go(&mut edit, "select_all", args([]));
        let was = world(&edit.state.scene, &edit.state.picked[0]).at;
        let how = [
            ("location", [1.0, 2.0, 0.0].into()),
            ("rotation", [0.0, 0.0, 40.0].into()),
            ("scale", [2.0; 3].into()),
            ("seed", seed.into()),
        ];
        go(&mut edit, "randomize", args(how));
        let all = edit.state.picked.iter().map(|id| {
            let place = world(&edit.state.scene, id);
            let (_, scale, _) = place.apart().unwrap();
            assert!((0..3).all(|k| (place.at[k] - was[k]).abs() <= [1.0, 2.0, 0.0][k] + 1e-9));
            assert!(scale[0] >= 0.5 && scale[0] <= 2.0 && (scale[0] - scale[2]).abs() < 1e-9);
            place.at
        });
        all.collect::<Vec<_>>()
    };
    let one = made(7.0);
    assert_eq!(one, made(7.0));
    assert_ne!(one, made(8.0));
    assert!(one.iter().zip(&one[1..]).all(|(a, b)| a != b));
}

/// Only Places spreads a group and turns none of it; Leave Children moves a parent out from under what hangs on it.
#[test]
fn a_group_can_change_only_its_places_and_a_parent_only_itself() {
    let mut edit = Edit::new(State::default());
    for (label, at) in [("A", [2.0, 0.0, 0.0]), ("B", [4.0, 0.0, 0.0])] {
        go(&mut edit, "add_empty", args([]));
        go(&mut edit, "rename", args([("label", label.into())]));
        go(&mut edit, "move", args([("by", at.into())]));
    }
    let at = |edit: &Edit, label: &str| world(&edit.state.scene, &id(&edit.state, label));
    let both = |more: [(&'static str, Value); 2]| {
        let all = [
            ("objects", "A,B".into()),
            ("about", [0.0; 3].into()),
            ("only_places", true.into()),
        ];
        all.into_iter()
            .chain(more)
            .map(|(name, value)| (name.into(), value))
            .collect::<Args>()
    };
    go(
        &mut edit,
        "rotate",
        both([("by", [0.0, 0.0, 90.0].into()), ("orientation", "GLOBAL".into())]),
    );
    go(
        &mut edit,
        "scale",
        both([("by", [1.0, 3.0, 1.0].into()), ("orientation", "GLOBAL".into())]),
    );
    for (label, y) in [("A", 6.0), ("B", 12.0)] {
        let place = at(&edit, label);
        assert!(far(place.at, [0.0, y, 0.0]) < 1e-9, "{place:?}");
        assert_eq!(place.turn, Matrix::NONE.turn);
    }
    go(&mut edit, "parent", args([("objects", "B".into()), ("to", "A".into())]));
    let (parent, child) = (at(&edit, "A"), at(&edit, "B"));
    let one = |by: V3| {
        args([
            ("objects", "A".into()),
            ("by", by.into()),
            ("only_parents", true.into()),
        ])
    };
    go(&mut edit, "move", one([1.0, 2.0, 3.0]));
    go(&mut edit, "rotate", one([10.0, 20.0, 30.0]));
    go(&mut edit, "scale", one([2.0, 0.5, -1.0]));
    assert!(!at(&edit, "A").same(&parent, 1.0));
    assert!(at(&edit, "B").same(&child, 1.0));
}

/// What is near goes along by how far away it is; what hangs together goes as one, and what can't be seen or picked stays.
#[test]
fn what_is_near_goes_along_with_less() {
    let mut edit = Edit::new(State::default());
    for (label, x) in [
        ("A", 0.0),
        ("Near", 1.0),
        ("Hung", 1.5),
        ("Off", 1.2),
        ("Hidden", 0.5),
        ("Mine", 0.7),
        ("Base", -0.5),
    ] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", label.into())]));
        go(&mut edit, "move", args([("by", [x, 0.0, 0.0].into())]));
    }
    go(
        &mut edit,
        "move",
        args([("objects", "Off".into()), ("by", [5.0, 0.0, 0.0].into())]),
    );
    for (child, parent) in [("Hung", "Near"), ("Mine", "A"), ("A", "Base")] {
        go(
            &mut edit,
            "parent",
            args([("objects", child.into()), ("to", parent.into())]),
        );
    }
    go(&mut edit, "hide", args([("objects", "Hidden".into())]));
    let at = |edit: &Edit, label: &str| {
        let scene = &edit.state.scene;
        let stands = places(scene, Time::first(scene)).frame(&id(&edit.state, label));
        stands.unwrap()
    };
    let labels = ["A", "Near", "Hung", "Off", "Hidden", "Mine", "Base"];
    let all = |edit: &Edit| labels.map(|label| at(edit, label));
    let was = all(&edit);
    let near = |by: V3, falloff: &str| {
        args([
            ("objects", "A".into()),
            ("by", by.into()),
            ("pull_along", true.into()),
            ("reach", 2.0.into()),
            ("falloff", falloff.into()),
        ])
    };
    go(&mut edit, "move", near([0.0, 0.0, 4.0], "linear"));
    let up = |i: usize, edit: &Edit| all(edit)[i].at[2] - was[i].at[2];
    let went: Vec<f64> = (0..labels.len()).map(|i| up(i, &edit)).collect();
    // one meter away of two: half of it
    for (went, want) in went.iter().zip([4.0, 2.0, 2.0, 0.0, 0.0, 4.0, 0.0]) {
        assert!((went - want).abs() < 1e-9, "{went} {want} {labels:?}");
    }
    go(
        &mut edit,
        "move",
        args([("objects", "A".into()), ("by", [0.0, 0.0, -4.0].into())]),
    );
    go(
        &mut edit,
        "move",
        args([("objects", "Near".into()), ("by", [0.0, 0.0, -2.0].into())]),
    );
    let turned_by = |edit: &Edit| all(edit)[1].apart().map(|a| a.0[1][0]).unwrap();
    go(&mut edit, "rotate", near([0.0, 0.0, 60.0], "linear"));
    assert!((turned_by(&edit) - 0.5).abs() < 1e-9, "{}", turned_by(&edit)); // the sine of 30 degrees
    go(&mut edit, "scale", near([3.0, 3.0, 3.0], "constant"));
    let long = orrastra_scene::lengths(&at(&edit, "Near").turn);
    assert!(long.iter().all(|l| (l - 3.0).abs() < 1e-9), "{long:?}");
}

/// The corners of a cube in the world, whatever steps its shape has.
fn corners(state: &State, object: &str) -> Vec<V3> {
    let scene = &state.scene;
    let id = id(state, object);
    let mut node = scene.objects().get(&id).unwrap().node().unwrap().clone();
    let mut way = world(scene, &id);
    loop {
        let now = scene.nodes().get(&node).unwrap();
        let three = |name: &str| now.setting(name).and_then(Value::numbers::<3>).unwrap_or_default();
        let next = scene.wires_in(&node).next();
        let (at, turn) = if next.is_some() {
            ("translate", "rotate")
        } else {
            ("center", "rotation")
        };
        way = way.of(&Matrix {
            turn: turned(three(turn)),
            at: three(at),
        });
        let Some(next) = next else {
            let half = three("size").map(|s| s / 2.0);
            let corner = |i: usize| std::array::from_fn(|k| if i >> k & 1 == 0 { -half[k] } else { half[k] });
            return (0..8).map(|i| way.point(corner(i))).collect();
        };
        let s = now.setting("scale").and_then(Value::number).unwrap_or(1.0); // joined: its first shape
        way.turn = way.turn.map(|row| row.map(|x| x * s));
        node = next.from.clone();
    }
}

fn far(a: V3, b: V3) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Whether both cubes fill the same space. A mirrored one may have its corners in another order.
fn same_place(a: &[V3], b: &[V3]) -> bool {
    a.iter().all(|p| b.iter().any(|q| far(*p, *q) < 1e-8))
}

/// Uneven sizes bend right angles. The axes of the origin still turn as far as the hand turned them, on a plank too.
#[test]
fn an_origin_turns_as_far_as_asked_on_a_plank() {
    for size in [[4.0, 1.0, 0.1], [1.0, -0.2, 1.0]] {
        for (x, z) in [(15.0, 0.0), (45.0, 45.0), (60.0, 105.0), (75.0, 165.0)] {
            let mut edit = Edit::new(State::default());
            go(&mut edit, "add_cube", args([]));
            go(&mut edit, "scale", args([("by", size.into())]));
            let id = edit.state.picked[0].clone();
            let own = |edit: &Edit| edit.object(&id).unwrap().transform().frame().apart().unwrap().0;
            let was = own(&edit);
            go(&mut edit, "rotate_origin", args([("by", [x, 0.0, z].into())]));
            let (now, to) = (own(&edit), orrastra_scene::after(&turned([x, 0.0, z]), &was));
            let off = (0..9)
                .map(|i| (now[i / 3][i % 3] - to[i / 3][i % 3]).abs())
                .fold(0.0, f64::max);
            assert!(off < 1e-9, "{size:?} by {x}, {z}: {off:e} off");
        }
    }
}

/// The promise of Set Origin, Apply and parents: nothing moves on screen. Under everything that makes it hard: turned axes, uneven
/// and mirrored scales, deltas, slants from a stretched parent, and far from the middle of the world.
#[test]
fn origins_apply_and_parents_move_nothing() {
    let mut edit = Edit::new(State::default());
    for name in ["Top", "Middle", "Leaf"] {
        go(&mut edit, "add_cube", args([]));
        go(&mut edit, "rename", args([("label", name.into())]));
    }
    let place = |edit: &mut Edit, object: &str, all: &[(&str, Value)]| {
        for (param, value) in all {
            let args = args([
                ("object", object.into()),
                ("param", (*param).into()),
                ("value", value.clone()),
            ]);
            go(edit, "set_object_param", args);
        }
    };
    let top = [
        ("location", Value::from([12_000.0, -3.0, 2.0])),
        ("rotation", [20.0, 30.0, 40.0].into()),
        ("scale", [1.0, 3.0, 0.5].into()),
    ];
    let middle = [
        ("rotation_mode", Value::from("ZXY")),
        ("location", [1.0, 2.0, 3.0].into()),
        ("rotation", [15.0, 400.0, -25.0].into()),
        ("scale", [2.0, -1.0, 1.0].into()),
        ("delta_location", [0.0, 0.0, 0.25].into()),
        ("delta_rotation", [0.0, 5.0, 0.0].into()),
        ("delta_scale", [1.5, 1.0, 1.0].into()),
    ];
    let leaf = [
        ("location", Value::from([0.5, 0.0, -1.0])),
        ("rotation", [0.0, 0.0, 33.0].into()),
    ];
    place(&mut edit, "Top", &top);
    place(&mut edit, "Middle", &middle);
    place(&mut edit, "Leaf", &leaf);
    let all = ["Top", "Middle", "Leaf"];
    let seen = |edit: &Edit| all.map(|o| corners(&edit.state, o));
    let on = |object: &str| args([("objects", object.into())]);
    let under = |child: &str, parent: &str| args([("objects", child.into()), ("to", parent.into())]);
    let axes = |object: &str| {
        args([
            ("object", object.into()),
            ("param", "origin_rotation".into()),
            ("value", [10.0, 20.0, 30.0].into()),
        ])
    };
    let at = |object: &str| args([("objects", object.into()), ("at", [1.0, 2.0, 3.0].into())]);
    let by = |object: &str, by: V3| args([("objects", object.into()), ("by", by.into())]);
    let steps = [
        ("parent", under("Middle", "Top")),
        ("parent", under("Leaf", "Middle")),
        ("set_origin", at("Middle")),
        ("set_object_param", axes("Middle")), // under an uneven parent
        ("set_object_param", axes("Leaf")),
        ("move_origin", by("Middle", [0.5, -1.0, 2.0])),
        ("rotate_origin", by("Middle", [30.0, 0.0, -70.0])),
        ("move_origin", by("Leaf", [0.0, 0.0, 1.0])),
        ("origin_to_side", on("Middle,Leaf")),
        ("reset_origin", on("Leaf")),
        ("to_deltas", on("Leaf")),
        ("origin_to_geometry", on("Middle")),
        ("apply_location", on("Middle")),
        ("apply_rotation_scale", on("Middle")),
        ("duplicate_linked", on("Leaf")),
        ("set_origin", at("Leaf")), // the other one of the same shape stays too
        ("parent", under("Leaf", "Top")),
        ("clear_parent", on("Leaf")), // leaves a slant
        ("apply_all", on("Top")),
        ("clear_parent", on("Middle")),
        ("parent_to_empty", on("Middle,Top")),
        ("delete", on("Empty")),
    ];
    let start = seen(&edit);
    for (id, args) in steps {
        go(&mut edit, id, args);
        for ((name, now), before) in all.iter().zip(seen(&edit)).zip(&start) {
            assert!(same_place(&now, before), "{id} moved {name}: {before:?} is now {now:?}");
        }
        assert!(!same_place(&start[0], &start[1]));
    }
    let object = |edit: &Edit, name: &str| edit.object(&id(&edit.state, name)).unwrap().transform();
    let top = object(&edit, "Top");
    assert_eq!(
        (top.location, top.scale, top.rotation.degrees().1),
        ([0.0; 3], [1.0; 3], [0.0; 3])
    );
    assert!(
        corners(&edit.state, "Leaf.001")
            .iter()
            .zip(&start[2])
            .all(|(a, b)| far(*a, *b) < 1e-8)
    );
    // What can't be done says why, for all that are in the way, and changes nothing.
    go(
        &mut edit,
        "scale",
        args([("objects", "Leaf".into()), ("by", [2.0; 3].into())]),
    );
    let why = refused(&mut edit, "apply_scale", on("Leaf"));
    assert!(why.contains("2 objects share the shape of Leaf"), "{why}");
    let why = refused(&mut edit, "parent", under("Top", "Top"));
    assert!(why.contains("Pick the children first"), "{why}");
    go(&mut edit, "parent", under("Leaf", "Top"));
    let why = refused(&mut edit, "parent", under("Top", "Leaf"));
    assert!(why.contains("Leaf goes by Top"), "{why}");
}

/// Apply and Geometry to Origin on what isn't one plain solid of its own: joined, shared, and with keys on its size.
#[test]
fn any_shape_takes_a_turn_and_an_even_scale() {
    let mut edit = Edit::new(State::default());
    let on = |object: &str| args([("objects", object.into())]);
    for _ in 0..2 {
        go(&mut edit, "add_cube", args([]));
    }
    go(&mut edit, "add_sphere", args([]));
    go(&mut edit, "select", args([("objects", "Sphere,Cube".into())]));
    go(&mut edit, "join", args([]));
    go(&mut edit, "duplicate_linked", on("Cube"));
    let cube = edit.object(&id(&edit.state, "Cube.001")).unwrap();
    let keyed = cube.node().unwrap().clone();
    let keys = [
        ("node", Value::Text(keyed.clone())),
        ("param", "size.x".into()),
        ("keys", "[[0, 1.0], [24, 2.0]]".into()),
    ];
    go(&mut edit, "set_channel", args(keys));
    let all = ["Cube", "Cube.001", "Cube.002"];
    for (what, by) in [
        ("move", [2.0, 1.0, 0.0]),
        ("rotate", [10.0, 20.0, 30.0]),
        ("scale", [2.0; 3]),
    ] {
        go(
            &mut edit,
            what,
            args([("objects", "Cube,Cube.001".into()), ("by", by.into())]),
        );
    }
    let before = all.map(|o| corners(&edit.state, o));
    let own = args([("objects", "Cube,Cube.001".into()), ("single_user", true.into())]);
    go(&mut edit, "apply_all", own);
    for (name, was) in all.iter().zip(&before) {
        assert!(same_place(&corners(&edit.state, name), was), "{name} moved");
    }
    let size = edit.node(&keyed).unwrap().setting("size").cloned();
    assert_eq!(size, Some([1.0; 3].into()), "its keys would bring the old size back");
    let origin = |edit: &Edit, o: &str| edit.object(&id(&edit.state, o)).unwrap().transform();
    let was = origin(&edit, "Cube.001");
    go(&mut edit, "geometry_to_origin", on("Cube.001"));
    assert_eq!(origin(&edit, "Cube.001"), was);
    let now = corners(&edit.state, "Cube.001");
    let middle: V3 = std::array::from_fn(|i| now.iter().map(|c| c[i]).sum::<f64>() / 8.0);
    assert!(far(middle, was.frame().point([0.0; 3])) < 1e-9);
}

/// Children stay when a whole row of parents goes, whichever was picked first.
#[test]
fn deleting_parents_moves_no_child() {
    for gone in ["Top,Middle", "Middle,Top"] {
        let mut edit = Edit::new(State::default());
        for (name, at) in [
            ("Top", [5.0, 0.0, 0.0]),
            ("Middle", [0.0, 3.0, 0.0]),
            ("Leaf", [0.0, 0.0, 8.0]),
        ] {
            go(&mut edit, "add_cube", args([]));
            go(&mut edit, "move", args([("by", at.into())]));
            go(&mut edit, "rename", args([("label", name.into())]));
        }
        for (child, parent) in [("Middle", "Top"), ("Leaf", "Middle")] {
            let args = args([("objects", child.into()), ("to", parent.into())]);
            go(&mut edit, "parent_without_inverse", args);
        }
        let before = corners(&edit.state, "Leaf");
        go(&mut edit, "delete", args([("objects", gone.into())]));
        assert!(same_place(&corners(&edit.state, "Leaf"), &before), "{gone}");
    }
}

/// Zero hides an object, and typing one again brings it back with its children. What would divide by it is refused.
#[test]
fn a_scale_of_zero_destroys_nothing() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "add_sphere", args([]));
    go(
        &mut edit,
        "parent",
        args([("objects", "Sphere".into()), ("to", "Cube".into())]),
    );
    go(
        &mut edit,
        "move",
        args([("objects", "Sphere".into()), ("by", [3.0, 0.0, 0.0].into())]),
    );
    let start = edit.state.scene.write();
    let scale = |x: f64| {
        let value = [x, 1.0, 1.0].into();
        args([("object", "Cube".into()), ("param", "scale".into()), ("value", value)])
    };
    go(&mut edit, "set_object_param", scale(0.0));
    for (id, a) in [
        ("apply_scale", args([("objects", "Cube".into())])),
        ("move", args([("objects", "Sphere".into()), ("by", [1.0; 3].into())])),
    ] {
        let why = refused(&mut edit, id, a);
        assert!(why.contains("zero"), "{why}");
    }
    go(&mut edit, "clear_parent", args([("objects", "Sphere".into())]));
    let why = refused(
        &mut edit,
        "parent",
        args([("objects", "Sphere".into()), ("to", "Cube".into())]),
    );
    assert!(why.contains("scale is zero"), "{why}");
    let mut edit = Edit::new(State::default());
    *edit.scene() = Scene::read(&start).unwrap();
    go(&mut edit, "set_object_param", scale(0.0));
    go(&mut edit, "set_object_param", scale(1.0));
    assert_eq!(edit.state.scene.write(), start);
}

/// Moving, turning and scaling in the world, for one, for parents with children, and for what is locked.
#[test]
fn tools_work_in_the_world_whatever_the_parent_is() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "rotate", args([("by", [90.0, 0.0, 0.0].into())]));
    go(&mut edit, "rotate", args([("by", [0.0, 0.0, 90.0].into())]));
    go(
        &mut edit,
        "rotate",
        args([("by", [90.0, 0.0, 0.0].into()), ("about", [0.0, 1.0, 0.5].into())]),
    );
    // Worked out by hand: its X goes to Y and then up, its Y goes up and then to -Y.
    let turn = world(&edit.state.scene, &id(&edit.state, "Cube")).turn;
    let by_hand = [[0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]];
    assert!(
        (0..9).all(|i| (turn[i / 3][i % 3] - by_hand[i / 3][i % 3]).abs() < 1e-9),
        "{turn:?}"
    );
    assert!(far(center(&edit.state, "Cube"), [0.0, 1.0, -0.5]) < 1e-9);

    go(&mut edit, "add_sphere", args([]));
    go(&mut edit, "select", args([("objects", "Sphere,Cube".into())]));
    go(&mut edit, "parent", args([]));
    let before = center(&edit.state, "Sphere");
    go(&mut edit, "move", args([("by", [1.0, 2.0, 3.0].into())]));
    let moved: V3 = std::array::from_fn(|i| before[i] + [1.0, 2.0, 3.0][i]);
    assert!(
        far(center(&edit.state, "Sphere"), moved) < 1e-9,
        "the child of a picked parent moves once"
    );
    go(
        &mut edit,
        "move",
        args([("objects", "Sphere".into()), ("by", [0.0, 0.0, 1.0].into())]),
    );
    assert!(far(center(&edit.state, "Sphere"), [moved[0], moved[1], moved[2] + 1.0]) < 1e-9);

    // locks hold tools back, not what is typed
    let set = |param: &str, value: Value| args([("object", "Cube".into()), ("param", param.into()), ("value", value)]);
    let on = Value::List([true.into(), false.into(), false.into()].into());
    go(&mut edit, "set_object_param", set("lock_location", on));
    let at = center(&edit.state, "Cube");
    go(
        &mut edit,
        "move",
        args([("objects", "Cube".into()), ("by", [1.0, 1.0, 0.0].into())]),
    );
    assert!(far(center(&edit.state, "Cube"), [at[0], at[1] + 1.0, at[2]]) < 1e-9);
    go(&mut edit, "set_object_param", set("location", [7.0, 0.0, 0.0].into()));
    assert_eq!(center(&edit.state, "Cube")[0], 7.0);
}

/// What an outline drawn in the world does to objects that are turned, sized and mirrored, and to their copies.
#[test]
fn a_cut_is_drawn_in_the_world_and_belongs_to_each_object() {
    let mut edit = Edit::new(State::default());
    let cube = |edit: &mut Edit, x: f64, more: [(&str, Value); 2]| {
        go(edit, "add_cube", args([]));
        for (param, value) in more.into_iter().chain([("location", [x, 0.0, 0.0].into())]) {
            go(
                edit,
                "set_object_param",
                args([
                    ("object", Value::Text(edit.state.active.clone().unwrap())),
                    ("param", param.into()),
                    ("value", value),
                ]),
            );
        }
    };
    // two meters wide each. The second is mirrored and half as big, the third stands apart
    cube(
        &mut edit,
        0.0,
        [("rotation", [0.0, 0.0, 90.0].into()), ("scale", [1.0; 3].into())],
    );
    cube(
        &mut edit,
        1.5,
        [("rotation", [0.0; 3].into()), ("scale", [-0.5, 0.5, 0.5].into())],
    );
    cube(
        &mut edit,
        9.0,
        [("rotation", [0.0; 3].into()), ("scale", [1.0; 3].into())],
    );
    go(&mut edit, "select_all", args([]));
    let before = edit.state.scene.write();
    let l = "[[-0.4, -0.2], [0.8, -0.2], [0.8, 0.0], [0.0, 0.0], [0.0, 0.4], [-0.4, 0.4]]";
    let draw = |more: &[(&str, Value)]| {
        let mut all = args([
            ("location", [0.9, 0.0, 0.5].into()),
            ("shape", "drawn".into()),
            ("points", l.into()),
            ("depth", 0.25.into()),
        ]);
        more.iter().for_each(|(name, value)| all.0.set(name, value.clone()));
        all
    };
    go(&mut edit, "draw_cut", draw(&[]));
    let node = |edit: &Edit, label: &str| edit.object(&id(&edit.state, label)).unwrap().node().unwrap().clone();
    let kind = |edit: &Edit, label: &str| edit.node(&node(edit, label)).unwrap().kind.to_string();
    assert_eq!(
        [kind(&edit, "Cube"), kind(&edit, "Cube.001"), kind(&edit, "Cube.002")],
        ["cut", "cut", "field_box"]
    );

    // both have it at the same place in the world, as it was drawn
    let engine = |edit: &Edit, label: &str| {
        let frame = world(&edit.state.scene, &id(&edit.state, label));
        let step = edit.node(&node(edit, label)).unwrap();
        let of = |name: &str| step.setting(name).unwrap().numbers::<3>().unwrap();
        let own = Matrix {
            turn: turned(of("rotation")),
            at: of("center"),
        };
        let text = step.setting("points").and_then(Value::text).unwrap().to_owned();
        let points = Value::read(&text).unwrap();
        let all = points.outline().unwrap().swap_remove(0).into_iter().map(|p| {
            let [x, y] = p.at;
            frame.point(own.point([x, y, 0.0]))
        });
        let deep = step.setting("depth").and_then(Value::number).unwrap();
        (all.collect::<Vec<_>>(), frame.way(own.way([0.0, 0.0, deep])))
    };
    let drawn = Value::read(l).unwrap();
    for label in ["Cube", "Cube.001"] {
        let (points, out) = engine(&edit, label);
        assert!(far(out, [0.0, 0.0, 0.25]) < 1e-6, "{label}: {out:?}");
        for (p, was) in points.iter().zip(&drawn.outline().unwrap()[0]) {
            let [x, y] = was.at;
            assert!(far(*p, [0.9 + x, y, 0.5]) < 1e-6, "{label}: {p:?}");
        }
    }

    // a copy hangs on its own faces, not on those of the first
    let first = edit
        .state
        .scene
        .wires_in(&node(&edit, "Cube"))
        .next()
        .unwrap()
        .from
        .clone();
    let text = format!(r#"[{{"kind": "face", "of": [{{"shape": "{first}", "face": "+z"}}]}}]"#);
    let on = args([
        ("node", Value::Text(node(&edit, "Cube"))),
        ("param", "on".into()),
        ("value", Value::read(&text).unwrap()),
    ]);
    go(&mut edit, "set_node_param", on);
    go(&mut edit, "duplicate", args([("objects", "Cube".into())]));
    let copy = edit.state.active.clone().unwrap();
    let copy = edit.object(&copy).unwrap().node().unwrap().clone();
    let own = edit.state.scene.wires_in(&copy).next().unwrap().from.clone();
    let hangs = edit.node(&copy).unwrap().setting("on").unwrap().clone();
    assert_eq!(*Anchor::read(&hangs.list().unwrap()[0]).unwrap().handle.of[0].by, *own);
    assert_ne!(own, first);

    let mut edit = Edit::new(State {
        scene: Scene::read(&before).unwrap(),
        ..State::default()
    });
    let one = |label: &str| ("objects", Value::from(label));
    assert!(refused(&mut edit, "draw_cut", draw(&[one("Cube.002")])).contains("reaches none"));
    // drawn out of the face it adds, and a corner and how far on from there is the same as the middle and the whole
    let corner = [
        ("shape", "box".into()),
        ("centered", false.into()),
        ("size", [-0.4, 0.2].into()),
        ("depth", Value::from(-0.25)),
        one("Cube"),
    ];
    go(&mut edit, "draw_cut", draw(&corner));
    let step = edit.node(&node(&edit, "Cube")).unwrap();
    assert_eq!(step.setting("mode").and_then(Value::text), Some("add"));
    assert_eq!(step.setting("size"), Some(&[0.4, 0.2].into()));
    let middle =
        world(&edit.state.scene, &id(&edit.state, "Cube")).point(step.setting("center").unwrap().numbers().unwrap());
    assert!(far(middle, [0.7, 0.1, 0.5]) < 1e-9, "{middle:?}");
    let uneven = args([
        ("object", "Cube".into()),
        ("param", "scale".into()),
        ("value", [1.0, 2.0, 1.0].into()),
    ]);
    go(&mut edit, "set_object_param", uneven);
    assert!(refused(&mut edit, "draw_cut", draw(&[one("Cube")])).contains("Apply > Scale"));
}

/// A slice is an object of its own, with its origin in its middle, and hangs on the same step: the gap is one number for both.
#[test]
fn a_piece_of_a_cut_is_an_object() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    let cube = edit.state.active.clone().unwrap();
    let place = [("location", [3.0, 0.0, 1.0]), ("rotation", [0.0, 0.0, 90.0])];
    for (param, value) in place {
        let to = [
            ("object", Value::Text(cube.clone())),
            ("param", param.into()),
            ("value", value.into()),
        ];
        go(&mut edit, "set_object_param", args(to));
    }
    let slice = |mode: &str| {
        args([
            ("objects", Value::Text(cube.clone())),
            ("location", [3.2, 0.0, 1.5].into()),
            ("size", [0.2, 0.2].into()),
            ("depth", 0.4.into()),
            ("mode", mode.into()),
        ])
    };
    go(&mut edit, "draw_cut", slice("slice"));
    let piece = edit.state.active.clone().unwrap();
    assert_eq!(
        (edit.state.scene.label(&piece).to_string(), edit.state.picked.len()),
        ("Cube Piece".into(), 1)
    );
    let one = edit.object(&piece).unwrap();
    let at = world(&edit.state.scene, &piece).point(one.transform().origin);
    assert!(
        far(at, [3.2, 0.0, 1.3]) < 1e-9 && far(one.transform().location, at) < 1e-9,
        "{at:?}"
    );
    // its box isn't that of what it was cut from
    let of_piece = || args([("objects", Value::Text(piece.clone()))]);
    assert!(refused(&mut edit, "origin_to_geometry", of_piece()).contains("Center of Mass"));
    go(
        &mut edit,
        "origin_to_geometry",
        args([("objects", Value::Text(cube.clone()))]),
    );
    let cut = edit.object(&cube).unwrap().node().unwrap().clone();
    assert!(
        edit.state.scene.steps(one.node().unwrap(), 9).contains(&cut),
        "both show one cut"
    );

    // the one that is there is picked, and one that is gone comes back
    let many = edit.state.scene.objects().len();
    let of = || args([("node", Value::Text(cut.clone()))]);
    go(&mut edit, "piece_of_cut", of());
    assert_eq!(
        (edit.state.active.as_ref(), edit.state.scene.objects().len()),
        (Some(&piece), many)
    );
    go(&mut edit, "delete", args([]));
    go(&mut edit, "piece_of_cut", of());
    let back = edit.state.active.clone().unwrap();
    assert!(back != piece && edit.state.scene.objects().len() == many);

    go(&mut edit, "draw_cut", slice("cut"));
    assert_eq!(edit.state.scene.objects().len(), many, "a plain cut has none");
    let plain = edit.object(&cube).unwrap().node().unwrap().clone();
    assert!(refused(&mut edit, "piece_of_cut", args([("node", Value::Text(plain))])).contains("Mode"));
}

/// What a person counts on around joined and copied shapes.
#[test]
fn copies_and_joins_do_just_what_they_say() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "add_sphere", args([]));
    go(&mut edit, "select", args([("objects", "Sphere,Cube".into())]));
    go(&mut edit, "parent", args([]));
    go(&mut edit, "duplicate", args([]));
    let state = &edit.state;
    let labels: Vec<_> = state.picked.iter().map(|p| state.scene.label(p).to_string()).collect();
    assert_eq!(labels, ["Sphere.001", "Cube.001"]);
    assert_eq!(state.active, Some(id(state, "Cube.001")));
    let child = edit.object(&id(state, "Sphere.001")).unwrap();
    assert_eq!(
        child.parent(),
        Some(&id(state, "Cube.001")),
        "copies are parents among themselves"
    );
    assert_eq!(state.scene.nodes().len(), 4);

    // a linked copy costs no node, and a cut into one shows in both
    go(&mut edit, "duplicate_linked", args([("objects", "Cube".into())]));
    go(&mut edit, "move", args([("by", [5.0, 0.0, 0.0].into())]));
    assert_eq!(edit.state.scene.nodes().len(), 4);
    let sphere = center(&edit.state, "Sphere");
    go(&mut edit, "select", args([("objects", "Sphere.001,Cube".into())]));
    go(&mut edit, "cut", args([]));
    let node = |edit: &Edit, name: &str| edit.object(&id(&edit.state, name)).unwrap().node().cloned();
    assert_eq!(node(&edit, "Cube"), node(&edit, "Cube.002"));
    assert!(
        edit.state.scene.called("Sphere.001").next().is_none(),
        "what cuts is part of the shape now"
    );
    go(&mut edit, "make_single_user", args([("objects", "Cube".into())]));
    assert_ne!(node(&edit, "Cube"), node(&edit, "Cube.002"));

    // No names is no objects, not what is picked.
    let before = edit.state.scene.write();
    go(&mut edit, "delete", args([("objects", Value::List([].into()))]));
    assert_eq!(edit.state.scene.write(), before);
    go(&mut edit, "delete", args([("objects", "Cube".into())]));
    assert!(
        far(center(&edit.state, "Sphere"), sphere) < 1e-9,
        "a child stays when its parent goes"
    );
    go(&mut edit, "select_all", args([]));
    go(&mut edit, "delete", args([]));
    assert_eq!(
        (edit.state.scene.nodes().len(), edit.state.scene.objects().len()),
        (0, 0)
    );

    // Joined where it stands, though the one it goes into is turned and sized.
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "add_cube", args([]));
    for (what, by) in [
        ("move", [2.0, 1.0, 0.0]),
        ("rotate", [0.0, 0.0, 30.0]),
        ("scale", [2.0; 3]),
    ] {
        go(
            &mut edit,
            what,
            args([("objects", "Cube.001".into()), ("by", by.into())]),
        );
    }
    let (was, into) = (corners(&edit.state, "Cube"), id(&edit.state, "Cube.001"));
    let other = node(&edit, "Cube").unwrap();
    go(&mut edit, "select", args([("objects", "Cube,Cube.001".into())]));
    go(&mut edit, "join", args([]));
    let solid = edit.node(&other).unwrap();
    let three = |name: &str| solid.setting(name).and_then(Value::numbers::<3>).unwrap();
    let way = world(&edit.state.scene, &into);
    let own = Matrix {
        turn: turned(three("rotation")),
        at: three("center"),
    };
    let half = three("size")[0] / 2.0;
    let corner = |i: usize| std::array::from_fn(|k| if i >> k & 1 == 0 { -half } else { half });
    let now: Vec<V3> = (0..8).map(|i| way.of(&own).point(corner(i))).collect();
    assert!(same_place(&was, &now), "{was:?} is now {now:?}");
}

/// Names are for people. Everything else goes by ids, also what we don't understand yet.
#[test]
fn renaming_breaks_nothing() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "add_cube", args([]));
    go(&mut edit, "add_empty", args([]));
    let (a, b) = (id(&edit.state, "Cube"), id(&edit.state, "Cube.001"));
    go(
        &mut edit,
        "parent",
        args([("objects", "Cube".into()), ("to", "Cube.001".into())]),
    );
    edit.scene().set_top("of_tomorrow", Value::Text(b.clone()));
    let name = |edit: &mut Edit, id: &Name, label: &str| {
        let all = Value::List([Value::Text(id.clone())].into());
        go(edit, "rename", args([("objects", all), ("label", label.into())]));
        edit.state.scene.label(id).to_string()
    };
    assert_eq!(name(&mut edit, &b, " Leg\n"), "Leg");
    assert_eq!(edit.object(&a).unwrap().parent(), Some(&b));
    assert_eq!(edit.state.scene.top("of_tomorrow"), Some(&Value::Text(b.clone())));
    assert_eq!(name(&mut edit, &a, "Leg"), "Leg.001", "no two have the same name");
    assert_eq!(name(&mut edit, &a, "  "), "Leg.001", "nothing typed: the name stays");
    // written as one letter or as two, it is the same name
    assert_eq!(name(&mut edit, &b, "e\u{301}"), "\u{e9}");
    assert_eq!(name(&mut edit, &a, "\u{817f} \u{1f9b5}"), "\u{817f} \u{1f9b5}");
}

/// It happened: a script deleted an object while its new name was being typed, and what it picked instead got the name.
#[test]
fn a_name_for_an_object_that_is_gone_goes_to_no_other() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    let gone = Value::Text(id(&edit.state, "Cube"));
    go(&mut edit, "delete", args([]));
    go(&mut edit, "add_sphere", args([]));
    let why = refused(
        &mut edit,
        "rename",
        args([("objects", gone), ("label", "Table".into())]),
    );
    assert!(why.contains("There is no object"), "{why}");
}

/// How long commands take, by how long this machine takes at this moment for work that never changes: some of them are slow, or
/// busy with other things. Nothing of ours is in that work, or a mistake there would make the yardstick longer too.
struct Yardstick {
    /// About as spread over the memory as a big scene.
    things: BTreeMap<u32, String>,
    best: Duration,
}

/// What may take at most so many yardsticks is a quick command.
const QUICK: f64 = 3.0;

impl Yardstick {
    fn new() -> Yardstick {
        let thing = |i: u32| (i.wrapping_mul(2_654_435_761), format!("a thing with the number {i}"));
        Yardstick {
            things: (0..50_000).map(thing).collect(),
            best: Duration::MAX,
        }
    }

    /// To copy some things from here and there into a list of their own: about 1.5 ms on a cloud machine that does nothing else.
    fn once(&self) -> Duration {
        let began = Instant::now();
        let some = (0..2_000_u32).map(|i| i.wrapping_mul(1_000_003) % 50_000);
        let some = some.map(|i| i.wrapping_mul(2_654_435_761));
        let copy: BTreeMap<u32, String> = some
            .map(|key| (key.reverse_bits(), self.things[&key].clone()))
            .collect();
        assert_eq!(std::hint::black_box(copy).len(), 2_000);
        began.elapsed()
    }

    /// Runs a command until it once took less than so many yardsticks. One that is really slower never does.
    ///
    /// There are two rules. A quick command and a yardstick are both over before the machine turns to something else, so the best
    /// of each count. A long one never gets by without that, so it goes by what the yardsticks right after it took on average, for as
    /// long as it took itself.
    fn check(&mut self, id: &str, before: &Edit, args: &Args, most: f64) -> Edit {
        let args = command(id).unwrap().ready(args);
        let (first, mut took) = (Instant::now(), Duration::MAX);
        for tries in 1.. {
            let mut next = Edit::new(before.state.clone());
            let began = Instant::now();
            change(&mut next, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            let now = began.elapsed();
            took = took.min(now);
            let (began, mut many) = (Instant::now(), 0);
            while many == 0 || began.elapsed() < now {
                self.best = self.best.min(self.once());
                many += 1;
            }
            let fits = match most <= QUICK {
                true => took < self.best.mul_f64(most),
                false => now < (began.elapsed() / many).mul_f64(most),
            };
            if fits {
                return next;
            }
            assert!(
                tries < 40 && first.elapsed() < Duration::from_secs(10),
                "{id} took {took:?} at best of {tries}, and may take {most} times {:?}",
                self.best
            );
        }
        unreachable!("it ends after 40 tries")
    }
}

/// While a command runs, the next ones wait. So each is quick in a scene far bigger than any we have.
#[test]
fn no_command_takes_long_in_a_huge_scene() {
    let mut edit = Edit::new(State::default());
    for i in 0..50_000 {
        let name = format!("part{i}");
        let settings = [("size".into(), [1.0, 1.0, 1.0].into())].into_iter().collect();
        let node = orrastra_scene::Node::new("field_box", settings, [0.0, f64::from(i) * 62.0]);
        edit.scene().set_node(&name, node);
        let mut object = Object::new(&name, Some(&name));
        object.set("location", [f64::from(i), 0.0, 0.0].into());
        if i % 10 > 0 {
            object.set("parent", format!("part{}", i - i % 10).as_str().into());
        }
        edit.scene().set_object(&name, object);
    }
    edit.scene().take_touched(); // as after every step
    let mut yardstick = Yardstick::new();
    // These change every object there is.
    let every = |id| matches!(id, "hide_others" | "show_all" | "remove_unused");
    // Many picked at once: that grows with how many, and no faster.
    let many: Vec<Value> = (0..5_000).map(|i| format!("part{i}").as_str().into()).collect();
    let mut picked = Edit::new(edit.state.clone());
    let many = args([("objects", Value::List(many.into()))]);
    for (id, args) in [
        ("select", many.clone()),
        ("move", args([("by", [1.0, 0.0, 0.0].into())])),
        ("rotate", args([("by", [0.0, 0.0, 9.0].into())])),
        ("apply_rotation_scale", args([])),
        (
            "set_object_param",
            args([
                ("object", many.0.get("objects").unwrap().clone()),
                ("param", "dimensions.x".into()),
                ("value", 2.0.into()),
            ]),
        ),
        ("group", args([])),
        ("hide_others", args([])),
        ("show_all", args([])), // picks all it shows
        ("select", many),
        ("clear_parent", args([])),
        ("duplicate", args([])),
        ("join", args([])),
        ("delete", args([])),
    ] {
        picked = yardstick.check(id, &picked, &args, 300.0);
    }
    let near = args([
        ("objects", "part25000".into()),
        ("by", [1.0, 0.0, 0.0].into()),
        ("pull_along", true.into()),
        ("reach", 30.0.into()),
    ]);
    // each picture of a drag after the first
    yardstick.check("move", &edit, &near, 5.0);
    for (id, args) in some_of_each() {
        let most = match id {
            _ if every(id) => 300.0,
            // they look through all objects for those that went by the one that is gone
            "delete" | "curve_join" => 12.0,
            _ if command(id).unwrap().long => 200.0,
            _ => QUICK,
        };
        let mut next = yardstick.check(id, &edit, &args, most);
        next.scene().take_touched();
        if id != "select_all" {
            edit = next;
        }
    }
}

/// What one picture of a drag asks for: all of the way so far.
fn dragged(by: V3, number: u64) -> Ask {
    Ask {
        id: "move".into(),
        args: args([("by", by.into())]),
        drag: Some(number),
    }
}

#[test]
fn undo_brings_back_every_step_and_a_drag_is_one() {
    let desk = Desk::open(|| {});
    let empty = desk.now().scene.write();
    desk.run("add_cube", []);
    until(&desk, |s| s.picked.len() == 1);
    for i in 1..=50 {
        desk.ask(dragged([f64::from(i) * 0.01, 0.2, 0.0], 1));
    }
    let far = |s: &State| (0..3).all(|i| (center(s, "Cube")[i] - [0.5, 0.2, 0.5][i]).abs() < 1e-9);
    until(&desk, far);
    desk.run("undo", []);
    until(&desk, |s| s.redo.is_some() && center(s, "Cube") == [0.0, 0.0, 0.5]);
    assert_eq!(desk.notice().unwrap().text.as_ref(), "Undid Move Cube");
    desk.run("redo", []);
    until(&desk, far);
    // Something else in the middle of a drag ends it: going on would add up twice.
    desk.ask(dragged([0.1, 0.0, 0.0], 2));
    desk.run("rename", [("label", "Pipe".into())]);
    let there = until(&desk, |s| s.scene.called("Pipe").next().is_some());
    desk.ask(dragged([0.2, 0.0, 0.0], 2));
    desk.run("select_none", []);
    let still = until(&desk, |s| s.picked.is_empty());
    assert_eq!(center(&still, "Pipe"), center(&there, "Pipe"));
    // Giving a drag up takes back that drag, never what was done after it.
    desk.take_back(2);
    desk.run("select", [("objects", "Pipe".into())]);
    desk.ask(dragged([0.3, 0.0, 0.0], 3));
    desk.take_back(3);
    while desk.behind() {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(center(&desk.now(), "Pipe"), center(&there, "Pipe"));
    assert_eq!(desk.now().undo.as_deref(), Some("Rename Cube"));
    assert!(
        desk.notice().unwrap().text.contains("stays"),
        "the second drag is still there"
    );
    let history = desk.history();
    let names: Vec<_> = history.done.iter().map(|(name, _)| &**name).collect();
    assert_eq!(names, ["Add Cube", "Move Cube", "Move Cube", "Rename Cube"]);
    desk.run("go_to_step", [("step", 1.into())]);
    until(&desk, |s| s.undo.as_deref() == Some("Add Cube"));
    desk.run("undo", []);
    let back = until(&desk, |s| s.undo.is_none());
    assert_eq!(back.scene.write(), empty);
    assert!(!back.changed(), "back at what was there: nothing to save");
    // What can't be done says why, and changes nothing.
    desk.run("delete", []);
    let began = Instant::now();
    while desk.notice().is_none_or(|n| &*n.text != "Nothing is picked") {
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    desk.close();
}

/// What makes no difference leaves no step, and what was undone can still be redone.
#[test]
fn a_drag_knows_what_it_began_with_when_the_scene_was_behind() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.ask(dragged([1.0, 0.0, 0.0], 1)); // the cube is not there yet
    until(&desk, |_| !desk.behind());
    desk.ask(dragged([2.0, 0.0, 0.0], 1));
    let drag = desk.dragged().unwrap();
    let from = drag.from.clone().expect("the scene before the drag");
    assert_eq!(from.scene.objects().len(), 1);
    until(&desk, |_| !desk.behind());
    assert_eq!(drag.ask.on(&from).unwrap().write(), desk.now().scene.write());
    // and nothing once it is given up
    desk.take_back(1);
    until(&desk, |_| !desk.behind());
    assert!(desk.dragged().unwrap().from.is_none());
}

#[test]
fn nothing_changed_is_no_step() {
    let desk = Desk::open(|| {});
    let done = || {
        while desk.behind() {
            std::thread::sleep(Duration::from_millis(1));
        }
        desk.now()
    };
    let by = |x: f64| [("by", Value::from([x, 0.0, 0.0]))];
    desk.run("add_cube", []);
    desk.run("add_sphere", []);
    desk.run("move", by(1.0));
    desk.run("undo", []);
    let start = done();
    assert_eq!(start.redo.as_deref(), Some("Move Sphere"));
    desk.run("move", by(0.0));
    desk.run("rename", [("label", "Sphere".into())]);
    desk.run("clear_rotation", []);
    // a drag there and back again
    for x in [1.0, 2.0, 0.0] {
        desk.ask(Ask {
            id: "move".into(),
            args: args(by(x)),
            drag: Some(5),
        });
        done();
    }
    // one that is given up, and picking
    desk.ask(Ask {
        id: "move".into(),
        args: args(by(9.0)),
        drag: Some(6),
    });
    desk.take_back(6);
    desk.run("select", [("objects", "Cube".into())]);
    desk.run("select_all", []);
    let now = done();
    assert_eq!((now.version, &now.redo), (start.version, &start.redo));
    // what was picked comes back too, without a step
    desk.run("select_previous", []);
    assert_eq!(*done().picked, [id(&now, "Cube")]);
    desk.run("select_previous", []);
    assert_eq!(*done().picked, [id(&now, "Sphere")]);
    desk.run("select_next", []);
    assert_eq!(*done().picked, [id(&now, "Cube")]);
    // undo brings back what was picked when it was done
    desk.run("move", by(1.0));
    desk.run("select_none", []);
    desk.run("undo", []);
    assert_eq!(*done().picked, [id(&now, "Cube")]);
    desk.close();
}

/// Adjust Last Operation does it over, in place of what it did. Repeat Last does it again to what is picked now.
#[test]
fn the_last_thing_can_be_adjusted_and_repeated() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.run("duplicate", []);
    desk.run("move", [("by", [1.0, 0.0, 0.0].into())]);
    let inputs = |by: f64| Value::Map([("by".into(), [by, 0.0, 0.0].into())].into_iter().collect());
    desk.run("adjust_last", [("inputs", inputs(3.0))]);
    let there = until(&desk, |s| {
        s.scene.called("Cube.001").next().is_some() && center(s, "Cube.001")[0] == 3.0
    });
    assert_eq!(desk.history().done.len(), 3, "it is still one step");
    let last = there.last.as_ref().unwrap();
    assert_eq!(
        (last.command.id, last.args.0.get("by")),
        ("move", Some(&[3.0, 0.0, 0.0].into()))
    );
    desk.run("select", [("objects", "Cube".into())]);
    until(&desk, |s| s.last.is_none()); // it would no longer be the last thing done
    desk.run("repeat_last", []);
    let there = until(&desk, |s| center(s, "Cube")[0] == 3.0);
    assert_eq!(center(&there, "Cube.001")[0], 3.0);
    // also what was typed into the panel of one object
    let at = |x: f64| Value::from([x, 0.0, 0.0]);
    let typed = [
        ("object", "Cube".into()),
        ("param", "location".into()),
        ("value", at(7.0)),
    ];
    desk.run("set_object_param", typed);
    desk.run("select", [("objects", "Cube.001".into())]);
    desk.run("repeat_last", []);
    until(&desk, |s| center(s, "Cube.001")[0] == 7.0);
    // a step from further back in the list, on what is picked now
    let step = desk
        .history()
        .done
        .iter()
        .position(|(name, _)| name.starts_with("Move"))
        .unwrap()
        + 1;
    let before = center(&desk.now(), "Cube")[1..].to_vec();
    desk.run("select", [("objects", "Cube".into())]);
    desk.run("repeat_step", [("step", (step as i64).into())]);
    let there = until(&desk, |s| center(s, "Cube")[0] == 10.0);
    assert_eq!(center(&there, "Cube")[1..], before);
    desk.close();
}

/// A turn goes about the middle of what was picked. Done again it goes about the middle of what is picked now, and one about the 3D
/// cursor goes about that again.
#[test]
fn a_turn_done_again_goes_about_what_is_picked_now() {
    let desk = Desk::open(|| {});
    for (name, x) in [("Cube", 1.5), ("Cube.001", 0.0), ("Cube.002", 4.0)] {
        desk.run("add_cube", []);
        until(&desk, |s| s.scene.called(name).next().is_some());
        desk.run("move", [("by", [x, 0.0, 0.0].into())]);
    }
    let pick = |all: &[&str]| {
        let all = all.iter().map(|n| Value::from(*n)).collect();
        desk.run("select", [("objects", Value::List(all))]);
    };
    let turn = |about: [f64; 3]| {
        let by = [0.0, 0.0, 90.0].into();
        desk.run("rotate", [("by", by), ("about", about.into())]);
    };
    let turned = |name: &str, times: usize| {
        let there = until(&desk, |_| {
            desk.history().done.iter().filter(|s| s.0.starts_with("Rotate")).count() == times
        });
        center(&there, name).map(|x| (x * 1e6).round() / 1e6)
    };
    pick(&["Cube"]);
    let z = center(&until(&desk, |s| s.picked.len() == 1), "Cube")[2];
    turn([1.5, 0.0, z]);
    pick(&["Cube.001"]);
    desk.run("repeat_last", []);
    assert_eq!(turned("Cube.001", 2), [0.0, 0.0, z]);
    pick(&["Cube.001", "Cube.002"]);
    desk.run("repeat_last", []);
    assert_eq!(turned("Cube.002", 3), [2.0, 2.0, z], "about the middle of the two");
    pick(&["Cube"]);
    turn([0.0, 0.0, 0.0]);
    assert_eq!(turned("Cube", 4), [0.0, 1.5, z]);
    desk.run("repeat_last", []);
    assert_eq!(turned("Cube", 5), [-1.5, 0.0, z], "a point of its own stays");
    desk.close();
}

/// Each time a step further back, and forward again. What is gone is said.
#[test]
fn what_steps_used_is_picked_again() {
    let desk = Desk::open(|| {});
    for name in ["Cube", "Cube.001", "Cube.002"] {
        desk.run("add_cube", []);
        until(&desk, |s| s.scene.called(name).next().is_some());
    }
    let by = || [("by", [0.0, 0.0, 1.0].into())];
    desk.run(
        "select",
        [("objects", Value::List(["Cube", "Cube.001"].map(Value::from).into()))],
    );
    desk.run("move", by());
    desk.run("select", [("objects", "Cube.002".into())]);
    desk.run("move", by());
    desk.run("select_none", []);
    // what is waited for below was so before too
    let steps = until(&desk, |s| s.picked.is_empty()).version;
    desk.run("select_used", []);
    until(&desk, |s| *s.picked == [id(s, "Cube.002")]);
    desk.run("select_used", []);
    until(&desk, |s| *s.picked == [id(s, "Cube"), id(s, "Cube.001")]);
    desk.run("select_used_later", []);
    let there = until(&desk, |s| *s.picked == [id(s, "Cube.002")]);
    assert!(
        there.version >= steps && desk.history().done.len() == 5,
        "to pick is no step"
    );
    desk.run("select", [("objects", "Cube".into())]);
    desk.run("delete", []);
    desk.run("select_used", []);
    until(&desk, |_| {
        desk.notice()
            .is_some_and(|n| n.text.contains("1 of what it used is gone"))
    });
    desk.close();
}

#[test]
fn saving_keeps_undo_and_opening_ends_it() {
    let folder = std::env::temp_dir().join(format!("orrastra-desk-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("a.orrastra");
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.run("save_scene", [("path", path.to_str().unwrap().into())]);
    let saved = until(&desk, |s| s.file.is_some());
    assert!(!saved.changed());
    desk.run("add_sphere", []);
    desk.run("new_scene", []);
    let new = until(&desk, |s| s.scene.nodes().is_empty() && s.file.is_none());
    assert!(new.undo.is_none(), "another file's scene never comes back by itself");
    desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
    let open = until(&desk, |s| s.scene.nodes().len() == 1);
    assert!(!open.changed() && open.undo.is_none());
    // Undo takes back the edit, not where the scene was saved.
    let other = folder.join("b.orrastra");
    desk.run("add_cone", []);
    desk.run("save_scene", [("path", folder.join("b").to_str().unwrap().into())]); // the ending is added
    until(&desk, |s| s.file.as_ref() == Some(&other));
    desk.run("undo", []);
    let back = until(&desk, |s| s.scene.nodes().len() == 1);
    assert!(back.changed() && back.file.as_ref() == Some(&other));
    desk.run("redo", []);
    until(&desk, |s| !s.changed());
    // A save that ends after New belongs to the scene it was made of.
    desk.run("undo", []);
    desk.run("save", []);
    desk.run("new_scene", []);
    until(&desk, |s| s.scene.nodes().is_empty());
    while desk.jobs().now().iter().any(|j| j.must) {}
    desk.run("add_cube", []);
    until(&desk, |s| s.scene.nodes().len() == 1 && s.file.is_none() && s.changed());
    // Closing right after a save waits for it.
    desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
    until(&desk, |s| s.file.as_ref() == Some(&path));
    desk.run("add_torus", []);
    desk.run("save", []);
    desk.close();
    let nodes = |path| {
        Scene::read(&std::fs::read_to_string(path).unwrap())
            .unwrap()
            .nodes()
            .len()
    };
    assert_eq!((nodes(&path), nodes(&other)), (2, 1));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// One list feeds menus, search and keys, so nothing can be hidden, and no key does two things.
#[test]
fn every_tool_can_be_found_on_screen() {
    let none = Preferences::default();
    let mut keys: Vec<(&str, Where, &str)> = vec![];
    for c in commands() {
        assert_eq!(
            c.menu.is_none(),
            // The end of what "Bake Simulation" began, which nobody asks for by itself; what a click in the view does; what
            // Unload does once it knows the boxes, and a drop once it knows where things land, and Separate its pieces; and how every type of node is added, which are found as nodes. Scripts of
            // the old app say render_final: Render Animation. Rulers are drawn with the Measure tool, strokes with the Sculpt and the Paint
            // tool, whose brushes search finds by their names. What set_solid sets is in the box of Solid Options. Import Model ends with
            // add_model, curves are changed point by point, Import Material from File with add_file_materials, Import Materials of Models with add_materials, Separate Model into Its Objects with add_model_objects.
            matches!(c.run, Run::Answer(_) | Run::Data(_))
                || [
                    "keep_bakes",
                    "set_solid",
                    "select_parts",
                    "set_unloaded",
                    "put_down",
                    "separate_boxes",
                    "add_step",
                    "add_object",
                    "add_model",
                    "add_file_materials",
                    "add_materials",
                    "add_model_objects",
                    "render_final",
                    "add_ruler",
                    "change_ruler",
                    "set_ruler",
                    "sculpt_brush",
                    "sculpt_stroke",
                    "paint_brush",
                    "paint_stroke",
                    "curve_edit",
                    "curve_split"
                ]
                .contains(&c.id),
            "{} has no place on screen",
            c.id
        );
        assert!(!c.help.is_empty(), "{}", c.id);
        assert!(
            commands().iter().filter(|d| d.id == c.id).count() == 1,
            "{} is there twice",
            c.id
        );
        if c.menu.is_some() {
            let first: Vec<Name> = search(c.name, &none).iter().take(3).map(|f| f.1.name.clone()).collect();
            assert!(
                first.iter().any(|n| **n == *c.name),
                "searching {} finds {first:?}",
                c.name
            );
        }
        for key in c.keys {
            // over the nodes and in the render window a key can mean something for those, and that goes first
            let own = [Where::Nodes, Where::Render];
            let both = |a: Where, b: Where| a == b || a == Where::Anywhere && !own.contains(&b);
            let clash = keys
                .iter()
                .find(|(k, at, _)| k == key && (both(*at, c.at) || both(c.at, *at)));
            assert!(clash.is_none(), "{key} is both {} and {}", c.id, clash.unwrap().2);
            keys.push((key, c.at, c.id));
        }
    }
    assert_eq!(&*search("cyl", &none)[0].1.name, "Cylinder");
    assert!(search("boolean", &none).iter().any(|f| &*f.1.name == "Add Boolean"));
    // words of people who don't know ours
    for (words, name) in [
        ("copies", "Duplicate"),
        ("copies", "Add Array"),
        ("row", "Add Array"),
        ("row", "Pattern"),
        ("grab", "Move"),
        ("resize", "Scale"),
        ("knife", "Cut Point by Point"),
        ("vertex", "Shape Tool"),
        ("hollow", "Add Solidify"),
        ("bend", "Add Simple Deform"),
        ("screenshot", "Render View"),
    ] {
        let first: Vec<Name> = search(words, &none).iter().take(8).map(|f| f.1.name.clone()).collect();
        assert!(
            first.iter().any(|n| **n == *name),
            "searching {words} finds {first:?}, and not {name}"
        );
    }
    let _ = Ask {
        id: "undo".into(),
        args: Args::default(),
        drag: None,
    };
}

/// One ask changes many objects, each from its own value, and says what it left out.
#[test]
fn many_objects_take_a_setting_at_once() {
    let mut edit = Edit::new(State::default());
    for id in ["add_cube", "add_cube", "add_cylinder"] {
        go(&mut edit, id, args([]));
    }
    let list = |all: &[&str]| Value::List(all.iter().map(|n| Value::from(*n)).collect());
    let set = |object: Value, param: Value, value: Value, how: &str| {
        args([
            ("object", object),
            ("param", param),
            ("value", value),
            ("how", how.into()),
        ])
    };
    let read = |edit: &Edit, label: &str, param: &str| -> V3 {
        let object = edit.object(&id(&edit.state, label)).unwrap();
        object.setting(param).unwrap().numbers().unwrap()
    };
    let all = list(&["Cube", "Cube.001", "Cylinder"]);
    // one number of three, and the other two stay
    go(
        &mut edit,
        "set_object_param",
        set("Cube".into(), "location.x".into(), 2.0.into(), "set"),
    );
    let z = read(&edit, "Cube", "location")[2];
    go(
        &mut edit,
        "set_object_param",
        set(all.clone(), "location.x".into(), 0.5.into(), "add"),
    );
    assert_eq!(read(&edit, "Cube", "location"), [2.5, 0.0, z]);
    assert_eq!(read(&edit, "Cylinder", "location")[0], 0.5);
    let both = list(&["location.x", "scale.y"]);
    let values = Value::List([4.0.into(), 3.0.into()].into());
    go(&mut edit, "set_object_param", set(all.clone(), both, values, "set"));
    assert_eq!(read(&edit, "Cube.001", "location")[0], 4.0);
    assert_eq!(read(&edit, "Cube.001", "scale"), [1.0, 3.0, 1.0]);

    // a lock holds against everything but who asks to pass it, also against tools
    go(
        &mut edit,
        "lock_object_param",
        args([("object", "Cube".into()), ("param", "location".into())]),
    );
    let ask = set(all.clone(), "location.x".into(), Value::Null, "default");
    go(&mut edit, "set_object_param", ask);
    assert_eq!(read(&edit, "Cube", "location")[0], 4.0);
    assert_eq!(read(&edit, "Cylinder", "location")[0], 0.0);
    let why = refused(
        &mut edit,
        "set_object_param",
        set("Cube".into(), "location.x".into(), 1.0.into(), "set"),
    );
    assert!(why.contains("locked"), "{why}");
    go(&mut edit, "select", args([("objects", all.clone())]));
    go(&mut edit, "move", args([("by", [1.0, 0.0, 0.0].into())]));
    assert_eq!(read(&edit, "Cube", "location")[0], 4.0);
    assert_eq!(read(&edit, "Cylinder", "location")[0], 1.0);
    let mut over = set("Cube".into(), "location.x".into(), 1.0.into(), "set");
    over.0.set("override", true.into());
    go(&mut edit, "set_object_param", over);
    assert_eq!(read(&edit, "Cube", "location")[0], 1.0);

    // a size that is typed changes the scale, whichever way the object's axes point in the shape
    let size = |edit: &Edit, label: &str| {
        let object = edit.object(&id(&edit.state, label)).unwrap();
        edit.state.scene.dimensions(&object).unwrap()
    };
    let was = size(&edit, "Cylinder");
    go(
        &mut edit,
        "set_object_param",
        set(all.clone(), "dimensions.z".into(), 5.0.into(), "set"),
    );
    assert_eq!(size(&edit, "Cylinder"), [was[0], was[1], 5.0]);
    assert_eq!(size(&edit, "Cube")[2], 5.0);

    // the same step in the shapes of others
    let cube = edit.object(&id(&edit.state, "Cube")).unwrap().node().unwrap().clone();
    let mut ask = set("".into(), "size.x".into(), 7.0.into(), "set");
    ask.0.take("object");
    ask.0.set("node", Value::Text(cube.clone()));
    ask.0.set("objects", all);
    go(&mut edit, "set_node_param", ask);
    for label in ["Cube", "Cube.001"] {
        let node = edit.object(&id(&edit.state, label)).unwrap().node().unwrap().clone();
        let size: V3 = edit.node(&node).unwrap().setting("size").unwrap().numbers().unwrap();
        assert_eq!(size[0], 7.0, "{label}");
    }
}

/// A point, an edge or a face by the names of its sides, on this object.
fn part(object: &str, sides: &[&str]) -> Anchor {
    let kind = ["face", "edge", "point"][sides.len() - 1];
    let of: Vec<String> = sides
        .iter()
        .map(|s| {
            format!(r#"{{"shape": "ball", "face": "{s}", "solid": 2, "copies": [["row", 3], ["ring", "every"]]}}"#)
        })
        .collect();
    let text = format!(
        r#"{{"object": "{object}", "kind": "{kind}", "of": [{}], "on": {}, "rest": [0.25, 0, -1], "at": [1, 2, 3.5]}}"#,
        of.join(", "),
        sides.len() - 1,
    );
    Anchor::read(&Value::read(&text).unwrap()).unwrap()
}

/// Points, edges and faces are picked with their object and let go with it, come back with Previous Selection and with the file, and
/// make no undo step.
#[test]
fn points_edges_and_faces_are_picked_with_their_object() {
    let desk = Desk::open(|| {});
    let done = || {
        while desk.behind() {
            std::thread::sleep(Duration::from_millis(1));
        }
        desk.now()
    };
    desk.run("add_cube", []);
    desk.run("add_sphere", []);
    let start = done();
    let (cube, sphere) = (id(&start, "Cube"), id(&start, "Sphere"));
    let pick = |parts: &[Anchor], how: &str| {
        desk.run(
            "select_parts",
            [
                ("parts", Value::List(parts.iter().map(Anchor::write).collect())),
                ("how", how.into()),
            ],
        );
        let now = done();
        (now.parts.to_vec(), now.picked.to_vec(), now.active.clone())
    };
    let (top, edge) = (part(&cube, &["+z"]), part(&cube, &["+x", "+z"]));
    let corner = part(&sphere, &["+x", "+y", "+z"]);

    let both = pick(&[part("Cube", &["+z"]), edge.clone()], "new"); // an object goes by its name too
    assert_eq!(
        both,
        (vec![top.clone(), edge.clone()], vec![cube.clone()], Some(cube.clone()))
    );
    let three = pick(std::slice::from_ref(&corner), "click");
    assert_eq!(three.0, [top.clone(), edge.clone(), corner.clone()]);
    assert_eq!(
        (three.1, three.2),
        (vec![cube.clone(), sphere.clone()], Some(sphere.clone()))
    );
    // a click on one that is picked makes it the active one, another takes it out
    assert_eq!(
        pick(std::slice::from_ref(&top), "click").0,
        [edge.clone(), corner.clone(), top.clone()]
    );
    assert_eq!(
        pick(std::slice::from_ref(&top), "click").0,
        [edge.clone(), corner.clone()]
    );
    // an object that is left out takes its parts along, and objects picked anew leave none
    desk.run("select", [("objects", "Cube".into()), ("how", "less".into())]);
    assert_eq!(*done().parts, [corner]);
    desk.run("select", [("objects", "Sphere".into())]);
    assert!(done().parts.is_empty());
    for _ in 0..2 {
        desk.run("select_previous", []);
    }
    let now = done();
    assert_eq!((now.parts.len(), now.picked.len()), (2, 2), "as before both");
    assert_eq!(
        (now.version, &now.undo),
        (start.version, &start.undo),
        "picking is no step"
    );

    // a scene keeps them, and undo brings back those of an object that was deleted
    desk.run("delete", []);
    assert!(done().parts.is_empty());
    desk.run("undo", []);
    assert_eq!(done().parts, now.parts);
    let folder = tempfile::tempdir().unwrap();
    let path = Value::from(folder.path().join("parts.orrastra").to_str().unwrap());
    desk.run("save_scene", [("path", path.clone())]);
    desk.run("select_none", []);
    let before = done().opened;
    desk.run("load_scene", [("path", path)]);
    let back = until(&desk, |s| s.opened != before);
    assert_eq!((&back.parts, &back.picked), (&now.parts, &now.picked));

    let mut edit = Edit::new(State::clone(&back));
    for (wrong, says) in [
        (r#"{"kind": "corner", "of": []}"#, "point, edge or face"),
        (
            r#"{"kind": "point", "of": [{"shape": "a", "face": "+x"}]}"#,
            "has 2 or 3 sides, not 1",
        ),
        (r#"{"kind": "face", "of": [{"face": "+x"}]}"#, "id of its shape"),
        (
            r#"{"kind": "edge", "of": [{"shape": "a", "face": "wall"}, {"shape": "a", "face": "wall"}]}"#,
            "different ones",
        ),
    ] {
        let parts = Value::List([Value::read(wrong).unwrap()].into());
        let why = refused(&mut edit, "select_parts", args([("parts", parts)]));
        assert!(why.contains(says), "{why}");
    }
    desk.close();
}

/// With Y at 90 degrees one place can be said by many numbers: the one that is turned changes, and no other.
#[test]
fn a_gimbal_turn_changes_one_number() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    let one = id(&edit.state, "Cube");
    let object = || ("object", one.as_ref().into());
    let was = [10.0, 90.0, 20.0];
    go(
        &mut edit,
        "set_object_param",
        args([object(), ("param", "rotation".into()), ("value", was.into())]),
    );
    go(
        &mut edit,
        "rotate",
        args([("by", [0.0, 0.0, 400.0].into()), ("orientation", "GIMBAL".into())]),
    );
    let now = edit
        .state
        .scene
        .objects()
        .get(&one)
        .unwrap()
        .transform()
        .rotation
        .degrees()
        .1;
    assert_eq!(now, [10.0, 90.0, 420.0]);
}

/// What another build wrote stays.
#[test]
fn kept_planes_in_an_unknown_form_are_not_written_over() {
    let mut edit = Edit::new(State::default());
    let roof = Value::List(vec!["Roof".into()].into());
    edit.scene().set_top("planes", roof.clone());
    go(
        &mut edit,
        "set_work_plane",
        args([("location", [0.0, 0.0, 2.0].into())]),
    );
    let keep = command("keep_work_plane")
        .unwrap()
        .ready(&args([("name", "New".into())]));
    assert!(change(&mut edit, "keep_work_plane", &keep).is_err());
    assert_eq!(edit.state.scene.top("planes"), Some(&roof));
}

/// An edge belongs to one bevel at a time, whichever way it is picked again, and all of it comes back with the file and with undo.
#[test]
fn an_edge_is_in_one_bevel_only() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    let edges = [["+x", "+z"], ["+y", "+z"], ["-x", "+z"]].map(|sides| part("Cube", &sides));
    let ask = |parts: &[Anchor], size: f64, copies: bool| {
        let parts = Value::List(parts.iter().map(Anchor::write).collect());
        args([("parts", parts), ("size", size.into()), ("copies", copies.into())])
    };
    // each step in the order of its size, with how many edges it has
    let steps = |scene: &Scene| {
        let mut all: Vec<_> = scene
            .nodes()
            .iter()
            .filter(|(_, n)| *n.kind == *"field_edge_bevel")
            .map(|(id, n)| {
                let edges = n.setting("edges").and_then(Value::list).unwrap_or_default();
                (
                    n.setting("size").and_then(Value::number).unwrap(),
                    edges.len(),
                    id.clone(),
                )
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    };
    let seen = |edit: &Edit| steps(&edit.state.scene).iter().map(|s| (s.0, s.1)).collect::<Vec<_>>();
    go(&mut edit, "bevel", ask(&edges, 0.1, true));
    assert_eq!(seen(&edit), [(0.1, 3)]);
    let first = steps(&edit.state.scene)[0].2.clone();
    // one of them alone leaves the others where they are
    go(&mut edit, "bevel", ask(&edges[..1], 0.2, true));
    assert_eq!(seen(&edit), [(0.1, 2), (0.2, 1)]);
    let old = edit.state.scene.write();
    // a face that a bevel made stands for all of its edges, and no step is added
    let mut round = part("Cube", &["round"]);
    round.handle.of[0].by = first.to_string().into();
    go(&mut edit, "bevel", ask(&[round.clone()], 0.3, true));
    assert_eq!(seen(&edit), [(0.2, 1), (0.3, 2)]);
    assert_eq!(steps(&edit.state.scene)[1].2, first);
    // every copy means this one too
    let one = &edges[0];
    go(&mut edit, "bevel", ask(std::slice::from_ref(one), 0.4, false));
    let alone = steps(&edit.state.scene);
    assert!(alone.iter().any(|s| (s.0, s.1) == (0.4, 1)), "{alone:?}");
    let copy = Scene::read(&edit.state.scene.write()).unwrap();
    assert_eq!(steps(&copy), alone);
    assert_ne!(old, edit.state.scene.write());
    // only edges, and only of something
    let face = part("Cube", &["+z"]);
    let why = refused(&mut edit, "bevel", ask(&[face], 0.1, true));
    assert!(why.contains("Only edges"), "{why}");
}

/// Scenes of the old app keep their ids, which look like any word. A copy's bevel still belongs to the copy, not to the first one.
#[test]
fn a_copy_of_a_beveled_object_of_the_old_app_has_its_own_bevel() {
    let text = |id: &str| -> Value { id.into() };
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_cube", args([]));
    let cube = id(&edit.state, "Cube");
    let shape = edit.state.scene.objects().get(&cube).unwrap().node().unwrap().clone();
    let mut edge = part("Cube", &["+x", "+z"]);
    for face in &mut edge.handle.of {
        face.by = shape.to_string().into();
        face.copies[0].0 = shape.to_string().into();
    }
    let ask = [("parts", Value::List([edge.write()].into())), ("size", 0.1.into())];
    go(&mut edit, "bevel", args(ask));
    let nodes = edit.state.scene.nodes();
    let (step, _) = nodes.iter().find(|(_, n)| *n.kind == *"field_edge_bevel").unwrap();
    let step = step.clone();
    let mut node = orrastra_scene::Node::clone(edit.state.scene.nodes().get(&step).unwrap());
    let old = r#"[{"part": "e", "nodes": {"e": {"kind": "edge", "radius": 0.2, "faces": [{"shape": "SHAPE", "face": "+x"}]}}}]"#;
    let mut settings = node.all().map("params").unwrap().clone();
    settings.set("edits", text(&old.replace("SHAPE", &shape)));
    node.put("params", Value::Map(settings));
    edit.scene().set_node(&step, node);
    let old = edit.state.scene.write().replace(&*shape, "box_1");
    let scene = Scene::read(&old).unwrap();

    let mut twice = Edit::new(State::default());
    twice.state.scene = scene.clone();
    go(&mut twice, "select", args([("objects", "Cube".into())]));
    go(&mut twice, "duplicate", args([]));
    let mut pasted = Edit::new(State::default());
    pasted.state.scene = scene;
    go(&mut pasted, "paste", args([("piece", text(&old))]));
    for edit in [twice, pasted] {
        let scene = &edit.state.scene;
        let steps = scene.nodes().iter().filter(|(_, n)| *n.kind == *"field_edge_bevel");
        let mut own = vec![];
        for (step, node) in steps {
            let shape = scene.wires_in(step).next().unwrap().from.to_string();
            let edges = node.setting("edges").and_then(Value::list).unwrap();
            for face in Anchor::read(&edges[0]).unwrap().handle.of {
                assert_eq!(
                    (&*face.by, &*face.copies[0].0, &*face.copies[1].0),
                    (&*shape, &*shape, "ring")
                );
            }
            let edits = node.setting("edits").and_then(Value::text).unwrap();
            assert!(edits.contains(&format!("\"{shape}\"")), "{shape}: {edits}");
            own.push(shape);
        }
        own.sort();
        own.dedup();
        assert_eq!(own.len(), 2, "each has a shape of its own: {own:?}");
    }
}

/// Everything is a meter over what it lands on, which takes a while to work out, as in a heavy scene.
struct Slow(Arc<std::sync::atomic::AtomicU64>);

impl orrastra_core::FinishedShapes for Slow {
    fn rests(&self, _: &Desk, falling: &orrastra_core::Falling) -> anyhow::Result<Vec<Option<Matrix>>> {
        let (began, takes) = (Instant::now(), self.0.load(std::sync::atomic::Ordering::Relaxed));
        while began.elapsed().as_millis() < u128::from(takes) && !(falling.given_up)() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let down = Matrix {
            at: [0.0, 0.0, -1.0],
            ..Matrix::NONE
        };
        Ok(vec![Some(down); falling.groups.len()])
    }

    fn ends(&self, _: &Desk, _: &orrastra_core::Falling, _: &[V3]) -> anyhow::Result<Vec<f64>> {
        anyhow::bail!("nobody asks")
    }
}

/// Drops that take a while, as in a heavy scene. The keys count for what was picked when they were pressed, undo takes back what still falls
/// and nothing else, and a script that drops things can be stopped.
#[test]
fn quick_hands_and_slow_drops() {
    use std::sync::atomic::Ordering::Relaxed;
    let desk = Desk::open(|| {});
    let long = Arc::new(std::sync::atomic::AtomicU64::new(150));
    desk.knows(Slow(long.clone()));
    desk.run("add_cube", []);
    desk.run("add_sphere", []);
    until(&desk, |s| s.scene.objects().len() == 2);
    let high = |s: &State, label: &str| world(&s.scene, s.scene.called(label).next().unwrap()).at[2];
    let start = ["Cube", "Sphere"].map(|label| high(&desk.now(), label));
    let fell = |s: &State| [0, 1].map(|i| start[i] - high(s, ["Cube", "Sphere"][i]));
    let pick = |label: &str| desk.run("select", [("objects", label.into()), ("how", "new".into())]);

    pick("Cube");
    desk.run("drop_onto_below", []);
    pick("Sphere");
    desk.run("drop_onto_below", []);
    pick("Cube");
    until(&desk, |s| fell(s) == [1.0, 1.0]);

    // the second is taken back, then the first
    desk.run("drop_onto_below", []);
    desk.run("drop_to_floor", []);
    desk.run("undo", []);
    desk.run("undo", []);
    desk.run("undo", []); // and now the step before them
    until(&desk, |s| fell(s) == [1.0, 0.0]);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(fell(&desk.now()), [1.0, 0.0]);
    assert!(!desk.messages().iter().any(|m| m.bad));

    long.store(60_000, Relaxed);
    let to = desk.clone();
    let code = "app.drop_to_floor(objects='Cube')".into();
    let script = Script {
        code,
        ..Script::default()
    };
    let runs = std::thread::spawn(move || to.python().wait(&to, script));
    std::thread::sleep(Duration::from_millis(500));
    desk.run("stop_script", []);
    let began = Instant::now();
    runs.join().unwrap();
    assert!(began.elapsed().as_secs() < 20 && fell(&desk.now()) == [1.0, 0.0]);
}

/// All strokes of a step go onto the same objects. Others get a step of their own, unless a mask would be lost that way.
#[test]
fn a_sculpt_goes_onto_other_objects() {
    let mut edit = Edit::new(State::default());
    for _ in 0..3 {
        go(&mut edit, "add_cube", args([]));
    }
    let onto = |all: &str| args([("object", "Cube".into()), ("onto", all.into())]);
    let steps = |edit: &Edit| {
        let all = edit
            .state
            .scene
            .nodes()
            .iter()
            .filter(|(_, n)| *n.kind == *"sculpt_layer");
        let onto = |id| edit.state.scene.wires_in(id).filter(|w| *w.into == *"onto").count();
        let mut all: Vec<usize> = all.map(|(id, _)| onto(id)).collect();
        all.sort_unstable();
        all
    };
    for (all, now) in [
        ("Cube.001", vec![1]),
        ("Cube.001", vec![1]),
        ("Cube.001, Cube.002", vec![1, 2]),
    ] {
        go(&mut edit, "sculpt_project", onto(all));
        assert_eq!(steps(&edit), now);
    }
    // what is picked counts, and then what it went onto before
    go(&mut edit, "select", args([("objects", "Cube".into())]));
    go(&mut edit, "sculpt_project", args([]));
    assert_eq!(steps(&edit), [1, 2]);
    go(&mut edit, "select", args([("objects", "Cube, Cube.002".into())]));
    let why = refused(&mut edit, "sculpt_project", args([]));
    assert!(why.contains("circle"), "{why}");

    go(&mut edit, "sculpt_mask_invert", args([("object", "Cube".into())]));
    let why = refused(&mut edit, "sculpt_project", onto("Cube.001"));
    assert!(why.contains("masked"), "{why}");
}
