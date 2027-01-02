// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip: the settings of a command, one control each. The same one shows for a tool that runs, for the last thing done and
//! for a finished step. It knows which of them it is of, so nobody else has to.

use orrastra_core::{Ask, State, has_mirrors, is_left_over, names_things};
use orrastra_scene::{Kind, Map, Name, Setting, Value};

use crate::Input;

#[derive(Clone, Debug)]
pub struct Strip {
    pub of: Of,
    pub title: Name,
    pub controls: Vec<Control>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    /// A tool that runs.
    Drag,
    /// The last thing done, as long as the scene is of this version.
    Last(u64),
    /// The brush in the hand.
    Brush,
    /// The node of a finished step.
    Step(Name),
}

/// One setting.
#[derive(Clone, Debug)]
pub struct Control {
    pub setting: Setting,
    pub value: Value,
    /// Turns it on while the tool runs.
    pub key: Option<&'static str>,
    /// The hand moves it now.
    pub moves: bool,
    /// A number was typed for it.
    pub typed: bool,
}

/// What to do when a control was turned.
#[derive(Clone, Debug)]
pub enum Turned {
    /// Tell the tool that runs.
    Tool(Input),
    /// Set this of the brush.
    Brush(Name, Value),
    /// Give this command.
    Ask(Ask),
}

/// It says something only of a mirrored part, which no tool knows while it runs.
const ONE_SIDE: &str = "one_side";

/// Whether a setting changes anything, with the others as they are now. Places come from the hand.
pub(crate) fn counts(of: &str, setting: &Setting, now: impl Fn(&str) -> Option<Value>) -> bool {
    if matches!(setting.kind, Kind::Parts) || ["off", ONE_SIDE].contains(&&*setting.id) {
        return false;
    }
    if ["reach", "falloff"].contains(&&*setting.id) && now("pull_along").is_some() {
        return now("pull_along") == Some(true.into());
    }
    if (of, &*setting.id) == ("loop_cut", "flip") {
        return now("even") == Some(true.into());
    }
    if ["extrude", "inset_faces"].contains(&of) && *setting.id == *"together" {
        let parts = now("parts");
        return parts.as_ref().and_then(Value::list).is_some_and(|all| all.len() > 1);
    }
    if of == "pull" {
        let parts = now("parts");
        let kinds = parts.as_ref().and_then(Value::list).unwrap_or_default().iter();
        let mut are_faces = kinds.filter_map(|p| Some(&**p.map()?.text("kind")? == "face"));
        return match &*setting.id {
            "distance" => are_faces.any(|is| is),
            "by" | "alone" => are_faces.any(|is| !is),
            "turn_fold" => now("alone") == Some(true.into()),
            _ => false,
        };
    }
    if ["hardware", "put_hardware", "hardware_along_edges"].contains(&of) {
        let is = |id: &str, what: &str| now(id).is_some_and(|v| v.text() == Some(what));
        let (hole, screw) = (is("what", "hole"), is("what", "screw"));
        let (vent, panel, handle) = (is("what", "vent"), is("what", "panel"), is("what", "handle"));
        let blind = is("until", "depth");
        if vent || panel || handle {
            let screws = panel && is("held", "screws");
            return match &*setting.id {
                "what" | "span" | "high" | "scale" => true,
                "corner" => !handle,
                "slots" | "slot" | "slant" | "until" => vent,
                "depth" => vent && blind,
                "held" => panel,
                "size" => panel && !is("held", "nothing"),
                "diameter" => panel && !is("held", "nothing") && is("size", "own"),
                "head" => screws,
                "sunk" => screws && !is("head", "countersunk"),
                "mouth" => panel && is("held", "holes"),
                "bar" => handle,
                _ => false,
            };
        }
        return match &*setting.id {
            "center" | "location" | "rotation" | "centered" | "on" | "places" => false,
            "span" | "high" | "corner" | "slots" | "slot" | "slant" | "held" | "bar" => false,
            "diameter" => is("size", "own"),
            "head" => !hole,
            "sunk" => screw && !is("head", "countersunk"),
            "mouth" => hole,
            "fit" => !is("what", "rivet"),
            "depth" => blind,
            "tip" => blind && !is("what", "rivet"),
            "thread" => screw || hole && is("fit", "tapped"),
            "pitch" | "left" => is("thread", "real") && (screw || hole && is("fit", "tapped")),
            "length" | "nut" => screw && (*setting.id == *"length" || !blind),
            "turn" | "by_chance" => screw,
            _ => true,
        };
    }
    if of == "pattern" {
        let is = |id: &str, what: &str| now(id).is_some_and(|v| v.text() == Some(what));
        let by_hand = now("by").is_some_and(|v| v != Value::Null);
        let (ring, more) = (is("layout", "ring"), now("rows").and_then(|v| v.number()) > Some(1.0));
        let [along, area] = ["along", "area"].map(|what| is("layout", what));
        let line = along || area;
        return match &*setting.id {
            "path" | "margin" | "clipped" if !line => false,
            "margin" | "clipped" => area,
            "angle" => ring,
            "turns" => ring || along,
            "fit" => !ring && !area,
            "rows" => !ring && !line,
            // the hand says these
            "turn" => !ring && !along && !by_hand,
            "spacing" => area || !ring && !is("fit", "length") && (!by_hand || is("fit", "fill")),
            "length" => !ring && !line && !is("fit", "spacing") && !by_hand,
            "centered" => !area,
            "count" => ring || !area && !is("fit", "fill"),
            "row_spacing" | "stagger" => area || !ring && !along && more,
            "square_to" | "seen_at" | "path" | "location" | "orientation" | "axes" => false,
            _ => true,
        };
    }
    if !["cut", "draw_cut"].contains(&of) {
        return true;
    }
    let is = |id: &str, what: &str| now(id).is_some_and(|v| v.text() == Some(what));
    let some = |id: &str| now(id).is_some_and(|v| v.number() != Some(0.0));
    let adds = is("mode", "add") || is("mode", "make");
    let out = !adds && (is("until", "through") || is("until", "wall"));
    // a line has no floor and no far edge
    let marks = is("mode", "mark");
    let deep = !out && !marks;
    let line = is("shape", "line");
    let on = |id: &str| now(id) == Some(Value::Bool(true));
    // a band or a line that is cut can go along the surface, and then its floor is no plane
    let banded = (is("mode", "cut") || now("mode").is_none()) && some("band");
    let around = line && on("around");
    let by_width = banded && !is("profile", "square") && now("profile").is_some();
    let sunk = banded && (by_width || around || on("follow"));
    // flat it has no walls yet
    let face = is("mode", "face");
    match &*setting.id {
        "height" => face,
        "depth" | "until" | "past" | "gap" | "lift" | "wrap" | "mirror" if face => false,
        "bevel" | "floor" | "taper" | "wedge" | "bevel_style" | "floor_style" | "wedge_side"
            if face && !some("height") =>
        {
            false
        }
        "center" | "location" | "rotation" | "centered" | "across" | "on" | "up_to" | "points" | "mirror_at" => false,
        "depth" => !by_width && (sunk || !out && !is("until", "face")),
        "until" => !around,
        "profile" => banded,
        "follow" => banded && !by_width && !around,
        "around" => line,
        "mirror" => !around,
        "ends" => line && !around,
        "taper" | "lift" => !sunk,
        "past" => is("until", "face"),
        "band_side" => some("band") && !line,
        "gap" => marks || is("mode", "slice"),
        "bevel" => !marks && !sunk,
        "floor" | "wedge" => deep && !sunk,
        "wedge_side" => deep && !sunk && some("wedge"),
        "floor_style" => deep && !sunk && some("floor"),
        "bevel_style" => !marks && !sunk && some("bevel"),
        "sides" => is("shape", "ngon"),
        "size" => !is("shape", "drawn") && !line,
        "corner" => !is("shape", "circle"),
        "corner_style" => !is("shape", "circle") && some("corner"),
        _ => true,
    }
}

impl Control {
    fn plain(setting: &Setting, value: Value) -> Control {
        Control {
            setting: setting.clone(),
            value,
            key: None,
            moves: false,
            typed: false,
        }
    }
}

/// Whether an input holds what nodes and constraints are told by in a script. Nobody types these.
fn is_inner(input: &Setting) -> bool {
    const INNER: [&str; 11] = [
        "type",
        "group",
        "input",
        "output",
        "source",
        "target",
        "socket",
        "constraint",
        "at",
        "rect",
        "ruler",
    ];
    matches!(input.kind, Kind::Text) && INNER.contains(&&*input.id)
}

impl Strip {
    /// Of the last thing done. None when it can't be done over.
    pub fn of_last(state: &State) -> Option<Strip> {
        let last = state.last.as_ref()?;
        // a setting was set where it shows, and the rest are the file's own names of things
        if last.command.inputs.iter().any(|s| *s.id == *"param") {
            return None;
        }
        let control = |setting: &Setting| {
            // what was left out has nothing to go on from
            let value = last.args.0.get(&setting.id).filter(|v| **v != Value::Null)?;
            let from_here = ["seen_from", "seen_along"].contains(&&*setting.id); // it is the view, not a choice
            (!names_things(setting) && !is_inner(setting) && !from_here).then(|| Control::plain(setting, value.clone()))
        };
        Some(Strip {
            of: Of::Last(state.version),
            title: last.command.name.into(),
            controls: last
                .command
                .inputs
                .iter()
                .filter(|s| {
                    counts(last.command.id, s, |id| last.args.0.get(id).cloned())
                        || *s.id == *ONE_SIDE && has_mirrors(state)
                })
                .filter_map(control)
                .collect(),
        })
    }

    /// Of a step that is there, by its node.
    pub fn of_step(state: &State, node: &Name) -> Option<Strip> {
        let found = state.scene.nodes().get(node)?;
        let kind = state.scene.kind(found)?;
        let value = |s: &Setting| found.setting(&s.id).unwrap_or(&s.default).clone();
        Some(Strip {
            of: Of::Step(node.clone()),
            title: kind.name.clone(),
            controls: kind
                .settings
                .iter()
                .filter(|s| state.scene.reads(found, &s.id) && !is_left_over(s, found.setting(&s.id)))
                .filter(|s| counts(&kind.id, s, |id| Some(value(kind.setting(id)?))))
                .map(|s| Control::plain(s, value(s)))
                .collect(),
        })
    }

    /// Whether it still shows what is there. When not, it closes: something newer changed the scene.
    pub fn is_current(&self, state: &State) -> bool {
        match &self.of {
            Of::Drag | Of::Brush => true,
            Of::Last(version) => state.version == *version,
            Of::Step(node) => state.scene.nodes().get(node).is_some(),
        }
    }

    /// A control was set to this. `drag` holds together what is one gesture on the control. In words why it can't be.
    pub fn set(&self, input: &str, value: Value, drag: Option<u64>) -> Result<Turned, String> {
        let control = self.controls.iter().find(|c| *c.setting.id == *input);
        let control = control.ok_or_else(|| format!("{} has no setting {input}", self.title))?;
        if let Some(why) = control.setting.refuses(&value) {
            return Err(why);
        }
        let map = |all: [(&str, Value); 1]| {
            all.map(|(name, value)| (name.into(), value))
                .into_iter()
                .collect::<Map>()
        };
        let (id, args) = match &self.of {
            Of::Drag => return Ok(Turned::Tool(Input::Set(input.into(), value))),
            Of::Brush => return Ok(Turned::Brush(input.into(), value)),
            Of::Last(_) => ("adjust_last", map([("inputs", Value::Map(map([(input, value)])))])),
            Of::Step(node) => {
                let mut args = map([("node", Value::Text(node.clone()))]);
                args.set("param", input.into());
                args.set("value", value);
                ("set_node_param", args)
            }
        };
        Ok(Turned::Ask(Ask {
            id: id.into(),
            args: orrastra_core::Args(args),
            drag,
        }))
    }
}
