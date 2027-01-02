// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures in one color (assets/icons/README.md says whose). Drawn into the atlas in the size they are shown.

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Resolvers, Tree};

use crate::draw::{Color, Quad};
use crate::text::{Text, stamp};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../../../assets/icons/", $name, ".svg")))),*];
    };
}

icons![
    "add",
    "cancel",
    "checkbox_dehlt",
    "checkbox_hlt",
    "checkmark",
    "collapsemenu",
    "con_rotlike",
    "con_sizelike",
    "console",
    "cursor",
    "decorate_animate",
    "empty_arrows",
    "edgesel",
    "error",
    "eyedropper",
    "facesel",
    "file_folder",
    "ff",
    "filter",
    "grid",
    "hide_off",
    "hide_on",
    "info",
    "keyframe",
    "keyframe_hlt",
    "loop_back",
    "locked",
    "loop_forwards",
    "magnet",
    "measure",
    "mesh_capsule",
    "mesh_cone",
    "mesh_cube",
    "mesh_cylinder",
    "mesh_torus",
    "mesh_uvsphere",
    "mod_boolean",
    "next_keyframe",
    "nodetree",
    "outliner",
    "outliner_collection",
    "outliner_ob_empty",
    "outliner_ob_light",
    "outliner_ob_mesh",
    "outliner_ob_volume",
    "pause",
    "pinned",
    "play",
    "prev_keyframe",
    "properties",
    "restrict_render_off",
    "restrict_render_on",
    "restrict_select_off",
    "restrict_select_on",
    "restrict_view_off",
    "restrict_view_on",
    "rew",
    "scene_data",
    "sculptmode_hlt",
    "tpaint_hlt",
    "select_extend",
    "select_subtract",
    "shading_rendered",
    "shading_solid",
    "shading_texture",
    "time",
    "transform",
    "tria_down",
    "tria_right",
    "tria_up",
    "unpinned",
    "vertexsel",
    "view3d",
    "view_camera",
    "view_ortho",
    "view_pan",
    "view_perspective",
    "view_zoom",
    "viewzoom",
    "zoom_all",
];

impl Text {
    /// An icon of `size` pixels with its corner here. An unknown name draws nothing.
    pub(crate) fn icon(&mut self, name: &str, at: [f32; 2], size: u32, color: Color) -> Option<Quad> {
        let (name, svg) = ICONS.iter().find(|(n, _)| *n == name)?;
        let uv = match self.icons.get(&(*name, size)) {
            Some(uv) => (*uv)?,
            None => {
                let uv = picture(svg, size).and_then(|bytes| self.keep([size; 2], bytes));
                self.icons.insert((name, size), uv);
                uv?
            }
        };
        Some(stamp(at.map(f32::round), uv, color))
    }
}

/// How much of each pixel the drawing covers.
fn picture(svg: &[u8], size: u32) -> Option<Vec<u8>> {
    let tree = Tree::from_data(svg, &Options::default(), &Resolvers::default()).ok()?;
    let mut map = Pixmap::new(size, size)?;
    // Blender draws them 1600 wide, small ones with less around them.
    let (w, h, size) = (tree.size().width(), tree.size().height(), size as f32);
    let by = size / w.max(h).max(1600.0);
    let way = Transform::from_translate((size - w * by) / 2.0, (size - h * by) / 2.0).pre_scale(by, by);
    resvg::render(&tree, way, &mut map.as_mut());
    Some(map.pixels().iter().map(|p| p.alpha()).collect())
}
