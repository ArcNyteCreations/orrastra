// SPDX-License-Identifier: GPL-3.0-or-later
//! Which tool the hand holds in the 3D view, what tools go by, and the outlines that pick.

use orrastra_field::HandleKind;

use super::view::rows;
use super::{Args, Command};
use crate::look::{Look, Outline};
use crate::tools::{Pivot, SHAPE};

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
    let tools: [Held; 5] = [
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
            "tool_shape",
            "Shape Tool",
            "vertexsel",
            &["Tab"],
            "Points, edges and faces of a shape light up, and a click picks them. Hold the key to have it for a moment",
            |l, _| l.tool = Some(SHAPE),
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
    let handling = vec![
        (
            "toggle_local",
            "Local Axes",
            &[][..],
            "orientation global own",
            1,
            "X, Y and Z are the axes of the object, not of the world. Pressing the key of an axis twice gives the other",
            (|l, _| l.handling.local = !l.handling.local) as fn(&mut Look, &Args),
        ),
        (
            "pivot_median",
            "Median Point",
            &[],
            "pivot middle center",
            2,
            "Turn and scale about the middle of all origins",
            |l, _| l.handling.pivot = Pivot::Median,
        ),
        (
            "pivot_active",
            "Active Element",
            &[],
            "pivot",
            2,
            "Turn and scale about the origin of the active object",
            |l, _| l.handling.pivot = Pivot::Active,
        ),
        (
            "pivot_cursor",
            "Pivot at 3D Cursor",
            &[],
            "about",
            2,
            "Turn and scale about the 3D cursor",
            |l, _| l.handling.pivot = Pivot::Cursor,
        ),
        (
            "pivot_individual",
            "Individual Origins",
            &[],
            "pivot each own",
            2,
            "Turn and scale each object about its own origin",
            |l, _| l.handling.pivot = Pivot::Individual,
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
    ];
    let keys = vec![(
        "toggle_keys",
        "Pressed Keys",
        &[][..],
        "show screencast teaching video mouse buttons",
        3,
        "Show the keys and mouse buttons that are pressed in a corner of the view. Never what is typed as text",
        (|l, _| l.keys = !l.keys) as fn(&mut Look, &Args),
    )];
    let tools = tools.into_iter().flat_map(|(id, name, icon, keys, help, run)| {
        rows("Tools", vec![(id, name, keys, "active tool", 0, help, run)])
            .map(move |c| Command { icon: Some(icon), ..c })
    });
    tools
        .chain(rows("Tools", kinds))
        .chain(rows("Tools", handling))
        .chain(rows("Select", outlines))
        .chain(rows("Overlays", keys))
        .collect()
}

fn only(look: &mut Look, kind: HandleKind) {
    look.only = (look.only != Some(kind)).then_some(kind);
}
