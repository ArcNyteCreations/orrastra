// SPDX-License-Identifier: GPL-3.0-or-later
//! The bars around the view. Everything in them comes from the list of tools.

use std::time::Duration;

use orrastra_core::{
    Aim, Axes, Base, CURSOR, Command, Editor, Look, MEASURE, Opens, PAINT, Pie, Pivot, Run, SCULPT, SHAPE, Shading,
    Target, Ways, command, commands, plain_name,
};
use orrastra_field::HandleKind;
use orrastra_nodes::light::lights;
use orrastra_tools::TRANSFORM;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Face, Id, Item, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::cutting::is_cutter;
use crate::messages::{Help, time};
use crate::side::{counted, grouped};

/// The icon file for a name in the list of tools.
fn icon(name: &str) -> &'static str {
    match name {
        "cube" => "mesh_cube",
        "cylinder" => "mesh_cylinder",
        "sphere" => "mesh_uvsphere",
        "cone" => "mesh_cone",
        "torus" => "mesh_torus",
        "capsule" => "mesh_capsule",
        "move" => "empty_arrows",
        "rotate" => "con_rotlike",
        "scale" => "con_sizelike",
        "transform" => "transform",
        "select" => "restrict_select_off",
        "sculpt" => "sculptmode_hlt",
        "paint" => "tpaint_hlt",
        "vertexsel" => "vertexsel",
        "cursor" => "cursor",
        "measure" => "measure",
        "cut" => "select_subtract",
        "cutter" => "mod_boolean",
        "join" => "select_extend",
        "view_camera" => "view_camera",
        _ => "info",
    }
}

/// Whether what this command turns on in the view is on.
fn is_on(look: &Look, id: &str) -> Option<bool> {
    let pivot = |one| look.handling.pivot == one && look.pivot_at.is_none();
    Some(match id {
        "toggle_tools" => look.tools,
        "toggle_script_names" => look.script_names,
        "toggle_meter" => look.meter,
        "tool_select" => look.tool.is_none(),
        "tool_move" => look.tool == Some("move"),
        "tool_rotate" => look.tool == Some("rotate"),
        "tool_scale" => look.tool == Some("scale"),
        "tool_transform" => look.tool == Some(TRANSFORM),
        "tool_shape" => look.tool == Some(SHAPE),
        "tool_sculpt" => look.tool == Some(SCULPT),
        "tool_paint" => look.tool == Some(PAINT),
        "sculpt_mirror_x" => look.brushes().mirror[0],
        "sculpt_mirror_y" => look.brushes().mirror[1],
        "sculpt_mirror_z" => look.brushes().mirror[2],
        "shape_points" => look.only == Some(HandleKind::Point),
        "shape_edges" => look.only == Some(HandleKind::Edge),
        "shape_faces" => look.only == Some(HandleKind::Face),
        "tool_measure" => look.tool == Some(MEASURE),
        "tool_cut" => look.tool.is_some_and(is_cutter),
        _ if let Some(tool) = id.strip_prefix("tool_").filter(|t| is_cutter(t)) => look.tool == Some(tool),
        "tool_cursor" => look.tool == Some(CURSOR),
        "pivot_median" => pivot(Pivot::Median),
        "pivot_active" => pivot(Pivot::Active),
        "pivot_cursor" => pivot(Pivot::Cursor),
        "pivot_individual" => pivot(Pivot::Individual),
        "pivot_bounds" => pivot(Pivot::Bounds),
        "pivot_border" => pivot(Pivot::Border),
        "pivot_here" => look.aim == Some(Aim::Pivot) || look.pivot_at.is_some(),
        "pin_pivot" => look.pivot_pinned,
        "toggle_only_origins" => look.only_origins,
        "mirror_across" => look.mirrors,
        "turn_towards_here" => look.aim == Some(Aim::Towards),
        "shine_here" => look.aim == Some(Aim::Shine),
        "light_face_here" => look.aim == Some(Aim::LightFace),
        "light_shadow_here" => matches!(look.aim, Some(Aim::ShadowCaster | Aim::Shadow)),
        "follow_here" => look.aim == Some(Aim::Follow),
        "face_to_face" => matches!(look.aim, Some(Aim::Side | Aim::OtherSide)),
        "toggle_add_by_click" => look.adds_by_click,
        "origin_here" => look.aim == Some(Aim::Origin),
        "work_plane_to_face" => look.aim == Some(Aim::Plane),
        "work_plane_facing" => look.aim == Some(Aim::PlaneFacing),
        "toggle_local" => look.handling.axes == Axes::Local,
        "axes_global" => look.handling.axes == Axes::Global,
        "axes_normal" => look.handling.axes == Axes::Normal,
        "axes_gimbal" => look.handling.axes == Axes::Gimbal,
        "axes_view" => look.handling.axes == Axes::View,
        "axes_cursor" => look.handling.axes == Axes::Cursor,
        "axes_parent" => look.handling.axes == Axes::Parent,
        "axes_plane" => look.handling.axes == Axes::Plane,
        "toggle_snap" => look.handling.snapping.on,
        "snap_moves" => look.handling.snapping.moves,
        "snap_turns" => look.handling.snapping.turns,
        "snap_sizes" => look.handling.snapping.sizes,
        "snap_with_closest" => look.handling.snapping.base == Base::Closest,
        "snap_with_pivot" => look.handling.snapping.base == Base::Pivot,
        "snap_with_active" => look.handling.snapping.base == Base::Active,
        "snap_turns_along" => look.handling.snapping.align,
        "snap_stays_flat" => look.handling.snapping.flat,
        "snap_onto_plane" => look.handling.snapping.laid,
        "snap_on_grid" => look.handling.snapping.grid,
        _ if let Some((target, _)) = Target::ALL
            .iter()
            .find(|(_, name)| id.strip_prefix("snap_") == Some(name)) =>
        {
            look.handling.snapping.to.has(*target)
        }
        "wholly_inside" => look.wholly,
        "stay_on_object" => look.stays,
        "lock_pick" => look.locked_pick,
        "see_through" => look.see_through || look.view().xray,
        "toggle_keys" => look.keys,
        "toggle_cut_body" => look.cut_body,
        "play" => look.plays,
        _ => return is_on_in_view(look, id),
    })
}

fn is_on_in_view(look: &Look, id: &str) -> Option<bool> {
    let (view, hand) = (look.view(), &look.navigation);
    let many = || look.views.iter().filter(|v| v.panel == view.panel).count();
    Some(match id {
        "toggle_grid" => view.grid,
        "toggle_axes" => view.axes,
        "toggle_overlays" => view.overlays,
        "toggle_origins" => view.origins,
        "toggle_names" => view.names,
        "toggle_counts" => view.counts,
        "toggle_sizes" => view.sizes,
        "toggle_stripes" => view.stripes,
        "toggle_sides" => view.sides,
        "toggle_lens_blur" => view.lens_blur,
        "toggle_peaking" => view.peaking,
        "toggle_denoise" => view.denoise,
        "toggle_xray" => view.xray,
        "toggle_cavity" => view.solid.is("cavity"),
        "toggle_wires" => view.solid.is("wires"),
        "flip_matcap" => view.solid.is("flip"),
        "color_by_random" | "color_by_material" => {
            view.shading == Shading::Color && view.solid.has("color_by", id.trim_start_matches("color_by_"))
        }
        "show_shapes" => view.shows.shapes,
        "show_empties" => view.shows.empties,
        "pick_shapes" => view.picks.shapes,
        "pick_empties" => view.picks.empties,
        "view_flat" => !view.camera.flat,
        "view_alone" => view.alone.is_some(),
        "view_through" => view.through.is_some(),
        "view_moves_object" => view.through.as_ref().is_some_and(|t| t.moves),
        "view_follow" => view.follows.is_some(),
        "lock_turning" => view.locked,
        "one_view" => many() == 1,
        "two_views" => many() == 2,
        "four_views" => many() == 4,
        "shade_solid" => view.shading == Shading::Solid,
        "shade_color" => view.shading == Shading::Color,
        "shade_rendered" => view.shading == Shading::Rendered,
        "ways_blender" => hand.ways == Ways::Blender,
        "ways_maya" => hand.ways == Ways::Maya,
        "ways_max" => hand.ways == Ways::Max,
        "ways_houdini" => hand.ways == Ways::Houdini,
        "turn_about_picked" => hand.about_picked,
        "turn_as_ball" => hand.ball,
        "zoom_to_mouse" => hand.zoom_to_mouse,
        "glide" => hand.glides,
        "digits_are_pad" => hand.digits,
        "two_fingers_turn" => hand.touchpad,
        _ => return None,
    })
}

/// Where a command is in the menus.
pub fn place_of(c: &Command) -> Option<String> {
    Some(format!("{} > {}", c.menu?.0, plain_name(c)))
}

/// What lies round the mouse, in the places it has in Blender: left, right, below, above, then the corners.
const PIES: [(Pie, [&str; 8]); 6] = [
    (
        Pie::View,
        [
            "view_left",
            "view_right",
            "view_bottom",
            "view_top",
            "view_front",
            "view_back",
            "view_flat",
            "frame_picked",
        ],
    ),
    (
        Pie::Snap,
        [
            "cursor_to_grid",
            "selected_to_grid",
            "cursor_to_selected",
            "selected_to_cursor",
            "cursor_to_zero",
            "selected_together",
            "cursor_to_active",
            "selected_to_active",
        ],
    ),
    (
        Pie::Axes,
        [
            "axes_global",
            "toggle_local",
            "axes_normal",
            "axes_view",
            "axes_gimbal",
            "axes_cursor",
            "axes_parent",
            "axes_plane",
        ],
    ),
    (
        Pie::Pivot,
        [
            "pivot_individual",
            "pivot_median",
            "pivot_active",
            "pivot_bounds",
            "pivot_here",
            "pivot_cursor",
            "pivot_border",
            "",
        ],
    ),
    (
        Pie::Cut,
        [
            "tool_cut_box",
            "tool_cut_circle",
            "tool_cut_line",
            "tool_cut_sides",
            "tool_cut_side",
            "tool_cut_lasso",
            "tool_cut_again",
            "cut_shapes",
        ],
    ),
    (
        Pie::Details,
        [
            "tool_cut_path",
            "tool_cut_slot",
            "tool_cut_panel",
            "tool_cut_handle",
            "tool_cut_hole",
            "tool_cut_screw",
            "tool_cut_rivet",
            "tool_cut_vent",
        ],
    ),
];

/// What lies below the pie of details: these work on the faces or edges that are picked.
const BELOW_DETAILS: [&str; 3] = ["show_kit", "line_inside_face", "hardware_along_edges"];

/// What the menu of the view offers for what is picked and for the empty view, and that of the node editor.
const ON_OBJECT: &[&[&str]] = &[
    &["duplicate", "duplicate_linked", "mirror_across", "rename", "delete"],
    &["join", "cut", "join_with", "cut_with", "slice_with"],
    &[
        "origin_here",
        "toggle_only_origins",
        "set_origin",
        "apply_all",
        "parent",
        "follow_here",
        "clear_parent",
    ],
    &["keep_kit_piece"],
    &["hide", "frame_picked", "add_menu"],
];
/// And first of all with faces of copies picked.
const ON_COPIES: &[&str] = &["leave_out_copies", "change_copies"];
/// With what was made on a mirrored part.
const ON_SIDES: &[&str] = &["one_side_only", "on_both_sides"];
const ON_NOTHING: &[&[&str]] = &[&["add_menu", "select_all", "show_all"], &["frame_all", "view_pie"]];

fn parts_of(ids: &[&[&str]]) -> Vec<Vec<&'static Command>> {
    let part = |ids: &&[&str]| ids.iter().filter_map(|id| command(id)).collect();
    ids.iter().map(part).collect()
}

/// The name of a command away from its own menu, where "All" alone says too little.
fn full_name(c: &Command) -> String {
    match c.menu {
        Some(("Select", _)) => format!("Select {}", c.name),
        _ => c.name.into(),
    }
}

impl Inside {
    /// A row of menus. Once one is open, going to another opens that, with the mouse or the arrow keys. Where they have no room
    /// they are all in one.
    pub fn menus(&mut self, ui: &mut Ui, bar: &mut Rect, names: &[&'static str]) {
        let first = self.window == self.front && self.look.opens.take_if(|o| *o == Opens::Menus).is_some();
        if self.wide(ui, names) > bar.w + 0.5 && names.len() > 1 {
            let me = Id::of(("menus", names[0]));
            let r = bar.left(36.0);
            let touch = ui.press(me, r);
            if touch.hover || ui.is_open(me) {
                ui.fill(r.shrink(1.0, 6.0), t::BUTTON, t::RADIUS);
            }
            ui.icon(r, "collapsemenu", 18.0, t::TEXT);
            let all = names.join(", ");
            ui.tip(me, r, touch.hover, &all);
            ui.say(me, Role::MenuItem, &all, r, |n| {
                n.add_action(orrastra_ui::accesskit::Action::Click);
                n.set_has_popup(orrastra_ui::accesskit::HasPopup::Menu);
            });
            if touch.pressed || touch.clicked && !ui.is_open(me) || first {
                ui.open(me, r);
            }
            self.command_menu(ui, me, names);
            return;
        }
        let id = |name: &str| Id::of(("menu", name));
        let open = names.iter().position(|n| ui.is_open(id(n)));
        let mut next = None;
        if let Some(at) = open.filter(|_| ui.query().is_empty()) {
            for (key, by) in [("Right", 1), ("Left", names.len() - 1)] {
                if ui.key(key) {
                    next = Some((at + by) % names.len());
                }
            }
        }
        if first {
            next = Some(0);
        }
        for (i, name) in names.iter().enumerate() {
            let me = id(name);
            let r = bar.left(ui.width(name, Face::Plain, t::BODY) + 22.0);
            let touch = ui.press(me, r);
            let over = open.is_some() && ui.moved() != [0.0; 2] && ui.mouse().is_some_and(|m| r.has(m));
            if touch.pressed || touch.clicked && open.is_none() || over && !ui.is_open(me) || next == Some(i) {
                ui.open(me, r);
            }
            if touch.hover || ui.is_open(me) {
                ui.fill(r.shrink(1.0, 8.0), t::BUTTON, t::RADIUS);
            }
            ui.centered(r, name, Face::Plain, t::BODY, t::TEXT);
            ui.say(me, Role::MenuItem, name, r, |n| {
                n.add_action(orrastra_ui::accesskit::Action::Click);
                n.set_has_popup(orrastra_ui::accesskit::HasPopup::Menu);
            });
            self.command_menu(ui, me, &[name]);
        }
    }

    /// The room a row of menus takes.
    fn wide(&self, ui: &mut Ui, names: &[&str]) -> f32 {
        let one = |n: &&str| ui.width(n, Face::Plain, t::BODY) + 22.0;
        names.iter().map(one).sum()
    }

    /// Shows the commands of these menus while `me` is open, and does what is chosen.
    pub fn command_menu(&mut self, ui: &mut Ui, me: Id, names: &[&str]) {
        if ui.is_open(me) {
            let all: Vec<_> = names.iter().flat_map(|n| self.menu_of(n)).collect();
            let assets = names.contains(&"Add");
            self.menu_with(ui, me, &all, true, assets);
        }
    }

    /// A menu of these commands, if it is open, with the scene's own types of nodes under them where `assets` says so. A right
    /// click on a line opens what can be done with the command itself.
    pub fn menu_with(&mut self, ui: &mut Ui, id: Id, parts: &[Vec<&'static Command>], own: bool, assets: bool) {
        if !ui.is_open(id) {
            return;
        }
        let all: Vec<&'static Command> = parts.iter().flatten().copied().collect();
        if let Some(c) = ui.row_over(id).and_then(|i| all.get(i)) {
            self.over = Some(c);
            if ui.pressed(Button::Right) {
                return self.open_own_menu(ui, c);
            }
            if let Some(help) = command("help_here")
                && self.chosen.keys(help).iter().any(|k| ui.key(k))
            {
                return self.help(ui);
            }
        }
        let text = |c: &&'static Command| if own { self.said(c) } else { full_name(c) };
        let texts: Vec<String> = all.iter().map(text).collect();
        let helps: Vec<String> = all.iter().map(|c| self.help_of(c)).collect();
        let starts: Vec<usize> = parts
            .iter()
            .scan(0, |at, p| Some(std::mem::replace(at, *at + p.len())))
            .collect();
        let own_types = if assets { self.now.scene.assets() } else { vec![] };
        let commands = all
            .iter()
            .zip(texts.iter().zip(&helps))
            .enumerate()
            .map(|(i, (c, (text, help)))| Item {
                text,
                help,
                keys: self.chosen.key(c),
                icon: c.icon.map(icon),
                off: (c.refuses)(&self.now),
                on: self.on(c.id),
                line: i > 0 && starts.contains(&i),
            });
        let own_items = own_types.iter().enumerate().map(|(i, one)| Item {
            text: &one.kind.name,
            help: match &*one.help {
                "" => "An asset of this scene",
                help => help,
            },
            icon: Some("nodetree"),
            line: i == 0,
            ..Item::default()
        });
        let items: Vec<Item> = commands.chain(own_items).collect();
        let chosen = ui.menu(id, &items);
        let of = chosen.and_then(|i| Some(own_types.get(i.checked_sub(all.len())?)?.kind.id.clone()));
        match (of, chosen) {
            (Some(of), _) => self.add_type(&of, false),
            (None, Some(i)) => match all[i].id {
                "change_copy" if id == Id::of("object menu") => self.change_copy_here(),
                other => self.go(ui, other),
            },
            _ => {}
        }
    }

    fn on(&self, id: &str) -> Option<bool> {
        is_on(&self.look, id).or_else(|| self.is_on(id))
    }

    /// Opens the menu about a command: its key, its help, whether it is a favorite.
    pub fn open_own_menu(&mut self, ui: &mut Ui, c: &'static Command) {
        self.menu_about = Some(c);
        ui.ids_of(0, |ui| ui.open_at_mouse(Id::of("own menu")));
    }

    fn own_menu(&mut self, ui: &mut Ui) {
        let id = Id::of("own menu");
        let Some(c) = self.menu_about.filter(|_| ui.is_open(id)) else {
            return;
        };
        let kept = self.chosen.favorites().iter().any(|f| f.id == c.id);
        let line = |text, help, off| Item {
            text,
            help,
            off,
            ..Item::default()
        };
        let items = [
            match kept {
                true => line("Remove from Quick Favorites", "", None),
                false => line("Add to Quick Favorites", "Your own menu, for what you use most", None),
            },
            line("Change Key", "Gives it another key, or takes its key away", None),
            line("Help", "", None),
            line("Copy as Script", "With the numbers it was used with last", None),
            line("Copy Name", "What scripts call it", None),
            line("Help for Scripts", "All it takes, with units and examples", None),
        ];
        match ui.menu(id, &items) {
            Some(0) => {
                self.favorite(c, !kept);
                let key = command("favorites").map_or("", |f| self.chosen.key(f));
                if !kept {
                    let name = plain_name(c);
                    self.desk
                        .tell(&format!("{name} is in your Quick Favorites ({key})"), false);
                }
            }
            Some(1) => self.page_for_key(ui, c),
            Some(2) => {
                self.help = Some(Help::Command(c));
                ui.open_at_mouse(Id::of("help"));
            }
            Some(3) => {
                let mut args = c.fill(&Default::default()).unwrap_or_default().0;
                if let Some(last) = self.now.last.as_ref().filter(|l| l.command.id == c.id) {
                    args = last.args.0.clone();
                }
                ui.asks.copy = Some(orrastra_core::line(c, &args));
            }
            Some(4) => ui.asks.copy = Some(c.id.into()),
            Some(5) => {
                self.layout.show(&[Editor::Python], true);
                self.show_help(c.id);
            }
            _ => {}
        }
    }

    /// The menus that open where the mouse is.
    pub fn menus_at_mouse(&mut self, ui: &mut Ui) {
        let [add, favorites, object, ring] = ["add here", "favorites", "object menu", "add ring"].map(Id::of);
        if let Some(what) = self.look.opens.take() {
            let whole = Rect::default();
            match what {
                Opens::Messages => ui.open(Id::of("messages"), whole),
                Opens::Jobs => ui.open(Id::of("jobs"), whole),
                Opens::Renders => ui.open(Id::of("renders"), whole),
                Opens::About => ui.open(Id::of("about"), whole),
                Opens::Help => self.help(ui),
                Opens::Report => self.copy_report(ui),
                Opens::Add => ui.open_at_mouse(add),
                Opens::Pie(pie) => ui.open_at_mouse(Id::of(pie)),
                Opens::CutShapes => ui.open_at_mouse(Id::of("cut shapes")),
                Opens::AddRing => ui.open_at_mouse(ring),
                Opens::Solid => ui.open_at_mouse(Id::of("solid options")),
                Opens::Menus => {}
                Opens::Favorites if self.chosen.favorites().is_empty() => {
                    let how = "Right-click any tool or line of a menu to put it into your Quick Favorites";
                    self.desk.note(how);
                }
                Opens::Favorites => ui.open_at_mouse(favorites),
            }
        }
        if ui.is_open(add) {
            let lines = self.menu_of("Add");
            self.menu_with(ui, add, &lines, true, true);
        }
        self.menu_with(ui, favorites, &[self.chosen.favorites()], false, false);
        let mut on = match self.now.picked.is_empty() {
            true => parts_of(ON_NOTHING),
            false => parts_of(ON_OBJECT),
        };
        let copies = command(ON_COPIES[0]).filter(|c| (c.refuses)(&self.now).is_none());
        if copies.is_some() {
            on.insert(0, parts_of(&[ON_COPIES]).remove(0));
        }
        let mirrors = orrastra_core::has_mirrors(&self.now) && !self.now.parts.is_empty();
        if mirrors && command(ON_SIDES[0]).is_some_and(|c| (c.refuses)(&self.now).is_none()) {
            on.insert(0, parts_of(&[ON_SIDES]).remove(0));
        }
        if !self.now.picked.is_empty() {
            let objects = self.now.scene.objects();
            let picked = self.now.picked.iter().filter_map(|id| objects.get(id));
            let (away, here): (Vec<_>, Vec<_>) = picked
                .filter(|o| o.node().is_some())
                .partition(|o| o.unloaded().is_some());
            let ways = [("load", away.is_empty()), ("unload", here.is_empty())];
            let ways = ways.iter().filter(|(_, none)| !none).map(|(id, _)| *id);
            on.push(ways.chain(["load_only"]).filter_map(command).collect());
        }
        if self.is_on_copies() {
            on.insert(0, command("change_copy").into_iter().collect());
        }
        if ui.is_open(object) {
            self.menu_with(ui, object, &on, false, false);
        }
        self.own_menu(ui);
        self.cut_shapes(ui);
        for (pie, ids) in PIES {
            let all = ids.map(command);
            let item = |c: &Option<&'static Command>| Item {
                text: c.map_or("", |c| c.name),
                off: c.and_then(|c| (c.refuses)(&self.now)),
                on: c.and_then(|c| self.on(c.id)),
                ..Item::default()
            };
            let items: Vec<Item> = all.iter().map(item).collect();
            let below = if pie == Pie::Details { &BELOW_DETAILS[..] } else { &[] };
            let below: Vec<_> = below.iter().map(|id| command(id)).collect();
            let more: Vec<Item> = below.iter().map(item).collect();
            if let Some(i) = ui.pie(Id::of(pie), &items, &more)
                && let Some(Some(c)) = all.iter().chain(&below).nth(i)
            {
                self.go(ui, c.id);
            }
        }
        if ui.is_open(ring) {
            self.ring(ui, ring);
        }
    }

    /// The ring: eight commands that keep their places, and below them what was used last.
    fn ring(&mut self, ui: &mut Ui, id: Id) {
        // where a pie has the places of a ring, which begin at the top and go round to the right
        const PLACES: [usize; 8] = [6, 2, 4, 0, 7, 1, 5, 3];
        let item = |c: &Option<&'static Command>| Item {
            text: c.map_or("", |c| c.name),
            off: c.is_none().then_some("Nothing is here"),
            ..Item::default()
        };
        let places = PLACES.map(|i| self.ring.places[i].and_then(command));
        let last: Vec<_> = self.ring.last.iter().map(|id| command(id)).collect();
        let [around, below] = [&places[..], &last[..]].map(|all| all.iter().map(item).collect::<Vec<_>>());
        if let Some(i) = ui.pie(id, &around, &below)
            && let Some(Some(command)) = places.iter().chain(&last).nth(i)
        {
            self.go(ui, command.id);
        }
    }

    /// The name, its key, and what it does.
    fn tip(&self, c: &Command) -> String {
        let key = match self.chosen.key(c) {
            "" => String::new(),
            key => format!("   {key}"),
        };
        format!("{}{key}\n{}", plain_name(c), self.help_of(c))
    }

    /// What it does, whose it is, and what scripts call it when the person wants to know that.
    pub fn help_of(&self, c: &Command) -> String {
        let mut help = c.help.to_owned();
        if let Run::Addon(id) = c.run {
            help += &format!("\nFrom the add-on {}", self.desk.addons().name(id));
        }
        if self.look.script_names {
            help += &format!("\napp.{}()", c.id);
        }
        help
    }

    /// A command as a menu names it: with what it would do now.
    fn said(&self, c: &Command) -> String {
        let what = match c.id {
            "undo" => &self.now.undo,
            "redo" => &self.now.redo,
            "repeat_last" => &self.now.repeat,
            _ => &None,
        };
        what.as_ref()
            .map_or(c.name.into(), |what| format!("{}: {what}", c.name))
    }

    /// The button of a command, with this icon.
    pub fn tool_button(&mut self, ui: &mut Ui, r: Rect, id: &'static str, icon: &str) {
        let Some(c) = command(id) else { return };
        let on = self.on(id).unwrap_or(false);
        if ui.over(r) {
            self.over = Some(c);
            if ui.pressed(Button::Right) || ui.key("ContextMenu") || ui.key("Shift+F10") {
                self.open_own_menu(ui, c);
            }
        }
        let tip = self.tip(c);
        if ui.tool(
            Id::of(("tool", id, [r.x as i32, r.y as i32])),
            r,
            icon,
            &tip,
            on,
            (c.refuses)(&self.now),
        ) {
            self.go(ui, id);
        }
    }

    /// With the menu of the bar for time, where that has no room.
    pub fn top_bar(&mut self, ui: &mut Ui, bar: Rect, time: bool) {
        const MENUS: [&str; 7] = ["Animation", "File", "Edit", "Render", "Script", "Window", "Help"];
        let all = if time { &MENUS[..] } else { &MENUS[1..] };
        ui.fill(bar, t::HEADER, t::PANEL_RADIUS);
        let bar = bar.shrink(6.0, 0.0);
        let mut right = bar;
        for (id, icon) in [("search", "viewzoom"), ("redo", "loop_forwards"), ("undo", "loop_back")] {
            let r = right.cut_right(36.0).center(32.0, 32.0);
            self.tool_button(ui, r, id, icon);
        }
        self.ai_mark(ui, &mut right);

        let names: Vec<String> = self.layout.spaces.iter().map(|s| s.name.clone()).collect();
        let wide: Vec<f32> = names
            .iter()
            .map(|n| (ui.width(n, Face::Plain, t::BODY) + 28.0).clamp(92.0, 220.0) + 4.0)
            .collect();
        const MORE: f32 = 34.0; // the button after them
        let (tabs, menus) = (wide.iter().sum::<f32>() + MORE, self.wide(ui, all));
        // where there is no room for the tabs they are one list, and after that the menus are one too
        const LIST: f32 = 150.0;
        let folded = menus + tabs + 10.0 > right.w;
        let tabs = if folded { LIST + MORE } else { tabs };
        let mut left = right;
        left.w = (right.w - tabs - 10.0).max(36.0);
        self.menus(ui, &mut left, all);
        left.left(10.0);
        // they are in the middle, and stay there however long the name is
        let mut middle = bar.center(tabs, bar.h);
        middle.x = middle.x.min(right.right() - tabs).max(left.x);
        middle.w = middle.w.min((right.right() - middle.x).max(0.0));
        left.w = (middle.x - left.x).max(0.0);
        if left.w > 110.0 {
            let mark = left.cut_right(90.0);
            let w = ui.label(left, &self.now.name(), Face::Strong, t::BODY, t::TEXT);
            let named = rect(left.x, left.y, w.min(left.w), left.h);
            let file = self.now.place();
            let path = file.map_or("It has no file yet".into(), |f| f.to_string_lossy());
            ui.tip(Id::of("scene file"), named, ui.over(named), &path);
            let (color, state) = if self.now.changed() {
                (t::WARNING, "not saved")
            } else {
                (t::GOOD, "saved")
            };
            let mut mark = rect(left.x + w + 8.0, mark.y, 82.0, mark.h);
            ui.fill(mark.left(8.0).center(8.0, 8.0), color, 1.0);
            mark.left(6.0);
            ui.label(mark, state, Face::Plain, t::SMALL, t::TEXT_FAINT);
        }
        self.workspaces(ui, middle, &names, &wide, folded);
    }

    fn workspaces(&mut self, ui: &mut Ui, mut bar: Rect, names: &[String], wide: &[f32], folded: bool) {
        let (me, now) = (Id::of("workspace menu"), self.layout.now);
        let more = bar.cut_right(34.0).center(28.0, 28.0);
        let mut to = None;
        if folded {
            let items: Vec<Item> = names
                .iter()
                .map(|text| Item {
                    text,
                    ..Item::default()
                })
                .collect();
            let r = bar.center(bar.w - 4.0, 28.0);
            to = ui.choice(Id::of("workspaces"), r, "Workspace", &items, now);
        } else {
            for (i, (name, wide)) in names.iter().zip(wide).enumerate() {
                let r = bar.left(*wide).center(wide - 4.0, 32.0);
                let tab = Id::of(("workspace", name));
                let touch = ui.press(tab, r);
                if i == now {
                    ui.framed(r, t::LATCH, t::AMBER, t::RADIUS);
                } else if touch.hover {
                    ui.fill(r, t::BUTTON, t::RADIUS);
                }
                ui.centered(r.shrink(6.0, 0.0), name, Face::Plain, t::BODY, t::TEXT);
                ui.say(tab, Role::Tab, name, r, |n| {
                    n.add_action(orrastra_ui::accesskit::Action::Click);
                    n.set_selected(i == now);
                });
                if touch.clicked || touch.right {
                    to = Some(i);
                }
                if touch.right {
                    ui.open(me, r);
                }
            }
        }
        if let Some(i) = to {
            self.layout.now = i;
            ui.again(0.0);
        }
        let help = "Workspaces\nKeep these panels under a name, or change the workspace you are in";
        if ui.tool(me, more, "add", help, false, None) {
            ui.open(me, more);
        }
        self.command_menu(ui, me, &["Workspace"]);
    }

    pub fn tool_column(&mut self, ui: &mut Ui, column: Rect) {
        let tools: Vec<_> = commands().iter().filter_map(|c| Some((*c, c.icon?))).collect();
        let height = tools.len() as f32 * 38.0 + 5.0;
        let column = rect(column.x, column.y, column.w, (height + 8.0).min(column.h));
        ui.fill(column, t::PANEL, t::PANEL_RADIUS);
        let area = column.shrink(4.0, 4.0);
        // what works on something first, then what makes something new
        let (work, make): (Vec<_>, Vec<_>) = tools
            .into_iter()
            .partition(|(c, _)| c.menu.is_none_or(|m| m.0 != "Add"));
        ui.scroll(Id::of("tools"), area, height, |ui, top| {
            let mut rest = rect(area.x, top, area.w, height);
            for (c, name) in work {
                self.tool_button(ui, rest.top(38.0).center(36.0, 36.0), c.id, icon(name));
            }
            let line = rest.top(5.0);
            ui.fill(rect(line.x + 4.0, line.y + 2.0, line.w - 8.0, 1.0), t::EDGE, 0.0);
            for (c, name) in make {
                self.tool_button(ui, rest.top(38.0).center(36.0, 36.0), c.id, icon(name));
            }
        });
    }

    pub fn bottom_bar(&mut self, ui: &mut Ui, bar: Rect) {
        ui.fill(bar, t::HEADER, t::PANEL_RADIUS);
        let mut left = bar.shrink(6.0, 0.0);
        for (id, icon) in [
            ("toggle_steps", "collapsemenu"),
            ("toggle_layers", "shading_texture"),
            ("toggle_nodes", "nodetree"),
            ("toggle_python", "console"),
            ("toggle_meter", "time"),
        ] {
            let r = left.left(38.0).center(34.0, 34.0);
            self.tool_button(ui, r, id, icon);
        }
        left.left(8.0);
        // what the hand is at comes before all else
        let picking = self.picking_says().map(|keys| [String::new(), keys.to_owned()]);
        let picking = picking
            .or_else(|| self.loops_say())
            .or_else(|| self.sections_say())
            .or_else(|| self.mirror_says())
            .or_else(|| self.measures_says())
            .or_else(|| self.places_says())
            .or_else(|| self.brush_says())
            .or_else(|| self.cut_says())
            .or_else(|| self.grab_says());
        if let Some([value, keys]) = self.tool_says().or(picking) {
            if self.is_rendering() {
                // at the other end, where what the hand is at doesn't push it to and fro
                self.rendering_now(ui, &mut left.cut_right((0.4 * bar.w).min(460.0)));
                left.cut_right(16.0);
            }
            let w = ui.label(left, &value, Face::Strong, t::BODY, t::VALUE);
            left.left(if value.is_empty() { 0.0 } else { w + 20.0 });
            if self.chosen.is("mouse_hints") {
                ui.label(left, &keys, Face::Plain, t::SMALL, t::TEXT_SOFT);
            }
            ui.say(Id::of("tool"), Role::Status, &format!("{value}   {keys}"), bar, |_| {});
            return;
        }
        // what takes longer than a moment, with a way to stop it
        const SHOWN: usize = 2;
        let jobs = self.desk.jobs().oldest(100);
        let slow: Vec<_> = jobs.iter().filter(|j| j.since() > Duration::from_millis(300)).collect();
        let mut busy = self.rendering_now(ui, &mut left);
        busy |= self.simulating_now(ui, &mut left);
        for (i, job) in slow.iter().take(SHOWN).enumerate() {
            busy = true;
            let much = job.progress().map(|p| format!("  {:.0} %", (p * 100.0).floor()));
            let much = much.unwrap_or_default();
            let text = format!("{}{much}  {}", job.name, time(job.since()));
            self.busy_mark(ui, &mut left, &text, t::WARNING);
            let r = left.left(28.0).center(26.0, 26.0);
            if !job.must && ui.tool(Id::of(("stop", i)), r, "cancel", "Stop this", false, None) {
                self.stop_job(job);
            }
            left.left(10.0);
        }
        if slow.len() > SHOWN {
            let more = slow.len() - SHOWN;
            let more = if jobs.len() == 100 {
                "Many more".into()
            } else {
                format!("{more} more")
            };
            self.busy_mark(ui, &mut left, &more, t::WARNING);
        }
        for (whose, run) in self.running() {
            busy = true;
            let much = match run.progress {
                Some([at, of]) if of > 0.0 => format!("  {:.0} %", (at / of * 100.0).clamp(0.0, 100.0).floor()),
                _ => String::new(),
            };
            let text = format!("{}{much}  {}  {}", run.name, time(run.since.elapsed()), run.text);
            self.busy_mark(ui, &mut left, text.trim(), t::CYAN);
            let (me, tip) = (Id::of(("stop script", &whose)), format!("Stop {}", run.name));
            if ui.tool(me, left.left(28.0).center(26.0, 26.0), "cancel", &tip, false, None) {
                self.stop_running(&whose);
            }
            left.left(10.0);
        }
        if busy || !jobs.is_empty() {
            ui.again(0.25);
        }

        let mut right = bar.shrink(12.0, 0.0);
        right.w = (right.right() - left.x).max(0.0);
        right.x = left.x;
        self.errors_button(ui, &mut right);
        if self.chosen.is("statistics") {
            self.memory_button(ui, &mut right);
            let said = self.statistics();
            let w = ui.width(&said, Face::Mono, t::SMALL).min(right.w);
            ui.label(right.cut_right(w), &said, Face::Mono, t::SMALL, t::TEXT_FAINT);
            right.cut_right(24.0);
        }
        if self.look.meter {
            let s = self.speeds;
            let (slow, what) = self.desk.slowest();
            let load = self.desk.performance().now().map_or(String::new(), |now| {
                let card = now.load.card.map_or(String::new(), |c| format!("   card {c:.0} %"));
                format!("processor {:.0} %{card}   ", now.load.processor)
            });
            let text = format!(
                "{load}stop {:.0} ms   picture gap {:.0} ms   hand to picture {:.0} ms   slowest tool {:.1} ms {what}",
                ms(s.stop),
                ms(s.gap),
                ms(s.lag),
                ms(slow)
            );
            let w = ui.width(&text, Face::Mono, t::SMALL).min(right.w);
            ui.label(right.cut_right(w), &text, Face::Mono, t::SMALL, t::CYAN);
            ui.again(0.5);
        } else if self.chosen.is("mouse_hints") {
            let hints = self.hints(ui);
            // half a line helps nobody
            let mut fits = hints.as_str();
            while ui.width(fits, Face::Plain, t::SMALL) > right.w {
                fits = fits.rsplit_once("   ").map_or("", |(before, _)| before);
            }
            let r = right.shrink(6.0, 0.0);
            ui.label(r, fits, Face::Plain, t::SMALL, t::TEXT_FAINT);
            ui.say(Id::of("hints"), Role::Status, "Mouse and keys", r, |n| {
                n.set_value(&*hints)
            });
        }
    }

    /// Something that is being worked on. A click opens the whole list.
    pub(crate) fn busy_mark(&mut self, ui: &mut Ui, bar: &mut Rect, text: &str, color: Color) {
        let r = bar.left(ui.width(text, Face::Plain, t::SMALL) + 20.0);
        let id = Id::of(("busy", text.split("  ").next()));
        let touch = ui.touch(id, r);
        ui.fill(rect(r.x, r.middle()[1] - 4.0, 8.0, 8.0), color, 4.0);
        let light = if touch.hover { t::TEXT } else { t::TEXT_SOFT };
        ui.label(rect(r.x + 13.0, r.y, r.w, r.h), text, Face::Plain, t::SMALL, light);
        ui.tip(
            id,
            r,
            touch.hover,
            "Running Jobs\nClick to see everything that is being worked on",
        );
        if touch.clicked {
            self.go(ui, "running_jobs");
        }
    }

    /// How much is in the scene.
    fn statistics(&self) -> String {
        let mut said = vec![];
        if !self.now.picked.is_empty() {
            said.push(format!("{} picked", grouped(self.now.picked.len() as u64)));
            let active = self.now.active.as_ref().filter(|a| self.is_picked.contains(*a));
            said.extend(active.map(|a| format!("active: {}", self.now.scene.label(a))));
        }
        said.push(counted(self.now.scene.objects().len(), "object"));
        let lights = lights(&self.now.scene).count();
        if lights > 0 {
            said.push(counted(lights, "light"));
        }
        said.push(counted(self.now.scene.nodes().len(), "node"));
        let told = self.told.get();
        if let Some(facts) = self.now.nodes.last().and_then(|n| told.facts.get(n))
            && facts.points > 0
        {
            said.push(counted(facts.points as usize, "point"));
            said.push(counted(facts.faces as usize, "face"));
        }
        said.join("   ")
    }

    /// What the mouse and the keys do now, where the mouse is.
    fn hints(&self, ui: &Ui) -> String {
        let key = |id: &str| command(id).map_or("", |c| self.chosen.key(c));
        let with = |all: &[(&str, &str)]| {
            let all = all
                .iter()
                .map(|(name, id)| (name, key(id)))
                .filter(|(_, k)| !k.is_empty());
            all.map(|(name, k)| format!("   {k}: {name}")).collect::<String>()
        };
        if ui.mouse().is_none() {
            return String::new();
        }
        let here = self.here(ui).map(|h| h.1);
        let held = (ui.input.shift, ui.input.ctrl, ui.input.alt);
        // where the middle button alone moves the view
        let middle = |what: &str| match self.look.navigation.ways {
            Ways::Blender => format!("   Middle: {what}"),
            Ways::Max => "   Middle: move the view".into(),
            _ => String::new(),
        };
        match () {
            () if ui.menu_open() => {
                "Click: take   Right: its key and help   Up, Down, Return: with the keys   Letters: find".into()
            }
            () if ui.something_open() => "Escape: close".into(),
            () if self.on_page() => {
                let search = with(&[("search", "search")]);
                format!("Click a key: change it   Right: menu   Escape: back to the scene{search}")
            }
            () if here == Some(Editor::View) => match held {
                (_, ctrl, true) => match self.look.navigation.ways {
                    Ways::Blender => "Left, Middle: turn   with Shift: move the view   with Ctrl: zoom".into(),
                    Ways::Max if ctrl => "Middle: zoom".into(),
                    Ways::Max => "Middle: turn   with Ctrl: zoom".into(),
                    _ => "Left: turn   Middle: move the view   Right: zoom".into(),
                },
                (true, ..) => format!("Left: add to the pick   Drag: add a box{}", middle("move the view")),
                (_, true, _) => format!("Left: pick or drop{}", middle("zoom")),
                _ => {
                    let tools = with(&[
                        ("move", "move"),
                        ("rotate", "rotate"),
                        ("scale", "scale"),
                        ("add", "add_menu"),
                        ("sides", "view_pie"),
                    ]);
                    let turns = match self.look.navigation.ways {
                        Ways::Blender => "Middle: turn",
                        Ways::Max => "Middle: move   Alt+Middle: turn",
                        Ways::Maya | Ways::Houdini => "Alt+Left: turn   Alt+Middle: move",
                    };
                    format!("Left: pick, drag a box   {turns}   Wheel: zoom   Right: menu{tools}")
                }
            },
            () if here == Some(Editor::Nodes) => match held {
                (true, ..) | (_, true, _) => "Left: pick or drop".into(),
                _ => format!(
                    "Left: pick, drag cards and wires   Middle: move   Wheel: zoom   Right: menu{}",
                    with(&[("delete", "delete_nodes")])
                ),
            },
            () if here == Some(Editor::Steps) => {
                "Left: pick, drag to change the order   Double-click: name   Right: menu".into()
            }
            () if here == Some(Editor::Layers) => {
                "Left: pick, drag to another place or into a folder   Alt+Eye: only this one   Double-click: name   Right: menu"
                    .into()
            }
            () if matches!(here, Some(Editor::Objects | Editor::Settings)) => {
                "Left: click to type, drag to change   Ctrl+Wheel: step   Right: menu   Shift: fine".into()
            }
            () => with(&[("search", "search"), ("help on what is under the mouse", "help_here")])
                .trim()
                .into(),
        }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
