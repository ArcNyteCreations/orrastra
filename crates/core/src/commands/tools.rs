// SPDX-License-Identifier: GPL-3.0-or-later
//! Which tool the hand holds in the 3D view, what tools go by, and the outlines that pick.

use orrastra_field::HandleKind;
use orrastra_scene::{Setting, Value};

use super::view::rows;
use super::{Args, Command, Run, number, plain};
use crate::look::{Aim, Look, Opens, Outline, Pie, Task};
use crate::tools::{Axes, Base, CURSOR, Pivot, SHAPE, Target};

/// Id, name, icon, keys, help and what it does.
type Held = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
    fn(&mut Look, &Args),
);

pub(super) fn list() -> Vec<Command> {
    let tools: [Held; 8] = [
        (
            "tool_select",
            "Select Tool",
            "select",
            &["W"],
            "Click to pick, drag for a box, drag with Ctrl for a free line",
            |l, _| l.tool = None,
        ),
        (
            "tool_move",
            "Move Tool",
            "move",
            &[],
            "Drag in the view to move what is picked. Stays until another tool is chosen; G moves once",
            |l, _| l.tool = Some("move"),
        ),
        (
            "tool_rotate",
            "Rotate Tool",
            "rotate",
            &[],
            "Drag in the view to turn what is picked. Stays until another tool is chosen; R turns once",
            |l, _| l.tool = Some("rotate"),
        ),
        (
            "tool_scale",
            "Scale Tool",
            "scale",
            &[],
            "Drag in the view to size what is picked. Stays until another tool is chosen; S sizes once",
            |l, _| l.tool = Some("scale"),
        ),
        (
            "tool_transform",
            "Transform Tool",
            "transform",
            &[],
            "Arrows to move, rings to turn and boxes to size, all at once. A click on one lets you type its number",
            |l, _| l.tool = Some("transform"),
        ),
        (
            "tool_cursor",
            "Cursor Tool",
            "cursor",
            &[],
            "Click or drag in the view to put the 3D cursor there. Shift and the right button do it with any tool",
            |l, _| l.tool = Some(CURSOR),
        ),
        (
            "tool_shape",
            "Shape Tool",
            "vertexsel",
            &["Tab"],
            "Points, edges and faces of a shape light up, and a click picks them. Hold the key to have it for a moment",
            |l, _| (l.tool, l.only_origins) = (Some(SHAPE), false),
        ),
        (
            "tool_cut",
            "Cut Tool",
            "cutter",
            &[],
            "Draw on a face to cut into it, or to put something on. With the outline that was used last",
            |l, _| l.tool = Some(l.cuts),
        ),
    ];
    let kinds = vec![
        (
            "shape_points",
            "Only Points",
            &[][..],
            "vertex select mode corners",
            4,
            "With the Shape tool only points light up. Its key while that is on is 1; again, and all do",
            (|l, _| only(l, HandleKind::Point)) as fn(&mut Look, &Args),
        ),
        (
            "shape_edges",
            "Only Edges",
            &[],
            "edge select mode",
            4,
            "With the Shape tool only edges light up. Its key while that is on is 2; again, and all do",
            |l, _| only(l, HandleKind::Edge),
        ),
        (
            "shape_faces",
            "Only Faces",
            &[],
            "face select mode sides",
            4,
            "With the Shape tool only faces light up. Its key while that is on is 3; again, and all do",
            |l, _| only(l, HandleKind::Face),
        ),
    ];
    let outlines = vec![
        (
            "select_box",
            "Box",
            &["B"][..],
            "border region rectangle",
            5,
            "Pick with a box, drawn from anywhere. Shift adds, Ctrl takes away, both leave only what is in it",
            (|l, _| l.outline = Some(Outline::Box)) as fn(&mut Look, &Args),
        ),
        (
            "select_lasso",
            "Lasso",
            &[],
            "free line draw region",
            5,
            "Pick with a line drawn around things. Dragging with Ctrl does it too",
            |l, _| l.outline = Some(Outline::Lasso),
        ),
        (
            "wholly_inside",
            "Only What Is Inside",
            &[],
            "box lasso window crossing touch fully enclosed",
            5,
            "Box and lasso take only what is in them as a whole, not all they touch",
            |l, _| l.wholly = !l.wholly,
        ),
        (
            "select_brush",
            "Brush",
            &["C"],
            "circle paint",
            5,
            "Paint over what to pick. Ctrl takes away, [ and ] or the wheel change its size, Escape puts it away",
            |l, _| l.outline = Some(Outline::Brush),
        ),
        (
            "see_through",
            "See-Through Picking",
            &["Alt+X"],
            "behind hidden occlude limit front back xray",
            5,
            "Box, lasso and brush also take points, edges and faces that are hidden. Off, only what is seen. With X-Ray it is always on",
            |l, _| l.see_through = !l.see_through,
        ),
        (
            "stay_on_object",
            "Stay on the Object",
            &[],
            "edit mode switch other transfer",
            5,
            "With the Shape tool, points, edges and faces of what is picked come before those of all else, and a box takes only them. \
             A click on another object goes on with that one",
            |l, _| l.stays = !l.stays,
        ),
        (
            "lock_pick",
            "Lock What Is Picked",
            &[],
            "selection keep freeze",
            5,
            "Clicks, boxes and brushes in the view leave what is picked as it is, until this is off again",
            |l, _| l.locked_pick = !l.locked_pick,
        ),
    ];
    let keys = vec![
        (
            "toggle_cut_body",
            "Body of a Cut",
            &[][..],
            "cutter wireframe walls floor boxcutter preview",
            3,
            "While you draw a cut, show its walls and floor as lines. Off, only the outline",
            (|l, _| l.cut_body = !l.cut_body) as fn(&mut Look, &Args),
        ),
        (
            "toggle_keys",
            "Pressed Keys",
            &[],
            "show screencast teaching video mouse buttons",
            3,
            "Show the keys and mouse buttons that are pressed in a corner of the view. Never what is typed as text",
            |l, _| l.keys = !l.keys,
        ),
    ];
    let tools = tools.into_iter().flat_map(|(id, name, icon, keys, help, run)| {
        let words = match id {
            "tool_shape" => "active tool edit mode vertex vertices points edges faces polygon",
            _ => "active tool",
        };
        rows("Tools", vec![(id, name, keys, words, 0, help, run)]).map(move |c| Command { icon: Some(icon), ..c })
    });
    tools
        .chain(rows("Tools", kinds))
        .chain(cuts())
        .chain(axes_and_pivots())
        .chain(snapping())
        .chain(rows("Select", outlines))
        .chain(rows("Overlays", keys))
        .collect()
}

/// The outlines the cutter draws. Their ids are those of the tools, after `tool_`.
fn cuts() -> impl Iterator<Item = Command> {
    fn hold(look: &mut Look, tool: &'static str) {
        (look.tool, look.cuts) = (Some(tool), tool);
    }
    let all: Vec<(Said, Does)> = vec![
        (
            (
                "cut_pie",
                "Cut...",
                &["K"],
                "knife boolean hard surface boxcutter pie",
                "Which outline the cutter draws. Hold the key, flick the mouse and let go; then draw on a face",
            ),
            |l, _| l.opens = Some(Opens::Pie(Pie::Cut)),
        ),
        (
            (
                "tool_cut_box",
                "Cut a Box",
                &[],
                "rectangle square boxcutter pocket slot",
                "Drag a box on a face, then move to set how deep it goes. Out of the face it puts something on",
            ),
            |l, _| hold(l, "cut_box"),
        ),
        (
            (
                "tool_cut_circle",
                "Cut a Circle",
                &[],
                "round hole drill boxcutter",
                "Drag a circle on a face from its middle, then move to set how deep it goes",
            ),
            |l, _| hold(l, "cut_circle"),
        ),
        (
            (
                "tool_cut_sides",
                "Cut Equal Sides",
                &[],
                "ngon hexagon triangle polygon boxcutter",
                "Drag an outline with equal sides from its middle. The wheel changes how many it has",
            ),
            |l, _| hold(l, "cut_sides"),
        ),
        (
            (
                "tool_cut_line",
                "Cut Point by Point",
                &[],
                "ngon polygon draw line knife boxcutter custom",
                "Click the corners of an outline on a face, the first one again to close it. Ctrl+Z takes the last one back",
            ),
            |l, _| hold(l, "cut_line"),
        ),
        (
            (
                "tool_cut_lasso",
                "Cut Freehand",
                &[],
                "draw free line lasso boxcutter engrave",
                "Draw an outline on a face with the button held down",
            ),
            |l, _| hold(l, "cut_lasso"),
        ),
        (
            (
                "tool_cut_side",
                "Cut Off a Side",
                &[],
                "line slice bisect knife plane split boxcutter",
                "Drag a line across a part: all on one side of it goes. A key takes the other side",
            ),
            |l, _| hold(l, "cut_side"),
        ),
        (
            (
                "details_pie",
                "Lines and Hardware...",
                &["Shift+K"],
                "panel line slot groove seam detail pie",
                "Panel lines, slots, holes, screws and rivets. Hold the key, flick the mouse and let go; then draw on a face",
            ),
            |l, _| l.opens = Some(Opens::Pie(Pie::Details)),
        ),
        (
            (
                "tool_cut_path",
                "Panel Line",
                &[],
                "groove seam gap shut line path engrave boxcutter decalmachine",
                "Click along a surface: a thin line is cut, as deep everywhere, over edges and around curves. Click the last point \
                 again to end it, or the first to close it",
            ),
            |l, _| hold(l, "cut_path"),
        ),
        (
            (
                "tool_cut_slot",
                "Slot",
                &[],
                "oblong obround groove keyway long hole vent",
                "Click where it begins and where it ends, then how wide it is and how deep. A bends it into an arc",
            ),
            |l, _| hold(l, "cut_slot"),
        ),
        (
            (
                "tool_cut_hole",
                "Hole",
                &[],
                "drill bore counterbore countersink tap metric inch",
                "Click on a face: a drilled hole for a screw. Hold the button and turn the wheel for another size",
            ),
            |l, _| hold(l, "cut_hole"),
        ),
        (
            (
                "tool_cut_screw",
                "Screw",
                &[],
                "bolt nut fastener cap hex countersunk metric inch kitops",
                "Click on a face: a screw with its hole. Hold the button and turn the wheel for another size, H for another head",
            ),
            |l, _| hold(l, "cut_screw"),
        ),
        (
            (
                "tool_cut_rivet",
                "Rivet",
                &[],
                "fastener aircraft plate kitops",
                "Click on a face: a rivet with its hole. Hold the button and turn the wheel for another size",
            ),
            |l, _| hold(l, "cut_rivet"),
        ),
        (
            (
                "tool_cut_vent",
                "Vent",
                &[],
                "louvre grille slots air plug kitops",
                "Drag a box on a face: a sunk field with slots. The wheel says how many, S leans them into louvres",
            ),
            |l, _| hold(l, "cut_vent"),
        ),
        (
            (
                "tool_cut_panel",
                "Panel",
                &[],
                "plate cover hatch plug kitops",
                "Drag a box on a face: a plate with a screw in each corner",
            ),
            |l, _| hold(l, "cut_panel"),
        ),
        (
            (
                "tool_cut_handle",
                "Handle",
                &[],
                "grip bar pull plug kitops",
                "Drag on a face as wide as the handle is to be",
            ),
            |l, _| hold(l, "cut_handle"),
        ),
        (
            (
                "tool_cut_kit",
                "Kit Piece",
                &[],
                "insert plug library asset kitbash kitops meshmachine greeble",
                "Click on a face: a part you kept goes there, joined or cut in. Hold the button and turn the wheel for another size. \
                 Kit Pieces... has them all, to choose one",
            ),
            |l, _| {
                hold(l, "cut_kit");
                if l.kit.is_none() {
                    l.boxed = Some("kit");
                }
            },
        ),
        (
            (
                "tool_cut_again",
                "Cut Like Last Time",
                &[],
                "repeat same stamp boxcutter",
                "One click puts what was cut with last in another place, with its size, depth and edges",
            ),
            |l, _| {
                l.cutter = None;
                hold(l, "cut_again");
            },
        ),
        (
            (
                "cut_shapes",
                "Shapes to Cut With...",
                &[],
                "custom library insert stamp boxcutter kept saved",
                "The shapes you kept and the last ones you cut with. Choose one, then click where it goes",
            ),
            |l, _| l.opens = Some(Opens::CutShapes),
        ),
    ];
    said("Tools", 3, all)
}

fn only(look: &mut Look, kind: HandleKind) {
    look.only = (look.only != Some(kind)).then_some(kind);
}

/// What a person says of a setting: id, name, keys, words, help.
type Said = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static str,
);
type Does = fn(&mut Look, &Args);

fn said(menu: &'static str, group: u8, all: Vec<(Said, Does)>) -> impl Iterator<Item = Command> {
    let one = move |((id, name, keys, words, help), run): (Said, Does)| (id, name, keys, words, group, help, run);
    rows(menu, all.into_iter().map(one).collect())
}

fn axes_and_pivots() -> impl Iterator<Item = Command> {
    let axes: Vec<(Said, Does)> = vec![
        (
            (
                "axes_pie",
                "Axes...",
                &[","],
                "orientation pie",
                "Which way X, Y and Z of the tools point. Hold the key, flick the mouse and let go",
            ),
            |l, _| l.opens = Some(Opens::Pie(Pie::Axes)),
        ),
        (
            (
                "toggle_local",
                "Local Axes",
                &[],
                "orientation global own",
                "X, Y and Z are the axes of the object, not of the world. Pressing the key of an axis twice gives the other",
            ),
            |l, _| {
                l.handling.axes = if l.handling.axes == Axes::Local {
                    Axes::Global
                } else {
                    Axes::Local
                }
            },
        ),
        (
            (
                "axes_global",
                "Global Axes",
                &[],
                "orientation world",
                "X, Y and Z are the axes of the world",
            ),
            |l, _| l.handling.axes = Axes::Global,
        ),
        (
            (
                "axes_normal",
                "Normal Axes",
                &[],
                "orientation face direction",
                "Z points out of the face, edge or point that is picked with the Shape tool. Without one, the object's own axes",
            ),
            |l, _| l.handling.axes = Axes::Normal,
        ),
        (
            (
                "axes_gimbal",
                "Gimbal Axes",
                &[],
                "orientation euler rotation",
                "To turn about just the axes of the three rotation numbers, so that each turn changes one of them",
            ),
            |l, _| l.handling.axes = Axes::Gimbal,
        ),
        (
            (
                "axes_view",
                "View Axes",
                &[],
                "orientation screen",
                "X goes to the right in the view, Y up, Z toward you",
            ),
            |l, _| l.handling.axes = Axes::View,
        ),
        (
            (
                "axes_cursor",
                "Cursor Axes",
                &[],
                "orientation 3d",
                "X, Y and Z are the axes of the 3D cursor",
            ),
            |l, _| l.handling.axes = Axes::Cursor,
        ),
        (
            (
                "axes_parent",
                "Parent Axes",
                &[],
                "orientation",
                "X, Y and Z are the axes of what the object hangs on, or the world's",
            ),
            |l, _| l.handling.axes = Axes::Parent,
        ),
        (
            (
                "axes_plane",
                "Work Plane Axes",
                &[],
                "orientation custom own named",
                "X, Y and Z are the axes of the work plane. A plane you kept under a name brings its axes along",
            ),
            |l, _| l.handling.axes = Axes::Plane,
        ),
    ];
    let pivots: Vec<(Said, Does)> = vec![
        (
            (
                "pivot_pie",
                "Pivot...",
                &["."],
                "pie",
                "The point tools turn and scale about. Hold the key, flick the mouse and let go",
            ),
            |l, _| l.opens = Some(Opens::Pie(Pie::Pivot)),
        ),
        (
            (
                "pivot_median",
                "Median Point",
                &[],
                "pivot middle center",
                "Turn and scale about the middle of all origins",
            ),
            |l, _| (l.handling.pivot, l.pivot_at) = (Pivot::Median, None),
        ),
        (
            (
                "pivot_bounds",
                "Bounding Box Center",
                &[],
                "pivot middle around",
                "Turn and scale about the middle of the box around what is picked",
            ),
            |l, _| (l.handling.pivot, l.pivot_at) = (Pivot::Bounds, None),
        ),
        (
            (
                "pivot_active",
                "Active Element",
                &[],
                "pivot",
                "Turn and scale about the origin of the active object",
            ),
            |l, _| (l.handling.pivot, l.pivot_at) = (Pivot::Active, None),
        ),
        (
            (
                "pivot_cursor",
                "Pivot at 3D Cursor",
                &[],
                "about",
                "Turn and scale about the 3D cursor",
            ),
            |l, _| (l.handling.pivot, l.pivot_at) = (Pivot::Cursor, None),
        ),
        (
            (
                "pivot_individual",
                "Individual Origins",
                &[],
                "pivot each own",
                "Turn and scale each object about its own origin",
            ),
            |l, _| (l.handling.pivot, l.pivot_at) = (Pivot::Individual, None),
        ),
        (
            (
                "pivot_border",
                "Mask Border",
                &[],
                "pivot joint sculpt",
                "Turn and scale what is not masked about where the mask begins, as a limb about its joint",
            ),
            |l, _| (l.handling.pivot, l.pivot_at) = (Pivot::Border, None),
        ),
        (
            (
                "pivot_here",
                "Pivot at a Point...",
                &["Alt+."],
                "temporary click place",
                "Click a point: tools turn and scale about it until something else is picked. Escape or the key again leaves it",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::Pivot)).then_some(Aim::Pivot),
        ),
        (
            (
                "pin_pivot",
                "Pin Pivot",
                &[],
                "keep temporary hold",
                "Keep the point of Pivot at a Point when something else is picked. Any other pivot lets go of it",
            ),
            |l, _| l.pivot_pinned = !l.pivot_pinned,
        ),
    ];
    let mirror: Vec<(Said, Does)> = vec![(
        (
            "mirror_across",
            "Mirror Across...",
            &["Ctrl+M"],
            "flip reflect symmetry copy",
            "Then X, Y or Z mirrors what is picked across that axis of the tools, about their pivot. With Shift it mirrors a copy",
        ),
        |l, _| l.mirrors = !l.mirrors,
    )];
    let origins: Vec<(Said, Does)> = vec![
        (
            (
                "toggle_only_origins",
                "Only Origins",
                &["D"],
                "affect pivot gizmo edit origin mode",
                "Move and Rotate take only the origins of what is picked; the shapes stay. Tap the key to switch, or hold it",
            ),
            |l, _| {
                l.only_origins = !l.only_origins;
                if l.tool == Some(SHAPE) {
                    l.tool = None;
                }
            },
        ),
        (
            (
                "origin_here",
                "Origin to a Place...",
                &[],
                "click pick point edge face hole pivot",
                "Click a point, an edge, a face or a hole: the origin of what is picked goes there, with its axes along it",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::Origin)).then_some(Aim::Origin),
        ),
    ];
    let towards: Vec<(Said, Does)> = vec![
        (
            (
                "turn_towards_here",
                "Turn Towards a Place...",
                &["Shift+T"],
                "look at aim point camera surface",
                "Click a place: what is picked turns towards it, about its own origin",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::Towards)).then_some(Aim::Towards),
        ),
        (
            (
                "face_to_face",
                "Face to Face...",
                &[],
                "align match touch mate flush lay on side",
                "Click a face of an object, then one of another: the first is laid on the second. On edges they come in line too",
            ),
            |l, _| {
                let on = matches!(l.aim, Some(Aim::Side | Aim::OtherSide));
                l.aim = (!on).then_some(Aim::Side);
            },
        ),
    ];
    let lights: Vec<(Said, Does)> = vec![
        (
            (
                "shine_here",
                "Place Light by Its Shine...",
                &[],
                "lamp highlight reflection aim glint click",
                "Click a surface: the picked lights move so that their shine is seen there. The wheel takes them nearer or farther",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::Shine)).then_some(Aim::Shine),
        ),
        (
            (
                "light_face_here",
                "Place Light to Face a Spot...",
                &[],
                "lamp direct aim normal click",
                "Click a surface: the picked lights stand straight out from there and face it. The wheel takes them nearer or farther",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::LightFace)).then_some(Aim::LightFace),
        ),
        (
            (
                "light_shadow_here",
                "Place Light by a Shadow...",
                &[],
                "lamp cast click",
                "Click what is to throw a shadow, then where the shadow is to fall",
            ),
            |l, _| {
                let on = matches!(l.aim, Some(Aim::ShadowCaster | Aim::Shadow));
                l.aim = (!on).then_some(Aim::ShadowCaster);
            },
        ),
    ];
    let follows: Vec<(Said, Does)> = vec![(
        (
            "follow_here",
            "Follow a Face, Edge or Hole...",
            &[],
            "attach stick pin bolt parent surface feature child constraint",
            "Click a face, an edge, a point or a hole: what is picked goes along with it from then on, wherever the steps of that shape \
             take it. Nothing moves",
        ),
        |l, _| l.aim = (l.aim != Some(Aim::Follow)).then_some(Aim::Follow),
    )];
    let adds: Vec<(Said, Does)> = vec![(
        (
            "toggle_add_by_click",
            "Where You Click",
            &[],
            "place under mouse cursor new surface face",
            "What you add then waits for a click, and stands on the face, edge or grid you click",
        ),
        |l, _| l.adds_by_click = !l.adds_by_click,
    )];
    said("Tools", 1, axes)
        .chain(said("Add", 8, adds))
        .chain(said("Tools", 2, pivots))
        .chain(said("Object", 0, mirror))
        .chain(said("Object", 2, follows))
        .chain(said("Object", 3, origins))
        .chain(said("Object", 6, towards))
        .chain(said("Object", 6, lights))
}

/// What the magnet does.
fn snapping() -> impl Iterator<Item = Command> {
    fn target(look: &mut Look, target: Target) {
        look.handling.snapping.to.turn_around(target);
    }
    let on: Vec<(Said, Does)> = vec![(
        (
            "toggle_snap",
            "Snap",
            &["Shift+Tab"],
            "magnet",
            "Tools land on points, edges and middles near the pointer. Ctrl turns it around for as long as it is held",
        ),
        |l, _| l.handling.snapping.on = !l.handling.snapping.on,
    )];
    let to: Vec<(Said, Does)> = vec![
        (
            (
                "snap_point",
                "To Points",
                &[],
                "snap vertex corner",
                "Land on corners and other points of shapes",
            ),
            |l, _| target(l, Target::Point),
        ),
        (
            (
                "snap_middle",
                "To Middles of Edges",
                &[],
                "snap midpoint",
                "Land halfway along an edge",
            ),
            |l, _| target(l, Target::Middle),
        ),
        (
            (
                "snap_center",
                "To Centers",
                &[],
                "snap circle hole round axis",
                "Land in the middle of a round edge or hole. Go over its rim first, and its center shows",
            ),
            |l, _| target(l, Target::Center),
        ),
        (
            (
                "snap_face_middle",
                "To Middles of Faces",
                &[],
                "snap center",
                "Land in the middle of a face",
            ),
            |l, _| target(l, Target::FaceMiddle),
        ),
        (
            (
                "snap_crossing",
                "To Crossings",
                &[],
                "snap mirror section symmetry plane intersection",
                "Land where an edge goes through a mirror of its shape, or through the work plane",
            ),
            |l, _| target(l, Target::Crossing),
        ),
        (
            (
                "snap_origin",
                "To Origins",
                &[],
                "snap pivot empty",
                "Land on the origins of objects",
            ),
            |l, _| target(l, Target::Origin),
        ),
        (
            (
                "snap_square",
                "To Edges, Square",
                &[],
                "snap perpendicular",
                "Land where the way from the start meets an edge at a right angle",
            ),
            |l, _| target(l, Target::Square),
        ),
        (
            ("snap_edge", "To Edges", &[], "snap line", "Land anywhere on an edge"),
            |l, _| target(l, Target::Edge),
        ),
        (
            (
                "snap_volume",
                "To Insides",
                &[],
                "snap volume thickness",
                "Land halfway through what is under the pointer",
            ),
            |l, _| target(l, Target::Volume),
        ),
        (
            (
                "snap_face",
                "To Faces",
                &[],
                "snap surface",
                "Land on the surface under the pointer",
            ),
            |l, _| target(l, Target::Face),
        ),
    ];
    let when: Vec<(Said, Does)> = vec![
        (
            (
                "snap_moves",
                "Snap When Moving",
                &[],
                "translate",
                "Moving lands on targets. Without it, it goes in round steps",
            ),
            |l, _| l.handling.snapping.moves = !l.handling.snapping.moves,
        ),
        (
            (
                "snap_turns",
                "Snap When Turning",
                &[],
                "rotate",
                "Turning points at targets. Without it, it goes in round steps",
            ),
            |l, _| l.handling.snapping.turns = !l.handling.snapping.turns,
        ),
        (
            (
                "snap_sizes",
                "Snap When Sizing",
                &[],
                "scale",
                "Sizing reaches to targets. Without it, it goes in round steps",
            ),
            |l, _| l.handling.snapping.sizes = !l.handling.snapping.sizes,
        ),
    ];
    let base: Vec<(Said, Does)> = vec![
        (
            (
                "snap_with_closest",
                "Land With the Closest",
                &[],
                "snap base corner",
                "The nearest corner or origin of what is moved lands on the target",
            ),
            |l, _| l.handling.snapping.base = Base::Closest,
        ),
        (
            (
                "snap_with_pivot",
                "Land With the Pivot",
                &[],
                "snap base center median",
                "The pivot of what is moved lands on the target",
            ),
            |l, _| l.handling.snapping.base = Base::Pivot,
        ),
        (
            (
                "snap_with_active",
                "Land With the Active",
                &[],
                "snap base",
                "The origin of the active object lands on the target",
            ),
            |l, _| l.handling.snapping.base = Base::Active,
        ),
    ];
    let how: Vec<(Said, Does)> = vec![
        (
            (
                "snap_turns_along",
                "Stand On the Face",
                &[],
                "align rotation normal",
                "What is moved turns, so that its own Z points out of the face it lands on",
            ),
            |l, _| l.handling.snapping.align = !l.handling.snapping.align,
        ),
        (
            (
                "snap_stays_flat",
                "Stay in the Plane",
                &[],
                "project onto self work",
                "What is moved stays in the work plane, or in the plane of the view, and lands beside its target",
            ),
            |l, _| l.handling.snapping.flat = !l.handling.snapping.flat,
        ),
        (
            (
                "snap_onto_plane",
                "Land on the Work Plane",
                &[],
                "project drop flat drawing sketch",
                "Points beside the work plane count where they lie in it, straight above or below. It does nothing while there is no work plane",
            ),
            |l, _| l.handling.snapping.laid = !l.handling.snapping.laid,
        ),
        (
            (
                "snap_on_grid",
                "Steps on the Grid",
                &[],
                "absolute increment",
                "Round steps count from the zero point of the world, not from where a thing was",
            ),
            |l, _| l.handling.snapping.grid = !l.handling.snapping.grid,
        ),
    ];
    let steps = Command {
        words: "increment grid angle degrees length",
        inputs: vec![
            Setting {
                unit: "m".into(),
                ..number(
                    "length",
                    "Length",
                    "Of moves, in meters. 0 goes by how much is seen",
                    0.0,
                )
            },
            Setting {
                unit: "°".into(),
                ..number("angle", "Angle", "Of turns, in degrees. With Shift a fifth of it", 5.0)
            },
        ],
        ..plain(
            "snap_steps",
            "Snap Steps...",
            ("Snap", 4),
            "How long the round steps are that a tool goes in while it snaps to nothing",
            Run::Window(|l, a| {
                let number = |name| a.0.get(name).and_then(Value::number).filter(|x: &f64| x.is_finite());
                let s = &mut l.handling.snapping;
                s.length = number("length").filter(|x| *x >= 0.0).unwrap_or(0.0);
                s.angle = number("angle").filter(|x| *x > 0.0).unwrap_or(5.0);
            }),
        )
    };
    let places: Vec<(Said, Does)> = vec![(
        (
            "snap_pie",
            "Cursor and Selection...",
            &["Shift+S"],
            "pie 3d",
            "Put the 3D cursor where something is, or what is picked where the cursor is. Hold the key, flick and let go",
        ),
        |l, _| l.opens = Some(Opens::Pie(Pie::Snap)),
    )];
    let words = "construction workplane drawing surface sketch";
    let plane: Vec<(Said, Does)> = vec![
        (
            (
                "work_plane_to_face",
                "Work Plane to Face...",
                &["Shift+W"],
                words,
                "Click a face, an edge or a point: the work plane lies there. Its X goes along the edge, or the solid's side",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::Plane)).then_some(Aim::Plane),
        ),
        (
            (
                "work_plane_facing",
                "Work Plane Facing the View...",
                &[],
                words,
                "Click a place: the work plane goes through it and faces you, with its X to the right",
            ),
            |l, _| l.aim = (l.aim != Some(Aim::PlaneFacing)).then_some(Aim::PlaneFacing),
        ),
        (
            (
                "work_plane_to_picked",
                "Work Plane to What Is Picked",
                &["Alt+W"],
                words,
                "Lay the work plane into the picked face and look straight onto it. Halfway between two faces, square to a face along an edge, or through points and edges",
            ),
            |l, _| l.task = Some(Task::PlaneToPicks { looks: true }),
        ),
        (
            (
                "work_plane_under_view",
                "Work Plane to What Is Picked, View Stays",
                &["Shift+Alt+W"],
                words,
                "The same, and you go on looking from where you are",
            ),
            |l, _| l.task = Some(Task::PlaneToPicks { looks: false }),
        ),
        (
            (
                "view_onto_plane",
                "Look onto the Work Plane",
                &["Shift+Num 7"],
                "flat square align camera normal",
                "Look straight onto the work plane, with its X to the right. Without one, onto the floor",
            ),
            |l, _| l.task = Some(Task::OntoPlane),
        ),
    ];
    said("Snap", 0, on)
        .chain(said("Snap", 1, to))
        .chain(said("Snap", 2, when))
        .chain(said("Snap", 3, base))
        .chain(said("Snap", 4, how).map(|c| match c.id {
            "snap_onto_plane" => Command {
                refuses: |s| {
                    let none = s.scene.plane().is_none();
                    none.then_some("There is no work plane to land on. Lay one first")
                },
                ..c
            },
            _ => c,
        }))
        .chain([steps])
        .chain(said("Snap", 5, places))
        .chain(said("Snap", 8, plane))
}
